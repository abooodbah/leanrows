//! The More menu's Separator submenu and the status bar's separator note.
//!
//! A `.csv` or `.tsv` tab is read with one separator, detected or chosen.
//! Choosing another one in the submenu reopens the same file in the same tab
//! with it, the way Next sheet reopens a workbook. The file is not changed,
//! and Reload keeps a chosen separator.
#[allow(
    clippy::wildcard_imports,
    reason = "private shell extension shares its parent's Win32 bindings"
)]
use super::*;
use crate::document_engine::{DocumentSeparator, OpenChoices, SeparatorOrigin};
use leanrows_core::Separator;
use windows::Win32::UI::WindowsAndMessaging::MF_POPUP;

/// The Separator submenu's commands: comma, semicolon, tab and pipe, in
/// `Separator::ALL` order.
pub(super) const ID_SEPARATOR_FIRST: u16 = 500;
pub(super) const ID_SEPARATOR_LAST: u16 = 503;

/// The separator a Separator submenu command chooses.
pub(super) fn chosen(command: u16) -> Option<Separator> {
    if !(ID_SEPARATOR_FIRST..=ID_SEPARATOR_LAST).contains(&command) {
        return None;
    }
    Separator::ALL
        .get(usize::from(command - ID_SEPARATOR_FIRST))
        .copied()
}

fn command_for(separator: Separator) -> u16 {
    let index = Separator::ALL
        .iter()
        .position(|candidate| *candidate == separator)
        .and_then(|index| u16::try_from(index).ok())
        .unwrap_or_default();
    ID_SEPARATOR_FIRST + index
}

/// The separator a reload keeps: the reader's choice, not a detected one,
/// which is detected again.
pub(super) fn kept_on_reload(separator: Option<DocumentSeparator>) -> Option<Separator> {
    separator
        .filter(|separator| separator.origin == SeparatorOrigin::Chosen)
        .map(|separator| separator.separator)
}

fn menu_label(separator: Separator) -> &'static str {
    let text = strings();
    match separator {
        Separator::Comma => text.menu_separator_comma,
        Separator::Semicolon => text.menu_separator_semicolon,
        Separator::Tab => text.menu_separator_tab,
        Separator::Pipe => text.menu_separator_pipe,
    }
}

fn name(separator: Separator) -> &'static str {
    let text = strings();
    match separator {
        Separator::Comma => text.separator_comma,
        Separator::Semicolon => text.separator_semicolon,
        Separator::Tab => text.separator_tab,
        Separator::Pipe => text.separator_pipe,
    }
}

/// The status bar's note on the separator: empty for the extension's own
/// separator, otherwise its name and how it was decided.
pub(super) fn status_prefix(separator: Option<DocumentSeparator>) -> String {
    let Some(separator) =
        separator.filter(|separator| separator.separator != separator.extension_default)
    else {
        return String::new();
    };
    let text = strings();
    let template = match separator.origin {
        SeparatorOrigin::Chosen => text.status_separator_chosen,
        SeparatorOrigin::SepLine => text.status_separator_line,
        SeparatorOrigin::Sample | SeparatorOrigin::Extension => text.status_separator_detected,
    };
    fill(template, &[("separator", &name(separator.separator))])
}

fn encoded(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .filter(|unit| *unit != 0)
        .chain(Some(0))
        .collect()
}

/// Adds the Separator submenu to the More menu: the four separators, the
/// current one checked. It is greyed when the tab shows no `.csv` or `.tsv`
/// file.
pub(super) fn append_menu(menu: HMENU, state: &WindowState) -> Result<(), ShellError> {
    // SAFETY: The new popup stays under this guard until the parent owns it.
    let submenu = MenuGuard::new(unsafe { CreatePopupMenu() }.map_err(menu_error)?);
    for separator in Separator::ALL {
        let check = if state
            .separator
            .is_some_and(|current| current.separator == separator)
        {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let label = encoded(menu_label(separator));
        // SAFETY: The guarded popup and the label stay valid for this call.
        unsafe {
            AppendMenuW(
                submenu.handle(),
                MF_STRING | check,
                usize::from(command_for(separator)),
                PCWSTR(label.as_ptr()),
            )
        }
        .map_err(menu_error)?;
    }
    let flags = if state.separator.is_some() {
        MF_POPUP
    } else {
        MF_POPUP | MF_GRAYED
    };
    let label = encoded(strings().menu_separator);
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

/// Handles the Separator commands; returns false for any other command.
/// Choosing the separator the tab already uses does nothing. A chosen
/// encoding is kept.
pub(super) fn command(window: HWND, command: u16) -> bool {
    let Some(separator) = chosen(command) else {
        return false;
    };
    let pointer = state_pointer_for(window);
    // SAFETY: Menu commands run on the UI thread that owns the state.
    let target = unsafe { pointer.as_ref() }.and_then(|state| {
        let current = state.separator?;
        if current.separator == separator {
            return None;
        }
        let choices = OpenChoices {
            separator: Some(separator),
            encoding: super::encoding::kept_on_reload(state.encoding),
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
    use super::{
        ID_SEPARATOR_FIRST, ID_SEPARATOR_LAST, chosen, command_for, kept_on_reload, status_prefix,
    };
    use crate::document_engine::{DocumentSeparator, SeparatorOrigin};
    use leanrows_core::Separator;

    #[test]
    fn menu_commands_choose_each_separator_and_stay_clear_of_others() {
        let mut command = ID_SEPARATOR_FIRST;
        for separator in Separator::ALL {
            assert_eq!(chosen(command), Some(separator));
            assert_eq!(command_for(separator), command);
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

    #[test]
    fn reload_keeps_only_a_chosen_separator() {
        let separator = |origin| {
            Some(DocumentSeparator {
                separator: Separator::Pipe,
                origin,
                extension_default: Separator::Comma,
            })
        };
        assert_eq!(
            kept_on_reload(separator(SeparatorOrigin::Chosen)),
            Some(Separator::Pipe)
        );
        for origin in [
            SeparatorOrigin::Sample,
            SeparatorOrigin::SepLine,
            SeparatorOrigin::Extension,
        ] {
            assert_eq!(kept_on_reload(separator(origin)), None);
        }
        assert_eq!(kept_on_reload(None), None);
        assert_eq!(status_prefix(None), "");
    }
}
