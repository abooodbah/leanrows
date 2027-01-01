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
use leanrows_core::{Separator, SortPhase, SortRequest, TextEncoding};
use leanrows_shell::choices::{encoding_choices, reload_choices, separator_choices, sheet_choices};
use leanrows_shell::columns::{
    ColumnView, HiddenColumns, column_title, hidden_status, hide_refusal,
};
use leanrows_shell::document_engine::CellEncoding;
use leanrows_shell::document_engine::{
    DocumentEncoding, DocumentSeparator, OpenChoices, UiColumnLayout,
};
use leanrows_shell::find::{
    ActiveFind, MAX_COPY_BYTES, MAX_FIND_UTF16_UNITS, RevealedMatch, find_requested,
    parse_one_based_row, query_match_to_reveal, query_mode_description,
};
use leanrows_shell::localization::{english, fill, strings, translate_message};
use leanrows_shell::places::{ResumeGate, ViewPlace};
use leanrows_shell::platform::portable_platform;
use leanrows_shell::scroll::ShownRows;
use leanrows_shell::sorting::next_header_sort;
use leanrows_shell::worker::{QueryDirection, Worker, WorkerEvent, WorkerResult, WorkerSortState};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{ClassType, MainThreadOnly, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSPasteboard, NSPasteboardTypeString,
    NSSearchField, NSText, NSTextField, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTabbingMode,
};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

use crate::grid_view::GridView;
use crate::status_words::{self, failed};
use crate::viewport::{CachedRange, pending_after_answer, viewport_request};

const TOP_BAR: f64 = 40.0;
const STATUS_BAR: f64 = 24.0;
const FIELD_HEIGHT: f64 = 24.0;
const FIND_WIDTH: f64 = 240.0;
const GOTO_WIDTH: f64 = 110.0;
const TABBING_IDENTIFIER: &str = "io.github.abooodbah.LeanRows.document";

/// A file's separator, encoding and sheet, as the File menu shows them.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileChoices {
    pub separator: Option<DocumentSeparator>,
    pub encoding: Option<DocumentEncoding>,
    /// The shown sheet's place among the shown sheets, and their number.
    pub sheets: Option<(usize, usize)>,
}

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
    /// The search this window runs: the same text moves through its
    /// matches, a new text starts a new search.
    pub active_find: Option<ActiveFind>,
    /// The find match last scrolled to. Every event repeats the current
    /// match; it is revealed only when it changes, as on Windows.
    revealed: Option<RevealedMatch>,
    /// The file's columns, as the worker last reported them.
    layout: Option<UiColumnLayout>,
    /// Hidden data columns; the status strip names them.
    pub hidden: HiddenColumns,
    /// The latest worker event, for the status strip in another language.
    latest: Option<WorkerEvent>,
    /// The display row the last find or go-to landed on.
    pub active_row: Option<u64>,
    pub last_error: Option<String>,
    /// The remembered places' store, if this run keeps one.
    pub places: Option<PathBuf>,
    /// Whether the view may still move to the remembered place.
    resume: ResumeGate,
    /// Where the app itself moved the view, until the grid reports it.
    placed: Option<ViewPlace>,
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
            active_find: None,
            revealed: None,
            layout: None,
            hidden: HiddenColumns::NONE,
            latest: None,
            active_row: None,
            last_error: None,
            places: None,
            resume: ResumeGate::default(),
            placed: None,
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
            if let Some(places) = &self.places {
                worker.keep_places_in(places.clone());
            }
            self.worker = Some(worker);
        }
        self.submit(path, None);
        Ok(())
    }

    /// Opens this window's file again with `choices`: a new snapshot, every
    /// column shown, the file's order, no search, as GTK's `reopen`.
    pub fn reopen(&mut self, choices: OpenChoices) {
        if let Some(path) = self.path.clone() {
            self.submit(&path, Some(choices));
        }
    }

    /// Without `choices` the file opens where the reader stopped.
    fn submit(&mut self, path: &Path, choices: Option<OpenChoices>) {
        let Some(worker) = &self.worker else {
            return;
        };
        self.serial = match choices {
            Some(choices) => worker.submit_path_choices(path.to_path_buf(), choices),
            None => worker.submit_path_resuming(path.to_path_buf()),
        };
        self.resume = ResumeGate::default();
        self.placed = None;
        self.path = Some(path.to_path_buf());
        self.cached = CachedRange::default();
        self.pending = None;
        self.rows = 0;
        self.data_columns = 0;
        self.scan_complete = false;
        self.sort = None;
        self.active_find = None;
        self.revealed = None;
        self.layout = None;
        self.hidden = HiddenColumns::NONE;
        self.latest = None;
        self.active_row = None;
        self.grid.set_view(0, ColumnView::EMPTY);
        self.grid.set_cache(Arc::default());
        self.grid.set_active_row(None);
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.window.setTitle(&NSString::from_str(&name));
        self.grid.set_accessibility_name(&name);
        self.set_status(strings().status_opening);
    }

    pub fn set_status(&self, text: &str) {
        self.status.setStringValue(&NSString::from_str(text));
    }

    /// Shows `event` in the status strip: what the Windows and GTK strips
    /// say, with Cancel sort where this app offers it.
    fn show_event_status(&self, event: &WorkerEvent) {
        self.set_status(&status_words::event_status(
            event,
            self.active_find.as_ref(),
            self.hidden,
        ));
    }

    /// Applies one worker event and keeps it as the latest. Stale events
    /// are ignored.
    pub fn apply(&mut self, event: WorkerEvent) -> EventOutcome {
        let mut outcome = EventOutcome::default();
        if event.serial != self.serial {
            return outcome;
        }
        self.show_event_status(&event);
        if let WorkerResult::Failed { message } = &event.result {
            self.last_error = Some(translate_message(message));
            self.latest = Some(event);
            outcome.failed = true;
            return outcome;
        }
        if let Some(columns) = event.columns {
            self.layout = Some(columns);
            self.data_columns = usize::from(columns.data_columns());
        }
        let follows_end = self.grid.visible_rows().is_some_and(|(first, last)| {
            let shown = ShownRows {
                read_to_end: self.scan_complete,
                first,
                last,
                rows: self.rows,
            };
            shown.follows_to(event.progress.available_rows)
        });
        self.rows = event.progress.available_rows;
        self.grid.set_view(self.rows, self.column_view());
        self.grid.set_cache(Arc::clone(&event.cache));
        if follows_end {
            self.grid.scroll_to_row(self.rows.saturating_sub(1));
        }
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
        self.show_resumed(event.resumed);
        // A go-to answer is sent once; the current find match is repeated
        // in every event and revealed only when it changes.
        if let Some(rank) = event.reveal_rank {
            self.reveal(rank);
        }
        if let Some(found) = query_match_to_reveal(&event, self.active_find.as_ref())
            && self.revealed != Some(found)
        {
            self.revealed = Some(found);
            self.reveal(found.absolute_row);
        }
        self.latest = Some(event);
        outcome
    }

    /// The status strip's text now.
    #[must_use]
    pub fn status_text(&self) -> String {
        self.status.stringValue().to_string()
    }

    fn apply_sort(&mut self, sort: WorkerSortState) {
        // A new order moves every row: the mark and the last match go, and
        // the view starts at the top, as on Windows.
        let previous = self.sort.as_ref().and_then(|sort| sort.committed);
        if sort.phase == SortPhase::Complete && sort.committed != previous {
            self.active_row = None;
            self.revealed = None;
            self.grid.set_active_row(None);
            self.placed = Some(ViewPlace::default());
            self.grid.scroll_to_row(0);
        }
        self.grid.set_sort(sort.committed);
        self.sort = Some(sort);
    }

    /// Moves to `resumed`, the place the reader stopped at, when the view was
    /// not moved there yet and the reader has not moved, sorted or searched.
    fn show_resumed(&mut self, resumed: Option<ViewPlace>) {
        let moved = self.active_row.is_some()
            || self.sort.is_some()
            || self.active_find.is_some()
            || self.grid.place().unwrap_or_default() != ViewPlace::default();
        if moved {
            self.resume.reader_moved();
        }
        if let Some(place) = self.resume.take(resumed) {
            self.placed = Some(place);
            self.grid.show_place(place);
        }
    }

    /// Tells the worker what the grid shows after the reader moved it. A
    /// sorted view is not a place in the file.
    pub fn note_view(&mut self) {
        let Some(place) = self.grid.place() else {
            return;
        };
        let sorted = self
            .sort
            .as_ref()
            .is_some_and(|sort| sort.committed.is_some());
        if self.placed.take() == Some(place) || self.latest.is_none() || sorted {
            return;
        }
        if place != ViewPlace::default() {
            self.resume.reader_moved();
        }
        if let Some(worker) = &self.worker {
            worker.note_view(self.serial, place);
        }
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
        if let Some(request) = next_header_sort(current, column) {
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
        self.set_status(status_words::sort_preparing());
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
            self.set_status(&failed(strings().status_copy_failed, &english().copy_range));
            return;
        };
        let text = match self.grid.row_text(row) {
            Ok(text) => text,
            Err(error) => {
                self.set_status(&failed(strings().status_copy_failed, &error));
                return;
            }
        };
        if text.len() > MAX_COPY_BYTES {
            self.set_status(&status_words::copy_too_large());
            return;
        }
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
    /// Reads the file again with the same sheet, and the separator and
    /// encoding the reader chose, as F5 does on Windows.
    pub fn reload(&mut self) {
        let event = self.latest.as_ref();
        let choices = reload_choices(
            event.and_then(|event| event.sheets.as_deref()),
            event.and_then(|event| event.separator),
            event.and_then(|event| event.encoding),
        );
        self.reopen(choices);
    }

    /// Separator menu: opens the file again with `chosen`.
    pub fn choose_separator(&mut self, chosen: Separator) {
        let event = self.latest.as_ref();
        if let Some(choices) =
            event.and_then(|event| separator_choices(event.separator, event.encoding, chosen))
        {
            self.reopen(choices);
        }
    }

    /// Encoding menu: opens the file again with `chosen`.
    pub fn choose_encoding(&mut self, chosen: TextEncoding) {
        let event = self.latest.as_ref();
        if let Some(choices) =
            event.and_then(|event| encoding_choices(event.separator, event.encoding, chosen))
        {
            self.reopen(choices);
        }
    }

    /// Next sheet, or Previous sheet, of a workbook.
    pub fn switch_sheet(&mut self, forward: bool) {
        let sheets = self
            .latest
            .as_ref()
            .and_then(|event| event.sheets.as_deref());
        if let Some(choices) = sheet_choices(sheets, forward) {
            self.reopen(choices);
        }
    }

    /// Whether Next and Previous sheet would open another sheet: the file
    /// is a workbook with more than one shown sheet, by the shared rule
    /// that [`Doc::switch_sheet`] follows.
    #[must_use]
    pub fn can_switch_sheet(&self) -> bool {
        self.latest
            .as_ref()
            .and_then(|event| event.sheets.as_deref())
            .is_some_and(|sheets| sheets.adjacent(true).is_some())
    }

    /// Whether a text field of this window, Find or Go to row, has the
    /// keyboard: its field editor is the first responder.
    #[must_use]
    pub fn text_field_has_keyboard(&self) -> bool {
        self.window
            .firstResponder()
            .is_some_and(|responder| responder.isKindOfClass(NSText::class()))
    }

    /// The separator, encoding and sheets of the file as the worker last
    /// reported them, for the File menu's check marks.
    #[must_use]
    pub fn choices(&self) -> FileChoices {
        let event = self.latest.as_ref();
        FileChoices {
            separator: event.and_then(|event| event.separator),
            encoding: event.and_then(|event| event.encoding),
            sheets: event
                .and_then(|event| event.sheets.as_deref())
                .and_then(|sheets| Some((sheets.position()?, sheets.choices.len()))),
        }
    }

    /// Puts the text the shell's current language gives back in place.
    pub fn relabel(&self) {
        self.find
            .setPlaceholderString(Some(&NSString::from_str(strings().find_cue)));
        self.goto
            .setPlaceholderString(Some(&NSString::from_str(&field_cue(strings().goto_label))));
        if let Some(event) = &self.latest {
            self.show_event_status(event);
        }
    }

    pub fn cancel_sort(&self) {
        if let Some(worker) = &self.worker {
            worker.cancel_sort();
        }
    }

    /// The stored matches of this window's search once it has finished.
    #[must_use]
    pub fn finished_search_hits(&self) -> Option<u64> {
        let active = self.active_find.as_ref()?;
        let query = self.latest.as_ref()?.query.as_ref()?;
        (query.query_serial == active.query_serial
            && query.phase == leanrows_shell::worker::WorkerQueryPhase::Complete)
            .then_some(query.stored_hits)
    }

    /// The file's columns as the grid shows them now.
    #[must_use]
    pub fn column_view(&self) -> ColumnView {
        ColumnView::new(
            self.layout,
            self.hidden,
            self.sort.as_ref().and_then(|sort| sort.committed),
        )
    }

    /// Hides data column `column` (counted from 1) from this window's view,
    /// as the Windows and GTK header menus do. The worker stops decoding it.
    pub fn hide_column(&mut self, column: usize) {
        let view = self.column_view();
        let mut hidden = self.hidden;
        let status = match view.kind {
            None => translate_message(english().column_open_first),
            Some(_) if !hidden.hide(column, view.data_columns) => {
                translate_message(hide_refusal(self.hidden, view.data_columns, column))
            }
            Some(kind) => {
                self.hidden = hidden;
                if let Some(worker) = &self.worker {
                    worker.set_hidden_columns(hidden);
                }
                let sorted_by_it = view.sorted.is_some_and(|sort| sort.column + 1 == column);
                hidden_status(&column_title(kind, column), sorted_by_it)
            }
        };
        self.show_columns();
        self.set_status(&status);
    }

    /// Shows every column again. Rows fetched while columns were hidden do
    /// not hold them, so they are asked for again.
    pub fn show_all_columns(&mut self) {
        let status = if self.hidden.is_empty() {
            strings().column_all_shown.to_owned()
        } else {
            self.hidden = HiddenColumns::NONE;
            if let Some(worker) = &self.worker {
                worker.set_hidden_columns(HiddenColumns::NONE);
            }
            let skipped = self
                .latest
                .as_ref()
                .is_some_and(|event| !event.cache.skipped().is_empty());
            if skipped {
                self.cached = CachedRange::default();
                self.pending = None;
            }
            fill(
                strings().column_showing_all,
                &[("count", &self.column_view().data_columns)],
            )
        };
        self.show_columns();
        self.set_status(&status);
    }

    /// Gives the grid this window's columns and asks for missing rows.
    fn show_columns(&mut self) {
        self.grid.set_view(self.rows, self.column_view());
        self.ensure_viewport();
    }

    /// Starts a new search for the find field's text, or moves to the next
    /// or previous match of the current one, with the shared limits and
    /// status words. `case_sensitive` is the Match case setting; changing it
    /// starts a new search.
    pub fn find(&mut self, direction: QueryDirection, case_sensitive: bool) {
        let template = match direction {
            QueryDirection::Next => strings().status_find_next_failed,
            QueryDirection::Previous => strings().status_find_previous_failed,
        };
        match self.start_or_navigate_find(direction, case_sensitive) {
            Ok(status) => self.set_status(&status),
            Err(error) => self.set_status(&failed(template, &error)),
        }
    }

    fn start_or_navigate_find(
        &mut self,
        direction: QueryDirection,
        case_sensitive: bool,
    ) -> Result<String, String> {
        let text = self.find.stringValue().to_string();
        if text.is_empty() {
            return Err(english().find_empty.to_owned());
        }
        if text.encode_utf16().count() >= MAX_FIND_UTF16_UNITS {
            return Err(english().find_too_long.to_owned());
        }
        let needle = text.into_bytes();
        let worker = self
            .worker
            .as_ref()
            .ok_or_else(|| english().find_no_document.to_owned())?;
        if let Some(active) = self
            .active_find
            .as_ref()
            .filter(|active| active.needle == needle && active.case_sensitive == case_sensitive)
        {
            if !worker.navigate_query(self.serial, active.query_serial, direction) {
                return Err("the query navigation request was rejected".to_owned());
            }
            self.revealed = None;
            return Ok(find_requested(direction, case_sensitive));
        }
        let query_serial = worker
            .start_query(self.serial, needle.clone(), case_sensitive)
            .ok_or("the document search request was rejected")?;
        self.active_find = Some(ActiveFind {
            query_serial,
            needle,
            case_sensitive,
        });
        self.revealed = None;
        Ok(fill(
            strings().find_started,
            &[("mode", &query_mode_description(case_sensitive))],
        ))
    }

    /// Goes to the row the go-to field names, counted from 1 as the Row
    /// column shows, by the shared row number rule. In a sorted view that
    /// is the file's row, as on Windows.
    pub fn go_to(&mut self) {
        match self.go_to_row() {
            Ok(()) => {
                self.window.makeFirstResponder(Some(&self.grid));
            }
            Err(message) => self.set_status(&message),
        }
    }

    fn go_to_row(&mut self) -> Result<(), String> {
        let text = self.goto.stringValue().to_string();
        let units: Vec<u16> = text.trim().encode_utf16().collect();
        let row = parse_one_based_row(&units).map_err(String::from)?;
        if row >= self.rows {
            return Err(fill(
                strings().status_row_not_indexed,
                &[("row", &row.saturating_add(1)), ("total", &self.rows)],
            ));
        }
        let sorted = self
            .sort
            .as_ref()
            .is_some_and(|sort| sort.committed.is_some());
        if !sorted {
            self.reveal(row);
            return Ok(());
        }
        let worker = self
            .worker
            .as_ref()
            .ok_or_else(|| english().find_no_document.to_owned())?;
        if worker.request_source_row(self.serial, row) {
            Ok(())
        } else {
            Err(failed(
                strings().status_goto_failed,
                &"the go-to request was rejected",
            ))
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
