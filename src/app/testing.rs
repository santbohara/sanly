//! Stand-ins for the system, used by tests.

use std::path::{Path, PathBuf};

use super::display::Display;
use super::files::Entry;
use super::model::{AppEntry, Date, Host, Process};

pub struct FakeHost;

impl Host for FakeHost {
    fn today(&self) -> Date {
        Date {
            year: 2026,
            month: 12,
            day: 21,
        }
    }

    fn unix_time(&self) -> u64 {
        1_797_800_000
    }

    fn random(&self, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = (i * 31) as u8;
        }
    }

    fn processes(&self) -> Vec<Process> {
        vec![
            Process {
                pid: 10,
                name: "firefox".into(),
                memory: 500 << 20,
            },
            Process {
                pid: 11,
                name: "shell".into(),
                memory: 5 << 20,
            },
        ]
    }

    fn autostart(&self) -> bool {
        false
    }

    fn installed(&self) -> Option<bool> {
        None
    }

    fn offers_desktop_shortcut(&self) -> bool {
        false
    }

    fn can_elevate(&self) -> bool {
        false
    }

    fn has_logo_tap(&self) -> bool {
        false
    }

    fn fonts(&self) -> Vec<String> {
        ["Arial", "Consolas", "Georgia"].map(String::from).to_vec()
    }

    fn home(&self) -> Option<PathBuf> {
        Some("/home/me".into())
    }

    fn list(&self, folder: &Path) -> Option<Vec<Entry>> {
        let entry = |(name, folder): (&str, bool)| Entry {
            name: name.into(),
            folder,
            hidden: name.starts_with('.'),
        };
        let home = [
            (".config", true),
            ("Documents", true),
            ("Downloads", true),
            ("my notes.txt", false),
            ("notes.txt", false),
        ];
        (folder == Path::new("/home/me")).then(|| home.map(entry).to_vec())
    }
}

pub fn apps(names: &[&str]) -> Vec<AppEntry> {
    names
        .iter()
        .map(|&name| AppEntry {
            id: name.into(),
            name: name.into(),
            detail: String::new(),
            keywords: Vec::new(),
            path: None,
            icon: None,
        })
        .collect()
}

/// Two displays, the first of them the main one.
pub fn displays() -> Vec<Display> {
    [("eDP-1", true), ("HDMI-1", false)]
        .map(|(name, main)| Display {
            id: name.into(),
            name: name.into(),
            main,
        })
        .to_vec()
}

/// An empty folder for one test.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sanly-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
