//! Drawing with Direct2D and DirectWrite into a bitmap with transparency,
//! which becomes the window's picture.

use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::Vector2;

use crate::app::launcher::Launcher;
use crate::app::layout::{Layout, Rect, WIDTH};
use crate::app::model::Image;
use crate::app::paint::{self, Canvas, Font};
use crate::app::theme::{Color, Palette};

fn color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0,
    }
}

fn d2d(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

/// The memory the window's picture is drawn into.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    /// Where the pixels are; the snapshot test reads them.
    #[cfg_attr(not(test), allow(dead_code))]
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Surface {
    fn new(width: i32, height: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: rows run from the top.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `info` describes the bitmap and `bits` receives its memory,
        // which lives as long as the bitmap held here.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(dc);
                    return Err(error);
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    /// The pixels as blue, green, red and alpha, premultiplied.
    #[cfg(test)]
    fn pixels(&self) -> &[u8] {
        // SAFETY: the bitmap holds `width * height` pixels of four bytes.
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: both objects were made here and are not used again.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Resources {
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    /// Pictures already handed to Direct2D, by image id.
    bitmaps: HashMap<u64, ID2D1Bitmap>,
}

/// Windows 11 has a variable Segoe made for text on screen.
const SYSTEM_FONTS: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];

pub struct Renderer {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    formats: HashMap<Font, IDWriteTextFormat>,
    /// The family and size the formats were made for.
    made_for: (String, u32),
    round: ID2D1StrokeStyle,
    resources: Option<Resources>,
    surface: Option<Surface>,
}

impl Renderer {
    pub fn new() -> Result<Self> {
        // SAFETY: plain factory creation on the UI thread, which alone uses them.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    ..Default::default()
                },
                None,
            )?;

            Ok(Self {
                factory,
                dwrite,
                formats: HashMap::new(),
                made_for: (String::new(), 0),
                round,
                resources: None,
                surface: None,
            })
        }
    }

    /// Whether a family of this name is installed.
    fn installed(&self, family: &str) -> bool {
        let mut collection = None;
        let (mut index, mut exists) = (0, false.into());
        // SAFETY: the out values are locals, and the name outlives the call.
        unsafe {
            if self
                .dwrite
                .GetSystemFontCollection(&mut collection, false)
                .is_err()
            {
                return false;
            }
            collection.is_some_and(|collection| {
                let name = HSTRING::from(family);
                collection
                    .FindFamilyName(&name, &mut index, &mut exists)
                    .is_ok()
                    && exists.as_bool()
            })
        }
    }

    /// Makes the text formats for `family` (empty for the system's own) with
    /// result names of `size`.
    fn use_font(&mut self, family: &str, size: u32) -> Result<()> {
        if self.made_for.1 == size && self.made_for.0 == family {
            return Ok(());
        }
        let name = [family]
            .into_iter()
            .chain(SYSTEM_FONTS)
            .find(|name| !name.is_empty() && self.installed(name))
            .unwrap_or("Segoe UI");
        let name = HSTRING::from(name);
        self.formats.clear();
        for font in [
            Font::Query,
            Font::Title,
            Font::Subtitle,
            Font::Section,
            Font::Hint,
            Font::Key,
        ] {
            let (points, bold) = font.metrics(size as f32);
            // SAFETY: the factory and strings are valid for these calls.
            unsafe {
                let format = self.dwrite.CreateTextFormat(
                    &name,
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    points,
                    w!("en-us"),
                )?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                format.SetTrimming(&trimming, &ellipsis)?;
                self.formats.insert(font, format);
            }
        }
        self.made_for = (family.into(), size);
        Ok(())
    }

    fn resources(&self) -> Result<Resources> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            // Drawing in software keeps the graphics driver out of memory.
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        // SAFETY: the properties are complete and outlive the calls.
        unsafe {
            let target = self.factory.CreateDCRenderTarget(&properties)?;
            // Text cannot use coloured fringes over transparent pixels.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Resources {
                target,
                brush,
                bitmaps: HashMap::new(),
            })
        }
    }

    /// Draws the launcher at `scale` device pixels per logical pixel.
    pub fn render(&mut self, launcher: &Launcher, palette: &Palette, scale: f32) -> Result<Layout> {
        self.use_font(&launcher.config.font, launcher.config.font_size)?;
        let width = (WIDTH * scale).round() as i32;
        let height = (launcher.layout().height * scale).round() as i32;
        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.width != width || s.height != height)
        {
            self.surface = None;
            self.surface = Some(Surface::new(width, height)?);
        }
        let mut resources = match self.resources.take() {
            Some(resources) => resources,
            None => self.resources()?,
        };
        let dc = self.surface.as_ref().map(|s| s.dc).unwrap_or_default();
        let area = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // SAFETY: the DC and its bitmap live in `self.surface` while drawing,
        // and every draw is between BeginDraw and EndDraw.
        let (layout, ended) = unsafe {
            resources.target.BindDC(dc, &area)?;
            resources.target.SetDpi(96.0 * scale, 96.0 * scale);
            resources.target.BeginDraw();
            resources.target.Clear(Some(&D2D1_COLOR_F::default()));
            let layout = paint::paint(
                &mut Direct {
                    renderer: self,
                    resources: &mut resources,
                },
                launcher,
                palette,
            );
            (layout, resources.target.EndDraw(None, None))
        };
        // A lost device is rebuilt on the next frame.
        if ended.is_ok() {
            self.resources = Some(resources);
        }
        ended?;
        Ok(layout)
    }

    /// Shows the last frame with its top left corner at `(x, y)`.
    pub fn present(&self, window: HWND, x: i32, y: i32) -> Result<()> {
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let position = POINT { x, y };
        let size = SIZE {
            cx: surface.width,
            cy: surface.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: every pointer is to a local that outlives the call.
        unsafe {
            UpdateLayeredWindow(
                window,
                None,
                Some(&position),
                Some(&size),
                Some(surface.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    /// Frees the picture while the launcher is hidden.
    pub fn release(&mut self) {
        self.surface = None;
        self.resources = None;
    }

    fn text_layout(
        &self,
        text: &[u16],
        font: Font,
        width: f32,
        height: f32,
    ) -> Option<IDWriteTextLayout> {
        // SAFETY: the text and format are valid for the call.
        unsafe {
            self.dwrite
                .CreateTextLayout(text, &self.formats[&font], width.max(0.0), height)
                .ok()
        }
    }
}

/// One frame being drawn.
struct Direct<'a> {
    renderer: &'a Renderer,
    resources: &'a mut Resources,
}

impl Direct<'_> {
    fn brush(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: the brush belongs to the target being drawn on.
        unsafe { self.resources.brush.SetColor(&color(c)) };
        &self.resources.brush
    }
}

impl Canvas for Direct<'_> {
    fn fill(&mut self, area: Rect, radius: f32, c: Color) {
        let target = &self.resources.target;
        let brush = self.brush(c);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            if radius > 0.0 {
                let shape = D2D1_ROUNDED_RECT {
                    rect: d2d(area),
                    radiusX: radius,
                    radiusY: radius,
                };
                target.FillRoundedRectangle(&shape, brush);
            } else {
                target.FillRectangle(&d2d(area), brush);
            }
        }
    }

    fn stroke(&mut self, area: Rect, radius: f32, width: f32, c: Color) {
        let shape = D2D1_ROUNDED_RECT {
            rect: d2d(area),
            radiusX: radius,
            radiusY: radius,
        };
        let brush = self.brush(c);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.resources
                .target
                .DrawRoundedRectangle(&shape, brush, width, None)
        };
    }

    fn line(&mut self, points: &[(f32, f32)], width: f32, c: Color) {
        let brush = self.brush(c);
        for pair in points.windows(2) {
            let point = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
            // SAFETY: called between BeginDraw and EndDraw.
            unsafe {
                self.resources.target.DrawLine(
                    point(pair[0]),
                    point(pair[1]),
                    brush,
                    width,
                    &self.renderer.round,
                );
            }
        }
    }

    fn text_width(&mut self, text: &str, font: Font) -> f32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let Some(layout) = self.renderer.text_layout(&text, font, 100_000.0, 100.0) else {
            return 0.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid place for the answer.
        match unsafe { layout.GetMetrics(&mut metrics) } {
            Ok(()) => metrics.widthIncludingTrailingWhitespace,
            Err(_) => 0.0,
        }
    }

    fn text(
        &mut self,
        text: &str,
        font: Font,
        area: Rect,
        c: Color,
        marked: &[usize],
        mark: Color,
    ) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let Some(layout) = self.renderer.text_layout(&wide, font, area.w, area.h) else {
            return;
        };
        if !marked.is_empty() {
            // SAFETY: the ranges lie within the laid out text.
            unsafe {
                let Ok(accent) = self
                    .resources
                    .target
                    .CreateSolidColorBrush(&color(mark), None)
                    .and_then(|brush| brush.cast::<windows::core::IUnknown>())
                else {
                    return;
                };
                let mut at = 0;
                for (i, ch) in text.chars().enumerate() {
                    let length = ch.len_utf16() as u32;
                    if marked.contains(&i) {
                        let range = DWRITE_TEXT_RANGE {
                            startPosition: at,
                            length,
                        };
                        let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
                        let _ = layout.SetDrawingEffect(&accent, range);
                    }
                    at += length;
                }
            }
        }
        let brush = self.brush(c);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.resources.target.DrawTextLayout(
                Vector2 {
                    X: area.x,
                    Y: area.y,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    fn image(&mut self, image: &Image, area: Rect) {
        let bitmap = match self.resources.bitmaps.get(&image.id) {
            Some(bitmap) => bitmap.clone(),
            None => {
                let size = D2D_SIZE_U {
                    width: image.width,
                    height: image.height,
                };
                let properties = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                // SAFETY: `pixels` holds `height` rows of `width` BGRA pixels.
                let made = unsafe {
                    self.resources.target.CreateBitmap(
                        size,
                        Some(image.pixels.as_ptr().cast()),
                        image.width * 4,
                        &properties,
                    )
                };
                let Ok(bitmap) = made else { return };
                self.resources.bitmaps.insert(image.id, bitmap.clone());
                bitmap
            }
        };
        let (mut dpi, mut unused) = (0.0, 0.0);
        // SAFETY: both are places for the answer.
        unsafe { self.resources.target.GetDpi(&mut dpi, &mut unused) };
        let scale = dpi / 96.0;
        let at = image.placed(Rect::new(
            area.x * scale,
            area.y * scale,
            area.w * scale,
            area.h * scale,
        ));
        let to = Rect::new(at.x / scale, at.y / scale, at.w / scale, at.h / scale);
        // SAFETY: called between BeginDraw and EndDraw.
        unsafe {
            self.resources.target.DrawBitmap(
                &bitmap,
                Some(&d2d(to)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    fn clip(&mut self, area: Option<Rect>) {
        // SAFETY: the launcher pairs each clip with one removal.
        unsafe {
            match area {
                Some(area) => self
                    .resources
                    .target
                    .PushAxisAlignedClip(&d2d(area), D2D1_ANTIALIAS_MODE_ALIASED),
                None => self.resources.target.PopAxisAlignedClip(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    use super::*;
    use crate::app::config::{Config, Position, Store};
    use crate::app::model::{Host, Key, Mods};
    use crate::app::testing::{FakeHost, apps, temp_dir};
    use crate::app::theme;
    use crate::win::system::WindowsHost;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        !crc
    }

    /// An uncompressed PNG of premultiplied BGRA pixels.
    fn png(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
        let mut rows = Vec::new();
        for row in bgra.chunks(width as usize * 4) {
            rows.push(0);
            for p in row.chunks(4) {
                let a = u32::from(p[3]).max(1);
                let straight = |c: u8| (u32::from(c) * 255 / a).min(255) as u8;
                rows.extend([straight(p[2]), straight(p[1]), straight(p[0]), p[3]]);
            }
        }
        let mut zlib = vec![0x78, 0x01];
        let count = rows.chunks(65_535).count();
        for (i, block) in rows.chunks(65_535).enumerate() {
            zlib.push(u8::from(i + 1 == count));
            zlib.extend((block.len() as u16).to_le_bytes());
            zlib.extend((!(block.len() as u16)).to_le_bytes());
            zlib.extend(block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in &rows {
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        zlib.extend(((b << 16) | a).to_be_bytes());

        let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
        let mut chunk = |name: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let body = [name, data].concat();
            out.extend(&body);
            out.extend(crc32(&body).to_be_bytes());
        };
        let header = [
            &width.to_be_bytes()[..],
            &height.to_be_bytes(),
            &[8, 6, 0, 0, 0],
        ]
        .concat();
        chunk(b"IHDR", &header);
        chunk(b"IDAT", &zlib);
        chunk(b"IEND", &[]);
        out
    }

    /// Writes pictures of the launcher when `SANLY_SNAPSHOT_DIR` is set.
    #[test]
    fn snapshots() {
        let Some(out) = std::env::var_os("SANLY_SNAPSHOT_DIR").map(PathBuf::from) else {
            return;
        };
        let cases: [(&str, &str, bool, Position, u32); 3] = [
            ("win-apps-bottom-dark", "fi", true, Position::Bottom, 16),
            ("win-calc-top-light", "2^10 + 5", false, Position::Top, 32),
            ("win-settings-light-r0", "settings", false, Position::Top, 0),
        ];
        let mut renderer = Renderer::new().unwrap();
        for (name, query, dark, position, radius) in cases {
            let dir = temp_dir(name);
            let config = Config {
                setup_done: true,
                position,
                corner_radius: radius,
                ..Config::default()
            };
            Store::new(&dir).save(&config);
            let mut launcher = Launcher::new(&dir, Box::new(FakeHost));
            launcher.set_apps(apps(&[
                "Firefox",
                "Files",
                "Terminal",
                "Visual Studio Code",
            ]));
            launcher.show();
            launcher.type_text(query);
            if query == "settings" {
                launcher.key(Key::Enter, Mods::default());
            }
            let palette = theme::palette(&theme::SCHEMES[0], dark, Some(theme::BRAND), 100);
            renderer.render(&launcher, &palette, 1.0).unwrap();
            save(&renderer, &out, name);
        }
    }

    fn save(renderer: &Renderer, out: &Path, name: &str) {
        let surface = renderer.surface.as_ref().unwrap();
        let picture = png(
            surface.width as u32,
            surface.height as u32,
            surface.pixels(),
        );
        std::fs::write(out.join(format!("{name}.png")), picture).unwrap();
    }

    /// Reads the real font list, and draws with families from it at the
    /// smallest and largest sizes.
    #[test]
    fn snapshots_of_fonts() {
        let Some(out) = std::env::var_os("SANLY_SNAPSHOT_DIR").map(PathBuf::from) else {
            return;
        };
        let fonts = WindowsHost.fonts();
        println!("{} font families", fonts.len());
        assert!(fonts.iter().any(|f| f == "Segoe UI"));
        let mut renderer = Renderer::new().unwrap();
        for (name, font, size, picking) in [
            ("win-font-consolas-10", "Consolas", 10, false),
            ("win-font-georgia-18", "Georgia", 18, false),
            ("win-font-list", "", 13, true),
        ] {
            let dir = temp_dir(name);
            let config = Config {
                setup_done: true,
                position: Position::Top,
                font: font.into(),
                font_size: size,
                ..Config::default()
            };
            Store::new(&dir).save(&config);
            let mut launcher = Launcher::new(&dir, Box::new(WindowsHost));
            launcher.set_apps(apps(&["Firefox", "Files", "Terminal"]));
            launcher.show();
            if picking {
                for text in ["sanly settings", "font"] {
                    launcher.type_text(text);
                    launcher.key(Key::Enter, Mods::default());
                }
            } else {
                launcher.type_text("fi");
            }
            let palette = theme::palette(&theme::SCHEMES[0], true, Some(theme::BRAND), 100);
            renderer.render(&launcher, &palette, 1.25).unwrap();
            save(&renderer, &out, name);
        }
    }

    /// Reads the real Start menu and draws some of the apps Windows ships,
    /// to check their names and icons.
    #[test]
    fn snapshots_of_installed_apps() {
        let Some(out) = std::env::var_os("SANLY_SNAPSHOT_DIR").map(PathBuf::from) else {
            return;
        };
        // SAFETY: once, on this test's own thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let started = std::time::Instant::now();
        let mut found = Vec::new();
        super::super::apps::scan(&mut Default::default(), 35, &mut |apps| {
            println!(
                "{} apps, {} with icons, {} with paths, after {:?}",
                apps.len(),
                apps.iter().filter(|a| a.icon.is_some()).count(),
                apps.iter().filter(|a| a.path.is_some()).count(),
                started.elapsed()
            );
            found = apps;
        })
        .unwrap();
        let mut renderer = Renderer::new().unwrap();
        for query in ["chrome", "excel", "calc", "explorer"] {
            let dir = temp_dir(&format!("installed-{query}"));
            let config = Config {
                setup_done: true,
                position: Position::Top,
                max_results: 3,
                ..Config::default()
            };
            Store::new(&dir).save(&config);
            let mut launcher = Launcher::new(&dir, Box::new(FakeHost));
            launcher.set_apps(found.clone());
            launcher.show();
            launcher.type_text(query);
            let palette = theme::palette(&theme::SCHEMES[0], true, Some(theme::BRAND), 100);
            renderer.render(&launcher, &palette, 1.25).unwrap();
            save(&renderer, &out, &format!("win-installed-{query}"));
        }
    }
}
