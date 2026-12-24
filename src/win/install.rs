//! Installing for one user, and removing again. No administrator rights.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, PCWSTR, w};

use super::system::in_windows;
use super::wide;

const UNINSTALL_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Sanly");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn folder(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from)
}

fn install_dir() -> Option<PathBuf> {
    Some(folder("LOCALAPPDATA")?.join("Programs").join("Sanly"))
}

fn shortcut() -> Option<PathBuf> {
    Some(folder("APPDATA")?.join("Microsoft\\Windows\\Start Menu\\Programs\\Sanly.lnk"))
}

pub fn is_installed_copy() -> bool {
    let (Ok(current), Some(dir)) = (std::env::current_exe(), install_dir()) else {
        return false;
    };
    let installed = dir.join("sanly.exe");
    current
        .to_string_lossy()
        .eq_ignore_ascii_case(&installed.to_string_lossy())
}

fn set_text(key: HKEY, name: PCWSTR, value: &str) {
    let bytes: Vec<u8> = wide(value).iter().flat_map(|u| u.to_le_bytes()).collect();
    // SAFETY: `key` is open and `bytes` is a terminated UTF-16 string.
    unsafe {
        let _ = RegSetValueExW(key, name, None, REG_SZ, Some(&bytes));
    }
}

/// Copies this program into the user's programs and adds it to the Start menu.
/// Returns the installed executable.
pub fn install() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = install_dir().ok_or("LOCALAPPDATA is not set")?;
    let link_path = shortcut().ok_or("APPDATA is not set")?;
    std::fs::create_dir_all(&dir)?;
    let installed = dir.join("sanly.exe");
    if !is_installed_copy() {
        std::fs::copy(std::env::current_exe()?, &installed)?;
    }
    // SAFETY: COM is initialised on this thread and every string outlives its
    // call; the registry key is closed after use.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(installed.as_os_str()))?;
        link.SetDescription(w!("Sanly launcher"))?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(link_path.as_os_str()), true)?;

        let mut key = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, UNINSTALL_KEY, &mut key).ok()?;
        let exe = installed.display().to_string();
        set_text(key, w!("DisplayName"), "Sanly");
        set_text(key, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"));
        set_text(key, w!("DisplayIcon"), &exe);
        set_text(
            key,
            w!("UninstallString"),
            &format!("\"{exe}\" --uninstall"),
        );
        for name in [w!("NoModify"), w!("NoRepair")] {
            let _ = RegSetValueExW(key, name, None, REG_DWORD, Some(&1u32.to_le_bytes()));
        }
        let _ = RegCloseKey(key);
    }
    Ok(installed)
}

/// Removes the program, its Start menu entry and its autostart. Settings and
/// history stay.
pub fn uninstall() {
    super::system::set_autostart(false);
    if let Some(link) = shortcut() {
        let _ = std::fs::remove_file(link);
    }
    // SAFETY: a constant key name.
    unsafe {
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, UNINSTALL_KEY);
    }
    // A running program cannot delete itself, so a hidden prompt does it
    // shortly after. Only the two names Sanly made are removed.
    if let Some(dir) = install_dir() {
        let exe = dir.join("sanly.exe");
        let script = format!(
            "ping 127.0.0.1 -n 3 >nul & del /q \"{}\" & rmdir \"{}\"",
            exe.display(),
            dir.display()
        );
        // The folder it runs in is where it looks for `ping`.
        let system = in_windows("System32");
        let _ = Command::new(system.join("cmd.exe"))
            .raw_arg(format!("/c \"{script}\""))
            .current_dir(system)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}
