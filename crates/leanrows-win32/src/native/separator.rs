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
use crate::document_engine::OpenChoices;
use leanrows_core::Separator;
pub(super) use leanrows_shell::choices::separator_kept_on_reload as kept_on_reload;
use leanrows_shell::choices::separator_menu_label as menu_label;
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
    use super::{ID_SEPARATOR_FIRST, ID_SEPARATOR_LAST, chosen, command_for};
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
}
