//! One bounded document worker with coalesced document, query, and event slots.

mod follow;
mod resume;
mod sorting;
use follow::{Follow, follow_source};
use resume::{Resume, UnsavedView, ViewCommand};
use sorting::{advance_sort, default_sort_directory, start_sort};

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use leanrows_core::{
    CancellationGeneration, CancellationToken, LiteralMatchMode, QueryError, QuerySession,
    QuerySessionConfig, QueryStepStatus, recover_stale_query_files,
};

use crate::AccessibleName;
use crate::columns::HiddenColumns;
use crate::document_engine::{
    CellEncoding, DocumentEncoding, DocumentEngine, DocumentEngineError, DocumentProgress,
    DocumentQuerySource, DocumentScanStatus, DocumentSeparator, OpenChoices, SheetChoice,
    UiColumnKind, UiColumnLayout, UiRowSnapshot,
};
use crate::mailbox::TimedTake;
use crate::places::{self, ViewPlace};
use crate::platform::{PlatformHooks, portable_platform};
use crate::sort_coordinator::{SortCoordinator, SortPermit};
use crate::{CachedRow, CoalescingMailbox, DisplayCell, ImmutableRowCache, SendOutcome};
use leanrows_core::{
    SortConfig, SortPhase, SortRequest, SortSession, SortedOrder, TextEncoding, XlsxSortSession,
};

const PROGRESS_EVENT_BYTES: u64 = 4 * 1_024 * 1_024;
/// The least time between two reports of the scan's progress. A scan can pass
/// [`PROGRESS_EVENT_BYTES`] faster than a window draws a report, and the
/// window would then have no idle moment until the scan ends.
const PROGRESS_EVENT_INTERVAL: Duration = Duration::from_millis(33);
const QUERY_READ_BYTES: usize = 64 * 1_024;
const QUERY_CANCELLATION_CHECK_BYTES: usize = 16 * 1_024;
const QUERY_PAGE_HITS: usize = 256;
const QUERY_SCRATCH_QUOTA_BYTES: u64 = 64 * 1_024 * 1_024;
const MAX_QUERY_MESSAGE_BYTES: usize = 256;
const QUERY_CACHE_DIRECTORY: &str = "query-cache";
const SORT_CACHE_DIRECTORY: &str = "sort-cache";
const QUERY_RECOVERY_LOCK: &str = ".recovery.lock";
const QUERY_ACTIVE_MARKER_PREFIX: &str = ".active-v1-";
const QUERY_ACTIVE_MARKER_SUFFIX: &str = ".lock";
const QUERY_MARKER_CREATE_ATTEMPTS: usize = 64;
#[cfg_attr(not(any(windows, unix)), allow(dead_code))]
const QUERY_STARTUP_LOCK_ATTEMPTS: usize = 1_000;
#[cfg_attr(not(any(windows, unix)), allow(dead_code))]
const QUERY_STARTUP_LOCK_RETRY: Duration = Duration::from_millis(5);
static NEXT_QUERY_ACTIVE_MARKER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct OpenCommand {
    path: PathBuf,
    choices: OpenChoices,
    /// Whether the file opens where the reader stopped.
    resume: bool,
    serial: u64,
    generation: CancellationGeneration,
}

/// The visible worksheets of an open workbook and the one shown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerSheets {
    pub choices: Vec<SheetChoice>,
    /// Workbook index of the shown sheet.
    pub current: usize,
}

impl WorkerSheets {
    /// Position of the shown sheet among the choices.
    #[must_use]
    pub fn position(&self) -> Option<usize> {
        self.choices
            .iter()
            .position(|choice| choice.index == self.current)
    }

    /// Workbook index of the next (or previous) visible sheet, wrapping.
    #[must_use]
    pub fn adjacent(&self, forward: bool) -> Option<usize> {
        let count = self.choices.len();
        if count < 2 {
            return None;
        }
        let position = self.position()?;
        let next = if forward {
            (position + 1) % count
        } else {
            (position + count - 1) % count
        };
        self.choices.get(next).map(|choice| choice.index)
    }
}

#[derive(Clone, Copy, Debug)]
struct ViewportCommand {
    serial: u64,
    first_row: u64,
    generation: CancellationGeneration,
    source_row: bool,
}

#[derive(Clone, Copy)]
struct SortCommand {
    document_serial: u64,
    serial: u64,
    request: Option<SortRequest>,
    generation: CancellationGeneration,
}

#[derive(Clone, Debug)]
pub struct WorkerSortState {
    pub serial: u64,
    pub request: Option<SortRequest>,
    pub committed: Option<SortRequest>,
    pub phase: SortPhase,
    pub scanned_bytes: u64,
    pub source_bytes: u64,
    pub error: Option<String>,
}

#[derive(Debug)]
enum QueryCommand {
    Start {
        document_serial: u64,
        query_serial: u64,
        needle: Vec<u8>,
        mode: LiteralMatchMode,
        generation: CancellationGeneration,
    },
    Navigate {
        document_serial: u64,
        query_serial: u64,
        direction: QueryDirection,
        generation: CancellationGeneration,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryDirection {
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkerQueryPhase {
    Searching,
    MatchReady,
    Complete,
    QuotaExceeded,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerQueryState {
    pub query_serial: u64,
    pub phase: WorkerQueryPhase,
    pub scanned_bytes: u64,
    pub source_bytes: u64,
    pub stored_hits: u64,
    pub active_hit_index: Option<u64>,
    pub active_row: Option<u64>,
    pub message: String,
}

impl WorkerQueryState {
    fn is_internally_consistent(&self) -> bool {
        let active_pair_matches = self.active_hit_index.is_some() == self.active_row.is_some();
        let active_hit_exists = self
            .active_hit_index
            .is_none_or(|index| index < self.stored_hits);
        let phase_matches = match self.phase {
            WorkerQueryPhase::MatchReady => self.active_hit_index.is_some(),
            WorkerQueryPhase::Searching
            | WorkerQueryPhase::Complete
            | WorkerQueryPhase::QuotaExceeded
            | WorkerQueryPhase::Failed => true,
        };
        self.query_serial != 0
            && self.scanned_bytes <= self.source_bytes
            && self.message.len() <= MAX_QUERY_MESSAGE_BYTES
            && active_pair_matches
            && active_hit_exists
            && phase_matches
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkerProgress {
    pub scanned_bytes: u64,
    pub source_bytes: u64,
    pub indexed_rows: u64,
    pub available_rows: u64,
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkerPhase {
    ViewportReady,
    Scanning,
    Complete,
    Failed,
}

#[derive(Debug)]
pub struct WorkerEvent {
    pub path: PathBuf,
    pub result: WorkerResult,
    pub serial: u64,
    pub cache: Arc<ImmutableRowCache>,
    pub cache_first_row: u64,
    pub cached_rows: u32,
    pub columns: Option<UiColumnLayout>,
    pub progress: WorkerProgress,
    pub phase: WorkerPhase,
    pub source_truncated_rows: u32,
    pub display_truncated_rows: u32,
    pub escaped_non_utf8_rows: u32,
    pub query: Option<WorkerQueryState>,
    pub sheets: Option<Arc<WorkerSheets>>,
    /// The separator a delimited document is read with, and how it was
    /// decided.
    pub separator: Option<DocumentSeparator>,
    /// The encoding a text document is read with, and how it was decided.
    pub encoding: Option<DocumentEncoding>,
    pub sort: Option<WorkerSortState>,
    pub reveal_rank: Option<u64>,
    pub query_rank: Option<u64>,
    /// Where the reader stopped the last time this file was open, once the
    /// rows there can be shown. Every later event of the file repeats it,
    /// since an event can replace one that was not read yet;
    /// [`crate::places::ResumeGate`] uses it once.
    pub resumed: Option<ViewPlace>,
}

impl WorkerEvent {
    fn is_internally_consistent(&self) -> bool {
        let counts_fit = self.source_truncated_rows <= self.cached_rows
            && self.display_truncated_rows <= self.cached_rows
            && self.escaped_non_utf8_rows <= self.cached_rows;
        let cache_anchor_exists =
            self.cached_rows == 0 || self.cache.contains_row(self.cache_first_row);
        let columns_match = match self.columns {
            Some(columns) => {
                let retained_cells = self
                    .cache
                    .cell_count(self.cache_first_row)
                    .unwrap_or(1)
                    .saturating_sub(1);
                columns.is_valid() && retained_cells <= usize::from(columns.data_columns())
            }
            None => self.cached_rows == 0,
        };
        let progress_is_ordered = self.progress.scanned_bytes <= self.progress.source_bytes
            && self.progress.indexed_rows <= self.progress.available_rows;
        let phase_matches = match self.phase {
            WorkerPhase::Complete => {
                self.progress.complete && matches!(&self.result, WorkerResult::Ready { .. })
            }
            WorkerPhase::ViewportReady | WorkerPhase::Scanning => {
                matches!(&self.result, WorkerResult::Ready { .. })
            }
            WorkerPhase::Failed => matches!(&self.result, WorkerResult::Failed { .. }),
        };
        let query_is_valid = self
            .query
            .as_ref()
            .is_none_or(WorkerQueryState::is_internally_consistent);
        counts_fit
            && cache_anchor_exists
            && columns_match
            && progress_is_ordered
            && phase_matches
            && query_is_valid
    }
}

#[derive(Debug)]
pub enum WorkerResult {
    Ready { size: u64 },
    Failed { message: String },
}

pub struct Worker {
    hidden_columns: Arc<AtomicU64>,
    sorts: Arc<CoalescingMailbox<SortCommand>>,
    sort_cancellation: Arc<CancellationToken>,
    coordinator: SortCoordinator,
    latest_sort_serial: Arc<AtomicU64>,
    opens: Arc<CoalescingMailbox<OpenCommand>>,
    viewports: Arc<CoalescingMailbox<ViewportCommand>>,
    queries: Arc<CoalescingMailbox<QueryCommand>>,
    views: Arc<CoalescingMailbox<ViewCommand>>,
    places_file: Arc<OnceLock<PathBuf>>,
    signals: Arc<CoalescingMailbox<()>>,
    events: Arc<CoalescingMailbox<WorkerEvent>>,
    cancellation: Arc<CancellationToken>,
    query_cancellation: Arc<CancellationToken>,
    latest_serial: Arc<AtomicU64>,
    active_serial: Arc<AtomicU64>,
    latest_query_serial: Arc<AtomicU64>,
    query_sequence: AtomicU64,
    query_active_marker: Option<QueryActiveMarker>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts a document worker using UTF-16 cell storage and default portable platform hooks.
    ///
    /// # Errors
    /// Returns an I/O error if preparing query scratch or spawning the worker thread fails.
    pub fn start(wake_ui: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        Self::start_with_platform(wake_ui, CellEncoding::Utf16, portable_platform())
    }

    /// Starts a document worker with explicit cell encoding and platform hooks.
    ///
    /// # Errors
    /// Returns an I/O error if preparing query scratch or spawning the worker thread fails.
    pub fn start_with_platform(
        wake_ui: Arc<dyn Fn() + Send + Sync>,
        cell_encoding: CellEncoding,
        platform: Arc<dyn PlatformHooks>,
    ) -> std::io::Result<Self> {
        let scratch = prepare_default_query_scratch()?;
        Self::start_with_query_scratch(
            wake_ui,
            cell_encoding,
            platform,
            scratch,
            QUERY_SCRATCH_QUOTA_BYTES,
        )
    }

    #[cfg(test)]
    fn start_for_query_test(
        wake_ui: Arc<dyn Fn() + Send + Sync>,
        scratch_directory: &Path,
        scratch_quota_bytes: u64,
    ) -> io::Result<Self> {
        Self::start_for_query_test_with_platform(
            wake_ui,
            scratch_directory,
            scratch_quota_bytes,
            portable_platform(),
        )
    }

    #[cfg(test)]
    fn start_for_query_test_with_platform(
        wake_ui: Arc<dyn Fn() + Send + Sync>,
        scratch_directory: &Path,
        scratch_quota_bytes: u64,
        platform: Arc<dyn PlatformHooks>,
    ) -> io::Result<Self> {
        let scratch = prepare_query_scratch(scratch_directory.to_path_buf())?;
        Self::start_with_query_scratch(
            wake_ui,
            CellEncoding::Utf16,
            platform,
            scratch,
            scratch_quota_bytes,
        )
    }

    fn start_with_query_scratch(
        wake_ui: Arc<dyn Fn() + Send + Sync>,
        cell_encoding: CellEncoding,
        platform: Arc<dyn PlatformHooks>,
        scratch: QueryScratchSetup,
        query_scratch_quota_bytes: u64,
    ) -> io::Result<Self> {
        let QueryScratchSetup {
            directory,
            active_marker,
        } = scratch;
        let opens = Arc::new(CoalescingMailbox::<OpenCommand>::new());
        let viewports = Arc::new(CoalescingMailbox::<ViewportCommand>::new());
        let queries = Arc::new(CoalescingMailbox::<QueryCommand>::new());
        let views = Arc::new(CoalescingMailbox::<ViewCommand>::new());
        let places_file = Arc::new(OnceLock::new());
        let signals = Arc::new(CoalescingMailbox::<()>::new());
        let events = Arc::new(CoalescingMailbox::<WorkerEvent>::new());
        let cancellation = Arc::new(CancellationToken::new());
        let query_cancellation = Arc::new(CancellationToken::new());
        let latest_serial = Arc::new(AtomicU64::new(0));
        let active_serial = Arc::new(AtomicU64::new(0));
        let latest_query_serial = Arc::new(AtomicU64::new(0));
        let sorts = Arc::new(CoalescingMailbox::new());
        let sort_cancellation = Arc::new(CancellationToken::new());
        let coordinator = SortCoordinator::shared();
        let latest_sort_serial = Arc::new(AtomicU64::new(0));
        let hidden_columns = Arc::new(AtomicU64::new(0));
        let runtime = WorkerRuntime {
            hidden_columns: Arc::clone(&hidden_columns),
            sorts: sorts.clone(),
            sort_cancellation: sort_cancellation.clone(),
            coordinator: coordinator.clone(),
            latest_sort_serial: latest_sort_serial.clone(),
            opens: Arc::clone(&opens),
            viewports: Arc::clone(&viewports),
            queries: Arc::clone(&queries),
            views: Arc::clone(&views),
            places_file: Arc::clone(&places_file),
            signals: Arc::clone(&signals),
            events: Arc::clone(&events),
            cancellation: Arc::clone(&cancellation),
            query_cancellation: Arc::clone(&query_cancellation),
            latest_serial: Arc::clone(&latest_serial),
            active_serial: Arc::clone(&active_serial),
            latest_query_serial: Arc::clone(&latest_query_serial),
            query_scratch_directory: directory,
            query_scratch_quota_bytes,
            cell_encoding,
            platform,
            wake_ui,
        };
        let thread = thread::Builder::new()
            .name(String::from("leanrows-document"))
            .spawn(move || run_worker(&runtime))?;
        Ok(Self {
            hidden_columns,
            sorts,
            sort_cancellation,
            coordinator,
            latest_sort_serial,
            opens,
            viewports,
            queries,
            views,
            places_file,
            signals,
            events,
            cancellation,
            query_cancellation,
            latest_serial,
            active_serial,
            latest_query_serial,
            query_sequence: AtomicU64::new(0),
            query_active_marker: Some(active_marker),
            thread: Some(thread),
        })
    }

    /// Cancels the current generation and coalesces this path over older opens.
    pub fn submit_path(&self, path: PathBuf) -> u64 {
        self.submit_path_choices(path, OpenChoices::default())
    }

    /// Like `submit_path`, with the reader's sheet or separator.
    pub fn submit_path_choices(&self, path: PathBuf, choices: OpenChoices) -> u64 {
        self.submit(path, choices, false)
    }

    /// Like `submit_path`, but opens the file where the reader stopped, when
    /// [`Self::keep_places_in`] named a store and it has a place. It is for
    /// a file the reader opens, not for one opened again with a choice.
    pub fn submit_path_resuming(&self, path: PathBuf) -> u64 {
        self.submit(path, OpenChoices::default(), true)
    }

    /// Names the store of remembered places. Without it this worker reads
    /// and saves none. Only the first call counts.
    pub fn keep_places_in(&self, file: PathBuf) {
        let _ = self.places_file.set(file);
    }

    /// Tells the worker what the window shows, in the file's own order. It
    /// is saved once the view rests, and when the file or the app closes.
    /// Views of another serial, and views while a sort is shown, are not
    /// used.
    pub fn note_view(&self, serial: u64, view: ViewPlace) {
        if self.places_file.get().is_none() || self.latest_serial.load(Ordering::Acquire) != serial
        {
            return;
        }
        let noted = places::times_forgotten();
        let command = ViewCommand {
            serial,
            view,
            noted,
        };
        if self.views.send(command).is_ok() {
            let _ = self.signals.send(());
        }
    }

    fn submit(&self, path: PathBuf, choices: OpenChoices, resume: bool) -> u64 {
        // Hidden columns belong to one opened file.
        self.hidden_columns.store(0, Ordering::Release);
        self.sort_cancellation.cancel();
        self.latest_sort_serial.store(0, Ordering::Release);
        let _ = self.sorts.try_take();
        let previous = self.latest_serial.fetch_add(1, Ordering::AcqRel);
        let serial = previous.wrapping_add(1);
        let generation = self.cancellation.cancel();
        self.active_serial.store(0, Ordering::Release);
        self.query_cancellation.cancel();
        self.latest_query_serial.store(0, Ordering::Release);
        let _ = self.viewports.try_take();
        let _ = self.queries.try_take();
        let _ = self.events.try_take();
        if self
            .opens
            .send(OpenCommand {
                path,
                choices,
                resume,
                serial,
                generation,
            })
            .is_ok()
        {
            let _ = self.signals.send(());
        }
        serial
    }

    /// Sets the data columns that later viewports leave empty. Set it before
    /// requesting the viewport that should use it.
    pub fn set_hidden_columns(&self, hidden: HiddenColumns) {
        self.hidden_columns.store(hidden.bits(), Ordering::Release);
    }

    /// Coalesces an absolute viewport request for the current document.
    ///
    /// Returns false without cancellation or I/O when the serial is stale.
    #[allow(dead_code)]
    pub fn request_viewport(&self, serial: u64, first_row: u64) -> bool {
        if self.latest_serial.load(Ordering::Acquire) != serial {
            return false;
        }
        let generation = self.cancellation.cancel();
        if self
            .viewports
            .send(ViewportCommand {
                serial,
                first_row,
                generation,
                source_row: false,
            })
            .is_err()
        {
            return false;
        }
        let _ = self.signals.send(());
        true
    }

    pub fn request_sort(&self, request: Option<SortRequest>) -> u64 {
        let serial = self.coordinator.request();
        let generation = self.sort_cancellation.cancel();
        self.latest_sort_serial.store(serial, Ordering::Release);
        let _ = self.sorts.send(SortCommand {
            document_serial: self.latest_serial.load(Ordering::Acquire),
            serial,
            request,
            generation,
        });
        let _ = self.signals.send(());
        serial
    }

    pub fn cancel_sort(&self) {
        self.sort_cancellation.cancel();
        let _ = self.signals.send(());
    }

    pub fn request_source_row(&self, serial: u64, row: u64) -> bool {
        if self.latest_serial.load(Ordering::Acquire) != serial {
            return false;
        }
        let generation = self.cancellation.cancel();
        let sent = self
            .viewports
            .send(ViewportCommand {
                serial,
                first_row: row,
                generation,
                source_row: true,
            })
            .is_ok();
        let _ = self.signals.send(());
        sent
    }

    /// Starts a bounded literal query for the current document snapshot.
    /// `needle` is the query as UTF-8 text; the worker writes it in the
    /// document's encoding.
    ///
    /// The returned nonzero serial identifies the query. A stale document
    /// serial is rejected without allocating, cancelling, or touching disk.
    pub fn start_query(
        &self,
        document_serial: u64,
        needle: Vec<u8>,
        case_sensitive: bool,
    ) -> Option<u64> {
        if self.latest_serial.load(Ordering::Acquire) != document_serial
            || self.active_serial.load(Ordering::Acquire) != document_serial
        {
            return None;
        }
        let query_serial = next_nonzero_serial(&self.query_sequence);
        let generation = self.query_cancellation.cancel();
        self.latest_query_serial
            .store(query_serial, Ordering::Release);
        let _ = self.events.try_take();
        let command = QueryCommand::Start {
            document_serial,
            query_serial,
            needle,
            mode: if case_sensitive {
                LiteralMatchMode::Exact
            } else {
                LiteralMatchMode::AsciiCaseInsensitive
            },
            generation,
        };
        if self.queries.send(command).is_err() {
            self.latest_query_serial.store(0, Ordering::Release);
            return None;
        }
        let _ = self.signals.send(());
        Some(query_serial)
    }

    /// Requests one demand-driven query navigation operation.
    ///
    /// Stale document and query serials are rejected before cancellation.
    pub fn navigate_query(
        &self,
        document_serial: u64,
        query_serial: u64,
        direction: QueryDirection,
    ) -> bool {
        if self.latest_serial.load(Ordering::Acquire) != document_serial
            || self.latest_query_serial.load(Ordering::Acquire) != query_serial
        {
            return false;
        }
        let generation = self.query_cancellation.cancel();
        let _ = self.events.try_take();
        if self
            .queries
            .send(QueryCommand::Navigate {
                document_serial,
                query_serial,
                direction,
                generation,
            })
            .is_err()
        {
            return false;
        }
        let _ = self.signals.send(());
        true
    }

    #[must_use]
    pub fn poll(&self) -> Option<WorkerEvent> {
        loop {
            let event = self.events.try_take()?;
            let latest_query = self.latest_query_serial.load(Ordering::Acquire);
            let query_is_current = match (latest_query, event.query.as_ref()) {
                (0, None) => true,
                (serial, Some(query)) => query.query_serial == serial,
                _ => false,
            };
            if event.serial == self.latest_serial.load(Ordering::Acquire) && query_is_current {
                if event
                    .sort
                    .as_ref()
                    .is_some_and(|s| s.serial != self.latest_sort_serial.load(Ordering::Acquire))
                {
                    continue;
                }
                debug_assert!(event.is_internally_consistent());
                return Some(event);
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.sort_cancellation.cancel();
        self.sorts.close();
        self.cancellation.cancel();
        self.query_cancellation.cancel();
        self.opens.close();
        self.viewports.close();
        self.queries.close();
        self.views.close();
        self.signals.close();
        self.events.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = self.query_active_marker.take();
    }
}

struct ActiveDocument {
    order: Option<SortedOrder>,
    sort: Option<ActiveSort>,
    sort_state: Option<WorkerSortState>,
    reveal_rank: Option<u64>,
    path: PathBuf,
    serial: u64,
    engine: DocumentEngine,
    cache: CacheState,
    scan_complete: bool,
    unreported_bytes: u64,
    /// When the window last heard how far the scan is.
    reported_at: Instant,
    query: Option<ActiveQuery>,
    sheets: Option<Arc<WorkerSheets>>,
    resume: Resume,
    /// The last view the window told of, until it is saved.
    unsaved: Option<UnsavedView>,
    /// A viewport the scan has not reached yet.
    waiting: Option<ViewportCommand>,
    follow: Follow,
}

struct ActiveQuery {
    serial: u64,
    generation: CancellationGeneration,
    /// What is searched for, as UTF-8 text, to search a changed file again.
    needle: Vec<u8>,
    mode: LiteralMatchMode,
    session: Option<QuerySession<DocumentQuerySource>>,
    demand_hit: Option<u64>,
    unreported_bytes: u64,
    state: WorkerQueryState,
}

struct ActiveSort {
    serial: u64,
    request: SortRequest,
    generation: CancellationGeneration,
    session: Option<sorting::SortWork>,
    source_memory: Option<leanrows_core::SortMemoryReservation>,
    permit: Option<SortPermit>,
    last_emit: std::time::Instant,
    source_check: sorting::SourceCheck,
}

struct CacheState {
    cache: Arc<ImmutableRowCache>,
    first_row: u64,
    row_count: u32,
    columns: UiColumnLayout,
    source_truncated_rows: u32,
    display_truncated_rows: u32,
    escaped_non_utf8_rows: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CacheConversionError {
    AllocationUnavailable,
    InvalidUtf16Cell,
    InconsistentColumns,
    TooManyRows,
}

impl fmt::Display for CacheConversionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("bounded UTF-16 row cache conversion failed")
    }
}

impl std::error::Error for CacheConversionError {}

struct WorkerRuntime {
    hidden_columns: Arc<AtomicU64>,
    sorts: Arc<CoalescingMailbox<SortCommand>>,
    sort_cancellation: Arc<CancellationToken>,
    coordinator: SortCoordinator,
    latest_sort_serial: Arc<AtomicU64>,
    opens: Arc<CoalescingMailbox<OpenCommand>>,
    viewports: Arc<CoalescingMailbox<ViewportCommand>>,
    queries: Arc<CoalescingMailbox<QueryCommand>>,
    views: Arc<CoalescingMailbox<ViewCommand>>,
    places_file: Arc<OnceLock<PathBuf>>,
    signals: Arc<CoalescingMailbox<()>>,
    events: Arc<CoalescingMailbox<WorkerEvent>>,
    cancellation: Arc<CancellationToken>,
    query_cancellation: Arc<CancellationToken>,
    latest_serial: Arc<AtomicU64>,
    active_serial: Arc<AtomicU64>,
    latest_query_serial: Arc<AtomicU64>,
    query_scratch_directory: PathBuf,
    query_scratch_quota_bytes: u64,
    cell_encoding: CellEncoding,
    platform: Arc<dyn PlatformHooks>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
}

impl WorkerRuntime {
    /// Gives the document the hidden columns the UI set last, before a
    /// viewport is built.
    fn apply_hidden_columns(&self, engine: &mut DocumentEngine) {
        engine.set_hidden_columns(HiddenColumns::from_bits(
            self.hidden_columns.load(Ordering::Acquire),
        ));
    }
}

fn run_worker(runtime: &WorkerRuntime) {
    // Clear sort data left by a crash here, off the UI thread. A failure only
    // affects sorting, which retries when asked.
    let _ = default_sort_directory();
    let mut active: Option<ActiveDocument> = None;
    loop {
        let wake_at = active.as_ref().and_then(|document| {
            [document.save_at(), document.follow_at()]
                .into_iter()
                .flatten()
                .min()
        });
        match runtime.signals.wait_take_until(wake_at) {
            TimedTake::Closed => break,
            TimedTake::TimedOut | TimedTake::Value(()) => {}
        }
        if !run_until_idle(runtime, &mut active) {
            break;
        }
    }
    if let Some(document) = active.as_mut() {
        document.take_view(runtime);
        document.save_view(runtime);
    }
}

/// Does the work there is. Returns false once the window is gone.
fn run_until_idle(runtime: &WorkerRuntime, active: &mut Option<ActiveDocument>) -> bool {
    loop {
        let _ = runtime.signals.try_take();
        if let Some(command) = runtime.opens.try_take() {
            if let Some(document) = active.as_mut() {
                document.take_view(runtime);
                document.save_view(runtime);
            }
            if !replace_document(runtime, active, command) {
                return false;
            }
            continue;
        }
        if let Some(request) = runtime.viewports.try_take() {
            if !apply_viewport_request(runtime, active.as_mut(), request) {
                return false;
            }
            continue;
        }
        if let Some(command) = runtime.queries.try_take() {
            if !apply_query_command(runtime, active.as_mut(), command) {
                return false;
            }
            continue;
        }
        if let Some(command) = runtime.sorts.try_take() {
            if let Some(document) = active.as_mut() {
                start_sort(runtime, document, command);
            }
            continue;
        }
        let Some(document) = active.as_mut() else {
            return true;
        };
        document.take_view(runtime);
        if document.save_at().is_some_and(|at| at <= Instant::now()) {
            document.save_view(runtime);
        }
        if document.sort.is_some() {
            advance_sort(runtime, document);
        }
        // A cancelled Find waits for the command that cancelled it (a new
        // Find, a navigation, another file) or for the drop. Stepping it
        // again would return cancelled again, and this loop would never
        // go back to waiting for a signal.
        if document.query.as_ref().is_some_and(|query| {
            query.demand_hit.is_some() && !runtime.query_cancellation.is_cancelled(query.generation)
        }) {
            if !advance_query_once(runtime, document) {
                return false;
            }
            continue;
        }
        if document.scan_complete {
            if document.sort.is_some() {
                continue;
            }
            if !follow_source(runtime, document) {
                return false;
            }
            if document.scan_complete {
                return true;
            }
            continue;
        }
        if !scan_once(runtime, document) {
            return false;
        }
    }
}

fn replace_document(
    runtime: &WorkerRuntime,
    active: &mut Option<ActiveDocument>,
    command: OpenCommand,
) -> bool {
    *active = None;
    let opened = match resume::open(runtime, &command) {
        Ok(opened) => opened,
        Err(DocumentEngineError::Cancelled) => return true,
        Err(error) => {
            return emit_failed_open(runtime, command.path, command.serial, error.to_string());
        }
    };
    let (engine, first_snapshot, resume) = opened;
    let cache = match convert_cache(first_snapshot) {
        Ok(cache) => cache,
        Err(error) => {
            return emit_failed_open(runtime, command.path, command.serial, error.to_string());
        }
    };
    let sheets = engine.sheets().map(|(choices, current)| {
        Arc::new(WorkerSheets {
            choices: choices.to_vec(),
            current,
        })
    });
    let mut document = ActiveDocument {
        order: None,
        sort: None,
        sort_state: None,
        reveal_rank: None,
        path: command.path,
        serial: command.serial,
        engine,
        cache,
        scan_complete: false,
        unreported_bytes: 0,
        reported_at: Instant::now(),
        query: None,
        sheets,
        resume,
        unsaved: None,
        waiting: None,
        follow: Follow::new(command.choices),
    };
    if !command.resume {
        // A reload or another choice starts at the top, and that is the
        // place from now on.
        document.unsaved = Some(UnsavedView::now(ViewPlace::default()));
    }
    document.resume.grow_known_rows(&document.cache);
    // A scan that looked for the place may be complete already. One more step
    // then says so, as after any other open.
    document.scan_complete = !command.resume && document.engine.progress().is_complete();
    runtime
        .active_serial
        .store(document.serial, Ordering::Release);
    let sent = emit_active(runtime, &document, WorkerPhase::ViewportReady, None);
    *active = Some(document);
    sent
}

fn apply_viewport_request(
    runtime: &WorkerRuntime,
    active: Option<&mut ActiveDocument>,
    mut request: ViewportCommand,
) -> bool {
    let Some(document) = active else {
        return true;
    };
    if document.serial != request.serial
        || runtime.latest_serial.load(Ordering::Acquire) != request.serial
    {
        return true;
    }
    document.reveal_rank = None;
    if request.source_row {
        if let Some(order) = &document.order {
            match order.rank_of(request.first_row) {
                Ok(rank) => request.first_row = rank,
                Err(e) => {
                    return emit_active(
                        runtime,
                        document,
                        WorkerPhase::Failed,
                        Some(e.to_string()),
                    );
                }
            }
        }
        document.reveal_rank = Some(request.first_row);
    }
    document.waiting = None;
    if document.order.is_none() && document.waits_for_scan(request.first_row) {
        document.reveal_rank = None;
        document.waiting = Some(request);
        return true;
    }
    runtime.apply_hidden_columns(&mut document.engine);
    let snapshot = match &document.order {
        Some(order) => document.engine.snapshot_ordered(
            order,
            request.first_row,
            &runtime.cancellation,
            request.generation,
        ),
        None => {
            document
                .engine
                .snapshot(request.first_row, &runtime.cancellation, request.generation)
        }
    };
    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(DocumentEngineError::Cancelled) => return true,
        Err(_) if document.takes_source_loss() => {
            // Shown when the file has been opened again.
            document.waiting = Some(request);
            return true;
        }
        Err(error) => {
            invalidate_query(runtime, document);
            return emit_active(
                runtime,
                document,
                WorkerPhase::Failed,
                Some(error.to_string()),
            );
        }
    };
    document.cache = match convert_cache(snapshot) {
        Ok(mut cache) => {
            let Some(columns) = document.cache.columns.grow(cache.columns) else {
                invalidate_query(runtime, document);
                return emit_active(
                    runtime,
                    document,
                    WorkerPhase::Failed,
                    Some(CacheConversionError::InconsistentColumns.to_string()),
                );
            };
            cache.columns = columns;
            cache
        }
        Err(error) => {
            invalidate_query(runtime, document);
            return emit_active(
                runtime,
                document,
                WorkerPhase::Failed,
                Some(error.to_string()),
            );
        }
    };
    document.resume.grow_known_rows(&document.cache);
    let sent = emit_active(runtime, document, WorkerPhase::ViewportReady, None);
    // The reveal goes out once, with the rows that contain it.
    document.reveal_rank = None;
    sent
}

fn apply_query_command(
    runtime: &WorkerRuntime,
    active: Option<&mut ActiveDocument>,
    command: QueryCommand,
) -> bool {
    let Some(document) = active else {
        return true;
    };
    match command {
        QueryCommand::Start {
            document_serial,
            query_serial,
            needle,
            mode,
            generation,
        } => start_document_query(
            runtime,
            document,
            document_serial,
            query_serial,
            &needle,
            mode,
            generation,
        ),
        QueryCommand::Navigate {
            document_serial,
            query_serial,
            direction,
            generation,
        } => navigate_document_query(
            runtime,
            document,
            document_serial,
            query_serial,
            direction,
            generation,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn start_document_query(
    runtime: &WorkerRuntime,
    document: &mut ActiveDocument,
    document_serial: u64,
    query_serial: u64,
    needle: &[u8],
    mode: LiteralMatchMode,
    generation: CancellationGeneration,
) -> bool {
    if document.serial != document_serial
        || runtime.latest_serial.load(Ordering::Acquire) != document_serial
        || runtime.latest_query_serial.load(Ordering::Acquire) != query_serial
    {
        return true;
    }

    document.query = None;
    let text = needle;
    // The query is text; the file is searched as bytes in its own encoding.
    let encoding = document
        .engine
        .encoding()
        .map_or(TextEncoding::Utf8, |encoding| encoding.encoding);
    let needle = match std::str::from_utf8(needle).map(|text| encoding.encode(text)) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(character)) => {
            document.query = Some(failed_query(
                query_serial,
                generation,
                (text, mode),
                document.engine.progress().source_bytes(),
                crate::localization::fill(
                    crate::localization::english().search_not_encodable,
                    &[("character", &character), ("encoding", &encoding.name())],
                ),
            ));
            return emit_active(runtime, document, current_document_phase(document), None);
        }
        Err(_) => needle.to_vec(),
    };
    let needle = needle.as_slice();
    let session: Result<QuerySession<DocumentQuerySource>, String> = (|| {
        let plan = document
            .engine
            .query_plan()
            .map_err(|error| error.to_string())?;
        let (source, format) = plan.into_parts();
        let config = QuerySessionConfig::new(
            format,
            QUERY_READ_BYTES,
            QUERY_CANCELLATION_CHECK_BYTES,
            QUERY_PAGE_HITS,
            runtime.query_scratch_quota_bytes,
        )
        .map_err(|error| error.to_string())?;
        QuerySession::new(
            source,
            needle,
            mode,
            config,
            &runtime.query_scratch_directory,
        )
        .map_err(|error| error.to_string())
    })();

    document.query = Some(match session {
        Ok(session) => {
            let progress = session.progress();
            ActiveQuery {
                serial: query_serial,
                generation,
                needle: text.to_vec(),
                mode,
                session: Some(session),
                demand_hit: Some(0),
                unreported_bytes: 0,
                state: WorkerQueryState {
                    query_serial,
                    phase: WorkerQueryPhase::Searching,
                    scanned_bytes: progress.scanned_bytes(),
                    source_bytes: progress.source_bytes(),
                    stored_hits: progress.stored_hits(),
                    active_hit_index: None,
                    active_row: None,
                    message: bounded_query_message(
                        crate::localization::english().search_searching.to_owned(),
                    ),
                },
            }
        }
        Err(error) => failed_query(
            query_serial,
            generation,
            (text, mode),
            document.engine.progress().source_bytes(),
            crate::localization::fill(
                crate::localization::english().search_could_not_start,
                &[("error", &error)],
            ),
        ),
    });
    emit_active(runtime, document, current_document_phase(document), None)
}

fn navigate_document_query(
    runtime: &WorkerRuntime,
    document: &mut ActiveDocument,
    document_serial: u64,
    query_serial: u64,
    direction: QueryDirection,
    generation: CancellationGeneration,
) -> bool {
    if document.serial != document_serial
        || runtime.latest_serial.load(Ordering::Acquire) != document_serial
        || runtime.latest_query_serial.load(Ordering::Acquire) != query_serial
    {
        return true;
    }
    let Some(query) = document
        .query
        .as_mut()
        .filter(|query| query.serial == query_serial)
    else {
        return true;
    };
    if direction == QueryDirection::Next
        && let Some(target) = query.next_in_changed_file(document.engine.progress().source_bytes())
    {
        let (needle, mode) = (std::mem::take(&mut query.needle), query.mode);
        let sent = start_document_query(
            runtime,
            document,
            document_serial,
            query_serial,
            &needle,
            mode,
            generation,
        );
        if let Some(query) = document.query.as_mut()
            && query.session.is_some()
        {
            query.demand_hit = Some(target);
        }
        return sent;
    }
    query.generation = generation;
    query.demand_hit = None;
    query.unreported_bytes = 0;
    let result = match direction {
        QueryDirection::Previous => navigate_to_previous_hit(query),
        QueryDirection::Next => navigate_to_next_hit(query),
    };
    if let Err(error) = result {
        fail_query(
            query,
            crate::localization::fill(
                crate::localization::english().search_navigation_failed,
                &[("error", &error)],
            ),
        );
    }
    emit_active(runtime, document, current_document_phase(document), None)
}

impl ActiveQuery {
    /// The match that Find next wants when this search cannot give it
    /// because the file has changed since: the first one of a file written
    /// anew, or the one after the last match of a file that grew.
    fn next_in_changed_file(&self, source_bytes: u64) -> Option<u64> {
        let Some(session) = self.session.as_ref() else {
            return Some(0);
        };
        let target = self
            .state
            .active_hit_index
            .map_or(0, |index| index.saturating_add(1));
        (session.status() == QueryStepStatus::Complete
            && target >= session.hit_count()
            && session.progress().source_bytes() < source_bytes)
            .then_some(target)
    }
}

fn navigate_to_previous_hit(query: &mut ActiveQuery) -> Result<(), QueryError> {
    if query.session.is_none() {
        return Ok(());
    }
    update_query_progress(query);
    let previous = query
        .session
        .as_ref()
        .and_then(|session| session.previous_hit_index(query.state.active_hit_index));
    if let Some(previous) = previous {
        activate_query_hit(query, previous)?;
    } else if query.state.active_hit_index.is_some() {
        query.state.phase = WorkerQueryPhase::MatchReady;
        query.state.message =
            bounded_query_message(crate::localization::english().search_first_match.to_owned());
    } else {
        query.state.phase = WorkerQueryPhase::Complete;
        query.state.message =
            bounded_query_message(crate::localization::english().search_no_previous.to_owned());
    }
    Ok(())
}

fn navigate_to_next_hit(query: &mut ActiveQuery) -> Result<(), QueryError> {
    if query.session.is_none() {
        return Ok(());
    }
    update_query_progress(query);
    let target = query
        .state
        .active_hit_index
        .and_then(|index| index.checked_add(1))
        .unwrap_or(0);
    let (hit_count, status) = query
        .session
        .as_ref()
        .map(|session| (session.hit_count(), session.status()))
        .ok_or(QueryError::ScratchCorrupt)?;
    if target < hit_count {
        return activate_query_hit(query, target);
    }
    match status {
        QueryStepStatus::Running | QueryStepStatus::Cancelled => {
            query.demand_hit = Some(target);
            query.state.phase = WorkerQueryPhase::Searching;
            query.state.message =
                bounded_query_message(crate::localization::english().search_next.to_owned());
        }
        QueryStepStatus::Complete => set_query_complete(query),
        QueryStepStatus::QuotaExceeded(details) => set_query_quota_exceeded(query, details),
    }
    Ok(())
}

fn advance_query_once(runtime: &WorkerRuntime, document: &mut ActiveDocument) -> bool {
    let should_emit = {
        let Some(query) = document.query.as_mut() else {
            return true;
        };
        let Some(target) = query.demand_hit else {
            return true;
        };
        let before = query
            .session
            .as_ref()
            .map_or(0, |session| session.progress().scanned_bytes());
        let outcome = match query.session.as_mut() {
            Some(session) => session.advance(
                QUERY_READ_BYTES,
                &runtime.query_cancellation,
                query.generation,
            ),
            None => return true,
        };
        let source_validation = document.engine.validate_query_snapshot();
        match (outcome, source_validation) {
            (_, Err(error)) => {
                runtime.active_serial.store(0, Ordering::Release);
                fail_query(
                    query,
                    crate::localization::fill(
                        crate::localization::english().search_source_changed,
                        &[("error", &error)],
                    ),
                );
                true
            }
            (Ok(status), Ok(())) => {
                update_query_progress(query);
                query.unreported_bytes = query
                    .unreported_bytes
                    .saturating_add(query.state.scanned_bytes.saturating_sub(before));
                if query.state.stored_hits > target {
                    match activate_query_hit(query, target) {
                        Ok(()) => true,
                        Err(error) => {
                            fail_query(
                                query,
                                crate::localization::fill(
                                    crate::localization::english().search_result_unreadable,
                                    &[("error", &error)],
                                ),
                            );
                            true
                        }
                    }
                } else {
                    match status {
                        QueryStepStatus::Running => {
                            if query.unreported_bytes >= PROGRESS_EVENT_BYTES {
                                query.unreported_bytes = 0;
                                true
                            } else {
                                false
                            }
                        }
                        QueryStepStatus::Cancelled => false,
                        QueryStepStatus::Complete => {
                            set_query_complete(query);
                            true
                        }
                        QueryStepStatus::QuotaExceeded(details) => {
                            set_query_quota_exceeded(query, details);
                            true
                        }
                    }
                }
            }
            (Err(error), Ok(())) => {
                fail_query(
                    query,
                    crate::localization::fill(
                        crate::localization::english().search_failed,
                        &[("error", &error)],
                    ),
                );
                true
            }
        }
    };
    !should_emit || emit_active(runtime, document, current_document_phase(document), None)
}

fn activate_query_hit(query: &mut ActiveQuery, index: u64) -> Result<(), QueryError> {
    let hit = query
        .session
        .as_mut()
        .ok_or(QueryError::ScratchCorrupt)?
        .read_hit(index)?
        .ok_or(QueryError::ScratchCorrupt)?;
    update_query_progress(query);
    query.demand_hit = None;
    query.unreported_bytes = 0;
    query.state.phase = WorkerQueryPhase::MatchReady;
    query.state.active_hit_index = Some(index);
    query.state.active_row = Some(hit.row());
    query.state.message = bounded_query_message(crate::localization::fill(
        crate::localization::english().search_match,
        &[
            ("number", &index.saturating_add(1)),
            ("count", &query.state.stored_hits),
        ],
    ));
    Ok(())
}

fn update_query_progress(query: &mut ActiveQuery) {
    let Some(session) = query.session.as_ref() else {
        return;
    };
    let progress = session.progress();
    query.state.scanned_bytes = progress.scanned_bytes();
    query.state.source_bytes = progress.source_bytes();
    query.state.stored_hits = progress.stored_hits();
}

fn set_query_complete(query: &mut ActiveQuery) {
    query.demand_hit = None;
    query.state.phase = WorkerQueryPhase::Complete;
    query.state.message = bounded_query_message(if query.state.stored_hits == 0 {
        crate::localization::english().search_no_matches.to_owned()
    } else {
        crate::localization::english().search_no_more.to_owned()
    });
}

fn set_query_quota_exceeded(query: &mut ActiveQuery, details: leanrows_core::QueryQuotaExceeded) {
    query.demand_hit = None;
    query.state.phase = WorkerQueryPhase::QuotaExceeded;
    query.state.message = bounded_query_message(crate::localization::fill(
        crate::localization::english().search_quota,
        &[("bytes", &details.quota_bytes())],
    ));
}

fn fail_query(query: &mut ActiveQuery, message: String) {
    query.demand_hit = None;
    query.session = None;
    query.state.phase = WorkerQueryPhase::Failed;
    query.state.message = bounded_query_message(message);
}

fn failed_query(
    query_serial: u64,
    generation: CancellationGeneration,
    (needle, mode): (&[u8], LiteralMatchMode),
    source_bytes: u64,
    message: String,
) -> ActiveQuery {
    ActiveQuery {
        serial: query_serial,
        generation,
        needle: needle.to_vec(),
        mode,
        session: None,
        demand_hit: None,
        unreported_bytes: 0,
        state: WorkerQueryState {
            query_serial,
            phase: WorkerQueryPhase::Failed,
            scanned_bytes: 0,
            source_bytes,
            stored_hits: 0,
            active_hit_index: None,
            active_row: None,
            message: bounded_query_message(message),
        },
    }
}

fn invalidate_query(runtime: &WorkerRuntime, document: &mut ActiveDocument) {
    runtime.active_serial.store(0, Ordering::Release);
    runtime.query_cancellation.cancel();
    runtime.latest_query_serial.store(0, Ordering::Release);
    let _ = runtime.queries.try_take();
    document.query = None;
}

fn current_document_phase(document: &ActiveDocument) -> WorkerPhase {
    if document.scan_complete {
        WorkerPhase::Complete
    } else {
        WorkerPhase::Scanning
    }
}

fn bounded_query_message(mut message: String) -> String {
    if message.len() <= MAX_QUERY_MESSAGE_BYTES {
        return message;
    }
    let mut boundary = MAX_QUERY_MESSAGE_BYTES;
    while !message.is_char_boundary(boundary) {
        boundary = boundary.saturating_sub(1);
    }
    message.truncate(boundary);
    message
}

/// Whether the window should hear of the scan again.
fn progress_is_due(unreported_bytes: u64, since_the_last: Duration) -> bool {
    unreported_bytes >= PROGRESS_EVENT_BYTES && since_the_last >= PROGRESS_EVENT_INTERVAL
}

fn scan_once(runtime: &WorkerRuntime, document: &mut ActiveDocument) -> bool {
    let generation = runtime.cancellation.snapshot();
    let step = match document.engine.scan_step(&runtime.cancellation, generation) {
        Ok(step) => step,
        Err(DocumentEngineError::Cancelled) => return true,
        Err(_) if document.takes_source_loss() => return true,
        Err(error) => {
            document.scan_complete = true;
            invalidate_query(runtime, document);
            return emit_active(
                runtime,
                document,
                WorkerPhase::Failed,
                Some(error.to_string()),
            );
        }
    };
    document.unreported_bytes = document
        .unreported_bytes
        .saturating_add(u64::try_from(step.processed_bytes()).unwrap_or(u64::MAX));
    let followed = if step.status() == DocumentScanStatus::Complete {
        document.finish_following(runtime, generation)
    } else {
        Ok(())
    };
    let shown_changed =
        match followed.and_then(|()| resume::follow_scan(runtime, document, generation)) {
            Ok(changed) => changed,
            Err(DocumentEngineError::Cancelled) => false,
            Err(_) if document.takes_source_loss() => return true,
            Err(error) => {
                document.scan_complete = true;
                invalidate_query(runtime, document);
                return emit_active(
                    runtime,
                    document,
                    WorkerPhase::Failed,
                    Some(error.to_string()),
                );
            }
        };
    let sent = match step.status() {
        DocumentScanStatus::Complete => {
            document.scan_complete = true;
            document.unreported_bytes = 0;
            emit_active(runtime, document, WorkerPhase::Complete, None)
        }
        // A changed file is shown at the end of its scan, not on the way.
        DocumentScanStatus::Progress
            if shown_changed
                || !document.rescans()
                    && progress_is_due(
                        document.unreported_bytes,
                        document.reported_at.elapsed(),
                    ) =>
        {
            document.unreported_bytes = 0;
            document.reported_at = Instant::now();
            emit_active(runtime, document, WorkerPhase::Scanning, None)
        }
        DocumentScanStatus::Cancelled | DocumentScanStatus::Progress => true,
    };
    if shown_changed {
        document.reveal_rank = None;
    }
    sent
}

fn emit_failed_open(runtime: &WorkerRuntime, path: PathBuf, serial: u64, message: String) -> bool {
    runtime.active_serial.store(0, Ordering::Release);
    runtime.query_cancellation.cancel();
    runtime.latest_query_serial.store(0, Ordering::Release);
    let _ = runtime.queries.try_take();
    let event = WorkerEvent {
        path,
        result: WorkerResult::Failed { message },
        serial,
        cache: Arc::new(ImmutableRowCache::default()),
        cache_first_row: 0,
        cached_rows: 0,
        columns: None,
        progress: WorkerProgress::default(),
        phase: WorkerPhase::Failed,
        source_truncated_rows: 0,
        display_truncated_rows: 0,
        escaped_non_utf8_rows: 0,
        query: None,
        sheets: None,
        separator: None,
        encoding: None,
        sort: None,
        reveal_rank: None,
        query_rank: None,
        resumed: None,
    };
    emit_event(runtime, event)
}

fn emit_active(
    runtime: &WorkerRuntime,
    document: &ActiveDocument,
    phase: WorkerPhase,
    failure: Option<String>,
) -> bool {
    let mut progress = worker_progress(document.engine.progress(), &document.cache);
    progress.available_rows = progress.available_rows.max(document.resume.known_rows());
    if let Some(order) = &document.order {
        progress.available_rows = order.len();
    }
    let mut result = failure.map_or(
        WorkerResult::Ready {
            size: progress.source_bytes,
        },
        |message| WorkerResult::Failed { message },
    );
    let query_rank = match document.query.as_ref().and_then(|q| q.state.active_row) {
        Some(row) => match &document.order {
            Some(order) => match order.rank_of(row) {
                Ok(rank) => Some(rank),
                Err(e) => {
                    result = WorkerResult::Failed {
                        message: e.to_string(),
                    };
                    None
                }
            },
            None => Some(row),
        },
        None => None,
    };
    let phase = if matches!(result, WorkerResult::Failed { .. }) {
        WorkerPhase::Failed
    } else {
        phase
    };
    let event = WorkerEvent {
        path: document.path.clone(),
        result,
        serial: document.serial,
        cache: Arc::clone(&document.cache.cache),
        cache_first_row: document.cache.first_row,
        cached_rows: document.cache.row_count,
        columns: Some(document.cache.columns),
        progress,
        phase,
        source_truncated_rows: document.cache.source_truncated_rows,
        display_truncated_rows: document.cache.display_truncated_rows,
        escaped_non_utf8_rows: document.cache.escaped_non_utf8_rows,
        query: document.query.as_ref().map(|query| query.state.clone()),
        sheets: document.sheets.clone(),
        separator: document.engine.separator(),
        encoding: document.engine.encoding(),
        sort: document.sort_state.clone(),
        reveal_rank: document.reveal_rank,
        query_rank,
        resumed: document.resume.view(),
    };
    emit_event(runtime, event)
}

fn emit_event(runtime: &WorkerRuntime, event: WorkerEvent) -> bool {
    if runtime.latest_serial.load(Ordering::Acquire) != event.serial {
        return true;
    }
    match runtime.events.send(event) {
        Ok(SendOutcome::Accepted) => {
            (runtime.wake_ui)();
            true
        }
        Ok(SendOutcome::Replaced) => true,
        Err(_) => false,
    }
}

fn worker_progress(progress: DocumentProgress, cache: &CacheState) -> WorkerProgress {
    let cached_end = cache.first_row.saturating_add(u64::from(cache.row_count));
    WorkerProgress {
        scanned_bytes: progress.scanned_bytes(),
        source_bytes: progress.source_bytes(),
        indexed_rows: progress.row_count(),
        available_rows: progress.row_count().max(cached_end),
        complete: progress.is_complete(),
    }
}

fn convert_cache(snapshot: UiRowSnapshot) -> Result<CacheState, CacheConversionError> {
    let first_row = snapshot.first_row();
    let row_count = u32::try_from(snapshot.len()).map_err(|_| CacheConversionError::TooManyRows)?;
    let columns = snapshot.columns();
    let hidden = snapshot.hidden();
    let encoded_rows = snapshot.into_rows();
    let mut rows = Vec::new();
    rows.try_reserve_exact(encoded_rows.len())
        .map_err(|_| CacheConversionError::AllocationUnavailable)?;
    let mut source_truncated_rows = 0_u32;
    let mut display_truncated_rows = 0_u32;
    let mut escaped_non_utf8_rows = 0_u32;
    for row in encoded_rows {
        let parts = row.into_parts();
        source_truncated_rows =
            source_truncated_rows.saturating_add(u32::from(parts.source_truncated));
        display_truncated_rows =
            display_truncated_rows.saturating_add(u32::from(parts.display_truncated));
        escaped_non_utf8_rows =
            escaped_non_utf8_rows.saturating_add(u32::from(parts.escaped_non_utf8));
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(parts.cells.len())
            .map_err(|_| CacheConversionError::AllocationUnavailable)?;
        for cell in parts.cells {
            cells.push(
                cell.into_display_cell()
                    .ok_or(CacheConversionError::InvalidUtf16Cell)?,
            );
        }
        if cells.len().saturating_sub(1) > usize::from(columns.data_columns()) {
            return Err(CacheConversionError::InconsistentColumns);
        }
        let accessible_name = match columns.kind() {
            UiColumnKind::Preview => AccessibleName::from_preview_slice(
                parts.absolute_row,
                cells
                    .get(1)
                    .ok_or(CacheConversionError::InconsistentColumns)?
                    .as_text_slice(),
            ),
            UiColumnKind::Fields | UiColumnKind::Cells => AccessibleName::from_visible_cell_slices(
                parts.absolute_row,
                cells.iter().skip(1).map(DisplayCell::as_text_slice),
                hidden,
            ),
        };
        rows.push(CachedRow::with_rank_and_name(
            parts.display_rank,
            parts.absolute_row,
            cells,
            accessible_name,
        ));
    }
    Ok(CacheState {
        cache: Arc::new(ImmutableRowCache::with_skipped(rows, hidden)),
        first_row,
        row_count,
        columns,
        source_truncated_rows,
        display_truncated_rows,
        escaped_non_utf8_rows,
    })
}

struct QueryScratchSetup {
    directory: PathBuf,
    active_marker: QueryActiveMarker,
}

struct QueryActiveMarker {
    handle: Option<File>,
    path: PathBuf,
    directory: PathBuf,
}

impl QueryActiveMarker {
    fn create(directory: &Path) -> io::Result<Self> {
        for _ in 0..QUERY_MARKER_CREATE_ATTEMPTS {
            let path = directory.join(fresh_query_active_marker_name());
            debug_assert_eq!(path.parent(), Some(directory));
            match create_active_marker_file(&path) {
                Ok(handle) => {
                    let metadata = fs::symlink_metadata(&path)?;
                    if !metadata.is_file() || worker_metadata_is_reparse(&metadata) {
                        drop(handle);
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "new LeanRows query active marker is not a plain file",
                        ));
                    }
                    return Ok(Self {
                        handle: Some(handle),
                        path,
                        directory: directory.to_path_buf(),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not reserve a unique LeanRows query active marker",
        ))
    }
}

impl Drop for QueryActiveMarker {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            // Closing the share-denied handle first makes the marker classifiable
            // as stale. Cleanup remains confined to this exact, generated child.
            drop(self.handle.take());
            let _ = remove_owned_active_marker(&self.directory, &self.path);
        }
        #[cfg(not(windows))]
        {
            // Unlink the marker while still holding the advisory flock so
            // recovering startups never see an unlocked orphan window.
            let _ = remove_owned_active_marker(&self.directory, &self.path);
            drop(self.handle.take());
        }
    }
}

#[cfg(any(windows, test))]
fn windows_application_scratch_dir(
    local_app_data: Option<&std::ffi::OsStr>,
) -> io::Result<PathBuf> {
    let base = local_app_data
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "LOCALAPPDATA is required for the LeanRows cache",
            )
        })?;
    Ok(PathBuf::from(base).join("LeanRows"))
}

#[cfg(any(windows, test))]
fn windows_query_scratch_dir(local_app_data: Option<&std::ffi::OsStr>) -> io::Result<PathBuf> {
    windows_application_scratch_dir(local_app_data).map(|dir| dir.join(QUERY_CACHE_DIRECTORY))
}

#[cfg(any(windows, test))]
fn windows_sort_scratch_dir(local_app_data: Option<&std::ffi::OsStr>) -> PathBuf {
    windows_application_scratch_dir(local_app_data)
        .unwrap_or_else(|_| std::env::temp_dir().join("LeanRows"))
        .join(SORT_CACHE_DIRECTORY)
}

#[cfg(any(all(not(windows), not(target_os = "macos")), test))]
fn unix_application_scratch_dir(
    xdg_cache_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> io::Result<PathBuf> {
    if let Some(xdg) = xdg_cache_home.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(xdg).join("leanrows"));
    }
    if let Some(home) = home.filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(home).join(".cache").join("leanrows"));
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "XDG_CACHE_HOME or HOME is required for the LeanRows cache",
    ))
}

/// macOS keeps an application's caches in `~/Library/Caches/<application>`.
/// `XDG_CACHE_HOME` is a Linux convention and is not read there.
#[cfg(any(target_os = "macos", test))]
fn apple_application_scratch_dir(home: Option<&std::ffi::OsStr>) -> io::Result<PathBuf> {
    home.filter(|value| !value.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("LeanRows")
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "HOME is required for the LeanRows cache",
            )
        })
}

#[cfg(any(target_os = "macos", test))]
fn apple_query_scratch_dir(home: Option<&std::ffi::OsStr>) -> io::Result<PathBuf> {
    apple_application_scratch_dir(home).map(|dir| dir.join(QUERY_CACHE_DIRECTORY))
}

#[cfg(any(target_os = "macos", test))]
fn apple_sort_scratch_dir(home: Option<&std::ffi::OsStr>) -> io::Result<PathBuf> {
    apple_application_scratch_dir(home).map(|dir| dir.join(SORT_CACHE_DIRECTORY))
}

#[cfg(any(all(not(windows), not(target_os = "macos")), test))]
fn unix_query_scratch_dir(
    xdg_cache_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> io::Result<PathBuf> {
    unix_application_scratch_dir(xdg_cache_home, home).map(|dir| dir.join(QUERY_CACHE_DIRECTORY))
}

#[cfg(any(all(not(windows), not(target_os = "macos")), test))]
fn unix_sort_scratch_dir(
    xdg_cache_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> io::Result<PathBuf> {
    unix_application_scratch_dir(xdg_cache_home, home).map(|dir| dir.join(SORT_CACHE_DIRECTORY))
}

#[cfg(any(not(windows), test))]
fn ensure_unix_application_scratch(application: &Path) -> io::Result<()> {
    if let Some(cache_root) = application.parent() {
        fs::create_dir_all(cache_root)?;
    }
    ensure_plain_directory(application)
}

#[cfg(any(all(not(windows), not(target_os = "macos")), test))]
fn prepare_unix_query_scratch_from(
    xdg_cache_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> io::Result<QueryScratchSetup> {
    prepare_unix_query_scratch_in(unix_query_scratch_dir(xdg_cache_home, home)?)
}

/// Creates the application folder above `directory` and prepares the query
/// scratch in it, for the Linux and the macOS rule alike.
#[cfg(any(not(windows), test))]
fn prepare_unix_query_scratch_in(directory: PathBuf) -> io::Result<QueryScratchSetup> {
    if let Some(application) = directory.parent() {
        ensure_unix_application_scratch(application)?;
    }
    prepare_query_scratch(directory)
}

fn prepare_default_query_scratch() -> io::Result<QueryScratchSetup> {
    #[cfg(windows)]
    {
        let directory = windows_query_scratch_dir(std::env::var_os("LOCALAPPDATA").as_deref())?;
        let application = directory.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "LeanRows query-cache parent is missing",
            )
        })?;
        ensure_plain_directory(application)?;
        prepare_query_scratch(directory)
    }
    #[cfg(target_os = "macos")]
    {
        prepare_unix_query_scratch_in(apple_query_scratch_dir(
            std::env::var_os("HOME").as_deref(),
        )?)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        prepare_unix_query_scratch_from(
            std::env::var_os("XDG_CACHE_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
    }
}

fn prepare_query_scratch(directory: PathBuf) -> io::Result<QueryScratchSetup> {
    ensure_plain_directory(&directory)?;
    let directory = fs::canonicalize(directory)?;
    ensure_plain_directory(&directory)?;
    let _startup_lock = acquire_query_startup_lock(&directory)?;
    let another_worker_is_live = retire_stale_active_markers(&directory)?;
    let active_marker = QueryActiveMarker::create(&directory)?;
    if !another_worker_is_live {
        recover_stale_query_files(&directory).map_err(|error| {
            io::Error::other(format!("LeanRows query-cache recovery failed: {error}"))
        })?;
    }
    Ok(QueryScratchSetup {
        directory,
        active_marker,
    })
}

fn ensure_plain_directory(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_dir() || worker_metadata_is_reparse(&metadata) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "LeanRows query-cache path is not a plain directory",
                ));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::create_dir(path) {
            Ok(()) => {}
            Err(race) if race.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        },
        Err(error) => return Err(error),
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || worker_metadata_is_reparse(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "LeanRows query-cache path is not a plain directory",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn acquire_query_startup_lock(directory: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    let path = directory.join(QUERY_RECOVERY_LOCK);
    for attempt in 0..QUERY_STARTUP_LOCK_ATTEMPTS {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&path)
        {
            Ok(file) => return Ok(file),
            Err(error) if is_windows_sharing_violation(&error) => {
                if attempt + 1 == QUERY_STARTUP_LOCK_ATTEMPTS {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "timed out serializing LeanRows query-cache startup",
                    ));
                }
                thread::sleep(QUERY_STARTUP_LOCK_RETRY);
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "timed out serializing LeanRows query-cache startup",
    ))
}

#[cfg(unix)]
fn try_lock_to_io_error(error: std::fs::TryLockError) -> io::Error {
    match error {
        std::fs::TryLockError::WouldBlock => {
            io::Error::new(io::ErrorKind::WouldBlock, "query lock is held")
        }
        std::fs::TryLockError::Error(error) => error,
    }
}

#[cfg(unix)]
fn acquire_query_startup_lock(directory: &Path) -> io::Result<File> {
    let path = directory.join(QUERY_RECOVERY_LOCK);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    for attempt in 0..QUERY_STARTUP_LOCK_ATTEMPTS {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                if attempt + 1 == QUERY_STARTUP_LOCK_ATTEMPTS {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "timed out serializing LeanRows query-cache startup",
                    ));
                }
                thread::sleep(QUERY_STARTUP_LOCK_RETRY);
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "timed out serializing LeanRows query-cache startup",
    ))
}

#[cfg(not(any(windows, unix)))]
fn acquire_query_startup_lock(directory: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(QUERY_RECOVERY_LOCK))
}

#[cfg(windows)]
fn create_active_marker_file(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)
}

#[cfg(unix)]
fn create_active_marker_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)?;
    file.try_lock().map_err(try_lock_to_io_error)?;
    Ok(file)
}

#[cfg(not(any(windows, unix)))]
fn create_active_marker_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(windows)]
fn open_active_marker_exclusive(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(path)
}

#[cfg(windows)]
fn is_windows_sharing_violation(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33))
}

#[cfg(any(windows, unix))]
enum ActiveMarkerState {
    Idle(File),
    Live,
    Vanished,
}

#[cfg(windows)]
fn open_active_marker_if_idle(path: &Path) -> io::Result<ActiveMarkerState> {
    match open_active_marker_exclusive(path) {
        Ok(handle) => Ok(ActiveMarkerState::Idle(handle)),
        Err(error) if is_windows_sharing_violation(&error) => Ok(ActiveMarkerState::Live),
        // Windows answers "Access is denied" for a marker whose delete is
        // pending (its worker is removing it without the startup lock) and
        // for one it may not write. Both count as live: the marker is left
        // alone and recovery waits for a later start.
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Ok(ActiveMarkerState::Live)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ActiveMarkerState::Vanished),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn open_active_marker_if_idle(path: &Path) -> io::Result<ActiveMarkerState> {
    let handle = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(handle) => handle,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ActiveMarkerState::Vanished);
        }
        Err(error) => return Err(error),
    };
    match handle.try_lock() {
        Ok(()) => Ok(ActiveMarkerState::Idle(handle)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(ActiveMarkerState::Live),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(any(windows, unix))]
fn retire_stale_active_markers(directory: &Path) -> io::Result<bool> {
    let mut live_marker_exists = false;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !is_query_active_marker_name(&entry.file_name()) {
            continue;
        }
        let path = entry.path();
        if path.parent() != Some(directory) {
            live_marker_exists = true;
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !metadata.is_file() || worker_metadata_is_reparse(&metadata) {
            // A recognized but unsafe candidate is never removed and blocks
            // recovery, which is safer than touching another process's state.
            live_marker_exists = true;
            continue;
        }
        match open_active_marker_if_idle(&path)? {
            ActiveMarkerState::Idle(handle) => {
                if !handle.metadata()?.is_file() {
                    live_marker_exists = true;
                    continue;
                }
                #[cfg(windows)]
                {
                    drop(handle);
                    remove_owned_active_marker(directory, &path)?;
                }
                #[cfg(unix)]
                {
                    // Remove the stale marker while still holding its advisory flock.
                    remove_owned_active_marker(directory, &path)?;
                    drop(handle);
                }
            }
            ActiveMarkerState::Live => {
                live_marker_exists = true;
            }
            ActiveMarkerState::Vanished => {}
        }
    }
    Ok(live_marker_exists)
}

#[cfg(not(any(windows, unix)))]
fn retire_stale_active_markers(directory: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(directory)? {
        if is_query_active_marker_name(&entry?.file_name()) {
            // Other targets fail closed by skipping recovery whenever an
            // active-marker candidate exists.
            return Ok(true);
        }
    }
    Ok(false)
}

fn remove_owned_active_marker(directory: &Path, path: &Path) -> io::Result<()> {
    if path.parent() != Some(directory)
        || !path.file_name().is_some_and(is_query_active_marker_name)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "query active-marker cleanup escaped its owned directory",
        ));
    }
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || worker_metadata_is_reparse(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "query active-marker cleanup target is not a plain file",
        ));
    }
    match fs::remove_file(path) {
        // A worker that is shutting down removes its own marker without the
        // startup lock, so it can win the race against stale-marker cleanup.
        // The marker is gone either way.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        // On Windows the same race can find its delete still pending, and
        // the removal is refused with "Access is denied". It is going too.
        #[cfg(windows)]
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        result => result,
    }
}

fn is_query_active_marker_name(name: &std::ffi::OsStr) -> bool {
    let Some(encoded) = name
        .to_str()
        .and_then(|name| name.strip_prefix(QUERY_ACTIVE_MARKER_PREFIX))
        .and_then(|name| name.strip_suffix(QUERY_ACTIVE_MARKER_SUFFIX))
    else {
        return false;
    };
    encoded.len() == 32
        && encoded
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn fresh_query_active_marker_name() -> String {
    let elapsed = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos(),
        Err(error) => error.duration().as_nanos(),
    };
    let sequence = u128::from(NEXT_QUERY_ACTIVE_MARKER.fetch_add(1, Ordering::Relaxed));
    let process = u128::from(std::process::id()) << 64;
    let owner = elapsed.rotate_left(31) ^ process ^ sequence;
    format!("{QUERY_ACTIVE_MARKER_PREFIX}{owner:032x}{QUERY_ACTIVE_MARKER_SUFFIX}")
}

#[cfg(windows)]
fn worker_metadata_is_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn worker_metadata_is_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn next_nonzero_serial(sequence: &AtomicU64) -> u64 {
    loop {
        let serial = sequence.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        if serial != 0 {
            return serial;
        }
    }
}

#[cfg(test)]
mod tests {
    /// Times a whole-file sort through the worker, the path the app uses,
    /// including its source checks between work steps. It runs only when
    /// asked, in a release build, on the file named by
    /// `LEANROWS_SORT_BENCHMARK_FILE`; the benchmark workflow uses it.
    #[test]
    #[ignore = "benchmark: set LEANROWS_SORT_BENCHMARK_FILE and run with --ignored"]
    fn sort_benchmark_from_environment() -> Result<(), Box<dyn std::error::Error>> {
        let Some(path) = std::env::var_os("LEANROWS_SORT_BENCHMARK_FILE") else {
            return Ok(());
        };
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(PathBuf::from(path));
        let indexed = wait_complete(&worker, Duration::from_mins(30))?;
        let request = leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let started = Instant::now();
        let serial = worker.request_sort(Some(request));
        let deadline = started + Duration::from_hours(1);
        loop {
            if let Some(event) = worker.poll()
                && let Some(sort) = event.sort.as_ref().filter(|s| s.serial == serial)
            {
                if sort.phase == leanrows_core::SortPhase::Complete {
                    break;
                }
                if let Some(error) = &sort.error {
                    return Err(io::Error::other(error.clone()).into());
                }
            }
            if Instant::now() > deadline {
                return Err(io::Error::other("benchmark sort timed out").into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let elapsed = started.elapsed();
        let resources = crate::sort_coordinator::SortCoordinator::shared().resources();
        println!(
            "{{\"schema\":\"leanrows.worker-sort-benchmark\",\"version\":1,\"rows\":{},\"elapsed_ms\":{},\"managed_peak_bytes\":{},\"scratch_peak_bytes\":{}}}",
            indexed.progress.indexed_rows,
            elapsed.as_millis(),
            resources.memory_peak(),
            resources.disk_peak()
        );
        Ok(())
    }

    /// Times opening and indexing a file through the worker, then one Find
    /// for `LEANROWS_QUERY_BENCHMARK_NEEDLE` until its first match is ready
    /// or the search ends, the path the app uses. It runs only when asked,
    /// in a release build, on the file named by
    /// `LEANROWS_QUERY_BENCHMARK_FILE`. Prints one JSON line.
    #[test]
    #[ignore = "benchmark: set LEANROWS_QUERY_BENCHMARK_FILE and run with --ignored"]
    fn query_benchmark_from_environment() -> Result<(), Box<dyn std::error::Error>> {
        let Some(path) = std::env::var_os("LEANROWS_QUERY_BENCHMARK_FILE") else {
            return Ok(());
        };
        let needle = std::env::var("LEANROWS_QUERY_BENCHMARK_NEEDLE")
            .unwrap_or_else(|_| "no such text".to_owned());
        let worker = Worker::start(Arc::new(|| {}))?;
        let started = Instant::now();
        let serial = worker.submit_path(PathBuf::from(path));
        let indexed = wait_complete(&worker, Duration::from_mins(30))?;
        let index_ms = started.elapsed().as_millis();
        let started = Instant::now();
        let query = worker
            .start_query(serial, needle.into_bytes(), false)
            .ok_or("query was not accepted")?;
        let found = wait_query(&worker, query, Duration::from_mins(30), |state| {
            state.phase != WorkerQueryPhase::Searching
        })?;
        let query_ms = started.elapsed().as_millis();
        let state = found.query.ok_or("no query state")?;
        println!(
            "{{\"schema\":\"leanrows.worker-query-benchmark\",\"version\":1,\"rows\":{},\"index_ms\":{index_ms},\"query_ms\":{query_ms},\"phase\":\"{:?}\",\"active_row\":{:?},\"scanned_bytes\":{}}}",
            indexed.progress.indexed_rows, state.phase, state.active_row, state.scanned_bytes
        );
        Ok(())
    }

    /// Times a sort of a worksheet and then sorted pages far apart, through
    /// the worker as the window asks for them. Prints one JSON line.
    #[test]
    #[ignore = "benchmark: set LEANROWS_XLSX_PAGE_BENCHMARK_FILE and run with --ignored"]
    fn xlsx_sorted_page_benchmark_from_environment() -> Result<(), Box<dyn std::error::Error>> {
        let Some(path) = std::env::var_os("LEANROWS_XLSX_PAGE_BENCHMARK_FILE") else {
            return Ok(());
        };
        let column = std::env::var("LEANROWS_XLSX_PAGE_BENCHMARK_COLUMN")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(1);
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path(PathBuf::from(path));
        let indexed = wait_complete(&worker, Duration::from_mins(30))?;
        let rows = indexed.progress.available_rows;
        let started = Instant::now();
        let sort_serial = worker.request_sort(Some(leanrows_core::SortRequest {
            column,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        }));
        let sort_ms = match sorted_row_numbers(&worker, sort_serial, 1) {
            Ok(_) => started.elapsed().as_millis(),
            Err(error) => return Err(io::Error::other(error).into()),
        };
        let mut pages = Vec::new();
        for first_row in [rows / 2, rows / 7, rows.saturating_sub(128), rows / 3, 128] {
            let started = Instant::now();
            assert!(worker.request_viewport(serial, first_row));
            loop {
                let event = wait_event(&worker, Duration::from_mins(1))?;
                if event.cache_first_row == first_row && event.cached_rows > 0 {
                    break;
                }
            }
            pages.push(format!("{:.1}", started.elapsed().as_secs_f64() * 1000.0));
        }
        let resources = crate::sort_coordinator::SortCoordinator::shared().resources();
        println!(
            "{{\"schema\":\"leanrows.worker-xlsx-page-benchmark\",\"version\":1,\"rows\":{rows},\"sort_ms\":{sort_ms},\"page_ms\":[{}],\"managed_peak_bytes\":{},\"scratch_peak_bytes\":{}}}",
            pages.join(","),
            resources.memory_peak(),
            resources.disk_peak()
        );
        Ok(())
    }

    #[test]
    fn sorted_worker_preserves_source_numbers_and_search_reveal()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            sorted_worker_preserves_source_numbers_and_search_reveal_body,
        )
    }

    fn sorted_worker_preserves_source_numbers_and_search_reveal_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"z,10\na,2\nm,9007199254740993\nb,9007199254740992\n",
        )?;
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path(fixture.path().to_path_buf());
        wait_complete(&worker, Duration::from_secs(5))?;
        let request = leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Numeric,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let sort_serial = worker.request_sort(Some(request));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let sorted = loop {
            if let Some(event) = worker.poll()
                && event.sort.as_ref().is_some_and(|s| {
                    s.serial == sort_serial && s.phase == leanrows_core::SortPhase::Complete
                })
            {
                break event;
            }
            if std::time::Instant::now() > deadline {
                return Err(io::Error::other("sort timed out").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(cell_text(&sorted, 0, 0)?, "2");
        assert_eq!(cell_text(&sorted, 1, 0)?, "1");
        assert_eq!(cell_text(&sorted, 2, 0)?, "4");
        assert_eq!(cell_text(&sorted, 3, 0)?, "3");
        assert!(worker.request_source_row(serial, 2));
        let revealed = loop {
            let event = wait_event(&worker, Duration::from_secs(5))?;
            if event.reveal_rank == Some(3) {
                break event;
            }
        };
        assert_eq!(cell_text(&revealed, 3, 0)?, "3");
        // The reveal goes out once. A later event, such as a Find update, must
        // not pull the view and selection back to that row.
        assert!(worker.start_query(serial, b"1".to_vec(), true).is_some());
        let later = wait_event(&worker, Duration::from_secs(5))?;
        assert_eq!(later.reveal_rank, None);
        // The Find may still be running here; the drop cancels it.
        drop_within(worker, Duration::from_secs(10))?;
        Ok(())
    }

    /// Dropping a worker cancels its Find first. A Find step that returns
    /// cancelled must not keep the worker thread looping, or the drop, which
    /// joins that thread, never returns.
    #[test]
    fn a_worker_dropped_while_its_find_is_cancelled_joins() -> Result<(), Box<dyn std::error::Error>>
    {
        within_time_limit(WORKER_TEST_LIMIT, || {
            let scratch = TempDirectory::new()?;
            let fixture = TempFixture::file("log", b"one\ntwo\nthree\n")?;
            let gate = Arc::new(FirstWakeGate::default());
            gate.release();
            let callback_gate = Arc::clone(&gate);
            let worker = Worker::start_for_query_test(
                Arc::new(move || callback_gate.callback()),
                scratch.path(),
                64 * 1_024 * 1_024,
            )?;
            let document_serial = worker.submit_path(fixture.path().to_path_buf());
            let _ = wait_complete(&worker, Duration::from_secs(5))?;

            gate.arm();
            let query_serial = worker
                .start_query(document_serial, b"absent".to_vec(), true)
                .ok_or_else(|| io::Error::other("the Find was rejected"))?;
            assert!(gate.wait_until_seen(Duration::from_secs(5)));
            let searching = worker
                .poll()
                .ok_or_else(|| io::Error::other("the Find did not start"))?;
            assert!(searching.query.as_ref().is_some_and(|query| {
                query.query_serial == query_serial && query.phase == WorkerQueryPhase::Searching
            }));

            // The worker thread is held in the wake callback, after the
            // Searching event and before the first Find step. Cancel the Find
            // the way the drop does, then let the worker go on.
            let _ = worker.query_cancellation.cancel();
            gate.release();
            drop_within(worker, Duration::from_secs(10))?;
            Ok(())
        })
    }

    fn wait_skipped(
        worker: &Worker,
        skipped: crate::columns::HiddenColumns,
        timeout: Duration,
    ) -> io::Result<WorkerEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let event = wait_event(worker, remaining)?;
            if event.cache.skipped() == skipped && event.cached_rows > 0 {
                return Ok(event);
            }
        }
    }

    /// The sort smoke's rows with a text column between the two it sorts.
    #[test]
    fn hidden_columns_are_skipped_in_plain_and_sorted_viewports_until_the_next_open()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"z,first,10\na,second,2\nm,third,9007199254740993\nb,fourth,9007199254740992\n",
        )?;
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path(fixture.path().to_path_buf());
        let opened = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(cell_text(&opened, 0, 2)?, "first");
        assert!(opened.cache.skipped().is_empty());

        let mut hidden = crate::columns::HiddenColumns::NONE;
        assert!(hidden.hide(2, 3));
        worker.set_hidden_columns(hidden);
        assert!(worker.request_viewport(serial, 0));
        let plain = wait_skipped(&worker, hidden, Duration::from_secs(5))?;
        assert_eq!(cell_text(&plain, 0, 1)?, "z");
        assert_eq!(cell_text(&plain, 0, 2)?, "");
        assert_eq!(cell_text(&plain, 0, 3)?, "10");
        let name: Vec<u16> = "Row 1; Column 1: z; Column 3: 10\0"
            .encode_utf16()
            .collect();
        assert_eq!(
            plain
                .cache
                .accessible_name(0)
                .map(crate::AccessibleName::as_utf16),
            Some(name.as_slice())
        );

        let request = leanrows_core::SortRequest {
            column: 2,
            mode: leanrows_core::SortMode::Numeric,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let sort_serial = worker.request_sort(Some(request));
        let deadline = Instant::now() + Duration::from_secs(5);
        let sorted = loop {
            if let Some(event) = worker.poll()
                && event.sort.as_ref().is_some_and(|s| {
                    s.serial == sort_serial && s.phase == leanrows_core::SortPhase::Complete
                })
            {
                break event;
            }
            if Instant::now() > deadline {
                return Err(io::Error::other("sort timed out").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(sorted.cache.skipped(), hidden);
        assert_eq!(cell_text(&sorted, 0, 0)?, "2");
        assert_eq!(cell_text(&sorted, 0, 2)?, "");
        assert_eq!(cell_text(&sorted, 0, 3)?, "2");

        worker.set_hidden_columns(crate::columns::HiddenColumns::NONE);
        assert!(worker.request_viewport(serial, 0));
        let shown = wait_skipped(
            &worker,
            crate::columns::HiddenColumns::NONE,
            Duration::from_secs(5),
        )?;
        assert_eq!(cell_text(&shown, 0, 0)?, "2");
        assert_eq!(cell_text(&shown, 0, 2)?, "second");

        // A restore or a sort builds its rows with the columns hidden now,
        // even when no viewport was requested since they changed.
        worker.set_hidden_columns(hidden);
        let restored = wait_sort_complete(&worker, worker.request_sort(None))?;
        assert_eq!(restored.cache.skipped(), hidden);
        assert_eq!(cell_text(&restored, 0, 0)?, "1");
        assert_eq!(cell_text(&restored, 0, 2)?, "");
        worker.set_hidden_columns(crate::columns::HiddenColumns::NONE);
        let descending = wait_sort_complete(
            &worker,
            worker.request_sort(Some(leanrows_core::SortRequest {
                direction: leanrows_core::SortDirection::Descending,
                ..request
            })),
        )?;
        assert!(descending.cache.skipped().is_empty());
        assert_eq!(cell_text(&descending, 0, 0)?, "3");
        assert_eq!(cell_text(&descending, 0, 2)?, "third");

        // Hidden columns belong to one opened file; the next open shows all,
        // in its first rows and in the rows requested after it.
        worker.set_hidden_columns(hidden);
        let reopened_serial = worker.submit_path(fixture.path().to_path_buf());
        let reopened = wait_complete(&worker, Duration::from_secs(5))?;
        assert!(reopened.cache.skipped().is_empty());
        assert_eq!(cell_text(&reopened, 0, 2)?, "first");
        assert!(worker.request_viewport(reopened_serial, 1));
        let later = loop {
            let event = wait_event(&worker, Duration::from_secs(5))?;
            if event.cache_first_row == 1 {
                break event;
            }
        };
        assert!(later.cache.skipped().is_empty());
        assert_eq!(cell_text(&later, 1, 2)?, "second");
        Ok(())
    }

    /// Find, sort and the events of a detected semicolon file use its one
    /// dialect: the quoted line break after a semicolon stays in record 2,
    /// so Find reports the last record as row 3 and numeric sort reads the
    /// second field.
    #[test]
    fn find_sort_and_events_follow_the_detected_separator() -> Result<(), Box<dyn std::error::Error>>
    {
        within_time_limit(
            WORKER_TEST_LIMIT,
            find_sort_and_events_follow_the_detected_separator_body,
        )
    }

    fn find_sort_and_events_follow_the_detected_separator_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"name;score;note\n\"b;x\";2;ok\na;10;\"two\nlines\"\nc;1;ok\n",
        )?;
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path(fixture.path().to_path_buf());
        let opened = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(
            opened
                .separator
                .map(|separator| (separator.separator, separator.origin)),
            Some((Separator::Semicolon, SeparatorOrigin::Sample))
        );
        assert_eq!(opened.progress.indexed_rows, 4);
        assert_eq!(cell_text(&opened, 1, 1)?, "b;x");
        assert_eq!(cell_text(&opened, 2, 3)?, r"two\nlines");

        let query = worker
            .start_query(serial, b"c;1".to_vec(), true)
            .ok_or("query was not accepted")?;
        let found = wait_query(&worker, query, Duration::from_secs(5), |state| {
            state.phase == WorkerQueryPhase::MatchReady
        })?;
        assert_eq!(found.query.and_then(|state| state.active_row), Some(3));

        let request = leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Numeric,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let sorted = wait_sort_complete(&worker, worker.request_sort(Some(request)))?;
        let order: Vec<String> = (0..4)
            .map(|rank| cell_text(&sorted, rank, 0))
            .collect::<io::Result<_>>()?;
        assert_eq!(order, ["4", "2", "3", "1"]);
        Ok(())
    }

    /// A chosen separator reopens the file with it; the byte order mark of
    /// the file stays out of the first sort key.
    #[test]
    fn a_chosen_separator_reopens_the_file_with_it() -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file("csv", b"\xEF\xBB\xBFb;1\nc;2\na;3\n")?;
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(fixture.path().to_path_buf());
        let detected = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(cell_text(&detected, 0, 1)?, "b");
        let request = leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let sorted = wait_sort_complete(&worker, worker.request_sort(Some(request)))?;
        let order: Vec<String> = (0..3)
            .map(|rank| cell_text(&sorted, rank, 0))
            .collect::<io::Result<_>>()?;
        assert_eq!(order, ["3", "1", "2"]);

        let choices = OpenChoices {
            separator: Some(Separator::Comma),
            ..OpenChoices::default()
        };
        let serial = worker.submit_path_choices(fixture.path().to_path_buf(), choices);
        let chosen = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(chosen.serial, serial);
        assert_eq!(
            chosen
                .separator
                .map(|separator| (separator.separator, separator.origin)),
            Some((Separator::Comma, SeparatorOrigin::Chosen))
        );
        assert_eq!(chosen.columns.map(UiColumnLayout::data_columns), Some(1));
        assert_eq!(cell_text(&chosen, 0, 1)?, "b;1");
        Ok(())
    }

    /// A Windows-1252 file is read as text everywhere: its events name the
    /// encoding, Find writes the query in it and says when a character has
    /// no byte there, text sort compares the decoded text, and choosing UTF-8
    /// reopens the file with it.
    #[test]
    fn find_sort_and_events_read_a_windows_1252_file_as_text()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            find_sort_and_events_read_a_windows_1252_file_as_text_body,
        )
    }

    fn find_sort_and_events_read_a_windows_1252_file_as_text_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"name;n\nZ\xFCrich;1\n\x80uro;2\nzebra;3\n\xC9cole;4\n",
        )?;
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path(fixture.path().to_path_buf());
        let opened = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(
            opened
                .encoding
                .map(|encoding| (encoding.encoding, encoding.origin)),
            Some((TextEncoding::Windows1252, EncodingOrigin::Sample))
        );
        assert_eq!(cell_text(&opened, 1, 1)?, "Z\u{fc}rich");

        let query = worker
            .start_query(serial, "Z\u{fc}rich".as_bytes().to_vec(), true)
            .ok_or("query was not accepted")?;
        let found = wait_query(&worker, query, Duration::from_secs(5), |state| {
            matches!(
                state.phase,
                WorkerQueryPhase::MatchReady | WorkerQueryPhase::Complete
            )
        })?;
        assert_eq!(found.query.and_then(|state| state.active_row), Some(1));

        let query = worker
            .start_query(serial, "\u{15d}".as_bytes().to_vec(), true)
            .ok_or("query was not accepted")?;
        let refused = wait_query(&worker, query, Duration::from_secs(5), |state| {
            state.phase != WorkerQueryPhase::Searching
        })?;
        let state = refused.query.ok_or("no query state")?;
        assert_eq!(state.phase, WorkerQueryPhase::Failed);
        assert_eq!(
            state.message,
            "Find cannot search for \u{15d}: the file is read as Windows-1252, which has no such character."
        );

        let request = leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let sorted = wait_sort_complete(&worker, worker.request_sort(Some(request)))?;
        let order: Vec<String> = (0..5)
            .map(|rank| cell_text(&sorted, rank, 0))
            .collect::<io::Result<_>>()?;
        // Z (U+005A) < n < z < \u{c9} (U+00C9) < the euro sign (U+20AC).
        assert_eq!(order, ["2", "1", "4", "5", "3"]);

        let choices = OpenChoices {
            encoding: Some(TextEncoding::Utf8),
            ..OpenChoices::default()
        };
        worker.submit_path_choices(fixture.path().to_path_buf(), choices);
        let chosen = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(
            chosen
                .encoding
                .map(|encoding| (encoding.encoding, encoding.origin)),
            Some((TextEncoding::Utf8, EncodingOrigin::Chosen))
        );
        assert_eq!(cell_text(&chosen, 1, 1)?, r"Z\xFCrich");
        Ok(())
    }

    fn wait_sort_complete(worker: &Worker, serial: u64) -> io::Result<WorkerEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(event) = worker.poll()
                && event.sort.as_ref().is_some_and(|s| {
                    s.serial == serial && s.phase == leanrows_core::SortPhase::Complete
                })
            {
                return Ok(event);
            }
            if Instant::now() > deadline {
                return Err(io::Error::other("sort timed out"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A sort or restore in one tab must not cancel a sort waiting or running in
    /// another tab. The other tab's sort waits its turn instead.
    /// A file replaced on disk after it was opened is never published as a
    /// sorted view, however often the sort checks the path while it runs.
    #[test]
    fn a_sort_of_a_replaced_file_fails_instead_of_publishing()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file("csv", b"c,3\na,1\nb,2\n")?;
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(fixture.path().to_path_buf());
        wait_complete(&worker, Duration::from_secs(5))?;
        let replacement = fixture.path().with_extension("new");
        fs::write(&replacement, b"z,9\ny,8\nx,7\n")?;
        fs::rename(&replacement, fixture.path())?;
        let request = leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let serial = worker.request_sort(Some(request));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(event) = worker.poll()
                && let Some(sort) = event.sort.as_ref().filter(|s| s.serial == serial)
            {
                assert_ne!(
                    sort.phase,
                    leanrows_core::SortPhase::Complete,
                    "a replaced file was sorted and shown"
                );
                if sort.error.is_some() {
                    break;
                }
            }
            if Instant::now() > deadline {
                return Err(io::Error::other("sort of a replaced file did not fail").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// A workbook replaced on disk after it was opened, even by a copy with
    /// the same size and bytes, fails its sort instead of being shown sorted:
    /// the check on the user's file compares more than the size.
    #[test]
    fn a_sort_of_a_replaced_workbook_fails_instead_of_publishing()
    -> Result<(), Box<dyn std::error::Error>> {
        let bytes = fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/xlsx/openpyxl-features.xlsx"),
        )?;
        let fixture = TempFixture::file("xlsx", &bytes)?;
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(fixture.path().to_path_buf());
        wait_complete(&worker, Duration::from_secs(5))?;
        let replacement = fixture.path().with_extension("new");
        fs::write(&replacement, &bytes)?;
        // On Windows another process, such as a virus scanner reading the
        // workbook just written, can hold it open for a moment and refuse
        // the rename; try again for up to two seconds.
        let mut tries = 0;
        loop {
            match fs::rename(&replacement, fixture.path()) {
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied && tries < 100 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                result => break result?,
            }
        }
        let serial = worker.request_sort(Some(leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        }));
        let outcome = sorted_row_numbers(&worker, serial, 1);
        assert!(
            matches!(&outcome, Err(text) if text != "sort timed out"),
            "{outcome:?}"
        );
        Ok(())
    }

    /// Waits for sort `serial` to finish and returns the row numbers of the
    /// first `rows` rows shown, or the sort's error.
    fn sorted_row_numbers(worker: &Worker, serial: u64, rows: u64) -> Result<Vec<String>, String> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(event) = worker.poll()
                && let Some(sort) = event.sort.as_ref().filter(|s| s.serial == serial)
            {
                if let Some(error) = &sort.error {
                    return Err(error.clone());
                }
                if sort.phase == leanrows_core::SortPhase::Complete {
                    return (0..rows)
                        .map(|row| cell_text(&event, row, 0).map_err(|e| e.to_string()))
                        .collect();
                }
            }
            if Instant::now() > deadline {
                return Err("sort timed out".to_owned());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn xlsx_sheets_sort_restore_and_drop_the_sort_on_a_sheet_switch()
    -> Result<(), Box<dyn std::error::Error>> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/xlsx/openpyxl-features.xlsx");
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(path.clone());
        wait_complete(&worker, Duration::from_secs(5))?;
        let numbers = |values: &[&str]| -> Result<Vec<String>, String> {
            Ok(values.iter().map(|value| (*value).to_owned()).collect())
        };
        // Column B of `Types` in numeric order: -1 (row 24), -1.5e-10
        // (row 5), the date serial 0 (row 23).
        let serial = worker.request_sort(Some(leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Numeric,
            direction: leanrows_core::SortDirection::Ascending,
        }));
        assert_eq!(
            sorted_row_numbers(&worker, serial, 3),
            numbers(&["24", "5", "23"])
        );
        let serial = worker.request_sort(None);
        assert_eq!(
            sorted_row_numbers(&worker, serial, 3),
            numbers(&["1", "2", "3"])
        );
        let serial = worker.request_sort(Some(leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Descending,
        }));
        // Column A descending: "whitespace" (row 17) comes first.
        assert_eq!(sorted_row_numbers(&worker, serial, 1), numbers(&["17"]));
        // Another sheet opens unsorted: the sort went with the old one.
        worker.submit_path_choices(
            path,
            crate::document_engine::OpenChoices {
                sheet: Some(3),
                ..crate::document_engine::OpenChoices::default()
            },
        );
        let event = wait_complete(&worker, Duration::from_secs(5))?;
        assert!(event.sort.is_none());
        assert_eq!(cell_text(&event, 0, 0)?, "1");
        assert_eq!(cell_text(&event, 0, 1)?, "second visible sheet");
        Ok(())
    }

    /// A Windows-1252 `.csv` sorts by the characters its bytes stand for, in
    /// both directions, through the same sort setup as a workbook. Byte
    /// order would give z, \x80, \x81, \x8E, \xC9.
    #[test]
    fn a_windows_1252_csv_sorts_by_its_decoded_text() -> Result<(), Box<dyn std::error::Error>> {
        // Rows: 1 euro sign (0x80), 2 E with acute (0xC9), 3 z, 4 Z with
        // caron (0x8E), 5 the undefined byte 0x81 (sorts as U+0081).
        let fixture = TempFixture::file("csv", b"\x80\n\xC9\nz\n\x8E\n\x81\n")?;
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(fixture.path().to_path_buf());
        wait_complete(&worker, Duration::from_secs(5))?;
        let numbers = |values: &[&str]| -> Result<Vec<String>, String> {
            Ok(values.iter().map(|value| (*value).to_owned()).collect())
        };
        let mut request = leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let serial = worker.request_sort(Some(request));
        assert_eq!(
            sorted_row_numbers(&worker, serial, 5),
            numbers(&["3", "5", "2", "4", "1"])
        );
        request.direction = leanrows_core::SortDirection::Descending;
        let serial = worker.request_sort(Some(request));
        assert_eq!(
            sorted_row_numbers(&worker, serial, 5),
            numbers(&["1", "4", "2", "5", "3"])
        );
        Ok(())
    }

    #[test]
    fn sort_in_another_tab_does_not_cancel_this_tab() -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file("csv", b"c,3\na,1\nb,2\n")?;
        let first = Worker::start(Arc::new(|| {}))?;
        let second = Worker::start(Arc::new(|| {}))?;
        first.submit_path(fixture.path().to_path_buf());
        wait_complete(&first, Duration::from_secs(5))?;
        second.submit_path(fixture.path().to_path_buf());
        wait_complete(&second, Duration::from_secs(5))?;
        // Hold the process-wide permit so the first tab's sort is still waiting
        // when the second tab asks for its own sort and a restore.
        let coordinator = crate::sort_coordinator::SortCoordinator::shared();
        let deadline = Instant::now() + Duration::from_secs(10);
        let gate = loop {
            if let Some(gate) = coordinator.try_acquire(coordinator.request()) {
                break gate;
            }
            if Instant::now() > deadline {
                return Err(io::Error::other("sort permit stayed busy").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let request = leanrows_core::SortRequest {
            column: 0,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        let first_serial = first.request_sort(Some(request));
        second.request_sort(Some(request));
        second.request_sort(None);
        drop(gate);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(event) = first.poll()
                && let Some(sort) = event.sort.as_ref().filter(|s| s.serial == first_serial)
            {
                assert_ne!(
                    sort.phase,
                    leanrows_core::SortPhase::Cancelled,
                    "another tab cancelled this sort"
                );
                if sort.phase == leanrows_core::SortPhase::Complete {
                    // Source row 2 ("a") sorts first.
                    assert_eq!(cell_text(&event, 0, 0)?, "2");
                    break;
                }
            }
            if Instant::now() > deadline {
                return Err(io::Error::other("sort timed out").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    use std::fs::{self, OpenOptions};
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    #[cfg_attr(not(any(windows, unix)), allow(unused_imports))]
    use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
    use std::time::{Duration, Instant};

    use leanrows_core::{
        CancellationToken, LiteralMatchMode, QUERY_HIT_ENTRY_BYTES, QUERY_SCRATCH_HEADER_BYTES,
        QuerySession, QuerySessionConfig,
    };

    #[cfg_attr(not(any(windows, unix)), allow(unused_imports))]
    use super::{
        QUERY_ACTIVE_MARKER_PREFIX, QUERY_ACTIVE_MARKER_SUFFIX, QUERY_CACHE_DIRECTORY,
        QueryDirection, Worker, WorkerEvent, WorkerPhase, WorkerQueryPhase, WorkerQueryState,
        WorkerResult, WorkerSheets, is_query_active_marker_name, prepare_query_scratch,
        prepare_unix_query_scratch_from, remove_owned_active_marker, unix_query_scratch_dir,
        windows_query_scratch_dir,
    };
    use crate::document_engine::{
        EncodingOrigin, OpenChoices, SeparatorOrigin, UiColumnKind, UiColumnLayout,
    };
    use leanrows_core::{Separator, TextEncoding};

    static FIXTURE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    pub(super) struct TempFixture(PathBuf);

    impl TempFixture {
        pub(super) fn file(extension: &str, bytes: &[u8]) -> io::Result<Self> {
            let sequence = FIXTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "leanrows-worker-{}-{sequence}.{extension}",
                std::process::id()
            ));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            file.write_all(bytes)?;
            Ok(Self(path))
        }

        pub(super) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempFixture {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    pub(super) struct TempDirectory(PathBuf);

    impl TempDirectory {
        pub(super) fn new() -> io::Result<Self> {
            let base = fs::canonicalize(std::env::temp_dir())?;
            for _ in 0..64 {
                let sequence = FIXTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
                let path = base.join(format!(
                    "LeanRows-worker-query-{}-{sequence}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Ok(Self(path)),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
            }
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not reserve a worker query test directory",
            ))
        }

        pub(super) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let Ok(base) = fs::canonicalize(std::env::temp_dir()) else {
                return;
            };
            let owned_name = self
                .0
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("LeanRows-worker-query-"));
            if owned_name && self.0.parent() == Some(base.as_path()) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    #[derive(Default)]
    struct FirstWakeGate {
        state: Mutex<(bool, bool)>,
        changed: Condvar,
    }

    impl FirstWakeGate {
        fn callback(&self) {
            let mut state = lock_unpoisoned(&self.state);
            state.0 = true;
            self.changed.notify_all();
            while !state.1 {
                state = match self.changed.wait(state) {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
        }

        fn wait_until_seen(&self, timeout: Duration) -> bool {
            let state = lock_unpoisoned(&self.state);
            if state.0 {
                return true;
            }
            match self
                .changed
                .wait_timeout_while(state, timeout, |value| !value.0)
            {
                Ok((value, _)) => value.0,
                Err(poisoned) => poisoned.into_inner().0.0,
            }
        }

        fn release(&self) {
            let mut state = lock_unpoisoned(&self.state);
            state.1 = true;
            self.changed.notify_all();
        }

        fn arm(&self) {
            let mut state = lock_unpoisoned(&self.state);
            *state = (false, false);
        }
    }

    fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        match mutex.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Longest a worker test that runs Find may take, dropping its worker
    /// included. A worker that stops answering fails the test here instead of
    /// holding the CI job until the job's own limit.
    const WORKER_TEST_LIMIT: Duration = Duration::from_mins(1);

    /// Runs `body` on its own thread and fails when it has not returned within
    /// `limit`. The body owns its worker, so a worker that never joins on drop
    /// fails the test as well. A timed-out thread is left behind and ends with
    /// the test process.
    fn within_time_limit(
        limit: Duration,
        body: fn() -> Result<(), Box<dyn std::error::Error>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("time-limited-worker-test".to_owned())
            .spawn(move || {
                let _ = sender.send(body().map_err(|error| error.to_string()));
            })?;
        match receiver.recv_timeout(limit) {
            Ok(result) => {
                let _ = thread.join();
                result.map_err(Into::into)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("worker test did not finish within {limit:?}"),
            )
            .into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => match thread.join() {
                Err(payload) => std::panic::resume_unwind(payload),
                Ok(()) => Err(io::Error::other("worker test ended without a result").into()),
            },
        }
    }

    /// Drops `worker` on another thread and fails when the drop, which joins
    /// the worker thread, has not returned within `limit`.
    fn drop_within(worker: Worker, limit: Duration) -> io::Result<()> {
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("worker-drop".to_owned())
            .spawn(move || {
                drop(worker);
                let _ = sender.send(());
            })?;
        receiver.recv_timeout(limit).map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!("the worker thread did not join within {limit:?} of the drop"),
            )
        })
    }

    fn wait_event(worker: &Worker, timeout: Duration) -> io::Result<WorkerEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(event) = worker.poll() {
                return Ok(event);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "worker event timed out",
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn wait_complete(worker: &Worker, timeout: Duration) -> io::Result<WorkerEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let event = wait_event(worker, remaining)?;
            if event.phase == WorkerPhase::Complete {
                return Ok(event);
            }
        }
    }

    fn wait_query<F>(
        worker: &Worker,
        query_serial: u64,
        timeout: Duration,
        predicate: F,
    ) -> io::Result<WorkerEvent>
    where
        F: Fn(&WorkerQueryState) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let event = wait_event(worker, remaining)?;
            if event
                .query
                .as_ref()
                .is_some_and(|query| query.query_serial == query_serial && predicate(query))
            {
                return Ok(event);
            }
        }
    }

    fn query_worker(scratch: &TempDirectory, quota: u64) -> io::Result<Worker> {
        Worker::start_for_query_test(Arc::new(|| {}), scratch.path(), quota)
    }

    fn query_hit_files(directory: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            let is_hit = path.file_name().is_some_and(|name| {
                let name = name.to_string_lossy();
                name.starts_with("leanrows-query-v1-") && name.ends_with(".hits")
            });
            if is_hit {
                paths.push(path);
            }
        }
        Ok(paths)
    }

    #[cfg_attr(not(any(windows, unix)), allow(dead_code))]
    fn active_marker_paths(directory: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.file_name().is_some_and(is_query_active_marker_name) {
                paths.push(path);
            }
        }
        paths.sort_unstable();
        Ok(paths)
    }

    fn create_valid_stale_query_file(
        scratch: &Path,
    ) -> Result<PathBuf, Box<dyn std::error::Error>> {
        use crate::document_engine::DocumentEngine;

        let fixture = TempFixture::file("log", b"hit\n")?;
        let token = CancellationToken::new();
        let (engine, _) =
            DocumentEngine::open(fixture.path(), &token, token.snapshot())?.into_parts();
        let (source, format) = engine.query_plan()?.into_parts();
        let config =
            QuerySessionConfig::new(format, 64 * 1_024, 16 * 1_024, 256, 64 * 1_024 * 1_024)?;
        let session = QuerySession::new(source, b"hit", LiteralMatchMode::Exact, config, scratch)?;
        let owned_path = session.scratch_path().to_path_buf();
        let owned_bytes = fs::read(&owned_path)?;
        drop(session);
        fs::write(&owned_path, owned_bytes)?;
        Ok(owned_path)
    }

    #[cfg_attr(not(any(windows, unix)), allow(dead_code))]
    fn marker_name(hex_digit: char) -> String {
        format!(
            "{QUERY_ACTIVE_MARKER_PREFIX}{}{QUERY_ACTIVE_MARKER_SUFFIX}",
            hex_digit.to_string().repeat(32)
        )
    }

    fn cell_text(event: &WorkerEvent, row: u64, column: usize) -> io::Result<String> {
        let cell = event.cache.cell(row, column).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "expected worker cache cell is missing",
            )
        })?;
        let payload = cell.strip_suffix(&[0]).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "worker cache cell has no NUL")
        })?;
        String::from_utf16(payload).map_err(io::Error::other)
    }

    #[test]
    fn workbook_sheet_choices_wrap_in_both_directions() {
        use crate::document_engine::SheetChoice;

        let choice = |index: usize| SheetChoice {
            index,
            name: format!("sheet {index}"),
        };
        let sheets = WorkerSheets {
            choices: vec![choice(1), choice(2), choice(3)],
            current: 3,
        };
        assert_eq!(sheets.position(), Some(2));
        assert_eq!(sheets.adjacent(true), Some(1));
        assert_eq!(sheets.adjacent(false), Some(2));
        let single = WorkerSheets {
            choices: vec![choice(1)],
            current: 1,
        };
        assert_eq!(single.adjacent(true), None);
    }

    #[test]
    fn xlsx_worker_events_carry_the_sheet_list() -> Result<(), Box<dyn std::error::Error>> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/xlsx/openpyxl-features.xlsx");
        let worker = Worker::start(Arc::new(|| {}))?;
        let choices = OpenChoices {
            sheet: Some(2),
            ..OpenChoices::default()
        };
        let serial = worker.submit_path_choices(path, choices);
        let complete = wait_complete(&worker, Duration::from_secs(20))?;
        assert_eq!(complete.serial, serial);
        assert_eq!(complete.progress.indexed_rows, 1_048_576);
        let sheets = complete.sheets.as_deref().ok_or("no sheet list")?;
        assert_eq!(sheets.current, 2);
        assert_eq!(sheets.choices.len(), 3);
        assert_eq!(
            complete.columns.map(UiColumnLayout::kind),
            Some(UiColumnKind::Cells)
        );
        assert_eq!(cell_text(&complete, 0, 1)?, "top-left");
        Ok(())
    }

    #[test]
    fn first_viewport_is_published_before_multi_megabyte_scan_completes()
    -> Result<(), Box<dyn std::error::Error>> {
        let bytes = b"row\n".repeat(1_100_000);
        let fixture = TempFixture::file("log", &bytes)?;
        let gate = Arc::new(FirstWakeGate::default());
        let callback_gate = Arc::clone(&gate);
        let worker = Worker::start(Arc::new(move || callback_gate.callback()))?;
        let serial = worker.submit_path(fixture.path().to_path_buf());
        assert!(gate.wait_until_seen(Duration::from_secs(5)));

        let first = worker.poll().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "first viewport event is missing")
        })?;
        assert_eq!(first.serial, serial);
        assert_eq!(first.phase, WorkerPhase::ViewportReady);
        assert_eq!(first.cached_rows, 128);
        assert!(!first.progress.complete);
        assert_eq!(first.progress.scanned_bytes, 0);
        assert!(first.progress.available_rows >= 128);
        assert_eq!(cell_text(&first, 0, 0)?, "1");
        assert_eq!(cell_text(&first, 0, 1)?, "row");
        gate.release();

        let complete = wait_complete(&worker, Duration::from_secs(10))?;
        assert_eq!(complete.progress.indexed_rows, 1_100_000);
        assert!(complete.progress.complete);
        assert!(Arc::ptr_eq(&first.cache, &complete.cache));
        assert_eq!(complete.cached_rows, 128);
        Ok(())
    }

    #[test]
    fn a_fast_scan_leaves_the_window_time_between_two_reports() {
        let bytes = super::PROGRESS_EVENT_BYTES;
        let interval = super::PROGRESS_EVENT_INTERVAL;
        assert!(super::progress_is_due(bytes, interval));
        assert!(!super::progress_is_due(
            u64::MAX,
            interval.saturating_sub(Duration::from_millis(1))
        ));
        assert!(!super::progress_is_due(bytes - 1, Duration::MAX));
        // Two frames of a 60 Hz screen, and still a report 10 times a second.
        assert!((Duration::from_millis(32)..=Duration::from_millis(100)).contains(&interval));
    }

    #[test]
    fn csv_worker_keeps_fields_independent_and_never_infers_a_header()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"header-like,\"quoted, value\",,\"line1\nline2\",\"say \"\"hi\"\"\",\n",
        )?;
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(fixture.path().to_path_buf());
        let event = wait_complete(&worker, Duration::from_secs(5))?;
        let columns = event
            .columns
            .ok_or_else(|| io::Error::other("CSV column metadata is missing"))?;
        assert_eq!(columns.kind(), UiColumnKind::Fields);
        assert_eq!(columns.data_columns(), 6);
        assert_eq!(cell_text(&event, 0, 0)?, "1");
        assert_eq!(cell_text(&event, 0, 1)?, "header-like");
        assert_eq!(cell_text(&event, 0, 2)?, "quoted, value");
        assert_eq!(cell_text(&event, 0, 3)?, "");
        assert_eq!(cell_text(&event, 0, 4)?, r"line1\nline2");
        assert_eq!(cell_text(&event, 0, 5)?, "say \"hi\"");
        assert_eq!(cell_text(&event, 0, 6)?, "");
        assert_eq!(event.source_truncated_rows, 0);
        assert!(event.is_internally_consistent());
        Ok(())
    }

    #[test]
    fn delimited_columns_cap_grow_only_and_reset_for_a_log_replacement()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut wide = (1..=65)
            .map(|field| format!("field-{field}"))
            .collect::<Vec<_>>()
            .join(",");
        wide.push('\n');
        wide.push_str(&"narrow\n".repeat(200));
        let csv = TempFixture::file("csv", wide.as_bytes())?;
        let log = TempFixture::file("log", b"plain preview\n")?;
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path(csv.path().to_path_buf());
        let initial = wait_complete(&worker, Duration::from_secs(5))?;
        let initial_columns = initial
            .columns
            .ok_or_else(|| io::Error::other("wide CSV column metadata is missing"))?;
        assert_eq!(initial_columns.kind(), UiColumnKind::Fields);
        assert_eq!(initial_columns.data_columns(), 64);
        assert_eq!(initial.source_truncated_rows, 1);
        assert!(initial.cache.cell(0, 65).is_none());

        assert!(worker.request_viewport(serial, 150));
        let narrowed = loop {
            let event = wait_event(&worker, Duration::from_secs(5))?;
            if event.cache_first_row == 150 {
                break event;
            }
        };
        let narrowed_columns = narrowed
            .columns
            .ok_or_else(|| io::Error::other("narrow viewport metadata is missing"))?;
        assert_eq!(narrowed_columns.kind(), UiColumnKind::Fields);
        assert_eq!(narrowed_columns.data_columns(), 64);
        assert_eq!(cell_text(&narrowed, 150, 1)?, "narrow");
        assert!(narrowed.cache.cell(150, 2).is_none());

        worker.submit_path(log.path().to_path_buf());
        let replacement = wait_complete(&worker, Duration::from_secs(5))?;
        let replacement_columns = replacement
            .columns
            .ok_or_else(|| io::Error::other("log column metadata is missing"))?;
        assert_eq!(replacement_columns.kind(), UiColumnKind::Preview);
        assert_eq!(replacement_columns.data_columns(), 1);
        assert_eq!(cell_text(&replacement, 0, 1)?, "plain preview");
        Ok(())
    }

    #[test]
    fn replacement_events_keep_cache_and_wake_only_for_an_empty_slot()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file("txt", &b"row\n".repeat(20_000))?;
        let wakes = Arc::new(AtomicU64::new(0));
        let callback_wakes = Arc::clone(&wakes);
        let worker = Worker::start(Arc::new(move || {
            callback_wakes.fetch_add(1, Ordering::Relaxed);
        }))?;
        worker.submit_path(fixture.path().to_path_buf());
        std::thread::sleep(Duration::from_millis(100));

        let event = worker.poll().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "replacement event is missing")
        })?;
        assert_eq!(event.phase, WorkerPhase::Complete);
        assert_eq!(event.cached_rows, 128);
        assert_eq!(cell_text(&event, 0, 1)?, "row");
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        std::thread::sleep(Duration::from_millis(20));
        assert!(worker.poll().is_none());
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        Ok(())
    }

    #[test]
    fn rapid_open_replacement_cancels_and_filters_stale_document_events()
    -> Result<(), Box<dyn std::error::Error>> {
        let first_fixture = TempFixture::file("log", &b"old\n".repeat(600_000))?;
        let second_fixture = TempFixture::file("log", b"new\n")?;
        let worker = Worker::start(Arc::new(|| {}))?;
        let stale_serial = worker.submit_path(first_fixture.path().to_path_buf());
        let current_serial = worker.submit_path(second_fixture.path().to_path_buf());
        assert_ne!(stale_serial, current_serial);
        assert!(!worker.request_viewport(stale_serial, 10));

        let event = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(event.serial, current_serial);
        assert_eq!(event.path, second_fixture.path());
        assert_eq!(cell_text(&event, 0, 1)?, "new");
        assert_eq!(event.progress.indexed_rows, 1);
        Ok(())
    }

    #[test]
    fn viewport_requests_coalesce_to_latest_absolute_row() -> Result<(), Box<dyn std::error::Error>>
    {
        let fixture = TempFixture::file("txt", &b"value\n".repeat(200))?;
        let gate = Arc::new(FirstWakeGate::default());
        let callback_gate = Arc::clone(&gate);
        let worker = Worker::start(Arc::new(move || callback_gate.callback()))?;
        let serial = worker.submit_path(fixture.path().to_path_buf());
        assert!(gate.wait_until_seen(Duration::from_secs(5)));
        let _first = worker.poll().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "initial viewport event is missing")
        })?;

        assert!(worker.request_viewport(serial, 10));
        assert!(worker.request_viewport(serial, 20));
        assert!(worker.request_viewport(serial, 30));
        gate.release();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let event = wait_event(&worker, deadline.saturating_duration_since(Instant::now()))?;
            if event.cache_first_row == 30 {
                assert_eq!(event.serial, serial);
                assert_eq!(cell_text(&event, 30, 0)?, "31");
                assert_eq!(cell_text(&event, 30, 1)?, "value");
                break;
            }
        }
        Ok(())
    }

    #[test]
    fn empty_invalid_utf8_and_failed_files_have_bounded_cache_events()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            empty_invalid_utf8_and_failed_files_have_bounded_cache_events_body,
        )
    }

    fn empty_invalid_utf8_and_failed_files_have_bounded_cache_events_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let empty = TempFixture::file("csv", b"")?;
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.submit_path(empty.path().to_path_buf());
        let empty_event = wait_complete(&worker, Duration::from_secs(5))?;
        assert!(matches!(
            empty_event.result,
            WorkerResult::Ready { size: 0 }
        ));
        assert_eq!(empty_event.cached_rows, 0);
        assert_eq!(empty_event.progress.indexed_rows, 0);

        // The UTF-8 character keeps the file UTF-8.
        let mut invalid_bytes = "caf\u{e9}\nbad".as_bytes().to_vec();
        invalid_bytes.push(0xff);
        invalid_bytes.push(b'\n');
        let invalid = TempFixture::file("log", &invalid_bytes)?;
        worker.submit_path(invalid.path().to_path_buf());
        let invalid_event = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(cell_text(&invalid_event, 1, 1)?, r"bad\xFF");
        assert_eq!(invalid_event.escaped_non_utf8_rows, 1);

        let missing = std::env::temp_dir().join(format!(
            "leanrows-worker-missing-{}-{}.csv",
            std::process::id(),
            FIXTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let missing_serial = worker.submit_path(missing);
        assert!(
            worker
                .start_query(missing_serial, b"must not start".to_vec(), true)
                .is_none()
        );
        let failed = wait_event(&worker, Duration::from_secs(5))?;
        assert_eq!(failed.phase, WorkerPhase::Failed);
        assert_eq!(failed.cached_rows, 0);
        match &failed.result {
            WorkerResult::Failed { message } => assert!(!message.is_empty()),
            WorkerResult::Ready { .. } => {
                return Err(io::Error::other("missing file unexpectedly opened").into());
            }
        }
        Ok(())
    }

    #[test]
    fn query_is_demand_driven_navigable_and_retained_on_document_progress()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            query_is_demand_driven_navigable_and_retained_on_document_progress_body,
        )
    }

    fn query_is_demand_driven_navigable_and_retained_on_document_progress_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Alpha\n");
        bytes.extend_from_slice(&b"padding\n".repeat(700_000));
        bytes.extend_from_slice(b"ALPHA\n");
        let fixture = TempFixture::file("log", &bytes)?;
        let gate = Arc::new(FirstWakeGate::default());
        let callback_gate = Arc::clone(&gate);
        let worker = Worker::start_for_query_test(
            Arc::new(move || callback_gate.callback()),
            scratch.path(),
            64 * 1_024 * 1_024,
        )?;
        let document_serial = worker.submit_path(fixture.path().to_path_buf());
        assert!(gate.wait_until_seen(Duration::from_secs(5)));
        let first = worker
            .poll()
            .ok_or_else(|| io::Error::other("initial document event is missing"))?;
        assert_eq!(first.phase, WorkerPhase::ViewportReady);

        let query_serial = worker
            .start_query(document_serial, b"alpha".to_vec(), false)
            .ok_or_else(|| io::Error::other("current query was rejected"))?;
        gate.release();
        let first_match = wait_query(&worker, query_serial, Duration::from_secs(15), |query| {
            query.phase == WorkerQueryPhase::MatchReady && query.active_hit_index == Some(0)
        })?;
        let first_state = first_match
            .query
            .as_ref()
            .ok_or_else(|| io::Error::other("first query state is missing"))?;
        assert_eq!(first_state.active_row, Some(0));
        assert!(first_state.scanned_bytes < first_state.source_bytes);
        // The message is the English template, which the window translates.
        assert_eq!(
            first_state.message,
            crate::localization::fill(
                crate::localization::english().search_match,
                &[("number", &1), ("count", &first_state.stored_hits)],
            )
        );
        let progress_deadline = Instant::now() + Duration::from_secs(15);
        let retained_progress = loop {
            let event = wait_event(
                &worker,
                progress_deadline.saturating_duration_since(Instant::now()),
            )?;
            let retains_match = event.query.as_ref().is_some_and(|query| {
                query.query_serial == query_serial
                    && query.phase == WorkerQueryPhase::MatchReady
                    && query.active_hit_index == Some(0)
            });
            if retains_match && (event.progress.scanned_bytes > 0 || event.progress.complete) {
                break event;
            }
        };
        assert!(retained_progress.query.is_some());

        assert!(worker.navigate_query(document_serial, query_serial, QueryDirection::Next));
        let second_match = wait_query(&worker, query_serial, Duration::from_secs(20), |query| {
            query.active_hit_index == Some(1)
        })?;
        let second_state = second_match
            .query
            .as_ref()
            .ok_or_else(|| io::Error::other("second query state is missing"))?;
        assert_eq!(second_state.phase, WorkerQueryPhase::MatchReady);
        assert_eq!(second_state.active_row, Some(700_001));

        assert!(worker.navigate_query(document_serial, query_serial, QueryDirection::Previous));
        let previous = wait_query(&worker, query_serial, Duration::from_secs(5), |query| {
            query.active_hit_index == Some(0)
        })?;
        assert_eq!(
            previous.query.as_ref().and_then(|query| query.active_row),
            Some(0)
        );
        Ok(())
    }

    #[test]
    fn query_honors_csv_record_edges_multiline_fields_and_raw_invalid_bytes()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            query_honors_csv_record_edges_multiline_fields_and_raw_invalid_bytes_body,
        )
    }

    fn query_honors_csv_record_edges_multiline_fields_and_raw_invalid_bytes_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let csv = TempFixture::file("csv", b"row,value\n1,\"Needle\ninside\"\n2,end\n")?;
        let worker = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        let document_serial = worker.submit_path(csv.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(5))?;

        let multiline = worker
            .start_query(document_serial, b"needle\nINSIDE".to_vec(), false)
            .ok_or_else(|| io::Error::other("multiline query was rejected"))?;
        let matched = wait_query(&worker, multiline, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::MatchReady
        })?;
        assert_eq!(
            matched.query.as_ref().and_then(|query| query.active_row),
            Some(1)
        );

        let crossing = worker
            .start_query(document_serial, b"inside\"\n2".to_vec(), true)
            .ok_or_else(|| io::Error::other("record-edge query was rejected"))?;
        let no_crossing = wait_query(&worker, crossing, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::Complete
        })?;
        let no_crossing_state = no_crossing
            .query
            .as_ref()
            .ok_or_else(|| io::Error::other("record-edge query state is missing"))?;
        assert_eq!(no_crossing_state.stored_hits, 0);
        assert_eq!(no_crossing_state.active_row, None);

        let invalid = TempFixture::file("log", &[0xff, b'A', 0xfe, b'\n'])?;
        let invalid_document = worker.submit_path(invalid.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(5))?;
        let raw_query = worker
            .start_query(invalid_document, vec![0xff, b'a', 0xfe], false)
            .ok_or_else(|| io::Error::other("raw-byte query was rejected"))?;
        let raw_match = wait_query(&worker, raw_query, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::MatchReady
        })?;
        assert_eq!(
            raw_match.query.as_ref().and_then(|query| query.active_row),
            Some(0)
        );
        Ok(())
    }

    #[test]
    fn no_match_empty_query_and_stale_serials_fail_without_stale_navigation()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            no_match_empty_query_and_stale_serials_fail_without_stale_navigation_body,
        )
    }

    fn no_match_empty_query_and_stale_serials_fail_without_stale_navigation_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let fixture = TempFixture::file("log", b"alpha\nbeta\n")?;
        let worker = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        let document_serial = worker.submit_path(fixture.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(5))?;
        assert!(
            worker
                .start_query(document_serial.wrapping_add(1), b"x".to_vec(), true)
                .is_none()
        );

        let missing = worker
            .start_query(document_serial, b"missing".to_vec(), true)
            .ok_or_else(|| io::Error::other("no-match query was rejected"))?;
        let complete = wait_query(&worker, missing, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::Complete
        })?;
        let complete_state = complete
            .query
            .as_ref()
            .ok_or_else(|| io::Error::other("no-match state is missing"))?;
        assert_eq!(complete_state.stored_hits, 0);
        assert_eq!(complete_state.active_hit_index, None);
        assert!(!worker.navigate_query(
            document_serial,
            missing.wrapping_add(1),
            QueryDirection::Next
        ));

        let superseded = worker
            .start_query(document_serial, b"alpha".to_vec(), true)
            .ok_or_else(|| io::Error::other("replacement query was rejected"))?;
        let empty = worker
            .start_query(document_serial, Vec::new(), true)
            .ok_or_else(|| io::Error::other("empty query command was rejected"))?;
        assert!(!worker.navigate_query(document_serial, superseded, QueryDirection::Next));
        let failed = wait_query(&worker, empty, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::Failed
        })?;
        assert!(
            failed
                .query
                .as_ref()
                .is_some_and(|query| !query.message.is_empty())
        );
        assert!(query_hit_files(scratch.path())?.is_empty());
        Ok(())
    }

    #[test]
    fn query_quota_is_exact_and_scratch_is_removed_when_worker_drops()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            query_quota_is_exact_and_scratch_is_removed_when_worker_drops_body,
        )
    }

    fn query_quota_is_exact_and_scratch_is_removed_when_worker_drops_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let fixture = TempFixture::file("log", b"x x x\n")?;
        let quota = QUERY_SCRATCH_HEADER_BYTES + 2 * QUERY_HIT_ENTRY_BYTES;
        let worker = query_worker(&scratch, quota)?;
        let document_serial = worker.submit_path(fixture.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(5))?;
        let query_serial = worker
            .start_query(document_serial, b"x".to_vec(), true)
            .ok_or_else(|| io::Error::other("quota query was rejected"))?;
        let _ = wait_query(&worker, query_serial, Duration::from_secs(5), |query| {
            query.active_hit_index == Some(0)
        })?;
        assert!(worker.navigate_query(document_serial, query_serial, QueryDirection::Next));
        let _ = wait_query(&worker, query_serial, Duration::from_secs(5), |query| {
            query.active_hit_index == Some(1)
        })?;
        assert!(worker.navigate_query(document_serial, query_serial, QueryDirection::Next));
        let quota_event = wait_query(&worker, query_serial, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::QuotaExceeded
        })?;
        let quota_state = quota_event
            .query
            .as_ref()
            .ok_or_else(|| io::Error::other("quota state is missing"))?;
        assert_eq!(quota_state.stored_hits, 2);
        assert!(quota_state.message.contains("hit-cache limit"));
        assert_eq!(query_hit_files(scratch.path())?.len(), 1);
        drop(worker);
        assert!(query_hit_files(scratch.path())?.is_empty());
        Ok(())
    }

    #[test]
    fn document_replacement_cancels_query_and_removes_its_scratch()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            document_replacement_cancels_query_and_removes_its_scratch_body,
        )
    }

    fn document_replacement_cancels_query_and_removes_its_scratch_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let first = TempFixture::file("log", &b"old value\n".repeat(100_000))?;
        let replacement = TempFixture::file("log", b"new value\n")?;
        let gate = Arc::new(FirstWakeGate::default());
        gate.release();
        let callback_gate = Arc::clone(&gate);
        let worker = Worker::start_for_query_test(
            Arc::new(move || callback_gate.callback()),
            scratch.path(),
            64 * 1_024 * 1_024,
        )?;
        let first_serial = worker.submit_path(first.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(10))?;
        gate.arm();
        let query_serial = worker
            .start_query(first_serial, b"never present".to_vec(), true)
            .ok_or_else(|| io::Error::other("cancellable query was rejected"))?;
        assert!(gate.wait_until_seen(Duration::from_secs(5)));
        let searching = worker
            .poll()
            .ok_or_else(|| io::Error::other("searching event is missing"))?;
        assert!(searching.query.as_ref().is_some_and(|query| {
            query.query_serial == query_serial && query.phase == WorkerQueryPhase::Searching
        }));
        assert_eq!(query_hit_files(scratch.path())?.len(), 1);

        let replacement_serial = worker.submit_path(replacement.path().to_path_buf());
        assert!(!worker.navigate_query(first_serial, query_serial, QueryDirection::Next));
        gate.release();
        let current = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(current.serial, replacement_serial);
        assert_eq!(current.path, replacement.path());
        assert!(current.query.is_none());
        assert!(query_hit_files(scratch.path())?.is_empty());
        Ok(())
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn atomic_source_rotation_cannot_publish_a_match_from_stale_path_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        within_time_limit(
            WORKER_TEST_LIMIT,
            atomic_source_rotation_cannot_publish_a_match_from_stale_path_identity_body,
        )
    }

    #[cfg(any(windows, unix))]
    fn atomic_source_rotation_cannot_publish_a_match_from_stale_path_identity_body()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let original = TempFixture::file("log", b"old needle\n")?;
        let replacement = TempFixture::file("log", b"new content\n")?;
        let gate = Arc::new(FirstWakeGate::default());
        gate.release();
        let callback_gate = Arc::clone(&gate);
        let worker = Worker::start_for_query_test(
            Arc::new(move || callback_gate.callback()),
            scratch.path(),
            64 * 1_024 * 1_024,
        )?;
        let document_serial = worker.submit_path(original.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(5))?;

        gate.arm();
        let query_serial = worker
            .start_query(document_serial, b"needle".to_vec(), true)
            .ok_or_else(|| io::Error::other("rotation query was rejected"))?;
        assert!(gate.wait_until_seen(Duration::from_secs(5)));
        let searching = worker
            .poll()
            .ok_or_else(|| io::Error::other("rotation query did not start"))?;
        assert!(searching.query.as_ref().is_some_and(|query| {
            query.query_serial == query_serial && query.phase == WorkerQueryPhase::Searching
        }));

        fs::remove_file(original.path())?;
        fs::rename(replacement.path(), original.path())?;
        gate.release();
        let failed = wait_query(&worker, query_serial, Duration::from_secs(5), |query| {
            query.phase == WorkerQueryPhase::Failed
        })?;
        let failed_state = failed
            .query
            .as_ref()
            .ok_or_else(|| io::Error::other("rotation failure state is missing"))?;
        assert_eq!(failed_state.active_hit_index, None);
        assert_eq!(failed_state.active_row, None);
        assert!(failed_state.message.contains("source changed"));
        assert!(query_hit_files(scratch.path())?.is_empty());
        Ok(())
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn leader_exit_with_follower_alive_never_allows_third_worker_recovery()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let leader = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert_eq!(active_marker_paths(scratch.path())?.len(), 1);
        let protected_scratch = create_valid_stale_query_file(scratch.path())?;

        let follower = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(protected_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), 2);
        drop(leader);
        assert_eq!(active_marker_paths(scratch.path())?.len(), 1);

        let third = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(protected_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), 2);
        drop(third);
        drop(follower);
        assert!(active_marker_paths(scratch.path())?.is_empty());

        let recovery = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(!protected_scratch.exists());
        drop(recovery);
        assert!(active_marker_paths(scratch.path())?.is_empty());
        Ok(())
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn crash_stale_marker_is_retired_before_no_live_worker_recovery()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let crashed_marker = scratch.path().join(marker_name('a'));
        fs::write(&crashed_marker, b"")?;
        let stale_scratch = create_valid_stale_query_file(scratch.path())?;

        let worker = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(!crashed_marker.exists());
        assert!(!stale_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), 1);
        drop(worker);
        assert!(active_marker_paths(scratch.path())?.is_empty());
        Ok(())
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn concurrent_startups_serialize_and_all_retain_unique_live_markers()
    -> Result<(), Box<dyn std::error::Error>> {
        const WORKERS: usize = 8;

        let scratch = TempDirectory::new()?;
        let stale_scratch = create_valid_stale_query_file(scratch.path())?;
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let (ready_sender, ready_receiver) = mpsc::channel();
        let mut threads = Vec::new();
        for _ in 0..WORKERS {
            let directory = scratch.path().to_path_buf();
            let thread_release = Arc::clone(&release);
            let sender = ready_sender.clone();
            threads.push(std::thread::spawn(move || -> io::Result<()> {
                let setup = match prepare_query_scratch(directory) {
                    Ok(setup) => {
                        let _ = sender.send(Ok(()));
                        setup
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error.to_string()));
                        return Err(error);
                    }
                };
                let (released, changed) = &*thread_release;
                let state = lock_unpoisoned(released);
                let _state = match changed.wait_while(state, |released| !*released) {
                    Ok(state) => state,
                    Err(poisoned) => poisoned.into_inner(),
                };
                drop(setup);
                Ok(())
            }));
        }
        drop(ready_sender);

        let mut startup_error = None;
        for _ in 0..WORKERS {
            match ready_receiver.recv_timeout(Duration::from_secs(10))? {
                Ok(()) => {}
                Err(error) => startup_error = Some(error),
            }
        }
        if let Some(error) = startup_error {
            let (released, changed) = &*release;
            *lock_unpoisoned(released) = true;
            changed.notify_all();
            for thread in threads {
                let _ = thread.join();
            }
            return Err(error.into());
        }

        assert!(!stale_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), WORKERS);
        let (released, changed) = &*release;
        *lock_unpoisoned(released) = true;
        changed.notify_all();
        for thread in threads {
            thread
                .join()
                .map_err(|_| io::Error::other("query startup test thread panicked"))??;
        }
        assert!(active_marker_paths(scratch.path())?.is_empty());
        Ok(())
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn active_marker_cleanup_is_confined_and_unsafe_candidates_block_recovery()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let outside = TempDirectory::new()?;
        let outside_marker = outside.path().join(marker_name('b'));
        fs::write(&outside_marker, b"")?;
        assert!(remove_owned_active_marker(scratch.path(), &outside_marker).is_err());
        assert!(outside_marker.exists());

        let unsafe_candidate = scratch.path().join(marker_name('c'));
        fs::create_dir(&unsafe_candidate)?;
        let protected_scratch = create_valid_stale_query_file(scratch.path())?;
        let worker = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(unsafe_candidate.is_dir());
        assert!(protected_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), 2);
        drop(worker);
        assert_eq!(
            active_marker_paths(scratch.path())?,
            vec![unsafe_candidate.clone()]
        );

        fs::remove_dir(&unsafe_candidate)?;
        let recovery = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(!protected_scratch.exists());
        drop(recovery);
        assert!(active_marker_paths(scratch.path())?.is_empty());
        assert!(outside_marker.exists());
        Ok(())
    }

    #[test]
    fn worker_startup_recovers_only_valid_engine_owned_stale_query_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let owned_path = create_valid_stale_query_file(scratch.path())?;
        let unrelated = scratch.path().join("notes.txt");
        fs::write(&unrelated, b"keep")?;
        let malformed = scratch
            .path()
            .join("leanrows-query-v1-00000000000000000000000000000000.hits");
        fs::write(&malformed, b"partial")?;

        let worker = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(!owned_path.exists());
        assert!(unrelated.exists());
        assert!(malformed.exists());
        drop(worker);
        Ok(())
    }

    #[test]
    fn drop_cancels_inflight_open_and_joins_worker() -> Result<(), Box<dyn std::error::Error>> {
        let mut bytes = vec![b'x'; 8 * 1_024 * 1_024];
        bytes.push(b'\n');
        let fixture = TempFixture::file("log", &bytes)?;
        let callback_reached = Arc::new(AtomicBool::new(false));
        let callback_flag = Arc::clone(&callback_reached);
        let worker = Worker::start(Arc::new(move || {
            callback_flag.store(true, Ordering::Release);
        }))?;
        worker.submit_path(fixture.path().to_path_buf());
        let started = Instant::now();
        drop(worker);
        assert!(started.elapsed() < Duration::from_secs(5));
        Ok(())
    }

    #[test]
    fn utf8_worker_and_platform_disk_check_cover_display_and_short_space()
    -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Debug)]
        struct LowSpacePlatform;

        impl crate::platform::PlatformHooks for LowSpacePlatform {
            fn free_disk_bytes(&self, _directory: &Path) -> io::Result<u64> {
                Ok(1024)
            }
        }

        let fixture = TempFixture::file("csv", b"b,2\na,1\n")?;
        let platform: Arc<dyn crate::platform::PlatformHooks> = Arc::new(LowSpacePlatform);
        let worker = Worker::start_with_platform(
            Arc::new(|| {}),
            crate::document_engine::CellEncoding::Utf8,
            platform,
        )?;
        let _serial = worker.submit_path(fixture.path().to_path_buf());
        let complete = wait_complete(&worker, Duration::from_secs(5))?;
        assert_eq!(complete.cache.cell_utf8(0, 0), Some("1"));
        assert_eq!(complete.cache.cell_utf8(0, 1), Some("b"));
        assert_eq!(complete.cache.cell_utf8(0, 2), Some("2"));
        let name = complete
            .cache
            .accessible_name(0)
            .map(crate::AccessibleName::as_utf16)
            .unwrap_or_default();
        assert_eq!(
            String::from_utf16_lossy(&name[..name.len().saturating_sub(1)]),
            "Row 1; Column 1: b; Column 2: 2"
        );

        let sort_serial = worker.request_sort(Some(leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        }));
        let deadline = Instant::now() + Duration::from_secs(5);
        let sort_event = loop {
            if let Some(event) = worker.poll()
                && event.sort.as_ref().is_some_and(|state| {
                    state.serial == sort_serial
                        && state.phase == leanrows_core::SortPhase::Cancelled
                        && state.error.is_some()
                })
            {
                break event;
            }
            if Instant::now() > deadline {
                return Err("sort space refusal timed out".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let error_message = sort_event
            .sort
            .and_then(|state| state.error)
            .unwrap_or_default();
        assert!(error_message.contains("free") || error_message.contains("needs"));
        Ok(())
    }

    #[test]
    fn apple_scratch_directory_rule_uses_library_caches_and_ignores_xdg()
    -> Result<(), Box<dyn std::error::Error>> {
        let home = PathBuf::from("/Users/tester");
        let caches = home.join("Library").join("Caches").join("LeanRows");
        assert_eq!(
            super::apple_query_scratch_dir(Some(home.as_os_str()))?,
            caches.join(QUERY_CACHE_DIRECTORY)
        );
        assert_eq!(
            super::apple_sort_scratch_dir(Some(home.as_os_str()))?,
            caches.join(super::SORT_CACHE_DIRECTORY)
        );
        for missing in [None, Some(std::ffi::OsStr::new(""))] {
            let error = super::apple_query_scratch_dir(missing)
                .err()
                .ok_or("expected an error without HOME")?;
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
        }
        Ok(())
    }

    /// macOS keeps application caches in `~/Library/Caches/<app>`, and the
    /// macOS app may write nothing else outside the files it opens.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_scratch_directories_live_in_library_caches() -> Result<(), Box<dyn std::error::Error>>
    {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is required")?);
        let caches = fs::canonicalize(home.join("Library").join("Caches"))?.join("LeanRows");
        let query = super::prepare_default_query_scratch()?;
        assert_eq!(query.directory, caches.join(QUERY_CACHE_DIRECTORY));
        let sort = fs::canonicalize(super::sorting::default_sort_directory()?)?;
        assert_eq!(sort, caches.join(super::SORT_CACHE_DIRECTORY));
        Ok(())
    }

    #[test]
    fn unix_and_windows_scratch_directory_rules_match_platform_contract()
    -> Result<(), Box<dyn std::error::Error>> {
        let xdg_root = std::env::temp_dir().join("leanrows-xdg-cache-test");
        let home_root = std::env::temp_dir().join("leanrows-home-test");

        assert_eq!(
            unix_query_scratch_dir(Some(xdg_root.as_os_str()), Some(home_root.as_os_str()),)?,
            xdg_root.join("leanrows").join(QUERY_CACHE_DIRECTORY)
        );
        assert_eq!(
            unix_query_scratch_dir(None, Some(home_root.as_os_str()))?,
            home_root
                .join(".cache")
                .join("leanrows")
                .join(QUERY_CACHE_DIRECTORY)
        );
        assert_eq!(
            unix_query_scratch_dir(Some(std::ffi::OsStr::new("")), Some(home_root.as_os_str()),)?,
            home_root
                .join(".cache")
                .join("leanrows")
                .join(QUERY_CACHE_DIRECTORY)
        );

        let unset_err = unix_query_scratch_dir(None, None)
            .err()
            .ok_or("expected error when XDG_CACHE_HOME and HOME are unset")?;
        assert_eq!(unset_err.kind(), io::ErrorKind::NotFound);

        let empty_home_err = unix_query_scratch_dir(
            Some(std::ffi::OsStr::new("")),
            Some(std::ffi::OsStr::new("")),
        )
        .err()
        .ok_or("expected error when XDG_CACHE_HOME and HOME are empty")?;
        assert_eq!(empty_home_err.kind(), io::ErrorKind::NotFound);

        let local_app_data = PathBuf::from(r"C:\Users\Tester\AppData\Local");
        assert_eq!(
            windows_query_scratch_dir(Some(local_app_data.as_os_str()))?,
            local_app_data.join("LeanRows").join(QUERY_CACHE_DIRECTORY)
        );
        let missing_win = windows_query_scratch_dir(None)
            .err()
            .ok_or("expected error when LOCALAPPDATA is unset")?;
        assert_eq!(missing_win.kind(), io::ErrorKind::NotFound);
        let empty_win = windows_query_scratch_dir(Some(std::ffi::OsStr::new("")))
            .err()
            .ok_or("expected error when LOCALAPPDATA is empty")?;
        assert_eq!(empty_win.kind(), io::ErrorKind::NotFound);
        #[cfg(windows)]
        if let Some(live_local_app_data) = std::env::var_os("LOCALAPPDATA")
            && !live_local_app_data.is_empty()
        {
            assert_eq!(
                windows_query_scratch_dir(Some(live_local_app_data.as_os_str()))?,
                PathBuf::from(live_local_app_data)
                    .join("LeanRows")
                    .join(QUERY_CACHE_DIRECTORY)
            );
        }

        let fake_home = TempDirectory::new()?;
        let home_setup = prepare_unix_query_scratch_from(None, Some(fake_home.path().as_os_str()))?;
        let expected_home_query = fs::canonicalize(fake_home.path())?
            .join(".cache")
            .join("leanrows")
            .join(QUERY_CACHE_DIRECTORY);
        assert_eq!(home_setup.directory, expected_home_query);
        assert!(home_setup.directory.is_dir());
        drop(home_setup);

        let fake_xdg = TempDirectory::new()?;
        let xdg_setup = prepare_unix_query_scratch_from(
            Some(fake_xdg.path().as_os_str()),
            Some(fake_home.path().as_os_str()),
        )?;
        let expected_xdg_query = fs::canonicalize(fake_xdg.path())?
            .join("leanrows")
            .join(QUERY_CACHE_DIRECTORY);
        assert_eq!(xdg_setup.directory, expected_xdg_query);
        assert!(xdg_setup.directory.is_dir());
        Ok(())
    }

    #[test]
    fn worker_refuses_sort_when_injected_free_space_exceeds_budget_margin()
    -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Debug)]
        struct ShortSpacePlatform;

        impl crate::platform::PlatformHooks for ShortSpacePlatform {
            fn free_disk_bytes(&self, _directory: &Path) -> io::Result<u64> {
                Ok(64 * 1_024 * 1_024)
            }
        }

        let scratch = TempDirectory::new()?;
        let fixture = TempFixture::file("csv", b"b,2\na,1\n")?;
        let worker = Worker::start_for_query_test_with_platform(
            Arc::new(|| {}),
            scratch.path(),
            64 * 1_024 * 1_024,
            Arc::new(ShortSpacePlatform),
        )?;
        let _serial = worker.submit_path(fixture.path().to_path_buf());
        let _ = wait_complete(&worker, Duration::from_secs(5))?;

        let sort_serial = worker.request_sort(Some(leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        }));
        let deadline = Instant::now() + Duration::from_secs(5);
        let sort_event = loop {
            if let Some(event) = worker.poll()
                && event.sort.as_ref().is_some_and(|state| {
                    state.serial == sort_serial
                        && state.phase == leanrows_core::SortPhase::Cancelled
                        && state.error.is_some()
                })
            {
                break event;
            }
            if Instant::now() > deadline {
                return Err("sort space refusal timed out".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let error_message = sort_event
            .sort
            .and_then(|state| state.error)
            .unwrap_or_default();
        assert!(error_message.contains("free disk space"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_two_process_live_marker_blocks_recovery_until_child_is_killed()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::io::{BufRead as _, BufReader, Read as _};
        use std::process::{Child, Command, Stdio};

        struct ChildGuard(Option<Child>);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                if let Some(mut child) = self.0.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }

        if let Some(child_scratch) = std::env::var_os("LEANROWS_UNIX_QUERY_CHILD_SCRATCH") {
            let child_path = PathBuf::from(child_scratch);
            let _worker =
                Worker::start_for_query_test(Arc::new(|| {}), &child_path, 64 * 1_024 * 1_024)?;
            let mut stdout = io::stdout();
            stdout.write_all(b"LEANROWS_CHILD_READY\n")?;
            stdout.flush()?;
            let mut sink = Vec::new();
            let _ = io::stdin().read_to_end(&mut sink);
            return Ok(());
        }

        let scratch = TempDirectory::new()?;
        let exe = std::env::current_exe()?;
        let mut child = Command::new(exe)
            .arg("--exact")
            .arg(
                "worker::tests::unix_two_process_live_marker_blocks_recovery_until_child_is_killed",
            )
            .arg("--nocapture")
            .env("LEANROWS_UNIX_QUERY_CHILD_SCRATCH", scratch.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing child stdout"))?;
        let mut child_guard = ChildGuard(Some(child));
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                return Err(
                    io::Error::other("query lock child exited before signaling readiness").into(),
                );
            }
            if line.trim() == "LEANROWS_CHILD_READY" {
                break;
            }
        }

        assert_eq!(active_marker_paths(scratch.path())?.len(), 1);
        let protected_scratch = create_valid_stale_query_file(scratch.path())?;
        let second = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(protected_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), 2);
        drop(second);

        if let Some(mut running_child) = child_guard.0.take() {
            let _ = running_child.kill();
            let _ = running_child.wait();
        }
        assert_eq!(active_marker_paths(scratch.path())?.len(), 1);

        let recovery = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(!protected_scratch.exists());
        assert_eq!(active_marker_paths(scratch.path())?.len(), 1);
        drop(recovery);
        assert!(active_marker_paths(scratch.path())?.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_same_process_open_file_descriptions_contend_on_startup_and_active_locks()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let first_startup = super::acquire_query_startup_lock(scratch.path())?;
        let startup_path = scratch.path().join(super::QUERY_RECOVERY_LOCK);
        let second_startup = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&startup_path)?;
        assert!(matches!(
            second_startup.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(first_startup);
        second_startup.try_lock()?;
        drop(second_startup);

        let marker = super::QueryActiveMarker::create(scratch.path())?;
        assert!(matches!(
            super::open_active_marker_if_idle(&marker.path)?,
            super::ActiveMarkerState::Live
        ));
        assert!(super::retire_stale_active_markers(scratch.path())?);
        let marker_path = marker.path.clone();
        drop(marker);
        assert!(!marker_path.exists());
        assert!(!super::retire_stale_active_markers(scratch.path())?);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_symlink_active_marker_is_preserved_and_blocks_recovery()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let outside = TempFixture::file("outside", b"keep")?;
        let stale = create_valid_stale_query_file(scratch.path())?;
        let symlink_marker = scratch.path().join(super::fresh_query_active_marker_name());
        std::os::unix::fs::symlink(outside.path(), &symlink_marker)?;

        let worker = query_worker(&scratch, 64 * 1_024 * 1_024)?;
        assert!(stale.exists());
        assert_eq!(fs::read(outside.path())?, b"keep");
        assert!(
            fs::symlink_metadata(&symlink_marker)?
                .file_type()
                .is_symlink()
        );
        drop(worker);
        fs::remove_file(&symlink_marker)?;
        Ok(())
    }

    /// Makes `marker` a file whose delete is pending, as another worker's
    /// marker is while that worker removes it. The returned handle keeps it
    /// listed; Windows deletes it when the handle closes.
    #[cfg(windows)]
    fn marker_with_a_pending_delete(marker: &Path) -> io::Result<fs::File> {
        use std::os::windows::fs::OpenOptionsExt;

        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        const SHARE_READ_WRITE_DELETE: u32 = 0x0000_0007;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;

        let deleting = OpenOptions::new()
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(SHARE_READ_WRITE_DELETE)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(marker)?;
        let still_open = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE_DELETE)
            .open(marker)?;
        // Closing the delete-on-close handle while another handle is open
        // leaves the file listed with its delete pending, and Windows then
        // refuses to open it.
        drop(deleting);
        let refused = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(SHARE_READ_WRITE_DELETE)
            .open(marker)
            .err();
        assert_eq!(
            refused.as_ref().map(io::Error::kind),
            Some(io::ErrorKind::PermissionDenied),
            "{refused:?}"
        );
        Ok(still_open)
    }

    /// Another worker that shuts down removes its own marker without the
    /// startup lock. While its delete is pending, Windows refuses to open
    /// the file with "Access is denied" (os error 5). A starting worker that
    /// lists the marker in that moment must count it as live, not fail.
    #[cfg(windows)]
    #[test]
    fn windows_marker_with_a_pending_delete_counts_as_live()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let marker = scratch.path().join(super::fresh_query_active_marker_name());
        let still_open = marker_with_a_pending_delete(&marker)?;

        assert!(super::retire_stale_active_markers(scratch.path())?);

        drop(still_open);
        assert!(!marker.exists());
        assert!(!super::retire_stale_active_markers(scratch.path())?);
        Ok(())
    }

    /// A starting worker can find a marker idle just before its own worker,
    /// shutting down, starts deleting it. Its removal is then refused while
    /// that delete is pending. The marker is going either way, so the
    /// removal counts as done.
    #[cfg(windows)]
    #[test]
    fn windows_removing_a_marker_whose_delete_is_pending_counts_as_done()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let marker = scratch.path().join(super::fresh_query_active_marker_name());
        let still_open = marker_with_a_pending_delete(&marker)?;

        super::remove_owned_active_marker(scratch.path(), &marker)?;

        drop(still_open);
        assert!(!marker.exists());
        Ok(())
    }

    /// A marker Windows will not open for writing (here a read-only file)
    /// is never removed and blocks recovery, as an unsafe marker does.
    #[cfg(windows)]
    #[test]
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "Windows test: clears the read-only attribute it set so the file can be removed"
    )]
    fn windows_marker_that_cannot_be_opened_for_writing_counts_as_live()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let marker = scratch.path().join(super::fresh_query_active_marker_name());
        fs::write(&marker, b"")?;
        let mut permissions = fs::metadata(&marker)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&marker, permissions.clone())?;

        let retired = super::retire_stale_active_markers(scratch.path());
        let kept = marker.exists();
        permissions.set_readonly(false);
        fs::set_permissions(&marker, permissions)?;
        fs::remove_file(&marker)?;

        assert!(retired?);
        assert!(kept);
        Ok(())
    }

    #[test]
    fn remove_owned_active_marker_refuses_non_marker_names()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = TempDirectory::new()?;
        let unrelated = scratch.path().join("unrelated.bin");
        fs::write(&unrelated, b"keep")?;
        let error = super::remove_owned_active_marker(scratch.path(), &unrelated)
            .err()
            .ok_or("expected non-marker active-marker cleanup refusal")?;
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(unrelated.exists());
        Ok(())
    }
}
