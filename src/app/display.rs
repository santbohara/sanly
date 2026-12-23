//! Which of the connected displays the launcher opens on.

/// A connected display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    /// Stays the same when the display is unplugged and comes back.
    pub id: String,
    /// What the settings call it.
    pub name: String,
    pub main: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayChoice {
    /// The display the pointer is on.
    Mouse,
    Main,
    /// One display, by its id.
    Only(String),
}

impl DisplayChoice {
    pub fn parse(text: &str) -> Self {
        match text {
            "" | "mouse" => Self::Mouse,
            "main" => Self::Main,
            id => Self::Only(id.into()),
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Mouse => "mouse",
            Self::Main => "main",
            Self::Only(id) => id,
        }
    }

    /// The index of the display to use; `pointer` is the one the mouse is on.
    /// A display that is not connected gives way to the main one.
    pub fn pick(&self, displays: &[Display], pointer: Option<usize>) -> Option<usize> {
        let chosen = match self {
            Self::Mouse => pointer.filter(|&i| i < displays.len()),
            Self::Main => None,
            Self::Only(id) => displays.iter().position(|d| d.id == *id),
        };
        chosen
            .or_else(|| displays.iter().position(|d| d.main))
            .or((!displays.is_empty()).then_some(0))
    }

    /// The next choice in the settings, `by` steps on.
    pub fn step(&self, displays: &[Display], by: i32) -> Self {
        let mut all = vec![Self::Mouse, Self::Main];
        all.extend(displays.iter().map(|d| Self::Only(d.id.clone())));
        let at = all.iter().position(|c| c == self);
        // From a display that is gone, any step leads to the first choice.
        let next = at.map_or(0, |i| (i as i32 + by).rem_euclid(all.len() as i32));
        all.swap_remove(next as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::displays;

    #[test]
    fn opens_on_the_chosen_display() {
        let all = displays();
        let second = DisplayChoice::Only("HDMI-1".into());
        assert_eq!(DisplayChoice::Mouse.pick(&all, Some(1)), Some(1));
        assert_eq!(DisplayChoice::Main.pick(&all, Some(1)), Some(0));
        assert_eq!(second.pick(&all, Some(0)), Some(1));
    }

    #[test]
    fn falls_back_to_the_main_display() {
        let mut all = displays();
        all.reverse();
        let gone = DisplayChoice::Only("DP-9".into());
        assert_eq!(gone.pick(&all, Some(0)), Some(1));
        assert_eq!(DisplayChoice::Mouse.pick(&all, None), Some(1));
        // Some desktops name no main display.
        all[1].main = false;
        assert_eq!(DisplayChoice::Main.pick(&all, None), Some(0));
        assert_eq!(gone.pick(&[], None), None);
    }

    #[test]
    fn steps_through_every_choice() {
        let all = displays();
        let mut choice = DisplayChoice::Mouse;
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push(choice.text().to_string());
            choice = choice.step(&all, 1);
        }
        assert_eq!(seen, ["mouse", "main", "eDP-1", "HDMI-1", "mouse"]);
        let gone = DisplayChoice::Only("DP-9".into());
        assert_eq!(gone.step(&all, -1), DisplayChoice::Mouse);
    }
}
