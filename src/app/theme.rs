//! Colours for the light and dark themes.

/// The accent used when the system has none to give.
pub const BRAND: u32 = 0x5B6CFF;

/// Accent colours offered in settings; `None` follows the system.
pub const ACCENTS: [(Option<u32>, &str); 7] = [
    (None, "System"),
    (Some(BRAND), "Indigo"),
    (Some(0x0A84FF), "Blue"),
    (Some(0x0D9488), "Teal"),
    (Some(0x2E9E44), "Green"),
    (Some(0xE8710A), "Orange"),
    (Some(0xD6336C), "Pink"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(rgb: u32) -> Self {
        Self::rgba(rgb, 255)
    }

    pub const fn rgba(rgb: u32, a: u8) -> Self {
        Self {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: rgb as u8,
            a,
        }
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

pub struct Palette {
    pub background: Color,
    pub border: Color,
    pub text: Color,
    pub subtext: Color,
    /// Monochrome icons: between `text` and `subtext`.
    pub icon: Color,
    pub divider: Color,
    pub selected: Color,
    pub tile: Color,
    pub keycap: Color,
    pub accent: Color,
    /// Matched letters, readable on the background.
    pub match_text: Color,
    pub selection: Color,
    pub warning: Color,
}

pub fn palette(dark: bool, accent: u32, opacity: u32) -> Palette {
    let alpha = (opacity.min(100) * 255 / 100) as u8;
    if dark {
        Palette {
            background: Color::rgba(0x1D1E24, alpha),
            border: Color::rgba(0xFFFFFF, 26),
            text: Color::rgb(0xF2F3F7),
            subtext: Color::rgb(0x9C9FAD),
            icon: Color::rgb(0xCBCDD8),
            divider: Color::rgba(0xFFFFFF, 20),
            selected: Color::rgba(0xFFFFFF, 24),
            tile: Color::rgba(0xFFFFFF, 14),
            keycap: Color::rgba(0x2A2B33, 255),
            accent: Color::rgb(mix(accent, 0xFFFFFF, 0.2)),
            match_text: Color::rgb(mix(accent, 0xFFFFFF, 0.45)),
            selection: Color::rgba(accent, 120),
            warning: Color::rgb(0xF59A62),
        }
    } else {
        Palette {
            background: Color::rgba(0xF8F8FA, alpha),
            border: Color::rgba(0x000000, 30),
            text: Color::rgb(0x1A1B20),
            subtext: Color::rgb(0x5E606D),
            icon: Color::rgb(0x3D3F4A),
            divider: Color::rgba(0x000000, 20),
            selected: Color::rgba(0x1A1B40, 20),
            tile: Color::rgba(0xFFFFFF, 190),
            keycap: Color::rgba(0xFFFFFF, 255),
            accent: Color::rgb(accent),
            match_text: Color::rgb(mix(accent, 0x000000, 0.2)),
            selection: Color::rgba(accent, 70),
            warning: Color::rgb(0xB4450B),
        }
    }
}
