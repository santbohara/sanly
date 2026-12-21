//! Sanly: a small, fast launcher for Windows and Linux.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use win as platform;

/// What a run of `sanly` asks of the launcher, which may already be running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show,
    Toggle,
    Quit,
}

const HELP: &str = "Sanly, a small launcher.

Usage: sanly [option]

  (none)        show the launcher, starting it if needed
  --toggle      show or hide the launcher
  --background  start without showing, as at login
  --quit        stop the launcher
  --version     print the version
  --help        print this help";

fn main() {
    let mut command = Command::Show;
    let mut background = false;
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--toggle" => command = Command::Toggle,
            "--quit" => command = Command::Quit,
            "--background" => background = true,
            "--version" | "-V" => return println!("sanly {}", env!("CARGO_PKG_VERSION")),
            "--help" | "-h" => return println!("{HELP}"),
            #[cfg(windows)]
            "--uninstall" => return platform::uninstall(),
            _ => return eprintln!("sanly: unknown option {argument}\n\n{HELP}"),
        }
    }
    if let Err(error) = platform::run(command, background) {
        platform::fatal(&error.to_string());
        std::process::exit(1);
    }
}
