//! A text file that other programs write while it is open (ADR 0009),
//! through the worker the windows use.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use leanrows_core::{SortDirection, SortMode, SortRequest};
use leanrows_shell::worker::{
    QueryDirection, Worker, WorkerEvent, WorkerPhase, WorkerQueryPhase, WorkerResult,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Found<T> = Result<T, Box<dyn std::error::Error>>;

const LIMIT: Duration = Duration::from_secs(20);

struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = std::env::temp_dir().join(format!(
            "leanrows-following-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&folder)?;
        Ok(Self(folder))
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Waits for an event. A failure the test did not ask for ends the wait.
fn wait(worker: &Worker, done: impl Fn(&WorkerEvent) -> bool) -> Found<WorkerEvent> {
    let until = Instant::now() + LIMIT;
    let mut last = String::from("no event");
    while Instant::now() < until {
        if let Some(event) = worker.poll() {
            if done(&event) {
                return Ok(event);
            }
            if let WorkerResult::Failed { message } = &event.result {
                return Err(format!("the file failed: {message}").into());
            }
            last = format!("{:?} {:?}", event.phase, event.progress);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err(format!("the event did not come; the last was {last}").into())
}

fn complete(rows: u64) -> impl Fn(&WorkerEvent) -> bool {
    move |event| event.phase == WorkerPhase::Complete && event.progress.available_rows == rows
}

fn open(path: &Path, rows: u64) -> Found<(Worker, u64)> {
    let worker = Worker::start(Arc::new(|| {}))?;
    let serial = worker.submit_path(path.to_path_buf());
    wait(&worker, complete(rows))?;
    Ok((worker, serial))
}

fn lines(count: u32, line: impl Fn(u32) -> String) -> String {
    (0..count).fold(String::new(), |text, row| text + &line(row))
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    OpenOptions::new()
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())
}

fn cell(event: &WorkerEvent, row: u64, column: usize) -> String {
    let text = event.cache.cell(row, column).unwrap_or_default();
    String::from_utf16_lossy(text.strip_suffix(&[0]).unwrap_or(text))
}

#[test]
fn a_writer_is_not_blocked_and_its_rows_appear() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("log.csv", "id,name\n1,one\n")?;
    let mut writer = OpenOptions::new().append(true).open(&path)?;
    // Opened while another program holds it for writing.
    let (worker, _) = open(&path, 2)?;
    for row in 2..5_u64 {
        writer.write_all(format!("{row},row {row}\n").as_bytes())?;
        let event = wait(&worker, complete(row + 1))?;
        assert_eq!(cell(&event, row, 2), format!("row {row}"));
        assert_eq!(cell(&event, 1, 2), "one");
    }
    // And by one that opens the file for each write.
    drop(writer);
    append(&path, "5,row 5\n")?;
    wait(&worker, complete(6))?;
    Ok(())
}

#[test]
fn a_half_written_last_row_is_completed_in_place() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("half.csv", "id,note\n1,\"first li")?;
    let (worker, _) = open(&path, 2)?;
    append(&path, "ne\nsecond line\"\n2,next\n")?;
    let event = wait(&worker, complete(3))?;
    assert_eq!(cell(&event, 1, 2), "first line\\nsecond line");
    assert_eq!(cell(&event, 2, 2), "next");
    Ok(())
}

#[test]
fn rows_far_above_the_end_stay_and_the_new_end_can_be_read() -> TestResult {
    let folder = Folder::new()?;
    let text = lines(50_000, |row| format!("line {row}\n"));
    let path = folder.write("long.log", &text)?;
    let (worker, serial) = open(&path, 50_000)?;
    append(&path, "the newest\n")?;
    let event = wait(&worker, complete(50_001))?;
    assert_eq!(event.cache_first_row, 0);
    assert!(worker.request_viewport(serial, 49_990));
    let event = wait(&worker, |event| event.cache_first_row == 49_990)?;
    assert_eq!(cell(&event, 50_000, 1), "the newest");
    assert_eq!(cell(&event, 49_999, 1), "line 49999");
    Ok(())
}

#[test]
fn a_file_written_anew_in_place_is_shown_again() -> TestResult {
    let folder = Folder::new()?;
    let old = lines(3_000, |row| format!("{row},old\n"));
    let path = folder.write("anew.csv", &old)?;
    let (worker, _) = open(&path, 3_000)?;
    // Shorter, and then longer than before: a longer file is no append.
    fs::write(&path, "a,b\n1,new\n")?;
    let event = wait(&worker, complete(2))?;
    assert_eq!(cell(&event, 1, 2), "new");
    let longer = lines(4_000, |row| format!("{row},third\n"));
    fs::write(&path, longer)?;
    let event = wait(&worker, complete(4_000))?;
    assert_eq!(cell(&event, 1, 2), "third");
    Ok(())
}

#[test]
fn a_change_of_the_same_length_in_the_middle_is_shown() -> TestResult {
    let folder = Folder::new()?;
    let old = lines(9_000, |row| format!("{row:05},a\n"));
    let path = folder.write("same.csv", &old)?;
    let (worker, serial) = open(&path, 9_000)?;
    assert!(worker.request_viewport(serial, 4_500));
    let event = wait(&worker, |event| event.cache_first_row == 4_500)?;
    assert_eq!(cell(&event, 4_500, 2), "a");
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, old.replace("04500,a", "04500,b"))?;
    let event = wait(&worker, |event| {
        complete(9_000)(event) && cell(event, 4_500, 2) == "b"
    })?;
    assert_eq!(event.cache_first_row, 4_500);
    Ok(())
}

#[test]
fn a_replaced_file_and_one_that_comes_back_are_shown() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("saved.csv", "a,b\n1,old\n")?;
    let (worker, _) = open(&path, 2)?;
    let next = folder.write("saved.tmp", "a,b\n1,new\n2,more\n")?;
    fs::rename(&next, &path)?;
    let event = wait(&worker, complete(3))?;
    assert_eq!(cell(&event, 1, 2), "new");

    fs::remove_file(&path)?;
    wait(&worker, |event| event.phase == WorkerPhase::Failed)?;
    folder.write("saved.csv", "a,b\n1,back\n")?;
    let event = wait(&worker, complete(2))?;
    assert_eq!(cell(&event, 1, 2), "back");
    Ok(())
}

#[test]
fn the_separator_of_a_file_opened_while_empty_is_found_later() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("new.csv", "")?;
    let (worker, _) = open(&path, 0)?;
    append(&path, "a;b;c\n1;2;3\n4;5;6\n")?;
    let event = wait(&worker, complete(3))?;
    assert_eq!(cell(&event, 1, 3), "3");
    Ok(())
}

#[test]
fn find_next_reaches_rows_added_after_the_last_match() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("find.log", "needle 1\nother\n")?;
    let (worker, serial) = open(&path, 2)?;
    let query = worker
        .start_query(serial, b"needle".to_vec(), true)
        .ok_or("the search was refused")?;
    let active = |row| {
        move |event: &WorkerEvent| {
            event.query.as_ref().is_some_and(|query| {
                query.phase == WorkerQueryPhase::MatchReady && query.active_row == Some(row)
            })
        }
    };
    wait(&worker, active(0))?;
    assert!(worker.navigate_query(serial, query, QueryDirection::Next));
    wait(&worker, |event| {
        event
            .query
            .as_ref()
            .is_some_and(|query| query.phase == WorkerQueryPhase::Complete)
    })?;
    append(&path, "needle 2\n")?;
    wait(&worker, |event| event.progress.available_rows == 3)?;
    assert!(worker.navigate_query(serial, query, QueryDirection::Next));
    wait(&worker, active(2))?;

    // Written anew: the search starts again from the first match.
    fs::write(&path, "x\nneedle 3\n")?;
    wait(&worker, complete(2))?;
    assert!(worker.navigate_query(serial, query, QueryDirection::Next));
    wait(&worker, active(1))?;
    Ok(())
}

#[test]
fn a_sorted_view_keeps_its_rows_until_the_sort_is_cleared() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("sort.csv", "3,c\n1,a\n2,b\n")?;
    let (worker, _) = open(&path, 3)?;
    let sorted = worker.request_sort(Some(SortRequest {
        column: 0,
        mode: SortMode::Numeric,
        direction: SortDirection::Ascending,
    }));
    let event = wait(&worker, |event| {
        event
            .sort
            .as_ref()
            .is_some_and(|sort| sort.serial == sorted && sort.committed.is_some())
    })?;
    assert_eq!(cell(&event, 0, 2), "a");
    append(&path, "0,z\n")?;
    std::thread::sleep(Duration::from_millis(1_500));
    while let Some(event) = worker.poll() {
        assert_eq!(event.progress.available_rows, 3);
        assert_ne!(event.phase, WorkerPhase::Failed);
    }
    worker.request_sort(None);
    let event = wait(&worker, complete(4))?;
    assert_eq!(cell(&event, 3, 2), "z");
    Ok(())
}

/// Nothing is asked of a quiet file but its size and time.
#[test]
fn a_quiet_file_sends_no_events() -> TestResult {
    let folder = Folder::new()?;
    let path = folder.write("quiet.csv", "a,b\n1,2\n")?;
    let (worker, _) = open(&path, 2)?;
    // Opening it for writing and changing nothing is no change either.
    drop(File::options().append(true).open(&path)?);
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(worker.poll().is_none());
    Ok(())
}
