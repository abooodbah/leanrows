//! Real native workflow for the sheet keys. Alt+Page Down and Alt+Page Up
//! reach the window as a keyboard sends them: a system key-down to the
//! window that has the keyboard, routed by the message loop's own
//! [`route_message`] through the accelerator table the executable embeds.
//! The first file is a workbook with several shown sheets, the second a
//! file with one.
use super::sort_smoke::wait;
#[allow(
    clippy::wildcard_imports,
    reason = "native workflow smoke deliberately uses the actual shell functions"
)]
use super::*;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, SetKeyboardState, VIRTUAL_KEY, VK_MENU,
};

/// How long the window gets to act on a key that should do nothing.
const QUIET: Duration = Duration::from_millis(500);

fn state(window: HWND) -> Result<&'static WindowState, ShellError> {
    let pointer = state_pointer_for(window);
    // SAFETY: The smoke runs on the owning UI thread, and no message is
    // dispatched while the caller holds this short-lived reference.
    unsafe { pointer.as_ref() }.ok_or_else(|| ShellError::new("no sheet smoke state"))
}

/// The shown sheet's place among the workbook's shown sheets.
fn sheet_position(state: &WindowState) -> Option<usize> {
    state.sheets.as_ref().and_then(|sheets| sheets.position())
}

/// Presses Alt and `key` while `target` has the keyboard, or, when `target`
/// is `None`, wherever the keyboard is now. Alt is held in this thread's
/// keyboard state, where the accelerator table reads it, and let go after.
fn press_alt(
    window: HWND,
    accelerators: HACCEL,
    target: Option<HWND>,
    key: VIRTUAL_KEY,
) -> Result<(), ShellError> {
    if let Some(target) = target {
        // SAFETY: The target is a live child of this thread's window.
        let _ = unsafe { SetFocus(Some(target)) };
    }
    // SAFETY: A read of this thread's focus.
    let focus = unsafe { GetFocus() };
    let hwnd = if focus.0.is_null() { window } else { focus };
    let mut keys = [0_u8; 256];
    // SAFETY: The buffer holds the 256 key states the call writes.
    unsafe { GetKeyboardState(&mut keys) }
        .map_err(|error| ShellError::new(format!("keyboard state: {error}")))?;
    let released = keys;
    keys[usize::from(VK_MENU.0)] |= 0x80;
    // SAFETY: The buffer holds 256 key states for this thread.
    unsafe { SetKeyboardState(&keys) }
        .map_err(|error| ShellError::new(format!("keyboard state: {error}")))?;
    let message = MSG {
        hwnd,
        message: WM_SYSKEYDOWN,
        wParam: WPARAM(usize::from(key.0)),
        // One press, with the Alt bit of the key data set.
        lParam: LPARAM(1 | (1 << 29)),
        ..MSG::default()
    };
    route_message(window, accelerators, &message);
    // SAFETY: As above; Alt is let go again.
    unsafe { SetKeyboardState(&released) }
        .map_err(|error| ShellError::new(format!("keyboard state: {error}")))?;
    Ok(())
}

/// Lets the window run for [`QUIET`], then fails if it opened anything:
/// the document serial and the shown sheet must be as they were.
fn nothing_opened(window: HWND, what: &str) -> Result<(), ShellError> {
    let (serial, position) = {
        let state = state(window)?;
        (state.active_serial, sheet_position(state))
    };
    let until = Instant::now() + QUIET;
    wait(window, |_| Instant::now() > until)?;
    let state = state(window)?;
    if state.active_serial != serial || sheet_position(state) != position {
        return Err(ShellError::new(format!(
            "{what} opened the file again: sheet {:?} became {:?}",
            position,
            sheet_position(state)
        )));
    }
    Ok(())
}

pub(super) fn run(window: HWND, paths: &[PathBuf], accelerators: HACCEL) -> Result<(), ShellError> {
    let [book, single] = paths else {
        return Err(ShellError::new(
            "the sheet smoke needs a workbook and one other file",
        ));
    };
    queue_path(window, book.clone())?;
    wait(window, |s| {
        sheet_position(s) == Some(0)
            && s.sheets
                .as_ref()
                .is_some_and(|sheets| sheets.choices.len() > 2)
            && s.cache.cell(0, 0).is_some()
    })?;
    let (list, find_box) = {
        let state = state(window)?;
        (state.list, state.chrome.search_edit)
    };

    // From the rows: the next shown sheet twice, wherever the keyboard is
    // after the first one opened, then back.
    press_alt(window, accelerators, Some(list), VK_NEXT)?;
    wait(window, |s| {
        sheet_position(s) == Some(1) && s.cache.cell(0, 0).is_some()
    })?;
    press_alt(window, accelerators, None, VK_NEXT)?;
    wait(window, |s| {
        sheet_position(s) == Some(2) && s.cache.cell(0, 0).is_some()
    })?;
    press_alt(window, accelerators, Some(list), VK_PRIOR)?;
    wait(window, |s| {
        sheet_position(s) == Some(1) && s.cache.cell(0, 0).is_some()
    })?;

    // In the Find box the keys are the box's, and open nothing.
    press_alt(window, accelerators, Some(find_box), VK_NEXT)?;
    press_alt(window, accelerators, Some(find_box), VK_PRIOR)?;
    nothing_opened(window, "a sheet key in the Find box")?;

    // A file with one sheet: nothing opens.
    queue_path(window, single.clone())?;
    wait(window, |s| {
        s.current_path.as_ref() == Some(single)
            && s.sheets.is_none()
            && s.cache.cell(0, 0).is_some()
    })?;
    press_alt(window, accelerators, Some(list), VK_NEXT)?;
    press_alt(window, accelerators, Some(list), VK_PRIOR)?;
    nothing_opened(window, "a sheet key on a file with one sheet")
}
