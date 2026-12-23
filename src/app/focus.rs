//! Decides when the launcher closes because the keyboard went elsewhere.

use std::time::Duration;

/// Window managers may move the focus about while a window appears, so where
/// it is counts only after this long.
pub const SETTLE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Stay,
    /// Ask for the keyboard once more, and check again after `SETTLE`.
    Ask,
    Close,
}

/// Follows the focus through one appearance on screen.
#[derive(Default)]
pub struct Watch {
    /// The launcher has had the keyboard.
    had: bool,
    settled: bool,
    asked: bool,
}

impl Watch {
    /// The focus moved; `ours` says whether the launcher has it now.
    /// Windows needs only `check`: it reports every loss to a window that had it.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn moved(&mut self, ours: bool) -> Verdict {
        self.had |= ours;
        if !ours && self.had && self.settled {
            Verdict::Close
        } else {
            Verdict::Stay
        }
    }

    /// `SETTLE` has passed. A focus lost before now was not acted on, and
    /// nothing else will report it.
    pub fn check(&mut self, ours: bool) -> Verdict {
        self.settled = true;
        self.had |= ours;
        if ours {
            Verdict::Stay
        } else if self.had || self.asked {
            Verdict::Close
        } else {
            self.asked = true;
            Verdict::Ask
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_the_keyboard_closes() {
        let mut watch = Watch::default();
        assert_eq!(watch.moved(true), Verdict::Stay);
        assert_eq!(watch.check(true), Verdict::Stay);
        assert_eq!(watch.moved(false), Verdict::Close);
    }

    #[test]
    fn a_focus_lost_while_appearing_closes_once_settled() {
        let mut watch = Watch::default();
        watch.moved(true);
        assert_eq!(watch.moved(false), Verdict::Stay);
        assert_eq!(watch.check(false), Verdict::Close);
    }

    #[test]
    fn a_focus_that_comes_back_while_appearing_stays() {
        let mut watch = Watch::default();
        watch.moved(true);
        watch.moved(false);
        watch.moved(true);
        assert_eq!(watch.check(true), Verdict::Stay);
    }

    #[test]
    fn a_focus_never_given_is_asked_for_once() {
        let mut watch = Watch::default();
        assert_eq!(watch.check(false), Verdict::Ask);
        assert_eq!(watch.moved(false), Verdict::Stay);
        assert_eq!(watch.check(false), Verdict::Close);
    }
}
