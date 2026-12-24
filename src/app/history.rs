//! What was opened and when, so the apps you use rank higher.

use std::collections::HashMap;
use std::path::PathBuf;

use super::config::write_atomic;

#[derive(Default)]
pub struct History {
    /// id → (times opened, last time in Unix seconds)
    entries: HashMap<String, (u32, u64)>,
    path: Option<PathBuf>,
}

impl History {
    pub fn load(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let entries = text
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let count = parts.next()?.parse().ok()?;
                let last = parts.next()?.parse().ok()?;
                Some((parts.next()?.to_string(), (count, last)))
            })
            .collect();
        Self {
            entries,
            path: Some(path),
        }
    }

    pub fn record(&mut self, id: &str, now: u64) {
        let entry = self.entries.entry(id.to_string()).or_default();
        entry.0 = entry.0.saturating_add(1);
        entry.1 = now;
        self.save();
    }

    pub fn forget(&mut self, id: &str) {
        self.entries.remove(id);
        self.save();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    /// How many apps are remembered.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    /// Points added to a match, for how often and how lately `id` was opened.
    pub fn boost(&self, id: &str, now: u64) -> i32 {
        let Some(&(count, last)) = self.entries.get(id) else {
            return 0;
        };
        let recency = match now.saturating_sub(last) {
            0..3600 => 60,
            3600..86_400 => 40,
            86_400..604_800 => 20,
            _ => 5,
        };
        recency + 6 * count.min(20) as i32
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let text: String = self
            .entries
            .iter()
            .filter(|(id, _)| !id.contains('\n'))
            .map(|(id, (count, last))| format!("{count}\t{last}\t{id}\n"))
            .collect();
        write_atomic(path, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_and_frequent_use_ranks_higher() {
        let mut history = History::default();
        history.record("often", 1_000_000);
        history.record("often", 1_000_000);
        history.record("once", 1_000_000);
        history.record("old", 0);
        let now = 1_000_100;
        assert!(history.boost("often", now) > history.boost("once", now));
        assert!(history.boost("once", now) > history.boost("old", now));
        assert_eq!(history.boost("never", now), 0);
    }
}
