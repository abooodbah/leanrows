//! The More menu's Encoding submenu and the status bar's encoding note.
#[allow(
    clippy::wildcard_imports,
    reason = "private shell extension shares its parent's Win32 bindings"
)]
use super::*;
use crate::document_engine::DocumentEncoding;
use leanrows_core::TextEncoding;

/// The Encoding submenu's commands: UTF-8 and Windows-1252, in
/// `TextEncoding::ALL` order.
pub(super) const ID_ENCODING_FIRST: u16 = 510;
pub(super) const ID_ENCODING_LAST: u16 = 511;

/// The encoding an Encoding submenu command chooses.
///
/// Stub until the encoding change: no command chooses one.
pub(super) fn chosen(command: u16) -> Option<TextEncoding> {
    let _ = (command, ID_ENCODING_FIRST..=ID_ENCODING_LAST);
    None
}

/// The encoding a reload keeps: the reader's choice, not a detected one,
/// which is detected again.
///
/// Stub until the encoding change: none.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "stub until the encoding change uses it")
)]
pub(super) fn kept_on_reload(encoding: Option<DocumentEncoding>) -> Option<TextEncoding> {
    let _ = encoding;
    None
}

/// Handles the Encoding commands; returns false for any other command.
///
/// Stub until the encoding change.
pub(super) fn command(window: HWND, command: u16) -> bool {
    let _ = window;
    chosen(command).is_some()
}

/// The status bar's note on the encoding.
///
/// Stub until the encoding change: no note, as on `main`.
pub(super) fn status_prefix(encoding: Option<DocumentEncoding>) -> String {
    let _ = encoding;
    String::new()
}

#[cfg(test)]
mod tests {
    use super::{ID_ENCODING_FIRST, ID_ENCODING_LAST, chosen, kept_on_reload};
    use crate::document_engine::{DocumentEncoding, EncodingOrigin};
    use leanrows_core::TextEncoding;

    #[test]
    fn reload_keeps_only_a_chosen_encoding() {
        let encoding = |origin| {
            Some(DocumentEncoding {
                encoding: TextEncoding::Windows1252,
                origin,
            })
        };
        assert_eq!(
            kept_on_reload(encoding(EncodingOrigin::Chosen)),
            Some(TextEncoding::Windows1252)
        );
        assert_eq!(kept_on_reload(encoding(EncodingOrigin::Sample)), None);
        assert_eq!(kept_on_reload(encoding(EncodingOrigin::Default)), None);
        assert_eq!(kept_on_reload(None), None);
    }

    #[test]
    fn menu_commands_choose_each_encoding_and_stay_clear_of_others() {
        let mut command = ID_ENCODING_FIRST;
        for encoding in TextEncoding::ALL {
            assert_eq!(chosen(command), Some(encoding));
            command += 1;
        }
        assert_eq!(command, ID_ENCODING_LAST + 1);
        assert_eq!(chosen(ID_ENCODING_FIRST - 1), None);
        assert_eq!(chosen(ID_ENCODING_LAST + 1), None);
        // Above the separator commands (500 to 503).
        const {
            assert!(ID_ENCODING_FIRST > super::super::separator::ID_SEPARATOR_LAST);
        }
    }
}
