//! The Linux launcher: one X11 window (also under XWayland), a socket through
//! which later runs reach the first, and a thread that reads the app list.

mod apps;
mod canvas;
mod keyboard;
mod system;

use std::collections::HashMap;
use std::error::Error;
use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use resvg::tiny_skia::Pixmap;
use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use self::canvas::{Fonts, SkiaCanvas};
use self::keyboard::Keymap;
use self::system::{Appearance, LinuxHost};
use crate::Command;
use crate::app::display::{Display, DisplayChoice};
use crate::app::focus::{self, SETTLE, Verdict};
use crate::app::hotkey::Hotkey;
use crate::app::launcher::Launcher;
use crate::app::layout::{Layout, WIDTH};
use crate::app::model::{AppEntry, Effect, Key};
use crate::app::{paint, theme};

/// The app list is read again on opening after this long.
const RESCAN_AFTER: Duration = Duration::from_secs(30);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        TEXT,
        INCR,
        UTF8_STRING,
        TEXT_PLAIN: b"text/plain;charset=utf-8",
        SECRET_HINT: b"x-kde-passwordManagerHint",
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WORKAREA,
        _SANLY_WAKE,
        _SANLY_PASTE,
        _SANLY_TARGETS,
        _SANLY_COPIED,
    }
}

enum Message {
    Command(Command),
    Apps(Vec<AppEntry>),
    Appearance(Appearance),
    /// `SETTLE` has passed since the focus was asked for, in this appearance.
    Settled(u32),
}

/// Hands a message to the main thread and wakes it from waiting on X.
#[derive(Clone)]
struct Waker {
    conn: Arc<RustConnection>,
    window: Window,
    atom: Atom,
    messages: Sender<Message>,
}

impl Waker {
    fn send(&self, message: Message) {
        if self.messages.send(message).is_ok() {
            let event = ClientMessageEvent::new(32, self.window, self.atom, [0u32; 5]);
            let _ = self
                .conn
                .send_event(false, self.window, EventMask::NO_EVENT, event);
            let _ = self.conn.flush();
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

struct App {
    conn: Arc<RustConnection>,
    waker: Waker,
    root: Window,
    window: Window,
    gc: Gcontext,
    depth: u8,
    screen: Area,
    atoms: Atoms,
    keymap: Keymap,
    launcher: Launcher,
    fonts: Fonts,
    appearance: Appearance,
    /// Desktop files by app id.
    desktop_files: HashMap<String, PathBuf>,
    scan: Sender<u32>,
    scanned: Instant,
    /// The icon size, in device pixels, the apps were last read at.
    icon_size: u32,
    visible: bool,
    focus: focus::Watch,
    /// Counts the times shown, to tell a late timer from a current one.
    shown: u32,
    dirty: bool,
    /// The display it is on, and the usable part of it.
    display: String,
    area: Area,
    scale: f32,
    geometry: Area,
    layout: Option<Layout>,
    clipboard: Option<String>,
    /// What was copied is a password.
    secret: bool,
    /// The key let go last, and when.
    released: (Keycode, Timestamp),
    time: Timestamp,
    quit: bool,
}

fn socket_path() -> PathBuf {
    let private = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty());
    // Not in /tmp, where another user could take the name first.
    let dir = private.map_or_else(system::config_dir, PathBuf::from);
    let _ = std::fs::create_dir_all(&dir);
    dir.join("sanly.sock")
}

fn word(command: Command) -> &'static str {
    match command {
        Command::Show => "show",
        Command::Toggle => "toggle",
        Command::Quit => "quit",
    }
}

fn listen(listener: UnixListener, waker: Waker) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut text = String::new();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            if stream.take(16).read_to_string(&mut text).is_err() {
                continue;
            }
            let command = match text.as_str() {
                "show" => Command::Show,
                "toggle" => Command::Toggle,
                "quit" => Command::Quit,
                _ => continue,
            };
            waker.send(Message::Command(command));
        }
    });
}

/// Makes this the only copy running, for as long as the returned file is open.
/// `None` when another copy is, which has then been given `command`.
fn only_copy(
    socket: &Path,
    command: Command,
    background: bool,
) -> Result<Option<File>, Box<dyn Error>> {
    // The lock tells a copy that is still starting, and does not listen yet,
    // from a socket left behind by one that is gone.
    let lock = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(socket.with_extension("lock"))?;
    for _ in 0..75 {
        if let Ok(mut running) = UnixStream::connect(socket) {
            // Starting in the background again changes nothing.
            if !background {
                running.write_all(word(command).as_bytes())?;
            }
            return Ok(None);
        }
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) if background => return Ok(None),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(40)),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    Err("another copy is starting but does not answer".into())
}

fn read_keymap(conn: &RustConnection) -> Result<Keymap, Box<dyn Error>> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let reply = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
    Ok(Keymap {
        min_code: min,
        per_code: usize::from(reply.keysyms_per_keycode),
        symbols: reply.keysyms,
    })
}

pub fn run(command: Command, background: bool) -> Result<(), Box<dyn Error>> {
    let socket = socket_path();
    // Held until the end of this function, which is the end of the launcher.
    let Some(_lock) = only_copy(&socket, command, background)? else {
        return Ok(());
    };
    if command == Command::Quit {
        return Ok(());
    }

    let (conn, screen_number) = x11rb::connect(None).map_err(|error| {
        format!("cannot reach the X server ({error}). On Wayland, XWayland is needed.")
    })?;
    let conn = Arc::new(conn);
    let screen = &conn.setup().roots[screen_number];
    let root = screen.root;
    let screen_area = Area {
        x: 0,
        y: 0,
        w: i32::from(screen.width_in_pixels),
        h: i32::from(screen.height_in_pixels),
    };

    // A 32-bit visual gives transparent corners.
    let alpha_visual = screen
        .allowed_depths
        .iter()
        .filter(|d| d.depth == 32)
        .flat_map(|d| &d.visuals)
        .find(|v| v.class == VisualClass::TRUE_COLOR)
        .map(|v| v.visual_id);
    let (depth, visual) = match alpha_visual {
        Some(visual) => (32, visual),
        None => (screen.root_depth, screen.root_visual),
    };
    let colormap = conn.generate_id()?;
    conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;
    let window = conn.generate_id()?;
    conn.create_window(
        depth,
        window,
        root,
        0,
        0,
        WIDTH as u16,
        60,
        0,
        WindowClass::INPUT_OUTPUT,
        visual,
        &CreateWindowAux::new()
            .border_pixel(0)
            .colormap(colormap)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::KEY_PRESS
                    | EventMask::KEY_RELEASE
                    | EventMask::BUTTON_PRESS
                    | EventMask::POINTER_MOTION
                    | EventMask::FOCUS_CHANGE
                    | EventMask::STRUCTURE_NOTIFY,
            ),
    )?
    .check()?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, window, &CreateGCAux::new())?;
    let atoms = Atoms::new(conn.as_ref())?.reply()?;

    conn.change_property8(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"sanly\0Sanly\0",
    )?;
    conn.change_property8(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        b"Sanly",
    )?;
    conn.change_property8(
        PropMode::REPLACE,
        window,
        atoms._NET_WM_NAME,
        atoms.UTF8_STRING,
        b"Sanly",
    )?;
    conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms._NET_WM_WINDOW_TYPE,
        AtomEnum::ATOM,
        &[atoms._NET_WM_WINDOW_TYPE_UTILITY],
    )?;
    // No title bar or border.
    conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms._MOTIF_WM_HINTS,
        atoms._MOTIF_WM_HINTS,
        &[2, 0, 0, 0, 0],
    )?;
    conn.change_property32(
        PropMode::REPLACE,
        window,
        atoms.WM_PROTOCOLS,
        AtomEnum::ATOM,
        &[atoms.WM_DELETE_WINDOW],
    )?;
    conn.change_property32(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_HINTS,
        AtomEnum::WM_HINTS,
        &[1, 1, 0, 0, 0, 0, 0, 0, 0],
    )?;

    // Without XFixes there is no clipboard history, but all else works.
    if conn
        .xfixes_query_version(5, 0)
        .is_ok_and(|c| c.reply().is_ok())
    {
        conn.xfixes_select_selection_input(
            window,
            atoms.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?;
    }

    // Without RandR the screen counts as one display that never changes.
    let _ = conn.randr_select_input(root, NotifyMask::SCREEN_CHANGE);

    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let (messages, inbox): (Sender<Message>, Receiver<Message>) = channel();
    let waker = Waker {
        conn: conn.clone(),
        window,
        atom: atoms._SANLY_WAKE,
        messages,
    };
    listen(listener, waker.clone());

    let (scan, requests) = channel::<u32>();
    let indexer = waker.clone();
    std::thread::spawn(move || {
        let mut icons = apps::Icons::new();
        for size in requests {
            indexer.send(Message::Appearance(system::appearance()));
            indexer.send(Message::Apps(apps::scan(&mut icons, size)));
        }
    });

    let launcher = Launcher::new(&system::config_dir(), Box::new(LinuxHost));
    let first_run = !launcher.config.setup_done;
    let mut app = App {
        keymap: read_keymap(&conn)?,
        fonts: Fonts::load("")?,
        appearance: Appearance {
            dark: true,
            accent: theme::BRAND,
        },
        conn,
        waker,
        root,
        window,
        gc,
        depth,
        screen: screen_area,
        atoms,
        launcher,
        desktop_files: HashMap::new(),
        scan,
        scanned: Instant::now(),
        icon_size: 0,
        visible: false,
        focus: focus::Watch::default(),
        shown: 0,
        dirty: false,
        display: String::new(),
        area: screen_area,
        scale: 1.0,
        geometry: screen_area,
        layout: None,
        clipboard: None,
        secret: false,
        released: (0, CURRENT_TIME),
        time: CURRENT_TIME,
        quit: false,
    };
    app.scale = app.read_scale();
    app.request_scan();
    app.grab_hotkey();
    // The first run shows itself, to be set up.
    if !background || first_run {
        app.show()?;
    }
    app.conn.flush()?;

    while !app.quit {
        let event = app.conn.wait_for_event()?;
        app.handle(event, &inbox)?;
        while let Some(event) = app.conn.poll_for_event()? {
            app.handle(event, &inbox)?;
        }
        if app.dirty && app.visible && !app.quit {
            app.draw()?;
        }
        app.conn.flush()?;
    }
    let _ = std::fs::remove_file(socket);
    Ok(())
}

impl App {
    fn read_scale(&self) -> f32 {
        let from_env = std::env::var("SANLY_SCALE")
            .ok()
            .and_then(|s| s.parse().ok());
        let from_x = || {
            let reply = self
                .conn
                .get_property(
                    false,
                    self.root,
                    AtomEnum::RESOURCE_MANAGER,
                    AtomEnum::STRING,
                    0,
                    1 << 16,
                )
                .ok()?
                .reply()
                .ok()?;
            let text = String::from_utf8_lossy(&reply.value).into_owned();
            let dpi: f32 = text
                .lines()
                .find_map(|l| l.strip_prefix("Xft.dpi:"))?
                .trim()
                .parse()
                .ok()?;
            Some(dpi / 96.0)
        };
        from_env.or_else(from_x).unwrap_or(1.0).clamp(1.0, 4.0)
    }

    fn icon_pixels(&self) -> u32 {
        (self.launcher.metrics().icon * self.scale).round() as u32
    }

    fn request_scan(&mut self) {
        self.scanned = Instant::now();
        self.icon_size = self.icon_pixels();
        let _ = self.scan.send(self.icon_size);
    }

    /// Takes up the chosen font, and icons to match its size.
    fn follow_font(&mut self) {
        let family = &self.launcher.config.font;
        if self.fonts.family != *family {
            match Fonts::load(family) {
                Ok(fonts) => self.fonts = fonts,
                // Keep drawing with the old one, and do not try every frame.
                Err(_) => self.fonts.family = family.clone(),
            }
        }
        if self.icon_size != self.icon_pixels() {
            self.request_scan();
        }
    }

    fn cardinals(&self, property: Atom) -> Option<Vec<u32>> {
        let reply = self
            .conn
            .get_property(false, self.root, property, AtomEnum::CARDINAL, 0, 1024)
            .ok()?
            .reply()
            .ok()?;
        Some(reply.value32()?.collect())
    }

    /// The connected displays and where they are.
    fn displays(&self) -> Vec<(Display, Area)> {
        let monitors = self
            .conn
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.monitors)
            .unwrap_or_default();
        monitors
            .iter()
            .map(|m| {
                let name = self
                    .conn
                    .get_atom_name(m.name)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                    .unwrap_or_default();
                let display = Display {
                    id: name.clone(),
                    name,
                    main: m.primary,
                };
                let area = Area {
                    x: i32::from(m.x),
                    y: i32::from(m.y),
                    w: i32::from(m.width),
                    h: i32::from(m.height),
                };
                (display, area)
            })
            .collect()
    }

    /// The index of the display the pointer is on.
    fn pointer_display(&self, displays: &[(Display, Area)]) -> Option<usize> {
        if displays.len() > 1
            && let Some(name) = system::kwin_display()
            && let Some(at) = displays.iter().position(|(d, _)| d.id == name)
        {
            return Some(at);
        }
        let pointer = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        let (x, y) = (i32::from(pointer.root_x), i32::from(pointer.root_y));
        displays
            .iter()
            .position(|(_, a)| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h)
    }

    /// Settles on a display. Once open, the launcher follows its setting and
    /// what is connected, but no longer the pointer.
    fn choose_display(&mut self, opening: bool) {
        self.scale = self.read_scale();
        let displays = self.displays();
        self.launcher
            .set_displays(displays.iter().map(|(d, _)| d.clone()).collect());
        let pointer = if !opening {
            displays.iter().position(|(d, _)| d.id == self.display)
        } else if self.launcher.config.display == DisplayChoice::Mouse {
            self.pointer_display(&displays)
        } else {
            None
        };
        let monitor = match self.launcher.display(pointer) {
            Some(at) => {
                self.display = displays[at].0.id.clone();
                displays[at].1
            }
            None => self.screen,
        };
        self.area = self.usable(monitor);
        // The window manager may have moved the window, so place it afresh.
        self.geometry = Area::default();
        self.fit_height();
        self.dirty = true;
    }

    /// `monitor` without the parts panels keep.
    fn usable(&self, monitor: Area) -> Area {
        // Panels and docks reserve space outside the work area.
        let desktop = self
            .cardinals(self.atoms._NET_CURRENT_DESKTOP)
            .and_then(|v| v.first().copied())
            .unwrap_or(0) as usize;
        let Some(work) = self.cardinals(self.atoms._NET_WORKAREA) else {
            return monitor;
        };
        let Some(&[x, y, w, h]) = work
            .as_chunks::<4>()
            .0
            .get(desktop)
            .or_else(|| work.first_chunk())
        else {
            return monitor;
        };
        let (x, y) = (x as i32, y as i32);
        let left = monitor.x.max(x);
        let top = monitor.y.max(y);
        let right = (monitor.x + monitor.w).min(x.saturating_add(w as i32));
        let bottom = (monitor.y + monitor.h).min(y.saturating_add(h as i32));
        if right - left < 100 || bottom - top < 100 {
            return monitor;
        }
        Area {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }

    fn fit_height(&mut self) {
        let margin = self.launcher.config.margin as f32;
        self.launcher.max_height = self.area.h as f32 / self.scale - margin - 8.0;
    }

    fn show(&mut self) -> Result<(), Box<dyn Error>> {
        // This reads the settings again, which name the display.
        self.launcher.show();
        self.choose_display(true);
        if self.scanned.elapsed() > RESCAN_AFTER {
            self.request_scan();
        }
        self.visible = true;
        self.focus = focus::Watch::default();
        self.shown = self.shown.wrapping_add(1);
        // The window manager forgets these while the window is hidden.
        let atoms = self.atoms;
        self.conn.change_property32(
            PropMode::REPLACE,
            self.window,
            atoms._NET_WM_STATE,
            AtomEnum::ATOM,
            &[
                atoms._NET_WM_STATE_ABOVE,
                atoms._NET_WM_STATE_SKIP_TASKBAR,
                atoms._NET_WM_STATE_SKIP_PAGER,
            ],
        )?;
        self.conn.change_property32(
            PropMode::REPLACE,
            self.window,
            atoms._NET_WM_DESKTOP,
            AtomEnum::CARDINAL,
            &[u32::MAX],
        )?;
        self.draw()?;
        self.conn.map_window(self.window)?;
        self.place(self.geometry)?;
        self.activate()?;
        self.check_focus_later();
        self.dirty = true;
        Ok(())
    }

    /// Asks the window manager for the keyboard.
    fn activate(&self) -> Result<(), Box<dyn Error>> {
        let request = ClientMessageEvent::new(
            32,
            self.window,
            self.atoms._NET_ACTIVE_WINDOW,
            [2, self.time, 0, 0, 0],
        );
        self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            request,
        )?;
        Ok(())
    }

    fn check_focus_later(&self) {
        let (waker, shown) = (self.waker.clone(), self.shown);
        std::thread::spawn(move || {
            std::thread::sleep(SETTLE);
            waker.send(Message::Settled(shown));
        });
    }

    /// Whether the keyboard is the launcher's. A grab, such as a pressed
    /// shortcut, sends focus events but does not change this.
    fn has_focus(&self) -> bool {
        self.conn
            .get_input_focus()
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.focus == self.window)
    }

    fn follow_focus(&mut self, verdict: Verdict) -> Result<(), Box<dyn Error>> {
        match verdict {
            Verdict::Stay => {}
            Verdict::Ask => {
                self.activate()?;
                self.conn
                    .set_input_focus(InputFocus::PARENT, self.window, CURRENT_TIME)?;
                self.check_focus_later();
            }
            Verdict::Close => self.hide()?,
        }
        Ok(())
    }

    fn hide(&mut self) -> Result<(), Box<dyn Error>> {
        if self.visible {
            self.visible = false;
            self.layout = None;
            self.conn.unmap_window(self.window)?;
            if self.launcher.capturing() {
                self.grab_hotkey();
            }
        }
        Ok(())
    }

    /// Moves the window, telling the window manager the place is deliberate.
    fn place(&mut self, at: Area) -> Result<(), Box<dyn Error>> {
        let mut hints = [0u32; 18];
        // The position and size were chosen, not left to the window manager.
        hints[0] = 1 | 2 | 4 | 8;
        hints[1] = at.x as u32;
        hints[2] = at.y as u32;
        hints[3] = at.w as u32;
        hints[4] = at.h as u32;
        self.conn.change_property32(
            PropMode::REPLACE,
            self.window,
            AtomEnum::WM_NORMAL_HINTS,
            AtomEnum::WM_SIZE_HINTS,
            &hints,
        )?;
        self.conn.configure_window(
            self.window,
            &ConfigureWindowAux::new()
                .x(at.x)
                .y(at.y)
                .width(at.w as u32)
                .height(at.h as u32)
                .stack_mode(StackMode::ABOVE),
        )?;
        self.geometry = at;
        Ok(())
    }

    fn draw(&mut self) -> Result<(), Box<dyn Error>> {
        self.dirty = false;
        self.follow_font();
        self.fit_height();
        let mut style = self.launcher.style();
        // Nothing shows through a window without transparency.
        if self.depth != 32 {
            style.opacity = 100;
        }
        let palette = style.colors(self.appearance.dark, self.appearance.accent);

        let layout_height = self.launcher.layout().height;
        let width = (WIDTH * self.scale).round() as u32;
        let height = (layout_height * self.scale).round() as u32;
        let mut pixmap = Pixmap::new(width, height).ok_or("window too large")?;
        if self.depth != 32 {
            let c = palette.background;
            pixmap.fill(resvg::tiny_skia::Color::from_rgba8(c.r, c.g, c.b, 255));
        }
        let mut canvas = SkiaCanvas {
            pixmap: &mut pixmap,
            fonts: &mut self.fonts,
            scale: self.scale,
            text: self.launcher.metrics().text,
            clip: None,
        };
        self.layout = Some(paint::paint(&mut canvas, &self.launcher, &palette));

        let margin = (style.margin as f32 * self.scale).round() as i32;
        let at = Area {
            x: self.area.x + (self.area.w - width as i32) / 2,
            y: if self.launcher.top() {
                self.area.y + margin
            } else {
                self.area.y + self.area.h - margin - height as i32
            },
            w: width as i32,
            h: height as i32,
        };
        if at != self.geometry {
            self.place(at)?;
        }

        // The server wants blue, green, red, alpha.
        let data = pixmap.data_mut();
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let row = width as usize * 4;
        let rows = ((self.conn.maximum_request_bytes() - 64) / row).max(1);
        for (i, strip) in data.chunks(row * rows).enumerate() {
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.window,
                self.gc,
                width as u16,
                (strip.len() / row) as u16,
                0,
                (i * rows) as i16,
                0,
                self.depth,
                strip,
            )?;
        }
        Ok(())
    }

    fn grab_hotkey(&mut self) {
        let _ = self.conn.ungrab_key(Grab::ANY, self.root, ModMask::ANY);
        let text = self.launcher.config.hotkey.clone();
        let failure = self.try_grab(&text).err();
        self.launcher.hotkey_error = if system::wayland() {
            Some("On Wayland, set a desktop shortcut that runs: sanly --toggle".into())
        } else {
            failure
        };
    }

    fn try_grab(&self, text: &str) -> Result<(), String> {
        let hotkey = Hotkey::parse(text).ok_or_else(|| format!("\"{text}\" is not a shortcut"))?;
        if hotkey.key == Key::Logo {
            return Err("Desktops keep the Super key. Choose another shortcut.".into());
        }
        let code = keyboard::symbol_of(hotkey.key)
            .and_then(|symbol| self.keymap.code_of(symbol))
            .ok_or_else(|| format!("This keyboard has no key for {text}"))?;
        let mut mask = 0;
        for (on, bit) in [
            (hotkey.mods.ctrl, keyboard::CONTROL),
            (hotkey.mods.alt, keyboard::ALT),
            (hotkey.mods.shift, keyboard::SHIFT),
            (hotkey.mods.logo, keyboard::LOGO),
        ] {
            if on {
                mask |= bit;
            }
        }
        // Grabs are exact, so cover Caps Lock and Num Lock as well.
        for locks in [
            0,
            keyboard::CAPS_LOCK,
            keyboard::NUM_LOCK,
            keyboard::CAPS_LOCK | keyboard::NUM_LOCK,
        ] {
            self.conn
                .grab_key(
                    false,
                    self.root,
                    ModMask::from(mask | locks),
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .map_err(|e| e.to_string())?
                .check()
                .map_err(|_| format!("{text} is taken by another program. Choose another."))?;
        }
        Ok(())
    }

    /// The shortcut is let go while its replacement is being typed, so that
    /// pressing the current one reaches the launcher.
    fn follow_capture(&mut self, was_capturing: bool) {
        match (was_capturing, self.launcher.capturing()) {
            (false, true) => {
                let _ = self.conn.ungrab_key(Grab::ANY, self.root, ModMask::ANY);
            }
            (true, false) => self.grab_hotkey(),
            _ => {}
        }
    }

    fn command(&mut self, command: Command) -> Result<(), Box<dyn Error>> {
        match command {
            Command::Quit => self.quit = true,
            Command::Toggle if self.visible => self.hide()?,
            Command::Toggle | Command::Show => self.show()?,
        }
        Ok(())
    }

    fn set_clipboard(&mut self, text: String, secret: bool) -> Result<(), Box<dyn Error>> {
        if !secret {
            self.launcher.clipboard_changed(text.clone());
        }
        self.clipboard = Some(text);
        self.secret = secret;
        self.conn
            .set_selection_owner(self.window, self.atoms.CLIPBOARD, self.time)?;
        Ok(())
    }

    /// Answers another program that pastes what Sanly copied.
    fn serve_clipboard(&self, request: SelectionRequestEvent) -> Result<(), Box<dyn Error>> {
        let atoms = self.atoms;
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let mut answered = false;
        if let Some(text) = &self.clipboard {
            if request.target == atoms.TARGETS {
                let mut targets = vec![
                    atoms.TARGETS,
                    atoms.UTF8_STRING,
                    atoms.TEXT_PLAIN,
                    atoms.TEXT,
                ];
                if self.secret {
                    targets.push(atoms.SECRET_HINT);
                }
                self.conn.change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    AtomEnum::ATOM,
                    &targets,
                )?;
                answered = true;
            } else if self.secret && request.target == atoms.SECRET_HINT {
                self.conn.change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    atoms.SECRET_HINT,
                    b"secret",
                )?;
                answered = true;
            } else if [atoms.UTF8_STRING, atoms.TEXT_PLAIN, atoms.TEXT].contains(&request.target) {
                let kind = if request.target == atoms.TEXT {
                    atoms.UTF8_STRING
                } else {
                    request.target
                };
                self.conn.change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    kind,
                    text.as_bytes(),
                )?;
                answered = true;
            }
        }
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if answered { property } else { NONE },
        };
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
        Ok(())
    }

    fn ask_clipboard(&self, target: Atom, into: Atom) -> Result<(), Box<dyn Error>> {
        self.conn
            .convert_selection(self.window, self.atoms.CLIPBOARD, target, into, self.time)?;
        Ok(())
    }

    /// The clipboard owner has sent what was asked for.
    fn clipboard_arrived(&mut self, property: Atom) -> Result<(), Box<dyn Error>> {
        if property == NONE {
            return Ok(());
        }
        let reply = self
            .conn
            .get_property(true, self.window, property, AtomEnum::ANY, 0, 1 << 18)?
            .reply()?;
        // Very large contents come in pieces; they are left alone.
        if reply.type_ == self.atoms.INCR || reply.bytes_after > 0 {
            return Ok(());
        }
        if property == self.atoms._SANLY_TARGETS {
            let secret = reply
                .value32()
                .is_some_and(|mut targets| targets.any(|t| t == self.atoms.SECRET_HINT));
            // Password managers mark what must not be remembered.
            if !secret {
                self.ask_clipboard(self.atoms.UTF8_STRING, self.atoms._SANLY_COPIED)?;
            }
            return Ok(());
        }
        let text = String::from_utf8_lossy(&reply.value).into_owned();
        if property == self.atoms._SANLY_PASTE {
            self.launcher.type_text(&text);
        } else {
            self.launcher.clipboard_changed(text);
        }
        self.dirty = true;
        Ok(())
    }

    fn apply(&mut self, effects: Vec<Effect>) -> Result<(), Box<dyn Error>> {
        for effect in effects {
            match effect {
                Effect::Hide => self.hide()?,
                Effect::Quit => self.quit = true,
                Effect::Launch { id, .. } => {
                    if let Some(file) = self.desktop_files.get(&id) {
                        system::launch(file);
                    }
                }
                Effect::Open(target) => system::open(&target),
                Effect::Copy(text) => self.set_clipboard(text, false)?,
                Effect::CopySecret(text) => self.set_clipboard(text, true)?,
                Effect::Run { command, admin } => system::run_command(&command, admin),
                Effect::Reveal(path) => system::reveal(&path),
                Effect::Power(action) => system::power(action),
                Effect::Media(action) => system::media(action),
                Effect::Kill(pid) => system::kill(pid),
                Effect::RequestPaste => {
                    self.ask_clipboard(self.atoms.UTF8_STRING, self.atoms._SANLY_PASTE)?
                }
                // `follow_capture` takes the new shortcut.
                Effect::SetHotkey(_) => {}
                Effect::SetAutostart(on) => {
                    system::set_autostart(on);
                    self.launcher.refresh_environment();
                }
                Effect::DesktopShortcut => {
                    let message = system::add_gnome_shortcut(&self.launcher.config.hotkey);
                    self.launcher.hotkey_error = Some(message.unwrap_or_else(|error| error));
                    self.launcher.refresh_environment();
                }
                Effect::OpenConfig => {
                    system::open(&system::config_dir().join("config.toml").to_string_lossy());
                }
                Effect::ChangeDisplay => self.choose_display(false),
                // Linux packages install and remove Sanly themselves, the
                // history ignores copies while it is off, and drawing follows.
                Effect::Install
                | Effect::Uninstall
                | Effect::WatchClipboard(_)
                | Effect::Restyle => {}
            }
        }
        Ok(())
    }

    fn handle(&mut self, event: Event, inbox: &Receiver<Message>) -> Result<(), Box<dyn Error>> {
        match event {
            Event::Expose(_) => self.dirty = true,
            Event::KeyRelease(e) => self.released = (e.detail, e.time),
            Event::KeyPress(e) => {
                self.time = e.time;
                let state = u16::from(e.state);
                // The grabbed shortcut arrives on the root window.
                if e.event == self.root {
                    return self.command(Command::Toggle);
                }
                if !self.visible {
                    return Ok(());
                }
                let (key, character) = self.keymap.press(e.detail, state);
                let mods = keyboard::mods(state);
                // A key held down is let go and pressed again at one moment.
                let (code, at) = self.released;
                let held = code == e.detail && e.time.wrapping_sub(at) < 20;
                if held && key.is_some_and(|key| key.opens(mods)) {
                    return Ok(());
                }
                let was_capturing = self.launcher.capturing();
                if let Some(key) = key {
                    let effects = self.launcher.key(key, mods);
                    self.apply(effects)?;
                }
                if let Some(character) = character
                    && !mods.ctrl
                    && !mods.alt
                    && !mods.logo
                {
                    self.launcher.type_text(character.encode_utf8(&mut [0; 4]));
                }
                self.follow_capture(was_capturing);
                self.dirty = true;
            }
            Event::ButtonPress(e) => {
                self.time = e.time;
                let (x, y) = (
                    f32::from(e.event_x) / self.scale,
                    f32::from(e.event_y) / self.scale,
                );
                let row = self.layout.as_ref().and_then(|l| l.row_at(x, y));
                match (e.detail, row) {
                    (1, Some(row)) => {
                        let was_capturing = self.launcher.capturing();
                        let effects = self.launcher.click(row);
                        self.apply(effects)?;
                        self.follow_capture(was_capturing);
                    }
                    (3, Some(row)) => self.launcher.right_click(row),
                    (4, _) => self.launcher.wheel(-1),
                    (5, _) => self.launcher.wheel(1),
                    _ => {}
                }
                self.dirty = true;
            }
            Event::MotionNotify(e) => {
                let (x, y) = (
                    f32::from(e.event_x) / self.scale,
                    f32::from(e.event_y) / self.scale,
                );
                if let Some(row) = self.layout.as_ref().and_then(|l| l.row_at(x, y))
                    && self.launcher.hover(row)
                {
                    self.dirty = true;
                }
            }
            Event::MapNotify(_) if self.visible => {
                self.conn
                    .set_input_focus(InputFocus::PARENT, self.window, CURRENT_TIME)?;
            }
            Event::FocusIn(_) | Event::FocusOut(_) if self.visible => {
                let ours = self.has_focus();
                let verdict = self.focus.moved(ours);
                self.follow_focus(verdict)?;
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._SANLY_WAKE => {
                while let Ok(message) = inbox.try_recv() {
                    match message {
                        Message::Command(command) => self.command(command)?,
                        Message::Settled(shown) => {
                            if self.visible && shown == self.shown {
                                let ours = self.has_focus();
                                let verdict = self.focus.check(ours);
                                self.follow_focus(verdict)?;
                            }
                        }
                        Message::Appearance(appearance) => {
                            self.dirty |= appearance != self.appearance;
                            self.appearance = appearance;
                        }
                        Message::Apps(apps) => {
                            self.desktop_files = apps
                                .iter()
                                .filter_map(|a| {
                                    Some((a.id.clone(), PathBuf::from(a.path.as_ref()?)))
                                })
                                .collect();
                            self.launcher.set_apps(apps);
                            self.dirty = true;
                        }
                    }
                }
            }
            Event::ClientMessage(e)
                if e.type_ == self.atoms.WM_PROTOCOLS
                    && e.data.as_data32()[0] == self.atoms.WM_DELETE_WINDOW =>
            {
                self.hide()?;
            }
            Event::RandrScreenChangeNotify(e) => {
                self.screen.w = i32::from(e.width);
                self.screen.h = i32::from(e.height);
                if self.visible {
                    self.choose_display(false);
                }
            }
            Event::MappingNotify(_) => {
                self.keymap = read_keymap(&self.conn)?;
                self.grab_hotkey();
            }
            Event::SelectionRequest(request) => self.serve_clipboard(request)?,
            Event::SelectionClear(_) => self.clipboard = None,
            Event::SelectionNotify(e) => self.clipboard_arrived(e.property)?,
            Event::XfixesSelectionNotify(e) => {
                self.time = e.timestamp;
                if e.owner != self.window
                    && e.owner != NONE
                    && self.launcher.config.clipboard_history
                {
                    self.ask_clipboard(self.atoms.TARGETS, self.atoms._SANLY_TARGETS)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub fn fatal(message: &str) {
    eprintln!("sanly: {message}");
}
