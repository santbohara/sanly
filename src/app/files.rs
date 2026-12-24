//! Files and folders found by typing their path, such as `~/Documents/re`.

use std::fs::DirEntry;
use std::path::{MAIN_SEPARATOR, Path, PathBuf, is_separator};

use super::model::{Action, Glyph, Host, Item};

/// The section these rows are listed under.
pub const SECTION: &str = "Files";
/// A folder with more in it than this is read only in part.
const MAX_READ: usize = 10_000;
const MAX_ROWS: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    /// Listed only once its name has been begun.
    pub hidden: bool,
}

/// A folder already read, kept while a name in it is typed.
pub struct Folder {
    path: PathBuf,
    entries: Vec<Entry>,
}

#[cfg(windows)]
fn is_hidden(entry: &DirEntry, _: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 2;
    entry
        .metadata()
        .is_ok_and(|m| m.file_attributes() & HIDDEN != 0)
}

#[cfg(not(windows))]
fn is_hidden(_: &DirEntry, name: &str) -> bool {
    name.starts_with('.')
}

/// What is in `folder`: folders first, then files, each by name.
pub fn read(folder: &Path) -> Option<Vec<Entry>> {
    let mut found: Vec<Entry> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .take(MAX_READ)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let kind = entry.file_type().ok()?;
            Some(Entry {
                // A link counts as what it leads to.
                folder: kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()),
                hidden: is_hidden(&entry, &name),
                name,
            })
        })
        .collect();
    found.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase()));
    Some(found)
}

/// Whether `query` begins like a full path. Network paths of Windows do not
/// count: merely looking at one would sign in to the computer it names.
pub fn is_path(query: &str) -> bool {
    let mut chars = query.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some('~'), None, _) => true,
        (Some('~'), Some(c), _) => is_separator(c),
        (Some('/'), ..) => !cfg!(windows),
        (Some(drive), Some(':'), Some(c)) => {
            cfg!(windows) && drive.is_ascii_alphabetic() && is_separator(c)
        }
        _ => false,
    }
}

/// The folder that `typed` names, with `~` spelled out.
fn full_path(typed: &str, host: &dyn Host) -> Option<PathBuf> {
    let Some(inside) = typed.strip_prefix('~') else {
        return Some(typed.into());
    };
    let home = host.home()?;
    let inside = inside.trim_start_matches(is_separator);
    Some(if inside.is_empty() {
        home
    } else {
        home.join(inside)
    })
}

/// How well `name` matches, lower being better, and the characters that do.
fn matches(entry: &Entry, wanted: &str) -> Option<(u8, Vec<usize>)> {
    let name = entry.name.to_lowercase();
    let at = name.find(wanted)?;
    if entry.hidden && (at > 0 || wanted.is_empty()) {
        return None;
    }
    let rank = match at {
        0 if name.len() == wanted.len() => 0,
        0 => 1,
        _ => 2,
    };
    let first = name[..at].chars().count();
    Some((rank, (first..first + wanted.chars().count()).collect()))
}

fn row(title: String, path: &Path, folder: bool) -> Item {
    let icon = if folder { Glyph::Folder } else { Glyph::File };
    let action = Action::Open(path.to_string_lossy().into_owned());
    Item::new(SECTION, icon, title, "", action).with_actions()
}

/// The files and folders `query` leads to; none if it is not a path to any.
/// `read` holds the folder read last.
pub fn rows(query: &str, host: &dyn Host, read: &mut Option<Folder>) -> Vec<Item> {
    if !is_path(query) {
        *read = None;
        return Vec::new();
    }
    let home = format!("~{MAIN_SEPARATOR}");
    let query = if query == "~" { &home } else { query };
    let Some(at) = query.rfind(is_separator) else {
        return Vec::new();
    };
    // The folder as typed, and the name begun in it.
    let (typed, wanted) = query.split_at(at + 1);
    let separator = &typed[at..];
    let Some(path) = full_path(typed, host) else {
        return Vec::new();
    };
    if read.as_ref().is_none_or(|folder| folder.path != path) {
        *read = host.list(&path).map(|entries| Folder { path, entries });
    }
    let Some(Folder { path, entries }) = read else {
        return Vec::new();
    };

    let wanted = wanted.to_lowercase();
    let mut found: Vec<(u8, Vec<usize>, &Entry)> = entries
        .iter()
        .filter_map(|entry| {
            let (rank, matched) = matches(entry, &wanted)?;
            Some((rank, matched, entry))
        })
        .collect();
    found.sort_by_key(|(rank, ..)| *rank);

    let itself = wanted
        .is_empty()
        .then(|| row(typed.to_string(), path, true));
    let inside = found.into_iter().take(MAX_ROWS).map(|(_, matched, entry)| {
        let mut item = row(entry.name.clone(), &path.join(&entry.name), entry.folder);
        item.matched = matched;
        if entry.folder {
            item.browse = Some(format!("{typed}{}{separator}", entry.name));
        }
        item
    });
    itself.into_iter().chain(inside).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{FakeHost, temp_dir};

    fn titles(query: &str) -> Vec<String> {
        rows(query, &FakeHost, &mut None)
            .into_iter()
            .map(|i| i.title)
            .collect()
    }

    #[test]
    fn lists_what_a_path_leads_to() {
        assert_eq!(
            titles("~/"),
            ["~/", "Documents", "Downloads", "my notes.txt", "notes.txt"]
        );
        assert_eq!(titles("~").len(), 5);
        assert_eq!(titles("~/do"), ["Documents", "Downloads"]);
        // A name that starts with it comes before one that contains it.
        assert_eq!(titles("~/NOTES"), ["notes.txt", "my notes.txt"]);
        // Hidden ones wait until their name is begun.
        assert_eq!(titles("~/.c"), [".config"]);
        assert!(titles("~/config").is_empty());
        assert!(titles("~/nowhere/").is_empty());
        assert!(titles("notes").is_empty());
    }

    #[test]
    fn a_folder_can_be_looked_into() {
        let found = rows("~/doc", &FakeHost, &mut None);
        assert_eq!(found[0].browse.as_deref(), Some("~/Documents/"));
        assert_eq!(found[0].matched, [0, 1, 2]);
        let found = rows("~", &FakeHost, &mut None);
        let documents = format!("~{MAIN_SEPARATOR}Documents{MAIN_SEPARATOR}");
        assert_eq!(found[1].browse, Some(documents));
        let file = rows("~/notes", &FakeHost, &mut None).remove(0);
        assert_eq!(file.browse, None);
        let Action::Open(path) = file.action else {
            panic!("a file is opened");
        };
        assert_eq!(Path::new(&path), Path::new("/home/me").join("notes.txt"));
    }

    #[test]
    fn only_full_local_paths_count() {
        for query in [
            "",
            "a/b",
            "~x",
            "\\\\server\\share\\",
            "5/2",
            "example.com/",
        ] {
            assert!(!is_path(query), "{query}");
        }
        assert!(is_path("~/"));
        assert_eq!(is_path("/etc"), !cfg!(windows));
        assert_eq!(is_path("C:\\"), cfg!(windows));
    }

    #[test]
    fn folders_are_read_before_files() {
        let dir = temp_dir("files");
        std::fs::write(dir.join("a.txt"), "").unwrap();
        std::fs::create_dir(dir.join("z")).unwrap();
        let names = read(&dir).unwrap().into_iter().map(|e| e.name);
        assert_eq!(names.collect::<Vec<_>>(), ["z", "a.txt"]);
        assert_eq!(read(&dir.join("gone")), None);
    }
}
