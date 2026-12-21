//! Fuzzy matching of a query against a name.

/// A match of every word of a query.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub score: i32,
    /// Character indices of the name that matched, in order.
    pub indices: Vec<usize>,
}

fn lower(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Whether a word starts at `i`: after a separator, at a capital after a small
/// letter, or at the first digit of a number.
fn word_start(name: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let (prev, this) = (name[i - 1], name[i]);
    !prev.is_alphanumeric()
        || (prev.is_lowercase() && this.is_uppercase())
        || (!prev.is_numeric() && this.is_numeric())
}

fn match_word(word: &[char], name: &[char], folded: &[char]) -> Option<Match> {
    let n = word.len();
    if n == 0 || n > folded.len() {
        return None;
    }
    let run = |at: usize| (at..at + n).collect::<Vec<_>>();
    if folded.starts_with(word) {
        let score = if folded.len() == n { 1000 } else { 800 };
        return Some(Match {
            score,
            indices: run(0),
        });
    }
    let mut inside = None;
    for at in 1..=folded.len() - n {
        if folded[at..at + n] == *word {
            if word_start(name, at) {
                return Some(Match {
                    score: 700 - at.min(50) as i32,
                    indices: run(at),
                });
            }
            inside.get_or_insert(at);
        }
    }
    // The first letters of consecutive words, such as "vsc".
    let starts: Vec<usize> = (0..folded.len())
        .filter(|&i| name[i].is_alphanumeric() && word_start(name, i))
        .collect();
    if n > 1 && n <= starts.len() && starts.iter().zip(word).all(|(&i, &c)| folded[i] == c) {
        return Some(Match {
            score: 650,
            indices: starts[..n].to_vec(),
        });
    }
    if let Some(at) = inside {
        return Some(Match {
            score: 500 - at.min(50) as i32,
            indices: run(at),
        });
    }
    if n < 2 {
        return None;
    }
    // Letters in order, beginning at a word, preferring later word starts.
    let mut indices = Vec::with_capacity(n);
    let mut from = 0;
    for (k, &c) in word.iter().enumerate() {
        let next = (from..folded.len()).find(|&i| folded[i] == c)?;
        let remaining = n - k - 1;
        let at_start =
            (from..folded.len() - remaining).find(|&i| folded[i] == c && word_start(name, i));
        let pick = match at_start {
            // Staying adjacent beats jumping to a later word.
            Some(i) if next != from || k == 0 => {
                if is_subsequence(&word[k + 1..], &folded[i + 1..]) {
                    i
                } else {
                    next
                }
            }
            _ => next,
        };
        indices.push(pick);
        from = pick + 1;
    }
    if !word_start(name, indices[0]) {
        return None;
    }
    let adjacent = indices.windows(2).filter(|w| w[1] == w[0] + 1).count() as i32;
    let boundaries = indices.iter().filter(|&&i| word_start(name, i)).count() as i32;
    let spread = (indices[n - 1] - indices[0] + 1 - n) as i32;
    // Scattered letters that hit no words are noise.
    if spread > 3 * n as i32 && boundaries < 2 {
        return None;
    }
    Some(Match {
        score: (200 + 15 * adjacent + 20 * boundaries - 3 * spread).max(1),
        indices,
    })
}

fn is_subsequence(word: &[char], text: &[char]) -> bool {
    let mut text = text.iter();
    word.iter().all(|c| text.any(|t| t == c))
}

/// Matches every word of `query` against `name`. Shorter names score higher.
pub fn score(query: &str, name: &str) -> Option<Match> {
    let chars: Vec<char> = name.chars().collect();
    let folded: Vec<char> = chars.iter().map(|&c| lower(c)).collect();
    let whole: Vec<char> = query.trim().chars().map(lower).collect();
    if whole.is_empty() {
        return None;
    }
    let mut total = match match_word(&whole, &chars, &folded) {
        Some(found) if found.score >= 500 => found,
        _ => {
            let mut score = i32::MAX;
            let mut indices = Vec::new();
            for word in query.split_whitespace() {
                let word: Vec<char> = word.chars().map(lower).collect();
                let found = match_word(&word, &chars, &folded)?;
                score = score.min(found.score);
                indices.extend(found.indices);
            }
            indices.sort_unstable();
            indices.dedup();
            Match { score, indices }
        }
    };
    total.score -= (chars.len() / 4).min(40) as i32;
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(query: &str, name: &str) -> i32 {
        score(query, name).map_or(0, |m| m.score)
    }

    #[test]
    fn better_matches_score_higher() {
        assert!(s("code", "Code") > s("code", "Code Writer"));
        assert!(s("code", "Code Writer") > s("code", "Visual Studio Code"));
        assert!(s("code", "Visual Studio Code") > s("code", "Barcode Scanner"));
        assert!(s("vsc", "Visual Studio Code") > 0);
        assert!(s("fire", "Firefox") > s("fire", "Campfire"));
    }

    #[test]
    fn words_match_in_any_order() {
        assert!(s("code visual", "Visual Studio Code") > 0);
        assert!(s("visual xyz", "Visual Studio Code") == 0);
    }

    #[test]
    fn scattered_letters_do_not_match() {
        assert_eq!(s("oa", "Firefox Web Browser"), 0);
        assert_eq!(s("zz", "Terminal"), 0);
    }

    #[test]
    fn reports_what_matched() {
        assert_eq!(
            score("vsc", "Visual Studio Code").unwrap().indices,
            [0, 7, 14]
        );
        assert_eq!(score("term", "XTerm").unwrap().indices, [1, 2, 3, 4]);
        assert_eq!(score("ffx", "Firefox").unwrap().indices, [0, 4, 6]);
    }
}
