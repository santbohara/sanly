//! Where everything sits, in logical pixels. The same rules place the drawing
//! and answer the mouse.

pub const WIDTH: f32 = 680.0;
pub const PAD: f32 = 8.0;

/// The sizes that grow and shrink with the text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// The text size of a result's name; other text follows it.
    pub text: f32,
    /// The height of the search box.
    pub input_h: f32,
    pub row_h: f32,
    pub header_h: f32,
    pub icon: f32,
}

impl Metrics {
    pub fn new(font_size: u32) -> Self {
        let mut metrics = Self {
            text: font_size as f32,
            input_h: 0.0,
            row_h: 0.0,
            header_h: 0.0,
            icon: 0.0,
        };
        metrics.input_h = metrics.scaled(52.0).round();
        metrics.row_h = metrics.scaled(46.0).round();
        metrics.header_h = metrics.scaled(26.0).round();
        metrics.icon = metrics.scaled(28.0).round();
        metrics
    }

    /// A length drawn for text of size 13, grown or shrunk to this size.
    pub fn scaled(&self, length: f32) -> f32 {
        length * self.text / 13.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn inset(&self, by: f32) -> Self {
        Self::new(
            self.x + by,
            self.y + by,
            self.w - 2.0 * by,
            self.h - 2.0 * by,
        )
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Entry {
    Header(&'static str),
    /// The index of an item.
    Row(usize),
}

pub struct Layout {
    pub metrics: Metrics,
    pub height: f32,
    /// The search box: first when the launcher is at the top, else last.
    pub input: Rect,
    pub divider: Option<f32>,
    /// Headers and rows in the order they appear down the screen.
    pub entries: Vec<(Entry, Rect)>,
}

impl Layout {
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.entries.iter().find_map(|(entry, area)| match entry {
            Entry::Row(i) if area.contains(x, y) => Some(*i),
            _ => None,
        })
    }
}

/// The items to show, in screen order, each run of a section under its title.
/// `downward` lists the first item highest; otherwise it is the lowest.
fn entries(sections: &[&'static str], scroll: usize, visible: usize, downward: bool) -> Vec<Entry> {
    let end = (scroll + visible).min(sections.len());
    let shown = scroll.min(end)..end;
    let order: Vec<usize> = if downward {
        shown.collect()
    } else {
        shown.rev().collect()
    };
    let mut out = Vec::with_capacity(order.len() * 2);
    let mut last = None;
    for i in order {
        if last != Some(sections[i]) {
            out.push(Entry::Header(sections[i]));
            last = Some(sections[i]);
        }
        out.push(Entry::Row(i));
    }
    out
}

fn list_height(entries: &[Entry], metrics: Metrics) -> f32 {
    if entries.is_empty() {
        return 0.0;
    }
    let rows: f32 = entries
        .iter()
        .map(|e| match e {
            Entry::Header(_) => metrics.header_h,
            Entry::Row(_) => metrics.row_h,
        })
        .sum();
    rows + 2.0 * PAD + 1.0
}

/// How many rows from `scroll` fit: at most `limit`, within `max_height`.
pub fn fitting_rows(
    sections: &[&'static str],
    scroll: usize,
    limit: usize,
    max_height: f32,
    metrics: Metrics,
) -> usize {
    let mut visible = limit.min(sections.len().saturating_sub(scroll));
    // Either direction has the same titles, so the same height.
    let height = |visible| {
        let list = entries(sections, scroll, visible, true);
        metrics.input_h + list_height(&list, metrics)
    };
    while visible > 1 && height(visible) > max_height {
        visible -= 1;
    }
    visible
}

/// `top` puts the search box above the list; `downward` sets the list's order.
pub fn layout(
    sections: &[&'static str],
    scroll: usize,
    visible: usize,
    top: bool,
    downward: bool,
    metrics: Metrics,
) -> Layout {
    let input_h = metrics.input_h;
    let list = entries(sections, scroll, visible, downward);
    let height = input_h + list_height(&list, metrics);
    let input_y = if top { 0.0 } else { height - input_h };
    let divider = (!list.is_empty()).then_some(if top { input_h } else { input_y - 1.0 });
    let mut y = if top { input_h + 1.0 + PAD } else { PAD };
    let entries = list
        .into_iter()
        .map(|entry| {
            let h = match entry {
                Entry::Header(_) => metrics.header_h,
                Entry::Row(_) => metrics.row_h,
            };
            let area = Rect::new(PAD, y, WIDTH - 2.0 * PAD, h);
            y += h;
            (entry, area)
        })
        .collect();
    Layout {
        metrics,
        height,
        input: Rect::new(0.0, input_y, WIDTH, input_h),
        divider,
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_item_is_next_to_the_search_box() {
        let sections = ["Apps", "Apps", "Web"];
        let m = Metrics::new(13);
        let top = layout(&sections, 0, 3, true, true, m);
        let bottom = layout(&sections, 0, 3, false, false, m);
        assert_eq!(top.height, bottom.height);
        assert_eq!(
            top.height,
            m.input_h + 1.0 + 2.0 * PAD + 2.0 * m.header_h + 3.0 * m.row_h
        );
        assert_eq!(top.input.y, 0.0);
        assert_eq!(bottom.input.bottom(), bottom.height);
        let rows = |l: &Layout| {
            l.entries
                .iter()
                .filter_map(|(e, _)| match e {
                    Entry::Row(i) => Some(*i),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&top), [0, 1, 2]);
        assert_eq!(rows(&bottom), [2, 1, 0]);
        // Settings read downward even above a box at the bottom.
        let settings = layout(&sections, 0, 3, false, true, m);
        assert_eq!(rows(&settings), [0, 1, 2]);
        assert_eq!(settings.input.bottom(), settings.height);
        // A title stays above its run in both directions.
        assert_eq!(bottom.entries[0].0, Entry::Header("Web"));
        assert_eq!(bottom.entries[2].0, Entry::Header("Apps"));
    }

    #[test]
    fn fewer_rows_show_on_a_short_screen() {
        let sections = ["Apps"; 10];
        let m = Metrics::new(13);
        let fit = |scroll, max| fitting_rows(&sections, scroll, 8, max, m);
        assert_eq!(fit(0, 2000.0), 8);
        assert_eq!(fit(7, 2000.0), 3);
        let short = fit(0, 300.0);
        assert!(layout(&sections, 0, short, true, true, m).height <= 300.0);
        assert_eq!(fit(0, 10.0), 1);
        assert_eq!(layout(&[], 0, 0, false, false, m).height, m.input_h);
    }

    #[test]
    fn rows_follow_the_text_size() {
        let (small, normal, large) = (Metrics::new(10), Metrics::new(13), Metrics::new(18));
        assert_eq!(
            (normal.input_h, normal.row_h, normal.icon),
            (52.0, 46.0, 28.0)
        );
        assert!(small.row_h < normal.row_h && normal.row_h < large.row_h);
        // Two lines of text still fit in the smallest row.
        assert!(small.row_h >= small.text * 2.0 + 10.0);
    }
}
