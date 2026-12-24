# Sanly: plan

A keyboard-first launcher for Windows and Linux, written entirely in Rust.
Press a shortcut, type, press Enter.

## Budgets

These are targets. CI measures binary size and fails a build that exceeds it.

| | Target |
| --- | --- |
| Windows executable | 1.5 MB or less |
| Linux executable | 3 MB or less |
| Memory while hidden | 20 MB or less |
| Shortcut to visible window | 50 ms or less |
| CPU while hidden | about 0% |

## Architecture

No GUI toolkit, web view or async runtime.

| Part | Contents |
| --- | --- |
| `app` (shared) | Search and ranking, calculator, bangs, config, history, theme, layout, keyboard handling, drawing through a small canvas interface, our own vector icons |
| `windows` | Borderless window with per-pixel transparency, Direct2D and DirectWrite, global shortcut or Windows-key hook, installed-app list and icons, autostart, tray icon |
| `linux` | X11 window, software drawing, `.desktop` files and icon themes, global shortcut, autostart |

Both platforms share every layout rule and keyboard behaviour, so they look and
act the same.

## Interface

- Window 680 wide. At the default text size of 13: search box 52 high, result
  row 46, section title 26, icon 28. All of these follow the text size.
- Any installed text font can be chosen; the system font is the default.
- Results are grouped: Apps, Files, Commands, Calculator, Link, Run, Web.
- The selected row has an accent bar and shows `Open [Enter]` and `Actions [Tab]`.
- Light, dark or system theme in one of seven palettes, with a selectable accent
  colour and opacity. A test keeps the text of every palette readable.
- Recently used apps rank higher and appear while the box is empty.

| Key | Action |
| --- | --- |
| Windows key tapped alone (Windows), Alt+Space (Linux) | Show or hide (configurable) |
| Up, Down, Page Up, Page Down | Move |
| Enter | Open |
| Ctrl+1 to Ctrl+9 | Open that result, counted from the search box |
| Ctrl+Shift+Enter | Run as administrator (Windows) |
| Tab or right-click | More actions; on a folder, Tab looks inside |
| Ctrl+Shift+E | Show in file manager |
| Ctrl+Shift+C | Copy path |
| Esc | Go back, then close |

## Position, margin and corners

| Setting | Values | Default |
| --- | --- | --- |
| `position` | `top` or `bottom` | `bottom` |
| `display` | `mouse`, `main` or the id of one display | `mouse` |
| `margin` | 0 to 400, distance from that screen edge | 24 |
| `corner_radius` | 0 (square) to 32 | 12 |

At the top, the search box is first and results go down. At the bottom, the
search box stays by the bottom edge and results stack upward, with the best
match next to the box.

## First-run setup

Runs inside the launcher window. Type `sanly setup` to run it again.

1. Install for this user, or run without installing.
2. Start at login: yes or no.
3. Choose the shortcut.
4. Choose position, margin, corner radius and theme, with a live preview.

Autostart uses the per-user `Run` registry key on Windows and
`~/.config/autostart` on Linux. Neither needs administrator rights.

## Linux support

| Session | Window placement | Shortcut |
| --- | --- | --- |
| X11 | Full | Registered by Sanly |
| GNOME on Wayland | Through XWayland | Setup adds a GNOME shortcut that runs `sanly --toggle` |
| KDE, Sway, Hyprland on Wayland | Through XWayland | Add a desktop shortcut for `sanly --toggle` |

Native Wayland placement for KDE, Sway and Hyprland comes later.

## Milestones

**0.1: usable launcher**
Window with position, margin and corners; app search with history; calculator;
links; run command; web search and bangs; actions list; lock, sleep, restart and
shut down; settings; setup and autostart; tray icon; release pipeline; and the
tools below.

**0.2**
Done: looking through folders by path; play, next, previous and mute.
To do: searching files by name, switching and controlling open windows, volume.

**0.3**
Wi-Fi and Bluetooth, night light, dark mode, time in other cities, system
settings pages, native Wayland, background blur.

## Releases

GitHub Actions:

- Every push: format check, lint, tests and build on Windows and Linux, and
  the Linux packages.
- Every `v*` tag: a GitHub release with
  - Windows: `.exe` and `.zip`
  - Linux x86_64: `.deb`, `.rpm`, `.AppImage` and `.tar.gz`, built from one
    statically linked binary so they run on any distribution
  - `SHA256SUMS.txt`

The Windows build is unsigned, so SmartScreen warns on first run. Code signing
can be added later.

## Known limits

- **Blur:** 0.1 draws a translucent or solid background without blur. The
  standard Windows blur only allows fixed corner sizes, which conflicts with an
  adjustable radius. Blur at any radius needs more work and is planned for 0.3.
- **Linux blur** depends on the desktop. GNOME does not offer it.

## Tools in 0.1

| Feature | Example | Notes |
| --- | --- | --- |
| Clipboard history | `clip` lists recently copied text | Off by default, kept in memory only |
| Unit conversion | `10 km to mi`, `72 f to c` | Works offline |
| Nepali date | `bs 2026-12-21`, `ad 2083-09-06`, `bs` | Bikram Sambat and Gregorian |
| End a process | `kill chrome` | Asks for a second Enter |
| Developer tools | `uuid`, `pw 20`, `base64 text`, `epoch` | Result is copied on Enter |

Possible later: pinned favourites, snippets, emoji search.
