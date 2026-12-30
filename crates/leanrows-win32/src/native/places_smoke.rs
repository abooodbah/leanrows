//! Real native workflow for remembered places. The first launch scrolls a
//! file, opens it again in the same tab and in another tab, and closes. The
//! second launch must show the place in the first rows it draws, then
//! forgets all places from the settings panel. The two files are a CSV with
//! many rows and columns, and any other file.
use super::sort_smoke::wait;
#[allow(
    clippy::wildcard_imports,
    reason = "native workflow smoke deliberately uses the actual shell functions"
)]
use super::*;
use leanrows_shell::places::ViewPlace;
use std::cell::Cell;

/// Where the first launch leaves the file.
const LEFT_AT: ViewPlace = ViewPlace {
    row: 1_500,
    column: 6,
};

fn state(window: HWND) -> Result<&'static mut WindowState, ShellError> {
    let pointer = state_pointer_for(window);
    // SAFETY: The smoke runs on the owning UI thread, and no message is
    // dispatched while the caller holds this short-lived reference.
    unsafe { pointer.as_mut() }.ok_or_else(|| ShellError::new("no places smoke state"))
}

fn view(state: &WindowState) -> Option<ViewPlace> {
    let row = top_visible_row(state).filter(|_| state.grid_visible)?;
    state.cache.cell(row, 0)?;
    Some(ViewPlace {
        row,
        column: places::left_column(state),
    })
}

/// Opens `path` in the active tab and waits for its rows. Returns the first
/// row at the top once rows showed.
fn open(window: HWND, path: &Path) -> Result<u64, ShellError> {
    queue_path(window, path.to_path_buf())?;
    let first = Cell::new(None);
    wait(window, |s| {
        if first.get().is_none() && s.grid_visible {
            first.set(top_visible_row(s));
        }
        s.current_path.as_deref() == Some(path) && view(s).is_some()
    })?;
    first
        .get()
        .ok_or_else(|| ShellError::new("no rows were shown"))
}

fn expect(window: HWND, what: &str, wanted: ViewPlace) -> Result<(), ShellError> {
    let actual = view(state(window)?);
    if actual == Some(wanted) {
        return Ok(());
    }
    Err(ShellError::new(format!(
        "{what}: expected {wanted:?}, got {actual:?}"
    )))
}

fn scroll(window: HWND, to: ViewPlace) -> Result<(), ShellError> {
    let state = state(window)?;
    let local = state
        .rows
        .absolute_to_local(to.row)
        .ok_or_else(|| ShellError::new("the smoke file is too short"))?;
    scroll_to_top(state.list, local, state.rows.visible_rows());
    places::show_column(state, to.column);
    wait(window, |s| view(s) == Some(to))
}

/// The row the arrow keys go on from.
fn focused_row(state: &WindowState) -> Option<u64> {
    use windows::Win32::UI::Controls::LVNI_FOCUSED;
    // SAFETY: The query carries no pointers.
    let row = unsafe {
        SendMessageW(
            state.list,
            LVM_GETNEXTITEM,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(isize::try_from(LVNI_FOCUSED).unwrap_or_default())),
        )
    }
    .0;
    state.rows.local_to_absolute(i32::try_from(row).ok()?)
}

/// Whether `control` lies wholly inside the settings panel's client area.
fn in_view(state: &WindowState, control: HWND) -> bool {
    let (mut inner, mut outer) = (RECT::default(), RECT::default());
    // SAFETY: Both windows are live and the rectangles writable.
    let read = unsafe {
        GetWindowRect(control, &raw mut inner).is_ok()
            && GetWindowRect(state.settings.panel, &raw mut outer).is_ok()
    };
    read && inner.top >= outer.top && inner.bottom <= outer.bottom
}

fn forget_from_settings(window: HWND) -> Result<(), ShellError> {
    open_settings(window);
    let settings = &state(window)?.settings;
    let (button, version) = (settings.places_forget, settings.version);
    // Shift+Tab and Tab reach the button through the same call.
    settings::reveal(settings, button, &state(window)?.theme);
    if !in_view(state(window)?, button) {
        return Err(ShellError::new("the forget button cannot be scrolled to"));
    }
    // SAFETY: A wheel turn down over the panel; no pointers.
    unsafe {
        SendMessageW(
            settings.panel,
            WM_MOUSEWHEEL,
            Some(WPARAM(usize::from((-1_200_i16).cast_unsigned()) << 16)),
            Some(LPARAM(0)),
        );
    }
    if !in_view(state(window)?, version) {
        return Err(ShellError::new("the panel does not scroll to its end"));
    }
    // SAFETY: BM_CLICK performs the real button activation.
    unsafe { SendMessageW(button, BM_CLICK, None, None) };
    let shown = control_text(state(window)?.status);
    if shown != strings().status_places_forgotten {
        return Err(ShellError::new(format!("forgetting said {shown:?}")));
    }
    close_settings(window);
    Ok(())
}

/// Returns whether this was the second launch.
pub(super) fn run(window: HWND, paths: &[PathBuf]) -> Result<bool, ShellError> {
    let [file, other] = paths else {
        return Err(ShellError::new("the places smoke needs two files"));
    };
    let store = state(window)?
        .places_file
        .clone()
        .ok_or_else(|| ShellError::new("the places smoke needs a test folder"))?;
    let second = store.exists();
    let first_row = open(window, file)?;
    if second {
        if first_row != LEFT_AT.row {
            return Err(ShellError::new(format!(
                "the first rows shown began at {first_row}"
            )));
        }
        expect(window, "after a new launch", LEFT_AT)?;
        if focused_row(state(window)?) != Some(LEFT_AT.row) {
            return Err(ShellError::new("the keyboard is not at the place"));
        }
        forget_from_settings(window)?;
        if store.exists() {
            return Err(ShellError::new("the places are still on disk"));
        }
        open(window, other)?;
        open(window, file)?;
        expect(window, "after forgetting", ViewPlace::default())?;
        return Ok(true);
    }
    expect(window, "a new file", ViewPlace::default())?;
    scroll(window, LEFT_AT)?;
    open(window, other)?;
    open(window, file)?;
    expect(window, "opened again", LEFT_AT)?;
    let tab = state(window)?.tab_id;
    open_document(window, other.clone())?;
    wait(window, |s| view(s).is_some())?;
    activate_tab(window, tab)?;
    wait(window, |s| view(s).is_some())?;
    expect(window, "back in its tab", LEFT_AT)?;
    Ok(false)
}
