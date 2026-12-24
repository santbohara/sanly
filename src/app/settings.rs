//! The settings and first-run setup, listed in the launcher itself.

use super::config::{
    Config, FONT_SIZE_MAX, FONT_SIZE_MIN, MARGIN_MAX, OPACITY_MIN, Position, RADIUS_MAX,
    RESULTS_MAX, RESULTS_MIN, ThemeMode,
};
use super::display::{Display, DisplayChoice};
use super::hotkey::Hotkey;
use super::model::{Action, Glyph, Item, Key, Setting};
use super::theme::{ACCENTS, SCHEMES};

pub struct State<'a> {
    pub config: &'a Config,
    pub setup: bool,
    pub autostart: bool,
    pub installed: Option<bool>,
    pub desktop_shortcut: bool,
    pub hotkey_error: Option<&'a str>,
    pub capturing: bool,
    pub clips: usize,
    /// How many apps the history remembers.
    pub recent: usize,
    pub displays: &'a [Display],
    pub filter: &'a str,
}

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

fn row(state: &State, section: &'static str, setting: Setting) -> Item {
    let c = state.config;
    let (icon, title, subtitle, value, verb): (Glyph, &str, String, String, &'static str) =
        match setting {
            Setting::Install => (
                Glyph::Check,
                "Install Sanly for this user",
                "Adds it to the Start menu. No administrator rights needed.".into(),
                String::new(),
                "Install",
            ),
            Setting::Uninstall => (
                Glyph::Trash,
                "Uninstall Sanly",
                "Removes the program. Your settings stay.".into(),
                String::new(),
                "Remove",
            ),
            Setting::Autostart => (
                Glyph::Power,
                "Start at login",
                "Keeps the shortcut ready after you sign in".into(),
                on_off(state.autostart).into(),
                "Change",
            ),
            Setting::Hotkey => (
                Glyph::Keyboard,
                "Shortcut",
                match (state.capturing, state.hotkey_error) {
                    (true, _) => "Press the new shortcut now, or Esc to keep this one".into(),
                    (false, Some(error)) => error.into(),
                    (false, None) => match Hotkey::parse(&c.hotkey) {
                        Some(Hotkey { key: Key::Logo, .. }) => {
                            "Tap it alone. Ctrl+Esc still opens Start.".into()
                        }
                        _ => "Shows and hides Sanly".into(),
                    },
                },
                c.hotkey.clone(),
                "Change",
            ),
            Setting::DesktopShortcut => (
                Glyph::Keyboard,
                "Add the shortcut to GNOME",
                "Needed on Wayland, where apps cannot take global keys".into(),
                String::new(),
                "Add",
            ),
            Setting::Position => (
                Glyph::Position,
                "Position",
                "Where the launcher opens".into(),
                match c.position {
                    Position::Top => "Top",
                    Position::Bottom => "Bottom",
                }
                .into(),
                "Change",
            ),
            Setting::Display => {
                let (note, value) = match &c.display {
                    DisplayChoice::Mouse => ("The one the mouse is on", "Follow mouse"),
                    DisplayChoice::Main => ("Always the main one", "Main"),
                    DisplayChoice::Only(id) => match state.displays.iter().find(|d| d.id == *id) {
                        Some(display) => ("Always this one", display.name.as_str()),
                        None => ("Using the main one until it is back", "Not connected"),
                    },
                };
                (
                    Glyph::Display,
                    "Display",
                    note.into(),
                    value.into(),
                    "Change",
                )
            }
            Setting::Margin => (
                Glyph::Margin,
                "Margin",
                format!(
                    "Gap from the {} of the screen (Shift for bigger steps)",
                    if c.position == Position::Top {
                        "top"
                    } else {
                        "bottom"
                    }
                ),
                c.margin.to_string(),
                "Change",
            ),
            Setting::Radius => (
                Glyph::Corner,
                "Corner radius",
                format!("From 0 (square) to {RADIUS_MAX}"),
                c.corner_radius.to_string(),
                "Change",
            ),
            Setting::Theme => (
                Glyph::Contrast,
                "Theme",
                "Light, dark or like the system".into(),
                match c.theme {
                    ThemeMode::System => "System",
                    ThemeMode::Light => "Light",
                    ThemeMode::Dark => "Dark",
                }
                .into(),
                "Change",
            ),
            Setting::Palette => (
                Glyph::Drop,
                "Theme palette",
                "The colours of the light and dark themes".into(),
                c.palette.name.into(),
                "Change",
            ),
            Setting::Accent => (
                Glyph::Drop,
                "Accent colour",
                "For the selection and matched letters".into(),
                match c.accent {
                    None if c.palette.has_accent() => "From palette".into(),
                    accent => ACCENTS
                        .iter()
                        .find(|(color, _)| *color == accent)
                        .map(|(_, name)| (*name).to_string())
                        .or_else(|| accent.map(|a| format!("#{a:06X}")))
                        .unwrap_or_default(),
                },
                "Change",
            ),
            Setting::Opacity => (
                Glyph::Contrast,
                "Opacity",
                "Lower values let the desktop show through".into(),
                format!("{}%", c.opacity),
                "Change",
            ),
            Setting::MaxResults => (
                Glyph::Search,
                "Results shown",
                "Rows visible before the list scrolls".into(),
                c.max_results.to_string(),
                "Change",
            ),
            Setting::Font => (
                Glyph::Text,
                "Font",
                if c.font.is_empty() {
                    "System font".into()
                } else {
                    c.font.clone()
                },
                String::new(),
                "Choose",
            ),
            Setting::FontSize => (
                Glyph::Text,
                "Font size",
                "Rows and icons grow with the text".into(),
                c.font_size.to_string(),
                "Change",
            ),
            Setting::Clipboard => (
                Glyph::Clipboard,
                "Clipboard history",
                "Remembers copied text in memory only. Type clip to use it.".into(),
                on_off(c.clipboard_history).into(),
                "Change",
            ),
            Setting::ClearClipboard => (
                Glyph::Trash,
                "Clear clipboard history",
                match state.clips {
                    1 => "1 text remembered".into(),
                    n => format!("{n} texts remembered"),
                },
                String::new(),
                "Clear",
            ),
            Setting::ClearRecent => (
                Glyph::Trash,
                "Clear recent apps",
                match state.recent {
                    0 => "Nothing remembered".into(),
                    1 => "1 app remembered".into(),
                    n => format!("{n} apps remembered"),
                },
                String::new(),
                "Clear",
            ),
            Setting::OpenConfig => (
                Glyph::Folder,
                "Open the settings file",
                "Add your own bangs and search address".into(),
                String::new(),
                "Open",
            ),
            Setting::Finish => (
                Glyph::Check,
                "Finish setup",
                "You can change everything later: type sanly settings".into(),
                String::new(),
                "Finish",
            ),
            Setting::Quit => (
                Glyph::Close,
                "Quit Sanly",
                "Stops the launcher".into(),
                String::new(),
                "Quit",
            ),
        };
    let mut item = Item::new(section, icon, title, subtitle, Action::Setting(setting)).verb(verb);
    item.value = value;
    item.confirm = matches!(setting, Setting::Uninstall);
    item
}

pub fn rows(state: &State) -> Vec<Item> {
    use Setting::*;
    let mut list: Vec<(&'static str, Setting)> = Vec::new();
    if state.setup {
        let title = "Setup";
        if state.installed == Some(false) {
            list.push((title, Install));
        }
        list.extend([(title, Autostart), (title, Hotkey)]);
        if state.desktop_shortcut {
            list.push((title, DesktopShortcut));
        }
        list.push((title, Position));
        if state.displays.len() > 1 {
            list.push((title, Display));
        }
        list.extend([
            (title, Margin),
            (title, Radius),
            (title, Theme),
            (title, Finish),
        ]);
    } else {
        list.extend(
            [
                Position, Display, Margin, Radius, Theme, Palette, Accent, Opacity, Font, FontSize,
                MaxResults,
            ]
            .map(|s| ("Window", s)),
        );
        list.push(("Behaviour", Hotkey));
        if state.desktop_shortcut {
            list.push(("Behaviour", DesktopShortcut));
        }
        list.extend([("Behaviour", Autostart), ("Behaviour", Clipboard)]);
        if state.clips > 0 {
            list.push(("Data", ClearClipboard));
        }
        list.extend([("Data", ClearRecent), ("Data", OpenConfig)]);
        match state.installed {
            Some(false) => list.push(("Sanly", Install)),
            Some(true) => list.push(("Sanly", Uninstall)),
            None => {}
        }
        list.push(("Sanly", Quit));
    }
    let filter = state.filter.trim().to_lowercase();
    list.into_iter()
        .map(|(section, setting)| row(state, section, setting))
        .filter(|item| {
            filter.is_empty()
                || item.title.to_lowercase().contains(&filter)
                || item.section.to_lowercase().contains(&filter)
        })
        .collect()
}

/// The installed fonts whose names contain `filter`, after the system's own.
pub fn font_rows(all: &[String], current: &str, filter: &str) -> Vec<Item> {
    let filter = filter.trim().to_lowercase();
    std::iter::once(("System font", ""))
        .chain(all.iter().map(|name| (name.as_str(), name.as_str())))
        .filter(|(title, _)| title.to_lowercase().contains(&filter))
        .map(|(title, name)| {
            let note = if name == current { "In use" } else { "" };
            let action = Action::UseFont(name.into());
            Item::new("Fonts", Glyph::Text, title, note, action).verb("Use")
        })
        .collect()
}

/// Steps a number, wrapping to the other end only for Enter.
fn step(value: u32, by: i32, size: u32, min: u32, max: u32, wrap: bool) -> u32 {
    if wrap && by > 0 && value >= max {
        return min;
    }
    (i64::from(value) + i64::from(by) * i64::from(size)).clamp(i64::from(min), i64::from(max))
        as u32
}

fn cycle<T: Copy + PartialEq>(all: &[T], current: T, by: i32) -> T {
    let at = all
        .iter()
        .position(|&v| v == current)
        .map_or(0, |i| i as i32 + by);
    all[at.rem_euclid(all.len() as i32) as usize]
}

/// Changes a setting that has a value. `false` if `setting` has none here.
pub fn change(config: &mut Config, setting: Setting, by: i32, large: bool, wrap: bool) -> bool {
    match setting {
        Setting::Position => {
            config.position = cycle(&[Position::Top, Position::Bottom], config.position, by);
        }
        Setting::Margin => {
            config.margin = step(
                config.margin,
                by,
                if large { 40 } else { 4 },
                0,
                MARGIN_MAX,
                wrap,
            );
        }
        Setting::Radius => {
            config.corner_radius = step(
                config.corner_radius,
                by,
                if large { 8 } else { 2 },
                0,
                RADIUS_MAX,
                wrap,
            );
        }
        Setting::Theme => {
            config.theme = cycle(
                &[ThemeMode::System, ThemeMode::Light, ThemeMode::Dark],
                config.theme,
                by,
            );
        }
        Setting::Palette => {
            config.palette = cycle(&SCHEMES.each_ref(), config.palette, by);
        }
        Setting::Accent => config.accent = cycle(&ACCENTS.map(|a| a.0), config.accent, by),
        Setting::Opacity => config.opacity = step(config.opacity, by, 5, OPACITY_MIN, 100, wrap),
        Setting::MaxResults => {
            config.max_results = step(config.max_results, by, 1, RESULTS_MIN, RESULTS_MAX, wrap);
        }
        Setting::FontSize => {
            config.font_size = step(config.font_size, by, 1, FONT_SIZE_MIN, FONT_SIZE_MAX, wrap);
        }
        _ => return false,
    }
    true
}
