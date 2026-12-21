//! Installed applications from `.desktop` files, with their icons.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use resvg::{tiny_skia, usvg};

use crate::app::model::{AppEntry, Image};

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

pub fn xdg_dir(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .filter(|v| Path::new(v).is_absolute())
        .map_or_else(|| home().join(fallback), PathBuf::from)
}

/// Folders that hold `applications` and `icons`, most important first.
fn data_dirs() -> Vec<PathBuf> {
    let user = xdg_dir("XDG_DATA_HOME", ".local/share");
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut dirs = vec![user.clone(), user.join("flatpak/exports/share")];
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    dirs.push("/var/lib/flatpak/exports/share".into());
    dirs.push("/var/lib/snapd/desktop".into());
    let mut seen = HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// The keys of a file's `[Desktop Entry]` group.
pub fn desktop_entry(text: &str) -> HashMap<&str, &str> {
    let mut keys = HashMap::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            keys.insert(key.trim(), value.trim());
        }
    }
    keys
}

/// The value in the user's language, such as `Name[ne_NP]` or `Name[ne]`.
fn localized<'a>(keys: &HashMap<&str, &'a str>, key: &str) -> Option<&'a str> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let full = locale.split(['.', '@']).next().unwrap_or("");
    let language = full.split('_').next().unwrap_or("");
    [full, language]
        .iter()
        .filter(|l| !l.is_empty())
        .find_map(|l| keys.get(format!("{key}[{l}]").as_str()))
        .or_else(|| keys.get(key))
        .copied()
}

/// Splits an `Exec` line into the program and its arguments, leaving out the
/// placeholders for files, which a launcher has none of.
pub fn command_of(exec: &str, name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => {
                word.extend(chars.next());
                started = true;
            }
            '%' => match chars.next() {
                Some('%') => {
                    word.push('%');
                    started = true;
                }
                Some('c') => {
                    word.push_str(name);
                    started = true;
                }
                _ => {}
            },
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

pub fn in_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).exists();
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(program).is_file()))
}

fn listed_in(list: Option<&&str>, desktops: &[String]) -> bool {
    list.is_some_and(|list| {
        list.split(';')
            .any(|d| desktops.iter().any(|own| own.eq_ignore_ascii_case(d)))
    })
}

/// An entry for the list, and the name of its icon.
fn parse(id: String, path: &Path, text: &str, desktops: &[String]) -> Option<(AppEntry, String)> {
    let keys = desktop_entry(text);
    let flag = |key: &str| keys.get(key) == Some(&"true");
    if keys.get("Type") != Some(&"Application") || flag("NoDisplay") || flag("Hidden") {
        return None;
    }
    if keys.contains_key("OnlyShowIn") && !listed_in(keys.get("OnlyShowIn"), desktops) {
        return None;
    }
    if listed_in(keys.get("NotShowIn"), desktops)
        || keys.get("TryExec").is_some_and(|p| !in_path(p))
    {
        return None;
    }
    let name = localized(&keys, "Name")?.to_string();
    let command = command_of(keys.get("Exec")?, &name);
    let program = command.first()?;
    let detail = localized(&keys, "GenericName")
        .or_else(|| localized(&keys, "Comment"))
        .unwrap_or("")
        .to_string();

    let mut keywords: Vec<String> = keys
        .get("Keywords")
        .into_iter()
        .flat_map(|list| list.split(';'))
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    let binary = program.rsplit('/').next().unwrap_or(program).to_lowercase();
    // Launchers of many apps would otherwise all answer to their own name.
    if !["env", "sh", "bash", "flatpak", "snap", "python3"].contains(&binary.as_str()) {
        keywords.push(binary);
    }
    if let Some(generic) = keys.get("GenericName") {
        keywords.push(generic.to_lowercase());
    }

    let icon = keys.get("Icon").map_or(String::new(), |s| s.to_string());
    let entry = AppEntry {
        id,
        name,
        detail,
        keywords,
        path: Some(path.to_string_lossy().into_owned()),
        icon: None,
    };
    Some((entry, icon))
}

fn desktop_files(dir: &Path, prefix: &str, depth: u32, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if depth < 2 {
                desktop_files(&path, &format!("{prefix}{name}-"), depth + 1, out);
            }
        } else if name.ends_with(".desktop") {
            out.push((format!("{prefix}{name}"), path));
        }
    }
}

/// The icon theme the desktop is set to.
fn theme_name() -> Option<String> {
    let config = xdg_dir("XDG_CONFIG_HOME", ".config");
    let read = |file: &str, key: &str| {
        let text = std::fs::read_to_string(config.join(file)).ok()?;
        text.lines().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    read("gtk-3.0/settings.ini", "gtk-icon-theme-name").or_else(|| read("kdeglobals", "Theme"))
}

pub struct Icons {
    /// Folders of app icons, best first.
    folders: Vec<PathBuf>,
    cache: HashMap<(PathBuf, u32), Arc<Image>>,
    /// The sizes asked for last, newest first.
    recent: [u32; 2],
}

impl Icons {
    pub fn new() -> Self {
        let mut themes: Vec<String> = theme_name().into_iter().collect();
        themes.extend(["hicolor", "Adwaita", "breeze"].map(String::from));
        let mut roots = vec![home().join(".icons")];
        roots.extend(data_dirs().iter().map(|d| d.join("icons")));
        let mut folders = Vec::new();
        for theme in &themes {
            for root in &roots {
                let base = root.join(theme);
                // Larger sizes scale down well; SVG scales to any size.
                for size in [
                    "48x48", "64x64", "scalable", "96x96", "128x128", "256x256", "32x32",
                ] {
                    folders.push(base.join(size).join("apps"));
                }
                for size in ["48", "64", "scalable"] {
                    folders.push(base.join("apps").join(size));
                }
            }
        }
        folders.extend(data_dirs().iter().map(|d| d.join("pixmaps")));
        folders.retain(|f| f.is_dir());
        Self {
            folders,
            cache: HashMap::new(),
            recent: [0; 2],
        }
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        if name.starts_with('/') {
            return Path::new(name).is_file().then(|| PathBuf::from(name));
        }
        self.folders.iter().find_map(|folder| {
            ["png", "svg"]
                .iter()
                .map(|extension| folder.join(format!("{name}.{extension}")))
                .find(|path| path.is_file())
        })
    }

    /// Drops the pictures of sizes no longer drawn, or each size tried would
    /// add a set. The last two are kept.
    fn keep(&mut self, size: u32) {
        if self.recent[0] != size {
            self.recent = [size, self.recent[0]];
            let recent = self.recent;
            self.cache.retain(|(_, of), _| recent.contains(of));
        }
    }

    pub fn load(&mut self, name: &str, size: u32) -> Option<Arc<Image>> {
        let path = self.find(name)?;
        if let Some(image) = self.cache.get(&(path.clone(), size)) {
            return Some(image.clone());
        }
        let image = Arc::new(render(&path, size)?);
        self.cache.insert((path, size), image.clone());
        Some(image)
    }
}

/// The picture in `path`, scaled to fit a `size` square.
fn render(path: &Path, size: u32) -> Option<Image> {
    // A damaged or enormous file must not use up memory.
    if std::fs::metadata(path).ok()?.len() > 4 << 20 {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let mut target = tiny_skia::Pixmap::new(size, size)?;
    if path.extension().is_some_and(|e| e == "png") {
        let source = tiny_skia::Pixmap::decode_png(&data).ok()?;
        if source.width().max(source.height()) > size {
            let large = Image::new(source.width(), source.height(), source.take());
            return Some(large.shrunk(size));
        }
        let scale = size as f32 / source.width().max(source.height()) as f32;
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..Default::default()
        };
        let transform = tiny_skia::Transform::from_scale(scale, scale);
        target.draw_pixmap(0, 0, source.as_ref(), &paint, transform, None);
    } else {
        let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).ok()?;
        let scale = size as f32 / tree.size().width().max(tree.size().height());
        let transform = tiny_skia::Transform::from_scale(scale, scale);
        resvg::render(&tree, transform, &mut target.as_mut());
    }
    Some(Image::new(size, size, target.take()))
}

/// Every application the menus would show, sorted by name.
pub fn scan(icons: &mut Icons, icon_size: u32) -> Vec<AppEntry> {
    icons.keep(icon_size);
    let desktops: Vec<String> = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(String::from)
        .collect();
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in data_dirs() {
        let mut files = Vec::new();
        desktop_files(&dir.join("applications"), "", 0, &mut files);
        for (id, path) in files {
            // The first folder with an id wins, even to hide the app.
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some((mut app, icon)) = parse(id, &path, &text, &desktops)
                && app.id != "sanly.desktop"
            {
                app.icon = icons.load(&icon, icon_size);
                apps.push(app);
            }
        }
    }
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_two_icon_sizes_are_kept() {
        let mut icons = Icons {
            folders: Vec::new(),
            cache: HashMap::new(),
            recent: [0; 2],
        };
        for size in [35, 38, 38, 40] {
            icons.keep(size);
            let blank = Arc::new(Image::new(1, 1, vec![0; 4]));
            icons.cache.insert((PathBuf::from("a.png"), size), blank);
        }
        let mut sizes: Vec<u32> = icons.cache.keys().map(|(_, size)| *size).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, [38, 40]);
    }

    #[test]
    fn reads_exec_lines() {
        assert_eq!(command_of("firefox %u", "Firefox"), ["firefox"]);
        assert_eq!(
            command_of("\"/opt/My App/run\" --title=%c %% %F", "My App"),
            ["/opt/My App/run", "--title=My App", "%"]
        );
        assert_eq!(
            command_of("sh -c \"echo \\\"hi\\\"\"", ""),
            ["sh", "-c", "echo \"hi\""]
        );
    }

    #[test]
    fn reads_desktop_entries() {
        let text = "[Desktop Entry]\nType=Application\nName=Editor\nGenericName=Text Editor\n\
                    Exec=/usr/bin/edit %F\nKeywords=write;notes;\n[Desktop Action new]\nName=New\n";
        let (app, _) = parse("edit.desktop".into(), Path::new("/x"), text, &[]).unwrap();
        assert_eq!(app.name, "Editor");
        assert_eq!(app.detail, "Text Editor");
        assert_eq!(app.keywords, ["write", "notes", "edit", "text editor"]);
        let hidden = format!("[Desktop Entry]\nNoDisplay=true\n{}", &text[16..]);
        assert!(parse("e".into(), Path::new("/x"), &hidden, &[]).is_none());
        let only = text.replace("Name=Editor", "Name=Editor\nOnlyShowIn=KDE;");
        assert!(parse("e".into(), Path::new("/x"), &only, &["GNOME".into()]).is_none());
        assert!(parse("e".into(), Path::new("/x"), &only, &["KDE".into()]).is_some());
    }
}
