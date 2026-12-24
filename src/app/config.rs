//! Settings, stored as a small `key = value` file (a subset of TOML).

use std::path::{Path, PathBuf};

use super::display::DisplayChoice;
use super::theme::{SCHEMES, Scheme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

pub const MARGIN_MAX: u32 = 400;
pub const RADIUS_MAX: u32 = 32;
pub const OPACITY_MIN: u32 = 60;
pub const RESULTS_MIN: u32 = 3;
pub const RESULTS_MAX: u32 = 12;
pub const FONT_SIZE_MIN: u32 = 10;
pub const FONT_SIZE_MAX: u32 = 18;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub hotkey: String,
    pub position: Position,
    pub display: DisplayChoice,
    pub margin: u32,
    pub corner_radius: u32,
    pub theme: ThemeMode,
    pub palette: &'static Scheme,
    /// `0xRRGGBB`; `None` follows the palette, or the system for our own.
    pub accent: Option<u32>,
    pub opacity: u32,
    pub max_results: u32,
    /// A font family; empty uses the system's own.
    pub font: String,
    /// The text size of a result's name; the rest of the window follows it.
    pub font_size: u32,
    pub show_recent: bool,
    pub clipboard_history: bool,
    pub search_url: String,
    /// `(trigger, url)` pairs added by the user.
    pub bangs: Vec<(String, String)>,
    pub setup_done: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            // Windows can give Sanly the key that would open Start.
            hotkey: if cfg!(windows) { "Win" } else { "Alt+Space" }.into(),
            position: Position::Bottom,
            display: DisplayChoice::Mouse,
            margin: 24,
            corner_radius: 12,
            theme: ThemeMode::System,
            palette: &SCHEMES[0],
            accent: None,
            opacity: 97,
            max_results: 8,
            font: String::new(),
            font_size: 13,
            show_recent: true,
            clipboard_history: false,
            search_url: "https://www.google.com/search?q={query}".into(),
            bangs: Vec::new(),
            setup_done: false,
        }
    }
}

pub fn parse_color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// The value of a `key = value` line, without quotes or a trailing comment.
fn value_of(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => out.extend(chars.next()),
                _ => out.push(c),
            }
        }
        out
    } else {
        raw.split('#').next().unwrap_or("").trim().to_string()
    }
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, raw)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value_of(raw));
            let number = value.parse::<u32>().ok();
            let flag = match value.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            };
            match key {
                "hotkey" if !value.is_empty() => c.hotkey = value,
                "position" => match value.as_str() {
                    "top" => c.position = Position::Top,
                    "bottom" => c.position = Position::Bottom,
                    _ => {}
                },
                "display" => c.display = DisplayChoice::parse(&value),
                "margin" => c.margin = number.map_or(c.margin, |n| n.min(MARGIN_MAX)),
                "corner_radius" => {
                    c.corner_radius = number.map_or(c.corner_radius, |n| n.min(RADIUS_MAX))
                }
                "theme" => match value.as_str() {
                    "system" => c.theme = ThemeMode::System,
                    "light" => c.theme = ThemeMode::Light,
                    "dark" => c.theme = ThemeMode::Dark,
                    _ => {}
                },
                "palette" => {
                    c.palette = SCHEMES.iter().find(|s| s.id == value).unwrap_or(c.palette);
                }
                "accent" => c.accent = parse_color(&value),
                "opacity" => c.opacity = number.map_or(c.opacity, |n| n.clamp(OPACITY_MIN, 100)),
                "max_results" => {
                    c.max_results =
                        number.map_or(c.max_results, |n| n.clamp(RESULTS_MIN, RESULTS_MAX))
                }
                "font" => c.font = value,
                "font_size" => {
                    c.font_size =
                        number.map_or(c.font_size, |n| n.clamp(FONT_SIZE_MIN, FONT_SIZE_MAX))
                }
                "show_recent" => c.show_recent = flag.unwrap_or(c.show_recent),
                "clipboard_history" => c.clipboard_history = flag.unwrap_or(c.clipboard_history),
                "search_url" if value.contains("{query}") => c.search_url = value,
                "setup_done" => c.setup_done = flag.unwrap_or(c.setup_done),
                _ => {
                    if let Some(trigger) = key.strip_prefix("bang.")
                        && !trigger.is_empty()
                        && !value.is_empty()
                    {
                        c.bangs.push((trigger.to_lowercase(), value));
                    }
                }
            }
        }
        c
    }

    fn entries(&self) -> [(&'static str, String); 16] {
        let position = match self.position {
            Position::Top => "top",
            Position::Bottom => "bottom",
        };
        let theme = match self.theme {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        let accent = self.accent.map(|a| format!("#{a:06X}")).unwrap_or_default();
        [
            ("hotkey", quoted(&self.hotkey)),
            ("position", quoted(position)),
            ("display", quoted(self.display.text())),
            ("margin", self.margin.to_string()),
            ("corner_radius", self.corner_radius.to_string()),
            ("theme", quoted(theme)),
            ("palette", quoted(self.palette.id)),
            ("accent", quoted(&accent)),
            ("opacity", self.opacity.to_string()),
            ("max_results", self.max_results.to_string()),
            ("font", quoted(&self.font)),
            ("font_size", self.font_size.to_string()),
            ("show_recent", self.show_recent.to_string()),
            ("clipboard_history", self.clipboard_history.to_string()),
            ("search_url", quoted(&self.search_url)),
            ("setup_done", self.setup_done.to_string()),
        ]
    }

    /// `text` with every setting brought up to date. Comments, custom bangs and
    /// unknown lines stay as they are.
    pub fn merged_into(&self, text: &str) -> String {
        let entries = self.entries();
        let mut written = [false; 16];
        let mut out = String::new();
        if text.trim().is_empty() {
            out.push_str(
                "# Sanly settings. Type \"sanly settings\" in the launcher to change them there.\n",
            );
            out.push_str("# Add your own bangs like this:\n");
            out.push_str("# bang.rs = \"https://docs.rs/releases/search?query={query}\"\n\n");
        }
        for line in text.lines() {
            let key = line.split('=').next().unwrap_or("").trim();
            match entries
                .iter()
                .position(|(k, _)| *k == key && !line.trim_start().starts_with('#'))
            {
                Some(i) => {
                    if !written[i] {
                        out.push_str(&format!("{} = {}\n", entries[i].0, entries[i].1));
                        written[i] = true;
                    }
                }
                None => {
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
        for (i, (key, value)) in entries.iter().enumerate() {
            if !written[i] {
                out.push_str(&format!("{key} = {value}\n"));
            }
        }
        out
    }
}

/// The config file and what was last read from it.
pub struct Store {
    pub path: PathBuf,
}

impl Store {
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("config.toml"),
        }
    }

    /// The file as it is. An editor may have left bytes that are not UTF-8,
    /// which must not cost the user the rest of it.
    fn read(&self) -> String {
        let bytes = std::fs::read(&self.path).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn load(&self) -> Config {
        Config::parse(&self.read())
    }

    pub fn save(&self, config: &Config) {
        let text = self.read();
        write_atomic(&self.path, &config.merged_into(&text));
    }
}

/// Replaces `path` in one step, so a crash cannot leave half a file.
pub fn write_atomic(path: &Path, text: &str) {
    // A link, such as dotfile managers make, stays a link to the new contents.
    let linked = path.is_symlink().then(|| std::fs::canonicalize(path).ok());
    let path = linked.as_ref().and_then(|l| l.as_deref()).unwrap_or(path);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::temp_dir;

    #[test]
    fn the_font_is_saved_and_its_size_kept_in_range() {
        let parsed = Config::parse("font = \"Fira Code\"\nfont_size = 99\n");
        assert_eq!((parsed.font.as_str(), parsed.font_size), ("Fira Code", 18));
        assert_eq!(Config::parse(&parsed.merged_into("")), parsed);
        assert_eq!(Config::parse("").font_size, 13);
    }

    #[test]
    fn saving_keeps_comments_and_custom_bangs() {
        let text = "# mine\nposition = \"top\"\nbang.rs = \"https://x/{query}\"\nmargin = 9999\n";
        let mut config = Config::parse(text);
        assert_eq!(config.position, Position::Top);
        assert_eq!(config.margin, MARGIN_MAX);
        assert_eq!(
            config.bangs,
            [("rs".to_string(), "https://x/{query}".to_string())]
        );
        config.corner_radius = 0;
        config.accent = Some(0x12AB00);
        let saved = config.merged_into(text);
        assert!(saved.starts_with("# mine\n"));
        assert!(saved.contains("bang.rs = "));
        assert_eq!(Config::parse(&saved), config);
    }

    #[test]
    fn the_palette_is_saved_and_an_unknown_one_ignored() {
        for scheme in &SCHEMES {
            let config = Config {
                palette: scheme,
                ..Config::default()
            };
            assert_eq!(Config::parse(&config.merged_into("")), config);
        }
        assert_eq!(Config::parse("palette = \"mine\"").palette.id, "sanly");
    }

    #[test]
    fn the_display_is_saved() {
        assert_eq!(Config::parse("").display, DisplayChoice::Mouse);
        // Windows names displays like this.
        let id = r"\\?\DISPLAY#GSM5B08#5&2f8a&0&UID4353#{e6f07b5f}";
        let config = Config {
            display: DisplayChoice::Only(id.into()),
            ..Config::default()
        };
        assert_eq!(Config::parse(&config.merged_into("")), config);
    }

    #[test]
    fn a_byte_that_is_not_text_costs_nothing_else() {
        let store = Store::new(&temp_dir("bad-byte"));
        let text = b"margin = 77\nbang.zz = \"https://z/{query}\"\n# caf\xe9\n";
        std::fs::write(&store.path, text).unwrap();
        let config = store.load();
        assert_eq!(config.margin, 77);
        store.save(&config);
        assert_eq!(store.load(), config);
        assert_eq!(config.bangs.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_stays_linked() {
        let dir = temp_dir("linked");
        let store = Store::new(&dir);
        let real = dir.join("real.toml");
        std::fs::write(&real, "margin = 5\n").unwrap();
        std::os::unix::fs::symlink(&real, &store.path).unwrap();
        store.save(&store.load());
        assert!(store.path.is_symlink());
        assert!(std::fs::read_to_string(real).unwrap().contains("position"));
    }

    #[test]
    fn a_new_file_round_trips() {
        let config = Config::default();
        assert_eq!(Config::parse(&config.merged_into("")), config);
    }
}
