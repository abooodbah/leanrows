//! One open file: its window, grid, top bar, status strip and worker.
//!
//! Every file has its own window and worker, as every Windows tab has its
//! own worker. The windows share one tabbing identifier, so macOS shows them
//! as tabs of one window; the sort coordinator in the shell lets one sort
//! run at a time across all of them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dispatch2::DispatchQueue;
use leanrows_core::{SortPhase, SortRequest};
use leanrows_shell::document_engine::CellEncoding;
use leanrows_shell::localization::{fill, strings, translate_message};
use leanrows_shell::platform::portable_platform;
use leanrows_shell::worker::{
    QueryDirection, Worker, WorkerEvent, WorkerQueryPhase, WorkerQueryState, WorkerResult,
    WorkerSortState,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSPasteboard, NSPasteboardTypeString,
    NSSearchField, NSTextField, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTabbingMode,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::grid_view::GridView;
use crate::viewport::{CachedRange, pending_after_answer, viewport_request};

const TOP_BAR: f64 = 40.0;
const STATUS_BAR: f64 = 24.0;
const FIELD_HEIGHT: f64 = 24.0;
const FIND_WIDTH: f64 = 240.0;
const GOTO_WIDTH: f64 = 110.0;
const TABBING_IDENTIFIER: &str = "io.github.abooodbah.LeanRows.document";

/// What the app should do after a worker event, beyond drawing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EventOutcome {
    pub failed: bool,
    pub scan_completed: bool,
}

pub struct Doc {
    pub id: u32,
    pub path: Option<PathBuf>,
    pub window: Retained<NSWindow>,
    pub grid: Retained<GridView>,
    pub find: Retained<NSSearchField>,
    pub goto: Retained<NSTextField>,
    pub status: Retained<NSTextField>,
    pub worker: Option<Worker>,
    pub serial: u64,
    pub cached: CachedRange,
    pub pending: Option<u64>,
    /// Viewport requests the worker took, for `--measure-test`.
    pub viewport_requests: u64,
    pub rows: u64,
    pub data_columns: usize,
    pub scan_complete: bool,
    pub woken: Arc<AtomicBool>,
    pub sort: Option<WorkerSortState>,
    pub query: Option<WorkerQueryState>,
    pub query_serial: Option<u64>,
    /// The text of the running query: the same text moves through its
    /// matches, a new text starts a new search.
    pub query_text: Option<String>,
    /// The display row the last find or go-to landed on.
    pub active_row: Option<u64>,
    /// The find match last scrolled to: query serial, hit and display row.
    /// Every event repeats the current match; it is revealed only when it
    /// changes, as on Windows.
    revealed_match: Option<(u64, u64, u64)>,
    pub last_error: Option<String>,
}

impl Doc {
    /// A window with an empty grid. `delegate` receives the window's close
    /// and the fields' actions.
    #[allow(
        clippy::too_many_lines,
        reason = "it builds the window's views in order"
    )]
    pub fn new(
        mtm: MainThreadMarker,
        id: u32,
        delegate: &(impl NSWindowDelegate + objc2::Message),
        target: &AnyObject,
    ) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1100.0, 720.0));
        // SAFETY: `releasedWhenClosed` is turned off below, as a window made
        // outside a window controller must be.
        #[allow(unsafe_code)]
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the app keeps a strong reference to the window.
        #[allow(unsafe_code)]
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setTitle(&NSString::from_str("LeanRows"));
        window.setContentMinSize(NSSize::new(560.0, 320.0));
        window.setTabbingMode(NSWindowTabbingMode::Preferred);
        window.setTabbingIdentifier(&NSString::from_str(TABBING_IDENTIFIER));
        window.setDelegate(Some(ProtocolObject::from_ref(delegate)));

        let content = NSView::initWithFrame(NSView::alloc(mtm), frame);
        let width = frame.size.width;
        let height = frame.size.height;

        let grid = GridView::new(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, STATUS_BAR),
                NSSize::new(width, height - TOP_BAR - STATUS_BAR),
            ),
            id,
        );
        grid.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        content.addSubview(&grid);

        let field_y = height - TOP_BAR + (TOP_BAR - FIELD_HEIGHT) / 2.0;
        let find = NSSearchField::initWithFrame(
            NSSearchField::alloc(mtm),
            NSRect::new(
                NSPoint::new(width - FIND_WIDTH - 12.0, field_y),
                NSSize::new(FIND_WIDTH, FIELD_HEIGHT),
            ),
        );
        find.setPlaceholderString(Some(&NSString::from_str(strings().find_cue)));
        find.setSendsWholeSearchString(true);
        find.setSendsSearchStringImmediately(false);
        find.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        // SAFETY: the target is the app delegate, which lives as long as the
        // app; `findSubmitted:` takes the sender.
        #[allow(unsafe_code)]
        unsafe {
            find.setTarget(Some(target));
            find.setAction(Some(sel!(findSubmitted:)));
        }
        // SAFETY: the delegate is the app delegate, which lives as long as
        // the app and answers `control:textView:doCommandBySelector:`.
        #[allow(unsafe_code)]
        unsafe {
            let () = objc2::msg_send![&find, setDelegate: target];
        }
        content.addSubview(&find);

        let goto = NSTextField::initWithFrame(
            NSTextField::alloc(mtm),
            NSRect::new(
                NSPoint::new(width - FIND_WIDTH - GOTO_WIDTH - 24.0, field_y),
                NSSize::new(GOTO_WIDTH, FIELD_HEIGHT),
            ),
        );
        goto.setPlaceholderString(Some(&NSString::from_str(&field_cue(strings().goto_label))));
        goto.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        // SAFETY: as for the find field; `goToSubmitted:` takes the sender.
        #[allow(unsafe_code)]
        unsafe {
            goto.setTarget(Some(target));
            goto.setAction(Some(sel!(goToSubmitted:)));
            let () = objc2::msg_send![&goto, setDelegate: target];
        }
        content.addSubview(&goto);

        let status = NSTextField::labelWithString(&NSString::from_str(strings().status_ready), mtm);
        status.setFrame(NSRect::new(
            NSPoint::new(12.0, 3.0),
            NSSize::new(width - 24.0, 18.0),
        ));
        status.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        content.addSubview(&status);

        window.setContentView(Some(&content));
        window.makeFirstResponder(Some(&grid));

        Self {
            id,
            path: None,
            window,
            grid,
            find,
            goto,
            status,
            worker: None,
            serial: 0,
            cached: CachedRange::default(),
            pending: None,
            viewport_requests: 0,
            rows: 0,
            data_columns: 0,
            scan_complete: false,
            woken: Arc::new(AtomicBool::new(false)),
            sort: None,
            query: None,
            query_serial: None,
            query_text: None,
            active_row: None,
            revealed_match: None,
            last_error: None,
        }
    }

    /// Starts this window's worker and opens `path` in it.
    ///
    /// # Errors
    ///
    /// The worker could not start (its scratch folder could not be made).
    pub fn open(&mut self, path: &Path, drain: fn(u32)) -> Result<(), String> {
        if self.worker.is_none() {
            let woken = Arc::clone(&self.woken);
            let id = self.id;
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                if !woken.swap(true, Ordering::AcqRel) {
                    DispatchQueue::main().exec_async(move || drain(id));
                }
            });
            let worker = Worker::start_with_platform(wake, CellEncoding::Utf8, portable_platform())
                .map_err(|error| error.to_string())?;
            self.worker = Some(worker);
        }
        let Some(worker) = &self.worker else {
            return Ok(());
        };
        self.serial = worker.submit_path(path.to_path_buf());
        self.path = Some(path.to_path_buf());
        self.cached = CachedRange::default();
        self.pending = None;
        self.rows = 0;
        self.data_columns = 0;
        self.scan_complete = false;
        self.sort = None;
        self.query = None;
        self.query_serial = None;
        self.query_text = None;
        self.active_row = None;
        self.revealed_match = None;
        self.grid.set_shape(0, 0);
        self.grid.set_cache(Arc::default());
        self.grid.set_sort(None);
        self.grid.set_active_row(None);
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.window.setTitle(&NSString::from_str(&name));
        self.grid.set_accessibility_name(&name);
        self.set_status(strings().status_opening);
        Ok(())
    }

    pub fn set_status(&self, text: &str) {
        self.status.setStringValue(&NSString::from_str(text));
    }

    /// Applies one worker event. Stale events are ignored.
    pub fn apply(&mut self, event: &WorkerEvent) -> EventOutcome {
        let mut outcome = EventOutcome::default();
        if event.serial != self.serial {
            return outcome;
        }
        if let WorkerResult::Failed { message } = &event.result {
            let text = translate_message(message);
            self.set_status(&text);
            self.last_error = Some(text);
            outcome.failed = true;
            return outcome;
        }
        if let Some(columns) = event.columns {
            self.data_columns = usize::from(columns.data_columns());
        }
        self.rows = event.progress.available_rows;
        self.grid.set_shape(self.rows, self.data_columns);
        self.grid.set_cache(Arc::clone(&event.cache));
        self.cached = CachedRange {
            first: event.cache_first_row,
            count: u64::from(event.cached_rows),
        };
        self.pending = pending_after_answer(self.pending, event.cache_first_row);
        if event.progress.complete && !self.scan_complete {
            self.scan_complete = true;
            outcome.scan_completed = true;
        }
        if let Some(sort) = &event.sort {
            self.apply_sort(sort.clone());
        }
        if let Some(query) = &event.query {
            self.apply_query(query.clone());
        }
        // A go-to answer is sent once; the current find match is repeated
        // in every event and revealed only when it changes.
        if let Some(rank) = event.reveal_rank {
            self.reveal(rank);
        }
        if let Some(found) = self.match_to_reveal(event)
            && self.revealed_match != Some(found)
        {
            self.revealed_match = Some(found);
            self.reveal(found.2);
        }
        if self.sort.is_none() && self.query.is_none() {
            self.set_status(&self.rows_status());
        }
        outcome
    }

    fn rows_status(&self) -> String {
        let text = fill(strings().status_rows, &[("rows", &self.rows)]);
        if self.scan_complete {
            text
        } else {
            format!("{text} \u{00B7} {}", strings().phase_indexing)
        }
    }

    /// The current find match, if this event shows one for the running
    /// query, as the Windows app's `query_match_to_reveal`.
    fn match_to_reveal(&self, event: &WorkerEvent) -> Option<(u64, u64, u64)> {
        let query = event.query.as_ref()?;
        if Some(query.query_serial) != self.query_serial
            || query.phase != WorkerQueryPhase::MatchReady
        {
            return None;
        }
        let row = event.query_rank.or(query.active_row)?;
        Some((query.query_serial, query.active_hit_index?, row))
    }

    fn apply_sort(&mut self, sort: WorkerSortState) {
        // A new order moves every row: the mark and the last match go, and
        // the view starts at the top, as on Windows.
        let previous = self.sort.as_ref().and_then(|sort| sort.committed);
        if sort.phase == SortPhase::Complete && sort.committed != previous {
            self.active_row = None;
            self.revealed_match = None;
            self.grid.set_active_row(None);
            self.grid.scroll_to_row(0);
        }
        let text = if let Some(error) = &sort.error {
            translate_message(error)
        } else {
            match sort.phase {
                SortPhase::Complete if sort.committed.is_none() => {
                    strings().sort_source_order.to_owned()
                }
                SortPhase::Complete => strings().sort_ready.to_owned(),
                SortPhase::Cancelled => strings().sort_cancelled.to_owned(),
                SortPhase::Extracting => strings().sort_phase_extracting.to_owned(),
                SortPhase::SortingRuns => strings().sort_phase_sorting_runs.to_owned(),
                SortPhase::Merging => strings().sort_phase_merging.to_owned(),
                SortPhase::BuildingInverse => strings().sort_phase_building_inverse.to_owned(),
            }
        };
        self.grid.set_sort(sort.committed);
        self.set_status(&text);
        self.sort = Some(sort);
    }

    fn apply_query(&mut self, query: WorkerQueryState) {
        if Some(query.query_serial) != self.query_serial {
            return;
        }
        let text = if query.message.is_empty() {
            match query.phase {
                WorkerQueryPhase::Searching => strings().find_phase_searching,
                WorkerQueryPhase::MatchReady => strings().find_phase_match_ready,
                WorkerQueryPhase::Complete => strings().find_phase_complete,
                WorkerQueryPhase::QuotaExceeded => strings().find_phase_quota,
                WorkerQueryPhase::Failed => strings().find_phase_failed,
            }
            .to_owned()
        } else {
            translate_message(&query.message)
        };
        self.set_status(&text);
        self.query = Some(query);
    }

    /// Shows display row `rank` at the top and marks it.
    fn reveal(&mut self, rank: u64) {
        self.active_row = Some(rank);
        self.grid.set_active_row(Some(rank));
        self.grid.scroll_to_row(rank);
    }

    pub fn ensure_viewport(&mut self) {
        let Some((first, last)) = self.grid.visible_rows() else {
            return;
        };
        let Some(start) = viewport_request(first, last, self.cached, self.pending, self.rows)
        else {
            return;
        };
        if let Some(worker) = &self.worker
            && worker.request_viewport(self.serial, start)
        {
            self.pending = Some(start);
            self.viewport_requests += 1;
        }
    }

    /// The sort a header click on grid column `column` asks for.
    pub fn header_clicked(&mut self, column: usize) {
        if column == 0 {
            // A click on Row restores the file's order, as on Windows.
            if self
                .sort
                .as_ref()
                .is_some_and(|sort| sort.committed.is_some())
            {
                self.request_sort(None);
            }
            return;
        }
        let current = self
            .sort
            .as_ref()
            .and_then(|sort| sort.request.or(sort.committed));
        if let Some(request) = crate::sorting::next_header_sort(current, column) {
            self.request_sort(Some(request));
        }
    }

    pub fn request_sort(&mut self, request: Option<SortRequest>) {
        let Some(worker) = &self.worker else {
            return;
        };
        let serial = worker.request_sort(request);
        let committed = self.sort.as_ref().and_then(|sort| sort.committed);
        self.sort = Some(WorkerSortState {
            serial,
            request,
            committed,
            phase: SortPhase::Extracting,
            scanned_bytes: 0,
            source_bytes: 0,
            error: None,
        });
        self.set_status(strings().sort_preparing);
    }

    /// A click on display row `row` makes it the active row, which Copy
    /// copies.
    pub fn select_row(&mut self, row: u64) {
        self.active_row = Some(row);
        self.grid.set_active_row(Some(row));
    }

    /// Copies the active row to the clipboard as tab-separated text.
    pub fn copy_active_row(&self) {
        let Some(row) = self.active_row else {
            self.set_status(strings().copy_range);
            return;
        };
        let Some(text) = self.grid.row_text(row) else {
            self.set_status(strings().copy_not_cached);
            return;
        };
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        // SAFETY: an AppKit constant naming plain text.
        #[allow(unsafe_code)]
        let kind = unsafe { NSPasteboardTypeString };
        if pasteboard.setString_forType(&NSString::from_str(&text), kind) {
            self.set_status(&fill(
                strings().status_copied,
                &[("rows", &1), ("bytes", &text.len())],
            ));
        }
    }

    /// Reads the file again from the start, as F5 does on Windows.
    pub fn reload(&mut self, drain: fn(u32)) {
        if let Some(path) = self.path.clone()
            && let Err(error) = self.open(&path, drain)
        {
            self.set_status(&error);
        }
    }

    /// Puts the text the shell's current language gives back in place.
    pub fn relabel(&self) {
        self.find
            .setPlaceholderString(Some(&NSString::from_str(strings().find_cue)));
        self.goto
            .setPlaceholderString(Some(&NSString::from_str(&field_cue(strings().goto_label))));
        if self.sort.is_none() && self.query.is_none() && self.path.is_some() {
            self.set_status(&self.rows_status());
        }
    }

    pub fn cancel_sort(&self) {
        if let Some(worker) = &self.worker {
            worker.cancel_sort();
        }
    }

    /// Starts a new search for the find field's text, or moves to the next
    /// or previous match of the current one.
    pub fn find(&mut self, direction: QueryDirection) {
        let text = self.find.stringValue().to_string();
        if text.is_empty() {
            self.set_status(strings().find_empty);
            return;
        }
        let Some(worker) = &self.worker else {
            self.set_status(strings().find_no_document);
            return;
        };
        if self.query_text.as_deref() == Some(text.as_str())
            && let Some(query_serial) = self.query_serial
        {
            if !worker.navigate_query(self.serial, query_serial, direction) {
                self.set_status(strings().search_navigation_failed);
            }
            return;
        }
        match worker.start_query(self.serial, text.clone().into_bytes(), false) {
            Some(serial) => {
                self.query_serial = Some(serial);
                self.query_text = Some(text);
                self.set_status(strings().search_searching);
            }
            None => self.set_status(strings().search_could_not_start),
        }
    }

    /// Goes to the row the go-to field names, counted from 1 as the Row
    /// column shows. In a sorted view that is the file's row, as on Windows.
    pub fn go_to(&mut self) {
        let text = self.goto.stringValue().to_string();
        let text = text.trim();
        let message = if text.is_empty() {
            Some(strings().goto_empty)
        } else if !text.bytes().all(|byte| byte.is_ascii_digit()) {
            Some(strings().goto_digits)
        } else {
            match text.parse::<u64>() {
                Ok(0) => Some(strings().goto_zero),
                Ok(row) if row > self.rows => Some(strings().goto_too_large),
                Ok(row) => {
                    let sorted = self
                        .sort
                        .as_ref()
                        .is_some_and(|sort| sort.committed.is_some());
                    if sorted {
                        if let Some(worker) = &self.worker
                            && !worker.request_source_row(self.serial, row - 1)
                        {
                            Some(strings().status_goto_failed)
                        } else {
                            None
                        }
                    } else {
                        self.reveal(row - 1);
                        None
                    }
                }
                Err(_) => Some(strings().goto_too_large),
            }
        };
        if let Some(message) = message {
            self.set_status(message);
        } else {
            self.window.makeFirstResponder(Some(&self.grid));
        }
    }
}

/// A Windows field label as a placeholder: without the access-key
/// ampersand and the closing colon, so `&Row number (1-based):` reads
/// `Row number (1-based)`.
fn field_cue(label: &str) -> String {
    label
        .replace('&', "")
        .trim_end_matches([':', '：'])
        .trim_end()
        .to_owned()
}
