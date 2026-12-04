//! Real native workflow for the sheet keys. Alt+Page Down and Alt+Page Up
//! reach the window as a keyboard sends them: a system key-down to the
//! window that has the keyboard, routed by the message loop's own
//! [`route_message`] through the accelerator table the executable embeds.
//! The first file is a workbook with several shown sheets, the second a
//! file with one. The More menu, opened as its button opens it, must show
//! the keys beside Next and Previous sheet.
use super::sort_smoke::wait;
#[allow(
    clippy::wildcard_imports,
    reason = "native workflow smoke deliberately uses the actual shell functions"
)]
use super::*;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, SetKeyboardState, VIRTUAL_KEY, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EndMenu, FindWindowW, GetMenuStringW, MF_BYCOMMAND, MN_GETHMENU,
};

/// How long the window gets to act on a key that should do nothing.
const QUIET: Duration = Duration::from_millis(500);

const MENU_TIMER_ID: usize = 0x4c52_5348;

thread_local! {
    /// Next and Previous sheet as the open More menu shows them, read by
    /// its timer.
    static SHEET_ENTRIES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Reads Next and Previous sheet from the popup menu this thread shows,
/// then closes the menu, so no command is chosen.
unsafe extern "system" fn read_more_menu(_: HWND, _: u32, _: usize, _: u32) {
    // SAFETY: "#32768" is the class of the popup menu window this thread
    // tracks; no window name is given.
    let found = unsafe { FindWindowW(w!("#32768"), PCWSTR::null()) };
    if let Ok(menu_window) = found {
        // SAFETY: MN_GETHMENU asks the menu window for its menu, with no
        // pointers.
        let menu =
            HMENU(unsafe { SendMessageW(menu_window, MN_GETHMENU, None, None) }.0 as *mut c_void);
        let entries = [ID_SHEET_NEXT, ID_SHEET_PREVIOUS].map(|id| {
            let mut text = [0_u16; 128];
            // SAFETY: The buffer is writable and its length bounds the copy.
            let length =
                unsafe { GetMenuStringW(menu, u32::from(id), Some(&mut text), MF_BYCOMMAND) };
            String::from_utf16_lossy(&text[..usize::try_from(length).unwrap_or(0)])
        });
        SHEET_ENTRIES.with(|slot| *slot.borrow_mut() = entries.to_vec());
    }
    // SAFETY: Ends the menu this thread is tracking, if any.
    let _ = unsafe { EndMenu() };
}

/// Opens the More menu as its button does and returns Next and Previous
/// sheet as it shows them: the words, a tab, then the keys.
fn more_menu_sheet_entries(window: HWND) -> Result<Vec<String>, ShellError> {
    SHEET_ENTRIES.with(|slot| slot.borrow_mut().clear());
    // SAFETY: The timer belongs to this window and is killed below.
    unsafe { SetTimer(Some(window), MENU_TIMER_ID, 200, Some(read_more_menu)) };
    let shown = show_overflow_menu(window);
    // SAFETY: As above.
    let _ = unsafe { KillTimer(Some(window), MENU_TIMER_ID) };
    shown?;
    Ok(SHEET_ENTRIES.with(|slot| slot.borrow().clone()))
}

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

/// The document serial and the shown sheet now.
fn snapshot(window: HWND) -> Result<(Option<u64>, Option<usize>), ShellError> {
    let state = state(window)?;
    Ok((state.active_serial, sheet_position(state)))
}

/// Lets the window run for [`QUIET`], then fails if it opened anything
/// since `before`: the document serial and the shown sheet must be as they
/// were.
fn nothing_opened(
    window: HWND,
    what: &str,
    before: (Option<u64>, Option<usize>),
) -> Result<(), ShellError> {
    let (serial, position) = before;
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

    // The More menu shows the keys beside Next and Previous sheet.
    let text = strings();
    let wanted = vec![
        [text.menu_next_sheet, "\t", SHEET_NEXT_KEYS].concat(),
        [text.menu_previous_sheet, "\t", SHEET_PREVIOUS_KEYS].concat(),
    ];
    let shown = more_menu_sheet_entries(window)?;
    if shown != wanted {
        return Err(ShellError::new(format!(
            "the More menu shows {shown:?}, not {wanted:?}"
        )));
    }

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
    let before = snapshot(window)?;
    press_alt(window, accelerators, Some(find_box), VK_NEXT)?;
    press_alt(window, accelerators, Some(find_box), VK_PRIOR)?;
    nothing_opened(window, "a sheet key in the Find box", before)?;

    // A file with one sheet: nothing opens.
    queue_path(window, single.clone())?;
    wait(window, |s| {
        s.current_path.as_ref() == Some(single)
            && s.sheets.is_none()
            && s.cache.cell(0, 0).is_some()
    })?;
    let before = snapshot(window)?;
    press_alt(window, accelerators, Some(list), VK_NEXT)?;
    press_alt(window, accelerators, Some(list), VK_PRIOR)?;
    nothing_opened(window, "a sheet key on a file with one sheet", before)
}
