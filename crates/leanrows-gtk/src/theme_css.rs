//! The five themes in GTK: which colours a theme paints, the CSS that
//! paints them, the theme button's dots, and when the window asks GTK for
//! its dark controls. Kept free of GTK so the rules are tested on every
//! target.
//!
//! System and high contrast add no colours of their own: the desktop's
//! theme paints the window, as it did before themes. Light, Dark, Dim and
//! Dusk paint with the colours the Windows window uses, from the shell.

use std::fmt::Write as _;

use leanrows_shell::themes::{Rgb, SWATCH_RING, Swatch, ThemeColors, ThemeMode};

/// The colours the window paints with, or `None` to leave the desktop's
/// theme alone: for System, and for every choice while high contrast is on,
/// so a saved theme never hides a high contrast theme.
#[must_use]
pub const fn painted_colors(
    preference: ThemeMode,
    high_contrast: bool,
) -> Option<&'static ThemeColors> {
    if high_contrast {
        None
    } else {
        preference.colors()
    }
}

/// What the window sets GTK's `gtk-application-prefer-dark-theme` to, so
/// the controls GTK draws itself (check marks, scroll bars, the file
/// dialog) match: true for Dark, Dim and Dusk, false for Light, and `None`
/// to put back the desktop's own value, for System and high contrast.
#[must_use]
pub const fn prefers_dark(preference: ThemeMode, high_contrast: bool) -> Option<bool> {
    if high_contrast {
        return None;
    }
    match preference {
        ThemeMode::System => None,
        ThemeMode::Light => Some(false),
        ThemeMode::Dark | ThemeMode::Dim | ThemeMode::Dusk => Some(true),
    }
}

/// Whether the desktop asks for dark: its dark preference, or a dark theme
/// variant such as `Adwaita-dark` or `Adwaita:dark` (the `GTK_THEME` form).
/// It names System's theme on the theme button, "System (Dark)".
#[must_use]
pub fn desktop_is_dark(theme_name: Option<&str>, prefers_dark: bool) -> bool {
    prefers_dark
        || theme_name.is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with("-dark") || lower.ends_with(":dark")
        })
}

/// The CSS that paints the window in `colors`, on top of GTK's own theme.
#[must_use]
pub fn theme_css(colors: &ThemeColors) -> String {
    let c = |color: Rgb| color.hex();
    let canvas = c(colors.canvas);
    let surface = c(colors.surface);
    let muted = c(colors.surface_muted);
    let border = c(colors.border);
    let text = c(colors.text_primary);
    let secondary = c(colors.text_secondary);
    let disabled = c(colors.text_disabled);
    let accent = c(colors.accent);
    let accent_text = c(colors.accent_text);
    let focus = c(colors.focus);
    let selection = c(colors.selection);
    let selection_text = c(colors.selection_text);
    format!(
        "window, window.background {{ background-color: {canvas}; color: {text}; }}
.lr-toolbar, .lr-status, notebook.lr-tabs > header, .lr-settings {{ background-color: {surface}; color: {text}; border-color: {border}; }}
.lr-empty {{ background-color: {canvas}; color: {text}; }}
.view {{ background-color: {surface}; color: {text}; }}
.lr-file-meta, .lr-empty-eyebrow, .lr-settings-heading, .lr-keys {{ color: {secondary}; opacity: 1; }}
label:disabled, button:disabled, checkbutton:disabled {{ color: {disabled}; }}
entry, button, menubutton > button {{ background-color: {muted}; background-image: none; color: {text}; border-color: {border}; box-shadow: none; }}
button:hover, menubutton > button:hover {{ background-color: {border}; }}
button.flat {{ background-color: transparent; }}
button.suggested-action {{ background-color: {accent}; color: {accent_text}; }}
checkbutton check, checkbutton radio {{ background-color: {surface}; background-image: none; border-color: {secondary}; color: {accent_text}; }}
checkbutton check:checked, checkbutton radio:checked {{ background-color: {accent}; border-color: {accent}; }}
notebook.lr-tabs > header > tabs > tab {{ color: {secondary}; }}
notebook.lr-tabs > header > tabs > tab:checked {{ color: {text}; box-shadow: inset 0 -2px {accent}; }}
popover > contents, popover > arrow, tooltip, tooltip.background {{ background-color: {surface}; color: {text}; border-color: {border}; }}
popover modelbutton:hover {{ background-color: {muted}; }}
selection, text selection, entry selection {{ background-color: {selection}; color: {selection_text}; }}
progressbar.lr-progress > trough > progress {{ background-color: {accent}; }}
scrollbar slider {{ background-color: {secondary}; }}
*:focus-visible {{ outline-color: {focus}; }}
"
    )
}

/// The theme button's dots, one class per theme, `LeanMark`'s
/// `.theme-swatch`: a fixed colour per theme with a grey ring, System split
/// into Light's and Dark's halves. Drawn by CSS, with no image.
#[must_use]
pub fn swatch_css() -> String {
    let mut css = format!(
        ".lr-swatch {{ min-width: 12px; min-height: 12px; border-radius: 50%; border: 1px solid {}; }}\n",
        SWATCH_RING.hex()
    );
    for mode in ThemeMode::ALL {
        let fill = match mode.swatch_colors() {
            Swatch::Solid(color) => format!("background-color: {};", color.hex()),
            Swatch::Split { left, right } => format!(
                "background-image: linear-gradient(to right, {left} 50%, {right} 50%);",
                left = left.hex(),
                right = right.hex()
            ),
        };
        let _ = writeln!(css, ".lr-swatch-{} {{ {fill} }}", mode.name());
    }
    css
}

/// The class that gives the theme button `mode`'s dot.
#[must_use]
pub fn swatch_class(mode: ThemeMode) -> String {
    format!("lr-swatch-{}", mode.name())
}

#[cfg(test)]
mod tests {
    use leanrows_shell::themes::{DARK, DIM, DUSK, LIGHT, ThemeMode};

    use super::{
        desktop_is_dark, painted_colors, prefers_dark, swatch_class, swatch_css, theme_css,
    };

    #[test]
    fn system_paints_nothing_and_the_others_their_own_colours() {
        assert_eq!(painted_colors(ThemeMode::System, false), None);
        assert_eq!(painted_colors(ThemeMode::Light, false), Some(&LIGHT));
        assert_eq!(painted_colors(ThemeMode::Dark, false), Some(&DARK));
        assert_eq!(painted_colors(ThemeMode::Dim, false), Some(&DIM));
        assert_eq!(painted_colors(ThemeMode::Dusk, false), Some(&DUSK));
    }

    #[test]
    fn high_contrast_stands_every_saved_theme_down() {
        for mode in ThemeMode::ALL {
            assert_eq!(painted_colors(mode, true), None, "{mode:?}");
            assert_eq!(prefers_dark(mode, true), None, "{mode:?}");
        }
    }

    #[test]
    fn the_dark_themes_ask_for_dark_controls_and_system_puts_the_desktops_back() {
        assert_eq!(prefers_dark(ThemeMode::System, false), None);
        assert_eq!(prefers_dark(ThemeMode::Light, false), Some(false));
        assert_eq!(prefers_dark(ThemeMode::Dark, false), Some(true));
        assert_eq!(prefers_dark(ThemeMode::Dim, false), Some(true));
        assert_eq!(prefers_dark(ThemeMode::Dusk, false), Some(true));
    }

    #[test]
    fn the_desktop_is_dark_by_its_preference_or_a_dark_variant() {
        assert!(desktop_is_dark(Some("Adwaita"), true));
        assert!(desktop_is_dark(Some("Adwaita-dark"), false));
        assert!(desktop_is_dark(Some("Adwaita:dark"), false));
        assert!(desktop_is_dark(Some("Yaru-DARK"), false));
        assert!(!desktop_is_dark(Some("Adwaita"), false));
        assert!(!desktop_is_dark(Some("Darkish"), false));
        assert!(!desktop_is_dark(None, false));
    }

    #[test]
    fn the_css_paints_the_surfaces_text_and_accent_of_the_theme() {
        let css = theme_css(&DUSK);
        assert!(
            css.starts_with(
                "window, window.background { background-color: #221e19; color: #d4c8b4; }"
            ),
            "{css}"
        );
        assert!(
            css.contains(".view { background-color: #29241e; color: #d4c8b4; }"),
            "{css}"
        );
        assert!(
            css.contains("button.suggested-action { background-color: #1d4ed8; color: #ffffff; }"),
            "{css}"
        );
        assert!(css.contains("outline-color: #c99a62;"), "{css}");
        assert!(
            css.contains("background-color: #4d3f2c; color: #d4c8b4; }"),
            "{css}"
        );
        assert!(!theme_css(&LIGHT).contains("#221e19"));
    }

    #[test]
    fn every_theme_has_its_dot_and_system_is_split() {
        let css = swatch_css();
        assert!(css.contains("border: 1px solid #8c8c8c;"), "{css}");
        assert!(
            css.contains(".lr-swatch-system { background-image: linear-gradient(to right, #ffffff 50%, #000000 50%); }"),
            "{css}"
        );
        for (mode, fill) in [
            (ThemeMode::Light, "#ffffff"),
            (ThemeMode::Dark, "#000000"),
            (ThemeMode::Dim, "#7f8a99"),
            (ThemeMode::Dusk, "#c98f4f"),
        ] {
            let rule = format!(".{} {{ background-color: {fill}; }}", swatch_class(mode));
            assert!(css.contains(&rule), "{rule} in {css}");
        }
    }
}
