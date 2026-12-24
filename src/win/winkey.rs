//! A tap of the Windows key opens Sanly instead of the Start menu.
//!
//! Windows cannot register that key on its own as a shortcut, so a keyboard
//! hook watches for it. A hook is shown every key press: this one only looks
//! for the Windows key being pressed and released by itself, and keeps nothing.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Marks the keys Sanly sends, so that it does not react to them.
const OURS: usize = 0x5341_4E4C;
/// A key that does nothing. Pressed while the Windows key is down, it keeps
/// Windows from opening Start when that key comes up.
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Tells a tap of the Windows key from its use with other keys.
#[derive(Default)]
struct Tap {
    /// The Windows key that went down with nothing else.
    alone: Option<u16>,
}

impl Tap {
    /// Takes one key event; `modified` says whether Ctrl, Alt or Shift is
    /// down. Returns true when the event completes a tap.
    fn follow(&mut self, key: u16, down: bool, modified: bool) -> bool {
        let logo = key == VK_LWIN.0 || key == VK_RWIN.0;
        match (logo, down) {
            (true, true) => {
                // Both Windows keys together are not a tap. A held key sends
                // the same press again, which changes nothing.
                let other = self.alone.is_some_and(|held| held != key);
                self.alone = (!modified && !other).then_some(key);
                false
            }
            (true, false) => self.alone.take() == Some(key),
            (false, true) => {
                self.alone = None;
                false
            }
            (false, false) => false,
        }
    }
}

thread_local! {
    static TAP: RefCell<Tap> = RefCell::default();
    /// The window to tell, and with which message.
    static TARGET: Cell<(isize, u32)> = const { Cell::new((0, 0)) };
}

fn key_event(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS, mark: usize) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: mark,
            },
        },
    }
}

fn send(events: &[INPUT]) -> bool {
    // SAFETY: the events are complete and their size is stated.
    let sent = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
    sent == events.len() as u32
}

/// Presses and releases `key` as if on the keyboard.
pub fn tap(key: VIRTUAL_KEY) {
    send(&[
        key_event(key, KEYBD_EVENT_FLAGS(0), OURS),
        key_event(key, KEYEVENTF_KEYUP, OURS),
    ]);
}

/// Releases the Windows key without Start opening.
fn release_quietly(logo: VIRTUAL_KEY) -> bool {
    send(&[
        key_event(MASK, KEYBD_EVENT_FLAGS(0), OURS),
        key_event(MASK, KEYEVENTF_KEYUP, OURS),
        key_event(logo, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY, OURS),
    ])
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this hook Windows passes a KBDLLHOOKSTRUCT.
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if event.dwExtraInfo != OURS {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let key = event.vkCode as u16;
            let modified = [VK_CONTROL, VK_MENU, VK_SHIFT]
                .iter()
                // SAFETY: reads the keyboard's state.
                .any(|k| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0);
            // The borrow ends here: sending keys below can call this again.
            let tapped = TAP.with_borrow_mut(|tap| tap.follow(key, down, modified));
            if tapped && release_quietly(VIRTUAL_KEY(key)) {
                let (window, message) = TARGET.get();
                // SAFETY: posting to a window that is gone only fails.
                unsafe {
                    let window = HWND(window as *mut _);
                    let _ = PostMessageW(Some(window), message, WPARAM(0), LPARAM(0));
                }
                // The key has been released above.
                return LRESULT(1);
            }
        }
    }
    // SAFETY: passes the event on as it came.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Watching for taps, until dropped.
pub struct WinKey {
    thread: u32,
    handle: Option<JoinHandle<()>>,
}

impl WinKey {
    /// Posts `message` to `window` for each tap. The hook has a thread of its
    /// own, because Windows drops a hook that is slow to answer.
    pub fn watch(window: HWND, message: u32) -> Option<Self> {
        let window = window.0 as isize;
        let (ready, answer) = channel();
        let handle = std::thread::spawn(move || {
            TARGET.set((window, message));
            // SAFETY: the hook is removed by the thread that set it, after the
            // message loop it needs has ended.
            unsafe {
                let module = GetModuleHandleW(None).ok().map(Into::into);
                let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0) else {
                    let _ = ready.send(None);
                    return;
                };
                let mut next = MSG::default();
                // Gives the thread its queue before anyone posts to it.
                let _ = PeekMessageW(&mut next, None, 0, 0, PM_NOREMOVE);
                let _ = ready.send(Some(GetCurrentThreadId()));
                while GetMessageW(&mut next, None, 0, 0).0 > 0 {}
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        let thread = answer.recv().ok().flatten()?;
        Some(Self {
            thread,
            handle: Some(handle),
        })
    }
}

impl Drop for WinKey {
    fn drop(&mut self) {
        // SAFETY: ends the hook thread's message loop.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::core::w;

    use super::*;
    use crate::app::model::Host;
    use crate::win::system::WindowsHost;

    #[test]
    fn only_the_key_by_itself_is_a_tap() {
        const WIN: u16 = VK_LWIN.0;
        const RIGHT: u16 = VK_RWIN.0;
        const E: u16 = 0x45;
        let taps = |events: &[(u16, bool)]| {
            let mut tap = Tap::default();
            events
                .iter()
                .filter(|&&(key, down)| tap.follow(key, down, false))
                .count()
        };
        assert_eq!(taps(&[(WIN, true), (WIN, false)]), 1);
        assert_eq!(taps(&[(RIGHT, true), (RIGHT, false)]), 1);
        // Held for a while, the key repeats.
        assert_eq!(taps(&[(WIN, true), (WIN, true), (WIN, false)]), 1);
        // Win+E.
        assert_eq!(taps(&[(WIN, true), (E, true), (E, false), (WIN, false)]), 0);
        let both = [(WIN, true), (RIGHT, true), (RIGHT, false), (WIN, false)];
        assert_eq!(taps(&both), 0);
        // With Ctrl, Alt or Shift already down.
        let mut tap = Tap::default();
        assert!(!tap.follow(WIN, true, true));
        assert!(!tap.follow(WIN, false, true));
    }

    /// Presses the Windows key for real, so it only runs when asked.
    #[test]
    fn a_real_tap_reaches_sanly_and_not_start() {
        if std::env::var_os("SANLY_KEY_TEST").is_none() {
            return;
        }
        const TAPPED: u32 = WM_APP + 9;
        let pause = || std::thread::sleep(std::time::Duration::from_millis(700));
        let process_of = |window: HWND| {
            let mut pid = 0;
            // SAFETY: `pid` is a local.
            unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
            let name = WindowsHost
                .processes()
                .into_iter()
                .find(|p| p.pid == pid)
                .map(|p| p.name);
            (pid, name)
        };
        // SAFETY: a window that only receives messages, on this thread.
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap();
            let watching = WinKey::watch(window, TAPPED).unwrap();
            let before = GetForegroundWindow();
            // As a keyboard would send it: not marked as Sanly's.
            assert!(send(&[
                key_event(VK_LWIN, KEYEVENTF_EXTENDEDKEY, 0),
                key_event(VK_LWIN, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY, 0),
            ]));
            pause();
            let mut message = MSG::default();
            let told =
                PeekMessageW(&mut message, Some(window), TAPPED, TAPPED, PM_REMOVE).as_bool();
            let after = GetForegroundWindow();
            let held = GetAsyncKeyState(i32::from(VK_LWIN.0)) < 0;
            println!(
                "told: {told}, key left down: {held}, in front before: {:?}, after: {:?}",
                process_of(before).1,
                process_of(after).1
            );
            let opened = after != before && process_of(after).0 != GetCurrentProcessId();
            if opened {
                // Close whatever opened.
                send(&[
                    key_event(VK_ESCAPE, KEYBD_EVENT_FLAGS(0), 0),
                    key_event(VK_ESCAPE, KEYEVENTF_KEYUP, 0),
                ]);
            }
            drop(watching);
            let _ = DestroyWindow(window);
            assert!(told, "the tap was not reported");
            assert!(!held, "the Windows key was left down");
            assert!(!opened, "something else came to the front");
        }
    }
}
