//! The More menu's Separator submenu and the status bar's separator note.
#[allow(
    clippy::wildcard_imports,
    reason = "private shell extension shares its parent's Win32 bindings"
)]
use super::*;
use crate::document_engine::DocumentSeparator;
use leanrows_core::Separator;

/// The Separator submenu's commands: comma, semicolon, tab and pipe, in
/// `Separator::ALL` order.
pub(super) const ID_SEPARATOR_FIRST: u16 = 500;
pub(super) const ID_SEPARATOR_LAST: u16 = 503;

/// The separator a Separator submenu command chooses.
///
/// Stub until the separator change: no command chooses one.
pub(super) fn chosen(command: u16) -> Option<Separator> {
    let _ = (command, ID_SEPARATOR_FIRST..=ID_SEPARATOR_LAST);
    None
}

/// Handles the Separator commands; returns false for any other command.
///
/// Stub until the separator change.
pub(super) fn command(window: HWND, command: u16) -> bool {
    let _ = window;
    chosen(command).is_some()
}

/// The status bar's note on the separator.
///
/// Stub until the separator change: no note, as on `main`.
pub(super) fn status_prefix(separator: Option<DocumentSeparator>) -> String {
    let _ = separator;
    String::new()
}

#[cfg(test)]
mod tests {
    use super::{ID_SEPARATOR_FIRST, ID_SEPARATOR_LAST, chosen};
    use leanrows_core::Separator;

    #[test]
    fn menu_commands_choose_each_separator_and_stay_clear_of_others() {
        let mut command = ID_SEPARATOR_FIRST;
        for separator in Separator::ALL {
            assert_eq!(chosen(command), Some(separator));
            command += 1;
        }
        assert_eq!(command, ID_SEPARATOR_LAST + 1);
        assert_eq!(chosen(ID_SEPARATOR_FIRST - 1), None);
        assert_eq!(chosen(ID_SEPARATOR_LAST + 1), None);
        // Above the column commands (420 to 493); the accelerator table ends
        // at 200.
        const {
            assert!(ID_SEPARATOR_FIRST > super::super::column_view::ID_COLUMN_HIDE_LAST);
        }
    }
}
