//! The More menu's Encoding submenu and the status bar's encoding note.
//!
//! A text tab is read as UTF-8 or, when its first bytes say so, as
//! Windows-1252. Choosing the other one in the submenu reopens the same file
//! in the same tab with it, as the Separator submenu does. The file is not
//! changed, and Reload keeps a chosen encoding.
#[allow(
    clippy::wildcard_imports,
    reason = "private shell extension shares its parent's Win32 bindings"
)]
use super::*;
use crate::document_engine::{DocumentEncoding, EncodingOrigin, OpenChoices};
use leanrows_core::TextEncoding;
use windows::Win32::UI::WindowsAndMessaging::MF_POPUP;

/// The Encoding submenu's commands: UTF-8 and Windows-1252, in
/// `TextEncoding::ALL` order.
pub(super) const ID_ENCODING_FIRST: u16 = 510;
pub(super) const ID_ENCODING_LAST: u16 = 511;

/// The encoding an Encoding submenu command chooses.
pub(super) fn chosen(command: u16) -> Option<TextEncoding> {
    if !(ID_ENCODING_FIRST..=ID_ENCODING_LAST).contains(&command) {
        return None;
    }
    TextEncoding::ALL
        .get(usize::from(command - ID_ENCODING_FIRST))
        .copied()
}

fn command_for(encoding: TextEncoding) -> u16 {
    let index = TextEncoding::ALL
        .iter()
        .position(|candidate| *candidate == encoding)
        .and_then(|index| u16::try_from(index).ok())
        .unwrap_or_default();
    ID_ENCODING_FIRST + index
}

/// The encoding a reload keeps: the reader's choice, not a detected one,
/// which is detected again.
pub(super) fn kept_on_reload(encoding: Option<DocumentEncoding>) -> Option<TextEncoding> {
    encoding
        .filter(|encoding| encoding.origin == EncodingOrigin::Chosen)
        .map(|encoding| encoding.encoding)
}

fn menu_label(encoding: TextEncoding) -> &'static str {
    let text = strings();
    match encoding {
        TextEncoding::Utf8 => text.menu_encoding_utf8,
        TextEncoding::Windows1252 => text.menu_encoding_windows_1252,
    }
}

/// The status bar's note on the encoding: empty for UTF-8, otherwise its
/// name and how it was decided.
pub(super) fn status_prefix(encoding: Option<DocumentEncoding>) -> String {
    let Some(encoding) = encoding.filter(|encoding| encoding.encoding != TextEncoding::Utf8) else {
        return String::new();
    };
    let text = strings();
    let template = match encoding.origin {
        EncodingOrigin::Chosen => text.status_encoding_chosen,
        EncodingOrigin::Sample | EncodingOrigin::Default => text.status_encoding_detected,
    };
    fill(template, &[("encoding", &encoding.encoding.name())])
}

fn encoded(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .filter(|unit| *unit != 0)
        .chain(Some(0))
        .collect()
}

/// Adds the Encoding submenu to the More menu: UTF-8 and Windows-1252, the
/// current one checked. It is greyed when the tab shows no text file.
pub(super) fn append_menu(menu: HMENU, state: &WindowState) -> Result<(), ShellError> {
    // SAFETY: The new popup stays under this guard until the parent owns it.
    let submenu = MenuGuard::new(unsafe { CreatePopupMenu() }.map_err(menu_error)?);
    for encoding in TextEncoding::ALL {
        let check = if state
            .encoding
            .is_some_and(|current| current.encoding == encoding)
        {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let label = encoded(menu_label(encoding));
        // SAFETY: The guarded popup and the label stay valid for this call.
        unsafe {
            AppendMenuW(
                submenu.handle(),
                MF_STRING | check,
                usize::from(command_for(encoding)),
                PCWSTR(label.as_ptr()),
            )
        }
        .map_err(menu_error)?;
    }
    let flags = if state.encoding.is_some() {
        MF_POPUP
    } else {
        MF_POPUP | MF_GRAYED
    };
    let label = encoded(strings().menu_encoding);
    // SAFETY: The parent takes ownership of the submenu once this succeeds;
    // the label outlives this synchronous call.
    unsafe {
        AppendMenuW(
            menu,
            flags,
            submenu.handle().0.addr(),
            PCWSTR(label.as_ptr()),
        )
    }
    .map_err(menu_error)?;
    submenu.release();
    Ok(())
}

/// Handles the Encoding commands; returns false for any other command.
/// Choosing the encoding the tab already uses does nothing. A chosen
/// separator is kept.
pub(super) fn command(window: HWND, command: u16) -> bool {
    let Some(encoding) = chosen(command) else {
        return false;
    };
    let pointer = state_pointer_for(window);
    // SAFETY: Menu commands run on the UI thread that owns the state.
    let target = unsafe { pointer.as_ref() }.and_then(|state| {
        let current = state.encoding?;
        if current.encoding == encoding {
            return None;
        }
        let choices = OpenChoices {
            encoding: Some(encoding),
            separator: super::separator::kept_on_reload(state.separator),
            ..OpenChoices::default()
        };
        state.current_path.clone().map(|path| (path, choices))
    });
    if let Some((path, choices)) = target
        && let Err(error) = queue_path_choices(window, path, choices)
    {
        set_status(window, &translate_message(&error.to_string()));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{ID_ENCODING_FIRST, ID_ENCODING_LAST, chosen, command_for, kept_on_reload};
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
            assert_eq!(command_for(encoding), command);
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
