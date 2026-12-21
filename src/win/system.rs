//! Everything that reaches outside Sanly on Windows.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HWND, LUID};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use super::{install, wide};
use crate::app::model::{Date, Host, Power, Process};
use crate::app::theme::BRAND;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("Sanly")
}

/// Runs a shell verb such as `open` or `runas`.
fn execute(verb: PCWSTR, file: &str, parameters: Option<&str>) {
    let file = HSTRING::from(file);
    let parameters = parameters.map(HSTRING::from);
    let home = std::env::var_os("USERPROFILE").map(HSTRING::from);
    // SAFETY: every string outlives the call.
    unsafe {
        ShellExecuteW(
            None,
            verb,
            &file,
            parameters
                .as_ref()
                .map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            home.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            SW_SHOWNORMAL,
        );
    }
}

pub fn launch(id: &str, admin: bool) {
    let verb = if admin { w!("runas") } else { PCWSTR::null() };
    execute(verb, &format!("shell:AppsFolder\\{id}"), None);
}

pub fn open(target: &str) {
    execute(w!("open"), target, None);
}

pub fn reveal(path: &str) {
    execute(
        w!("open"),
        "explorer.exe",
        Some(&format!("/select,\"{path}\"")),
    );
}

pub fn run_command(command: &str, admin: bool) {
    let verb = if admin { w!("runas") } else { w!("open") };
    execute(verb, "cmd.exe", Some(&format!("/k {command}")));
}

fn shutdown(arguments: &[&str]) {
    let _ = Command::new("shutdown.exe")
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Sleeping needs a privilege that users hold but have switched off.
fn enable_shutdown_privilege() {
    // SAFETY: the token is closed again, and the structures are complete.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token).is_err() {
            return;
        }
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid).is_ok() {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let _ = AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None);
        }
        let _ = CloseHandle(token);
    }
}

pub fn power(action: Power) {
    match action {
        // SAFETY: no arguments.
        Power::Lock => unsafe {
            let _ = LockWorkStation();
        },
        Power::Sleep => {
            enable_shutdown_privilege();
            // SAFETY: plain values only.
            unsafe {
                let _ = SetSuspendState(false, false, false);
            }
        }
        Power::SignOut => shutdown(&["/l"]),
        Power::Restart => shutdown(&["/r", "/t", "0"]),
        Power::ShutDown => shutdown(&["/s", "/t", "0"]),
    }
}

pub fn kill(pid: u32) {
    if pid <= 4 {
        return;
    }
    // SAFETY: the handle is closed after use.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(process, 1);
            let _ = CloseHandle(process);
        }
    }
}

/// Copies `text` to the clipboard.
pub fn set_clipboard(window: HWND, text: &str) {
    let text = wide(text);
    // SAFETY: the memory is sized for `text`, and the clipboard owns it once
    // SetClipboardData succeeds.
    unsafe {
        if OpenClipboard(Some(window)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2) {
            let at = GlobalLock(memory).cast::<u16>();
            if !at.is_null() {
                std::ptr::copy_nonoverlapping(text.as_ptr(), at, text.len());
                let _ = GlobalUnlock(memory);
                let _ = SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Whether the program that copied asked for it not to be remembered, as
/// password managers do. The clipboard must be open.
fn private_clipboard() -> bool {
    // SAFETY: registering a format name has no preconditions.
    let format = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) };
    // SAFETY: only asks what the clipboard holds.
    let present = |name| unsafe { IsClipboardFormatAvailable(format(name)).is_ok() };
    if present(w!("ExcludeClipboardContentFromMonitorProcessing"))
        || present(w!("Clipboard Viewer Ignore"))
    {
        return true;
    }
    // This marker is a number, where zero asks to be left out.
    // SAFETY: the number is read only if the memory is large enough for it.
    unsafe {
        let Ok(handle) = GetClipboardData(format(w!("CanIncludeInClipboardHistory"))) else {
            return false;
        };
        let memory = HGLOBAL(handle.0);
        let at = GlobalLock(memory).cast::<u32>();
        if at.is_null() {
            return false;
        }
        let refused = GlobalSize(memory) >= 4 && at.read_unaligned() == 0;
        let _ = GlobalUnlock(memory);
        refused
    }
}

/// The clipboard's text. With `keep`, private contents are left out.
pub fn clipboard_text(window: HWND, keep: bool) -> Option<String> {
    // SAFETY: the data is only read while the clipboard is open, within the
    // size Windows reports for it.
    unsafe {
        OpenClipboard(Some(window)).ok()?;
        if keep && private_clipboard() {
            let _ = CloseClipboard();
            return None;
        }
        let text = GetClipboardData(u32::from(CF_UNICODETEXT.0))
            .ok()
            .and_then(|handle| {
                let memory = HGLOBAL(handle.0);
                let at = GlobalLock(memory).cast::<u16>();
                if at.is_null() {
                    return None;
                }
                let length = GlobalSize(memory) / 2;
                let units = std::slice::from_raw_parts(at, length);
                let end = units.iter().position(|&u| u == 0).unwrap_or(length);
                let text = String::from_utf16_lossy(&units[..end]);
                let _ = GlobalUnlock(memory);
                Some(text)
            });
        let _ = CloseClipboard();
        text
    }
}

fn registry_number(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut number = 0u32;
    let mut size = 4;
    // SAFETY: `number` has room for the four bytes `size` states.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut number).cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    Some(number)
}

/// Whether apps are dark, and the accent colour as `0xRRGGBB`.
pub fn appearance() -> (bool, u32) {
    let dark = registry_number(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
    ) == Some(0);
    // Stored as alpha, blue, green, red.
    let accent = registry_number(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor"))
        .map_or(BRAND, |abgr| {
            ((abgr & 0xFF) << 16) | (abgr & 0xFF00) | ((abgr >> 16) & 0xFF)
        });
    (dark, accent)
}

pub fn set_autostart(on: bool) {
    let exe = std::env::current_exe().ok();
    write_autostart(exe.filter(|_| on).as_deref());
}

/// Starts `exe` at login, or nothing.
pub fn write_autostart(exe: Option<&Path>) {
    // SAFETY: the key is closed after use and the value ends in a zero.
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, RUN_KEY, &mut key).is_err() {
            return;
        }
        match exe {
            Some(exe) => {
                let command = wide(&format!("\"{}\" --background", exe.display()));
                let bytes: Vec<u8> = command.iter().flat_map(|u| u.to_le_bytes()).collect();
                let _ = RegSetValueExW(key, w!("Sanly"), None, REG_SZ, Some(&bytes));
            }
            None => {
                let _ = RegDeleteValueW(key, w!("Sanly"));
            }
        }
        let _ = RegCloseKey(key);
    }
}

pub fn autostart_is_set() -> bool {
    // SAFETY: only asks whether the value exists.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            w!("Sanly"),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
        .is_ok()
    }
}

/// The installed font families that can write English.
fn installed_fonts() -> windows::core::Result<Vec<String>> {
    // SAFETY: the DirectWrite objects stay on this thread, and every buffer
    // has the size DirectWrite asked for.
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        dwrite.GetSystemFontCollection(&mut collection, false)?;
        let Some(collection) = collection else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for i in 0..collection.GetFontFamilyCount() {
            let family = collection.GetFontFamily(i)?;
            let font = family.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?;
            // A symbol font would leave the whole launcher unreadable.
            if font.IsSymbolFont().as_bool() || !font.HasCharacter(u32::from('a'))?.as_bool() {
                continue;
            }
            let localized = family.GetFamilyNames()?;
            let (mut index, mut exists) = (0, false.into());
            localized.FindLocaleName(w!("en-us"), &mut index, &mut exists)?;
            if !exists.as_bool() {
                index = 0;
            }
            let mut buffer = vec![0u16; localized.GetStringLength(index)? as usize + 1];
            localized.GetString(index, &mut buffer)?;
            buffer.pop();
            names.push(String::from_utf16_lossy(&buffer));
        }
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup();
        Ok(names)
    }
}

pub struct WindowsHost;

impl Host for WindowsHost {
    fn today(&self) -> Date {
        // SAFETY: no arguments.
        let now = unsafe { GetLocalTime() };
        Date {
            year: i32::from(now.wYear),
            month: u32::from(now.wMonth),
            day: u32::from(now.wDay),
        }
    }

    fn unix_time(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    fn random(&self, out: &mut [u8]) {
        // SAFETY: the system generator fills exactly the slice given.
        let status = unsafe { BCryptGenRandom(None, out, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        assert!(status.is_ok(), "the system's random source failed");
    }

    /// The programs of this session that could be ended.
    fn processes(&self) -> Vec<Process> {
        let mut found = Vec::new();
        // SAFETY: handles are closed after use and `entry` states its size.
        unsafe {
            let mut own_session = 0;
            let _ = ProcessIdToSessionId(std::process::id(), &mut own_session);
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return found;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let pid = entry.th32ProcessID;
                let mut session = 0;
                if pid > 4
                    && pid != std::process::id()
                    && ProcessIdToSessionId(pid, &mut session).is_ok()
                    && session == own_session
                    && let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                {
                    let mut memory = PROCESS_MEMORY_COUNTERS::default();
                    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                    let _ = K32GetProcessMemoryInfo(process, &mut memory, size);
                    let _ = CloseHandle(process);
                    let end = entry.szExeFile.iter().position(|&u| u == 0).unwrap_or(0);
                    found.push(Process {
                        pid,
                        name: String::from_utf16_lossy(&entry.szExeFile[..end]),
                        memory: memory.WorkingSetSize as u64,
                    });
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }

    fn autostart(&self) -> bool {
        autostart_is_set()
    }

    fn installed(&self) -> Option<bool> {
        Some(install::is_installed_copy())
    }

    fn offers_desktop_shortcut(&self) -> bool {
        false
    }

    fn fonts(&self) -> Vec<String> {
        installed_fonts().unwrap_or_default()
    }

    fn has_logo_tap(&self) -> bool {
        true
    }

    fn can_elevate(&self) -> bool {
        true
    }
}
