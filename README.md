<p align="center"><img src="assets/logo.svg" width="96" alt="Sanly logo"></p>

<h1 align="center">Sanly</h1>

<p align="center">A small, fast launcher for Windows and Linux.<br>Press a shortcut, type, press Enter.</p>

Sanly is written entirely in Rust, with no web view, GUI toolkit or background
service. It opens at the top or bottom of the screen, with the margin and corner
radius you choose.

<p align="center"><img src="docs/screenshots/search.png" width="680" alt="Apps matching what was typed, with the launcher at the bottom of the screen"></p>

<p align="center"><img src="docs/screenshots/convert.png" width="680" alt="A unit conversion in the light theme"></p>

<p align="center"><img src="docs/screenshots/settings.png" width="680" alt="Settings, inside the launcher"></p>

## Install

Download from the releases page.

### Windows

Run `sanly-<version>-windows-x86_64.exe`. The first-run setup offers to install
it for your user (no administrator rights), or you can keep running it from
where it is. To remove it, use the Windows list of installed apps, or Sanly's
settings.

The build is not code-signed, so Windows SmartScreen may warn on first run.
Choose **More info**, then **Run anyway**.

### Linux

| Distribution | Command |
| --- | --- |
| Debian, Ubuntu, Mint | `sudo apt install ./sanly-<version>-linux-x86_64.deb` |
| Fedora, RHEL, AlmaLinux | `sudo dnf install ./sanly-<version>-linux-x86_64.rpm` |
| openSUSE | `sudo zypper install ./sanly-<version>-linux-x86_64.rpm` |
| Any | `chmod +x sanly-<version>-linux-x86_64.AppImage`, then run it |
| Any | unpack the `.tar.gz` and put `sanly` somewhere on your `PATH` |

Then run `sanly`. All packages contain the same statically linked program.

On Wayland, Sanly runs through XWayland and cannot take a global shortcut
itself. On GNOME the setup can add one for you. On other desktops, create a
shortcut that runs `sanly --toggle`.

## Use

On Windows, tap the Windows key to show and hide Sanly; on Linux, press
`Alt+Space`. You can change the shortcut in setup or in settings.

The Windows key opens Sanly instead of the Start menu only when tapped on its
own, so `Win+E`, `Win+L` and the like work as before. `Ctrl+Esc` and the Start
button still open Start. While a program running as administrator is in front,
Windows keeps the key to itself.

To see the key, Sanly installs a keyboard hook while this shortcut is chosen.
The hook looks only for that key being tapped and records nothing.

| Type | To |
| --- | --- |
| part of a name | open an app |
| `~/doc`, `/etc/`, `C:\Users\` | look through folders and open files |
| `2^10 + 5`, `200 + 10%` | calculate |
| `10 km to mi`, `72 f to c`, `5 ropani to sqm` | convert units |
| `bs`, `bs 2026-12-21`, `ad 2083-09-06` | convert Nepali (BS) and English (AD) dates |
| `example.com` | open a link |
| `!yt cats`, `!gh rust`, `!w Nepal` | search one site |
| `> ipconfig` | run a command |
| `kill chrome` | end a program |
| `clip` | pick from recently copied text |
| `uuid`, `pw 20`, `base64 text`, `unbase64 dGV4dA==` | make or convert a value |
| `urlencode a b`, `urldecode a%20b`, `epoch`, `epoch 0` | make or convert a value |
| `play`, `next track`, `previous track`, `mute` | control music and sound |
| `lock`, `sleep`, `sign out`, `restart`, `shut down` | control the computer |
| `sanly settings`, `sanly setup`, `quit sanly` | manage Sanly |

Anything else can be searched on the web. Ending a program, signing out,
restarting and shutting down ask for a second Enter.

A path starts with `~/` or `/` on Linux, and with `~\` or a drive such as `C:\` on
Windows. Hidden files show once you type the start of their name. On Linux, play
and next track need `busctl`, which comes with systemd, and mute needs `wpctl` or
`pactl`.

| Key | Action |
| --- | --- |
| Up, Down, Page Up, Page Down, Ctrl+P, Ctrl+N | move |
| Enter | open |
| Ctrl+1 to Ctrl+9 | open that result, counted from the search box |
| Ctrl+Shift+Enter | run as administrator (Windows) |
| Tab, or right-click | more actions; on a folder, Tab looks inside |
| Ctrl+Backspace | delete a word, or go up a folder |
| Ctrl+Shift+E | show in the file manager |
| Ctrl+Shift+C | copy the path |
| Left, Right | change a setting (add Shift for bigger steps) |
| Esc | go back, then close |

## Settings

Type `sanly settings`. On Windows the tray icon opens them too. Changes apply as
you make them.

| Setting | Values | Default |
| --- | --- | --- |
| Position | top, bottom | bottom |
| Display | follow mouse, main, or one of the connected displays | follow mouse |
| Margin | 0 to 400, from that edge of the screen | 24 |
| Corner radius | 0 (square) to 32 | 12 |
| Theme | system, light, dark | system |
| Theme palette | Sanly, Catppuccin, Dracula, Gruvbox, Nord, Solarized or Tokyo Night, each light and dark | Sanly |
| Accent colour | system (or the palette's own), or one of six colours | system |
| Opacity | 60% to 100% | 97% |
| Font | the system font, or any installed text font | system |
| Font size | 10 to 18; rows and icons follow it | 13 |
| Results shown | 3 to 12 | 8 |
| Shortcut | the Windows key alone (Windows only), a key with Ctrl, Alt or Super, or an F key | Windows key; Alt+Space on Linux |
| Start at login | on, off | off |
| Clipboard history | on, off | off |

A chosen display that is not connected gives way to the main one until it is
back. On Wayland, following the mouse works on KDE. Other Wayland desktops do not
tell Sanly where the mouse is, so it may open on the wrong display there: choose
the main display or a particular one instead.

At the bottom of the screen the search box stays by the edge and results stack
upward, with the best match next to the box.

Settings are kept in `config.toml`, in `%APPDATA%\Sanly` on Windows and
`~/.config/sanly` on Linux. You can add your own bangs there:

```toml
bang.rs = "https://docs.rs/releases/search?query={query}"
```

## Privacy

Sanly sends nothing anywhere. A web search or link opens in your browser only
when you choose it. Clipboard history is off unless you turn it on, is kept in
memory only, and skips text that password managers mark as private. A password
made with `pw` is marked the same way, so clipboard histories that respect the
mark do not keep it.

## Build

With [rustup](https://rustup.rs), which installs the Rust version named in
`rust-toolchain.toml` on the first build:

```bash
cargo build --release
```

For the static Linux binary used in releases:

```bash
rustup target add x86_64-unknown-linux-musl
```

```bash
cargo build --release --target x86_64-unknown-linux-musl
```

Tests run with `cargo test`. Icons are generated from `assets/logo.svg` with
`cargo run --example icons` on Linux.

## Release

Set the version in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, add
a section for it to `CHANGELOG.md` (it becomes the release notes), commit, then
push a matching tag:

```bash
git tag v0.1.0
```

```bash
git push origin v0.1.0
```

GitHub Actions builds the Windows `.exe` and `.zip`, the Linux `.deb`, `.rpm`,
`.AppImage` and `.tar.gz`, and publishes them with checksums. Running the
Release workflow by hand builds the same files without publishing them.

## License

See [LICENSE](LICENSE).
