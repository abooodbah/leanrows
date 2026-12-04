//! The icons the application bundles, and where GTK must find them.
//!
//! The icons are symbolic PNG files drawn by `icons/draw_icons.py` and
//! compiled into a `GResource` by `build.rs`. On Linux the application's
//! icon theme reads only this bundle, so GTK never loads an SVG icon from
//! the system theme, and with it the gdk-pixbuf SVG loader and librsvg.

/// The resource path of the bundle; GTK reads it as the hicolor theme.
pub const RESOURCE_PATH: &str = "/io/github/abooodbah/leanrows/icons";

/// The icons `GtkWindowControls` draws in the title bar.
pub const TITLE_BAR_ICONS: [&str; 4] = [
    "window-close-symbolic",
    "window-minimize-symbolic",
    "window-maximize-symbolic",
    "window-restore-symbolic",
];

/// The close button on each tab.
pub const TAB_CLOSE_ICON: &str = "leanrows-tab-close-symbolic";

/// The toolbar's Find previous button: the left-pointing arrow the tab
/// strip's scroll button uses, as the Windows toolbar shows "<".
pub const FIND_PREVIOUS_ICON: &str = "pan-start-symbolic";

/// The toolbar's Find next button, as the Windows toolbar shows ">".
pub const FIND_NEXT_ICON: &str = "pan-end-symbolic";

/// The toolbar's More menu button, as the Windows toolbar shows "...".
pub const MORE_ICON: &str = "view-more-symbolic";

/// The toolbar's settings button: `LeanMark`'s three sliders, which the
/// Windows toolbar paints too.
pub const SETTINGS_ICON: &str = "leanrows-settings-symbolic";

/// The icons the window's own chrome draws: the tab close button, the tab
/// strip's scroll arrows, which the GTK theme names and the Find previous
/// and next buttons share (the More menu's submenus show the right arrow
/// too), the More menu button and the settings button.
pub const CHROME_ICONS: [&str; 5] = [
    TAB_CLOSE_ICON,
    FIND_PREVIOUS_ICON,
    FIND_NEXT_ICON,
    MORE_ICON,
    SETTINGS_ICON,
];

/// The icons GTK's own Open dialog names when no desktop portal answers and
/// GTK shows its chooser in this process: its sidebar, path bar, search bar,
/// file list and new-folder button. The bundle draws them so the dialog
/// shows no missing-icon marks and still loads no SVG.
pub const DIALOG_ICONS: [&str; 18] = [
    "pan-down-symbolic",
    "list-add-symbolic",
    "object-select-symbolic",
    "edit-find-symbolic",
    "system-search-symbolic",
    "edit-clear-symbolic",
    "dialog-question-symbolic",
    "document-open-recent-symbolic",
    "user-home-symbolic",
    "user-desktop-symbolic",
    "drive-harddisk-symbolic",
    "media-eject-symbolic",
    "network-server-symbolic",
    "view-grid-symbolic",
    "folder-symbolic",
    "folder-new-symbolic",
    "bookmark-new-symbolic",
    "text-x-generic-symbolic",
];

/// The size the title-bar buttons ask for, in logical pixels.
pub const SYMBOLIC_SIZE: u32 = 16;

/// The scales every bundled icon is drawn for: GTK asks for
/// [`SYMBOLIC_SIZE`] times the window's integer scale.
pub const SCALES: [u32; 4] = [1, 2, 3, 4];

/// The bundled file of `name` at `scale`, relative to `icons/hicolor` and to
/// [`RESOURCE_PATH`].
#[must_use]
pub fn bundled_file(name: &str, scale: u32) -> String {
    let pixels = SYMBOLIC_SIZE * scale;
    format!("{pixels}x{pixels}/actions/{name}.symbolic.png")
}

/// The URI GTK must resolve `name` at `scale` to.
#[must_use]
pub fn bundled_uri(name: &str, scale: u32) -> String {
    format!("resource://{RESOURCE_PATH}/{}", bundled_file(name, scale))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{
        CHROME_ICONS, DIALOG_ICONS, RESOURCE_PATH, SCALES, SYMBOLIC_SIZE, TITLE_BAR_ICONS,
        bundled_file, bundled_uri,
    };

    fn hicolor() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/hicolor")
    }

    /// Width, height, bit depth and color type from a PNG's IHDR chunk.
    fn png_header(bytes: &[u8]) -> Option<(u32, u32, u8, u8)> {
        if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" || bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let word = |at: usize| -> Option<u32> {
            Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
        };
        Some((word(16)?, word(20)?, *bytes.get(24)?, *bytes.get(25)?))
    }

    #[test]
    fn the_bundle_path_and_the_build_script_agree() {
        assert_eq!(RESOURCE_PATH, "/io/github/abooodbah/leanrows/icons");
        let build = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs"))
            .unwrap_or_default();
        assert!(
            build.contains(&format!("const RESOURCE_PATH: &str = \"{RESOURCE_PATH}\";")),
            "build.rs must compile the bundle under {RESOURCE_PATH}"
        );
    }

    #[test]
    fn the_file_names_follow_the_hicolor_symbolic_png_layout() {
        assert_eq!(SYMBOLIC_SIZE, 16);
        assert_eq!(SCALES, [1, 2, 3, 4]);
        assert_eq!(
            bundled_file("window-close-symbolic", 1),
            "16x16/actions/window-close-symbolic.symbolic.png"
        );
        assert_eq!(
            bundled_uri("window-restore-symbolic", 3),
            "resource:///io/github/abooodbah/leanrows/icons/48x48/actions/window-restore-symbolic.symbolic.png"
        );
    }

    #[test]
    fn every_title_bar_chrome_and_dialog_icon_is_drawn_at_every_scale_as_an_rgba_png_of_its_size() {
        for name in TITLE_BAR_ICONS
            .iter()
            .chain(CHROME_ICONS.iter())
            .chain(DIALOG_ICONS.iter())
        {
            for scale in SCALES {
                let path = hicolor().join(bundled_file(name, scale));
                let bytes = std::fs::read(&path).unwrap_or_default();
                let pixels = SYMBOLIC_SIZE * scale;
                assert_eq!(
                    png_header(&bytes),
                    Some((pixels, pixels, 8, 6)),
                    "{} must be an 8-bit RGBA PNG of {pixels} px",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn no_svg_is_bundled() {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|extension| extension == "svg") {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(&hicolor(), &mut found);
        assert!(found.is_empty(), "SVG files in the bundle: {found:?}");
    }
}
