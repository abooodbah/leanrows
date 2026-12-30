//! A file opens where the reader stopped (ADR 0008), through the worker the
//! windows use.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use leanrows_shell::document_engine::OpenChoices;
use leanrows_shell::places::ViewPlace;
use leanrows_shell::worker::{Worker, WorkerEvent, WorkerPhase};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const LIMIT: Duration = Duration::from_secs(30);

/// A folder with a file to open and a store of places.
struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "leanrows-reopening-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        fs::write(&path, text)?;
        Ok(path)
    }

    fn store(&self) -> PathBuf {
        self.0.join("state").join("places.txt")
    }

    fn worker(&self) -> std::io::Result<Worker> {
        let worker = Worker::start(Arc::new(|| {}))?;
        worker.keep_places_in(self.store());
        Ok(worker)
    }

    /// Opens `path`, shows `view` once the file is complete, and closes.
    fn read_to(&self, path: &Path, view: ViewPlace) -> TestResult {
        let worker = self.worker()?;
        let serial = worker.submit_path_resuming(path.to_path_buf());
        wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
        worker.note_view(serial, view);
        Ok(())
    }

    /// The place a fresh open of `path` ends up with.
    fn resumed(&self, path: &Path) -> Result<Option<ViewPlace>, Box<dyn std::error::Error>> {
        let worker = self.worker()?;
        worker.submit_path_resuming(path.to_path_buf());
        let event = wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
        Ok(event.resumed)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait(
    worker: &Worker,
    done: impl Fn(&WorkerEvent) -> bool,
) -> Result<WorkerEvent, Box<dyn std::error::Error>> {
    let until = Instant::now() + LIMIT;
    while Instant::now() < until {
        if let Some(event) = worker.poll() {
            if event.phase == WorkerPhase::Failed {
                return Err(format!("the open failed: {:?}", event.result).into());
            }
            if done(&event) {
                return Ok(event);
            }
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Err("no such event in time".into())
}

fn rows(count: u64) -> String {
    let mut text = String::new();
    for row in 0..count {
        let _ = writeln!(text, "{row},name {row},{}", row * 7);
    }
    text
}

const fn view(row: u64, column: usize) -> ViewPlace {
    ViewPlace { row, column }
}

fn cell(event: &WorkerEvent, row: u64, column: usize) -> Option<String> {
    let units = event.cache.cell(row, column)?;
    Some(
        String::from_utf16_lossy(units)
            .trim_end_matches('\0')
            .to_owned(),
    )
}

#[test]
fn a_file_opens_at_the_row_and_column_it_was_closed_at() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(500_000))?;
    folder.read_to(&path, view(400_000, 2))?;

    let worker = folder.worker()?;
    worker.submit_path_resuming(path);
    // The first event already has the place and its rows.
    let first = wait(&worker, |_| true)?;
    assert_eq!(first.resumed, Some(view(400_000, 2)));
    assert_eq!(cell(&first, 400_000, 1).as_deref(), Some("400000"));
    assert_eq!(cell(&first, 400_095, 1).as_deref(), Some("400095"));
    assert!(first.cache_first_row < 400_000);
    assert!(first.progress.available_rows > 400_095);
    // The same is true when every event before the last one was missed.
    let last = wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
    assert_eq!(last.resumed, Some(view(400_000, 2)));
    assert_eq!(last.progress.available_rows, 500_000);
    Ok(())
}

#[test]
fn a_view_that_rests_is_saved_without_closing() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(3_000))?;
    let worker = folder.worker()?;
    let serial = worker.submit_path_resuming(path.clone());
    wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
    worker.note_view(serial, view(2_000, 0));
    let until = Instant::now() + LIMIT;
    while !folder.store().exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(folder.resumed(&path)?, Some(view(2_000, 0)));
    Ok(())
}

#[test]
fn the_store_holds_no_name_and_no_text() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("secret-name.csv", &rows(3_000))?;
    folder.read_to(&path, view(2_000, 0))?;
    let store = fs::read_to_string(folder.store())?;
    assert!(store.starts_with("v1 "));
    assert!(!store.contains("secret") && !store.contains("name") && !store.contains("csv"));
    assert_eq!(fs::read_to_string(&path)?, rows(3_000));
    Ok(())
}

#[test]
fn a_grown_file_opens_near_the_old_place_and_a_shorter_one_at_its_end() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.log", &rows(300_000))?;
    folder.read_to(&path, view(250_000, 0))?;
    fs::write(&path, rows(400_000))?;
    let worker = folder.worker()?;
    worker.submit_path_resuming(path.clone());
    let first = wait(&worker, |_| true)?;
    assert_eq!(first.resumed, Some(view(250_000, 0)), "at once");
    assert_eq!(
        cell(&first, 250_000, 1).as_deref(),
        Some("250000,name 250000,1750000")
    );
    drop(worker);
    fs::write(&path, rows(100_000))?;
    assert_eq!(folder.resumed(&path)?, Some(view(99_999, 0)));
    fs::write(&path, "")?;
    assert_eq!(folder.resumed(&path)?, None);
    Ok(())
}

#[test]
fn an_edited_file_opens_at_the_same_row_number_with_the_right_rows() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(300_000))?;
    folder.read_to(&path, view(250_000, 1))?;
    // Three short rows at the start: the old row start now lies inside a row,
    // and the rows after it have other numbers.
    fs::write(&path, format!("a\nb\nc\n{}", rows(300_000)))?;
    let worker = folder.worker()?;
    let serial = worker.submit_path_resuming(path);
    let found = wait(&worker, |event| event.resumed.is_some())?;
    assert_eq!(found.resumed, Some(view(250_000, 1)));
    // Rows that come with the place are the right ones too.
    if found.cache.contains_row(250_000) {
        assert_eq!(cell(&found, 250_000, 1).as_deref(), Some("249997"));
    }
    worker.request_viewport(serial, 250_000);
    let shown = wait(&worker, |event| event.cache.contains_row(250_000))?;
    assert_eq!(cell(&shown, 250_000, 1).as_deref(), Some("249997"));
    Ok(())
}

#[test]
fn a_row_number_an_edit_made_wrong_is_put_right_by_the_scan() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(300_000))?;
    folder.read_to(&path, view(250_000, 0))?;
    // One more row in the same number of bytes: nothing around the place
    // changed, but every row after the edit has another number.
    let edited = rows(300_000).replacen("1000,name", "1000\nname", 1);
    fs::write(&path, edited)?;
    let worker = folder.worker()?;
    let serial = worker.submit_path_resuming(path);
    // The rows on screen are put right without being asked for.
    let complete = wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
    assert_eq!(cell(&complete, 250_000, 1).as_deref(), Some("249999"));
    worker.request_viewport(serial, 250_000);
    let shown = wait(&worker, |event| {
        event.phase == WorkerPhase::ViewportReady && event.cache.contains_row(250_000)
    })?;
    assert_eq!(cell(&shown, 250_000, 1).as_deref(), Some("249999"));
    assert_eq!(shown.progress.available_rows, 300_001);
    Ok(())
}

#[test]
fn rows_above_the_place_come_once_the_scan_has_them() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(500_000))?;
    folder.read_to(&path, view(450_000, 0))?;
    let worker = folder.worker()?;
    let serial = worker.submit_path_resuming(path);
    wait(&worker, |_| true)?;
    assert!(worker.request_source_row(serial, 300_000));
    let shown = wait(&worker, |event| event.cache.contains_row(300_000))?;
    assert_eq!(cell(&shown, 300_000, 1).as_deref(), Some("300000"));
    assert!(shown.progress.available_rows > 450_000);
    Ok(())
}

#[test]
fn closing_before_the_place_is_found_keeps_it() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(3_000))?;
    folder.read_to(&path, view(2_000, 1))?;
    let saved = fs::read_to_string(folder.store())?;
    // One row and a gigabyte of nothing: the scan is busy for a long time.
    fs::write(&path, "x\n")?;
    let file = fs::OpenOptions::new().write(true).open(&path)?;
    file.set_len(1 << 30)?;
    drop(file);
    let worker = folder.worker()?;
    let serial = worker.submit_path_resuming(path);
    let first = wait(&worker, |_| true)?;
    assert_eq!(first.resumed, None);
    worker.note_view(serial, view(0, 0));
    drop(worker);
    assert_eq!(fs::read_to_string(folder.store())?, saved);
    Ok(())
}

#[test]
fn a_reload_and_a_choice_open_at_the_top_and_make_it_the_place() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(3_000))?;
    folder.read_to(&path, view(2_000, 0))?;
    {
        let worker = folder.worker()?;
        worker.submit_path_choices(path.clone(), OpenChoices::default());
        let event = wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
        assert_eq!(event.resumed, None);
        assert_eq!(event.cache_first_row, 0);
    }
    assert_eq!(folder.resumed(&path)?.unwrap_or_default(), view(0, 0));
    Ok(())
}

#[test]
fn a_sorted_view_is_not_a_place() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(3_000))?;
    folder.read_to(&path, view(2_000, 0))?;
    let worker = folder.worker()?;
    let serial = worker.submit_path_resuming(path.clone());
    wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
    worker.request_sort(Some(leanrows_core::SortRequest {
        column: 0,
        mode: leanrows_core::SortMode::Text,
        direction: leanrows_core::SortDirection::Descending,
    }));
    wait(&worker, |event| {
        event
            .sort
            .as_ref()
            .is_some_and(|sort| sort.committed.is_some())
    })?;
    worker.note_view(serial, view(10, 0));
    drop(worker);
    assert_eq!(folder.resumed(&path)?, Some(view(2_000, 0)));
    Ok(())
}

#[test]
fn a_workbook_opens_on_its_sheet_and_row() -> TestResult {
    let folder = Folder::new()?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/xlsx/openpyxl-features.xlsx");
    let path = folder.0.join("a.xlsx");
    fs::copy(source, &path)?;
    let opened = |worker: &Worker| wait(worker, |event| event.phase == WorkerPhase::Complete);
    {
        let worker = folder.worker()?;
        worker.submit_path_resuming(path.clone());
        let sheets = opened(&worker)?.sheets.ok_or("no sheets")?;
        let other = sheets.adjacent(true).ok_or("one sheet")?;
        let choices = OpenChoices {
            sheet: Some(other),
            ..OpenChoices::default()
        };
        let serial = worker.submit_path_choices(path.clone(), choices);
        assert_eq!(opened(&worker)?.sheets.map(|s| s.current), Some(other));
        worker.note_view(serial, view(1, 0));
        drop(worker);

        let worker = folder.worker()?;
        worker.submit_path_resuming(path.clone());
        let first = wait(&worker, |_| true)?;
        assert_eq!(first.sheets.map(|s| s.current), Some(other));
        assert_eq!(first.resumed, Some(view(1, 0)));
    }
    Ok(())
}

#[test]
fn no_store_means_no_places_and_a_damaged_one_does_not_stop_a_file() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("a.csv", &rows(3_000))?;
    folder.read_to(&path, view(2_000, 0))?;
    {
        let worker = Worker::start(Arc::new(|| {}))?;
        let serial = worker.submit_path_resuming(path.clone());
        let event = wait(&worker, |event| event.phase == WorkerPhase::Complete)?;
        assert_eq!(event.resumed, None);
        worker.note_view(serial, view(1_000, 0));
    }
    assert_eq!(folder.resumed(&path)?, Some(view(2_000, 0)));
    fs::write(folder.store(), [0xff, 0, 13, 10, 0x76])?;
    assert_eq!(folder.resumed(&path)?, None);
    Ok(())
}
