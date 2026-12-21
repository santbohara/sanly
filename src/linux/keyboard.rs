//! Turns X11 key codes into keys and characters, using the server's layout.
//! Input methods and dead keys are not handled.

use crate::app::model::{Key, Mods};

pub const SHIFT: u16 = 1;
pub const CAPS_LOCK: u16 = 1 << 1;
pub const CONTROL: u16 = 1 << 2;
pub const ALT: u16 = 1 << 3;
pub const NUM_LOCK: u16 = 1 << 4;
pub const LOGO: u16 = 1 << 6;
const ALT_GR: u16 = 1 << 7;

pub fn mods(state: u16) -> Mods {
    Mods {
        shift: state & SHIFT != 0,
        ctrl: state & CONTROL != 0,
        alt: state & ALT != 0,
        logo: state & LOGO != 0,
    }
}

pub struct Keymap {
    pub min_code: u8,
    pub per_code: usize,
    pub symbols: Vec<u32>,
}

fn character(symbol: u32) -> Option<char> {
    let code = match symbol {
        0x20..=0x7E | 0xA0..=0xFF => symbol,
        0x0100_0100..=0x0110_FFFF => symbol - 0x0100_0000,
        0xFFB0..=0xFFB9 => symbol - 0xFFB0 + u32::from('0'),
        0xFFAA => u32::from('*'),
        0xFFAB => u32::from('+'),
        0xFFAD => u32::from('-'),
        0xFFAE => u32::from('.'),
        0xFFAF => u32::from('/'),
        0xFFBD => u32::from('='),
        _ => return None,
    };
    char::from_u32(code)
}

fn special(symbol: u32) -> Option<Key> {
    Some(match symbol {
        0xFF0D | 0xFF8D => Key::Enter,
        0xFF1B => Key::Escape,
        0xFF09 | 0xFE20 => Key::Tab,
        0xFF08 => Key::Backspace,
        0xFFFF | 0xFF9F => Key::Delete,
        0xFF50 | 0xFF95 => Key::Home,
        0xFF51 | 0xFF96 => Key::Left,
        0xFF52 | 0xFF97 => Key::Up,
        0xFF53 | 0xFF98 => Key::Right,
        0xFF54 | 0xFF99 => Key::Down,
        0xFF55 | 0xFF9A => Key::PageUp,
        0xFF56 | 0xFF9B => Key::PageDown,
        0xFF57 | 0xFF9C => Key::End,
        0x20 => Key::Space,
        0xFFBE..=0xFFC9 => Key::F((symbol - 0xFFBD) as u8),
        _ => return None,
    })
}

/// The symbol that stands for a key in a shortcut.
pub fn symbol_of(key: Key) -> Option<u32> {
    Some(match key {
        Key::Space => 0x20,
        Key::Enter => 0xFF0D,
        Key::Tab => 0xFF09,
        Key::F(n) => 0xFFBD + u32::from(n),
        Key::Char(c) => u32::from(c),
        _ => return None,
    })
}

impl Keymap {
    fn symbol(&self, code: u8, column: usize) -> u32 {
        if column >= self.per_code {
            return 0;
        }
        let row = usize::from(code.saturating_sub(self.min_code));
        self.symbols
            .get(row * self.per_code + column)
            .copied()
            .unwrap_or(0)
    }

    pub fn code_of(&self, symbol: u32) -> Option<u8> {
        let row = self
            .symbols
            .chunks(self.per_code.max(1))
            .position(|columns| columns.first() == Some(&symbol))?;
        u8::try_from(row + usize::from(self.min_code)).ok()
    }

    /// The key pressed, and what it types with these modifiers held.
    pub fn press(&self, code: u8, state: u16) -> (Option<Key>, Option<char>) {
        let shift = usize::from(state & SHIFT != 0);
        let group = usize::from((state >> 13) & 1);
        let base = self.symbol(code, 0);
        let mut symbol = 0;
        if state & ALT_GR != 0 {
            symbol = self.symbol(code, 4 + shift);
        }
        if symbol == 0 {
            symbol = self.symbol(code, group * 2 + shift);
        }
        if symbol == 0 {
            symbol = self.symbol(code, group * 2);
        }
        if symbol == 0 {
            symbol = base;
        }
        // Number pad keys give digits while Num Lock is on.
        let pad = self.symbol(code, 1);
        if (0xFFAE..=0xFFB9).contains(&pad) && state & NUM_LOCK != 0 {
            symbol = pad;
        }

        let key = special(symbol).or_else(|| special(base)).or_else(|| {
            character(base)
                .filter(char::is_ascii_alphanumeric)
                .map(|c| Key::Char(c.to_ascii_lowercase()))
        });
        let mut text = character(symbol);
        if let Some(c) = text
            && c.is_alphabetic()
            && (state & CAPS_LOCK != 0) != (shift == 1)
        {
            text = c.to_uppercase().next();
        }
        (key, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_letters_and_special_keys() {
        let keymap = Keymap {
            min_code: 8,
            per_code: 2,
            symbols: vec![u32::from('a'), u32::from('A'), 0xFF0D, 0, 0x20, 0],
        };
        assert_eq!(keymap.press(8, 0), (Some(Key::Char('a')), Some('a')));
        assert_eq!(keymap.press(8, SHIFT), (Some(Key::Char('a')), Some('A')));
        assert_eq!(keymap.press(8, CAPS_LOCK).1, Some('A'));
        assert_eq!(keymap.press(9, SHIFT), (Some(Key::Enter), None));
        assert_eq!(keymap.press(10, 0), (Some(Key::Space), Some(' ')));
        assert_eq!(keymap.code_of(0x20), Some(10));
    }
}
