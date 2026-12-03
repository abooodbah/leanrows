//! The `leanrows.document-smoke` JSON line, in the same shape the Windows
//! shell prints (`crates/leanrows-app/src/main.rs`), built from the worker
//! event whose cells the grid drew.

use std::fmt::Write as _;

use leanrows_shell::document_engine::UiColumnKind;
use leanrows_shell::worker::{WorkerEvent, WorkerPhase, WorkerResult};

/// First-row data cells shown in the `table.sample` array, as on Windows.
pub const MAX_SAMPLE_CELLS: usize = 4;

/// The longest JSON line the smoke may print, as on Windows.
pub const MAX_DOCUMENT_SMOKE_JSON_BYTES: usize = 64 * 1_024;

/// Worker evidence for one document smoke.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Evidence {
    pub source_bytes: u64,
    pub cache_first_row: u64,
    pub cached_rows: u32,
    /// The row-number cell of the first row.
    pub first_row: String,
    /// The first data cell of the first row.
    pub preview: String,
    /// `None` for a preview document (log, text, JSON Lines); otherwise the
    /// data column count and up to [`MAX_SAMPLE_CELLS`] first-row cells.
    pub table: Option<(u8, Vec<String>)>,
    pub scanned_bytes: u64,
    pub indexed_rows: u64,
    pub available_rows: u64,
    pub scan_complete: bool,
    pub phase: &'static str,
}

/// The four shell checks the JSON reports, each set only by code that
/// checked it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent check, as in the Windows smoke"
)]
pub struct ShellChecks {
    pub controls: bool,
    pub accessibility: bool,
    pub keyboard_focus: bool,
    pub system_colors: bool,
}

impl ShellChecks {
    #[must_use]
    pub const fn all_passed(self) -> bool {
        self.controls && self.accessibility && self.keyboard_focus && self.system_colors
    }
}

/// Whether the event carries a first row the smoke can attest: the Windows
/// shell's rule. Its two checks that cells 0 and 1 of row 0 exist are left
/// out: with UTF-8 cells, a row 0 with a data cell already has both.
#[must_use]
pub fn event_is_usable(event: &WorkerEvent) -> bool {
    let WorkerResult::Ready { size } = &event.result else {
        return false;
    };
    let Some(columns) = event.columns else {
        return false;
    };
    let retained_data_cells = event
        .cache
        .cell_count(0)
        .unwrap_or_default()
        .saturating_sub(1);
    *size == event.progress.source_bytes
        && event.cache_first_row == 0
        && event.cached_rows > 0
        && event.progress.available_rows > 0
        && columns.is_valid()
        && retained_data_cells > 0
        && retained_data_cells <= usize::from(columns.data_columns())
        && event.phase != WorkerPhase::Failed
}

/// The row-zero grid columns that must have been drawn from the cache before
/// the smoke reports: the row number (column 0) and up to two data cells,
/// one bit per column.
#[must_use]
pub fn required_row_zero_columns(event: &WorkerEvent) -> Option<u64> {
    if !event_is_usable(event) {
        return None;
    }
    let data_cells = event.cache.cell_count(0)?.saturating_sub(1).min(2);
    let shift = u32::try_from(data_cells + 1).ok()?;
    1_u64.checked_shl(shift).map(|exclusive| exclusive - 1)
}

/// The evidence of a usable event, or `None`.
#[must_use]
pub fn evidence_from_event(event: &WorkerEvent) -> Option<Evidence> {
    if !event_is_usable(event) {
        return None;
    }
    let WorkerResult::Ready { size } = &event.result else {
        return None;
    };
    let columns = event.columns?;
    let cell = |column: usize| event.cache.cell_utf8(0, column).map(str::to_owned);
    let table = match columns.kind() {
        UiColumnKind::Preview => None,
        UiColumnKind::Fields | UiColumnKind::Cells => {
            let retained = event.cache.cell_count(0)?.saturating_sub(1);
            let sample = (1..=retained.min(MAX_SAMPLE_CELLS))
                .map(cell)
                .collect::<Option<Vec<_>>>()?;
            Some((columns.data_columns(), sample))
        }
    };
    Some(Evidence {
        source_bytes: *size,
        cache_first_row: event.cache_first_row,
        cached_rows: event.cached_rows,
        first_row: cell(0)?,
        preview: cell(1)?,
        table,
        scanned_bytes: event.progress.scanned_bytes,
        indexed_rows: event.progress.indexed_rows,
        available_rows: event.progress.available_rows,
        scan_complete: event.progress.complete,
        phase: match event.phase {
            WorkerPhase::ViewportReady => "viewport_ready",
            WorkerPhase::Scanning => "scanning",
            WorkerPhase::Complete => "complete",
            WorkerPhase::Failed => return None,
        },
    })
}

/// The JSON line, in the Windows shell's field order.
#[must_use]
pub fn document_smoke_json(evidence: &Evidence, shell: ShellChecks) -> String {
    let table = match &evidence.table {
        None => String::new(),
        Some((column_count, sample)) => format!(
            ",\"table\":{{\"column_count\":{column_count},\"sample\":{}}}",
            json_string_array(sample)
        ),
    };
    format!(
        "{{\"schema\":\"leanrows.document-smoke\",\"version\":1,\"source_bytes\":{},\"cache\":{{\"first_row\":{},\"row_count\":{}}},\"row\":{{\"number\":\"{}\",\"preview\":\"{}\"}}{},\"scan\":{{\"scanned_bytes\":{},\"indexed_rows\":{},\"available_rows\":{},\"complete\":{},\"phase\":\"{}\"}},\"shell\":{{\"controls\":{},\"accessibility\":{},\"keyboard_focus\":{},\"system_colors\":{}}}}}",
        evidence.source_bytes,
        evidence.cache_first_row,
        evidence.cached_rows,
        escape_json(&evidence.first_row),
        escape_json(&evidence.preview),
        table,
        evidence.scanned_bytes,
        evidence.indexed_rows,
        evidence.available_rows,
        evidence.scan_complete,
        evidence.phase,
        shell.controls,
        shell.accessibility,
        shell.keyboard_focus,
        shell.system_colors,
    )
}

/// `value` as the inside of a JSON string, escaped as the Windows shell does.
#[must_use]
pub fn escape_json(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\u{08}' => escaped.push_str("\\b"),
            '\u{0C}' => escaped.push_str("\\f"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            control if control <= '\u{1F}' => {
                let _ = write!(escaped, "\\u{:04X}", u32::from(control));
            }
            other => escaped.push(other),
        }
    }
    escaped
}

fn json_string_array(values: &[String]) -> String {
    let mut json = String::from("[");
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            json.push(',');
        }
        json.push('"');
        json.push_str(&escape_json(value));
        json.push('"');
    }
    json.push(']');
    json
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use leanrows_shell::document_engine::CellEncoding;
    use leanrows_shell::platform::portable_platform;
    use leanrows_shell::worker::{Worker, WorkerEvent, WorkerPhase, WorkerResult};
    use leanrows_shell::{CachedRow, DisplayCell, ImmutableRowCache};

    use super::{
        ShellChecks, document_smoke_json, escape_json, event_is_usable, evidence_from_event,
        required_row_zero_columns,
    };

    const ALL_CHECKED: ShellChecks = ShellChecks {
        controls: true,
        accessibility: true,
        keyboard_focus: true,
        system_colors: true,
    };

    /// One worker at a time: on Windows, workers started at the same moment
    /// in one process can fail with "Access is denied" (a worker defect
    /// outside this crate; the shell starts one worker).
    static ONE_WORKER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The worker's last event for a committed fixture, read as the GTK
    /// shell reads it (UTF-8 cells).
    fn final_event(relative: &str) -> Result<WorkerEvent, String> {
        let _one = ONE_WORKER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(relative);
        let worker =
            Worker::start_with_platform(Arc::new(|| {}), CellEncoding::Utf8, portable_platform())
                .map_err(|error| error.to_string())?;
        worker.submit_path(path);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut latest = None;
        while Instant::now() < deadline {
            if let Some(event) = worker.poll() {
                let done =
                    event.progress.complete || matches!(event.result, WorkerResult::Failed { .. });
                latest = Some(event);
                if done {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        latest.ok_or_else(|| format!("{relative}: no worker event"))
    }

    #[test]
    fn the_csv_fixture_prints_the_windows_line() -> Result<(), String> {
        let event = final_event("document-smoke.csv")?;
        let evidence = evidence_from_event(&event).ok_or("no evidence")?;
        assert_eq!(
            document_smoke_json(&evidence, ALL_CHECKED),
            r#"{"schema":"leanrows.document-smoke","version":1,"source_bytes":37,"cache":{"first_row":0,"row_count":1},"row":{"number":"1","preview":"alpha"},"table":{"column_count":4,"sample":["alpha","quoted, value","line1\\nline2",""]},"scan":{"scanned_bytes":37,"indexed_rows":1,"available_rows":1,"complete":true,"phase":"complete"},"shell":{"controls":true,"accessibility":true,"keyboard_focus":true,"system_colors":true}}"#
        );
        Ok(())
    }

    #[test]
    fn a_log_has_no_table_and_a_workbook_has_its_cells() -> Result<(), String> {
        let log = final_event("document-smoke.log")?;
        let evidence = evidence_from_event(&log).ok_or("no log evidence")?;
        assert_eq!(
            document_smoke_json(&evidence, ShellChecks::default()),
            r#"{"schema":"leanrows.document-smoke","version":1,"source_bytes":35,"cache":{"first_row":0,"row_count":2},"row":{"number":"1","preview":"LeanRows document smoke"},"scan":{"scanned_bytes":35,"indexed_rows":2,"available_rows":2,"complete":true,"phase":"complete"},"shell":{"controls":false,"accessibility":false,"keyboard_focus":false,"system_colors":false}}"#
        );
        let workbook = final_event("xlsx/libreoffice-document-smoke.xlsx")?;
        let evidence = evidence_from_event(&workbook).ok_or("no workbook evidence")?;
        assert_eq!(
            evidence.table,
            Some((
                3,
                vec![
                    String::from("alpha"),
                    String::from("quoted, value"),
                    String::from(r"line1\nline2"),
                ]
            ))
        );
        Ok(())
    }

    /// The CSV fixture's last event with one change: it must not be usable.
    fn broken_csv_event(change: impl FnOnce(&mut WorkerEvent)) -> Result<bool, String> {
        let mut event = final_event("document-smoke.csv")?;
        assert!(event_is_usable(&event), "the unchanged event is usable");
        change(&mut event);
        Ok(event_is_usable(&event))
    }

    fn cache_with_row_zero(cells: &[&str]) -> Arc<ImmutableRowCache> {
        let cells = cells
            .iter()
            .map(|cell| DisplayCell::new_utf8(cell))
            .collect();
        Arc::new(ImmutableRowCache::new(vec![CachedRow::new(0, cells)]))
    }

    #[test]
    fn each_clause_of_the_usable_rule_can_refuse_an_event() -> Result<(), String> {
        // 37 bytes on disk; the scan read one byte less.
        assert!(!broken_csv_event(|event| {
            event.result = WorkerResult::Ready { size: 36 };
        })?);
        assert!(!broken_csv_event(|event| event.cache_first_row = 1)?);
        assert!(!broken_csv_event(|event| event.cached_rows = 0)?);
        assert!(!broken_csv_event(|event| event.progress.available_rows = 0)?);
        assert!(!broken_csv_event(|event| event.phase = WorkerPhase::Failed)?);
        // Row 0 with its number and no data cell.
        assert!(!broken_csv_event(
            |event| event.cache = cache_with_row_zero(&["1"])
        )?);
        // Row 0 with five data cells in a 4-column layout.
        assert!(!broken_csv_event(|event| {
            event.cache = cache_with_row_zero(&["1", "a", "b", "c", "d", "e"]);
        })?);
        // Four data cells fit the layout.
        assert!(broken_csv_event(|event| {
            event.cache = cache_with_row_zero(&["1", "a", "b", "c", "d"]);
        })?);
        Ok(())
    }

    #[test]
    fn an_empty_file_gives_no_evidence() -> Result<(), String> {
        let event = final_event("document-smoke-empty.log")?;
        assert!(event.progress.complete);
        assert!(!event_is_usable(&event));
        assert_eq!(evidence_from_event(&event), None);
        assert_eq!(required_row_zero_columns(&event), None);
        Ok(())
    }

    #[test]
    fn the_row_number_and_two_data_cells_must_be_drawn() -> Result<(), String> {
        // Four fields: the row number and the first two of them.
        assert_eq!(
            required_row_zero_columns(&final_event("document-smoke.csv")?),
            Some(0b111)
        );
        // One preview cell: the row number and that cell.
        assert_eq!(
            required_row_zero_columns(&final_event("document-smoke.log")?),
            Some(0b11)
        );
        Ok(())
    }

    #[test]
    fn every_shell_check_must_pass() {
        assert!(ALL_CHECKED.all_passed());
        for unchecked in 0..4 {
            let mut checks = ALL_CHECKED;
            match unchecked {
                0 => checks.controls = false,
                1 => checks.accessibility = false,
                2 => checks.keyboard_focus = false,
                _ => checks.system_colors = false,
            }
            assert!(!checks.all_passed(), "check {unchecked}");
        }
    }

    #[test]
    fn json_text_is_escaped_as_on_windows() {
        assert_eq!(
            escape_json("quote=\" slash=\\ line=\n tab=\t control=\u{1F}"),
            "quote=\\\" slash=\\\\ line=\\n tab=\\t control=\\u001F"
        );
    }
}
