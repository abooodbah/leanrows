//! The grid's colours in normal and high contrast, and how GTK's settings
//! say high contrast is on. Kept free of GTK so the rules are tested on
//! every target.
//!
//! Every colour the grid draws, except the active cell's border in normal
//! contrast, is the theme's text colour at some opacity, so a high
//! contrast theme changes the text and background, and the grid makes its
//! lines and bands stronger to match.

/// The value of `GtkSettings:gtk-interface-contrast` (GTK 4.20 and newer)
/// that asks for more contrast (`GTK_INTERFACE_CONTRAST_MORE`).
pub const INTERFACE_CONTRAST_MORE: i32 = 2;

/// The theme names GTK 4 maps to its high contrast theme. GTK spells the
/// inverse alias `HighConstrastInverse` in its loader, so both spellings
/// are here.
pub const HIGH_CONTRAST_THEMES: [&str; 5] = [
    "HighContrast",
    "HighContrastInverse",
    "HighConstrastInverse",
    "Default-hc",
    "Default-hc-dark",
];

/// Whether GTK's settings ask for high contrast: the theme is one of
/// [`HIGH_CONTRAST_THEMES`], or (GTK 4.20 and newer) the interface
/// contrast is [`INTERFACE_CONTRAST_MORE`].
#[must_use]
pub fn high_contrast(theme_name: Option<&str>, interface_contrast: Option<i32>) -> bool {
    theme_name.is_some_and(|name| HIGH_CONTRAST_THEMES.contains(&name))
        || interface_contrast == Some(INTERFACE_CONTRAST_MORE)
}

/// The border the active cell is drawn with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveBorder {
    /// A fixed blue, in normal contrast.
    Accent,
    /// The theme's text colour, in high contrast.
    Text,
}

/// The opacities, applied to the theme's text colour, of what the grid
/// draws besides the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridPalette {
    pub stripe_alpha: f32,
    pub active_row_alpha: f32,
    pub grid_line_alpha: f32,
    pub header_alpha: f32,
    pub active_border: ActiveBorder,
}

/// The palette for normal or high contrast.
///
/// In high contrast the alternate-row stripe goes (it lowers the contrast
/// of every other row's text), the grid lines become the text colour at
/// 0.6 (black text on white gives #666666, 5.7 to 1 by the WCAG contrast
/// formula, above the 3 to 1 it asks of lines), the active row and the
/// header band get stronger, and the active cell's border takes the text
/// colour.
#[must_use]
pub const fn grid_palette(high_contrast: bool) -> GridPalette {
    if high_contrast {
        GridPalette {
            stripe_alpha: 0.0,
            active_row_alpha: 0.25,
            grid_line_alpha: 0.6,
            header_alpha: 0.15,
            active_border: ActiveBorder::Text,
        }
    } else {
        GridPalette {
            stripe_alpha: 0.04,
            active_row_alpha: 0.08,
            grid_line_alpha: 0.15,
            header_alpha: 0.07,
            active_border: ActiveBorder::Accent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActiveBorder, GridPalette, HIGH_CONTRAST_THEMES, INTERFACE_CONTRAST_MORE, grid_palette,
        high_contrast,
    };

    #[test]
    fn the_high_contrast_theme_names_turn_it_on() {
        // Spelled out, so dropping a name from the list fails here.
        for name in [
            "HighContrast",
            "HighContrastInverse",
            "HighConstrastInverse",
            "Default-hc",
            "Default-hc-dark",
        ] {
            assert!(high_contrast(Some(name), None), "{name}");
        }
        assert_eq!(HIGH_CONTRAST_THEMES.len(), 5);
        assert!(!high_contrast(Some("Adwaita"), None));
        assert!(!high_contrast(Some("Default"), None));
        assert!(!high_contrast(Some("highcontrast"), None));
        assert!(!high_contrast(None, None));
    }

    #[test]
    fn more_interface_contrast_turns_it_on_and_other_levels_do_not() {
        assert!(high_contrast(None, Some(INTERFACE_CONTRAST_MORE)));
        assert!(high_contrast(Some("Adwaita"), Some(2)));
        for level in [0, 1, 3] {
            assert!(!high_contrast(Some("Adwaita"), Some(level)), "{level}");
        }
    }

    #[test]
    fn normal_contrast_keeps_the_light_lines_and_the_blue_border() {
        assert_eq!(
            grid_palette(false),
            GridPalette {
                stripe_alpha: 0.04,
                active_row_alpha: 0.08,
                grid_line_alpha: 0.15,
                header_alpha: 0.07,
                active_border: ActiveBorder::Accent,
            }
        );
    }

    #[test]
    fn high_contrast_drops_the_stripe_and_strengthens_lines_and_border() {
        assert_eq!(
            grid_palette(true),
            GridPalette {
                stripe_alpha: 0.0,
                active_row_alpha: 0.25,
                grid_line_alpha: 0.6,
                header_alpha: 0.15,
                active_border: ActiveBorder::Text,
            }
        );
    }
}
