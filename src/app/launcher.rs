//! The launcher's state: what is typed, listed and selected, and what each
//! key does. It never touches the system; it returns `Effect`s instead.

use std::collections::VecDeque;
use std::path::Path;
use std::time::{Duration, Instant};

use super::config::{Config, Position, Store};
use super::display::Display;
use super::editor::Editor;
use super::files;
use super::history::History;
use super::hotkey::Hotkey;
use super::layout::{self, Layout, Metrics};
use super::model::{
    Action, AppEntry, Effect, Glyph, Host, Item, Key, Mods, Process, Setting, Style,
};
use super::search::{self, Context};
use super::settings;

const MAX_CLIPS: usize = 50;
const MAX_CLIP_BYTES: usize = 100_000;
/// Settings show at least this many rows at once.
const SETTINGS_ROWS: usize = 9;
/// Clicks closer together than this are one double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

enum Mode {
    Search,
    /// The actions of one result; `back` is the list it came from.
    Actions {
        title: String,
        back: Vec<Item>,
        selected: usize,
        scroll: usize,
    },
    Settings {
        setup: bool,
    },
    /// Waiting for the new shortcut.
    Capture {
        setup: bool,
    },
    /// Choosing a font from those installed.
    Fonts {
        all: Vec<String>,
    },
}

pub struct Launcher {
    pub config: Config,
    store: Store,
    history: History,
    host: Box<dyn Host>,
    apps: Vec<AppEntry>,
    clips: VecDeque<String>,
    pub editor: Editor,
    pub items: Vec<Item>,
    pub selected: usize,
    pub scroll: usize,
    mode: Mode,
    /// The row waiting for a second Enter.
    pub armed: Option<usize>,
    /// When it began to wait.
    armed_at: Instant,
    processes: Option<Vec<Process>>,
    folder: Option<files::Folder>,
    autostart: bool,
    installed: Option<bool>,
    /// The connected displays, as the platform last listed them.
    displays: Vec<Display>,
    /// Why the shortcut could not be registered.
    pub hotkey_error: Option<String>,
    /// The tallest the window may be on this screen.
    pub max_height: f32,
}

impl Launcher {
    /// `dir` holds the config and history files.
    pub fn new(dir: &Path, host: Box<dyn Host>) -> Self {
        let store = Store::new(dir);
        let config = store.load();
        let autostart = host.autostart();
        let installed = host.installed();
        Self {
            config,
            store,
            history: History::load(dir.join("history.tsv")),
            host,
            apps: Vec::new(),
            clips: VecDeque::new(),
            editor: Editor::default(),
            items: Vec::new(),
            selected: 0,
            scroll: 0,
            mode: Mode::Search,
            armed: None,
            armed_at: Instant::now(),
            processes: None,
            folder: None,
            autostart,
            installed,
            displays: Vec::new(),
            hotkey_error: None,
            max_height: 2000.0,
        }
    }

    pub fn style(&self) -> Style {
        Style {
            margin: self.config.margin,
            theme: self.config.theme,
            palette: self.config.palette,
            accent: self.config.accent,
            opacity: self.config.opacity,
        }
    }

    pub fn top(&self) -> bool {
        self.config.position == Position::Top
    }

    /// Readies a fresh launcher for a new appearance on screen.
    pub fn show(&mut self) {
        // Changes made by hand to the file apply on the next opening.
        self.config = self.store.load();
        self.refresh_environment();
        self.editor.set("");
        self.processes = None;
        self.folder = None;
        if self.config.setup_done {
            self.mode = Mode::Search;
        } else {
            self.mode = Mode::Settings { setup: true };
        }
        self.refresh();
    }

    pub fn refresh_environment(&mut self) {
        self.autostart = self.host.autostart();
        self.installed = self.host.installed();
        if matches!(self.mode, Mode::Settings { .. }) {
            self.rebuild();
        }
    }

    pub fn set_displays(&mut self, displays: Vec<Display>) {
        if displays == self.displays {
            return;
        }
        self.displays = displays;
        if matches!(self.mode, Mode::Settings { .. }) {
            self.rebuild();
        }
    }

    /// The index, in the displays last set, of the one to be on.
    pub fn display(&self, pointer: Option<usize>) -> Option<usize> {
        self.config.display.pick(&self.displays, pointer)
    }

    pub fn set_apps(&mut self, apps: Vec<AppEntry>) {
        self.apps = apps;
        if matches!(self.mode, Mode::Search) {
            self.rebuild();
        }
    }

    pub fn clipboard_changed(&mut self, text: String) {
        if !self.config.clipboard_history || text.trim().is_empty() || text.len() > MAX_CLIP_BYTES {
            return;
        }
        self.clips.retain(|c| *c != text);
        self.clips.push_front(text);
        self.clips.truncate(MAX_CLIPS);
    }

    /// The name of the open list, shown before the query.
    pub fn chip(&self) -> Option<&str> {
        match &self.mode {
            Mode::Search => None,
            Mode::Actions { title, .. } => Some(title),
            Mode::Settings { setup: true } | Mode::Capture { setup: true } => Some("Set up Sanly"),
            Mode::Settings { setup: false } | Mode::Capture { setup: false } => Some("Settings"),
            Mode::Fonts { .. } => Some("Font"),
        }
    }

    pub fn placeholder(&self) -> &str {
        match self.mode {
            Mode::Search => "Search apps, calculate or search the web",
            Mode::Actions { .. } => "Choose an action",
            Mode::Settings { setup: true } => "Change with ← →, then Finish",
            Mode::Settings { setup: false } => "Filter settings",
            Mode::Capture { .. } if self.host.has_logo_tap() => {
                "Press new keys or tap the Windows key, or Esc"
            }
            Mode::Capture { .. } => "Press the new shortcut, or Esc",
            Mode::Fonts { .. } => "Type to find a font",
        }
    }

    /// Waiting for a new shortcut, so the current one must not fire.
    pub fn capturing(&self) -> bool {
        matches!(self.mode, Mode::Capture { .. })
    }

    /// The tray menu's way in; Linux has no tray icon.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn open_settings(&mut self) {
        self.show();
        if self.config.setup_done {
            self.enter_settings(false);
        }
    }

    pub fn in_settings(&self) -> bool {
        matches!(
            self.mode,
            Mode::Settings { .. } | Mode::Capture { .. } | Mode::Fonts { .. }
        )
    }

    pub fn choosing_font(&self) -> bool {
        matches!(self.mode, Mode::Fonts { .. })
    }

    /// Whether Esc leads back to another list, rather than closing.
    pub fn has_back(&self) -> bool {
        !matches!(self.mode, Mode::Search | Mode::Settings { setup: true })
    }

    /// Whether the list reads from its first row downward. Settings always do;
    /// results start next to the search box.
    pub fn downward(&self) -> bool {
        self.top() || self.in_settings()
    }

    fn sections(&self) -> Vec<&'static str> {
        self.items.iter().map(|i| i.section).collect()
    }

    fn row_limit(&self) -> usize {
        let limit = self.config.max_results as usize;
        if self.in_settings() {
            limit.max(SETTINGS_ROWS)
        } else {
            limit
        }
    }

    /// The sizes the chosen text size gives.
    pub fn metrics(&self) -> Metrics {
        Metrics::new(self.config.font_size)
    }

    fn visible_rows(&self, sections: &[&'static str]) -> usize {
        layout::fitting_rows(
            sections,
            self.scroll,
            self.row_limit(),
            self.max_height,
            self.metrics(),
        )
    }

    pub fn layout(&self) -> Layout {
        let sections = self.sections();
        let visible = self.visible_rows(&sections);
        layout::layout(
            &sections,
            self.scroll,
            visible,
            self.top(),
            self.downward(),
            self.metrics(),
        )
    }

    fn keep_selection_visible(&mut self) {
        let sections = self.sections();
        // Fill the list from the end when rows have gone away.
        while self.scroll > 0 && self.scroll + self.visible_rows(&sections) >= sections.len() {
            self.scroll -= 1;
            if self.scroll + self.visible_rows(&sections) < sections.len() {
                self.scroll += 1;
                break;
            }
        }
        if self.selected < self.scroll {
            self.scroll = self.selected;
        }
        while self.scroll < self.selected
            && self.selected >= self.scroll + self.visible_rows(&sections)
        {
            self.scroll += 1;
        }
    }

    /// Lists afresh, from the first row.
    fn refresh(&mut self) {
        self.selected = 0;
        self.scroll = 0;
        self.rebuild();
    }

    /// Lists again, keeping the selected position.
    fn rebuild(&mut self) {
        self.armed = None;
        let query = self.editor.text();
        match self.mode {
            Mode::Fonts { ref all } => {
                self.items = settings::font_rows(all, &self.config.font, &query);
            }
            Mode::Search => {
                self.items = search::search(
                    &query,
                    &mut Context {
                        apps: &self.apps,
                        history: &self.history,
                        config: &self.config,
                        clips: &self.clips,
                        host: self.host.as_ref(),
                        processes: &mut self.processes,
                        folder: &mut self.folder,
                    },
                );
            }
            Mode::Settings { setup } | Mode::Capture { setup } => {
                self.items = settings::rows(&settings::State {
                    config: &self.config,
                    setup,
                    autostart: self.autostart,
                    installed: self.installed,
                    desktop_shortcut: self.host.offers_desktop_shortcut(),
                    hotkey_error: self.hotkey_error.as_deref(),
                    capturing: matches!(self.mode, Mode::Capture { .. }),
                    clips: self.clips.len(),
                    recent: self.history.len(),
                    displays: &self.displays,
                    filter: &query,
                });
            }
            Mode::Actions { .. } => {}
        }
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.keep_selection_visible();
    }

    /// Positive steps go away from the search box.
    fn step(&mut self, by: isize, wrap: bool) {
        let count = self.items.len() as isize;
        if count == 0 {
            return;
        }
        let next = self.selected as isize + by;
        self.selected = if wrap {
            next.rem_euclid(count) as usize
        } else {
            next.clamp(0, count - 1) as usize
        };
        self.armed = None;
        self.keep_selection_visible();
    }

    /// Moves `rows` down the screen (negative is up).
    fn move_on_screen(&mut self, rows: isize, wrap: bool) {
        let direction = if self.downward() { 1 } else { -1 };
        self.step(rows * direction, wrap);
    }

    /// Back to the list the actions came from, if they are open.
    fn leave_actions(&mut self) {
        if let Mode::Actions {
            back,
            selected,
            scroll,
            ..
        } = &mut self.mode
        {
            self.items = std::mem::take(back);
            self.selected = *selected;
            self.scroll = *scroll;
            self.armed = None;
            self.mode = Mode::Search;
        }
    }

    /// Escape: one level back, then close.
    fn back(&mut self) -> Vec<Effect> {
        match self.mode {
            Mode::Search => return vec![Effect::Hide],
            Mode::Actions { .. } => self.leave_actions(),
            Mode::Settings { setup: true } => return vec![Effect::Hide],
            Mode::Settings { setup: false } => {
                self.mode = Mode::Search;
                self.editor.set("");
                self.refresh();
            }
            Mode::Capture { setup } => {
                self.mode = Mode::Settings { setup };
                self.rebuild();
            }
            Mode::Fonts { .. } => self.close_fonts(),
        }
        Vec::new()
    }

    /// Lists the installed fonts, starting at the one in use.
    fn open_fonts(&mut self) {
        let all = self.host.fonts();
        self.mode = Mode::Fonts { all };
        self.editor.set("");
        self.refresh();
        let current = Action::UseFont(self.config.font.clone());
        self.select(&current);
    }

    /// Back from the fonts to the settings row that opened them.
    fn close_fonts(&mut self) {
        self.mode = Mode::Settings { setup: false };
        self.editor.set("");
        self.refresh();
        self.select(&Action::Setting(Setting::Font));
    }

    /// Selects the row that does `action`, if it is listed.
    fn select(&mut self, action: &Action) {
        if let Some(at) = self.items.iter().position(|i| i.action == *action) {
            self.selected = at;
            self.keep_selection_visible();
        }
    }

    fn actions_of(&self, item: &Item) -> Vec<Item> {
        let row = |icon, title: &str, action: Action, verb| {
            Item::new("Actions", icon, title, "", action).verb(verb)
        };
        let elevate = self.host.can_elevate();
        match &item.action {
            Action::Launch { id, .. } => {
                let app = self.apps.iter().find(|a| &a.id == id);
                let mut rows = vec![row(Glyph::Open, "Open", item.action.clone(), "Open")];
                if elevate {
                    let admin = Action::Launch {
                        id: id.clone(),
                        admin: true,
                    };
                    rows.push(row(Glyph::Shield, "Run as administrator", admin, "Run"));
                }
                if let Some(path) = app.and_then(|a| a.path.clone()) {
                    rows.push(row(
                        Glyph::Folder,
                        "Show in folder",
                        Action::Reveal(path.clone()),
                        "Open",
                    ));
                    rows.push(row(Glyph::Copy, "Copy path", Action::Copy(path), "Copy"));
                }
                if let Some(app) = app {
                    rows.push(row(
                        Glyph::Copy,
                        "Copy name",
                        Action::Copy(app.name.clone()),
                        "Copy",
                    ));
                }
                if self.history.contains(id) {
                    rows.push(row(
                        Glyph::Trash,
                        "Remove from recent",
                        Action::ForgetApp(id.clone()),
                        "Remove",
                    ));
                }
                rows
            }
            Action::Run { command, .. } => {
                let mut rows = vec![row(Glyph::Terminal, "Run", item.action.clone(), "Run")];
                if elevate {
                    let admin = Action::Run {
                        command: command.clone(),
                        admin: true,
                    };
                    rows.push(row(Glyph::Shield, "Run as administrator", admin, "Run"));
                }
                rows.push(row(
                    Glyph::Copy,
                    "Copy command",
                    Action::Copy(command.clone()),
                    "Copy",
                ));
                rows
            }
            Action::Open(path) if item.section == files::SECTION => vec![
                row(Glyph::Open, "Open", item.action.clone(), "Open"),
                row(
                    Glyph::Folder,
                    "Show in folder",
                    Action::Reveal(path.clone()),
                    "Open",
                ),
                row(Glyph::Copy, "Copy path", Action::Copy(path.clone()), "Copy"),
            ],
            Action::Open(url) => vec![
                row(Glyph::Open, "Open", item.action.clone(), "Open"),
                row(Glyph::Copy, "Copy link", Action::Copy(url.clone()), "Copy"),
            ],
            Action::Copy(text) => {
                let mut rows = vec![row(Glyph::Copy, "Copy", item.action.clone(), "Copy")];
                if item.section == "Clipboard" {
                    rows.push(row(
                        Glyph::Trash,
                        "Remove",
                        Action::ForgetClip(text.clone()),
                        "Remove",
                    ));
                    rows.push(row(
                        Glyph::Trash,
                        "Clear clipboard history",
                        Action::Setting(Setting::ClearClipboard),
                        "Clear",
                    ));
                }
                rows
            }
            _ => Vec::new(),
        }
    }

    fn open_actions(&mut self) {
        if !matches!(self.mode, Mode::Search) {
            return;
        }
        let Some(item) = self.items.get(self.selected).filter(|i| i.has_actions) else {
            return;
        };
        let title = item.title.chars().take(24).collect();
        let rows = self.actions_of(item);
        if rows.is_empty() {
            return;
        }
        self.mode = Mode::Actions {
            title,
            back: std::mem::replace(&mut self.items, rows),
            selected: self.selected,
            scroll: self.scroll,
        };
        self.selected = 0;
        self.scroll = 0;
        self.armed = None;
    }

    fn now(&self) -> u64 {
        self.host.unix_time()
    }

    fn activate(&mut self, admin: bool) -> Vec<Effect> {
        let Some(item) = self.items.get(self.selected) else {
            return Vec::new();
        };
        if item.confirm && self.armed != Some(self.selected) {
            self.armed = Some(self.selected);
            self.armed_at = Instant::now();
            return Vec::new();
        }
        let action = item.action.clone();
        self.armed = None;
        self.perform(action, admin)
    }

    fn perform(&mut self, action: Action, as_admin: bool) -> Vec<Effect> {
        match action {
            Action::None => Vec::new(),
            Action::Launch { id, admin } => {
                self.history.record(&id, self.now());
                let admin = admin || (as_admin && self.host.can_elevate());
                vec![Effect::Launch { id, admin }, Effect::Hide]
            }
            Action::Open(target) => vec![Effect::Open(target), Effect::Hide],
            Action::Copy(text) => vec![Effect::Copy(text), Effect::Hide],
            Action::CopySecret(text) => vec![Effect::CopySecret(text), Effect::Hide],
            Action::Run { command, admin } => {
                let admin = admin || (as_admin && self.host.can_elevate());
                vec![Effect::Run { command, admin }, Effect::Hide]
            }
            Action::Reveal(path) => vec![Effect::Reveal(path), Effect::Hide],
            Action::Power(power) => vec![Effect::Hide, Effect::Power(power)],
            Action::Media(media) => vec![Effect::Media(media), Effect::Hide],
            Action::Kill(pid) => {
                // The list may be old, and the number since given to another
                // program, which must not be the one that ends.
                let mut now = search::running(self.host.as_ref());
                let name_in = |list: &[Process]| {
                    let found = list.iter().find(|p| p.pid == pid);
                    found.map(|p| p.name.clone())
                };
                let listed = self.processes.as_deref().and_then(name_in);
                let same = listed.is_some() && listed == name_in(&now);
                now.retain(|p| p.pid != pid);
                self.processes = Some(now);
                self.rebuild();
                if same {
                    vec![Effect::Kill(pid)]
                } else {
                    Vec::new()
                }
            }
            Action::Complete(text) => {
                self.mode = Mode::Search;
                self.editor.set(&text);
                self.refresh();
                Vec::new()
            }
            Action::EnterSettings => {
                self.enter_settings(false);
                Vec::new()
            }
            Action::EnterSetup => {
                self.enter_settings(true);
                Vec::new()
            }
            Action::Setting(setting) => self.apply_setting(setting),
            Action::UseFont(name) => {
                self.config.font = name;
                self.store.save(&self.config);
                self.close_fonts();
                vec![Effect::Restyle]
            }
            Action::EnableClipboard => {
                self.config.clipboard_history = true;
                self.store.save(&self.config);
                self.rebuild();
                vec![Effect::WatchClipboard(true)]
            }
            Action::ForgetClip(text) => {
                self.clips.retain(|c| *c != text);
                self.leave_actions();
                self.rebuild();
                Vec::new()
            }
            Action::ForgetApp(id) => {
                self.history.forget(&id);
                self.leave_actions();
                self.rebuild();
                Vec::new()
            }
            Action::Quit => vec![Effect::Quit],
        }
    }

    fn enter_settings(&mut self, setup: bool) {
        self.mode = Mode::Settings { setup };
        self.editor.set("");
        self.refresh();
    }

    /// Enter on a settings row.
    fn apply_setting(&mut self, setting: Setting) -> Vec<Effect> {
        match setting {
            Setting::Hotkey => {
                let setup = matches!(self.mode, Mode::Settings { setup: true });
                self.mode = Mode::Capture { setup };
                self.rebuild();
                Vec::new()
            }
            Setting::Font => {
                self.open_fonts();
                Vec::new()
            }
            Setting::Install => vec![Effect::Install],
            Setting::Uninstall => vec![Effect::Uninstall],
            Setting::DesktopShortcut => vec![Effect::DesktopShortcut],
            Setting::OpenConfig => {
                self.store.save(&self.config);
                vec![Effect::OpenConfig, Effect::Hide]
            }
            Setting::ClearClipboard => {
                self.clips.clear();
                self.leave_actions();
                self.rebuild();
                Vec::new()
            }
            Setting::ClearRecent => {
                self.history.clear();
                self.rebuild();
                Vec::new()
            }
            Setting::Finish => {
                self.config.setup_done = true;
                self.store.save(&self.config);
                self.mode = Mode::Search;
                self.editor.set("");
                self.refresh();
                Vec::new()
            }
            Setting::Quit => vec![Effect::Quit],
            _ => self.adjust(setting, 1, false, true),
        }
    }

    /// Left, Right or Enter on a setting that has a value.
    fn adjust(&mut self, setting: Setting, by: i32, large: bool, wrap: bool) -> Vec<Effect> {
        let effects = match setting {
            Setting::Autostart => {
                self.autostart = !self.autostart;
                vec![Effect::SetAutostart(self.autostart)]
            }
            Setting::Clipboard => {
                self.config.clipboard_history = !self.config.clipboard_history;
                if !self.config.clipboard_history {
                    self.clips.clear();
                }
                vec![Effect::WatchClipboard(self.config.clipboard_history)]
            }
            Setting::Display => {
                self.config.display = self.config.display.step(&self.displays, by);
                vec![Effect::ChangeDisplay]
            }
            _ if settings::change(&mut self.config, setting, by, large, wrap) => {
                vec![Effect::Restyle]
            }
            _ => return Vec::new(),
        };
        self.store.save(&self.config);
        self.rebuild();
        effects
    }

    fn selected_setting(&self) -> Option<Setting> {
        match self.items.get(self.selected)?.action {
            Action::Setting(setting) => Some(setting),
            _ => None,
        }
    }

    fn capture(&mut self, key: Key, mods: Mods) -> Vec<Effect> {
        if key == Key::Escape && mods == Mods::default() {
            return self.back();
        }
        let Some(hotkey) = (Hotkey { mods, key }).usable() else {
            return Vec::new();
        };
        if !matches!(
            key,
            Key::Char(_) | Key::F(_) | Key::Space | Key::Enter | Key::Tab | Key::Logo
        ) {
            return Vec::new();
        }
        self.config.hotkey = hotkey.text();
        self.store.save(&self.config);
        self.hotkey_error = None;
        self.back();
        vec![Effect::SetHotkey(self.config.hotkey.clone())]
    }

    /// Copies what is selected, if it is text.
    fn copy_selected(&self) -> Option<Effect> {
        match &self.items.get(self.selected)?.action {
            Action::Copy(text) => Some(Effect::Copy(text.clone())),
            Action::CopySecret(text) => Some(Effect::CopySecret(text.clone())),
            Action::Open(target) => Some(Effect::Copy(target.clone())),
            Action::Run { command, .. } => Some(Effect::Copy(command.clone())),
            _ => None,
        }
    }

    fn selected_path(&self) -> Option<String> {
        let item = self.items.get(self.selected)?;
        match &item.action {
            Action::Launch { id, .. } => self.apps.iter().find(|a| &a.id == id)?.path.clone(),
            Action::Open(path) if item.section == files::SECTION => Some(path.clone()),
            _ => None,
        }
    }

    /// Opens the row at `place` among those shown, the best match being 0.
    fn open_place(&mut self, place: usize) -> Vec<Effect> {
        if self.in_settings() || place >= self.visible_rows(&self.sections()) {
            return Vec::new();
        }
        self.hover(self.scroll + place);
        self.activate(false)
    }

    fn edited(&mut self) {
        if matches!(self.mode, Mode::Actions { .. }) {
            self.mode = Mode::Search;
        }
        self.refresh();
    }

    /// A key press. Characters that type text arrive through `type_text` too.
    pub fn key(&mut self, key: Key, mods: Mods) -> Vec<Effect> {
        if matches!(self.mode, Mode::Capture { .. }) {
            return self.capture(key, mods);
        }
        let Mods {
            ctrl,
            shift,
            alt,
            logo,
        } = mods;
        if alt || logo {
            return Vec::new();
        }
        let page = self.row_limit() as isize;
        match key {
            Key::Escape => return self.back(),
            Key::Enter => return self.activate(ctrl && shift),
            Key::Up => self.move_on_screen(-1, true),
            Key::Down => self.move_on_screen(1, true),
            Key::PageUp => self.move_on_screen(-page, false),
            Key::PageDown => self.move_on_screen(page, false),
            Key::Char('p') if ctrl => self.move_on_screen(-1, true),
            Key::Char('n') if ctrl => self.move_on_screen(1, true),
            Key::Tab if shift => {
                if matches!(self.mode, Mode::Actions { .. }) {
                    self.leave_actions();
                }
            }
            Key::Tab => match self.items.get(self.selected) {
                Some(Item {
                    action: Action::Complete(text),
                    ..
                })
                | Some(Item {
                    browse: Some(text), ..
                }) => return self.perform(Action::Complete(text.clone()), false),
                _ => self.open_actions(),
            },
            Key::Left | Key::Right if self.in_settings() => {
                if let Some(setting) = self.selected_setting() {
                    let by = if key == Key::Left { -1 } else { 1 };
                    return self.adjust(setting, by, shift, false);
                }
            }
            Key::Left => self.editor.left(ctrl, shift),
            Key::Right => self.editor.right(ctrl, shift),
            Key::Home => self.editor.home(shift),
            Key::End => self.editor.end(shift),
            Key::Backspace
                if self.editor.is_empty() && matches!(self.mode, Mode::Actions { .. }) =>
            {
                self.leave_actions();
            }
            Key::Backspace
                if self.editor.is_empty()
                    && matches!(
                        self.mode,
                        Mode::Settings { setup: false } | Mode::Fonts { .. }
                    ) =>
            {
                return self.back();
            }
            Key::Backspace => {
                self.editor.backspace(ctrl);
                self.edited();
            }
            Key::Delete => {
                self.editor.delete(ctrl);
                self.edited();
            }
            Key::Char('a') if ctrl => self.editor.select_all(),
            Key::Char('c') if ctrl && shift => {
                if let Some(path) = self.selected_path() {
                    return vec![Effect::Copy(path), Effect::Hide];
                }
            }
            Key::Char('c') if ctrl => {
                return match self.editor.selection() {
                    Some(text) => vec![Effect::Copy(text)],
                    None => self
                        .copy_selected()
                        .map_or_else(Vec::new, |copy| vec![copy, Effect::Hide]),
                };
            }
            Key::Char(digit @ '1'..='9') if ctrl && !shift => {
                return self.open_place(usize::from(digit as u8 - b'1'));
            }
            Key::Char('x') if ctrl => {
                if let Some(text) = self.editor.selection() {
                    self.editor.delete_selection();
                    self.edited();
                    return vec![Effect::Copy(text)];
                }
            }
            Key::Char('v') if ctrl => return vec![Effect::RequestPaste],
            Key::Char('e') if ctrl && shift => {
                if let Some(path) = self.selected_path() {
                    return vec![Effect::Reveal(path), Effect::Hide];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Typed or pasted characters.
    pub fn type_text(&mut self, text: &str) {
        if matches!(self.mode, Mode::Capture { .. }) || !text.chars().any(|c| !c.is_control()) {
            return;
        }
        self.editor.insert(text);
        self.edited();
    }

    /// The pointer moved over a row.
    pub fn hover(&mut self, row: usize) -> bool {
        if row >= self.items.len() || row == self.selected {
            return false;
        }
        self.selected = row;
        self.armed = None;
        true
    }

    pub fn click(&mut self, row: usize) -> Vec<Effect> {
        if row >= self.items.len() {
            return Vec::new();
        }
        if self.armed == Some(row) && self.armed_at.elapsed() < DOUBLE_CLICK {
            return Vec::new();
        }
        self.hover(row);
        self.activate(false)
    }

    pub fn right_click(&mut self, row: usize) {
        if row < self.items.len() {
            self.hover(row);
            self.open_actions();
        }
    }

    /// The wheel moved `rows` down the screen.
    pub fn wheel(&mut self, rows: isize) {
        self.move_on_screen(rows, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model::Key;
    use crate::app::testing::{FakeHost, apps, displays, temp_dir};

    const NONE: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: false,
        logo: false,
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };

    fn launcher(name: &str, setup_done: bool) -> Launcher {
        let dir = temp_dir(name);
        let config = Config {
            setup_done,
            ..Config::default()
        };
        Store::new(&dir).save(&config);
        let mut launcher = Launcher::new(&dir, Box::new(FakeHost));
        launcher.set_apps(apps(&["Firefox", "Files", "Terminal"]));
        launcher.show();
        launcher
    }

    #[test]
    fn a_font_is_chosen_from_the_installed_ones() {
        let mut l = launcher("fonts", true);
        l.type_text("sanly settings");
        l.key(Key::Enter, NONE);
        l.type_text("font");
        let titles = |l: &Launcher| l.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&l), ["Font", "Font size"]);

        l.key(Key::Enter, NONE);
        assert!(l.choosing_font());
        assert_eq!(titles(&l), ["System font", "Arial", "Consolas", "Georgia"]);
        l.type_text("geo");
        assert_eq!(l.key(Key::Enter, NONE), [Effect::Restyle]);
        assert_eq!(l.config.font, "Georgia");
        // Back in the settings, on the row that was left.
        assert!(!l.choosing_font());
        assert_eq!(l.items[l.selected].title, "Font");
        assert_eq!(l.items[l.selected].subtitle, "Georgia");

        // It opens at the font in use, and Esc keeps it.
        l.key(Key::Enter, NONE);
        assert_eq!(l.items[l.selected].title, "Georgia");
        l.key(Key::Escape, NONE);
        assert_eq!(l.config.font, "Georgia");
        assert!(l.in_settings());
    }

    #[test]
    fn the_windows_key_alone_can_be_the_shortcut() {
        let mut l = launcher("logo", true);
        l.config.hotkey = "Alt+Space".into();
        l.type_text("sanly settings");
        l.key(Key::Enter, NONE);
        l.type_text("shortcut");
        l.key(Key::Enter, NONE);
        assert!(l.capturing());
        let chosen = Hotkey::parse("win").unwrap().text();
        assert_eq!(l.key(Key::Logo, NONE), [Effect::SetHotkey(chosen.clone())]);
        assert_eq!(l.config.hotkey, chosen);
        assert!(l.items[l.selected].subtitle.contains("Ctrl+Esc"));
    }

    #[test]
    fn a_smaller_font_makes_a_shorter_window() {
        let mut l = launcher("font-size", true);
        l.type_text("fire");
        let before = l.layout().height;
        l.config.font_size = 11;
        assert!(l.layout().height < before);
    }

    #[test]
    fn opening_an_app_records_it() {
        let mut l = launcher("open", true);
        assert!(l.items.is_empty());
        l.type_text("fire");
        assert_eq!(
            l.key(Key::Enter, NONE),
            [
                Effect::Launch {
                    id: "Firefox".into(),
                    admin: false
                },
                Effect::Hide
            ]
        );
        l.show();
        assert_eq!(l.items[0].title, "Firefox");
        assert_eq!(l.items[0].section, "Recent");
    }

    #[test]
    fn up_moves_away_from_a_box_at_the_bottom() {
        let mut l = launcher("move", true);
        l.type_text("fi");
        l.key(Key::Up, NONE);
        assert_eq!(l.selected, 1);
        l.key(Key::Down, NONE);
        assert_eq!(l.selected, 0);
        l.config.position = Position::Top;
        l.key(Key::Down, NONE);
        assert_eq!(l.selected, 1);
    }

    #[test]
    fn tab_opens_actions_and_escape_returns() {
        let mut l = launcher("actions", true);
        l.type_text("term");
        l.key(Key::Tab, NONE);
        assert_eq!(l.chip(), Some("Terminal"));
        assert_eq!(l.items[0].title, "Open");
        assert!(l.key(Key::Escape, NONE).is_empty());
        assert_eq!(l.chip(), None);
        assert_eq!(l.items[0].title, "Terminal");
        assert_eq!(l.key(Key::Escape, NONE), [Effect::Hide]);
    }

    #[test]
    fn destructive_commands_wait_for_a_second_enter() {
        let mut l = launcher("confirm", true);
        l.type_text("restart");
        assert!(l.key(Key::Enter, NONE).is_empty());
        assert_eq!(l.armed, Some(0));
        assert_eq!(l.key(Key::Enter, NONE).len(), 2);
    }

    #[test]
    fn a_double_click_is_not_a_second_thought() {
        let mut l = launcher("double-click", true);
        l.type_text("restart");
        assert!(l.click(0).is_empty());
        assert!(l.click(0).is_empty());
        assert_eq!(l.armed, Some(0));
        l.armed_at = Instant::now().checked_sub(DOUBLE_CLICK).unwrap();
        assert_eq!(l.click(0).len(), 2);
    }

    #[test]
    fn only_the_program_that_was_listed_is_ended() {
        let mut l = launcher("kill", true);
        l.type_text("kill fire");
        l.key(Key::Enter, NONE);
        assert_eq!(l.key(Key::Enter, NONE), [Effect::Kill(10)]);
        assert_eq!(l.items[0].title, "No matching process");

        // Its number now belongs to a program with another name.
        l.show();
        l.type_text("kill fire");
        l.processes.as_mut().unwrap()[0].name = "firewall".into();
        l.type_text("w");
        l.key(Key::Enter, NONE);
        assert!(l.key(Key::Enter, NONE).is_empty());
    }

    #[test]
    fn a_number_opens_the_row_at_that_place() {
        let mut l = launcher("place", true);
        l.type_text("fi");
        let second = l.items[1].title.clone();
        let effects = l.key(Key::Char('2'), CTRL);
        let launch = Effect::Launch {
            id: second,
            admin: false,
        };
        assert_eq!(effects, [launch, Effect::Hide]);
        assert!(l.key(Key::Char('9'), CTRL).is_empty());
        // It asks before it does harm, like Enter.
        l.show();
        l.type_text("restart");
        assert!(l.key(Key::Char('1'), CTRL).is_empty());
        assert_eq!(l.armed, Some(0));
        assert!(Key::Char('1').opens(CTRL) && Key::Enter.opens(NONE));
        assert!(!Key::Char('1').opens(NONE) && !Key::Down.opens(NONE));
    }

    #[test]
    fn tab_looks_into_a_folder() {
        let mut l = launcher("browse", true);
        l.type_text("~/doc");
        l.key(Key::Tab, NONE);
        assert_eq!(l.editor.text(), "~/Documents/");
        l.editor.set("");
        l.type_text("~/notes");
        l.key(Key::Tab, NONE);
        let titles: Vec<_> = l.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Open", "Show in folder", "Copy path"]);
        assert!(l.has_back());
    }

    #[test]
    fn clearing_the_clipboard_stays_in_the_settings() {
        let mut l = launcher("clear-clips", true);
        l.config.clipboard_history = true;
        l.clipboard_changed("one".into());
        l.type_text("sanly settings");
        l.key(Key::Enter, NONE);
        l.type_text("clear");
        assert_eq!(l.items.len(), 2);
        l.key(Key::Enter, NONE);
        assert!(l.in_settings());
        assert_eq!(l.items.len(), 1);
        assert_eq!(l.items[0].subtitle, "Nothing remembered");
    }

    #[test]
    fn first_run_opens_setup_until_finished() {
        let mut l = launcher("setup", false);
        assert_eq!(l.chip(), Some("Set up Sanly"));
        let finish = l
            .items
            .iter()
            .position(|i| i.action == Action::Setting(Setting::Finish))
            .unwrap();
        l.click(finish);
        assert_eq!(l.chip(), None);
        l.show();
        assert_eq!(l.chip(), None);
    }

    #[test]
    fn settings_change_and_persist() {
        let mut l = launcher("settings", true);
        l.type_text("settings");
        l.key(Key::Enter, NONE);
        assert!(l.in_settings());
        l.type_text("corner");
        assert_eq!(l.items.len(), 1);
        assert_eq!(l.key(Key::Right, NONE), [Effect::Restyle]);
        assert_eq!(l.config.corner_radius, 14);
        for _ in 0..40 {
            l.key(Key::Left, NONE);
        }
        assert_eq!(l.config.corner_radius, 0);
        l.show();
        assert_eq!(l.config.corner_radius, 0);
    }

    #[test]
    fn a_display_is_chosen_and_kept_while_it_is_away() {
        let mut l = launcher("display", true);
        l.set_displays(displays());
        assert_eq!(l.display(Some(1)), Some(1));
        l.type_text("sanly settings");
        l.key(Key::Enter, NONE);
        l.type_text("display");
        assert_eq!(l.items[0].value, "Follow mouse");
        for value in ["Main", "eDP-1", "HDMI-1"] {
            assert_eq!(l.key(Key::Right, NONE), [Effect::ChangeDisplay]);
            assert_eq!(l.items[0].value, value);
        }
        assert_eq!(l.display(Some(0)), Some(1));

        // Unplugged, then back.
        l.set_displays(displays()[..1].to_vec());
        assert_eq!(l.items[0].value, "Not connected");
        assert_eq!(l.display(None), Some(0));
        l.set_displays(displays());
        l.show();
        assert_eq!(l.display(Some(0)), Some(1));
    }

    #[test]
    fn a_new_shortcut_is_captured() {
        let mut l = launcher("capture", true);
        l.type_text("settings");
        l.key(Key::Enter, NONE);
        l.type_text("shortcut");
        l.key(Key::Enter, NONE);
        assert!(l.key(Key::Char('k'), NONE).is_empty());
        assert_eq!(
            l.key(Key::Char('k'), Mods { alt: true, ..CTRL }),
            [Effect::SetHotkey("Ctrl+Alt+K".into())]
        );
        assert_eq!(l.config.hotkey, "Ctrl+Alt+K");
    }

    #[test]
    fn keeps_clipboard_history_only_when_asked() {
        let mut l = launcher("clips", true);
        l.clipboard_changed("secret".into());
        l.type_text("clip");
        assert_eq!(l.key(Key::Enter, NONE), [Effect::WatchClipboard(true)]);
        assert_eq!(l.items[0].title, "Nothing copied yet");
        l.clipboard_changed("one".into());
        l.clipboard_changed("two".into());
        l.clipboard_changed("one".into());
        l.show();
        l.type_text("clip");
        let titles: Vec<_> = l.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["one", "two"]);
    }

    #[test]
    fn the_selection_stays_on_screen() {
        let mut l = launcher("scroll", true);
        l.config.max_results = 3;
        l.set_apps(apps(&[
            "App 1", "App 2", "App 3", "App 4", "App 5", "App 6",
        ]));
        l.type_text("app");
        for _ in 0..5 {
            l.key(Key::Up, NONE);
        }
        assert_eq!(l.selected, 5);
        assert!(
            l.layout()
                .entries
                .iter()
                .any(|(e, _)| *e == layout::Entry::Row(5))
        );
        l.key(Key::PageDown, NONE);
        l.key(Key::PageDown, NONE);
        assert_eq!((l.selected, l.scroll), (0, 0));
    }
}
