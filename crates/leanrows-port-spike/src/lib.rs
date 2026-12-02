//! Shared core document adapter, virtual grid layout, and CLI parser for the Linux and macOS spikes.

pub mod grid_layout;
#[cfg(target_os = "linux")]
pub mod grid_widget;

use std::cell::RefCell;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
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

/// Parsed command-line options for `spike-gtk` and `spike-appkit`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CliArgs {
    /// Input CSV file path.
    pub path: PathBuf,
    /// Exit after the first rows are painted on screen.
    pub exit_after_first_rows: bool,
    /// After the first rows are painted, scroll to the last row and exit.
    pub scroll_to_last: bool,
}

/// Parses `<FILE> [--exit-after-first-rows] [--scroll-to-last]`.
///
/// # Errors
/// Returns a diagnostic message when arguments are missing or invalid.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<CliArgs, String> {
    let mut path: Option<PathBuf> = None;
    let mut exit_after_first_rows = false;
    let mut scroll_to_last = false;

    for arg in args {
        if arg == "--exit-after-first-rows" {
            exit_after_first_rows = true;
        } else if arg == "--scroll-to-last" {
            scroll_to_last = true;
        } else if arg.to_str().is_some_and(|text| text.starts_with("--")) {
            return Err(format!("unknown option: {}", arg.to_string_lossy()));
        } else if path.is_some() {
            return Err(String::from("expected at most one file path"));
        } else {
            path = Some(PathBuf::from(arg));
        }
    }

    let path = path.ok_or_else(|| {
        String::from("usage: <binary> <FILE> [--exit-after-first-rows] [--scroll-to-last]")
    })?;
    Ok(CliArgs {
        path,
        exit_after_first_rows,
        scroll_to_last,
    })
}

struct RowWindow {
    first_row: u64,
    rows: Vec<Vec<String>>,
}

/// CSV document backed by `leanrows-core`'s `FileSource`, `AdaptiveRowIndex`,
/// and bounded `read_viewport`.
pub struct CsvDocument {
    source: FileSource,
    index: AdaptiveRowIndex,
    row_count: u64,
    data_columns: usize,
    scan_ms: f64,
    cache: RefCell<RowWindow>,
}

impl CsvDocument {
    /// Opens and indexes `path` in bounded memory, then preloads the initial viewport.
    ///
    /// # Errors
    /// Returns a diagnostic message if opening, scanning, or reading row 0 fails.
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

    /// Returns the display string for `row` and `column` (`0` is 1-based row number).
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

        // Align the 128-row window slightly before `row` so backward or
        // bottom-edge scrolling stays inside a single viewport read.
        let window_start = row.saturating_sub(16);
        if let Ok(window) = load_window(&self.source, &self.index, window_start) {
            *self.cache.borrow_mut() = window;
        }
        self.cached_cell(row, data_col).unwrap_or_default()
    }

    /// Ensures the decoded 128-row window covers `[first_row ..= last_row]` when the
    /// visible span fits within `VIEWPORT_ROWS`.
    pub fn ensure_window(&self, first_row: u64, last_row: u64) {
        if self.row_count == 0 || first_row >= self.row_count {
            return;
        }
        let clamped_last = last_row.min(self.row_count - 1).max(first_row);
        let span = clamped_last - first_row + 1;
        {
            let cache = self.cache.borrow();
            let cache_end = cache.first_row.saturating_add(cache.rows.len() as u64);
            if first_row >= cache.first_row && clamped_last < cache_end {
                return;
            }
        }

        let window_len = VIEWPORT_ROWS as u64;
        let slack = window_len.saturating_sub(span) / 2;
        let window_start = first_row.saturating_sub(slack);
        if let Ok(window) = load_window(&self.source, &self.index, window_start) {
            *self.cache.borrow_mut() = window;
        }
    }

    /// Passes pre-decoded fields (`0..data_columns`) for `row` to `f` without cloning strings.
    pub fn with_data_row<R>(&self, row: u64, f: impl FnOnce(&[String]) -> R) -> R {
        if row >= self.row_count {
            return f(&[]);
        }
        {
            let cache = self.cache.borrow();
            if let Some(rel) = row.checked_sub(cache.first_row)
                && let Ok(idx) = usize::try_from(rel)
                && let Some(cells) = cache.rows.get(idx)
            {
                return f(cells);
            }
        }

        let window_start = row.saturating_sub(16);
        if let Ok(window) = load_window(&self.source, &self.index, window_start) {
            *self.cache.borrow_mut() = window;
        }
        let cache = self.cache.borrow();
        if let Some(rel) = row.checked_sub(cache.first_row)
            && let Ok(idx) = usize::try_from(rel)
            && let Some(cells) = cache.rows.get(idx)
        {
            return f(cells);
        }
        f(&[])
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

/// Escapes a string for a single-line JSON value.
#[must_use]
pub fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if c <= '\u{1F}' => {
                let _ = write!(escaped, "\\u{:04X}", u32::from(c));
            }
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{CsvDocument, json_escape, parse_args};

    #[test]
    fn parses_required_and_optional_cli_flags() {
        let parsed = parse_args([
            OsString::from("data.csv"),
            OsString::from("--exit-after-first-rows"),
            OsString::from("--scroll-to-last"),
        ]);
        assert_eq!(
            parsed,
            Ok(super::CliArgs {
                path: PathBuf::from("data.csv"),
                exit_after_first_rows: true,
                scroll_to_last: true,
            })
        );
        assert!(parse_args([OsString::from("--unknown")]).is_err());
        assert!(parse_args([]).is_err());
    }

    #[test]
    fn reads_smoke_csv_via_core_public_api() -> Result<(), String> {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("document-smoke.csv");
        let doc = CsvDocument::open(&fixture)?;
        assert_eq!(doc.row_count(), 1);
        assert_eq!(doc.data_columns(), 4);
        assert_eq!(doc.total_columns(), 5);
        assert_eq!(doc.cell_text(0, 0), "1");
        assert_eq!(doc.cell_text(0, 1), "alpha");
        assert_eq!(doc.cell_text(0, 2), "quoted, value");
        assert_eq!(doc.cell_text(0, 3), "line1\nline2");
        assert_eq!(doc.cell_text(0, 4), "");
        doc.ensure_window(0, 0);
        let row_slice_len = doc.with_data_row(0, |cells| {
            assert_eq!(cells[0], "alpha");
            assert_eq!(cells[1], "quoted, value");
            assert_eq!(cells[2], "line1\nline2");
            cells.len()
        });
        assert_eq!(row_slice_len, 4);
        Ok(())
    }

    #[test]
    fn escapes_json_strings() {
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
    }
}
