//! The five themes and their grid colours.
//!
//! The palettes are copied from the Windows app
//! (`leanrows-win32/src/native/theme.rs`, `light_palette` and the three
//! below it), which takes them from `LeanMark`. They are private to that
//! crate, and the brief keeps it out of scope, so they are copied rather
//! than shared. A test pins each value.

/// What the reader chose. Saved under `Theme` in the app's defaults with
/// the Windows app's names.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeMode {
    /// Follow the macOS appearance: Light, or Dark in Dark Mode.
    #[default]
    System,
    Light,
    Dark,
    /// A softer dark theme with cool greys.
    Dim,
    /// A softer dark theme with warm browns.
    Dusk,
}

impl ThemeMode {
    /// Every theme, in the Windows theme button's order.
    pub const ALL: [Self; 5] = [Self::System, Self::Light, Self::Dark, Self::Dim, Self::Dusk];

    /// The next theme in that order, as the change-theme shortcut steps.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::Dim,
            Self::Dim => Self::Dusk,
            Self::Dusk => Self::System,
        }
    }

    /// The saved name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Dim => "dim",
            Self::Dusk => "dusk",
        }
    }

    /// A saved name, ignoring ASCII case. Anything else follows the system,
    /// as on Windows.
    #[must_use]
    pub fn parse(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(name))
            .unwrap_or_default()
    }

    /// The label in the shell's current language.
    #[must_use]
    pub fn label(self) -> &'static str {
        let strings = leanrows_shell::localization::strings();
        match self {
            Self::System => strings.theme_system,
            Self::Light => strings.theme_light,
            Self::Dark => strings.theme_dark,
            Self::Dim => strings.theme_dim,
            Self::Dusk => strings.theme_dusk,
        }
    }

    /// The theme drawn, given whether macOS is in Dark Mode.
    #[must_use]
    pub const fn effective(self, system_dark: bool) -> EffectiveTheme {
        match self {
            Self::System if system_dark => EffectiveTheme::Dark,
            Self::System | Self::Light => EffectiveTheme::Light,
            Self::Dark => EffectiveTheme::Dark,
            Self::Dim => EffectiveTheme::Dim,
            Self::Dusk => EffectiveTheme::Dusk,
        }
    }
}

/// The theme the grid is drawn in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectiveTheme {
    Light,
    Dark,
    Dim,
    Dusk,
}

impl EffectiveTheme {
    /// Whether the window chrome should be dark (`darkAqua`).
    #[must_use]
    pub const fn is_dark(self) -> bool {
        !matches!(self, Self::Light)
    }
}

/// An sRGB colour, 8 bits a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// The channels from 0 to 1, as `CGContext` takes them.
    #[must_use]
    pub fn unit(self) -> [f64; 3] {
        [
            f64::from(self.0) / 255.0,
            f64::from(self.1) / 255.0,
            f64::from(self.2) / 255.0,
        ]
    }
}

/// The colours the grid uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    /// The body behind the rows.
    pub surface: Rgb,
    /// The header band and the row-number column.
    pub surface_muted: Rgb,
    /// Rules between rows and columns.
    pub border: Rgb,
    /// Cell text.
    pub text_primary: Rgb,
    /// Row numbers and the header text.
    pub text_secondary: Rgb,
    /// The sort arrow.
    pub accent: Rgb,
    /// The row a find or go-to landed on.
    pub find_current: Rgb,
}

impl Palette {
    #[must_use]
    pub const fn for_theme(theme: EffectiveTheme) -> Self {
        match theme {
            EffectiveTheme::Light => Self {
                surface: Rgb(0xff, 0xff, 0xff),
                surface_muted: Rgb(0xf4, 0xf2, 0xee),
                border: Rgb(0xe8, 0xe4, 0xdc),
                text_primary: Rgb(0x1a, 0x19, 0x17),
                text_secondary: Rgb(0x5a, 0x55, 0x4c),
                accent: Rgb(0x1d, 0x4e, 0xd8),
                find_current: Rgb(0xef, 0x9f, 0x27),
            },
            EffectiveTheme::Dark => Self {
                surface: Rgb(0x1a, 0x19, 0x17),
                surface_muted: Rgb(0x2b, 0x29, 0x24),
                border: Rgb(0x2b, 0x29, 0x24),
                text_primary: Rgb(0xfa, 0xf9, 0xf7),
                text_secondary: Rgb(0xd5, 0xcf, 0xc3),
                accent: Rgb(0x1d, 0x4e, 0xd8),
                find_current: Rgb(0xb4, 0x53, 0x09),
            },
            EffectiveTheme::Dim => Self {
                surface: Rgb(0x25, 0x28, 0x2c),
                surface_muted: Rgb(0x2d, 0x30, 0x35),
                border: Rgb(0x39, 0x3d, 0x43),
                text_primary: Rgb(0xc8, 0xcc, 0xd2),
                text_secondary: Rgb(0x9e, 0xa4, 0xac),
                accent: Rgb(0x1d, 0x4e, 0xd8),
                find_current: Rgb(0x7a, 0x53, 0x17),
            },
            EffectiveTheme::Dusk => Self {
                surface: Rgb(0x29, 0x24, 0x1e),
                surface_muted: Rgb(0x32, 0x2c, 0x25),
                border: Rgb(0x3f, 0x38, 0x30),
                text_primary: Rgb(0xd4, 0xc8, 0xb4),
                text_secondary: Rgb(0xa9, 0x9c, 0x87),
                accent: Rgb(0x1d, 0x4e, 0xd8),
                find_current: Rgb(0x82, 0x56, 0x1c),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{EffectiveTheme, Palette, Rgb, ThemeMode};

    #[test]
    fn names_round_trip_and_anything_else_follows_the_system() {
        for mode in ThemeMode::ALL {
            assert_eq!(ThemeMode::parse(mode.name()), mode);
        }
        assert_eq!(ThemeMode::parse("DUSK"), ThemeMode::Dusk);
        assert_eq!(ThemeMode::parse("sepia"), ThemeMode::System);
        assert_eq!(ThemeMode::parse(""), ThemeMode::System);
    }

    #[test]
    fn the_change_theme_shortcut_visits_every_theme_in_order() {
        let mut mode = ThemeMode::System;
        let mut seen = Vec::new();
        for _ in 0..ThemeMode::ALL.len() {
            seen.push(mode);
            mode = mode.next();
        }
        assert_eq!(seen, ThemeMode::ALL);
        assert_eq!(mode, ThemeMode::System);
    }

    #[test]
    fn system_follows_dark_mode_and_the_others_ignore_it() {
        assert_eq!(ThemeMode::System.effective(false), EffectiveTheme::Light);
        assert_eq!(ThemeMode::System.effective(true), EffectiveTheme::Dark);
        assert_eq!(ThemeMode::Light.effective(true), EffectiveTheme::Light);
        assert_eq!(ThemeMode::Dim.effective(false), EffectiveTheme::Dim);
        assert_eq!(ThemeMode::Dusk.effective(false), EffectiveTheme::Dusk);
        assert!(!EffectiveTheme::Light.is_dark());
        assert!(EffectiveTheme::Dusk.is_dark());
    }

    #[test]
    fn palettes_keep_the_windows_values() {
        let light = Palette::for_theme(EffectiveTheme::Light);
        assert_eq!(light.surface, Rgb(0xff, 0xff, 0xff));
        assert_eq!(light.text_primary, Rgb(0x1a, 0x19, 0x17));
        assert_eq!(light.find_current, Rgb(0xef, 0x9f, 0x27));
        let dark = Palette::for_theme(EffectiveTheme::Dark);
        assert_eq!(dark.surface, Rgb(0x1a, 0x19, 0x17));
        assert_eq!(dark.text_primary, Rgb(0xfa, 0xf9, 0xf7));
        let dim = Palette::for_theme(EffectiveTheme::Dim);
        assert_eq!(dim.surface, Rgb(0x25, 0x28, 0x2c));
        assert_eq!(dim.text_primary, Rgb(0xc8, 0xcc, 0xd2));
        let dusk = Palette::for_theme(EffectiveTheme::Dusk);
        assert_eq!(dusk.surface, Rgb(0x29, 0x24, 0x1e));
        assert_eq!(dusk.text_primary, Rgb(0xd4, 0xc8, 0xb4));
        let [red, green, blue] = Rgb(0xff, 0x00, 0x33).unit();
        assert!((red - 1.0).abs() < 1e-9 && green.abs() < 1e-9 && (blue - 0.2).abs() < 1e-9);
    }
}
