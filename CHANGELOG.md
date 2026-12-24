# Changelog

## 0.1.2

New:

- Type a path such as `~/doc` or `C:\Users\` to look through folders and open files. Tab goes into a folder, Ctrl+Backspace goes back up.
- Choose a theme palette: Catppuccin, Dracula, Gruvbox, Nord, Solarized or Tokyo Night, each with a light and a dark side. Type `sanly settings` and look for Theme palette.
- Play or pause, next track, previous track and mute.
- Ctrl+1 to Ctrl+9 open a result directly.
- `200 + 10%` gives 220, as on a pocket calculator.
- On KDE, the accent colour follows the desktop.
- A command waiting for a second Enter is shown in a warning colour.
- Drawing takes less than half the time on Linux.

Security:

- On Windows, system programs are started from the Windows folder only. A file named like one of them, next to Sanly in Downloads, could have been started instead.
- A password made with `pw` is marked as private, so clipboard histories that respect the mark do not keep it.
- Ending a program checks that it is still the same program, in case its number was reused.
- On Linux without a session folder, Sanly no longer listens in the shared `/tmp`.

Fixed:

- A double click, or a held Enter, could confirm restarting or shutting down.
- Clearing the clipboard history from settings threw you out of settings.
- One unreadable character in `config.toml` reset every setting.
- Saving settings replaced a `config.toml` that was a link to another file.
- Programs started from the AppImage inherited its private variables.
- On Windows, a command with a quoted path and quoted arguments did not run.

The Windows build is not code-signed, so SmartScreen may warn on first run. Check downloads against `SHA256SUMS.txt`.

## 0.1.1

- Choose the display Sanly opens on: the one with the mouse, the main one, or a particular one. Type `sanly settings` and look for Display.
- A chosen display that is unplugged gives way to the main one until it is back.
- Fixed Sanly staying open when another window was clicked just after it appeared, or when it was never given the keyboard.
- Fixed Sanly opening on the wrong display on KDE with Wayland.
- Fixed a second copy starting on Linux when the shortcut was pressed while Sanly was still starting, which left a launcher on screen that no shortcut could close.
- While open, Sanly stays on its display instead of moving when system settings change.

On Wayland desktops other than KDE, following the mouse may pick the wrong display. Choose the main display or a particular one there.

The Windows build is not code-signed, so SmartScreen may warn on first run. Check downloads against `SHA256SUMS.txt`.

## 0.1.0

The first release.

- Open with a tap of the Windows key, or a shortcut you choose (Alt+Space on Linux).
- Find and start apps, with recently used ones first.
- Calculate, convert units, and convert between Nepali (BS) and English dates.
- Search the web, use bangs, open links, run commands and end programs.
- Lock, sleep, sign out, restart and shut down.
- Clipboard history, off unless you turn it on and kept in memory only.
- Developer tools: UUIDs, passwords, Base64, URL encoding and epoch time.
- Choose top or bottom, the margin, corner radius, theme, accent colour, opacity, font and text size.
- First-run setup, with start at login if you want it.

The Windows build is not code-signed, so SmartScreen may warn on first run. Check downloads against `SHA256SUMS.txt`.
