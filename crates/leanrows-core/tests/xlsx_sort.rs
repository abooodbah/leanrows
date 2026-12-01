//! Sorting a worksheet: text order of the shown text, numeric order of the
//! stored numbers, a large sheet, the temporary files and the limits.
//! Expected orders are worked out by hand from docs/XLSX.md.

use leanrows_core::{
    CancellationToken, FileSource, PositionedRead, SortConfig, SortDirection, SortMode, SortPhase,
    SortRequest, SortResources, SortedOrder, SourceFingerprint, SourceRevision, TextEncoding,
    ViewportFormat, XlsxLimits, XlsxSortSession, XlsxWorkbook,
};
use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const TEXT: SortMode = SortMode::Text;
const NUMERIC: SortMode = SortMode::Numeric;
const UP: SortDirection = SortDirection::Ascending;
const DOWN: SortDirection = SortDirection::Descending;
const MIB: usize = 1024 * 1024;
const GIB: u64 = 1024 * 1024 * 1024;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A private sort folder, removed with everything left in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "leanrows-xlsx-sort-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    /// Entries in the folder: a sort keeps one owner folder while it lives.
    fn entries(&self) -> Result<usize, String> {
        fs::read_dir(&self.0)
            .map(Iterator::count)
            .map_err(|e| e.to_string())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Book {
    source: FileSource,
    workbook: XlsxWorkbook,
    token: CancellationToken,
}

fn book(name: &str) -> Result<Book, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/xlsx")
        .join(name);
    let source = FileSource::open(&path).map_err(|e| e.to_string())?;
    let token = CancellationToken::new();
    let workbook = XlsxWorkbook::open(&source, XlsxLimits::standard(), &token, token.snapshot())
        .map_err(|e| e.to_string())?;
    Ok(Book {
        source,
        workbook,
        token,
    })
}

fn config(column: usize, mode: SortMode, direction: SortDirection, batch: usize) -> SortConfig {
    SortConfig {
        // Not used for a worksheet: the session writes its own keys, in
        // UTF-8.
        format: ViewportFormat::Lines,
        encoding: TextEncoding::Utf8,
        request: SortRequest {
            column,
            mode,
            direction,
        },
        batch_capacity: batch,
        merge_fan_in: 4,
        step_bytes: 4096,
    }
}

fn session(
    book: &Book,
    sheet: usize,
    config: SortConfig,
    resources: &Arc<SortResources>,
    scratch: &Scratch,
) -> Result<XlsxSortSession, String> {
    XlsxSortSession::new(
        &book.source,
        &book.workbook,
        sheet,
        config,
        resources.clone(),
        &scratch.0,
    )
    .map_err(|e| e.to_string())
}

/// Runs a session to the end; the error's text on failure.
fn finish(book: &Book, mut session: XlsxSortSession) -> Result<SortedOrder, String> {
    loop {
        let step = session
            .advance(
                &book.source,
                &book.workbook,
                &book.token,
                book.token.snapshot(),
            )
            .map_err(|e| e.to_string())?;
        match step.phase {
            SortPhase::Complete => return session.into_order().map_err(|e| e.to_string()),
            SortPhase::Cancelled => return Err("cancelled".to_owned()),
            _ => {}
        }
    }
}

fn sort(
    book: &Book,
    sheet: usize,
    config: SortConfig,
    scratch: &Scratch,
) -> Result<SortedOrder, String> {
    let resources = SortResources::new(16 * MIB, 8 * GIB);
    finish(book, session(book, sheet, config, &resources, scratch)?)
}

/// Zero-based sheet rows in sorted order.
fn ranks(order: &SortedOrder) -> Result<Vec<u64>, String> {
    (0..order.len())
        .map(|rank| {
            order
                .xlsx_row(rank)
                .map(|row| row.index())
                .map_err(|e| e.to_string())
        })
        .collect()
}

/// The shown cells of the row at `rank`.
fn cells(order: &SortedOrder, rank: u64) -> Result<Vec<String>, String> {
    let row = order.xlsx_row(rank).map_err(|e| e.to_string())?;
    Ok(row
        .cells()
        .iter()
        .map(|cell| String::from_utf8_lossy(cell.bytes()).into_owned())
        .collect())
}

/// The order of column B of the `Types` sheet of openpyxl-features.xlsx.
fn types_order(mode: SortMode, direction: SortDirection) -> Result<Vec<u64>, String> {
    let book = book("openpyxl-features.xlsx")?;
    let scratch = Scratch::new().map_err(|e| e.to_string())?;
    let order = sort(&book, 1, config(1, mode, direction, 3), &scratch)?;
    ranks(&order)
}

// Column B of `Types`, by zero-based row (see OPENPYXL_TYPES in
// xlsx_fixtures.rs): 0 "value", 1 "plain text", 2 "42", 3 "0.3",
// 4 "-1.5e-10", 5 "TRUE", 6 "FALSE", 7 "2024-02-29" (45351),
// 8 "2024-02-29 13:45:30" (45351.57326388889), 9 "06:30:15"
// (0.2710069444444445), 10 "1999-12-31" (36525), 11 "2000-01-01" (36526),
// 12 "0.25", 13 "12345", 14 "#DIV/0!", 15 "" (formula, no cached value),
// 16 "line1\nline2\ttab  two spaces ", 17 "12:00:00" (1.5),
// 18 "bold and plain", 19 "1900-02-28" (59), 20 "1900-02-29" (60),
// 21 "1900-03-01" (61), 22 "1900-01-00" (0), 23 "-1" (a negative serial
// shown as stored), 24 "2024-03-01 00:00:00" (45351.999999), 25 "007"
// (text).

#[test]
fn text_order_compares_the_shown_text() {
    assert_eq!(
        types_order(TEXT, UP),
        Ok(vec![
            15, 14, 23, 4, 12, 3, 25, 9, 13, 17, 22, 19, 20, 21, 10, 11, 7, 8, 24, 2, 6, 5, 18, 16,
            1, 0
        ])
    );
}

#[test]
fn numeric_order_uses_stored_numbers_so_dates_sort_in_time_order() {
    // Numbers first: dates, times and date-times by their serial, text that
    // reads as a number ("007") as that number. Then text, booleans and
    // errors in text order, then the empty cell.
    assert_eq!(
        types_order(NUMERIC, UP),
        Ok(vec![
            23, 4, 22, 12, 9, 3, 17, 25, 2, 19, 20, 21, 13, 10, 11, 7, 8, 24, 14, 6, 5, 18, 16, 1,
            0, 15
        ])
    );
    // Descending reverses the numbers and the text; the empty cell stays
    // last.
    assert_eq!(
        types_order(NUMERIC, DOWN),
        Ok(vec![
            24, 8, 7, 11, 10, 13, 21, 20, 19, 2, 25, 17, 3, 9, 12, 22, 4, 23, 0, 1, 16, 18, 5, 6,
            14, 15
        ])
    );
}

#[test]
fn sorted_rows_keep_their_shown_cells() {
    let read = || -> Result<Vec<Vec<String>>, String> {
        let book = book("openpyxl-features.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let order = sort(&book, 1, config(1, TEXT, UP, 3), &scratch)?;
        [0, 18, 23]
            .into_iter()
            .map(|rank| cells(&order, rank))
            .collect()
    };
    assert_eq!(
        read(),
        Ok(vec![
            vec!["formula without cached value".to_owned(), String::new()],
            vec![
                "rounds to next day".to_owned(),
                "2024-03-01 00:00:00".to_owned()
            ],
            vec![
                "whitespace".to_owned(),
                "line1\nline2\ttab  two spaces ".to_owned()
            ],
        ])
    );
}

#[test]
fn a_large_sheet_sorts_stably_and_its_pages_come_from_the_sort_files() {
    // xlsxwriter-large.xlsx: row 0 is the header (id, name, amount, date,
    // flag, category); row r from 1 to 120,000 has category
    // ["north", "south", "east", "west"][r % 4] and date 2020-01-01 plus
    // r % 3650 days.
    let run = || -> Result<Vec<String>, String> {
        let book = book("xlsxwriter-large.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let mut seen = Vec::new();
        let order = sort(&book, 0, config(5, TEXT, UP, 8192), &scratch)?;
        seen.push(format!("rows {}", order.len()));
        for rank in [0, 1, 2, 30_000, 30_001, 120_000] {
            let row = order.xlsx_row(rank).map_err(|e| e.to_string())?;
            seen.push(format!("{rank}: {}", row.index()));
        }
        seen.push(cells(&order, 1)?.join("|"));
        drop(order);
        let order = sort(&book, 0, config(3, NUMERIC, DOWN, 8192), &scratch)?;
        for rank in [0, 1, 31, 32, 120_000] {
            let row = order.xlsx_row(rank).map_err(|e| e.to_string())?;
            seen.push(format!("{rank}: {}", row.index()));
        }
        Ok(seen)
    };
    assert_eq!(
        run(),
        Ok(vec![
            "rows 120001".to_owned(),
            // "category" sorts before "east"; equal keys keep sheet order.
            "0: 0".to_owned(),
            "1: 2".to_owned(),
            "2: 6".to_owned(),
            "30000: 119998".to_owned(),
            "30001: 4".to_owned(),
            "120000: 119999".to_owned(),
            "2|name-000002|0.5|2020-01-03|TRUE|east".to_owned(),
            // Latest date first: r % 3650 == 3649, in sheet order; the
            // header's text sorts after every date.
            "0: 3649".to_owned(),
            "1: 7299".to_owned(),
            "31: 116799".to_owned(),
            "32: 3648".to_owned(),
            "120000: 0".to_owned(),
        ])
    );
}

#[test]
fn the_sort_files_are_deleted_on_drop_cancel_and_failure() {
    let run = || -> Result<Vec<String>, String> {
        let book = book("xlsxwriter-large.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let resources = SortResources::new(16 * MIB, 8 * GIB);
        let mut seen = Vec::new();

        // Dropped while reading the sheet.
        let mut started = session(&book, 0, config(1, TEXT, UP, 8192), &resources, &scratch)?;
        for _ in 0..3 {
            started
                .advance(
                    &book.source,
                    &book.workbook,
                    &book.token,
                    book.token.snapshot(),
                )
                .map_err(|e| e.to_string())?;
        }
        seen.push(format!("reading: {}", scratch.entries()?));
        drop(started);
        seen.push(format!(
            "dropped: {} {}",
            scratch.entries()?,
            resources.disk_bytes()
        ));

        // Cancelled: the step reports it and the files go with the session.
        let token = CancellationToken::new();
        let generation = token.snapshot();
        let mut cancelled = session(&book, 0, config(1, TEXT, UP, 8192), &resources, &scratch)?;
        token.cancel();
        let step = cancelled.advance(&book.source, &book.workbook, &token, generation);
        seen.push(format!(
            "cancelled: {}",
            step.map_or_else(|e| e.to_string(), |s| format!("{:?}", s.phase))
        ));
        drop(cancelled);
        seen.push(format!("after cancel: {}", scratch.entries()?));

        // A finished order keeps its files until it is dropped.
        let types = self::book("openpyxl-features.xlsx")?;
        let order = finish(
            &types,
            session(&types, 1, config(1, TEXT, UP, 3), &resources, &scratch)?,
        )?;
        seen.push(format!("order: {}", scratch.entries()?));
        drop(order);
        seen.push(format!(
            "restored: {} {}",
            scratch.entries()?,
            resources.disk_bytes()
        ));

        // Past the disk quota: the sort fails and leaves nothing.
        let small = SortResources::new(16 * MIB, 256 * 1024);
        let failed = finish(
            &book,
            session(&book, 0, config(1, TEXT, UP, 8192), &small, &scratch)?,
        );
        seen.push(format!("quota: {}", failed.err().unwrap_or_default()));
        seen.push(format!(
            "after quota: {} {}",
            scratch.entries()?,
            small.disk_bytes()
        ));
        Ok(seen)
    };
    assert_eq!(
        run(),
        Ok(vec![
            "reading: 1".to_owned(),
            "dropped: 0 0".to_owned(),
            "cancelled: Cancelled".to_owned(),
            "after cancel: 0".to_owned(),
            "order: 1".to_owned(),
            "restored: 0 0".to_owned(),
            "quota: sort scratch quota exceeded".to_owned(),
            "after quota: 0 0".to_owned(),
        ])
    );
}

#[test]
fn the_sort_stays_inside_the_memory_ledger() {
    let run = || -> Result<(u64, u64), String> {
        let book = book("xlsxwriter-large.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        // The worker's settings: 16 MiB ledger, batches of 8,192, 64 runs
        // merged at a time.
        let resources = SortResources::new(16 * MIB, 8 * GIB);
        let mut settings = config(1, TEXT, UP, 8192);
        settings.merge_fan_in = 64;
        settings.step_bytes = 64 * 1024;
        let order = finish(&book, session(&book, 0, settings, &resources, &scratch)?)?;
        let held = resources.memory_bytes();
        drop(order);
        Ok((resources.memory_peak(), held))
    };
    let (peak, held) = run().unwrap_or((u64::MAX, u64::MAX));
    // The CSV sort with the same settings peaks at 6.58 MiB (Windows CI
    // benchmark); reading the sheet adds nothing to that peak because its
    // buffers are released before the sort's own are reserved.
    assert!(peak <= 7 * 1024 * 1024, "peak {peak}");
    assert!(held <= 64 * 1024, "held after the sort {held}");
}

#[test]
fn a_changed_byte_after_the_sheet_data_fails_the_sort() {
    // Only reading the part to its end finds this one.
    let run = || -> Result<SortedOrder, String> {
        let book = book("hostile-crc-after-data.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        sort(&book, 0, config(0, TEXT, UP, 3), &scratch)
    };
    let outcome = run().map(|order| order.len());
    assert!(
        matches!(&outcome, Err(text) if text.starts_with("sort sheet read failed") && text.contains("CRC-32")),
        "{outcome:?}"
    );
}

#[test]
fn a_changed_sheet_byte_fails_the_sort_at_its_crc_check() {
    let run = || -> Result<SortedOrder, String> {
        let book = book("hostile-crc-mismatch.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        sort(&book, 0, config(0, TEXT, UP, 3), &scratch)
    };
    let outcome = run().map(|order| order.len());
    assert!(
        matches!(&outcome, Err(text) if text.starts_with("sort sheet read failed") && text.contains("CRC-32")),
        "{outcome:?}"
    );
}

#[test]
fn rows_that_are_not_stored_sort_as_empty_rows() {
    // The `Sparse` sheet stores A1 "top-left", C3, J10, BR12 (past the 64
    // shown columns) and A1048576 "last row"; every other row is empty.
    let run = || -> Result<Vec<String>, String> {
        let book = book("openpyxl-features.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let order = sort(&book, 2, config(0, TEXT, DOWN, 8192), &scratch)?;
        let mut seen = vec![format!("rows {}", order.len())];
        for rank in [0, 1, 2, 3, 1_048_575] {
            let row = order.xlsx_row(rank).map_err(|e| e.to_string())?;
            seen.push(format!(
                "{rank}: {} {:?}",
                row.index(),
                cells(&order, rank)?
            ));
        }
        Ok(seen)
    };
    assert_eq!(
        run(),
        Ok(vec![
            "rows 1048576".to_owned(),
            "0: 0 [\"top-left\"]".to_owned(),
            "1: 1048575 [\"last row\"]".to_owned(),
            // Empty keys last, in sheet order.
            "2: 1 []".to_owned(),
            "3: 2 [\"\", \"\", \"C3\"]".to_owned(),
            "1048575: 1048574 []".to_owned(),
        ])
    );
}

#[test]
fn quotes_commas_and_line_breaks_in_keys_keep_one_record_per_row() {
    // Column A of edited-sort-quotes.xlsx: 0 `say "hi"`, 1 `a,b`,
    // 2 `line1\nline2`, 3 `"quoted"`, 4 `plain`, 5 `x"`.
    let run = || -> Result<Vec<u64>, String> {
        let book = book("edited-sort-quotes.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        ranks(&sort(&book, 0, config(0, TEXT, UP, 3), &scratch)?)
    };
    assert_eq!(run(), Ok(vec![3, 1, 2, 4, 0, 5]));
}

#[test]
fn workbook_keys_sort_as_utf8_whatever_encoding_the_caller_passes() {
    // Column A of edited-sort-utf8.xlsx: 0 `é` (C3 A9), 1 `Ä` (C3 84),
    // 2 `Ω` (CE A9), 3 `a`. As UTF-8 text the order is a, Ä, é, Ω; the same
    // bytes read as Windows-1252 would put é before Ä. The caller asks for
    // Windows-1252, as a CSV in that encoding would; a workbook's cell text
    // is UTF-8 whatever the caller passes.
    let run = || -> Result<Vec<u64>, String> {
        let book = book("edited-sort-utf8.xlsx")?;
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let mut settings = config(0, TEXT, UP, 3);
        settings.encoding = TextEncoding::Windows1252;
        ranks(&sort(&book, 0, settings, &scratch)?)
    };
    assert_eq!(run(), Ok(vec![3, 1, 0, 2]));
}

/// A workbook whose file times the test can move, as a write to the user's
/// file moves them.
struct Touchable {
    file: FileSource,
    revision: Cell<u128>,
}

impl PositionedRead for Touchable {
    fn size(&self) -> io::Result<u64> {
        self.file.size()
    }

    fn fingerprint(&self) -> io::Result<SourceFingerprint> {
        Ok(SourceFingerprint::with_evidence(
            self.size()?,
            None,
            Some(SourceRevision::new(self.revision.get(), 0)),
        ))
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        self.file.read_at(offset, destination)
    }
}

#[test]
fn a_workbook_that_changes_while_its_sort_reads_fails_the_sort() {
    let run = || -> Result<Vec<String>, String> {
        let book = book("xlsxwriter-large.xlsx")?;
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/xlsx/xlsxwriter-large.xlsx");
        let source = Touchable {
            file: FileSource::open(&path).map_err(|e| e.to_string())?,
            revision: Cell::new(1),
        };
        let scratch = Scratch::new().map_err(|e| e.to_string())?;
        let resources = SortResources::new(16 * MIB, 8 * GIB);
        let mut session = XlsxSortSession::new(
            &source,
            &book.workbook,
            0,
            config(1, TEXT, UP, 8192),
            resources.clone(),
            &scratch.0,
        )
        .map_err(|e| e.to_string())?;
        let generation = book.token.snapshot();
        let mut seen = Vec::new();
        let step = session
            .advance(&source, &book.workbook, &book.token, generation)
            .map_err(|e| e.to_string())?;
        seen.push(format!("{:?}", step.phase));
        // The file changes while the sheet is still being read.
        source.revision.set(2);
        seen.push(
            session
                .advance(&source, &book.workbook, &book.token, generation)
                .map_or_else(|e| e.to_string(), |step| format!("{:?}", step.phase)),
        );
        drop(session);
        seen.push(format!(
            "files {} {}",
            scratch.entries()?,
            resources.disk_bytes()
        ));
        Ok(seen)
    };
    assert_eq!(
        run(),
        Ok(vec![
            "Extracting".to_owned(),
            "sort source changed; reload required".to_owned(),
            "files 0 0".to_owned(),
        ])
    );
}
