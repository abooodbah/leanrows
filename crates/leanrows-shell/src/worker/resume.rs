//! Opening a file where the reader stopped, and saving where they are.

use std::time::{Duration, Instant};

use leanrows_core::{CancellationGeneration, Checkpoint};

use super::{ActiveDocument, CacheState, OpenCommand, WorkerRuntime, convert_cache};
use crate::document_engine::{
    DocumentEngine, DocumentEngineError, MAX_VIEWPORT_ROWS, UiRowSnapshot,
};
use crate::places::{self, Place, ViewPlace};
use std::sync::Arc;

/// How long the view rests before it is saved. Closing saves at once.
pub(super) const SAVE_DELAY: Duration = Duration::from_millis(400);

/// How long opening may look for the place before the first rows show: about
/// one frame. Later it shows the top and the scan finds the place.
const FIND_TIME: Duration = Duration::from_millis(15);

/// Rows read above the place, so a view that ends earlier has its rows too.
const ROWS_ABOVE: u64 = 32;

/// The view of a window, from [`super::Worker::note_view`].
#[derive(Clone, Copy, Debug)]
pub(super) struct ViewCommand {
    pub serial: u64,
    pub view: ViewPlace,
    /// [`places::times_forgotten`] when the window showed it.
    pub noted: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct UnsavedView {
    view: ViewPlace,
    noted: u64,
    save_at: Instant,
}

impl UnsavedView {
    pub(super) fn now(view: ViewPlace) -> Self {
        Self {
            view,
            noted: places::times_forgotten(),
            save_at: Instant::now() + SAVE_DELAY,
        }
    }
}

/// What is left to do to show an open file where the reader stopped.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Resume {
    /// The place, until the scan reaches it.
    wanted: Option<ViewPlace>,
    /// The place, once its rows can be shown.
    view: Option<ViewPlace>,
    /// The rows known to exist while the scan is behind an anchor.
    known_rows: u64,
}

impl Resume {
    pub(super) const fn view(&self) -> Option<ViewPlace> {
        self.view
    }

    pub(super) const fn known_rows(&self) -> u64 {
        self.known_rows
    }

    /// Forgets rows that were known before the file changed.
    pub(super) fn only_known_rows(&mut self, cache: &CacheState) {
        self.known_rows = 0;
        self.grow_known_rows(cache);
    }

    /// Remembers that the rows of `cache` exist.
    pub(super) fn grow_known_rows(&mut self, cache: &CacheState) {
        let end = cache.first_row.saturating_add(u64::from(cache.row_count));
        self.known_rows = self.known_rows.max(end);
    }
}

/// Opens the command's file and reads its first rows to show: those at the
/// remembered place when it is found at once, else the top.
pub(super) fn open(
    runtime: &WorkerRuntime,
    command: &OpenCommand,
) -> Result<(DocumentEngine, UiRowSnapshot, Resume), DocumentEngineError> {
    let mut engine = DocumentEngine::open_without_rows(
        &command.path,
        command.choices,
        runtime.cell_encoding,
        Arc::clone(&runtime.platform),
        &runtime.cancellation,
        command.generation,
    )?;
    let mut resume = Resume::default();
    let place = runtime
        .places_file
        .get()
        .filter(|_| command.resume)
        .and_then(|file| places::find(file, engine.key()));
    if let Some(place) = place
        && choose_sheet(&mut engine, place.sheet)?
    {
        let view = ViewPlace {
            row: place.row,
            column: usize::try_from(place.column).unwrap_or(0),
        };
        if view.row > 0 {
            let anchor = Checkpoint::new(place.anchor_row, place.anchor_offset);
            engine.use_anchor(anchor, place.evidence);
        }
        let until = Instant::now() + FIND_TIME;
        while !engine.reaches(view.row) && Instant::now() < until {
            engine.scan_step(&runtime.cancellation, command.generation)?;
        }
        if engine.reaches(view.row) {
            let (snapshot, view) = rows_at(runtime, &engine, view, command.generation)?;
            resume.view = view;
            return Ok((engine, snapshot, resume));
        }
        resume.wanted = Some(view);
    }
    let snapshot = engine.snapshot(0, &runtime.cancellation, command.generation)?;
    Ok((engine, snapshot, resume))
}

/// Whether the place's sheet is shown now. A text file's place has none.
fn choose_sheet(engine: &mut DocumentEngine, sheet: u64) -> Result<bool, DocumentEngineError> {
    match (engine.sheets().is_some(), sheet.checked_sub(1)) {
        (false, None) => Ok(true),
        (true, Some(index)) => match usize::try_from(index) {
            Ok(index) => engine.choose_sheet(index),
            Err(_) => Ok(false),
        },
        _ => Ok(false),
    }
}

/// The rows around `view`, and the view with its row moved up to the last
/// one when the file is shorter now. There is no view in an empty file.
fn rows_at(
    runtime: &WorkerRuntime,
    engine: &DocumentEngine,
    mut view: ViewPlace,
    generation: CancellationGeneration,
) -> Result<(UiRowSnapshot, Option<ViewPlace>), DocumentEngineError> {
    let progress = engine.progress();
    if progress.is_complete() {
        view.row = view.row.min(progress.row_count().saturating_sub(1));
    }
    let read = |row| engine.snapshot(row, &runtime.cancellation, generation);
    let first_row = view.row.saturating_sub(ROWS_ABOVE);
    let mut snapshot = read(first_row)?;
    let end = first_row.saturating_add(u64::try_from(snapshot.len()).unwrap_or(0));
    if snapshot.reached_eof() {
        // The window's last page can start well above the place.
        let page = end.saturating_sub(MAX_VIEWPORT_ROWS as u64);
        if page < first_row && engine.reaches(page) {
            snapshot = read(page)?;
        }
        view.row = view.row.min(end.saturating_sub(1));
    }
    let shown = !snapshot.is_empty();
    Ok((snapshot, shown.then_some(view)))
}

/// After a scan step: checks a used anchor, finds the place that was not
/// reached at the start, and reads the viewport that waited. Returns whether
/// the window has something new to show.
pub(super) fn follow_scan(
    runtime: &WorkerRuntime,
    document: &mut ActiveDocument,
    generation: CancellationGeneration,
) -> Result<bool, DocumentEngineError> {
    let mut changed = false;
    if document.engine.has_anchor()
        && !document
            .engine
            .check_anchor(&runtime.cancellation, generation)?
    {
        // The rows shown carry the numbers of another version of the file.
        document.resume.known_rows = 0;
        if document.order.is_none() && document.waiting.is_none() {
            let rows = document.engine.progress().row_count();
            let row = document.cache.first_row.min(rows.saturating_sub(1));
            show(runtime, document, row, generation)?;
            changed = true;
        }
    }
    if let Some(wanted) = document.resume.wanted
        && document.engine.reaches(wanted.row)
    {
        let progress = document.engine.progress();
        let last = progress.row_count().saturating_sub(1);
        document.resume.wanted = None;
        document.resume.view = Some(ViewPlace {
            row: wanted.row.min(last),
            ..wanted
        });
        changed = true;
    }
    if let Some(waiting) = document.waiting
        && !document.waits_for_scan(waiting.first_row)
    {
        if document.order.is_none() {
            show(runtime, document, waiting.first_row, generation)?;
            document.reveal_rank = waiting.source_row.then_some(waiting.first_row);
            changed = true;
        }
        document.waiting = None;
    }
    Ok(changed)
}

pub(super) fn show(
    runtime: &WorkerRuntime,
    document: &mut ActiveDocument,
    row: u64,
    generation: CancellationGeneration,
) -> Result<(), DocumentEngineError> {
    runtime.apply_hidden_columns(&mut document.engine);
    let snapshot = document
        .engine
        .snapshot(row, &runtime.cancellation, generation)?;
    if let Ok(mut cache) = convert_cache(snapshot)
        && let Some(columns) = document.cache.columns.grow(cache.columns)
    {
        cache.columns = columns;
        document.cache = cache;
        document.resume.grow_known_rows(&document.cache);
    }
    Ok(())
}

impl ActiveDocument {
    /// Whether `row` lies between the scan and an anchor below it. Reading
    /// it now would scan up to it a second time.
    pub(super) fn waits_for_scan(&self, row: u64) -> bool {
        self.engine.has_anchor() && !self.engine.reaches(row)
    }

    pub(super) fn save_at(&self) -> Option<Instant> {
        self.unsaved.map(|unsaved| unsaved.save_at)
    }

    /// Takes the window's newest view, to be saved once it rests.
    pub(super) fn take_view(&mut self, runtime: &WorkerRuntime) {
        let Some(command) = runtime.views.try_take() else {
            return;
        };
        // A sorted view's rows are not the file's. The top is where the
        // window waits while the place is still being looked for.
        let waits = self.resume.wanted.is_some() && command.view == ViewPlace::default();
        if command.serial == self.serial && self.order.is_none() && !waits {
            self.unsaved = Some(UnsavedView {
                noted: command.noted,
                ..UnsavedView::now(command.view)
            });
        }
    }

    /// Saves the last view, if there is one. The store is a convenience: a
    /// failed write leaves the last saved place and says nothing.
    pub(super) fn save_view(&mut self, runtime: &WorkerRuntime) {
        let (Some(unsaved), Some(file)) = (self.unsaved.take(), runtime.places_file.get()) else {
            return;
        };
        let above = u64::try_from(MAX_VIEWPORT_ROWS).unwrap_or(0);
        let (anchor, evidence) = self
            .engine
            .anchor_for(unsaved.view.row.saturating_sub(above))
            .unwrap_or((Checkpoint::new(0, 0), 0));
        let place = Place {
            sheet: self
                .sheets
                .as_ref()
                .map_or(0, |sheets| (sheets.current as u64).saturating_add(1)),
            row: unsaved.view.row,
            column: unsaved.view.column as u64,
            anchor_row: anchor.row(),
            anchor_offset: anchor.offset(),
            evidence,
        };
        let _ = places::save(file, self.engine.key(), place, unsaved.noted);
    }
}
