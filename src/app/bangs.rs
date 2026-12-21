//! Bangs search one site: `!yt cats` or `cats !yt`.

use super::devtools::url_encode;

/// `(trigger, site name, search URL, home URL)`
const BUILT_IN: &[(&str, &str, &str, &str)] = &[
    (
        "g",
        "Google",
        "https://www.google.com/search?q={query}",
        "https://www.google.com",
    ),
    (
        "ddg",
        "DuckDuckGo",
        "https://duckduckgo.com/?q={query}",
        "https://duckduckgo.com",
    ),
    (
        "b",
        "Bing",
        "https://www.bing.com/search?q={query}",
        "https://www.bing.com",
    ),
    (
        "yt",
        "YouTube",
        "https://www.youtube.com/results?search_query={query}",
        "https://www.youtube.com",
    ),
    (
        "gh",
        "GitHub",
        "https://github.com/search?q={query}",
        "https://github.com",
    ),
    (
        "w",
        "Wikipedia",
        "https://en.wikipedia.org/w/index.php?search={query}",
        "https://en.wikipedia.org",
    ),
    (
        "so",
        "Stack Overflow",
        "https://stackoverflow.com/search?q={query}",
        "https://stackoverflow.com",
    ),
    (
        "r",
        "Reddit",
        "https://www.reddit.com/search/?q={query}",
        "https://www.reddit.com",
    ),
    ("x", "X", "https://x.com/search?q={query}", "https://x.com"),
    (
        "maps",
        "Google Maps",
        "https://www.google.com/maps/search/{query}",
        "https://www.google.com/maps",
    ),
    (
        "img",
        "Google Images",
        "https://www.google.com/search?tbm=isch&q={query}",
        "https://images.google.com",
    ),
    (
        "tr",
        "Google Translate",
        "https://translate.google.com/?sl=auto&text={query}",
        "https://translate.google.com",
    ),
    (
        "a",
        "Amazon",
        "https://www.amazon.com/s?k={query}",
        "https://www.amazon.com",
    ),
    (
        "npm",
        "npm",
        "https://www.npmjs.com/search?q={query}",
        "https://www.npmjs.com",
    ),
    (
        "crates",
        "crates.io",
        "https://crates.io/search?q={query}",
        "https://crates.io",
    ),
    (
        "rs",
        "Docs.rs",
        "https://docs.rs/releases/search?query={query}",
        "https://docs.rs",
    ),
    (
        "mdn",
        "MDN",
        "https://developer.mozilla.org/search?q={query}",
        "https://developer.mozilla.org",
    ),
    (
        "py",
        "PyPI",
        "https://pypi.org/search/?q={query}",
        "https://pypi.org",
    ),
    (
        "nu",
        "NuGet",
        "https://www.nuget.org/packages?q={query}",
        "https://www.nuget.org",
    ),
    (
        "hn",
        "Hacker News",
        "https://hn.algolia.com/?q={query}",
        "https://news.ycombinator.com",
    ),
];

pub struct Found {
    pub trigger: String,
    pub name: String,
    /// The words searched for; empty opens the site.
    pub query: String,
    pub url: String,
}

fn lookup(trigger: &str, custom: &[(String, String)]) -> Option<(String, String, String)> {
    if let Some((_, url)) = custom.iter().find(|(t, _)| t == trigger) {
        let after_scheme = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
        let host = after_scheme
            .split(['/', '?'])
            .next()
            .unwrap_or(after_scheme);
        let scheme = url.split_once("://").map_or("https", |(s, _)| s);
        return Some((host.to_string(), url.clone(), format!("{scheme}://{host}")));
    }
    BUILT_IN
        .iter()
        .find(|b| b.0 == trigger)
        .map(|&(_, name, url, home)| (name.to_string(), url.to_string(), home.to_string()))
}

/// The bang anywhere in `query`, if it names a known site.
pub fn find(query: &str, custom: &[(String, String)]) -> Option<Found> {
    let words: Vec<&str> = query.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let Some(trigger) = word.strip_prefix('!') else {
            continue;
        };
        let trigger = trigger.to_lowercase();
        let Some((name, search, home)) = lookup(&trigger, custom) else {
            continue;
        };
        let rest: Vec<&str> = words
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(_, w)| *w)
            .collect();
        let text = rest.join(" ");
        let url = if text.is_empty() {
            home
        } else {
            search.replace("{query}", &url_encode(&text))
        };
        return Some(Found {
            trigger,
            name,
            query: text,
            url,
        });
    }
    None
}

/// Triggers and names that start with `prefix`.
pub fn suggest(prefix: &str, custom: &[(String, String)]) -> Vec<(String, String)> {
    let prefix = prefix.to_lowercase();
    let custom_names = custom
        .iter()
        .filter_map(|(t, _)| Some((t.clone(), lookup(t, custom)?.0)));
    let built_in = BUILT_IN
        .iter()
        .filter(|b| !custom.iter().any(|(t, _)| t == b.0))
        .map(|b| (b.0.to_string(), b.1.to_string()));
    custom_names
        .chain(built_in)
        .filter(|(t, name)| t.starts_with(&prefix) || name.to_lowercase().starts_with(&prefix))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_bangs_anywhere() {
        let found = find("cats and dogs !yt", &[]).unwrap();
        assert_eq!(found.name, "YouTube");
        assert_eq!(
            found.url,
            "https://www.youtube.com/results?search_query=cats%20and%20dogs"
        );
        assert_eq!(find("!gh", &[]).unwrap().url, "https://github.com");
        assert!(find("!nope cats", &[]).is_none());
        assert!(find("wow!", &[]).is_none());
    }

    #[test]
    fn custom_bangs_win() {
        let custom = [(
            "g".to_string(),
            "https://example.org/s?q={query}".to_string(),
        )];
        assert_eq!(
            find("!g a", &custom).unwrap().url,
            "https://example.org/s?q=a"
        );
        assert_eq!(find("!g", &custom).unwrap().url, "https://example.org");
        assert_eq!(
            suggest("g", &custom)
                .iter()
                .filter(|(t, _)| t == "g")
                .count(),
            1
        );
    }
}
