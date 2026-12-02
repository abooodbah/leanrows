//! Dependency-free `leanrows-core` document adapter and Linux `/proc/self/smaps` parser.

pub mod smaps;

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use leanrows_core::{
    AdaptiveRowIndex, CancellationToken, CsvDialect, Decoded, DocumentFormat, EngineLimits,
    FieldProjectionLimits, FileSource, ManagedMemoryBudget, ScanSession, ScanSessionConfig,
    ScanStepStatus, TextEncoding, ViewportFormat, project_delimited_record, read_viewport,
};

const READ_BUFFER_BYTES: usize = 64 * 1_024;
const VIEWPORT_ROWS: usize = 128;
const MAX_RECORD_PREVIEW_BYTES: usize = 4 * 1_024;
const VIEWPORT_PAYLOAD_BYTES: usize = VIEWPORT_ROWS * MAX_RECORD_PREVIEW_BYTES;
const CHECKPOINT_BYTES: usize = 4_096 * std::mem::size_of::<leanrows_core::Checkpoint>();
const SCRATCH_BYTES: usize = 128 * 1_024;
const MANAGED_BUDGET_BYTES: usize = 2 * 1_024 * 1_024;
const CANCELLATION_CHECK_BYTES: usize = 16 * 1_024;
const MAX_PROJECTED_FIELDS: usize = 64;
const MAX_DECODED_BYTES_PER_FIELD: usize = 1_024;

struct RowWindow {
    first_row: u64,
    rows: Vec<Vec<String>>,
}

/// Core-only CSV adapter matching `leanrows_port_spike::CsvDocument`.
pub struct CoreCsvDocument {
    source: FileSource,
    index: AdaptiveRowIndex,
    row_count: u64,
    data_columns: usize,
    scan_ms: f64,
    cache: RefCell<RowWindow>,
}

impl CoreCsvDocument {
    /// Opens and scans `path`, preloading the initial 128-row viewport.
    ///
    /// # Errors
    /// Returns an error if opening, scanning, or decoding the first window fails.
    pub fn open(path: &Path) -> Result<Self, String> {
        let scan_started = Instant::now();
        let source =
            FileSource::open(path).map_err(|error| format!("failed to open source: {error}"))?;
        let mut session =
            ScanSession::new(&source, DocumentFormat::Csv, ScanSessionConfig::default())
                .map_err(|error| format!("failed to start scan: {error}"))?;
        let token = CancellationToken::new();
        let generation = token.snapshot();

        loop {
            let step = session
                .step(&source, READ_BUFFER_BYTES, &token, generation)
                .map_err(|error| format!("scan failed: {error}"))?;
            match step.status() {
                ScanStepStatus::Progress => {}
                ScanStepStatus::Complete => break,
                ScanStepStatus::Cancelled => return Err(String::from("scan cancelled")),
            }
        }

        let row_count = session.record_count();
        let index = session.index().clone();
        let scan_ms = scan_started.elapsed().as_secs_f64() * 1_000.0;

        let initial_window = if row_count == 0 {
            RowWindow {
                first_row: 0,
                rows: Vec::new(),
            }
        } else {
            load_window(&source, &index, 0)?
        };
        let data_columns = initial_window
            .rows
            .first()
            .map_or(1, |row| row.len().clamp(1, MAX_PROJECTED_FIELDS));

        Ok(Self {
            source,
            index,
            row_count,
            data_columns,
            scan_ms,
            cache: RefCell::new(initial_window),
        })
    }

    /// Total logical CSV rows discovered in the file.
    #[must_use]
    pub const fn row_count(&self) -> u64 {
        self.row_count
    }

    /// Data column count inferred from the first row (bounded to 64).
    #[must_use]
    pub const fn data_columns(&self) -> usize {
        self.data_columns
    }

    /// Total displayed columns (`Row` plus data columns).
    #[must_use]
    pub const fn total_columns(&self) -> usize {
        self.data_columns + 1
    }

    /// Time spent opening and scanning the full index, in milliseconds.
    #[must_use]
    pub const fn scan_ms(&self) -> f64 {
        self.scan_ms
    }

    /// Number of sparse checkpoints stored in `AdaptiveRowIndex`.
    #[must_use]
    pub fn checkpoint_count(&self) -> usize {
        self.index.len()
    }

    /// Returns display text for `row` and `column` (`0` is 1-based row number).
    #[must_use]
    pub fn cell_text(&self, row: u64, column: usize) -> String {
        if row >= self.row_count {
            return String::new();
        }
        if column == 0 {
            return (row + 1).to_string();
        }
        let data_col = column - 1;
        if data_col >= self.data_columns {
            return String::new();
        }
        if let Some(value) = self.cached_cell(row, data_col) {
            return value;
        }
        let window_start = row.saturating_sub(16);
        if let Ok(window) = load_window(&self.source, &self.index, window_start) {
            *self.cache.borrow_mut() = window;
        }
        self.cached_cell(row, data_col).unwrap_or_default()
    }

    fn cached_cell(&self, row: u64, data_col: usize) -> Option<String> {
        let cache = self.cache.borrow();
        let rel = row.checked_sub(cache.first_row)?;
        let idx = usize::try_from(rel).ok()?;
        let row_cells = cache.rows.get(idx)?;
        Some(row_cells.get(data_col).cloned().unwrap_or_default())
    }
}

fn load_window(
    source: &FileSource,
    index: &AdaptiveRowIndex,
    first_row: u64,
) -> Result<RowWindow, String> {
    let budget = ManagedMemoryBudget::new(
        MANAGED_BUDGET_BYTES,
        READ_BUFFER_BYTES,
        VIEWPORT_PAYLOAD_BYTES,
        CHECKPOINT_BYTES,
        SCRATCH_BYTES,
    )
    .map_err(|error| format!("invalid managed budget: {error:?}"))?;
    let limits = EngineLimits::new(
        READ_BUFFER_BYTES,
        VIEWPORT_ROWS,
        MAX_RECORD_PREVIEW_BYTES,
        VIEWPORT_PAYLOAD_BYTES,
        CANCELLATION_CHECK_BYTES,
        budget,
    )
    .map_err(|error| format!("invalid engine limits: {error:?}"))?;
    let projection_limits = FieldProjectionLimits::new(
        MAX_PROJECTED_FIELDS,
        MAX_DECODED_BYTES_PER_FIELD,
        MAX_RECORD_PREVIEW_BYTES,
    )
    .map_err(|error| format!("invalid field projection limits: {error:?}"))?;

    let token = CancellationToken::new();
    let generation = token.snapshot();
    let viewport = read_viewport(
        source,
        ViewportFormat::Delimited(CsvDialect::csv()),
        index,
        first_row,
        limits,
        &token,
        generation,
    )
    .map_err(|error| format!("read_viewport failed at row {first_row}: {error:?}"))?;

    let mut rows = Vec::with_capacity(viewport.records().len());
    for record in viewport.records() {
        let projected = project_delimited_record(record, CsvDialect::csv(), projection_limits)
            .map_err(|error| format!("project_delimited_record failed: {error:?}"))?;
        let mut cells = Vec::with_capacity(projected.fields().len());
        for field in projected.fields() {
            cells.push(decode_utf8_display(field.decoded_bytes()));
        }
        rows.push(cells);
    }

    Ok(RowWindow { first_row, rows })
}

fn decode_utf8_display(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for piece in TextEncoding::Utf8.decode(bytes) {
        match piece {
            Decoded::Text(text) => out.push_str(text),
            Decoded::Char(ch) => out.push(ch),
            Decoded::Invalid(byte) => {
                let _ = write!(out, "\\x{byte:02X}");
            }
        }
    }
    out
}
