//! Turns a query into the rows of the list.

use std::collections::VecDeque;

use super::bangs;
use super::calc;
use super::config::Config;
use super::dates;
use super::devtools;
use super::files;
use super::history::History;
use super::matcher;
use super::model::{Action, AppEntry, Date, Glyph, Host, Icon, Item, Media, Power, Process};
use super::units;

const MAX_APPS: usize = 30;
const MAX_PROCESSES: usize = 40;
const DEFAULT_PASSWORD: usize = 20;

pub struct Context<'a> {
    pub apps: &'a [AppEntry],
    pub history: &'a History,
    pub config: &'a Config,
    pub clips: &'a VecDeque<String>,
    pub host: &'a dyn Host,
    /// Filled on the first `kill` query and reused while it is typed.
    pub processes: &'a mut Option<Vec<Process>>,
    /// The folder read last, while a path is typed.
    pub folder: &'a mut Option<files::Folder>,
}

pub fn app_item(app: &AppEntry, matched: Vec<usize>, section: &'static str) -> Item {
    let mut item = Item::new(
        section,
        Glyph::Open,
        app.name.clone(),
        app.detail.clone(),
        Action::Launch {
            id: app.id.clone(),
            admin: false,
        },
    )
    .with_actions();
    item.matched = matched;
    item.icon = match &app.icon {
        Some(image) => Icon::Image(image.clone()),
        None => Icon::Letter(
            app.name
                .chars()
                .next()
                .map_or('?', |c| c.to_uppercase().next().unwrap_or(c)),
        ),
    };
    item
}

/// One line of clipboard text, for a row.
fn preview(text: &str) -> String {
    let mut out: String = text
        .split_whitespace()
        .flat_map(|word| word.chars().chain([' ']))
        .take(120)
        .collect();
    out.truncate(out.trim_end().len());
    out
}

fn clipboard_rows(filter: &str, context: &Context) -> Vec<Item> {
    if !context.config.clipboard_history {
        return vec![
            Item::new(
                "Clipboard",
                Glyph::Clipboard,
                "Clipboard history is off",
                "Press Enter to turn it on. Entries are kept in memory only.",
                Action::EnableClipboard,
            )
            .verb("Turn on"),
        ];
    }
    let filter = filter.to_lowercase();
    let mut rows: Vec<Item> = context
        .clips
        .iter()
        .filter(|clip| clip.to_lowercase().contains(&filter))
        .map(|clip| {
            let lines = clip.lines().count();
            let size = if lines > 1 {
                format!("{lines} lines")
            } else {
                format!("{} characters", clip.chars().count())
            };
            Item::new(
                "Clipboard",
                Glyph::Clipboard,
                preview(clip),
                size,
                Action::Copy(clip.clone()),
            )
            .verb("Copy")
            .with_actions()
        })
        .collect();
    if rows.is_empty() {
        let text = if context.clips.is_empty() {
            "Nothing copied yet"
        } else {
            "No entry matches"
        };
        rows.push(Item::new("Clipboard", Glyph::Clipboard, text, "", Action::None).verb(""));
    }
    rows
}

fn memory(bytes: u64) -> String {
    match bytes {
        0 => String::new(),
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b => format!("{} MB", (b >> 20).max(1)),
    }
}

/// The programs running now, the largest first.
pub fn running(host: &dyn Host) -> Vec<Process> {
    let mut all = host.processes();
    all.sort_by_key(|p| std::cmp::Reverse(p.memory));
    all
}

fn process_rows(filter: &str, context: &mut Context) -> Vec<Item> {
    let host = context.host;
    let all = context.processes.get_or_insert_with(|| running(host));
    let filter = filter.to_lowercase();
    let mut rows: Vec<Item> = all
        .iter()
        .filter(|p| p.name.to_lowercase().contains(&filter) || p.pid.to_string() == filter)
        .take(MAX_PROCESSES)
        .map(|p| {
            let used = memory(p.memory);
            let subtitle = if used.is_empty() {
                format!("Process {}", p.pid)
            } else {
                format!("Process {} · {used}", p.pid)
            };
            Item::new(
                "Processes",
                Glyph::Process,
                p.name.clone(),
                subtitle,
                Action::Kill(p.pid),
            )
            .verb("End")
            .confirmed()
        })
        .collect();
    if rows.is_empty() {
        rows.push(
            Item::new(
                "Processes",
                Glyph::Process,
                "No matching process",
                "",
                Action::None,
            )
            .verb(""),
        );
    }
    rows
}

/// `uuid`, `pw 24`, `base64 text` and the like.
fn tool_row(query: &str, host: &dyn Host) -> Option<Item> {
    let (command, rest) = query.split_once(' ').unwrap_or((query, ""));
    let rest = rest.trim();
    let row = |value: String, what: &str| Item::answer("Tools", Glyph::Tool, value, what);
    match command.to_lowercase().as_str() {
        "uuid" if rest.is_empty() => {
            let mut bytes = [0; 16];
            host.random(&mut bytes);
            Some(row(devtools::uuid(bytes), "Random UUID"))
        }
        "pw" | "password" => {
            let length = if rest.is_empty() {
                DEFAULT_PASSWORD
            } else {
                rest.parse().ok().filter(|n| (4..=128).contains(n))?
            };
            let password = devtools::password(length, |out| host.random(out))?;
            let what = format!("Random password, {length} characters");
            let mut item = row(password.clone(), &what);
            item.action = Action::CopySecret(password);
            Some(item)
        }
        "base64" if !rest.is_empty() => {
            Some(row(devtools::base64_encode(rest.as_bytes()), "Base64"))
        }
        "unbase64" | "b64d" if !rest.is_empty() => {
            Some(row(devtools::base64_decode(rest)?, "Decoded base64"))
        }
        "urlencode" if !rest.is_empty() => Some(row(devtools::url_encode(rest), "URL encoded")),
        "urldecode" if !rest.is_empty() => Some(row(devtools::url_decode(rest)?, "URL decoded")),
        "epoch" => {
            if rest.is_empty() {
                return Some(row(host.unix_time().to_string(), "Unix time now"));
            }
            let seconds: i64 = rest
                .parse()
                .ok()
                .filter(|s| (0..=253_402_300_799).contains(s))?;
            let date = dates::from_days(seconds.div_euclid(86_400));
            let time = seconds.rem_euclid(86_400);
            let text = format!(
                "{} {:02}:{:02}:{:02} UTC",
                dates::iso(date),
                time / 3600,
                time / 60 % 60,
                time % 60
            );
            Some(row(text, "Date and time"))
        }
        _ => None,
    }
}

fn date_row(bs: Date, ad: Date, to_bs: bool) -> Item {
    let (value, subtitle) = if to_bs {
        (dates::iso(bs), format!("{} BS", dates::long_bs(bs, ad)))
    } else {
        (dates::iso(ad), format!("{} AD", dates::long_ad(ad)))
    };
    Item::answer("Date", Glyph::Calendar, value, subtitle)
}

/// `bs`, `bs 2026-12-21`, `ad 2083-09-06`, `date` and `today`.
fn date_rows(query: &str, host: &dyn Host) -> Vec<Item> {
    let query = query.to_lowercase();
    let (command, rest) = query.split_once(' ').unwrap_or((&query, ""));
    let rest = rest.trim();
    match command {
        "bs" | "ad" | "date" | "today" => {}
        _ => return Vec::new(),
    }
    let given = if rest.is_empty() || rest == "today" {
        None
    } else {
        match dates::parse(rest) {
            Some(date) => Some(date),
            None => return Vec::new(),
        }
    };
    let mut rows = Vec::new();
    match (command, given) {
        (_, None) => {
            let today = host.today();
            if let Some(bs) = dates::ad_to_bs(today) {
                rows.push(date_row(bs, today, true));
            }
            rows.push(date_row(today, today, false));
        }
        ("ad", Some(bs)) => {
            if let Some(ad) = dates::bs_to_ad(bs) {
                rows.push(date_row(bs, ad, false));
            }
        }
        ("bs", Some(ad)) if dates::is_real(ad) => {
            if let Some(bs) = dates::ad_to_bs(ad) {
                rows.push(date_row(bs, ad, true));
            }
        }
        _ => {}
    }
    rows
}

/// A web address typed without a search, such as `example.com/page`.
pub fn as_url(query: &str) -> Option<String> {
    if query.contains(char::is_whitespace) {
        return None;
    }
    if query.starts_with("http://") || query.starts_with("https://") {
        return (query.len() > 8).then(|| query.to_string());
    }
    let host = query.split(['/', '?', '#']).next()?;
    let host = host.split_once(':').map_or(host, |(name, port)| {
        if port.parse::<u16>().is_ok() {
            name
        } else {
            ""
        }
    });
    if host == "localhost" {
        return Some(format!("http://{query}"));
    }
    let (name, ending) = host.rsplit_once('.')?;
    let common = [
        "com", "org", "net", "io", "dev", "app", "np", "in", "uk", "de", "ai", "co", "edu", "gov",
        "info", "me",
    ];
    let valid = !name.is_empty()
        && common.contains(&ending)
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    valid.then(|| format!("https://{query}"))
}

/// `(title, subtitle, other words, icon, action, verb)`
type Builtin = (
    &'static str,
    &'static str,
    &'static [&'static str],
    Glyph,
    Action,
    &'static str,
);

fn commands() -> Vec<Builtin> {
    let power = Action::Power;
    let media = Action::Media;
    vec![
        (
            "Play or pause",
            "Whatever is playing",
            &["pause", "media", "music"],
            Glyph::Play,
            media(Media::PlayPause),
            "Run",
        ),
        (
            "Next track",
            "Skip to the next one",
            &["skip"],
            Glyph::Next,
            media(Media::Next),
            "Run",
        ),
        (
            "Previous track",
            "Go back to the one before",
            &[],
            Glyph::Previous,
            media(Media::Previous),
            "Run",
        ),
        (
            "Mute sound",
            "Turn the sound off, or on again",
            &["unmute", "volume", "silence"],
            Glyph::Mute,
            media(Media::Mute),
            "Run",
        ),
        (
            "Lock",
            "Lock this computer",
            &["lock screen"],
            Glyph::Lock,
            power(Power::Lock),
            "Run",
        ),
        (
            "Sleep",
            "Suspend this computer",
            &["suspend"],
            Glyph::Sleep,
            power(Power::Sleep),
            "Run",
        ),
        (
            "Sign out",
            "End your session",
            &["logout", "log out", "log off"],
            Glyph::SignOut,
            power(Power::SignOut),
            "Run",
        ),
        (
            "Restart",
            "Restart this computer",
            &["reboot"],
            Glyph::Restart,
            power(Power::Restart),
            "Run",
        ),
        (
            "Shut down",
            "Turn off this computer",
            &["shutdown", "power off", "poweroff"],
            Glyph::Power,
            power(Power::ShutDown),
            "Run",
        ),
        (
            "Sanly settings",
            "Position, margin, corners, theme and shortcut",
            &["settings", "preferences", "config", "font"],
            Glyph::Gear,
            Action::EnterSettings,
            "Open",
        ),
        (
            "Sanly setup",
            "Run the first-time setup again",
            &["setup"],
            Glyph::Gear,
            Action::EnterSetup,
            "Open",
        ),
        (
            "Quit Sanly",
            "Stop the launcher",
            &["quit", "exit"],
            Glyph::Close,
            Action::Quit,
            "Run",
        ),
        (
            "Clipboard history",
            "Text you copied lately",
            &["clip", "paste history"],
            Glyph::Clipboard,
            Action::Complete("clip ".into()),
            "Open",
        ),
        (
            "End a process",
            "Stop a running program",
            &["kill", "task manager"],
            Glyph::Process,
            Action::Complete("kill ".into()),
            "Open",
        ),
    ]
}

fn command_rows(query: &str) -> Vec<Item> {
    let lower = query.to_lowercase();
    if lower.len() < 2 {
        return Vec::new();
    }
    let starts_a_word = |text: &str| {
        let text = text.to_lowercase();
        text.starts_with(&lower) || text.split(' ').any(|word| word.starts_with(&lower))
    };
    commands()
        .into_iter()
        .filter(|(title, _, words, ..)| {
            starts_a_word(title) || words.iter().any(|w| starts_a_word(w))
        })
        .map(|(title, subtitle, _, icon, action, verb)| {
            let destructive = matches!(
                action,
                Action::Power(Power::SignOut | Power::Restart | Power::ShutDown)
            );
            let mut item = Item::new("Commands", icon, title, subtitle, action).verb(verb);
            item.matched = matcher::score(&lower, title)
                .map(|m| m.indices)
                .unwrap_or_default();
            if destructive {
                item = item.confirmed();
            }
            item
        })
        .collect()
}

/// Matches this good are deliberate: a start of the name or of its words, or
/// a run of its letters. Below are letters merely found in order.
const DELIBERATE: i32 = 400;

fn app_rows(query: &str, context: &Context) -> Vec<Item> {
    let now = context.host.unix_time();
    let lower = query.to_lowercase();
    let mut deliberate = false;
    // Score, score without history, and what matched.
    let mut scored: Vec<(i32, i32, &AppEntry, Vec<usize>)> = context
        .apps
        .iter()
        .filter_map(|app| {
            let by_name = matcher::score(query, &app.name);
            let by_keyword = app
                .keywords
                .iter()
                .filter(|word| lower.len() > 1 && word.starts_with(&lower))
                .map(|word| if word.len() == lower.len() { 620 } else { 420 })
                .max();
            let (score, indices) = match (by_name, by_keyword) {
                (Some(m), Some(k)) if k > m.score => (k, Vec::new()),
                (Some(m), _) => (m.score, m.indices),
                (None, Some(k)) => (k, Vec::new()),
                (None, None) => return None,
            };
            deliberate |= score >= DELIBERATE;
            Some((
                score + context.history.boost(&app.id, now),
                score,
                app,
                indices,
            ))
        })
        .collect();
    // Loose matches only help when nothing better was found, or for an app
    // that has been opened before.
    if deliberate {
        scored.retain(|&(boosted, score, ..)| score >= DELIBERATE || boosted > score);
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.2.name.len().cmp(&b.2.name.len()))
            .then_with(|| a.2.name.cmp(&b.2.name))
    });
    scored
        .into_iter()
        .take(MAX_APPS)
        .map(|(_, _, app, indices)| app_item(app, indices, "Apps"))
        .collect()
}

fn recent_rows(context: &Context) -> Vec<Item> {
    let now = context.host.unix_time();
    let mut recent: Vec<(i32, &AppEntry)> = context
        .apps
        .iter()
        .map(|app| (context.history.boost(&app.id, now), app))
        .filter(|&(boost, _)| boost > 0)
        .collect();
    recent.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    recent
        .into_iter()
        .take(context.config.max_results as usize)
        .map(|(_, app)| app_item(app, Vec::new(), "Recent"))
        .collect()
}

fn run_row(command: &str) -> Item {
    let title = if command.is_empty() {
        "Type a command to run"
    } else {
        command
    };
    let mut item = Item::new(
        "Run",
        Glyph::Terminal,
        title,
        "Runs in a terminal",
        if command.is_empty() {
            Action::None
        } else {
            Action::Run {
                command: command.into(),
                admin: false,
            }
        },
    )
    .verb("Run");
    item.has_actions = !command.is_empty();
    item
}

fn web_row(query: &str, search_url: &str) -> Item {
    let url = search_url.replace("{query}", &devtools::url_encode(query));
    let host = search_url
        .split_once("://")
        .map_or(search_url, |(_, rest)| rest)
        .split('/')
        .next()
        .unwrap_or("");
    Item::new(
        "Web",
        Glyph::Search,
        format!("Search the web for “{query}”"),
        host.trim_start_matches("www."),
        Action::Open(url),
    )
    .verb("Search")
    .with_actions()
}

pub fn search(query: &str, context: &mut Context) -> Vec<Item> {
    let trimmed = query.trim_start();
    if !trimmed.to_lowercase().starts_with("kill ") {
        *context.processes = None;
    }
    if trimmed.trim().is_empty() {
        return if context.config.show_recent {
            recent_rows(context)
        } else {
            Vec::new()
        };
    }

    // Queries that own the whole list.
    let lower = trimmed.to_lowercase();
    if let Some(command) = trimmed.strip_prefix('>') {
        return vec![run_row(command.trim())];
    }
    if lower == "clip" || lower.starts_with("clip ") {
        return clipboard_rows(trimmed.get(5..).unwrap_or("").trim(), context);
    }
    if lower.starts_with("kill ") {
        return process_rows(trimmed.get(5..).unwrap_or("").trim(), context);
    }

    let files = files::rows(trimmed, context.host, context.folder);
    if !files.is_empty() {
        return files;
    }

    let query = trimmed.trim_end();
    let custom = &context.config.bangs;
    if let Some(found) = bangs::find(query, custom) {
        let title = if found.query.is_empty() {
            format!("Open {}", found.name)
        } else {
            format!("Search {} for “{}”", found.name, found.query)
        };
        let verb = if found.query.is_empty() {
            "Open"
        } else {
            "Search"
        };
        return vec![
            Item::new(
                "Web",
                Glyph::Globe,
                title,
                format!("!{}", found.trigger),
                Action::Open(found.url),
            )
            .verb(verb)
            .with_actions(),
        ];
    }

    let mut rows = Vec::new();
    rows.extend(tool_row(query, context.host));
    rows.extend(date_rows(query, context.host));
    if let Some(value) = units::convert(query) {
        rows.push(Item::answer("Convert", Glyph::Convert, value, query));
    } else if let Some(value) = calc::evaluate(query) {
        rows.push(Item::answer(
            "Calculator",
            Glyph::Calculator,
            calc::format(value),
            query,
        ));
    }
    if let Some(url) = as_url(query) {
        rows.push(
            Item::new(
                "Link",
                Glyph::Globe,
                url.clone(),
                "Open in your browser",
                Action::Open(url),
            )
            .with_actions(),
        );
    }

    // A command typed in full comes before apps that only resemble it.
    let (exact, partial): (Vec<Item>, Vec<Item>) = command_rows(query)
        .into_iter()
        .partition(|item| item.title.eq_ignore_ascii_case(query));
    rows.extend(exact);
    let apps = app_rows(query, context);
    rows.extend(apps);
    rows.extend(partial);

    if let Some(prefix) = query
        .strip_prefix('!')
        .filter(|p| !p.is_empty() && !p.contains(' '))
    {
        rows.extend(
            bangs::suggest(prefix, custom)
                .into_iter()
                .take(5)
                .map(|(trigger, name)| {
                    Item::new(
                        "Web",
                        Glyph::Globe,
                        format!("!{trigger}  {name}"),
                        "Keep typing to search it",
                        Action::Complete(format!("!{trigger} ")),
                    )
                    .verb("Use")
                }),
        );
    }
    rows.push(web_row(query, &context.config.search_url));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{FakeHost, apps};

    fn run(query: &str, config: &Config, clips: &[&str]) -> Vec<Item> {
        let apps = apps(&["Firefox", "Files", "Terminal", "Visual Studio Code"]);
        let clips = clips.iter().map(|s| s.to_string()).collect();
        search(
            query,
            &mut Context {
                apps: &apps,
                history: &History::default(),
                config,
                clips: &clips,
                host: &FakeHost,
                processes: &mut None,
                folder: &mut None,
            },
        )
    }

    fn titles(query: &str) -> Vec<String> {
        run(query, &Config::default(), &[])
            .into_iter()
            .map(|i| i.title)
            .collect()
    }

    #[test]
    fn finds_apps_then_offers_the_web() {
        assert_eq!(titles("fire"), ["Firefox", "Search the web for “fire”"]);
        assert_eq!(titles("vsc")[0], "Visual Studio Code");
        assert!(titles("").is_empty());
    }

    #[test]
    fn loose_matches_give_way_to_real_ones() {
        let apps = apps(&["Paint", "pgAdmin documentation"]);
        let found = |query: &str| -> Vec<String> {
            let mut context = Context {
                apps: &apps,
                history: &History::default(),
                config: &Config::default(),
                clips: &Default::default(),
                host: &FakeHost,
                processes: &mut None,
                folder: &mut None,
            };
            let items = search(query, &mut context);
            items
                .into_iter()
                .filter(|i| i.section == "Apps")
                .map(|i| i.title)
                .collect()
        };
        assert_eq!(found("paint"), ["Paint"]);
        assert_eq!(found("pgdmn"), ["pgAdmin documentation"]);
    }

    #[test]
    fn answers_come_first() {
        assert_eq!(titles("2+3")[0], "5");
        assert_eq!(titles("10 km to m")[0], "10000 m");
        assert_eq!(titles("bs 2026-04-14")[0], "2083-01-01");
        assert_eq!(titles("ad 2083-01-01")[0], "2026-04-14");
        assert_eq!(titles("bs")[0], "2083-09-06");
        assert_eq!(titles("base64 hi")[0], "aGk=");
        assert_eq!(titles("epoch 0")[0], "1970-01-01 00:00:00 UTC");
        assert_eq!(titles("example.com")[0], "https://example.com");
    }

    #[test]
    fn paths_own_the_list_while_they_lead_somewhere() {
        assert_eq!(titles("~/no"), ["notes.txt", "my notes.txt"]);
        assert_eq!(
            titles("~/nothing here"),
            ["Search the web for “~/nothing here”"]
        );
    }

    #[test]
    fn a_password_is_copied_as_a_secret() {
        let rows = run("pw 20", &Config::default(), &[]);
        assert_eq!(rows[0].action, Action::CopySecret(rows[0].title.clone()));
    }

    #[test]
    fn prefixes_own_the_list() {
        assert_eq!(titles("> ls -la"), ["ls -la"]);
        assert_eq!(titles("kill fire"), ["firefox"]);
        assert_eq!(titles("!yt cats"), ["Search YouTube for “cats”"]);
        assert_eq!(titles("clip"), ["Clipboard history is off"]);
        let config = Config {
            clipboard_history: true,
            ..Config::default()
        };
        let rows = run("clip two", &config, &["one", "two  words\nhere"]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "two words here");
        assert_eq!(rows[0].subtitle, "2 lines");
    }

    #[test]
    fn destructive_commands_ask_twice() {
        let rows = run("shutdown", &Config::default(), &[]);
        assert_eq!(rows[0].title, "Shut down");
        assert!(rows[0].confirm);
        let rows = run("lock", &Config::default(), &[]);
        assert!(!rows[0].confirm);
    }

    #[test]
    fn recognises_addresses() {
        assert_eq!(
            as_url("localhost:3000/a").as_deref(),
            Some("http://localhost:3000/a")
        );
        assert_eq!(as_url("github.com").as_deref(), Some("https://github.com"));
        for text in ["readme.txt", "a b.com", "1.5", "https://", ".com"] {
            assert_eq!(as_url(text), None, "{text}");
        }
    }
}
