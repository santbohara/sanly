//! Types shared by search, the launcher, drawing and the platforms.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::config::ThemeMode;
use super::files;
use super::layout::Rect;
use super::theme::{self, Palette, Scheme};

/// A small bitmap with premultiplied alpha, four bytes a pixel, in the channel
/// order of the platform that made it: RGBA on Linux, BGRA on Windows.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// Unique, so a platform can cache what it uploads.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub id: u64,
}

impl Image {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        debug_assert_eq!(pixels.len(), (width * height * 4) as usize);
        Self {
            width,
            height,
            pixels,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// A copy no wider or taller than `side`, each pixel the average of those
    /// it covers. A picture that already fits is returned as it is.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn shrunk(self, side: u32) -> Self {
        let longest = self.width.max(self.height);
        if side == 0 || longest <= side {
            return self;
        }
        let width = (self.width * side / longest).max(1);
        let height = (self.height * side / longest).max(1);
        // For each new pixel along one edge, the old ones under it and how
        // much of each it covers.
        let spans = |from: u32, to: u32| -> Vec<Vec<(usize, u64)>> {
            let span = |t: u32| {
                let (start, end) = (t * from, (t + 1) * from);
                (start / to..end.div_ceil(to))
                    .map(|s| {
                        let part = ((s + 1) * to).min(end) - (s * to).max(start);
                        (s as usize, u64::from(part))
                    })
                    .collect()
            };
            (0..to).map(span).collect()
        };
        let columns = spans(self.width, width);
        let whole = u64::from(self.width) * u64::from(self.height);
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in spans(self.height, height) {
            for column in &columns {
                let mut sum = [0u64; 4];
                for &(y, tall) in &row {
                    for &(x, wide) in column {
                        let at = (y * self.width as usize + x) * 4;
                        for (sum, &value) in sum.iter_mut().zip(&self.pixels[at..at + 4]) {
                            *sum += u64::from(value) * wide * tall;
                        }
                    }
                }
                pixels.extend(sum.map(|sum| ((sum + whole / 2) / whole) as u8));
            }
        }
        Self::new(width, height, pixels)
    }

    /// Where to draw this picture for `area`, given in device pixels: centred,
    /// on whole pixels, and pixel for pixel if it was made for that size.
    /// Anywhere else it would be resampled and soften.
    pub fn placed(&self, area: Rect) -> Rect {
        let (mut w, mut h) = (area.w, area.h);
        if (self.width.max(self.height) as f32 - w.max(h)).abs() < 1.0 {
            (w, h) = (self.width as f32, self.height as f32);
        }
        let x = (area.x + (area.w - w) / 2.0).round();
        let y = (area.y + (area.h - h) / 2.0).round();
        Rect::new(x, y, w, h)
    }
}

#[derive(Clone)]
pub struct AppEntry {
    /// Stable across runs: history is keyed by it and the platform launches it.
    pub id: String,
    pub name: String,
    pub detail: String,
    /// Lowercase words that also find the app.
    pub keywords: Vec<String>,
    pub path: Option<String>,
    pub icon: Option<Arc<Image>>,
}

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    /// Memory in use, in bytes.
    pub memory: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Search,
    Calculator,
    Convert,
    Calendar,
    Globe,
    Terminal,
    Lock,
    Sleep,
    Restart,
    Power,
    SignOut,
    Gear,
    Clipboard,
    Process,
    Tool,
    Folder,
    Copy,
    Open,
    Shield,
    Trash,
    Check,
    Keyboard,
    Close,
    Position,
    Display,
    Margin,
    Corner,
    Contrast,
    Drop,
    Text,
    File,
    Play,
    Next,
    Previous,
    Mute,
}

#[derive(Clone)]
pub enum Icon {
    Image(Arc<Image>),
    Glyph(Glyph),
    Letter(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// Controls for whatever is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    PlayPause,
    Next,
    Previous,
    /// Turns the sound off, or on again.
    Mute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Install,
    Uninstall,
    Autostart,
    Hotkey,
    DesktopShortcut,
    Position,
    Display,
    Margin,
    Radius,
    Theme,
    Palette,
    Accent,
    Opacity,
    MaxResults,
    Font,
    FontSize,
    Clipboard,
    ClearClipboard,
    ClearRecent,
    OpenConfig,
    Finish,
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Draw with this font family; an empty name is the system's own.
    UseFont(String),
    /// A row that only shows information.
    None,
    Launch {
        id: String,
        admin: bool,
    },
    Open(String),
    Copy(String),
    /// Copies a password, which nothing should remember.
    CopySecret(String),
    Run {
        command: String,
        admin: bool,
    },
    Reveal(String),
    Power(Power),
    Media(Media),
    Kill(u32),
    /// Replaces the query, to continue typing from it.
    Complete(String),
    EnterSettings,
    EnterSetup,
    Setting(Setting),
    EnableClipboard,
    ForgetClip(String),
    ForgetApp(String),
    Quit,
}

#[derive(Clone)]
pub struct Item {
    /// The heading this row is listed under.
    pub section: &'static str,
    pub title: String,
    pub subtitle: String,
    /// The current value of a setting, shown at the end of the row.
    pub value: String,
    /// Character indices in `title` that matched the query.
    pub matched: Vec<usize>,
    pub icon: Icon,
    /// What Enter does, shown beside the selected row.
    pub verb: &'static str,
    pub action: Action,
    /// Enter must be pressed twice.
    pub confirm: bool,
    pub has_actions: bool,
    /// What Tab types to look inside this folder, instead of listing actions.
    pub browse: Option<String>,
}

impl Item {
    pub fn new(
        section: &'static str,
        icon: Glyph,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        action: Action,
    ) -> Self {
        Self {
            section,
            title: title.into(),
            subtitle: subtitle.into(),
            value: String::new(),
            matched: Vec::new(),
            icon: Icon::Glyph(icon),
            verb: "Open",
            action,
            confirm: false,
            has_actions: false,
            browse: None,
        }
    }

    pub fn verb(mut self, verb: &'static str) -> Self {
        self.verb = verb;
        self
    }

    pub fn with_actions(mut self) -> Self {
        self.has_actions = true;
        self
    }

    pub fn confirmed(mut self) -> Self {
        self.confirm = true;
        self
    }

    /// An answer that Enter copies.
    pub fn answer(
        section: &'static str,
        icon: Glyph,
        value: impl Into<String>,
        subtitle: impl Into<String>,
    ) -> Self {
        let value = value.into();
        Self::new(section, icon, value.clone(), subtitle, Action::Copy(value)).verb("Copy")
    }
}

/// Work the launcher asks the platform to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Hide,
    Quit,
    Launch {
        id: String,
        admin: bool,
    },
    Open(String),
    Copy(String),
    /// Copy, marked so that clipboard histories leave it out.
    CopySecret(String),
    Run {
        command: String,
        admin: bool,
    },
    Reveal(String),
    Power(Power),
    Media(Media),
    Kill(u32),
    /// Read the clipboard and hand it back through `Launcher::paste`.
    RequestPaste,
    SetHotkey(String),
    SetAutostart(bool),
    WatchClipboard(bool),
    Install,
    Uninstall,
    DesktopShortcut,
    OpenConfig,
    /// Another display was chosen; move there.
    ChangeDisplay,
    /// Position, margin, corners or theme changed.
    Restyle,
}

/// What the launcher needs to know about the machine.
pub trait Host {
    fn today(&self) -> Date;
    fn unix_time(&self) -> u64;
    fn random(&self, out: &mut [u8]);
    fn processes(&self) -> Vec<Process>;
    fn autostart(&self) -> bool;
    /// `Some(false)` when Sanly could install itself; `None` when packages do that.
    fn installed(&self) -> Option<bool>;
    /// The desktop needs its own shortcut entry to open Sanly.
    fn offers_desktop_shortcut(&self) -> bool;
    /// The platform can run a command or app with raised rights.
    fn can_elevate(&self) -> bool;
    /// Installed font families that can write Latin text, sorted by name.
    fn fonts(&self) -> Vec<String>;
    /// A tap of the Windows key alone can be the shortcut.
    fn has_logo_tap(&self) -> bool;
    /// What `~` stands for.
    fn home(&self) -> Option<PathBuf> {
        std::env::home_dir()
    }
    /// What is in a folder, or `None` if it cannot be read.
    fn list(&self, folder: &Path) -> Option<Vec<files::Entry>> {
        files::read(folder)
    }
}

/// The look of the window, which the platform needs to place and draw it.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub margin: u32,
    pub theme: ThemeMode,
    pub palette: &'static Scheme,
    pub accent: Option<u32>,
    pub opacity: u32,
}

impl Style {
    /// The colours to draw with, given whether the system is dark, and its
    /// accent colour.
    pub fn colors(&self, dark: bool, accent: u32) -> Palette {
        let dark = match self.theme {
            ThemeMode::System => dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        };
        let system = (!self.palette.has_accent()).then_some(accent);
        theme::palette(self.palette, dark, self.accent.or(system), self.opacity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Space,
    /// The Windows key tapped on its own; only Windows reports it.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    Logo,
    /// A letter or digit key, lowercase.
    Char(char),
    F(u8),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Key {
    /// Whether this opens a row. Held down, such a key must count only once,
    /// or it would answer its own "Press again".
    pub fn opens(self, mods: Mods) -> bool {
        self == Key::Enter || (mods.ctrl && matches!(self, Key::Char('1'..='9')))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(values: &[u8]) -> Image {
        let pixels = values.iter().flat_map(|&v| [v; 4]).collect();
        Image::new(values.len() as u32, 1, pixels)
    }

    #[test]
    fn shrinking_averages_what_each_pixel_covers() {
        // Three pixels into two: the middle one is shared between them.
        let small = row(&[0, 90, 180]).shrunk(2);
        assert_eq!((small.width, small.height), (2, 1));
        assert_eq!(small.pixels, [30, 30, 30, 30, 150, 150, 150, 150]);
        let small = row(&[0, 255, 0, 255]).shrunk(1);
        assert_eq!(small.pixels, [128; 4]);
        assert_eq!(row(&[7, 9]).shrunk(2).pixels, row(&[7, 9]).pixels);
    }

    #[test]
    fn pictures_land_on_whole_pixels() {
        let icon = Image::new(35, 35, vec![0; 35 * 35 * 4]);
        let at = icon.placed(Rect::new(25.0, 116.25, 35.0, 35.0));
        assert_eq!((at.x, at.y, at.w, at.h), (25.0, 116.0, 35.0, 35.0));
        // A much larger picture is fitted to the area.
        let at = icon.placed(Rect::new(10.0, 10.0, 20.0, 20.0));
        assert_eq!((at.w, at.h), (20.0, 20.0));
    }
}
