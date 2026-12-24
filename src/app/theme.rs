//! Colours for the light and dark themes, in several palettes.

/// The accent used when the system has none to give.
pub const BRAND: u32 = 0x5B6CFF;

/// Accent colours offered in settings; `None` follows the system, or the palette
/// when it has its own.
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

/// What a palette looks like in one theme. The rest is worked out from these.
#[derive(Debug, PartialEq)]
struct Tones {
    background: u32,
    text: u32,
    subtext: u32,
    accent: u32,
    warning: u32,
}

/// A palette offered in settings. All of them have a light and a dark side.
#[derive(Debug, PartialEq)]
pub struct Scheme {
    /// Its name in the settings file.
    pub id: &'static str,
    pub name: &'static str,
    dark: Tones,
    light: Tones,
}

const fn tones(background: u32, text: u32, subtext: u32, accent: u32, warning: u32) -> Tones {
    Tones {
        background,
        text,
        subtext,
        accent,
        warning,
    }
}

/// Our own first, then popular ones by name. Their colours are the published
/// ones, except where those are too faint for small text.
pub static SCHEMES: [Scheme; 7] = [
    Scheme {
        id: "sanly",
        name: "Sanly",
        dark: tones(0x1D1E24, 0xF2F3F7, 0x9C9FAD, BRAND, 0xF59A62),
        light: tones(0xF8F8FA, 0x1A1B20, 0x5E606D, BRAND, 0xB4450B),
    },
    Scheme {
        id: "catppuccin",
        name: "Catppuccin",
        dark: tones(0x1E1E2E, 0xCDD6F4, 0xA6ADC8, 0xCBA6F7, 0xFAB387),
        light: tones(0xEFF1F5, 0x4C4F69, 0x5C5F77, 0x8839EF, 0xC00D34),
    },
    Scheme {
        id: "dracula",
        name: "Dracula",
        dark: tones(0x282A36, 0xF8F8F2, 0xA9B1CF, 0xBD93F9, 0xFFB86C),
        light: tones(0xFFFBEB, 0x1F1F1F, 0x6C664B, 0x644AC9, 0xA34D14),
    },
    Scheme {
        id: "gruvbox",
        name: "Gruvbox",
        dark: tones(0x282828, 0xEBDBB2, 0xBDAE93, 0xFABD2F, 0xFE8019),
        light: tones(0xFBF1C7, 0x3C3836, 0x665C54, 0xAF3A03, 0x9D0006),
    },
    Scheme {
        id: "nord",
        name: "Nord",
        dark: tones(0x2E3440, 0xECEFF4, 0xB4BCCC, 0x88C0D0, 0xEBCB8B),
        light: tones(0xECEFF4, 0x2E3440, 0x4C566A, 0x5E81AC, 0x9C4A2F),
    },
    Scheme {
        id: "solarized",
        name: "Solarized",
        dark: tones(0x002B36, 0xEEE8D5, 0x93A1A1, 0x51A2DB, 0xE88355),
        light: tones(0xFDF6E3, 0x073642, 0x586E75, 0x268BD2, 0xB33E0F),
    },
    Scheme {
        id: "tokyo-night",
        name: "Tokyo Night",
        dark: tones(0x1A1B26, 0xC0CAF5, 0x9AA5CE, 0x7AA2F7, 0xE0AF68),
        light: tones(0xE6E7ED, 0x343B58, 0x5A5C66, 0x2959AA, 0x965027),
    },
];

impl Scheme {
    /// Ours goes with the system's accent colour; the others bring their own.
    pub fn has_accent(&self) -> bool {
        self.id != SCHEMES[0].id
    }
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
    /// The selected row while it waits for a second Enter.
    pub armed: Color,
    pub tile: Color,
    pub keycap: Color,
    pub accent: Color,
    /// Matched letters, readable on the background.
    pub match_text: Color,
    pub selection: Color,
    pub warning: Color,
}

/// The colours to draw with. Without an `accent` the scheme's own is used.
pub fn palette(scheme: &Scheme, dark: bool, accent: Option<u32>, opacity: u32) -> Palette {
    let alpha = (opacity.min(100) * 255 / 100) as u8;
    let t = if dark { &scheme.dark } else { &scheme.light };
    let icon = Color::rgb(mix(t.text, t.subtext, 0.45));
    if dark {
        // An accent from elsewhere may be too dark for a dark background.
        let lifted = |by| accent.map_or(t.accent, |a| mix(a, 0xFFFFFF, by));
        Palette {
            background: Color::rgba(t.background, alpha),
            border: Color::rgba(0xFFFFFF, 26),
            text: Color::rgb(t.text),
            subtext: Color::rgb(t.subtext),
            icon,
            divider: Color::rgba(0xFFFFFF, 20),
            selected: Color::rgba(0xFFFFFF, 24),
            armed: Color::rgba(t.warning, 44),
            tile: Color::rgba(0xFFFFFF, 14),
            keycap: Color::rgb(mix(t.background, 0xFFFFFF, 0.06)),
            accent: Color::rgb(lifted(0.2)),
            match_text: Color::rgb(lifted(0.45)),
            selection: Color::rgba(accent.unwrap_or(t.accent), 120),
            warning: Color::rgb(t.warning),
        }
    } else {
        let accent = accent.unwrap_or(t.accent);
        Palette {
            background: Color::rgba(t.background, alpha),
            border: Color::rgba(0x000000, 30),
            text: Color::rgb(t.text),
            subtext: Color::rgb(t.subtext),
            icon,
            divider: Color::rgba(0x000000, 20),
            selected: Color::rgba(0x1A1B40, 20),
            armed: Color::rgba(t.warning, 34),
            tile: Color::rgba(0xFFFFFF, 190),
            keycap: Color::rgb(0xFFFFFF),
            accent: Color::rgb(accent),
            match_text: Color::rgb(mix(accent, 0x000000, 0.2)),
            selection: Color::rgba(accent, 70),
            warning: Color::rgb(t.warning),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much brighter one colour is than the other, from 1 to 21.
    fn contrast(a: Color, b: Color) -> f32 {
        let light = |c: Color| {
            let [r, g, b] = [c.r, c.g, c.b].map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    fn over(top: Color, below: Color) -> Color {
        let blend = |t: u8, b: u8| {
            let t = f32::from(t) - f32::from(b);
            (f32::from(b) + t * f32::from(top.a) / 255.0).round() as u8
        };
        Color {
            r: blend(top.r, below.r),
            g: blend(top.g, below.g),
            b: blend(top.b, below.b),
            a: 255,
        }
    }

    #[test]
    fn every_palette_is_readable() {
        for scheme in &SCHEMES {
            for dark in [true, false] {
                // Ours takes the system's accent colour, which may be any.
                let accent = (!scheme.has_accent()).then_some(BRAND);
                let p = palette(scheme, dark, accent, 100);
                let on = |color: Color, below: Color, least: f32, what: &str| {
                    let found = contrast(color, below);
                    let name = scheme.name;
                    assert!(found >= least, "{name}, dark {dark}: {what} {found:.1}");
                };
                let selected = over(p.selected, p.background);
                let armed = over(p.armed, p.background);
                on(p.text, p.background, 7.0, "text");
                on(p.subtext, p.background, 4.5, "small text");
                on(p.match_text, p.background, 4.5, "matched letters");
                for row in [selected, armed] {
                    on(p.text, row, 5.0, "text on a row");
                    on(p.subtext, row, 4.0, "small text on a row");
                }
                on(p.warning, armed, 4.0, "warning");
                on(p.accent, selected, 2.8, "bar");
            }
        }
    }

    #[test]
    fn an_accent_colour_replaces_the_one_of_the_palette() {
        let nord = &SCHEMES[4];
        assert_eq!(palette(nord, true, None, 100).accent, Color::rgb(0x88C0D0));
        let own = palette(nord, false, Some(BRAND), 100);
        assert_eq!(own.accent, Color::rgb(BRAND));
    }
}
