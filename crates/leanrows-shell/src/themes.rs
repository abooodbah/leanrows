//! The five themes, their saved names, and the `LeanMark` colours each one
//! paints with, shared by the Windows and GTK windows. Each window keeps how
//! it saves the choice and how it paints; the colours and names live here so
//! the two cannot drift.

use crate::localization::{fill, strings};

/// The theme the reader chose. System follows the desktop.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
    /// A softer dark theme with cool greys, from `LeanMark`.
    Dim,
    /// A softer dark theme with warm browns, from `LeanMark`.
    Dusk,
}

impl ThemeMode {
    /// Every theme in the theme button's order, as in `LeanMark`.
    pub const ALL: [Self; 5] = [Self::System, Self::Light, Self::Dark, Self::Dim, Self::Dusk];

    /// The theme the theme button moves to next.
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

    /// The theme's name in the language shown now.
    #[must_use]
    pub fn label(self) -> &'static str {
        let strings = strings();
        match self {
            Self::System => strings.theme_system,
            Self::Light => strings.theme_light,
            Self::Dark => strings.theme_dark,
            Self::Dim => strings.theme_dim,
            Self::Dusk => strings.theme_dusk,
        }
    }

    /// The saved name: `system`, `light`, `dark`, `dim` or `dusk`.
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

    /// A saved name, ignoring ASCII case. Anything else, such as a name
    /// from a later version, is `None`, and the caller follows the system.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(name))
    }

    /// The colours of this theme's dot on the theme button.
    #[must_use]
    pub const fn swatch_colors(self) -> Swatch {
        match self {
            Self::System => Swatch::Split {
                left: Rgb::new(0xff, 0xff, 0xff),
                right: Rgb::new(0x00, 0x00, 0x00),
            },
            Self::Light => Swatch::Solid(Rgb::new(0xff, 0xff, 0xff)),
            Self::Dark => Swatch::Solid(Rgb::new(0x00, 0x00, 0x00)),
            Self::Dim => Swatch::Solid(Rgb::new(0x7f, 0x8a, 0x99)),
            Self::Dusk => Swatch::Solid(Rgb::new(0xc9, 0x8f, 0x4f)),
        }
    }

    /// The colours this theme paints with; `None` for System, which takes
    /// the desktop's.
    #[must_use]
    pub const fn colors(self) -> Option<&'static ThemeColors> {
        match self {
            Self::System => None,
            Self::Light => Some(&LIGHT),
            Self::Dark => Some(&DARK),
            Self::Dim => Some(&DIM),
            Self::Dusk => Some(&DUSK),
        }
    }
}

/// The theme shortcut, as the tooltip and the shortcut list show it.
pub const THEME_SHORTCUT: &str = "Ctrl+Shift+T";

/// Palette selected after system preference and high contrast are applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectiveTheme {
    Light,
    Dark,
    Dim,
    Dusk,
    HighContrast,
}

impl EffectiveTheme {
    /// Dark, Dim and Dusk use a dark title bar and dark native controls.
    #[must_use]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::Dim | Self::Dusk)
    }
}

/// The theme painted, given the choice, whether high contrast is on and
/// whether the system asks for dark. A high contrast state that could not be
/// read counts as on.
#[must_use]
pub fn select_effective_theme(
    preference: ThemeMode,
    high_contrast: Option<bool>,
    system_dark: Option<bool>,
) -> EffectiveTheme {
    // If the accessibility setting cannot be read, fail closed to the system
    // color palette rather than risk obscuring a contrast theme.
    if high_contrast != Some(false) {
        return EffectiveTheme::HighContrast;
    }
    match preference {
        ThemeMode::Dark => EffectiveTheme::Dark,
        ThemeMode::Dim => EffectiveTheme::Dim,
        ThemeMode::Dusk => EffectiveTheme::Dusk,
        ThemeMode::System if system_dark == Some(true) => EffectiveTheme::Dark,
        // A missing or unreadable system preference falls back to the
        // fully supported light palette.
        ThemeMode::Light | ThemeMode::System => EffectiveTheme::Light,
    }
}

/// "Dusk", or "System (Dark)", so the name never depends on colour alone.
/// Under high contrast every theme shows system colours, so the name says
/// so, and whose setting it is: Windows on Windows, the desktop elsewhere.
#[must_use]
pub fn theme_display_name(preference: ThemeMode, effective: EffectiveTheme) -> String {
    let strings = strings();
    if effective == EffectiveTheme::HighContrast {
        let template = if cfg!(windows) {
            strings.theme_high_contrast
        } else {
            strings.theme_high_contrast_desktop
        };
        return fill(template, &[("theme", &preference.label())]);
    }
    if preference == ThemeMode::System {
        let shown = if effective.is_dark() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        return fill(strings.theme_system_resolved, &[("theme", &shown.label())]);
    }
    preference.label().to_owned()
}

/// The theme button's tooltip, as in `LeanMark`.
#[must_use]
pub fn theme_tooltip(preference: ThemeMode, effective: EffectiveTheme) -> String {
    fill(
        strings().theme_tooltip,
        &[
            ("theme", &theme_display_name(preference, effective)),
            ("keys", &THEME_SHORTCUT),
        ],
    )
}

/// The theme button's accessible name, as `LeanMark`'s `aria-label`.
#[must_use]
pub fn theme_accessible_name(preference: ThemeMode, effective: EffectiveTheme) -> String {
    fill(
        strings().theme_accessible,
        &[("theme", &theme_display_name(preference, effective))],
    )
}

/// One colour, eight bits a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Rgb {
    #[must_use]
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    /// The colour as CSS writes it: `#rrggbb`.
    #[must_use]
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue)
    }
}

/// The theme button's dot, `LeanMark`'s `.theme-swatch`: one fixed colour per
/// theme, so the five dots differ on any toolbar. The page colours of the
/// three dark themes are too close to tell apart at this size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Swatch {
    Solid(Rgb),
    /// System: the left half Light's dot, the right half Dark's.
    Split {
        left: Rgb,
        right: Rgb,
    },
}

/// The ring around every dot, the same grey in every theme.
pub const SWATCH_RING: Rgb = Rgb::new(0x8c, 0x8c, 0x8c);

/// `LeanMark`-aligned semantic colours of one theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemeColors {
    pub canvas: Rgb,
    pub surface: Rgb,
    pub surface_muted: Rgb,
    pub border: Rgb,
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub text_disabled: Rgb,
    pub accent: Rgb,
    pub accent_text: Rgb,
    pub focus: Rgb,
    pub selection: Rgb,
    pub selection_text: Rgb,
    pub find: Rgb,
    pub find_current: Rgb,
    pub warning_surface: Rgb,
    pub danger_surface: Rgb,
}

pub const LIGHT: ThemeColors = ThemeColors {
    canvas: Rgb::new(0xfa, 0xf9, 0xf7),
    surface: Rgb::new(0xff, 0xff, 0xff),
    surface_muted: Rgb::new(0xf4, 0xf2, 0xee),
    border: Rgb::new(0xe8, 0xe4, 0xdc),
    text_primary: Rgb::new(0x1a, 0x19, 0x17),
    text_secondary: Rgb::new(0x5a, 0x55, 0x4c),
    text_disabled: Rgb::new(0xa7, 0xa1, 0x95),
    accent: Rgb::new(0x1d, 0x4e, 0xd8),
    accent_text: Rgb::new(0xff, 0xff, 0xff),
    focus: Rgb::new(0x3b, 0x82, 0xf6),
    selection: Rgb::new(0xcb, 0xdc, 0xff),
    selection_text: Rgb::new(0x1a, 0x19, 0x17),
    find: Rgb::new(0xf8, 0xd6, 0x6d),
    find_current: Rgb::new(0xef, 0x9f, 0x27),
    warning_surface: Rgb::new(0xff, 0xfb, 0xeb),
    danger_surface: Rgb::new(0xfe, 0xf2, 0xf2),
};

pub const DARK: ThemeColors = ThemeColors {
    canvas: Rgb::new(0x0e, 0x0d, 0x0b),
    surface: Rgb::new(0x1a, 0x19, 0x17),
    surface_muted: Rgb::new(0x2b, 0x29, 0x24),
    border: Rgb::new(0x2b, 0x29, 0x24),
    text_primary: Rgb::new(0xfa, 0xf9, 0xf7),
    text_secondary: Rgb::new(0xd5, 0xcf, 0xc3),
    text_disabled: Rgb::new(0x71, 0x6b, 0x5f),
    accent: Rgb::new(0x1d, 0x4e, 0xd8),
    accent_text: Rgb::new(0xff, 0xff, 0xff),
    // LeanMark's ring is --accent-400 in Dark as in Light.
    focus: Rgb::new(0x3b, 0x82, 0xf6),
    selection: Rgb::new(0x23, 0x46, 0x8c),
    selection_text: Rgb::new(0xfa, 0xf9, 0xf7),
    find: Rgb::new(0x73, 0x5d, 0x1e),
    find_current: Rgb::new(0xb4, 0x53, 0x09),
    warning_surface: Rgb::new(0x43, 0x35, 0x19),
    danger_surface: Rgb::new(0x44, 0x27, 0x26),
};

/// `LeanMark` 0.6.0 `:root[data-theme="dim"]`. Text is near 10:1 against the
/// page, softer than Dark. `LeanMark` has no warning or danger surfaces, so
/// these keep Dark's.
pub const DIM: ThemeColors = ThemeColors {
    canvas: Rgb::new(0x1e, 0x20, 0x23),
    surface: Rgb::new(0x25, 0x28, 0x2c),
    surface_muted: Rgb::new(0x2d, 0x30, 0x35),
    border: Rgb::new(0x39, 0x3d, 0x43),
    text_primary: Rgb::new(0xc8, 0xcc, 0xd2),
    text_secondary: Rgb::new(0x9e, 0xa4, 0xac),
    text_disabled: Rgb::new(0x6c, 0x72, 0x7a),
    accent: Rgb::new(0x1d, 0x4e, 0xd8),
    accent_text: Rgb::new(0xff, 0xff, 0xff),
    focus: Rgb::new(0x6c, 0x9b, 0xe0),
    selection: Rgb::new(0x34, 0x48, 0x6a),
    selection_text: Rgb::new(0xc8, 0xcc, 0xd2),
    find: Rgb::new(0x5c, 0x4d, 0x1f),
    find_current: Rgb::new(0x7a, 0x53, 0x17),
    warning_surface: Rgb::new(0x43, 0x35, 0x19),
    danger_surface: Rgb::new(0x44, 0x27, 0x26),
};

/// `LeanMark` 0.6.0 `:root[data-theme="dusk"]`, the warm soft dark theme.
/// Warning and danger surfaces keep Dark's, as in Dim.
pub const DUSK: ThemeColors = ThemeColors {
    canvas: Rgb::new(0x22, 0x1e, 0x19),
    surface: Rgb::new(0x29, 0x24, 0x1e),
    surface_muted: Rgb::new(0x32, 0x2c, 0x25),
    border: Rgb::new(0x3f, 0x38, 0x30),
    text_primary: Rgb::new(0xd4, 0xc8, 0xb4),
    text_secondary: Rgb::new(0xa9, 0x9c, 0x87),
    text_disabled: Rgb::new(0x77, 0x6c, 0x5c),
    accent: Rgb::new(0x1d, 0x4e, 0xd8),
    accent_text: Rgb::new(0xff, 0xff, 0xff),
    focus: Rgb::new(0xc9, 0x9a, 0x62),
    selection: Rgb::new(0x4d, 0x3f, 0x2c),
    selection_text: Rgb::new(0xd4, 0xc8, 0xb4),
    find: Rgb::new(0x6a, 0x54, 0x20),
    find_current: Rgb::new(0x82, 0x56, 0x1c),
    warning_surface: Rgb::new(0x43, 0x35, 0x19),
    danger_surface: Rgb::new(0x44, 0x27, 0x26),
};

#[cfg(test)]
mod tests {
    use super::{
        DARK, DIM, DUSK, EffectiveTheme, LIGHT, Rgb, ThemeMode, select_effective_theme,
        theme_accessible_name, theme_display_name, theme_tooltip,
    };

    #[test]
    fn saved_names_round_trip_and_ignore_ascii_case() {
        for mode in ThemeMode::ALL {
            assert_eq!(ThemeMode::parse(mode.name()), Some(mode));
        }
        assert_eq!(ThemeMode::parse("DUSK"), Some(ThemeMode::Dusk));
        assert_eq!(ThemeMode::parse("dimm"), None);
        assert_eq!(ThemeMode::parse(""), None);
        assert_eq!(ThemeMode::parse("sépia"), None);
    }

    #[test]
    fn system_takes_the_desktops_colours_and_the_others_their_own() {
        assert_eq!(ThemeMode::System.colors(), None);
        assert_eq!(ThemeMode::Light.colors(), Some(&LIGHT));
        assert_eq!(ThemeMode::Dark.colors(), Some(&DARK));
        assert_eq!(ThemeMode::Dim.colors(), Some(&DIM));
        assert_eq!(ThemeMode::Dusk.colors(), Some(&DUSK));
    }

    #[test]
    fn colours_write_as_css_hex() {
        assert_eq!(Rgb::new(0x1d, 0x4e, 0xd8).hex(), "#1d4ed8");
        assert_eq!(Rgb::new(0, 0, 0).hex(), "#000000");
    }

    #[test]
    fn theme_names_never_depend_on_colour_alone() {
        use EffectiveTheme::{Dark, Dusk, HighContrast, Light};
        assert_eq!(theme_display_name(ThemeMode::System, Dark), "System (Dark)");
        assert_eq!(
            theme_display_name(ThemeMode::System, Light),
            "System (Light)"
        );
        assert_eq!(theme_display_name(ThemeMode::Dusk, Dusk), "Dusk");
        // Under high contrast the name says whose setting it is: Windows on
        // Windows, the desktop elsewhere.
        let setting = if cfg!(windows) { "Windows" } else { "desktop" };
        assert_eq!(
            theme_display_name(ThemeMode::System, HighContrast),
            format!("System ({setting} high contrast)")
        );
        assert_eq!(
            theme_display_name(ThemeMode::Dim, HighContrast),
            format!("Dim ({setting} high contrast)")
        );
        assert_eq!(
            theme_tooltip(ThemeMode::System, Dark),
            "Theme: System (Dark) (Ctrl+Shift+T)"
        );
        assert_eq!(
            theme_accessible_name(ThemeMode::Dusk, Dusk),
            "Theme: Dusk. Activate to change theme."
        );
    }

    #[test]
    fn dim_and_dusk_are_dark_and_apply_as_chosen() {
        for (mode, effective) in [
            (ThemeMode::Dim, EffectiveTheme::Dim),
            (ThemeMode::Dusk, EffectiveTheme::Dusk),
        ] {
            assert_eq!(
                select_effective_theme(mode, Some(false), Some(false)),
                effective
            );
            assert_eq!(
                select_effective_theme(mode, Some(false), Some(true)),
                effective
            );
            assert!(effective.is_dark());
        }
        assert!(EffectiveTheme::Dark.is_dark());
        assert!(!EffectiveTheme::Light.is_dark());
        assert!(!EffectiveTheme::HighContrast.is_dark());
    }

    #[test]
    fn high_contrast_overrides_every_preference_and_unknown_state() {
        for preference in ThemeMode::ALL {
            assert_eq!(
                select_effective_theme(preference, Some(true), Some(false)),
                EffectiveTheme::HighContrast
            );
            assert_eq!(
                select_effective_theme(preference, None, Some(true)),
                EffectiveTheme::HighContrast
            );
        }
    }

    #[test]
    fn system_mode_follows_system_and_falls_back_safely_to_light() {
        assert_eq!(
            select_effective_theme(ThemeMode::System, Some(false), Some(true)),
            EffectiveTheme::Dark
        );
        assert_eq!(
            select_effective_theme(ThemeMode::System, Some(false), Some(false)),
            EffectiveTheme::Light
        );
        assert_eq!(
            select_effective_theme(ThemeMode::System, Some(false), None),
            EffectiveTheme::Light
        );
    }

    #[test]
    fn explicit_theme_overrides_the_system_app_preference() {
        assert_eq!(
            select_effective_theme(ThemeMode::Light, Some(false), Some(true)),
            EffectiveTheme::Light
        );
        assert_eq!(
            select_effective_theme(ThemeMode::Dark, Some(false), Some(false)),
            EffectiveTheme::Dark
        );
    }
}
