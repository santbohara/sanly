//! The Windows launcher: a layered window, a global shortcut and a tray icon.

mod apps;
mod canvas;
mod install;
mod system;
mod winkey;

use std::cell::RefCell;
use std::error::Error;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use self::canvas::Renderer;
use self::system::WindowsHost;
use self::winkey::WinKey;
use crate::Command;
use crate::app::display::Display;
use crate::app::focus::{self, SETTLE, Verdict};
use crate::app::hotkey::Hotkey;
use crate::app::launcher::Launcher;
use crate::app::layout::Layout;
use crate::app::model::{AppEntry, Effect, Key, Mods};

const CLASS: PCWSTR = w!("SanlyWindow");
const HOTKEY_ID: i32 = 1;
const TRAY_ID: u32 = 1;
const FOCUS_TIMER: usize = 1;
const WM_SANLY_COMMAND: u32 = WM_APP + 1;
const WM_SANLY_APPS: u32 = WM_APP + 2;
const WM_SANLY_TRAY: u32 = WM_APP + 3;
const WM_SANLY_BLUR: u32 = WM_APP + 4;
const WM_SANLY_WINKEY: u32 = WM_APP + 5;
const MENU_SHOW: usize = 1;
const MENU_SETTINGS: usize = 2;
const MENU_QUIT: usize = 3;
/// The app list is read again on opening after this long.
const RESCAN_AFTER: Duration = Duration::from_secs(30);

/// `text` as terminated UTF-16.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct App {
    window: HWND,
    launcher: Launcher,
    renderer: Renderer,
    visible: bool,
    focus: focus::Watch,
    scale: f32,
    /// The display it is on.
    display: String,
    /// The area of that display free of the taskbar.
    work: RECT,
    layout: Option<Layout>,
    /// Where the pointer last was, to tell a real movement from a window
    /// appearing under it.
    pointer: Option<(i32, i32)>,
    scan: Sender<u32>,
    scanned: Instant,
    /// The icon size, in device pixels, the apps were last read at.
    icon_size: u32,
    found: Receiver<Vec<AppEntry>>,
    /// The first half of a character outside the basic plane.
    surrogate: u16,
    /// Sent by Explorer when the taskbar starts again.
    taskbar_created: u32,
    listening: bool,
    /// Watches for the Windows key while it is the shortcut.
    winkey: Option<WinKey>,
    /// The installed copy to start once this one has closed.
    restart: Option<PathBuf>,
}

fn tray_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: TRAY_ID,
        ..Default::default()
    }
}

fn add_tray_icon(window: HWND) {
    let mut data = tray_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = WM_SANLY_TRAY;
    let tip = wide("Sanly");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: resource 1 is the icon build.rs embeds; `data` is complete.
    unsafe {
        if let Ok(module) = GetModuleHandleW(None)
            && let Ok(icon) =
                LoadIconW(Some(module.into()), PCWSTR(std::ptr::without_provenance(1)))
        {
            data.hIcon = icon;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
    }
}

fn virtual_key(key: Key) -> Option<u32> {
    Some(match key {
        Key::Space => u32::from(VK_SPACE.0),
        Key::Enter => u32::from(VK_RETURN.0),
        Key::Tab => u32::from(VK_TAB.0),
        Key::F(n) => u32::from(VK_F1.0) + u32::from(n) - 1,
        Key::Char(c) => u32::from(c.to_ascii_uppercase()),
        _ => return None,
    })
}

fn key_of(code: u16) -> Option<Key> {
    Some(match VIRTUAL_KEY(code) {
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_SPACE => Key::Space,
        _ => match code {
            0x30..=0x39 | 0x41..=0x5A => Key::Char((code as u8 as char).to_ascii_lowercase()),
            0x70..=0x7B => Key::F((code - 0x6F) as u8),
            _ => return None,
        },
    })
}

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: reads this thread's keyboard state.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

unsafe extern "system" fn add_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    list: LPARAM,
) -> windows::core::BOOL {
    // SAFETY: `displays` passes a list that outlives the enumeration.
    unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
    true.into()
}

/// The text of a fixed-size, terminated buffer.
fn text_of(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

/// The connected displays, with the area of each that the taskbar leaves.
fn displays() -> Vec<(Display, HMONITOR, RECT)> {
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the list outlives the call, which ends before it is read.
    unsafe {
        let list = LPARAM(&raw mut monitors as isize);
        let _ = EnumDisplayMonitors(None, None, Some(add_monitor), list);
    }
    monitors
        .into_iter()
        .filter_map(|monitor| {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            // SAFETY: the stated size tells Windows this is the longer form.
            let known = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) };
            if !known.as_bool() {
                return None;
            }
            let mut device = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            // SAFETY: the name is terminated and `device` states its size.
            let named = unsafe {
                let adapter = PCWSTR(info.szDevice.as_ptr());
                EnumDisplayDevicesW(adapter, 0, &mut device, EDD_GET_DEVICE_INTERFACE_NAME)
            };
            // Such as \\.\DISPLAY2, which can change; the monitor's own id,
            // which names its model and connector, does not.
            let adapter = text_of(&info.szDevice);
            let own = text_of(&device.DeviceID);
            let id = if named.as_bool() && !own.is_empty() {
                own
            } else {
                adapter.clone()
            };
            let number = adapter.trim_start_matches(|c: char| !c.is_ascii_digit());
            let area = info.monitorInfo.rcMonitor;
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let display = Display {
                id,
                name: format!("{number}: {width} × {height}"),
                main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            };
            Some((display, monitor, info.monitorInfo.rcWork))
        })
        .collect()
}

impl App {
    fn icon_pixels(&self) -> u32 {
        (self.launcher.metrics().icon * self.scale).round() as u32
    }

    fn request_scan(&mut self) {
        self.scanned = Instant::now();
        self.icon_size = self.icon_pixels();
        let _ = self.scan.send(self.icon_size);
    }

    /// Settles on a display and takes its scale. Once open, the launcher
    /// follows its setting and what is connected, but no longer the pointer.
    fn choose_display(&mut self, opening: bool) {
        let displays = displays();
        self.launcher
            .set_displays(displays.iter().map(|(d, ..)| d.clone()).collect());
        let pointer = if opening {
            // SAFETY: the out pointer is to a live local.
            let under = unsafe {
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
            };
            displays.iter().position(|(_, m, _)| *m == under)
        } else {
            displays.iter().position(|(d, ..)| d.id == self.display)
        };
        let Some(at) = self.launcher.display(pointer) else {
            return;
        };
        let (display, monitor, work) = &displays[at];
        self.display = display.id.clone();
        self.work = *work;
        let (mut x, mut y) = (96, 96);
        // SAFETY: both out pointers are to live locals.
        unsafe {
            let _ = GetDpiForMonitor(*monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        }
        self.scale = x as f32 / 96.0;
    }

    fn draw(&mut self) {
        if !self.visible {
            return;
        }
        // Icons are read at the size they are drawn, which follows the text.
        if self.icon_size != self.icon_pixels() {
            self.request_scan();
        }
        let style = self.launcher.style();
        let (dark, accent) = system::appearance();
        let palette = style.colors(dark, accent);
        let margin = style.margin as f32;
        let height = (self.work.bottom - self.work.top) as f32 / self.scale;
        self.launcher.max_height = height - margin - 8.0;
        let Ok(layout) = self.renderer.render(&self.launcher, &palette, self.scale) else {
            return;
        };
        let width = (crate::app::layout::WIDTH * self.scale).round() as i32;
        let height = (layout.height * self.scale).round() as i32;
        let margin = (margin * self.scale).round() as i32;
        let x = self.work.left + (self.work.right - self.work.left - width) / 2;
        let y = if self.launcher.top() {
            self.work.top + margin
        } else {
            self.work.bottom - margin - height
        };
        let _ = self.renderer.present(self.window, x, y);
        self.layout = Some(layout);
    }

    fn show(&mut self) {
        // This reads the settings again, which name the display.
        self.launcher.show();
        self.choose_display(true);
        self.reveal();
    }

    /// Puts the launcher, in whatever state it is, on screen with the keyboard.
    fn reveal(&mut self) {
        if self.scanned.elapsed() > RESCAN_AFTER {
            self.request_scan();
        }
        self.visible = true;
        self.pointer = None;
        self.draw();
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(self.window, SW_SHOW);
        }
        self.focus = focus::Watch::default();
        self.take_focus();
    }

    /// Asks for the keyboard. Windows may refuse, and does not say when the
    /// focus of a window that never had it goes elsewhere, so look again later.
    fn take_focus(&self) {
        // SAFETY: our own window and timer.
        unsafe {
            let _ = SetForegroundWindow(self.window);
            let _ = SetFocus(Some(self.window));
            SetTimer(
                Some(self.window),
                FOCUS_TIMER,
                SETTLE.as_millis() as u32,
                None,
            );
        }
    }

    fn has_focus(&self) -> bool {
        // SAFETY: takes nothing.
        unsafe { GetForegroundWindow() == self.window }
    }

    fn hide(&mut self) {
        if !self.visible {
            return;
        }
        let was_capturing = self.launcher.capturing();
        self.visible = false;
        self.layout = None;
        // SAFETY: our own window.
        unsafe {
            let _ = KillTimer(Some(self.window), FOCUS_TIMER);
            let _ = ShowWindow(self.window, SW_HIDE);
        }
        self.renderer.release();
        if was_capturing {
            self.register_hotkey();
        }
    }

    fn register_hotkey(&mut self) {
        let text = self.launcher.config.hotkey.clone();
        // SAFETY: our own window and id.
        unsafe {
            let _ = UnregisterHotKey(Some(self.window), HOTKEY_ID);
        }
        let hotkey = Hotkey::parse(&text);
        if hotkey.is_some_and(|h| h.key == Key::Logo) {
            self.watch_winkey();
            self.launcher.hotkey_error = match self.winkey {
                Some(_) => None,
                None => Some("Windows would not let Sanly watch that key.".into()),
            };
            return;
        }
        self.winkey = None;
        let registered = hotkey.and_then(|hotkey| {
            let mut mods = MOD_NOREPEAT;
            for (on, flag) in [
                (hotkey.mods.ctrl, MOD_CONTROL),
                (hotkey.mods.alt, MOD_ALT),
                (hotkey.mods.shift, MOD_SHIFT),
                (hotkey.mods.logo, MOD_WIN),
            ] {
                if on {
                    mods |= flag;
                }
            }
            let code = virtual_key(hotkey.key)?;
            // SAFETY: our own window and id.
            unsafe { RegisterHotKey(Some(self.window), HOTKEY_ID, mods, code).ok() }
        });
        self.launcher.hotkey_error = match registered {
            Some(()) => None,
            None => Some(format!(
                "{text} is taken by another program. Choose another."
            )),
        };
    }

    fn watch_winkey(&mut self) {
        if self.winkey.is_none() {
            self.winkey = WinKey::watch(self.window, WM_SANLY_WINKEY);
        }
    }

    /// The shortcut is let go while its replacement is being typed. The
    /// Windows key is watched then, so that it can be chosen.
    fn follow_capture(&mut self, was_capturing: bool) {
        match (was_capturing, self.launcher.capturing()) {
            (false, true) => {
                // SAFETY: our own window and id.
                unsafe {
                    let _ = UnregisterHotKey(Some(self.window), HOTKEY_ID);
                }
                self.watch_winkey();
            }
            (true, false) => self.register_hotkey(),
            _ => {}
        }
    }

    fn watch_clipboard(&mut self, on: bool) {
        if on == self.listening {
            return;
        }
        // SAFETY: our own window.
        let done = unsafe {
            if on {
                AddClipboardFormatListener(self.window)
            } else {
                RemoveClipboardFormatListener(self.window)
            }
        };
        if done.is_ok() {
            self.listening = on;
        }
    }

    fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Hide => self.hide(),
                Effect::Quit => self.quit(),
                Effect::Launch { id, admin } => system::launch(&id, admin),
                Effect::Open(target) => system::open(&target),
                Effect::Copy(text) => {
                    self.launcher.clipboard_changed(text.clone());
                    system::set_clipboard(self.window, &text, false);
                }
                Effect::CopySecret(text) => system::set_clipboard(self.window, &text, true),
                Effect::Run { command, admin } => system::run_command(&command, admin),
                Effect::Reveal(path) => system::reveal(&path),
                Effect::Power(action) => system::power(action),
                Effect::Media(action) => system::media(action),
                Effect::Kill(pid) => system::kill(pid),
                Effect::RequestPaste => {
                    if let Some(text) = system::clipboard_text(self.window, false) {
                        self.launcher.type_text(&text);
                    }
                }
                // `follow_capture` takes the new shortcut.
                Effect::SetHotkey(_) => {}
                Effect::SetAutostart(on) => {
                    system::set_autostart(on);
                    self.launcher.refresh_environment();
                }
                Effect::WatchClipboard(on) => self.watch_clipboard(on),
                Effect::Install => self.install(),
                Effect::Uninstall => {
                    install::uninstall();
                    self.quit();
                }
                Effect::OpenConfig => {
                    let path = system::config_dir().join("config.toml");
                    system::edit(&path.to_string_lossy());
                }
                Effect::ChangeDisplay => self.choose_display(false),
                Effect::DesktopShortcut | Effect::Restyle => {}
            }
        }
    }

    fn install(&mut self) {
        match install::install() {
            Ok(installed) => {
                // Starting at login must run the copy that stays.
                if system::autostart_is_set() {
                    system::write_autostart(Some(&installed));
                }
                self.restart = Some(installed);
                self.quit();
            }
            Err(error) => {
                self.hide();
                fatal(&format!("Sanly could not be installed: {error}"));
            }
        }
    }

    fn quit(&mut self) {
        // SAFETY: our own window; WM_DESTROY ends the message loop.
        unsafe {
            let _ = PostMessageW(Some(self.window), WM_CLOSE, WPARAM(1), LPARAM(0));
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Quit => self.quit(),
            Command::Toggle if self.visible => self.hide(),
            Command::Toggle | Command::Show => self.show(),
        }
    }

    fn tray_menu(&mut self) {
        // SAFETY: the menu is destroyed after use.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("Show Sanly"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Settings"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Without this the menu would not close on a click elsewhere.
            let _ = SetForegroundWindow(self.window);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, self.window, None);
            let _ = DestroyMenu(menu);
            match chosen.0 as usize {
                MENU_SHOW => self.show(),
                MENU_SETTINGS => {
                    self.launcher.open_settings();
                    self.choose_display(true);
                    self.reveal();
                }
                MENU_QUIT => self.quit(),
                _ => {}
            }
        }
    }

    fn pointer_at(&self, lparam: LPARAM) -> (i32, i32, Option<usize>) {
        let x = i32::from((lparam.0 & 0xFFFF) as i16);
        let y = i32::from(((lparam.0 >> 16) & 0xFFFF) as i16);
        let row = self
            .layout
            .as_ref()
            .and_then(|l| l.row_at(x as f32 / self.scale, y as f32 / self.scale));
        (x, y, row)
    }

    /// Handles a message; `None` leaves it to Windows.
    fn message(&mut self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match message {
            WM_HOTKEY => self.command(Command::Toggle),
            WM_SANLY_WINKEY if self.launcher.capturing() => {
                let effects = self.launcher.key(Key::Logo, Mods::default());
                self.apply(effects);
                self.follow_capture(true);
                self.draw();
            }
            WM_SANLY_WINKEY => self.command(Command::Toggle),
            WM_SANLY_COMMAND => self.command(match wparam.0 {
                1 => Command::Toggle,
                2 => Command::Quit,
                _ => Command::Show,
            }),
            WM_SANLY_APPS => {
                while let Ok(apps) = self.found.try_recv() {
                    self.launcher.set_apps(apps);
                }
                self.draw();
            }
            WM_SANLY_TRAY => match lparam.0 as u32 {
                WM_LBUTTONUP => self.command(Command::Toggle),
                WM_RBUTTONUP => self.tray_menu(),
                _ => {}
            },
            // By now the focus may have come back.
            WM_SANLY_BLUR if self.has_focus() => {}
            WM_SANLY_BLUR => self.hide(),
            WM_TIMER if wparam.0 == FOCUS_TIMER => {
                // SAFETY: our own window and timer.
                unsafe {
                    let _ = KillTimer(Some(self.window), FOCUS_TIMER);
                }
                if self.visible {
                    let ours = self.has_focus();
                    match self.focus.check(ours) {
                        Verdict::Stay => {}
                        Verdict::Ask => self.take_focus(),
                        Verdict::Close => self.hide(),
                    }
                }
            }
            WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => self.hide(),
            // Keys still queued after the launcher hid, such as a repeating
            // Enter, are not meant for it.
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_CHAR if !self.visible => {}
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let key = key_of(wparam.0 as u16)?;
                let mods = Mods {
                    ctrl: held(VK_CONTROL),
                    shift: held(VK_SHIFT),
                    alt: held(VK_MENU),
                    logo: held(VK_LWIN) || held(VK_RWIN),
                };
                // Alt+F4 stays with Windows, which closes the launcher.
                if mods.alt && key == Key::F(4) && !self.launcher.capturing() {
                    return None;
                }
                // This bit is set while a key is held down.
                if lparam.0 & (1 << 30) != 0 && key.opens(mods) {
                    return Some(LRESULT(0));
                }
                let was_capturing = self.launcher.capturing();
                let effects = self.launcher.key(key, mods);
                self.apply(effects);
                self.follow_capture(was_capturing);
                self.draw();
            }
            WM_CHAR => {
                let unit = wparam.0 as u16;
                // Ctrl with Alt is AltGr, which types characters. Ctrl alone
                // is a command, already handled as a key.
                let command = held(VK_CONTROL) && !held(VK_MENU);
                if (0xD800..0xDC00).contains(&unit) {
                    self.surrogate = unit;
                } else if !command {
                    let high = std::mem::take(&mut self.surrogate);
                    let units = [high, unit];
                    let used = if high == 0 { &units[1..] } else { &units[..] };
                    self.launcher.type_text(&String::from_utf16_lossy(used));
                    self.draw();
                }
            }
            // Alt and Alt+Space would otherwise open a window menu.
            WM_SYSCHAR => {}
            WM_SYSCOMMAND if (wparam.0 & 0xFFF0) as u32 == SC_KEYMENU => {}
            WM_MOUSEMOVE => {
                let (x, y, row) = self.pointer_at(lparam);
                let moved = self
                    .pointer
                    .replace((x, y))
                    .is_some_and(|last| last != (x, y));
                if moved
                    && let Some(row) = row
                    && self.launcher.hover(row)
                {
                    self.draw();
                }
            }
            WM_LBUTTONUP => {
                if let (_, _, Some(row)) = self.pointer_at(lparam) {
                    let was_capturing = self.launcher.capturing();
                    let effects = self.launcher.click(row);
                    self.apply(effects);
                    self.follow_capture(was_capturing);
                    self.draw();
                }
            }
            WM_RBUTTONUP => {
                if let (_, _, Some(row)) = self.pointer_at(lparam) {
                    self.launcher.right_click(row);
                    self.draw();
                }
            }
            WM_MOUSEWHEEL => {
                let turned = ((wparam.0 >> 16) & 0xFFFF) as i16;
                self.launcher.wheel(if turned > 0 { -1 } else { 1 });
                self.draw();
            }
            WM_CLIPBOARDUPDATE => {
                if self.launcher.config.clipboard_history
                    && let Some(text) = system::clipboard_text(self.window, true)
                {
                    self.launcher.clipboard_changed(text);
                }
            }
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
                if self.visible {
                    self.choose_display(false);
                    self.draw();
                }
                return None;
            }
            // Closing hides; only a quit ends the program.
            WM_CLOSE if wparam.0 == 0 => self.hide(),
            _ if message == self.taskbar_created => add_tray_icon(self.window),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is either null or the `RefCell` that `run` keeps
    // alive until the window is gone.
    unsafe {
        if message == WM_DESTROY {
            let data = tray_data(window);
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *const RefCell<App>;
        if let Some(state) = state.as_ref() {
            // Some calls send messages back while another is being handled.
            match state.try_borrow_mut() {
                Ok(mut app) => {
                    if let Some(result) = app.message(message, wparam, lparam) {
                        return result;
                    }
                }
                Err(_) if message == WM_ACTIVATE && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                    let _ = PostMessageW(Some(window), WM_SANLY_BLUR, WPARAM(0), LPARAM(0));
                }
                Err(_) => {}
            }
        }
        // A quit is a close that was not handled above: this destroys the window.
        DefWindowProcW(window, message, wparam, lparam)
    }
}

/// Passes `command` to the copy already running.
fn signal(command: Command) {
    let code = match command {
        Command::Show => 0,
        Command::Toggle => 1,
        Command::Quit => 2,
    };
    // The first copy may still be making its window.
    for _ in 0..50 {
        // SAFETY: only constant strings are passed.
        unsafe {
            if let Ok(window) = FindWindowW(CLASS, None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(window), WM_SANLY_COMMAND, WPARAM(code), LPARAM(0));
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn start_indexer(window: HWND) -> (Sender<u32>, Receiver<Vec<AppEntry>>) {
    let (request, requests) = channel::<u32>();
    let (reply, replies) = channel();
    let window = window.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: once, for this thread's life.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut icons = apps::Icons::new();
        // Icons of sizes no longer drawn are dropped, or each size tried would
        // add a set. Two are kept, for going between two screens.
        let mut recent = [0; 2];
        for size in requests {
            if recent[0] != size {
                recent = [size, recent[0]];
                icons.retain(|(_, of), _| recent.contains(of));
            }
            // A failed scan keeps the list already shown.
            let _ = apps::scan(&mut icons, size, &mut |found| {
                if reply.send(found).is_ok() {
                    // SAFETY: posting to a window that is gone only fails.
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(window as *mut _)),
                            WM_SANLY_APPS,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            });
        }
    });
    (request, replies)
}

pub fn run(command: Command, background: bool) -> Result<(), Box<dyn Error>> {
    // SAFETY: process-wide setup made once, before any window exists.
    let mutex = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexW(None, false, w!("Local\\SanlyLauncher"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !background {
                signal(command);
            }
            let _ = CloseHandle(mutex);
            return Ok(());
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        mutex
    };
    if command == Command::Quit {
        return Ok(());
    }

    // SAFETY: the class and window use our own procedure and constant names.
    let (window, taskbar_created) = unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err("could not register the window class".into());
        }
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            CLASS,
            w!("Sanly"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )?;
        (window, RegisterWindowMessageW(w!("TaskbarCreated")))
    };

    let launcher = Launcher::new(&system::config_dir(), Box::new(WindowsHost));
    let first_run = !launcher.config.setup_done;
    let listen = launcher.config.clipboard_history;
    let (scan, found) = start_indexer(window);
    let state = RefCell::new(App {
        window,
        launcher,
        renderer: Renderer::new()?,
        visible: false,
        focus: focus::Watch::default(),
        scale: 1.0,
        display: String::new(),
        work: RECT::default(),
        layout: None,
        pointer: None,
        scan,
        scanned: Instant::now(),
        icon_size: 0,
        found,
        surrogate: 0,
        taskbar_created,
        listening: false,
        winkey: None,
        restart: None,
    });
    // SAFETY: `state` outlives the window: the loop below ends on WM_DESTROY,
    // which clears the pointer.
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, &raw const state as isize);
    }
    add_tray_icon(window);
    {
        let mut app = state.borrow_mut();
        app.choose_display(true);
        app.request_scan();
        app.register_hotkey();
        app.watch_clipboard(listen);
        // The first run shows itself, to be set up.
        if !background || first_run {
            app.show();
        }
    }

    let mut message = MSG::default();
    // SAFETY: the usual message loop on the thread that made the window.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    let restart = state.borrow_mut().restart.take();
    // SAFETY: the mutex is ours; closing it lets the next copy start.
    unsafe {
        let _ = CloseHandle(mutex);
    }
    if let Some(installed) = restart {
        std::process::Command::new(installed).spawn()?;
    }
    Ok(())
}

/// `sanly --uninstall`, as the Apps list in Windows runs it.
pub fn uninstall() {
    // SAFETY: a constant title and text.
    let answer = unsafe {
        MessageBoxW(
            None,
            w!("Remove Sanly from this computer? Your settings stay."),
            w!("Uninstall Sanly"),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    if answer == IDYES {
        signal_quit_if_running();
        install::uninstall();
    }
}

fn signal_quit_if_running() {
    // SAFETY: only constant strings are passed.
    unsafe {
        if let Ok(window) = FindWindowW(CLASS, None) {
            let _ = PostMessageW(Some(window), WM_SANLY_COMMAND, WPARAM(2), LPARAM(0));
            // Give it a moment to let go of its file.
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

pub fn fatal(message: &str) {
    let message = wide(message);
    // SAFETY: both strings are terminated and outlive the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            w!("Sanly"),
            MB_OK | MB_ICONERROR,
        );
    }
}
