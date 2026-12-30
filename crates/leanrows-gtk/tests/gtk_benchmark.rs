//! The Linux benchmark: a base build (main, unless the job names another
//! ref) and this build, measured the same way on one runner by
//! `--measure-test` on the two large generated fixtures. It prints a table
//! of both builds' medians and ranges, writes it to the run summary, and
//! fails when this build's medians miss the budget in
//! `leanrows_gtk::budget`, or when its drawing work is more than 15% and
//! 1.0 ms over the base's (`leanrows_gtk::benchmark::regression_failures`).
//! The base itself is never gated.
//!
//! Each fixture gets one unmeasured launch of each build first, so neither
//! build reads it cold; then the builds take turns, the base first in odd
//! runs and this build first in even runs.
//!
//! The job sets `LEANROWS_GTK_BASE_BINARY` and `LEANROWS_GTK_HEAD_BINARY`
//! (copies of each side's `cargo build --release` output, the binary the
//! package ships, taken before the test build relinks it),
//! `LEANROWS_GTK_BASE_NAME`, `LEANROWS_GTK_BASE_COMMIT`,
//! `LEANROWS_GTK_HEAD_COMMIT`, `LEANROWS_GTK_FIXTURES` and
//! `LEANROWS_GTK_BACKEND`. `LEANROWS_GTK_FULL_PLACES` names a full store of
//! remembered places that every launch starts with, and
//! `LEANROWS_GTK_BENCHMARK_ROUNDS` the rounds. It needs a display, so it is ignored in the
//! ordinary test run; CI runs it under `xvfb-run` and `dbus-run-session`.

#![cfg(target_os = "linux")]

mod display;

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::PathBuf;

use leanrows_gtk::benchmark::{
    Builds, FixtureRuns, Sample, budget_failures, regression_failures, table,
};
use leanrows_gtk::budget::{DisplayBackend, RUNS_PER_FIXTURE};

/// Measured launches of each build on each fixture.
fn rounds() -> usize {
    std::env::var("LEANROWS_GTK_BENCHMARK_ROUNDS")
        .ok()
        .and_then(|rounds| rounds.parse().ok())
        .unwrap_or(RUNS_PER_FIXTURE)
}

fn variable(name: &str) -> Result<String, String> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{name} is not set")),
    }
}

/// One launch of `binary` on `path`, checked to be a measurement of that
/// fixture with the Cairo renderer on `backend`. Readings the build does not
/// report are `None`.
fn measure(
    binary: &OsStr,
    path: &std::path::Path,
    rows: u64,
    columns: u64,
    backend: DisplayBackend,
) -> Result<Sample, String> {
    // A full store of remembered places, fresh for each launch: the
    // measurement scrolls, and the next one must open at the top again.
    let store = std::env::temp_dir().join(format!("leanrows-benchmark-{}", std::process::id()));
    if let Some(full) = std::env::var_os("LEANROWS_GTK_FULL_PLACES") {
        std::fs::create_dir_all(&store)
            .and_then(|()| std::fs::copy(full, store.join("places.txt")))
            .map_err(|error| format!("cannot write the store: {error}"))?;
    }
    let output = display::run_binary_with(
        binary,
        &["--measure-test".as_ref(), path.as_os_str()],
        &[("LEANROWS_TEST_PLACES_DIR", store.as_os_str())],
    )?;
    let _ = std::fs::remove_dir_all(&store);
    if !output.success {
        return Err(format!(
            "{} --measure-test failed\nstdout: {}\nstderr: {}",
            binary.display(),
            output.stdout,
            output.stderr
        ));
    }
    let line = display::json_line(&output.stdout).ok_or("no JSON line")?;
    println!("{line}");
    display::valid_measure_line(line, rows, columns, backend)?;
    let number = |key: &str| display::number(line, key);
    let flag = |key: &str| display::boolean(line, key);
    Ok(Sample {
        first_rows_us: number("first_rows_us"),
        pss_first_paint_bytes: number("pss_first_paint_bytes"),
        pss_after_trim_bytes: number("pss_after_trim_bytes"),
        pss_before_scroll_trim_bytes: number("pss_before_scroll_back_trim_bytes"),
        pss_after_scroll_bytes: number("pss_after_scroll_back_bytes"),
        row_jump_us: number("row_jump_us"),
        row_jump_paint_us: number("row_jump_paint_us"),
        row_jump_moved: flag("row_jump_moved"),
        column_jump_us: number("column_jump_us"),
        column_jump_paint_us: number("column_jump_paint_us"),
        column_jump_moved: flag("column_jump_moved"),
    })
}

/// A fixture the job wrote and what the measurement must report for it.
struct Fixture {
    file: &'static str,
    label: &'static str,
    rows: u64,
    columns: u64,
    column_jump_moves: bool,
}

const FIXTURES: [Fixture; 2] = [
    // 3 columns fit in the window, so the column jump has nothing to scroll.
    Fixture {
        file: "shuffled-10000000.csv",
        label: "shuffled 10M x 3",
        rows: 10_000_000,
        columns: 3,
        column_jump_moves: false,
    },
    Fixture {
        file: "wide_1m_64cols.csv",
        label: "wide 1M x 64",
        rows: 1_000_000,
        columns: 64,
        column_jump_moves: true,
    },
];

/// The base and this build on one fixture: one unmeasured launch of each,
/// because the first launch on a fixture reads it cold, then
/// [`rounds`] measured launches of each, taking turns.
fn measure_both(
    base_binary: &std::path::Path,
    head_binary: &std::path::Path,
    fixtures: &std::path::Path,
    fixture: &Fixture,
    backend: DisplayBackend,
) -> Result<(Vec<Sample>, Vec<Sample>), String> {
    let path = fixtures.join(fixture.file);
    let launch = |binary: &std::path::Path| {
        measure(
            binary.as_os_str(),
            &path,
            fixture.rows,
            fixture.columns,
            backend,
        )
        .map_err(|error| format!("{}: {error}", fixture.file))
    };
    launch(base_binary)?;
    launch(head_binary)?;
    let mut base = Vec::new();
    let mut head = Vec::new();
    for run in 0..rounds() {
        if run % 2 == 0 {
            base.push(launch(base_binary)?);
            head.push(launch(head_binary)?);
        } else {
            head.push(launch(head_binary)?);
            base.push(launch(base_binary)?);
        }
    }
    Ok((base, head))
}

#[test]
#[ignore = "needs a display, a base build and LEANROWS_GTK_FIXTURES; CI runs it under Xvfb"]
fn the_branch_meets_the_budget_measured_next_to_the_base() -> Result<(), String> {
    let base_binary = PathBuf::from(variable("LEANROWS_GTK_BASE_BINARY")?);
    let head_binary = PathBuf::from(variable("LEANROWS_GTK_HEAD_BINARY")?);
    let base_name = variable("LEANROWS_GTK_BASE_NAME")?;
    let base_commit = variable("LEANROWS_GTK_BASE_COMMIT")?;
    let head_commit = variable("LEANROWS_GTK_HEAD_COMMIT")?;
    let fixtures = PathBuf::from(variable("LEANROWS_GTK_FIXTURES")?);
    let backend_name = variable("LEANROWS_GTK_BACKEND")?;
    let backend = DisplayBackend::from_name(&backend_name).ok_or(format!(
        "LEANROWS_GTK_BACKEND must be x11 or wayland, not {backend_name}"
    ))?;

    let mut runs: Vec<(Vec<Sample>, Vec<Sample>)> = Vec::new();
    for fixture in &FIXTURES {
        runs.push(measure_both(
            &base_binary,
            &head_binary,
            &fixtures,
            fixture,
            backend,
        )?);
    }

    let size = |path: &PathBuf| {
        std::fs::metadata(path)
            .map(|metadata| metadata.len())
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    let builds = Builds {
        base_name: &base_name,
        base_commit: &base_commit,
        head_commit: &head_commit,
        base_binary_bytes: size(&base_binary)?,
        head_binary_bytes: size(&head_binary)?,
    };
    let same_binary = std::fs::read(&base_binary).map_err(|error| error.to_string())?
        == std::fs::read(&head_binary).map_err(|error| error.to_string())?;
    let fixture_runs: Vec<FixtureRuns<'_>> = FIXTURES
        .iter()
        .zip(&runs)
        .map(|(fixture, (base, head))| FixtureRuns {
            label: fixture.label,
            column_jump_moves: fixture.column_jump_moves,
            base,
            head,
        })
        .collect();
    let text = table(&builds, &fixture_runs, backend);
    let report = format!(
        "## Linux benchmark ({}, {} runs per build and fixture)\n\n{text}\nThe two binaries are {}.\n",
        backend.as_str(),
        rounds(),
        if same_binary {
            "identical"
        } else {
            "different"
        }
    );
    println!("{report}");
    if let Ok(summary) = std::env::var("GITHUB_STEP_SUMMARY")
        && !summary.is_empty()
    {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&summary)
            .map_err(|error| format!("{summary}: {error}"))?;
        file.write_all(report.as_bytes())
            .map_err(|error| format!("{summary}: {error}"))?;
    }
    // The table must name both builds; a table without them is no report.
    assert!(
        text.contains(&format!("| Commit | `{base_commit}` | `{head_commit}` |")),
        "the table does not name both commits:\n{text}"
    );

    let failures: Vec<String> = fixture_runs
        .iter()
        .flat_map(|fixture| {
            let mut failures = budget_failures(
                fixture.label,
                fixture.head,
                fixture.column_jump_moves,
                backend,
            );
            failures.extend(regression_failures(
                fixture.label,
                &base_name,
                fixture.base,
                fixture.head,
            ));
            failures
        })
        .collect();
    assert!(
        failures.is_empty(),
        "the branch misses the budget:\n{}",
        failures.join("\n")
    );
    Ok(())
}
