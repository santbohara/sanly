//! Everything that reaches outside Sanly on Linux.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::apps::{command_of, desktop_entry, home, in_path, xdg_dir};
use crate::app::hotkey::Hotkey;
use crate::app::model::{Date, Host, Key, Media, Power, Process};
use crate::app::theme::BRAND;

pub fn config_dir() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config").join("sanly")
}

/// The command that starts this copy of Sanly.
pub fn executable() -> PathBuf {
    // An AppImage runs from a mount that is gone after it exits.
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| "sanly".into())
}

pub fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// The display KWin has the pointer on. Under Wayland the X server only knows
/// where the pointer was when it last crossed an X11 window.
pub fn kwin_display() -> Option<String> {
    if !desktop_is("KDE") || !wayland() {
        return None;
    }
    let service = "org.kde.KWin";
    let reply = output(
        "busctl",
        &[
            "--user",
            "--timeout=1",
            "call",
            service,
            "/KWin",
            service,
            "activeOutputName",
        ],
    )?;
    // Such as: s "eDP-1"
    let name = reply.strip_prefix("s \"")?.strip_suffix('"')?;
    (!name.is_empty()).then(|| name.to_string())
}

fn desktop_is(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains(name))
}

/// Set for Sanly alone, by the AppImage it may run from or by what started it.
/// Other programs would take these for their own.
const OWN_VARIABLES: [&str; 6] = [
    "APPIMAGE",
    "APPDIR",
    "ARGV0",
    "OWD",
    "DESKTOP_STARTUP_ID",
    "XDG_ACTIVATION_TOKEN",
];

/// Starts a program that lives on after Sanly, without zombies.
fn spawn(command: &mut Command) -> bool {
    for variable in OWN_VARIABLES {
        command.env_remove(variable);
    }
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    match child {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(error) => {
            eprintln!(
                "sanly: could not start {:?}: {error}",
                command.get_program()
            );
            false
        }
    }
}

fn run(program: &str, args: &[&str]) -> bool {
    spawn(Command::new(program).args(args))
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Runs `command` in the first terminal program found.
fn in_terminal(command: &[String]) {
    let own = std::env::var("TERMINAL").unwrap_or_default();
    // The desktop's own terminal, where another is installed too.
    let native = if desktop_is("KDE") { "konsole" } else { "" };
    let terminals: [(&str, &[&str]); 13] = [
        (own.as_str(), &["-e"]),
        ("xdg-terminal-exec", &[]),
        (native, &["-e"]),
        ("x-terminal-emulator", &["-e"]),
        ("ptyxis", &["--"]),
        ("gnome-terminal", &["--"]),
        ("kgx", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("alacritty", &["-e"]),
        ("kitty", &[]),
        ("foot", &[]),
        ("xterm", &["-e"]),
    ];
    for (terminal, flags) in terminals {
        if !terminal.is_empty() && in_path(terminal) {
            let mut start = Command::new(terminal);
            spawn(start.args(flags).args(command).current_dir(home()));
            return;
        }
    }
    eprintln!("sanly: no terminal program found");
}

pub fn launch(desktop_file: &Path) {
    let Ok(text) = std::fs::read_to_string(desktop_file) else {
        return;
    };
    let keys = desktop_entry(&text);
    let name = keys.get("Name").copied().unwrap_or("");
    let Some(exec) = keys.get("Exec") else { return };
    let command = command_of(exec, name);
    let Some((program, args)) = command.split_first() else {
        return;
    };
    if keys.get("Terminal") == Some(&"true") {
        in_terminal(&command);
        return;
    }
    let folder = keys
        .get("Path")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(home);
    spawn(Command::new(program).args(args).current_dir(folder));
}

pub fn open(target: &str) {
    run("xdg-open", &[target]);
}

pub fn reveal(path: &str) {
    if let Some(folder) = Path::new(path).parent() {
        open(&folder.to_string_lossy());
    }
}

pub fn run_command(command: &str, elevated: bool) {
    let sudo = if elevated { "sudo " } else { "" };
    // The shell stays open so the output can be read.
    let script = format!("{sudo}{command}\nexec \"${{SHELL:-sh}}\"");
    in_terminal(&["sh".into(), "-c".into(), script]);
}

pub fn power(action: Power) {
    match action {
        Power::Lock => {
            if !run("loginctl", &["lock-session"]) {
                run("xdg-screensaver", &["lock"]);
            }
        }
        Power::Sleep => {
            run("systemctl", &["suspend"]);
        }
        Power::SignOut => {
            if let Ok(session) = std::env::var("XDG_SESSION_ID") {
                run("loginctl", &["terminate-session", &session]);
            } else if let Ok(user) = std::env::var("USER") {
                run("loginctl", &["terminate-user", &user]);
            }
        }
        Power::Restart => {
            run("systemctl", &["reboot"]);
        }
        Power::ShutDown => {
            run("systemctl", &["poweroff"]);
        }
    }
}

const PLAYER_PREFIX: &str = "org.mpris.MediaPlayer2.";

/// Sends `method` to the media player that is playing, or else to the first.
fn control_player(method: &str) {
    let bus = |rest: &[&str]| {
        let mut args = vec!["--user", "--timeout=1"];
        args.extend(rest);
        output("busctl", &args)
    };
    let (object, interface) = ("/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player");
    let names = bus(&["--no-legend", "--acquired", "list"]).unwrap_or_default();
    let players: Vec<&str> = names
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| name.starts_with(PLAYER_PREFIX))
        .collect();
    let playing = |name: &&&str| {
        bus(&["get-property", name, object, interface, "PlaybackStatus"])
            .is_some_and(|status| status.contains("Playing"))
    };
    if let Some(name) = players.iter().find(playing).or(players.first()) {
        bus(&["call", name, object, interface, method]);
    }
}

pub fn media(action: Media) {
    // A player may be slow to answer, which must not hold up the window.
    std::thread::spawn(move || match action {
        Media::PlayPause => control_player("PlayPause"),
        Media::Next => control_player("Next"),
        Media::Previous => control_player("Previous"),
        Media::Mute if in_path("wpctl") => {
            run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
        }
        Media::Mute => {
            run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
        }
    });
}

pub fn kill(pid: u32) {
    let Ok(pid) = i32::try_from(pid) else { return };
    // 0 and negative numbers would signal whole groups of processes.
    if pid > 1 {
        // SAFETY: `kill` only reads its two numbers.
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
}

fn autostart_file() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config").join("autostart/sanly.desktop")
}

pub fn set_autostart(on: bool) {
    let file = autostart_file();
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    let exe = executable()
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Sanly\nExec=\"{exe}\" --background\n\
         Icon=sanly\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    );
    crate::app::config::write_atomic(&file, &entry);
}

/// A shortcut in the form GNOME stores, such as `<Control><Alt>k`.
fn gnome_binding(hotkey: &str) -> Option<String> {
    let hotkey = Hotkey::parse(hotkey)?;
    let mut out = String::new();
    for (on, name) in [
        (hotkey.mods.ctrl, "<Control>"),
        (hotkey.mods.logo, "<Super>"),
        (hotkey.mods.alt, "<Alt>"),
        (hotkey.mods.shift, "<Shift>"),
    ] {
        if on {
            out.push_str(name);
        }
    }
    match hotkey.key {
        Key::Char(c) => out.push(c),
        Key::F(n) => out.push_str(&format!("F{n}")),
        Key::Space => out.push_str("space"),
        Key::Enter => out.push_str("Return"),
        Key::Tab => out.push_str("Tab"),
        _ => return None,
    }
    Some(out)
}

const SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const BINDING_PATH: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/sanly/";

/// Adds a GNOME shortcut that runs `sanly --toggle`; returns what to tell the user.
pub fn add_gnome_shortcut(hotkey: &str) -> Result<String, String> {
    let binding = gnome_binding(hotkey).ok_or("This shortcut cannot be used by GNOME")?;
    let list = output("gsettings", &["get", SCHEMA, "custom-keybindings"])
        .ok_or("GNOME settings are not available")?;
    if !list.contains(BINDING_PATH) {
        let inner = list
            .trim_start_matches("@as")
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']');
        let joined = if inner.trim().is_empty() {
            format!("['{BINDING_PATH}']")
        } else {
            format!("[{inner}, '{BINDING_PATH}']")
        };
        output("gsettings", &["set", SCHEMA, "custom-keybindings", &joined])
            .ok_or("GNOME refused the change")?;
    }
    let target = format!("{SCHEMA}.custom-keybinding:{BINDING_PATH}");
    let command = format!("\"{}\" --toggle", executable().to_string_lossy());
    for (key, value) in [
        ("name", "Sanly"),
        ("command", &command),
        ("binding", &binding),
    ] {
        output("gsettings", &["set", &target, key, value]).ok_or("GNOME refused the change")?;
    }
    Ok("Added to GNOME. If another action uses this shortcut, choose a different one.".into())
}

/// Whether the desktop is dark, and its accent colour.
#[derive(Clone, Copy, PartialEq)]
pub struct Appearance {
    pub dark: bool,
    pub accent: u32,
}

/// The accent colour chosen in KDE, such as `AccentColor=61,174,233`.
fn kde_accent(globals: &str) -> Option<u32> {
    let chosen = globals
        .lines()
        .find_map(|l| l.strip_prefix("AccentColor="))?;
    let mut parts = chosen.split(',').map(|n| n.trim().parse::<u8>().ok());
    let mut next = || parts.next().flatten().map(u32::from);
    Some((next()? << 16) | (next()? << 8) | next()?)
}

pub fn appearance() -> Appearance {
    let gsetting = |key: &str| output("gsettings", &["get", "org.gnome.desktop.interface", key]);
    let config = xdg_dir("XDG_CONFIG_HOME", ".config");
    let has = |file: &str, test: &dyn Fn(&str) -> bool| {
        std::fs::read_to_string(config.join(file)).is_ok_and(|text| text.lines().any(test))
    };
    let dark = match gsetting("color-scheme") {
        Some(scheme) if scheme.contains("prefer-dark") => true,
        Some(scheme) if scheme.contains("prefer-light") => false,
        _ => {
            let light_gtk = has("gtk-3.0/settings.ini", &|l| {
                let line = l.replace(' ', "");
                let stated = line.strip_prefix("gtk-application-prefer-dark-theme=");
                matches!(stated, Some("0" | "false"))
            });
            // Without a stated preference, dark suits an overlay best.
            !light_gtk
                && !has("kdeglobals", &|l| {
                    l.starts_with("ColorScheme=") && l.contains("Light")
                })
        }
    };
    // GNOME's setting exists on other desktops too, but only GNOME shows it.
    let kde = desktop_is("KDE")
        .then(|| std::fs::read_to_string(config.join("kdeglobals")).ok())
        .flatten()
        .and_then(|globals| kde_accent(&globals));
    let named = gsetting("accent-color");
    let accent = match named.as_deref().map(|s| s.trim_matches('\'')) {
        _ if kde.is_some() => kde.unwrap_or(BRAND),
        Some("blue") => 0x3584E4,
        Some("teal") => 0x2190A4,
        Some("green") => 0x3A944A,
        Some("yellow") => 0xC88800,
        Some("orange") => 0xED5B00,
        Some("red") => 0xE62D42,
        Some("pink") => 0xD56199,
        Some("purple") => 0x9141AC,
        Some("slate") => 0x6F8396,
        _ => BRAND,
    };
    Appearance { dark, accent }
}

pub struct LinuxHost;

impl Host for LinuxHost {
    fn today(&self) -> Date {
        // SAFETY: both pointers are to live local values.
        let time = unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut time: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut time);
            time
        };
        Date {
            year: time.tm_year + 1900,
            month: time.tm_mon as u32 + 1,
            day: time.tm_mday as u32,
        }
    }

    fn unix_time(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    fn random(&self, out: &mut [u8]) {
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(out))
            .expect("the system's random source cannot be read");
    }

    fn processes(&self) -> Vec<Process> {
        // SAFETY: `getuid` has no arguments and cannot fail.
        let user = unsafe { libc::getuid() };
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
                if pid <= 1 || pid == std::process::id() {
                    return None;
                }
                let status = std::fs::read_to_string(entry.path().join("status")).ok()?;
                let field = |name: &str| {
                    status
                        .lines()
                        .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
                        .map(str::trim)
                };
                // Only your own processes can be ended.
                if field("Uid")?
                    .split_whitespace()
                    .next()?
                    .parse::<u32>()
                    .ok()?
                    != user
                {
                    return None;
                }
                let kib: u64 = field("VmRSS")?.split_whitespace().next()?.parse().ok()?;
                Some(Process {
                    pid,
                    name: field("Name")?.to_string(),
                    memory: kib * 1024,
                })
            })
            .collect()
    }

    fn autostart(&self) -> bool {
        autostart_file().is_file()
    }

    fn installed(&self) -> Option<bool> {
        None
    }

    fn offers_desktop_shortcut(&self) -> bool {
        wayland() && desktop_is("GNOME") && in_path("gsettings")
    }

    fn fonts(&self) -> Vec<String> {
        // Only families that can write English, which leaves out symbol fonts.
        let listed = Command::new("fc-list")
            .args([":lang=en", "--format", "%{family[0]}\n"])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        let mut names: Vec<String> = listed
            .lines()
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect();
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup();
        names
    }

    fn has_logo_tap(&self) -> bool {
        false
    }

    fn can_elevate(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_accent_kde_is_set_to() {
        let globals = "[General]\nAccentColor=61,174,233\n";
        assert_eq!(kde_accent(globals), Some(0x3DAEE9));
        assert_eq!(kde_accent("[General]\nAccentColor=none\n"), None);
        assert_eq!(kde_accent(""), None);
    }

    #[test]
    fn writes_gnome_shortcuts() {
        assert_eq!(gnome_binding("Alt+Space").as_deref(), Some("<Alt>space"));
        assert_eq!(
            gnome_binding("Ctrl+Super+K").as_deref(),
            Some("<Control><Super>k")
        );
        assert_eq!(gnome_binding("nonsense"), None);
    }
}
