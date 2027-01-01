//! Showing what other programs do to a text file while it is open: rows that
//! are added, and a file that is written anew.
//!
//! A sorted view stays as it is: its order is of the rows it was made from.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use super::{
    ActiveDocument, WorkerPhase, WorkerRuntime, current_document_phase, emit_active, fail_query,
};
use crate::document_engine::{
    DocumentEngine, DocumentEngineError, MAX_VIEWPORT_ROWS, OpenChoices, SourceUpdate,
};
use crate::localization::{english, fill};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// How often a file that changed lately is looked at.
const BUSY_INTERVAL: Duration = Duration::from_millis(500);
/// How often any other open file is looked at.
const QUIET_INTERVAL: Duration = Duration::from_secs(2);
/// How long after a change a file counts as changed lately.
const BUSY_TIME: Duration = Duration::from_secs(30);

/// A file's size and time of change; `None` when there is no file.
type Seen = Option<(u64, Option<SystemTime>)>;

pub(super) struct Follow {
    choices: OpenChoices,
    next: Instant,
    changed_at: Option<Instant>,
    /// The file is not the one that was opened any more. It is opened again
    /// once it looks the same twice, so not in the middle of a save.
    lost: Option<Lost>,
    /// The scan runs over a changed file. Its rows are shown at the end of
    /// it; the ones up to this row are shown already and have not changed.
    rows_before: Option<u64>,
}

#[derive(Default)]
struct Lost {
    seen: Option<Seen>,
    told: bool,
}

impl Follow {
    pub(super) fn new(choices: OpenChoices) -> Self {
        Self {
            choices,
            next: Instant::now() + BUSY_INTERVAL,
            changed_at: None,
            lost: None,
            rows_before: None,
        }
    }

    fn changed(&mut self) {
        self.changed_at = Some(Instant::now());
        self.wait();
    }

    fn wait(&mut self) {
        let busy =
            self.lost.is_some() || self.changed_at.is_some_and(|at| at.elapsed() < BUSY_TIME);
        self.next = Instant::now() + if busy { BUSY_INTERVAL } else { QUIET_INTERVAL };
    }
}

fn look(path: &Path) -> Seen {
    fs::metadata(path)
        .ok()
        .map(|metadata| (metadata.len(), metadata.modified().ok()))
}

impl ActiveDocument {
    /// When to look at the file again, once there is nothing else to do.
    pub(super) fn follow_at(&self) -> Option<Instant> {
        (self.scan_complete && self.follows()).then_some(self.follow.next)
    }

    /// Whether the scan runs over a file that changed while it was open.
    pub(super) const fn rescans(&self) -> bool {
        self.follow.rows_before.is_some()
    }

    fn follows(&self) -> bool {
        self.engine.can_follow() && self.order.is_none() && self.sort.is_none()
    }

    /// Whether an engine error only means that the file changed, so that it
    /// is opened again instead of reported. The rows shown stay until then.
    pub(super) fn takes_source_loss(&mut self) -> bool {
        if !self.follows() || !self.engine.source_failed() {
            return false;
        }
        self.scan_complete = true;
        if self.follow.lost.is_none() {
            self.follow.lost = Some(Lost::default());
            self.follow.changed();
        }
        true
    }

    /// The end of a scan over a changed file: reads the shown rows again if
    /// they can be different now.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when the rows cannot be read.
    pub(super) fn finish_following(
        &mut self,
        runtime: &WorkerRuntime,
        generation: leanrows_core::CancellationGeneration,
    ) -> Result<(), DocumentEngineError> {
        let Some(before) = self.follow.rows_before else {
            return Ok(());
        };
        let rows = self.engine.progress().row_count();
        let end = self
            .cache
            .first_row
            .saturating_add(u64::from(self.cache.row_count));
        // The last row may have been half written.
        if self.order.is_none() && (end >= before || end > rows) {
            let page = u64::try_from(MAX_VIEWPORT_ROWS).unwrap_or(0);
            let first = if self.cache.first_row < rows {
                self.cache.first_row
            } else {
                rows.saturating_sub(page)
            };
            super::resume::show(runtime, self, first, generation)?;
        }
        self.follow.rows_before = None;
        self.resume.only_known_rows(&self.cache);
        Ok(())
    }
}

/// Looks at the file when it is time to. Returns false once the window is
/// gone.
pub(super) fn follow_source(runtime: &WorkerRuntime, document: &mut ActiveDocument) -> bool {
    if document.follow_at().is_none_or(|at| at > Instant::now()) {
        return true;
    }
    if document.follow.lost.is_none() {
        let before = document.engine.progress().row_count();
        match document.engine.follow() {
            Ok(SourceUpdate::Grew) => {
                document.follow.changed();
                document.follow.rows_before = Some(before);
                document.scan_complete = false;
                return true;
            }
            Ok(SourceUpdate::Reopen) => document.follow.lost = Some(Lost::default()),
            Err(_) if document.takes_source_loss() => {}
            // An error here is passing trouble, such as a full handle table:
            // look again later.
            Ok(SourceUpdate::Unchanged) | Err(_) => {
                document.follow.wait();
                return true;
            }
        }
    }
    reopen(runtime, document)
}

fn reopen(runtime: &WorkerRuntime, document: &mut ActiveDocument) -> bool {
    let seen = look(&document.path);
    document.follow.wait();
    let Some(lost) = document.follow.lost.as_mut() else {
        return true;
    };
    if lost.seen != Some(seen) {
        lost.seen = Some(seen);
        return true;
    }
    let generation = runtime.cancellation.snapshot();
    let opened = DocumentEngine::open_without_rows(
        &document.path,
        document.follow.choices,
        runtime.cell_encoding,
        Arc::clone(&runtime.platform),
        &runtime.cancellation,
        generation,
    );
    let engine = match opened {
        Ok(engine) => engine,
        Err(DocumentEngineError::Cancelled) => return true,
        Err(error) => {
            // Said once. A file that comes back is shown again.
            if std::mem::replace(&mut lost.told, true) {
                return true;
            }
            return emit_active(
                runtime,
                document,
                WorkerPhase::Failed,
                Some(error.to_string()),
            );
        }
    };
    document.engine = engine;
    document.follow.lost = None;
    document.follow.rows_before = Some(0);
    document.follow.changed();
    document.scan_complete = false;
    runtime
        .active_serial
        .store(document.serial, Ordering::Release);
    if let Some(query) = document.query.as_mut() {
        // Its matches are of the old file. Find next searches the new one.
        fail_query(
            query,
            fill(
                english().search_source_changed,
                &[("error", &DocumentEngineError::SourceIntegrityLost)],
            ),
        );
        return emit_active(runtime, document, current_document_phase(document), None);
    }
    true
}
