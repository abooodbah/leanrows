//! Start-up, memory and the scroll gate of the macOS app, on the two large
//! fixtures that `.github/scripts/write_gtk_fixtures.py` writes:
//! `shuffled-10000000.csv` and `wide_1m_64cols.csv`.
//!
//! Each fixture is opened five times with `--measure-test`. Every run is
//! printed, then the medians and how many runs went over each limit. The
//! medians must meet the scroll gate of the GTK app, drawing work at most
//! 16.6 ms and the row jump on screen within 33.3 ms, and the memory gate:
//! a physical footprint of at most 25 MiB after the first rows, after the
//! index and a trim, and back at the top.
//!
//! These need a logged-in macOS session and the fixtures in
//! `LEANROWS_MACOS_FIXTURES`, so they are ignored by default:
//!
//! ```sh
//! LEANROWS_MACOS_FIXTURES=/tmp/fixtures \
//!   cargo test --release -p leanrows-macos --test macos_budget -- --ignored --nocapture
//! ```
#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::process::Command;

use leanrows_macos::measure::{
    FOOTPRINT_BUDGET_BYTES, FRAME_WORK_BUDGET_MICROS, ON_SCREEN_BUDGET_MICROS, median, memory_gate,
    scroll_gate,
};

const RUNS: usize = 5;

#[derive(Debug, Default)]
struct Run {
    rows: u64,
    data_columns: u64,
    window_visible_us: u64,
    first_rows_us: u64,
    scan_complete_us: u64,
    footprint_first_paint: u64,
    footprint_after_index: u64,
    footprint_back_at_top: u64,
    row_jump_draw_us: u64,
    row_jump_on_screen_us: u64,
    row_jump_frames: u64,
    body_ink_samples: u64,
    nudge_requests: u64,
}

/// The unsigned number after `"key":` in a one-line JSON object, or `None`
/// for a missing key or `null`.
fn field(line: &str, key: &str) -> Option<u64> {
    let start = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let digits: String = line[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn fixture(name: &str) -> Result<PathBuf, String> {
    let directory = std::env::var_os("LEANROWS_MACOS_FIXTURES")
        .ok_or("LEANROWS_MACOS_FIXTURES must name the folder with the large fixtures")?;
    let path = PathBuf::from(directory).join(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("{} is missing", path.display()))
    }
}

fn measure_once(path: &PathBuf) -> Result<Run, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_leanrows-macos"))
        .arg("--measure-test")
        .arg(path)
        .output()
        .map_err(|error| format!("could not start the app: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find(|line| line.starts_with("{\"schema\":\"leanrows.macos-measure\""))
        .ok_or_else(|| {
            format!(
                "no measurement (exit {:?}); stderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr)
            )
        })?;
    if !output.status.success() || !line.contains("\"error\":null") {
        return Err(format!("the run failed: {line}"));
    }
    let need = |key: &str| field(line, key).ok_or_else(|| format!("{key} is missing: {line}"));
    Ok(Run {
        rows: need("rows")?,
        data_columns: need("data_columns")?,
        window_visible_us: need("window_visible_us")?,
        first_rows_us: need("first_rows_us")?,
        scan_complete_us: need("scan_complete_us")?,
        footprint_first_paint: need("footprint_first_paint")?,
        footprint_after_index: need("footprint_after_index")?,
        footprint_back_at_top: need("footprint_back_at_top")?,
        row_jump_draw_us: need("row_jump_draw_us")?,
        row_jump_on_screen_us: need("row_jump_on_screen_us")?,
        row_jump_frames: need("row_jump_frames")?,
        body_ink_samples: need("body_ink_samples")?,
        nudge_requests: need("nudge_requests")?,
    })
}

#[allow(clippy::cast_precision_loss, reason = "printing only")]
fn ms(micros: u64) -> String {
    format!("{:.1} ms", micros as f64 / 1000.0)
}

#[allow(clippy::cast_precision_loss, reason = "printing only")]
fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

fn median_of(runs: &[Run], pick: fn(&Run) -> u64) -> u64 {
    let mut values: Vec<u64> = runs.iter().map(pick).collect();
    median(&mut values).unwrap_or_default()
}

fn check_fixture(name: &str, rows: u64, columns: u64) -> Result<(), String> {
    let path = fixture(name)?;
    let mut runs = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        runs.push(measure_once(&path)?);
    }
    println!("{name}: {rows} rows, {columns} data columns, {RUNS} runs on this runner");
    for (index, run) in runs.iter().enumerate() {
        println!(
            "  run {}: window {}, first rows {}, index {}, footprint after first rows {}, \
             after the index and a trim {}, back at the top {}, row jump draw {} on screen {} \
             in {} frames, {} dark samples, {} row request(s) for one stop",
            index + 1,
            ms(run.window_visible_us),
            ms(run.first_rows_us),
            ms(run.scan_complete_us),
            mib(run.footprint_first_paint),
            mib(run.footprint_after_index),
            mib(run.footprint_back_at_top),
            ms(run.row_jump_draw_us),
            ms(run.row_jump_on_screen_us),
            run.row_jump_frames,
            run.body_ink_samples,
            run.nudge_requests,
        );
    }
    let draw = median_of(&runs, |run| run.row_jump_draw_us);
    let on_screen = median_of(&runs, |run| run.row_jump_on_screen_us);
    println!(
        "  median: window {}, first rows {}, index {}, footprint after first paint {}, \
         after the index and a trim {}, back at the top {}, row jump draw {}, on screen {}",
        ms(median_of(&runs, |run| run.window_visible_us)),
        ms(median_of(&runs, |run| run.first_rows_us)),
        ms(median_of(&runs, |run| run.scan_complete_us)),
        mib(median_of(&runs, |run| run.footprint_first_paint)),
        mib(median_of(&runs, |run| run.footprint_after_index)),
        mib(median_of(&runs, |run| run.footprint_back_at_top)),
        ms(draw),
        ms(on_screen),
    );
    for run in &runs {
        if run.rows != rows || run.data_columns != columns {
            return Err(format!(
                "{name}: expected {rows} rows and {columns} columns, got {} and {}",
                run.rows, run.data_columns
            ));
        }
        if run.body_ink_samples == 0 {
            return Err(format!("{name}: the body was drawn with no cell text"));
        }
        // A jump to rows that are not cached, then three quarter-row scrolls
        // in the same turn, before the worker can answer: the rows on screen
        // stay the same, so the grid asks for them once.
        if run.nudge_requests != 1 {
            return Err(format!(
                "{name}: the grid asked {} times for the rows of one stop",
                run.nudge_requests
            ));
        }
        if run.first_rows_us >= run.scan_complete_us {
            return Err(format!(
                "{name}: the first rows came after the index finished ({} >= {} us)",
                run.first_rows_us, run.scan_complete_us
            ));
        }
    }
    // Every run is printed above; these say how many single runs were over
    // a limit the medians are held to.
    let over =
        |pick: fn(&Run) -> u64, limit: u64| runs.iter().filter(|run| pick(run) > limit).count();
    println!(
        "  runs over a limit: row jump draw {} of {RUNS}, on screen {} of {RUNS}; footprint \
         after first rows {} of {RUNS}, after the index {} of {RUNS}, back at the top {} of {RUNS}",
        over(|run| run.row_jump_draw_us, FRAME_WORK_BUDGET_MICROS),
        over(|run| run.row_jump_on_screen_us, ON_SCREEN_BUDGET_MICROS),
        over(|run| run.footprint_first_paint, FOOTPRINT_BUDGET_BYTES),
        over(|run| run.footprint_after_index, FOOTPRINT_BUDGET_BYTES),
        over(|run| run.footprint_back_at_top, FOOTPRINT_BUDGET_BYTES),
    );
    let footprints = |pick: fn(&Run) -> u64| runs.iter().map(pick).collect::<Vec<_>>();
    memory_gate(
        &footprints(|run| run.footprint_first_paint),
        &footprints(|run| run.footprint_after_index),
        &footprints(|run| run.footprint_back_at_top),
    )
    .map_err(|error| format!("{name}: {error}"))?;
    scroll_gate(draw, on_screen).map_err(|error| format!("{name}: {error}"))
}

#[test]
#[ignore = "needs a macOS session and LEANROWS_MACOS_FIXTURES; the macOS CI job runs it"]
fn ten_million_rows_show_before_the_index_ends_and_meet_the_scroll_gate() -> Result<(), String> {
    check_fixture("shuffled-10000000.csv", 10_000_000, 2)
}

#[test]
#[ignore = "needs a macOS session and LEANROWS_MACOS_FIXTURES; the macOS CI job runs it"]
fn one_million_rows_by_63_fields_meet_the_scroll_gate() -> Result<(), String> {
    check_fixture("wide_1m_64cols.csv", 1_000_000, 63)
}

#[test]
fn the_field_reader_takes_numbers_and_refuses_null() {
    let line = "{\"schema\":\"x\",\"rows\":10,\"first_rows_us\":null,\"draw\":0}";
    assert_eq!(field(line, "rows"), Some(10));
    assert_eq!(field(line, "first_rows_us"), None);
    assert_eq!(field(line, "draw"), Some(0));
    assert_eq!(field(line, "missing"), None);
}
