//! Software drawing: shapes with tiny-skia, text with ab_glyph.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use ab_glyph::{Font as _, FontVec, GlyphId, PxScale, ScaleFont as _, VariableFont as _, point};
use resvg::tiny_skia::{
    self, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Stroke,
    Transform,
};

use crate::app::layout::Rect;
use crate::app::model::Image;
use crate::app::paint::{Canvas, Font};
use crate::app::theme::Color;

fn fontconfig(pattern: &str) -> Option<(PathBuf, u32)> {
    let output = Command::new("fc-match")
        .args(["-f", "%{file}\n%{index}", pattern])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let mut lines = text.lines();
    let path = PathBuf::from(lines.next()?);
    let index = lines.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    Some((path, index & 0xFFFF))
}

fn load(path: &Path, index: u32) -> Option<FontVec> {
    let data = std::fs::read(path).ok()?;
    FontVec::try_from_vec_and_index(data, index).ok()
}

/// Looks through the usual folders, for systems without fontconfig's tools.
fn find_file(names: &[&str]) -> Option<PathBuf> {
    fn walk(dir: &Path, names: &[&str], depth: u32, best: &mut Option<(usize, PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 {
                    walk(&path, names, depth + 1, best);
                }
            } else if let Some(file) = path.file_name().and_then(|f| f.to_str())
                && let Some(rank) = names.iter().position(|n| file.starts_with(n))
                && best.as_ref().is_none_or(|(r, _)| rank < *r)
            {
                *best = Some((rank, path));
            }
        }
    }
    let mut best = None;
    for dir in ["/usr/share/fonts", "/usr/local/share/fonts"] {
        walk(Path::new(dir), names, 0, &mut best);
    }
    best.map(|(_, path)| path)
}

/// `family` as a fontconfig pattern; an empty name is the system's sans-serif.
fn pattern(family: &str) -> String {
    if family.is_empty() {
        return "sans-serif".into();
    }
    let mut out = String::new();
    for c in family.chars() {
        // These would start another part of the pattern.
        if matches!(c, '\\' | '-' | ':' | ',') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub struct Fonts {
    /// The family asked for; empty for the system's own.
    pub family: String,
    regular: FontVec,
    bold: Option<FontVec>,
    /// Fonts for characters the main one lacks, loaded when first needed.
    fallbacks: Vec<(PathBuf, FontVec)>,
    /// Characters fontconfig was already asked about.
    asked: HashSet<char>,
}

impl Fonts {
    pub fn load(family: &str) -> Result<Self, String> {
        let wanted = pattern(family);
        let regular = fontconfig(&wanted)
            .and_then(|(path, index)| load(&path, index))
            // A family that cannot be read gives way to the system's.
            .or_else(|| fontconfig("sans-serif").and_then(|(path, index)| load(&path, index)))
            .or_else(|| {
                let path = find_file(&[
                    "Inter-Regular",
                    "Cantarell",
                    "NotoSans-Regular",
                    "NotoSans[",
                    "DejaVuSans.ttf",
                    "LiberationSans-Regular",
                    "Ubuntu",
                ])?;
                load(&path, 0)
            })
            .ok_or("No usable font found. Install a sans-serif font such as DejaVu Sans.")?;
        let mut bold = fontconfig(&format!("{wanted}:bold"))
            .and_then(|(path, index)| load(&path, index))
            .or_else(|| {
                let path = find_file(&[
                    "Inter-Bold",
                    "NotoSans-Bold",
                    "DejaVuSans-Bold",
                    "LiberationSans-Bold",
                ])?;
                load(&path, 0)
            });
        // A variable font comes back at its regular weight.
        if let Some(font) = &mut bold {
            font.set_variation(b"wght", 700.0);
        }
        Ok(Self {
            family: family.into(),
            regular,
            bold,
            fallbacks: Vec::new(),
            asked: HashSet::new(),
        })
    }

    /// The font that has `c`: the wanted weight, or else a fallback.
    fn pick(&mut self, c: char, bold: bool) -> (Face, GlyphId) {
        let main = match &self.bold {
            Some(font) if bold => (Face::Bold, font.glyph_id(c)),
            _ => (Face::Regular, self.regular.glyph_id(c)),
        };
        if main.1.0 != 0 || c.is_whitespace() {
            return main;
        }
        let found = |fallbacks: &[(PathBuf, FontVec)]| {
            fallbacks.iter().enumerate().find_map(|(i, (_, font))| {
                let id = font.glyph_id(c);
                (id.0 != 0).then_some((Face::Fallback(i), id))
            })
        };
        if let Some(found) = found(&self.fallbacks) {
            return found;
        }
        // Ask which installed font covers this character, once.
        if self.asked.insert(c)
            && let Some((path, index)) =
                fontconfig(&format!("sans-serif:charset={:x}", u32::from(c)))
            && !self.fallbacks.iter().any(|(p, _)| *p == path)
            && let Some(font) = load(&path, index)
        {
            self.fallbacks.push((path, font));
        }
        found(&self.fallbacks).unwrap_or(main)
    }

    fn face(&self, face: Face) -> &FontVec {
        match face {
            Face::Regular => &self.regular,
            Face::Bold => self.bold.as_ref().unwrap_or(&self.regular),
            Face::Fallback(i) => &self.fallbacks[i].1,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Face {
    Regular,
    Bold,
    Fallback(usize),
}

struct Placed {
    face: Face,
    id: GlyphId,
    x: f32,
    advance: f32,
    marked: bool,
}

pub struct SkiaCanvas<'a> {
    pub pixmap: &'a mut Pixmap,
    pub fonts: &'a mut Fonts,
    /// Device pixels per logical pixel.
    pub scale: f32,
    /// The text size of a result's name, in logical pixels.
    pub text: f32,
    pub clip: Option<Rect>,
}

/// The pixel scale that gives a font an em of `size` pixels.
fn px_scale(font: &FontVec, size: f32) -> PxScale {
    let units = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(size * font.height_unscaled() / units)
}

fn rounded(area: Rect, radius: f32) -> Option<tiny_skia::Path> {
    let Rect { x, y, w, h } = area;
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 0.0 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(
            x, y, w, h,
        )?));
    }
    // The distance of a cubic's handles that best follows a quarter circle.
    let k = r * 0.552_285;
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    path.line_to(x, y + r);
    path.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    path.close();
    path.finish()
}

fn solid(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.anti_alias = true;
    paint
}

impl SkiaCanvas<'_> {
    fn scaled(&self, r: Rect) -> Rect {
        let s = self.scale;
        Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
    }

    /// Fills the window behind everything else. Blending that many pixels would
    /// be most of the work of a frame. They are still clear, so only the rows
    /// with corners are blended and the rest are set.
    fn fill_window(&mut self, radius: f32, color: Color) {
        let (width, height) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let corner = radius.ceil() as usize;
        let paint = solid(color);
        for y in [0, height - 2 * corner] {
            let edge = Rect::new(0.0, y as f32, width as f32, 2.0 * corner as f32);
            if let Some(path) = rounded(edge, radius) {
                let still = Transform::identity();
                self.pixmap
                    .fill_path(&path, &paint, FillRule::Winding, still, None);
            }
        }
        let color = tiny_skia::ColorU8::from_rgba(color.r, color.g, color.b, color.a).premultiply();
        let pixel = [color.red(), color.green(), color.blue(), color.alpha()];
        let rows = corner * width * 4..(height - corner) * width * 4;
        let pixels = &mut self.pixmap.data_mut()[rows];
        pixels.as_chunks_mut::<4>().0.fill(pixel);
    }

    /// Glyph positions of `text` from x = 0, in device pixels.
    fn place(&mut self, text: &str, size: f32, bold: bool, marked: &[usize]) -> Vec<Placed> {
        let mut x = 0.0;
        let mut previous: Option<(Face, GlyphId)> = None;
        text.chars()
            .enumerate()
            .map(|(i, c)| {
                let marked = marked.contains(&i);
                let (face, id) = self.fonts.pick(c, bold || marked);
                let font = self.fonts.face(face);
                let scaled = font.as_scaled(px_scale(font, size));
                if let Some((last_face, last)) = previous
                    && last_face == face
                {
                    x += scaled.kern(last, id);
                }
                previous = Some((face, id));
                let advance = scaled.h_advance(id);
                let placed = Placed {
                    face,
                    id,
                    x,
                    advance,
                    marked,
                };
                x += advance;
                placed
            })
            .collect()
    }

    /// Lays `coverage` of `color` over the pixel at `(x, y)`.
    fn blend(&mut self, x: i32, y: i32, color: Color, coverage: f32) {
        let (width, height) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        if x < 0 || y < 0 || x >= width || y >= height {
            return;
        }
        let alpha = (coverage.clamp(0.0, 1.0) * f32::from(color.a)) as u32;
        if alpha == 0 {
            return;
        }
        let at = (y * width + x) as usize * 4;
        let pixel = &mut self.pixmap.data_mut()[at..at + 4];
        for (dst, src) in pixel.iter_mut().zip([color.r, color.g, color.b, 255]) {
            *dst = ((u32::from(src) * alpha + u32::from(*dst) * (255 - alpha) + 127) / 255) as u8;
        }
    }
}

impl Canvas for SkiaCanvas<'_> {
    fn fill(&mut self, area: Rect, radius: f32, color: Color) {
        let mut area = area;
        let whole = self.scaled(area);
        let size = (self.pixmap.width() as f32, self.pixmap.height() as f32);
        let r = radius * self.scale;
        if (whole.x, whole.y) == (0.0, 0.0)
            && (whole.w.round(), whole.h.round()) == size
            && whole.h > 4.0 * r + 4.0
        {
            return self.fill_window(r, color);
        }
        if let Some(clip) = self.clip {
            let right = area.right().min(clip.right());
            area.x = area.x.max(clip.x);
            area.w = right - area.x;
        }
        if let Some(path) = rounded(self.scaled(area), radius * self.scale) {
            self.pixmap.fill_path(
                &path,
                &solid(color),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    fn stroke(&mut self, area: Rect, radius: f32, width: f32, color: Color) {
        if let Some(path) = rounded(self.scaled(area), radius * self.scale) {
            let stroke = Stroke {
                width: width * self.scale,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &solid(color), &stroke, Transform::identity(), None);
        }
    }

    fn line(&mut self, points: &[(f32, f32)], width: f32, color: Color) {
        let mut path = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            let (x, y) = (x * self.scale, y * self.scale);
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        if let Some(path) = path.finish() {
            let stroke = Stroke {
                width: width * self.scale,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &solid(color), &stroke, Transform::identity(), None);
        }
    }

    fn text_width(&mut self, text: &str, font: Font) -> f32 {
        let (size, bold) = font.metrics(self.text);
        let glyphs = self.place(text, size * self.scale, bold, &[]);
        glyphs.last().map_or(0.0, |g| g.x + g.advance) / self.scale
    }

    fn text(
        &mut self,
        text: &str,
        font: Font,
        area: Rect,
        color: Color,
        marked: &[usize],
        mark: Color,
    ) {
        let (size, bold) = font.metrics(self.text);
        let size = size * self.scale;
        let target = self.scaled(area);
        let mut glyphs = self.place(text, size, bold, marked);
        let width = glyphs.last().map_or(0.0, |g| g.x + g.advance);
        if width > target.w + 0.5 {
            let dots = self.place("…", size, bold, &[]);
            let room = target.w - dots[0].advance;
            let keep = glyphs
                .iter()
                .take_while(|g| g.x + g.advance <= room)
                .count();
            glyphs.truncate(keep);
            let x = glyphs.last().map_or(0.0, |g| g.x + g.advance);
            glyphs.extend(dots.into_iter().map(|g| Placed { x: g.x + x, ..g }));
        }

        let (ascent, descent) = {
            let font = &self.fonts.regular;
            let scaled = font.as_scaled(px_scale(font, size));
            (scaled.ascent(), scaled.descent())
        };
        let baseline = (target.y + target.h / 2.0 + (ascent + descent) / 2.0).round();
        let clip = self.clip.map(|c| self.scaled(c));
        for glyph in glyphs {
            let x = target.x + glyph.x;
            if x > self.pixmap.width() as f32 || clip.is_some_and(|c| x > c.right()) {
                break;
            }
            let font = self.fonts.face(glyph.face);
            let outline = font.outline_glyph(
                glyph
                    .id
                    .with_scale_and_position(px_scale(font, size), point(x, baseline)),
            );
            let Some(outline) = outline else { continue };
            let bounds = outline.px_bounds();
            if clip.is_some_and(|c| bounds.max.x < c.x) {
                continue;
            }
            let ink = if glyph.marked { mark } else { color };
            outline.draw(|dx, dy, coverage| {
                let (px, py) = (
                    bounds.min.x as i32 + dx as i32,
                    bounds.min.y as i32 + dy as i32,
                );
                if clip.is_none_or(|c| (px as f32) >= c.x - 0.5 && (px as f32) < c.right()) {
                    self.blend(px, py, ink, coverage);
                }
            });
        }
    }

    fn image(&mut self, image: &Image, area: Rect) {
        let Some(source) = PixmapRef::from_bytes(&image.pixels, image.width, image.height) else {
            return;
        };
        let target = image.placed(self.scaled(area));
        let transform = Transform::from_row(
            target.w / image.width as f32,
            0.0,
            0.0,
            target.h / image.height as f32,
            target.x,
            target.y,
        );
        let paint = PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        self.pixmap
            .draw_pixmap(0, 0, source, &paint, transform, None);
    }

    fn clip(&mut self, area: Option<Rect>) {
        self.clip = area;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::config::{Config, Position, Store};
    use crate::app::launcher::Launcher;
    use crate::app::model::{Key, Mods};
    use crate::app::testing::{FakeHost, apps, temp_dir};
    use crate::app::{paint, theme};

    #[test]
    fn the_window_is_filled_as_if_it_were_blended() {
        let mut fonts = Fonts::load("").unwrap();
        let color = Color::rgba(0x1D1E24, 247);
        let area = Rect::new(0.0, 0.0, 60.0, 80.0);
        let mut quick = Pixmap::new(60, 80).unwrap();
        let mut canvas = SkiaCanvas {
            pixmap: &mut quick,
            fonts: &mut fonts,
            scale: 1.0,
            text: 13.0,
            clip: None,
        };
        canvas.fill(area, 12.0, color);
        let mut blended = Pixmap::new(60, 80).unwrap();
        let path = rounded(area, 12.0).unwrap();
        let still = Transform::identity();
        blended.fill_path(&path, &solid(color), FillRule::Winding, still, None);
        let same = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
        assert!(quick.data().iter().zip(blended.data()).all(same));
    }

    #[test]
    fn family_names_are_not_read_as_patterns() {
        assert_eq!(pattern(""), "sans-serif");
        assert_eq!(pattern("Fira Code"), "Fira Code");
        assert_eq!(pattern("M+ 1p:bold,x-y"), "M+ 1p\\:bold\\,x\\-y");
    }

    /// Writes pictures of the launcher when `SANLY_SNAPSHOT_DIR` is set.
    #[test]
    fn snapshots() {
        let Some(out) = std::env::var_os("SANLY_SNAPSHOT_DIR").map(PathBuf::from) else {
            return;
        };
        let cases: [(&str, &str, bool, Position, u32, bool); 9] = [
            ("apps-bottom-dark", "fi", true, Position::Bottom, 12, false),
            (
                "calc-top-light",
                "2^10 + 5",
                false,
                Position::Top,
                24,
                false,
            ),
            (
                "date-bottom-dark-r32",
                "bs",
                true,
                Position::Bottom,
                32,
                false,
            ),
            ("actions-top-dark-r0", "term", true, Position::Top, 0, true),
            (
                "settings-top-light",
                "settings",
                false,
                Position::Top,
                12,
                false,
            ),
            ("empty-bottom-dark", "", true, Position::Bottom, 12, false),
            (
                "files-bottom-dark",
                "~/do",
                true,
                Position::Bottom,
                12,
                false,
            ),
            ("media-top-light", "track", false, Position::Top, 12, false),
            (
                "armed-bottom-dark",
                "restart",
                true,
                Position::Bottom,
                12,
                false,
            ),
        ];
        for (name, query, dark, position, radius, actions) in cases {
            let dir = temp_dir(name);
            let config = Config {
                setup_done: true,
                position,
                corner_radius: radius,
                // One picture in a chosen family.
                font: if actions { "Noto Serif" } else { "" }.into(),
                ..Config::default()
            };
            Store::new(&dir).save(&config);
            let mut launcher = Launcher::new(&dir, Box::new(FakeHost));
            let mut list = apps(&[
                "Firefox",
                "Files",
                "Terminal",
                "Visual Studio Code",
                "Image Viewer",
            ]);
            list[0].detail = "Web Browser".into();
            list[1].detail = "Access and organise files".into();
            launcher.set_apps(list);
            launcher.show();
            launcher.type_text(query);
            if ["settings", "restart"].contains(&query) {
                launcher.key(Key::Enter, Mods::default());
            }
            if actions {
                launcher.key(Key::Tab, Mods::default());
            }
            let scale = 1.0;
            let mut fonts = Fonts::load(&launcher.config.font).unwrap();
            let layout = launcher.layout();
            let mut pixmap = Pixmap::new(680, layout.height as u32).unwrap();
            let palette = theme::palette(&theme::SCHEMES[0], dark, Some(theme::BRAND), 100);
            paint::paint(
                &mut SkiaCanvas {
                    pixmap: &mut pixmap,
                    fonts: &mut fonts,
                    scale,
                    text: launcher.config.font_size as f32,
                    clip: None,
                },
                &launcher,
                &palette,
            );
            pixmap.save_png(out.join(format!("{name}.png"))).unwrap();
        }
    }
}
