//! Draws the launcher through a `Canvas`, so both platforms look the same.

use super::launcher::Launcher;
use super::layout::{Entry, Layout, Metrics, Rect, WIDTH};
use super::model::{Glyph, Icon, Image, Item};
use super::theme::{Color, Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    /// The search box.
    Query,
    Title,
    Subtitle,
    /// Section titles.
    Section,
    Hint,
    Key,
}

impl Font {
    /// Size in logical pixels when a result's name is `base`, and whether it
    /// is bold.
    pub fn metrics(self, base: f32) -> (f32, bool) {
        match self {
            Font::Query => (base + 4.0, false),
            Font::Title => (base, false),
            Font::Subtitle => (base - 2.0, false),
            Font::Section => (base - 2.0, true),
            Font::Hint => (base - 2.0, false),
            Font::Key => (base - 3.0, false),
        }
    }
}

pub trait Canvas {
    fn fill(&mut self, area: Rect, radius: f32, color: Color);
    fn stroke(&mut self, area: Rect, radius: f32, width: f32, color: Color);
    fn line(&mut self, points: &[(f32, f32)], width: f32, color: Color);
    fn text_width(&mut self, text: &str, font: Font) -> f32;
    /// One line, centred vertically in `area` and cut with an ellipsis when too
    /// wide. The `marked` characters are drawn bold, in `mark`.
    fn text(
        &mut self,
        text: &str,
        font: Font,
        area: Rect,
        color: Color,
        marked: &[usize],
        mark: Color,
    );
    fn image(&mut self, image: &Image, area: Rect);
    /// Limits drawing to `area`, until called with `None`.
    fn clip(&mut self, area: Option<Rect>);
}

fn plain(canvas: &mut dyn Canvas, text: &str, font: Font, area: Rect, color: Color) {
    canvas.text(text, font, area, color, &[], color);
}

/// Text ending at `right`; returns where it starts.
fn ending_at(
    canvas: &mut dyn Canvas,
    text: &str,
    font: Font,
    right: f32,
    y: f32,
    h: f32,
    color: Color,
) -> f32 {
    let w = canvas.text_width(text, font).ceil() + 1.0;
    plain(canvas, text, font, Rect::new(right - w, y, w, h), color);
    right - w
}

fn keycap(
    canvas: &mut dyn Canvas,
    p: &Palette,
    label: &str,
    right: f32,
    mid: f32,
    m: Metrics,
) -> f32 {
    let w = canvas.text_width(label, Font::Key).ceil() + 12.0;
    let cap = Rect::new(right - w, mid - m.scaled(8.5), w, m.scaled(17.0));
    canvas.fill(cap, 4.0, p.keycap);
    canvas.stroke(cap.inset(0.5), 3.5, 1.0, p.border);
    plain(
        canvas,
        label,
        Font::Key,
        Rect::new(cap.x + 6.0, cap.y, w - 6.0, cap.h),
        p.icon,
    );
    cap.x
}

/// A small arrow centred on `(x, y)`, pointing toward `(dx, dy)`.
fn arrow(canvas: &mut dyn Canvas, x: f32, y: f32, (dx, dy): (f32, f32), color: Color) {
    let tip = (x + 4.5 * dx, y + 4.5 * dy);
    canvas.line(&[(x - 4.5 * dx, y - 4.5 * dy), tip], 1.3, color);
    // The head's two ends sit back from the tip and to either side of the shaft.
    let back = (tip.0 - 3.0 * dx, tip.1 - 3.0 * dy);
    let side = (3.0 * dy, 3.0 * dx);
    canvas.line(
        &[
            (back.0 + side.0, back.1 + side.1),
            tip,
            (back.0 - side.0, back.1 - side.1),
        ],
        1.3,
        color,
    );
}

const UP_DOWN: &[(f32, f32)] = &[(0.0, -1.0), (0.0, 1.0)];
const LEFT_RIGHT: &[(f32, f32)] = &[(-1.0, 0.0), (1.0, 0.0)];
const ARROW_W: f32 = 10.0;
const HINT_GAP: f32 = 14.0;

/// What the keys do: arrow keys drawn, then words.
type Hints<'a> = &'a [(&'static [(f32, f32)], &'static str)];

fn hints_width(canvas: &mut dyn Canvas, hints: Hints) -> f32 {
    hints
        .iter()
        .map(|(arrows, label)| {
            let lead = if arrows.is_empty() {
                0.0
            } else {
                arrows.len() as f32 * ARROW_W + 3.0
            };
            lead + canvas.text_width(label, Font::Hint).ceil() + HINT_GAP
        })
        .sum::<f32>()
        - HINT_GAP
}

fn draw_hints(canvas: &mut dyn Canvas, hints: Hints, mut x: f32, y: f32, h: f32, color: Color) {
    for (arrows, label) in hints {
        for &toward in *arrows {
            arrow(canvas, x + ARROW_W / 2.0, y + h / 2.0, toward, color);
            x += ARROW_W;
        }
        if !arrows.is_empty() {
            x += 3.0;
        }
        let w = canvas.text_width(label, Font::Hint).ceil() + 1.0;
        plain(canvas, label, Font::Hint, Rect::new(x, y, w, h), color);
        x += w - 1.0 + HINT_GAP;
    }
}

fn draw_input(
    canvas: &mut dyn Canvas,
    p: &Palette,
    launcher: &Launcher,
    layout: &Layout,
    radius: f32,
) {
    let m = layout.metrics;
    let (y, h) = (layout.input.y, m.input_h);
    let mid = y + h / 2.0;
    glyph(canvas, Glyph::Search, 30.0, mid, glyph_scale(m), p.subtext);

    let mut text_x = 52.0;
    if let Some(chip) = launcher.chip() {
        let label = format!("{chip} ›");
        let w = canvas.text_width(&label, Font::Hint).ceil() + 1.0;
        let (half, tall) = (m.scaled(11.0), m.scaled(22.0));
        canvas.fill(
            Rect::new(text_x, mid - half, w + 16.0, tall),
            radius.min(6.0),
            p.tile,
        );
        plain(
            canvas,
            &label,
            Font::Hint,
            Rect::new(text_x + 8.0, mid - half, w, tall),
            p.icon,
        );
        text_x += w + 26.0;
    }

    let mut hints = vec![(UP_DOWN, "move")];
    if launcher.in_settings() && !launcher.choosing_font() {
        hints.push((LEFT_RIGHT, "change"));
    }
    let escape = if launcher.has_back() {
        "Esc back"
    } else {
        "Esc close"
    };
    hints.push((&[], escape));
    let mut text_right = WIDTH - 20.0;
    if launcher.in_settings() || !launcher.items.is_empty() {
        let w = hints_width(canvas, &hints);
        // The query keeps most of the box; hints give way when it is narrow.
        if text_right - text_x - w > 260.0 {
            draw_hints(canvas, &hints, text_right - w, y, h, p.subtext);
            text_right -= w + 16.0;
        }
    }

    let box_w = text_right - text_x;
    let text = launcher.editor.text();
    let mut caret_x = text_x;
    if text.is_empty() {
        plain(
            canvas,
            launcher.placeholder(),
            Font::Query,
            Rect::new(text_x + 5.0, y, box_w, h),
            p.subtext,
        );
    } else {
        let (caret, anchor) = launcher.editor.caret();
        let prefix = |canvas: &mut dyn Canvas, n: usize| {
            let head: String = text.chars().take(n).collect();
            canvas.text_width(&head, Font::Query)
        };
        let caret_at = prefix(canvas, caret);
        // Keep the cursor in view when the text is wider than the box.
        let offset = (caret_at - box_w + 2.0).max(0.0);
        let origin = text_x - offset;
        canvas.clip(Some(Rect::new(text_x - 1.0, y, box_w + 2.0, h)));
        if anchor != caret {
            let anchor_at = prefix(canvas, anchor);
            let area = Rect::new(
                origin + caret_at.min(anchor_at),
                mid - m.scaled(12.0),
                (caret_at - anchor_at).abs(),
                m.scaled(24.0),
            );
            canvas.fill(area, 2.0, p.selection);
        }
        plain(
            canvas,
            &text,
            Font::Query,
            Rect::new(origin, y, 100_000.0, h),
            p.text,
        );
        canvas.clip(None);
        caret_x = origin + caret_at;
    }
    let caret = Rect::new(caret_x, mid - m.scaled(11.0), 1.5, m.scaled(22.0));
    canvas.fill(caret, 0.0, p.accent);
}

/// Our icons are drawn for text of size 13, and follow it within reason.
fn glyph_scale(m: Metrics) -> f32 {
    m.scaled(0.95).clamp(0.75, 1.3)
}

fn draw_icon(
    canvas: &mut dyn Canvas,
    p: &Palette,
    item: &Item,
    area: Rect,
    radius: f32,
    m: Metrics,
) {
    let (cx, cy) = area.center();
    match &item.icon {
        Icon::Image(image) => canvas.image(image, area),
        Icon::Glyph(which) => {
            canvas.fill(area, radius, p.tile);
            glyph(canvas, *which, cx, cy, glyph_scale(m), p.icon);
        }
        Icon::Letter(letter) => {
            canvas.fill(area, radius, p.tile);
            let letter = letter.to_string();
            let w = canvas.text_width(&letter, Font::Query);
            plain(
                canvas,
                &letter,
                Font::Query,
                Rect::new(cx - w / 2.0, area.y, w + 2.0, area.h),
                p.subtext,
            );
        }
    }
}

struct RowState {
    selected: bool,
    armed: bool,
    settings: bool,
}

fn draw_row(
    canvas: &mut dyn Canvas,
    p: &Palette,
    item: &Item,
    area: Rect,
    radius: f32,
    state: RowState,
    m: Metrics,
) {
    let h = m.row_h;
    let mid = area.y + h / 2.0;
    let row_radius = (radius * 0.5).min(8.0);
    if state.selected {
        let (back, bar) = if state.armed {
            (p.armed, p.warning)
        } else {
            (p.selected, p.accent)
        };
        canvas.fill(
            Rect::new(area.x, area.y + 1.0, area.w, area.h - 2.0),
            row_radius,
            back,
        );
        canvas.fill(
            Rect::new(area.x + 3.0, mid - m.scaled(7.0), 3.0, m.scaled(14.0)),
            row_radius.min(1.5),
            bar,
        );
    }
    let icon = Rect::new(area.x + 12.0, mid - m.icon / 2.0, m.icon, m.icon);
    draw_icon(canvas, p, item, icon, row_radius, m);

    // The hint and value at the end of the row, from the right.
    let mut right = area.right() - 14.0;
    if state.selected && state.armed {
        right = keycap(canvas, p, "Enter", right, mid, m) - 6.0;
        right = ending_at(
            canvas,
            "Press again",
            Font::Hint,
            right,
            area.y,
            h,
            p.warning,
        ) - 14.0;
    } else if state.selected && !item.verb.is_empty() && (!state.settings || item.value.is_empty())
    {
        if item.has_actions {
            right = keycap(canvas, p, "Tab", right, mid, m) - 6.0;
            let tab = if item.browse.is_some() {
                "Browse"
            } else {
                "Actions"
            };
            right = ending_at(canvas, tab, Font::Hint, right, area.y, h, p.icon) - 14.0;
        }
        right = keycap(canvas, p, "Enter", right, mid, m) - 6.0;
        right = ending_at(canvas, item.verb, Font::Hint, right, area.y, h, p.icon) - 14.0;
    }
    if !item.value.is_empty() {
        if state.selected {
            right = ending_at(canvas, "›", Font::Query, right, area.y - 1.0, h, p.subtext) - 10.0;
        }
        right = ending_at(canvas, &item.value, Font::Title, right, area.y, h, p.text) - 10.0;
        if state.selected {
            right = ending_at(canvas, "‹", Font::Query, right, area.y - 1.0, h, p.subtext) - 14.0;
        }
    }

    let x = icon.right() + 14.0;
    let w = (right - x).max(40.0);
    let title_top = if item.subtitle.is_empty() { 10.0 } else { 18.0 };
    let title = Rect::new(x, mid - m.scaled(title_top), w, m.scaled(20.0));
    canvas.text(
        &item.title,
        Font::Title,
        title,
        p.text,
        &item.matched,
        p.match_text,
    );
    if !item.subtitle.is_empty() {
        plain(
            canvas,
            &item.subtitle,
            Font::Subtitle,
            Rect::new(x, mid + m.scaled(1.0), w, m.scaled(16.0)),
            p.subtext,
        );
    }
}

/// Draws the whole window, which must be cleared to transparent first.
pub fn paint(canvas: &mut dyn Canvas, launcher: &Launcher, p: &Palette) -> Layout {
    let layout = launcher.layout();
    let m = layout.metrics;
    let radius = (launcher.config.corner_radius as f32).min(layout.height / 2.0);
    let window = Rect::new(0.0, 0.0, WIDTH, layout.height);
    canvas.fill(window, radius, p.background);
    canvas.stroke(window.inset(0.5), (radius - 0.5).max(0.0), 1.0, p.border);
    draw_input(canvas, p, launcher, &layout, radius);
    if let Some(y) = layout.divider {
        canvas.fill(Rect::new(1.0, y, WIDTH - 2.0, 1.0), 0.0, p.divider);
    }

    let mut rows = 0;
    for &(entry, area) in &layout.entries {
        match entry {
            Entry::Header(title) => plain(
                canvas,
                title,
                Font::Section,
                Rect::new(
                    area.x + 12.0,
                    area.y + m.scaled(5.0),
                    area.w - 12.0,
                    area.h - m.scaled(5.0),
                ),
                p.subtext,
            ),
            Entry::Row(i) => {
                rows += 1;
                let state = RowState {
                    selected: i == launcher.selected,
                    armed: launcher.armed == Some(i),
                    settings: launcher.in_settings(),
                };
                draw_row(canvas, p, &launcher.items[i], area, radius, state, m);
            }
        }
    }

    let count = launcher.items.len();
    if count > rows
        && let (Some((_, first)), Some((_, last))) = (layout.entries.first(), layout.entries.last())
    {
        let track = last.bottom() - first.y;
        let thumb = (track * rows as f32 / count as f32).max(24.0);
        let progress = launcher.scroll as f32 / (count - rows) as f32;
        // The list runs upward from a box at the bottom.
        let progress = if launcher.downward() {
            progress
        } else {
            1.0 - progress
        };
        let y = first.y + (track - thumb) * progress.clamp(0.0, 1.0);
        canvas.fill(Rect::new(WIDTH - 5.5, y, 2.5, thumb), 1.25, p.border);
    }
    layout
}

/// Points along an ellipse, from `from` to `to` degrees, clockwise from the right.
fn arc(cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    const STEPS: usize = 24;
    (0..=STEPS)
        .map(|i| {
            let angle = (from + (to - from) * i as f32 / STEPS as f32).to_radians();
            (cx + rx * angle.cos(), cy + ry * angle.sin())
        })
        .collect()
}

/// Our own line icons, about 18 pixels square at a scale `k` of 1, centred
/// on `(x, y)`.
fn glyph(canvas: &mut dyn Canvas, which: Glyph, x: f32, y: f32, k: f32, color: Color) {
    let weight = 1.6 * k.max(0.85);
    let line = |canvas: &mut dyn Canvas, points: &[(f32, f32)]| {
        let moved: Vec<_> = points
            .iter()
            .map(|&(px, py)| (x + px * k, y + py * k))
            .collect();
        canvas.line(&moved, weight, color);
    };
    let ring = |canvas: &mut dyn Canvas, cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32| {
        let points = arc(x + cx * k, y + cy * k, rx * k, ry * k, from, to);
        canvas.line(&points, weight, color);
    };
    let frame = |canvas: &mut dyn Canvas, l: f32, t: f32, w: f32, h: f32, r: f32| {
        let area = Rect::new(x + l * k, y + t * k, w * k, h * k);
        canvas.stroke(area, r * k, weight, color);
    };
    match which {
        Glyph::Search => {
            ring(canvas, -1.5, -1.5, 6.0, 6.0, 0.0, 360.0);
            line(canvas, &[(3.0, 3.0), (7.5, 7.5)]);
        }
        Glyph::Calculator => {
            frame(canvas, -7.0, -9.0, 14.0, 18.0, 2.5);
            line(canvas, &[(-3.5, -4.5), (3.5, -4.5)]);
            for (dx, dy) in [
                (-3.0, 0.5),
                (0.0, 0.5),
                (3.0, 0.5),
                (-3.0, 4.5),
                (0.0, 4.5),
                (3.0, 4.5),
            ] {
                line(canvas, &[(dx - 0.5, dy), (dx + 0.5, dy)]);
            }
        }
        Glyph::Convert => {
            line(canvas, &[(-7.0, -3.5), (7.0, -3.5)]);
            line(canvas, &[(3.5, -7.0), (7.0, -3.5), (3.5, 0.0)]);
            line(canvas, &[(7.0, 4.5), (-7.0, 4.5)]);
            line(canvas, &[(-3.5, 1.0), (-7.0, 4.5), (-3.5, 8.0)]);
        }
        Glyph::Calendar => {
            frame(canvas, -8.0, -7.0, 16.0, 15.0, 2.5);
            line(canvas, &[(-8.0, -2.0), (8.0, -2.0)]);
            line(canvas, &[(-4.0, -9.0), (-4.0, -5.0)]);
            line(canvas, &[(4.0, -9.0), (4.0, -5.0)]);
            line(canvas, &[(-4.0, 2.5), (-2.0, 2.5)]);
            line(canvas, &[(2.0, 2.5), (4.0, 2.5)]);
        }
        Glyph::Globe => {
            ring(canvas, 0.0, 0.0, 8.5, 8.5, 0.0, 360.0);
            ring(canvas, 0.0, 0.0, 3.8, 8.5, 0.0, 360.0);
            line(canvas, &[(-8.5, 0.0), (8.5, 0.0)]);
        }
        Glyph::Terminal => {
            frame(canvas, -9.0, -7.5, 18.0, 15.0, 2.5);
            line(canvas, &[(-5.5, -3.0), (-2.0, 0.0), (-5.5, 3.0)]);
            line(canvas, &[(0.0, 3.5), (5.0, 3.5)]);
        }
        Glyph::Lock => {
            frame(canvas, -6.5, -1.0, 13.0, 10.0, 2.0);
            line(canvas, &[(-4.0, -1.0), (-4.0, -4.0)]);
            ring(canvas, 0.0, -4.0, 4.0, 4.5, 180.0, 360.0);
            line(canvas, &[(4.0, -4.0), (4.0, -1.0)]);
            line(canvas, &[(0.0, 2.5), (0.0, 5.0)]);
        }
        Glyph::Sleep => {
            ring(canvas, 0.0, 0.0, 8.0, 8.0, 35.0, 270.0);
            ring(canvas, 5.7, -4.4, 5.7, 9.0, 90.0, 180.0);
        }
        Glyph::Restart => {
            ring(canvas, 0.0, 0.0, 7.5, 7.5, -60.0, 240.0);
            line(canvas, &[(-6.5, -8.5), (-3.8, -6.5), (-6.5, -3.5)]);
        }
        Glyph::Power => {
            ring(canvas, 0.0, 1.0, 7.5, 7.5, -55.0, 235.0);
            line(canvas, &[(0.0, -9.0), (0.0, 0.0)]);
        }
        Glyph::SignOut => {
            line(
                canvas,
                &[(1.0, -8.0), (-7.0, -8.0), (-7.0, 8.0), (1.0, 8.0)],
            );
            line(canvas, &[(-2.0, 0.0), (8.0, 0.0)]);
            line(canvas, &[(4.5, -3.5), (8.0, 0.0), (4.5, 3.5)]);
        }
        Glyph::Gear => {
            ring(canvas, 0.0, 0.0, 3.0, 3.0, 0.0, 360.0);
            ring(canvas, 0.0, 0.0, 6.5, 6.5, 0.0, 360.0);
            for step in 0..8 {
                let angle = (step as f32 * 45.0).to_radians();
                let (s, c) = angle.sin_cos();
                line(canvas, &[(6.5 * c, 6.5 * s), (9.0 * c, 9.0 * s)]);
            }
        }
        Glyph::Clipboard => {
            frame(canvas, -7.0, -7.0, 14.0, 16.0, 2.5);
            frame(canvas, -3.5, -9.0, 7.0, 4.0, 1.5);
            line(canvas, &[(-3.5, 0.0), (3.5, 0.0)]);
            line(canvas, &[(-3.5, 4.0), (1.5, 4.0)]);
        }
        Glyph::Process => line(
            canvas,
            &[
                (-9.0, 1.0),
                (-5.0, 1.0),
                (-2.0, -7.0),
                (2.0, 7.0),
                (5.0, -1.0),
                (9.0, -1.0),
            ],
        ),
        Glyph::Tool => {
            line(canvas, &[(-3.0, -6.0), (-8.5, 0.0), (-3.0, 6.0)]);
            line(canvas, &[(3.0, -6.0), (8.5, 0.0), (3.0, 6.0)]);
        }
        Glyph::Folder => line(
            canvas,
            &[
                (-8.5, -6.5),
                (-2.5, -6.5),
                (0.0, -4.0),
                (8.5, -4.0),
                (8.5, 7.0),
                (-8.5, 7.0),
                (-8.5, -6.5),
            ],
        ),
        Glyph::Copy => {
            frame(canvas, -3.0, -3.0, 11.0, 11.0, 2.0);
            line(
                canvas,
                &[
                    (-6.0, 4.0),
                    (-7.5, 3.0),
                    (-7.5, -7.5),
                    (3.0, -7.5),
                    (4.0, -6.0),
                ],
            );
        }
        Glyph::Open => {
            line(
                canvas,
                &[
                    (-1.0, -6.0),
                    (-7.0, -6.0),
                    (-7.0, 7.0),
                    (6.0, 7.0),
                    (6.0, 1.0),
                ],
            );
            line(canvas, &[(-1.0, 1.0), (7.0, -7.0)]);
            line(canvas, &[(2.0, -7.0), (7.0, -7.0), (7.0, -2.0)]);
        }
        Glyph::Shield => line(
            canvas,
            &[
                (0.0, -9.0),
                (7.0, -6.0),
                (6.0, 3.0),
                (0.0, 9.0),
                (-6.0, 3.0),
                (-7.0, -6.0),
                (0.0, -9.0),
            ],
        ),
        Glyph::Trash => {
            line(canvas, &[(-7.5, -5.0), (7.5, -5.0)]);
            line(
                canvas,
                &[(-3.0, -5.0), (-2.0, -8.0), (2.0, -8.0), (3.0, -5.0)],
            );
            line(
                canvas,
                &[(-5.5, -5.0), (-4.5, 8.0), (4.5, 8.0), (5.5, -5.0)],
            );
        }
        Glyph::Check => line(canvas, &[(-7.0, 0.0), (-2.0, 5.0), (7.0, -5.0)]),
        Glyph::Keyboard => {
            frame(canvas, -9.0, -6.0, 18.0, 12.0, 2.0);
            for dx in [-5.0, -1.7, 1.7, 5.0] {
                line(canvas, &[(dx - 0.4, -2.0), (dx + 0.4, -2.0)]);
            }
            line(canvas, &[(-4.0, 2.5), (4.0, 2.5)]);
        }
        Glyph::Close => {
            line(canvas, &[(-6.0, -6.0), (6.0, 6.0)]);
            line(canvas, &[(6.0, -6.0), (-6.0, 6.0)]);
        }
        Glyph::Position => {
            frame(canvas, -9.0, -7.5, 18.0, 15.0, 2.5);
            line(canvas, &[(-5.0, 4.0), (5.0, 4.0)]);
        }
        Glyph::Display => {
            frame(canvas, -9.0, -8.0, 18.0, 12.0, 2.0);
            line(canvas, &[(0.0, 4.0), (0.0, 8.0)]);
            line(canvas, &[(-4.0, 8.0), (4.0, 8.0)]);
        }
        Glyph::Margin => {
            line(canvas, &[(-8.0, -8.0), (8.0, -8.0)]);
            line(canvas, &[(-8.0, 8.0), (8.0, 8.0)]);
            line(canvas, &[(0.0, -5.0), (0.0, 5.0)]);
            line(canvas, &[(-3.0, -2.0), (0.0, -5.0), (3.0, -2.0)]);
            line(canvas, &[(-3.0, 2.0), (0.0, 5.0), (3.0, 2.0)]);
        }
        Glyph::Corner => {
            line(canvas, &[(-7.0, 8.0), (-7.0, 0.0)]);
            ring(canvas, 0.0, 0.0, 7.0, 7.0, 180.0, 270.0);
            line(canvas, &[(0.0, -7.0), (8.0, -7.0)]);
        }
        Glyph::Contrast => {
            ring(canvas, 0.0, 0.0, 8.0, 8.0, 0.0, 360.0);
            for dx in [1.5, 3.5, 5.5] {
                let dy = (8.0f32 * 8.0 - dx * dx).sqrt() - 1.0;
                line(canvas, &[(dx, -dy), (dx, dy)]);
            }
        }
        Glyph::Text => {
            line(canvas, &[(-6.5, 8.0), (0.0, -8.0), (6.5, 8.0)]);
            line(canvas, &[(-4.0, 2.0), (4.0, 2.0)]);
        }
        Glyph::File => {
            line(
                canvas,
                &[
                    (2.0, -9.0),
                    (-6.0, -9.0),
                    (-6.0, 9.0),
                    (6.5, 9.0),
                    (6.5, -4.5),
                    (2.0, -9.0),
                    (2.0, -4.5),
                    (6.5, -4.5),
                ],
            );
        }
        Glyph::Play => {
            line(
                canvas,
                &[(-8.0, -6.0), (0.5, 0.0), (-8.0, 6.0), (-8.0, -6.0)],
            );
            line(canvas, &[(4.0, -6.0), (4.0, 6.0)]);
            line(canvas, &[(8.0, -6.0), (8.0, 6.0)]);
        }
        Glyph::Next | Glyph::Previous => {
            let d = if which == Glyph::Next { 1.0 } else { -1.0 };
            line(
                canvas,
                &[
                    (-6.0 * d, -6.5),
                    (4.0 * d, 0.0),
                    (-6.0 * d, 6.5),
                    (-6.0 * d, -6.5),
                ],
            );
            line(canvas, &[(7.0 * d, -6.5), (7.0 * d, 6.5)]);
        }
        Glyph::Mute => {
            line(
                canvas,
                &[
                    (-8.5, -3.0),
                    (-5.0, -3.0),
                    (0.0, -7.0),
                    (0.0, 7.0),
                    (-5.0, 3.0),
                    (-8.5, 3.0),
                    (-8.5, -3.0),
                ],
            );
            line(canvas, &[(3.5, -2.7), (8.9, 2.7)]);
            line(canvas, &[(8.9, -2.7), (3.5, 2.7)]);
        }
        Glyph::Drop => {
            ring(canvas, 0.0, 2.0, 6.0, 6.0, -30.0, 210.0);
            line(canvas, &[(-5.2, -1.0), (0.0, -9.0), (5.2, -1.0)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model::{Key, Mods};
    use crate::app::testing::{FakeHost, apps, displays, temp_dir};

    /// Draws nothing, but checks what it is asked to draw.
    struct Blank;

    impl Canvas for Blank {
        fn fill(&mut self, area: Rect, _: f32, _: Color) {
            assert!(area.x.is_finite() && area.y.is_finite());
            assert!(area.w >= 0.0 && area.h >= 0.0, "{area:?}");
        }
        fn stroke(&mut self, area: Rect, _: f32, _: f32, _: Color) {
            assert!(area.w >= 0.0 && area.h >= 0.0, "{area:?}");
        }
        fn line(&mut self, _: &[(f32, f32)], _: f32, _: Color) {}
        fn text_width(&mut self, text: &str, _: Font) -> f32 {
            text.chars().count() as f32 * 7.0
        }
        fn text(&mut self, text: &str, _: Font, _: Rect, _: Color, marked: &[usize], _: Color) {
            let length = text.chars().count();
            assert!(marked.iter().all(|&at| at < length), "{text:?} {marked:?}");
        }
        fn image(&mut self, _: &Image, _: Rect) {}
        fn clip(&mut self, _: Option<Rect>) {}
    }

    /// A panic would end the app, so it is given a long run of random input.
    #[test]
    fn no_input_ends_the_app() {
        const TEXTS: [&str; 40] = [
            "f",
            "te",
            "restart",
            "sanly settings",
            "settings",
            "clip",
            "kill ",
            "~/",
            "/",
            "~",
            "1",
            "0",
            " ",
            "9999999999999999999",
            "/0",
            "%",
            "^",
            "(",
            ")",
            "-",
            ".",
            "e",
            " in ",
            "5 km in mi",
            "-40 °c in f",
            "2081-13-45",
            "bs",
            "2081-01-01 to ad",
            "tomorrow",
            " + ",
            " weeks",
            "g ",
            "!w ",
            "https://",
            ">",
            "password",
            "uuid",
            "नेपाल",
            "e\u{301}🇳🇵",
            "\n\t\0",
        ];
        const KEYS: [Key; 19] = [
            Key::Enter,
            Key::Escape,
            Key::Tab,
            Key::Backspace,
            Key::Delete,
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Space,
            Key::Logo,
            Key::Char('a'),
            Key::Char('1'),
            Key::Char('9'),
            Key::F(4),
        ];
        let mut launcher = Launcher::new(&temp_dir("random"), Box::new(FakeHost));
        launcher.set_displays(displays());
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 16) as usize % below
        };
        let steps = std::env::var("SANLY_RANDOM_STEPS").map_or(20_000, |n| n.parse().unwrap());
        for _ in 0..steps {
            // Rows that are gone may still be pointed at.
            let row = random(launcher.items.len() + 3);
            match random(16) {
                0..5 => {
                    // Short texts are the ones that mean something.
                    if random(3) == 0 {
                        let ctrl = Mods {
                            ctrl: true,
                            ..Mods::default()
                        };
                        launcher.key(Key::Char('a'), ctrl);
                    }
                    launcher.type_text(TEXTS[random(TEXTS.len())]);
                }
                5..11 => {
                    let mods = Mods {
                        ctrl: random(5) == 0,
                        shift: random(5) == 0,
                        alt: random(9) == 0,
                        logo: random(20) == 0,
                    };
                    launcher.key(KEYS[random(KEYS.len())], mods);
                }
                11 => _ = launcher.click(row),
                12 => launcher.right_click(row),
                13 => _ = launcher.hover(row),
                14 => launcher.wheel(random(9) as isize - 4),
                _ => match random(5) {
                    0 => launcher.show(),
                    1 => launcher.set_apps(apps(&["Firefox", "Files", "İstanbul", "ßtraße", ""])),
                    2 => launcher.set_apps(Vec::new()),
                    3 => launcher.clipboard_changed(TEXTS[random(TEXTS.len())].repeat(9)),
                    _ => launcher.set_displays(displays().split_off(random(3))),
                },
            }
            paint(&mut Blank, &launcher, &launcher.style().colors(true, 0));
        }
    }
}
