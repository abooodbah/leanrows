#![deny(unsafe_code)]

//! Native Windows shell primitives for `LeanRows`.
//!
//! The public API is safe Rust. All Win32 pointer and handle operations live in
//! the private `native` module, whose module-level lint exception is deliberate
//! and narrow.

#[cfg(windows)]
#[allow(unsafe_code)]
mod native;
#[cfg(not(windows))]
mod native_stub;

pub use leanrows_shell::{
    AccessibleName, CachedRow, CoalescingMailbox, DisplayCell, ImmutableRowCache,
    MAX_ACCESSIBLE_NAME_UTF16_UNITS, MailboxClosed, SendOutcome, SlidingRowWindow, localization,
    update,
};
#[cfg_attr(not(windows), allow(unused_imports))]
use leanrows_shell::{columns, document_engine, scroll, shortcuts, sort_coordinator, worker, zoom};

use std::fmt;
use std::path::PathBuf;

/// Options used to start the native shell.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag selects one automation mode, and startup refuses more than one"
)]
#[derive(Debug, Default)]
pub struct ShellOptions {
    /// Files supplied on the command line. Each one opens in its own tab.
    pub initial_paths: Vec<PathBuf>,
    /// Create and verify the native controls, then exit without user input.
    pub smoke_test: bool,
    /// Verify that one real document row reaches the owner-data grid, then exit.
    pub document_smoke_test: bool,
    /// Exercise whole-document sorting through native header actions.
    pub sort_smoke_test: bool,
    /// Press Alt+Page Down and Alt+Page Up through the accelerator table on
    /// a workbook and on a file with one sheet: the first file is the
    /// workbook, the second the other file.
    pub sheet_smoke_test: bool,
    /// Exercises reopening a file where the reader stopped: the first file is
    /// a long and wide CSV, the second any other file. It needs the folder
    /// named by `LEANROWS_TEST_PLACES_DIR`.
    pub places_smoke_test: bool,
    /// The update check's test hooks; all empty in an ordinary launch.
    pub update_test: UpdateTestOptions,
}

/// The update check's test hooks (docs/update-check.md). Any of them puts
/// the launch in test mode: the reader's own update values are neither read
/// nor written, and a check runs only against a local test server.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UpdateTestOptions {
    /// Some `--update-check-*` argument was given.
    pub test_hook: bool,
    /// `--update-check-url`: ask this address on 127.0.0.1 instead of GitHub.
    pub endpoint: Option<update::LocalEndpoint>,
    /// `--update-check-now`: read the clock as this time.
    pub now: Option<i64>,
    /// `--update-check-store`: keep the values under
    /// `HKCU\Software\LeanRows-tests\<name>`.
    pub store: Option<String>,
}

/// Worker and grid evidence captured by the document smoke path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentSmokeEvidence {
    /// Opened source size reported by the worker.
    pub source_bytes: u64,
    /// Absolute row at the beginning of the transferred immutable cache.
    pub cache_first_row: u64,
    /// Number of rows retained in the transferred cache.
    pub cached_rows: u32,
    /// Bounded row-number cell actually retained for the first row.
    pub first_row: String,
    /// Bounded preview cell actually retained for the first row.
    pub preview: String,
    /// Semantic shape of the data columns displayed after the row number.
    pub column_kind: DocumentSmokeColumnKind,
    /// Bounded number of data columns exposed by the worker event.
    pub data_columns: u8,
    /// Up to four independently decoded first-row data cells.
    pub sample_cells: Vec<String>,
    /// Bytes scanned when the first usable worker event reached the grid.
    pub scanned_bytes: u64,
    /// Rows indexed when the first usable worker event reached the grid.
    pub indexed_rows: u64,
    /// Rows made available to the native virtual list at that point.
    pub available_rows: u64,
    /// Whether full indexing had already completed.
    pub scan_complete: bool,
    /// Worker phase that supplied the cache.
    pub phase: DocumentSmokePhase,
}

/// Column shape observed by the real document smoke path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentSmokeColumnKind {
    /// LOG, TXT, JSONL, and NDJSON expose one preview column.
    Preview,
    /// CSV and TSV expose independently decoded field columns.
    Fields,
    /// XLSX exposes workbook cells under the sheet's column letters.
    Cells,
}

/// Successful worker phase observed by the document smoke path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentSmokePhase {
    /// The first bounded viewport was ready before full indexing.
    ViewportReady,
    /// A later incremental progress event supplied the current cache.
    Scanning,
    /// The source was fully indexed before the event was consumed.
    Complete,
}

/// Evidence returned after the shell message loop exits.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each smoke flag records an independent fail-closed native assertion"
)]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ShellOutcome {
    /// True only after the native sorting workflow passed its fixture checks.
    pub sort_smoke_verified: bool,
    /// True only after the sheet keys passed their native workflow checks.
    pub sheet_smoke_verified: bool,
    /// Set only after the places smoke passed: whether this was the second
    /// launch, which found the place the first one left.
    pub places_smoke_reopened: Option<bool>,
    /// True only when smoke mode verified both native child controls.
    pub smoke_controls_verified: bool,
    /// True only when smoke mode retrieved the expected owner-data item name.
    pub smoke_accessibility_verified: bool,
    /// True only when smoke mode transferred keyboard focus to the row grid.
    pub smoke_keyboard_focus_verified: bool,
    /// True only when smoke mode verified the system-color/high-contrast path.
    pub smoke_system_colors_verified: bool,
    /// Real document evidence, present only after a successful document smoke.
    pub document_smoke: Option<DocumentSmokeEvidence>,
}

/// A shell startup or message-loop failure.
#[derive(Debug)]
pub struct ShellError {
    message: String,
}

impl ShellError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ShellError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ShellError {}

/// Runs the platform shell until its main window closes.
///
/// # Errors
///
/// Returns [`ShellError`] if native initialization, control creation, or the
/// Windows message loop fails.
pub fn run_shell(options: ShellOptions) -> Result<ShellOutcome, ShellError> {
    #[cfg(windows)]
    {
        native::run(options)
    }

    #[cfg(not(windows))]
    {
        native_stub::run(options)
    }
}

/// The message shown when the shell cannot start, in the reader's interface
/// language: their saved choice, or the Windows display language.
#[must_use]
pub fn startup_error_text(error: &ShellError) -> String {
    #[cfg(windows)]
    native::load_interface_language();
    localization::fill(
        localization::strings().startup_failed,
        &[(
            "error",
            &localization::translate_message(&error.to_string()),
        )],
    )
}

/// Shows a bounded native error dialog for an ordinary interactive startup.
///
/// Automation callers should write diagnostics to their redirected standard
/// handles instead; this function is intentionally modal.
pub fn show_startup_error(message: &str) {
    #[cfg(windows)]
    {
        native::show_startup_error(message);
    }

    #[cfg(not(windows))]
    {
        native_stub::show_startup_error(message);
    }
}
