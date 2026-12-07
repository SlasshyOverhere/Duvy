//! Duvy design tokens, mirrored from the original `src/styles.css`.

use rune::Color;
use std::sync::OnceLock;

/// The four accent themes the app ships with.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Mono,
    Ember,
    Violet,
    Mint,
    Rose,
}

impl Accent {
    pub fn from_name(name: &str) -> Accent {
        match name {
            "ember" => Accent::Ember,
            "violet" => Accent::Violet,
            "mint" => Accent::Mint,
            "rose" => Accent::Rose,
            _ => Accent::Mono,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Accent::Mono => "mono",
            Accent::Ember => "ember",
            Accent::Violet => "violet",
            Accent::Mint => "mint",
            Accent::Rose => "rose",
        }
    }

    fn colors(self) -> (Color, Color) {
        let (accent, ink) = match self {
            Accent::Mono => ("#f2f2f2", "#050505"),
            Accent::Ember => ("#f0a53a", "#1f1205"),
            Accent::Violet => ("#b3a4f0", "#150f24"),
            Accent::Mint => ("#7fd6ac", "#06170f"),
            Accent::Rose => ("#f1879a", "#22090e"),
        };
        (hex(accent), hex(ink))
    }
}

fn hex(value: &str) -> Color {
    fn channel(h: &str, i: usize) -> f32 {
        let v = u8::from_str_radix(&h[i..i + 2], 16).expect("theme hex is valid") as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    let h = value.trim_start_matches('#');
    Color {
        r: channel(h, 0),
        g: channel(h, 2),
        b: channel(h, 4),
        a: 1.0,
    }
}

/// Resolved design tokens for one accent theme.
#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: Color,
    pub bg_2: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub line: Color,
    pub line_strong: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    pub accent: Color,
    pub accent_ink: Color,
    pub good: Color,
    pub warn: Color,
    pub danger: Color,
}

impl Theme {
    pub fn new(accent: Accent) -> Theme {
        let (accent, accent_ink) = accent.colors();
        Theme {
            bg: hex("#050505"),
            bg_2: hex("#0a0a0a"),
            surface: hex("#101010"),
            surface_2: hex("#171717"),
            line: Color::WHITE.alpha(0.08),
            line_strong: Color::WHITE.alpha(0.16),
            text: Color::WHITE,
            muted: hex("#b3b3b3"),
            faint: hex("#8a8a8a"),
            accent,
            accent_ink,
            good: hex("#74c69d"),
            warn: hex("#f0a53a"),
            danger: hex("#e5484d"),
        }
    }

    /// The default theme, parsed once.
    pub fn get() -> &'static Theme {
        static THEME: OnceLock<Theme> = OnceLock::new();
        THEME.get_or_init(|| Theme::new(Accent::Mono))
    }
}

/// Corner radii from the stylesheet.
pub const RADIUS_LG: f32 = 16.0;
pub const RADIUS: f32 = 12.0;
pub const RADIUS_SM: f32 = 8.0;
pub const PILL: f32 = 999.0;

/// Shell metrics.
pub const NAV_H: f32 = 88.0;
pub const PAGE_MAX: f32 = 1440.0;
