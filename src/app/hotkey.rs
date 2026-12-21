//! Shortcuts written as text, such as `Ctrl+Alt+K`.

use super::model::{Key, Mods};

/// What this system calls the key with the logo.
const LOGO: &str = if cfg!(windows) { "Win" } else { "Super" };

const LOGO_PLUS: &str = if cfg!(windows) { "Win+" } else { "Super+" };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: Mods,
    pub key: Key,
}

impl Hotkey {
    pub fn parse(text: &str) -> Option<Self> {
        // The Windows key on its own.
        if matches!(
            text.trim().to_lowercase().as_str(),
            "win" | "super" | "meta"
        ) {
            return Some(Self {
                mods: Mods::default(),
                key: Key::Logo,
            });
        }
        let mut mods = Mods::default();
        let mut key = None;
        for part in text.split('+') {
            let part = part.trim().to_lowercase();
            match part.as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" => mods.alt = true,
                "shift" => mods.shift = true,
                "super" | "win" | "meta" => mods.logo = true,
                "space" if key.is_none() => key = Some(Key::Space),
                "enter" if key.is_none() => key = Some(Key::Enter),
                "tab" if key.is_none() => key = Some(Key::Tab),
                _ if key.is_none() => {
                    let function = part
                        .strip_prefix('f')
                        .and_then(|n| n.parse::<u8>().ok())
                        .filter(|n| (1..=12).contains(n));
                    let mut chars = part.chars();
                    key = Some(match (function, chars.next(), chars.next()) {
                        (Some(n), ..) => Key::F(n),
                        (None, Some(c), None) if c.is_ascii_alphanumeric() => Key::Char(c),
                        _ => return None,
                    });
                }
                _ => return None,
            }
        }
        Self { mods, key: key? }.usable()
    }

    /// A shortcut must not take a key that typing needs.
    pub fn usable(self) -> Option<Self> {
        if self.key == Key::Logo {
            return (self.mods == Mods::default()).then_some(self);
        }
        let held = self.mods.ctrl || self.mods.alt || self.mods.logo;
        (held || matches!(self.key, Key::F(_))).then_some(self)
    }

    pub fn text(&self) -> String {
        if self.key == Key::Logo {
            return LOGO.into();
        }
        let mut out = String::new();
        for (on, name) in [
            (self.mods.ctrl, "Ctrl+"),
            (self.mods.logo, LOGO_PLUS),
            (self.mods.alt, "Alt+"),
            (self.mods.shift, "Shift+"),
        ] {
            if on {
                out.push_str(name);
            }
        }
        match self.key {
            Key::Char(c) => out.push(c.to_ascii_uppercase()),
            Key::F(n) => out.push_str(&format!("F{n}")),
            Key::Space => out.push_str("Space"),
            Key::Enter => out.push_str("Enter"),
            Key::Tab => out.push_str("Tab"),
            _ => out.push('?'),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_shortcuts() {
        let with_logo = format!("{LOGO}+Space");
        for text in [
            "Alt+Space",
            "Ctrl+Alt+K",
            &with_logo,
            LOGO,
            "F12",
            "Ctrl+Shift+Enter",
        ] {
            assert_eq!(Hotkey::parse(text).unwrap().text(), text);
        }
        assert_eq!(Hotkey::parse("win + space").unwrap().text(), with_logo);
        assert_eq!(Hotkey::parse(" Super ").unwrap().key, Key::Logo);
        for text in [
            "",
            "K",
            "Shift+A",
            "Alt+",
            "Alt+Space+K",
            "Ctrl+F13",
            "Ctrl+Win",
        ] {
            assert_eq!(Hotkey::parse(text), None, "{text}");
        }
    }
}
