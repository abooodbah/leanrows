//! The window's side of remembered places (ADR 0008): it tells the worker
//! what the rows show, moves a reopened file to its place once, and forgets
//! all places from the settings panel. The rules and the store are
//! `leanrows_shell::places`.
#[allow(
    clippy::wildcard_imports,
    reason = "private shell extension shares its parent's Win32 bindings"
)]
use super::*;
use leanrows_shell::places::{self, ResumeGate, ViewPlace};
use windows::Win32::UI::Controls::LVM_SCROLL;

/// What one tab remembers about its remembered place.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TabPlace {
    gate: ResumeGate,
    /// The last view the worker knows: where the window itself moved the
    /// rows, or what it last heard. The same view again is no move, so one
    /// that was forgotten is not saved again.
    known: Option<ViewPlace>,
}

/// The store this launch uses: the reader's own for an ordinary window, and
/// only the one a test names otherwise.
pub(super) fn store(automation: bool, update_test: &crate::UpdateTestOptions) -> Option<PathBuf> {
    if automation || *update_test != crate::UpdateTestOptions::default() {
        places::test_file()
    } else {
        places::default_file()
    }
}

impl TabPlace {
    /// Where a background tab goes for `resumed`, if it was not there yet.
    pub(super) fn take_in_background(
        &mut self,
        resumed: Option<ViewPlace>,
        reader_moved: bool,
    ) -> Option<ViewPlace> {
        if reader_moved {
            self.gate.reader_moved();
        }
        self.gate.take(resumed)
    }
}

fn is_sorted(state: &WindowState) -> bool {
    state
        .sort
        .as_ref()
        .is_some_and(|sort| sort.committed.is_some())
}

/// The first data column in view, from 0, numbered as in the file.
pub(super) fn left_column(state: &WindowState) -> usize {
    let position = scrollbar::horizontal_position(state.list);
    let widths = column_widths(state.list);
    let mut edge = widths.first().copied().unwrap_or(0);
    let shown = widths.iter().skip(1).position(|width| {
        edge = edge.saturating_add(*width);
        edge > position
    });
    shown
        .and_then(|index| {
            state
                .hidden_columns
                .file_column(index + 1, state.columns.data_columns)
        })
        .map_or(0, |column| column.saturating_sub(1))
}

/// Scrolls data column `column`, from 0, to the left edge. The first one
/// keeps the row numbers in view.
pub(super) fn show_column(state: &WindowState, column: usize) {
    let widths = column_widths(state.list);
    let target = state
        .hidden_columns
        .native_column(column.saturating_add(1), state.columns.data_columns)
        .filter(|native| *native > 1)
        .map_or(0, |native| widths.iter().take(native).sum::<i32>());
    let distance = target.saturating_sub(scrollbar::horizontal_position(state.list));
    if distance != 0 {
        // SAFETY: LVM_SCROLL carries two pixel counts.
        unsafe {
            SendMessageW(
                state.list,
                LVM_SCROLL,
                Some(WPARAM(
                    isize::try_from(distance)
                        .unwrap_or_default()
                        .cast_unsigned(),
                )),
                Some(LPARAM(0)),
            );
        }
    }
}

/// What the rows show now; `None` without rows.
fn view(state: &WindowState) -> Option<ViewPlace> {
    if !state.grid_visible {
        return None;
    }
    top_visible_row(state).map(|row| ViewPlace {
        row,
        column: left_column(state),
    })
}

/// Marks the place shown now as the window's own move, not the reader's.
pub(super) fn moved_by_window(state: &mut WindowState) {
    state.place.known = view(state);
}

/// Tells the active tab's worker what the rows show, after they moved. A
/// sorted view is not a place in the file.
pub(super) fn note_view(state: &mut WindowState) {
    let Some(view) = view(state) else {
        return;
    };
    if state.place.known == Some(view) || is_sorted(state) {
        return;
    }
    state.place.known = Some(view);
    if view != ViewPlace::default() {
        state.place.gate.reader_moved();
    }
    if let (Some(worker), Some(serial)) = (state.worker.as_ref(), state.active_serial) {
        worker.note_view(serial, view);
    }
}

/// Moves the rows to `resumed` when they were not there yet and the reader
/// has not scrolled, chosen a row, sorted or searched. The keyboard goes on
/// from there; no row is selected.
pub(super) fn show_resumed(
    state: &mut WindowState,
    resumed: Option<ViewPlace>,
) -> Result<(), ShellError> {
    if resumed.is_none() {
        return Ok(());
    }
    let moved = state.sort.is_some()
        || state.active_find.is_some()
        || state.pending_reveal.is_some()
        || first_selected_row(state).is_some_and(|row| row > 0)
        || view(state).is_some_and(|view| view != ViewPlace::default());
    if moved {
        state.place.gate.reader_moved();
    }
    let Some(place) = state.place.gate.take(resumed) else {
        return Ok(());
    };
    if state.rows.absolute_to_local(place.row).is_none() {
        let mut rows = state.rows;
        rows.center_on(place.row);
        state.replace_cache(rows, Arc::clone(&state.cache))?;
    }
    if let Some(local) = state.rows.absolute_to_local(place.row) {
        scroll_to_top(state.list, local, state.rows.visible_rows());
        focus_row(state.list, local);
    }
    show_column(state, place.column);
    moved_by_window(state);
    Ok(())
}

/// Gives one row the list's keyboard position without selecting it.
fn focus_row(list: HWND, local: i32) {
    let mut focused = LVITEMW {
        state: LVIS_FOCUSED,
        stateMask: LVIS_FOCUSED,
        ..Default::default()
    };
    // SAFETY: The structure outlives this synchronous message.
    unsafe {
        SendMessageW(
            list,
            LVM_SETITEMSTATE,
            Some(WPARAM(usize::try_from(local).unwrap_or_default())),
            Some(LPARAM((&raw mut focused) as isize)),
        );
    }
}

/// "Forget all remembered places" was chosen in the settings panel.
pub(super) fn forget(window: HWND) {
    let pointer = state_pointer_for(window);
    // SAFETY: Commands run on the UI thread that owns the state.
    let Some(state) = (unsafe { pointer.as_ref() }) else {
        return;
    };
    let forgotten = state
        .places_file
        .as_deref()
        .map_or(Ok(()), places::forget_all);
    match forgotten {
        Ok(()) => set_status(window, strings().status_places_forgotten),
        Err(error) => set_status(window, &failed(strings().status_places_failed, &error)),
    }
}
