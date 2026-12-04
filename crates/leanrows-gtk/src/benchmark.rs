//! The Linux benchmark: main and a branch built and measured on one runner
//! by `--measure-test`, the table the job prints, and the gate the branch's
//! medians must pass. The gate is the budget in [`crate::budget`], the same
//! rule `tests/gtk_budget.rs` applies, and a comparison of the drawing work
//! with the base's: [`regression_failures`].
//!
//! A reading is `None` when a build does not report it, such as a base that
//! predates a new field: the table shows `n/a`, and a branch reading that is
//! missing fails the gate.

use std::fmt::Write as _;

use crate::budget::{
    DisplayBackend, FRAME_WORK_BUDGET_MICROS, MIN_TRIM_RELEASE_BYTES, frame_work_within_budget,
    median, on_screen_within_budget, pss_within_budget, trim_released_memory,
};

/// The branch's median drawing work for a jump's frame fails when it is
/// more than this many percent over the base's median...
pub const DRAWING_REGRESSION_PERCENT: u64 = 15;

/// ... and also more than this many microseconds over it. Both must be
/// passed, so a small reading's run-to-run spread does not fail it.
pub const DRAWING_REGRESSION_MICROS: u64 = 1_000;

/// One `--measure-test` launch, as the benchmark reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// From the start of `main` (after the dynamic libraries load) until the
    /// first rows are painted.
    pub first_rows_us: Option<u64>,
    /// PSS after first paint, before and after `trim_heap`.
    pub pss_first_paint_bytes: Option<u64>,
    pub pss_after_trim_bytes: Option<u64>,
    /// PSS after the jumps and back at the top, before and after `trim_heap`.
    pub pss_before_scroll_trim_bytes: Option<u64>,
    pub pss_after_scroll_bytes: Option<u64>,
    /// The jump to the last row: until on screen, and the drawing work for
    /// the frame that shows it.
    pub row_jump_us: Option<u64>,
    pub row_jump_paint_us: Option<u64>,
    pub row_jump_moved: Option<bool>,
    /// The jump to the last column, the same way.
    pub column_jump_us: Option<u64>,
    pub column_jump_paint_us: Option<u64>,
    pub column_jump_moved: Option<bool>,
}

/// One fixture's runs from both builds.
#[derive(Clone, Copy, Debug)]
pub struct FixtureRuns<'a> {
    /// The name the table prints, such as `wide 1M x 64`.
    pub label: &'a str,
    /// Whether the columns are wider than the window, so the column jump
    /// must scroll.
    pub column_jump_moves: bool,
    pub base: &'a [Sample],
    pub head: &'a [Sample],
}

/// The two builds being compared.
#[derive(Clone, Copy, Debug)]
pub struct Builds<'a> {
    /// What the base is called in the table, such as `main`.
    pub base_name: &'a str,
    pub base_commit: &'a str,
    pub head_commit: &'a str,
    pub base_binary_bytes: u64,
    pub head_binary_bytes: u64,
}

/// The readings of one field across runs, leaving out the runs without it.
fn readings(runs: &[Sample], field: fn(&Sample) -> Option<u64>) -> Vec<u64> {
    runs.iter().filter_map(field).collect()
}

/// Every run's reading of `field`, or `None` when a run lacks it.
fn all_readings(runs: &[Sample], field: fn(&Sample) -> Option<u64>) -> Option<Vec<u64>> {
    runs.iter().map(field).collect()
}

/// Why the branch's runs on one fixture fail the budget, one line per rule;
/// empty when they pass.
#[must_use]
pub fn budget_failures(
    label: &str,
    head: &[Sample],
    column_jump_moves: bool,
    backend: DisplayBackend,
) -> Vec<String> {
    let mut failures = Vec::new();
    if head.is_empty() {
        failures.push(format!("{label}: the branch has no runs"));
        return failures;
    }
    let limit = backend.pss_budget_bytes();
    let on_screen_limit = backend.on_screen_budget_micros();
    let on_screen = |values: &[u64]| on_screen_within_budget(values, on_screen_limit);
    let mut check =
        |name: &str, field: fn(&Sample) -> Option<u64>, passes: &dyn Fn(&[u64]) -> bool| {
            match all_readings(head, field) {
                None => failures.push(format!("{label}: a branch run does not report {name}")),
                Some(values) if !passes(&values) => {
                    failures.push(format!("{label}: median {name} is over the budget"));
                }
                Some(_) => {}
            }
        };
    check(
        "PSS after first paint and trim_heap",
        |s| s.pss_after_trim_bytes,
        &|values| pss_within_budget(values, limit),
    );
    check(
        "PSS after the jumps, back at the top, and trim_heap",
        |s| s.pss_after_scroll_bytes,
        &|values| pss_within_budget(values, limit),
    );
    check(
        "drawing work for the row jump's frame",
        |s| s.row_jump_paint_us,
        &frame_work_within_budget,
    );
    check("row jump until on screen", |s| s.row_jump_us, &on_screen);
    check(
        "drawing work for the column jump's frame",
        |s| s.column_jump_paint_us,
        &frame_work_within_budget,
    );
    check(
        "column jump until on screen",
        |s| s.column_jump_us,
        &on_screen,
    );

    // The PSS readings count only when the trims gave memory back.
    let trimmed = |before: fn(&Sample) -> Option<u64>, after: fn(&Sample) -> Option<u64>| match (
        all_readings(head, before),
        all_readings(head, after),
    ) {
        (Some(before), Some(after)) => trim_released_memory(&before, &after),
        _ => false,
    };
    if !trimmed(|s| s.pss_first_paint_bytes, |s| s.pss_after_trim_bytes) {
        failures.push(format!(
            "{label}: trim_heap after first paint gave back less than {MIN_TRIM_RELEASE_BYTES} bytes"
        ));
    }
    if backend.gates_trim_after_jumps()
        && !trimmed(
            |s| s.pss_before_scroll_trim_bytes,
            |s| s.pss_after_scroll_bytes,
        )
    {
        failures.push(format!(
            "{label}: trim_heap after the jumps gave back less than {MIN_TRIM_RELEASE_BYTES} bytes"
        ));
    }
    if !head.iter().all(|s| s.row_jump_moved == Some(true)) {
        failures.push(format!("{label}: the row jump did not scroll"));
    }
    if !head
        .iter()
        .all(|s| s.column_jump_moved == Some(column_jump_moves))
    {
        failures.push(format!(
            "{label}: the column jump should scroll: {column_jump_moves}"
        ));
    }
    failures
}

/// One reading of a run.
type Reading = fn(&Sample) -> Option<u64>;

/// Why the branch's drawing work on one fixture fails next to the base's,
/// one line per jump; empty when it passes. A jump's median fails when it
/// is more than [`DRAWING_REGRESSION_PERCENT`] and more than
/// [`DRAWING_REGRESSION_MICROS`] over the base's median. A base run
/// without the reading leaves that jump uncompared; a branch run without
/// it already fails [`budget_failures`].
#[must_use]
pub fn regression_failures(
    label: &str,
    base_name: &str,
    base: &[Sample],
    head: &[Sample],
) -> Vec<String> {
    let jumps: [(&str, Reading); 2] = [
        ("row", |s| s.row_jump_paint_us),
        ("column", |s| s.column_jump_paint_us),
    ];
    let mut failures = Vec::new();
    for (jump, field) in jumps {
        let medians = (
            all_readings(base, field).and_then(|values| median(&values)),
            all_readings(head, field).and_then(|values| median(&values)),
        );
        let (Some(before), Some(after)) = medians else {
            continue;
        };
        let over = after.saturating_sub(before);
        if over > DRAWING_REGRESSION_MICROS
            && after.saturating_mul(100) > before.saturating_mul(100 + DRAWING_REGRESSION_PERCENT)
        {
            failures.push(format!(
                "{label}: median drawing work for the {jump} jump's frame is {}, more than {DRAWING_REGRESSION_PERCENT}% and {} over {base_name}'s {}",
                ms(after),
                ms(DRAWING_REGRESSION_MICROS),
                ms(before)
            ));
        }
    }
    failures
}

/// `value` bytes in MiB with two decimals.
fn mib(value: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = value as f64 / 1_048_576.0;
    format!("{value:.2} MiB")
}

/// `value` microseconds in milliseconds with two decimals.
fn ms(value: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = value as f64 / 1_000.0;
    format!("{value:.2} ms")
}

/// `value` with thousands separators, as the Windows table prints sizes.
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// "median (lowest to highest)", or `n/a` without readings.
fn cell(values: &[u64], format: fn(u64) -> String) -> String {
    let (Some(median), Some(low), Some(high)) = (
        crate::budget::median(values),
        values.iter().min(),
        values.iter().max(),
    ) else {
        return String::from("n/a");
    };
    format!("{} ({} to {})", format(median), format(*low), format(*high))
}

/// One table row: its name, the reading, how to print it, and the budget.
type Row<'a> = (
    &'a str,
    fn(&Sample) -> Option<u64>,
    fn(u64) -> String,
    &'a str,
);

/// The Markdown table the job prints and writes to the run summary.
#[must_use]
pub fn table(builds: &Builds<'_>, fixtures: &[FixtureRuns<'_>], backend: DisplayBackend) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "| Measure | {} | branch | budget |", builds.base_name);
    out.push_str("| --- | --- | --- | --- |\n");
    let _ = writeln!(
        out,
        "| Commit | `{}` | `{}` | |",
        builds.base_commit, builds.head_commit
    );
    let _ = writeln!(
        out,
        "| Binary size | {} bytes | {} bytes | |",
        grouped(builds.base_binary_bytes),
        grouped(builds.head_binary_bytes)
    );
    let pss_budget = format!("{} or less", mib(backend.pss_budget_bytes()));
    let frame_budget = format!(
        "{} or less, and not more than {DRAWING_REGRESSION_PERCENT}% and {} over {}",
        ms(FRAME_WORK_BUDGET_MICROS),
        ms(DRAWING_REGRESSION_MICROS),
        builds.base_name
    );
    let screen_budget = format!("{} or less", ms(backend.on_screen_budget_micros()));
    let rows: [Row<'_>; 7] = [
        ("first rows shown, from `main`", |s| s.first_rows_us, ms, ""),
        (
            "PSS after first paint and trim_heap",
            |s| s.pss_after_trim_bytes,
            mib,
            &pss_budget,
        ),
        (
            "PSS after the jumps, back at the top, and trim_heap",
            |s| s.pss_after_scroll_bytes,
            mib,
            &pss_budget,
        ),
        (
            "row jump until on screen",
            |s| s.row_jump_us,
            ms,
            &screen_budget,
        ),
        (
            "row jump, drawing work for its frame",
            |s| s.row_jump_paint_us,
            ms,
            &frame_budget,
        ),
        (
            "column jump until on screen",
            |s| s.column_jump_us,
            ms,
            &screen_budget,
        ),
        (
            "column jump, drawing work for its frame",
            |s| s.column_jump_paint_us,
            ms,
            &frame_budget,
        ),
    ];
    for fixture in fixtures {
        for (name, field, format, budget) in &rows {
            let _ = writeln!(
                out,
                "| {}: {name} | {} | {} | {budget} |",
                fixture.label,
                cell(&readings(fixture.base, *field), *format),
                cell(&readings(fixture.head, *field), *format)
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        Builds, DRAWING_REGRESSION_MICROS, DRAWING_REGRESSION_PERCENT, FixtureRuns, Sample,
        budget_failures, regression_failures, table,
    };
    use crate::budget::{
        DisplayBackend, FRAME_WORK_BUDGET_MICROS, WAYLAND_ON_SCREEN_BUDGET_MICROS,
        X11_ON_SCREEN_BUDGET_MICROS, X11_PSS_BUDGET_BYTES,
    };

    /// A run that passes every rule on X11 with room to spare.
    fn passing() -> Sample {
        Sample {
            first_rows_us: Some(120_000),
            pss_first_paint_bytes: Some(24_000_000),
            pss_after_trim_bytes: Some(23_000_000),
            pss_before_scroll_trim_bytes: Some(24_500_000),
            pss_after_scroll_bytes: Some(23_500_000),
            row_jump_us: Some(25_000),
            row_jump_paint_us: Some(4_000),
            row_jump_moved: Some(true),
            column_jump_us: Some(20_000),
            column_jump_paint_us: Some(3_000),
            column_jump_moved: Some(true),
        }
    }

    fn five(change: impl Fn(&mut Sample)) -> [Sample; 5] {
        let mut sample = passing();
        change(&mut sample);
        [sample; 5]
    }

    fn failures(runs: &[Sample]) -> Vec<String> {
        budget_failures("wide", runs, true, DisplayBackend::X11)
    }

    #[test]
    fn passing_runs_have_no_failures() {
        assert_eq!(failures(&five(|_| {})), Vec::<String>::new());
    }

    #[test]
    fn no_runs_fail() {
        assert_eq!(failures(&[]), ["wide: the branch has no runs"]);
    }

    #[test]
    fn each_pss_reading_passes_at_25_mib_and_fails_one_byte_over() {
        let at = X11_PSS_BUDGET_BYTES;
        // The trims still give back more than 256 KiB.
        let first = |value: u64| {
            five(move |s| {
                s.pss_after_trim_bytes = Some(value);
                s.pss_first_paint_bytes = Some(value + 1_000_000);
            })
        };
        assert!(failures(&first(at)).is_empty());
        assert_eq!(
            failures(&first(at + 1)),
            ["wide: median PSS after first paint and trim_heap is over the budget"]
        );
        let scroll = |value: u64| {
            five(move |s| {
                s.pss_after_scroll_bytes = Some(value);
                s.pss_before_scroll_trim_bytes = Some(value + 1_000_000);
            })
        };
        assert!(failures(&scroll(at)).is_empty());
        assert_eq!(
            failures(&scroll(at + 1)),
            ["wide: median PSS after the jumps, back at the top, and trim_heap is over the budget"]
        );
    }

    #[test]
    fn wayland_has_its_own_pss_limit() {
        let runs = five(|s| {
            s.pss_after_trim_bytes = Some(X11_PSS_BUDGET_BYTES + 1);
            s.pss_first_paint_bytes = Some(X11_PSS_BUDGET_BYTES + 1_000_000);
        });
        assert!(budget_failures("wide", &runs, true, DisplayBackend::Wayland).is_empty());
    }

    #[test]
    fn drawing_work_passes_at_16_6_ms_and_fails_one_microsecond_over() {
        let at = FRAME_WORK_BUDGET_MICROS;
        assert!(failures(&five(|s| s.row_jump_paint_us = Some(at))).is_empty());
        assert_eq!(
            failures(&five(|s| s.row_jump_paint_us = Some(at + 1))),
            ["wide: median drawing work for the row jump's frame is over the budget"]
        );
        assert!(failures(&five(|s| s.column_jump_paint_us = Some(at))).is_empty());
        assert_eq!(
            failures(&five(|s| s.column_jump_paint_us = Some(at + 1))),
            ["wide: median drawing work for the column jump's frame is over the budget"]
        );
    }

    #[test]
    fn a_jump_passes_on_screen_at_41_6_ms_on_x11_and_fails_one_microsecond_over() {
        let at = X11_ON_SCREEN_BUDGET_MICROS;
        assert_eq!(at, 41_600);
        assert!(failures(&five(|s| s.row_jump_us = Some(at))).is_empty());
        assert_eq!(
            failures(&five(|s| s.row_jump_us = Some(at + 1))),
            ["wide: median row jump until on screen is over the budget"]
        );
        assert!(failures(&five(|s| s.column_jump_us = Some(at))).is_empty());
        assert_eq!(
            failures(&five(|s| s.column_jump_us = Some(at + 1))),
            ["wide: median column jump until on screen is over the budget"]
        );
    }

    #[test]
    fn a_jump_passes_on_screen_at_33_3_ms_on_wayland_and_fails_one_microsecond_over() {
        let at = WAYLAND_ON_SCREEN_BUDGET_MICROS;
        assert_eq!(at, 33_300);
        // The Wayland PSS limit is higher, so the passing run's PSS passes.
        let wayland =
            |runs: &[Sample]| budget_failures("wide", runs, true, DisplayBackend::Wayland);
        assert!(wayland(&five(|s| s.row_jump_us = Some(at))).is_empty());
        assert_eq!(
            wayland(&five(|s| s.row_jump_us = Some(at + 1))),
            ["wide: median row jump until on screen is over the budget"]
        );
        assert!(wayland(&five(|s| s.column_jump_us = Some(at))).is_empty());
        assert_eq!(
            wayland(&five(|s| s.column_jump_us = Some(at + 1))),
            ["wide: median column jump until on screen is over the budget"]
        );
    }

    /// The base's runs with the row jump's drawing work at `base` and the
    /// branch's at `head`, in microseconds.
    fn row_drawing(base: u64, head: u64) -> Vec<String> {
        regression_failures(
            "wide",
            "main",
            &five(|s| s.row_jump_paint_us = Some(base)),
            &five(|s| s.row_jump_paint_us = Some(head)),
        )
    }

    #[test]
    fn the_regression_bar_is_15_percent_and_1_ms() {
        assert_eq!(DRAWING_REGRESSION_PERCENT, 15);
        assert_eq!(DRAWING_REGRESSION_MICROS, 1_000);
    }

    #[test]
    fn drawing_work_may_grow_15_percent_over_the_base_and_fails_one_microsecond_more() {
        // At 10 ms, 15% is 1.5 ms, so the percentage is the bar.
        assert!(row_drawing(10_000, 11_500).is_empty());
        assert_eq!(
            row_drawing(10_000, 11_501),
            [
                "wide: median drawing work for the row jump's frame is 11.50 ms, more than 15% and 1.00 ms over main's 10.00 ms"
            ]
        );
    }

    #[test]
    fn drawing_work_may_grow_1_ms_over_the_base_and_fails_one_microsecond_more() {
        // At 5 ms, 15% is 0.75 ms, so the 1 ms floor is the bar.
        assert!(row_drawing(5_000, 6_000).is_empty());
        assert_eq!(
            row_drawing(5_000, 6_001),
            [
                "wide: median drawing work for the row jump's frame is 6.00 ms, more than 15% and 1.00 ms over main's 5.00 ms"
            ]
        );
    }

    #[test]
    fn drawing_work_fails_only_when_both_bars_are_passed() {
        // 45% more but 0.9 ms: within the 1 ms floor.
        assert!(row_drawing(2_000, 2_900).is_empty());
        // 1.4 ms more but 14%: within 15%.
        assert!(row_drawing(10_000, 11_400).is_empty());
        // Faster is never a regression.
        assert!(row_drawing(10_000, 5_000).is_empty());
    }

    #[test]
    fn the_column_jump_drawing_work_is_compared_too() {
        let base = five(|s| s.column_jump_paint_us = Some(10_000));
        let at = five(|s| s.column_jump_paint_us = Some(11_500));
        let over = five(|s| s.column_jump_paint_us = Some(11_501));
        assert!(regression_failures("wide", "main", &base, &at).is_empty());
        assert_eq!(
            regression_failures("wide", "main", &base, &over),
            [
                "wide: median drawing work for the column jump's frame is 11.50 ms, more than 15% and 1.00 ms over main's 10.00 ms"
            ]
        );
    }

    #[test]
    fn the_median_runs_are_compared() {
        let base = five(|s| s.row_jump_paint_us = Some(10_000));
        let mut head = five(|s| s.row_jump_paint_us = Some(10_000));
        head[0].row_jump_paint_us = Some(16_000);
        head[1].row_jump_paint_us = Some(16_000);
        assert!(regression_failures("wide", "main", &base, &head).is_empty());
        head[2].row_jump_paint_us = Some(16_000);
        assert_eq!(regression_failures("wide", "main", &base, &head).len(), 1);
    }

    #[test]
    fn a_base_without_the_reading_is_not_compared() {
        let base = five(|s| s.row_jump_paint_us = None);
        let head = five(|s| s.row_jump_paint_us = Some(16_000));
        assert!(regression_failures("wide", "v0.8.0", &base, &head).is_empty());
        assert!(regression_failures("wide", "v0.8.0", &[], &head).is_empty());
    }

    #[test]
    fn the_median_run_decides() {
        let mut runs = five(|_| {});
        runs[0].row_jump_us = Some(90_000);
        runs[1].row_jump_us = Some(90_000);
        assert!(failures(&runs).is_empty());
        runs[2].row_jump_us = Some(90_000);
        assert_eq!(
            failures(&runs),
            ["wide: median row jump until on screen is over the budget"]
        );
    }

    #[test]
    fn a_missing_branch_reading_fails() {
        assert_eq!(
            failures(&five(|s| s.column_jump_us = None)),
            ["wide: a branch run does not report column jump until on screen"]
        );
        // A PSS reading before a trim is only read for the trim rule.
        assert_eq!(
            failures(&five(|s| s.pss_first_paint_bytes = None)),
            ["wide: trim_heap after first paint gave back less than 262144 bytes"]
        );
    }

    #[test]
    fn readings_count_only_after_a_trim_that_gave_memory_back() {
        assert_eq!(
            failures(&five(|s| s.pss_first_paint_bytes = s.pss_after_trim_bytes)),
            ["wide: trim_heap after first paint gave back less than 262144 bytes"]
        );
        let after_jumps = five(|s| s.pss_before_scroll_trim_bytes = s.pss_after_scroll_bytes);
        assert_eq!(
            failures(&after_jumps),
            ["wide: trim_heap after the jumps gave back less than 262144 bytes"]
        );
        // Wayland prints that trim but does not gate it.
        assert!(budget_failures("wide", &after_jumps, true, DisplayBackend::Wayland).is_empty());
    }

    #[test]
    fn jumps_must_scroll_as_the_fixture_says() {
        assert_eq!(
            failures(&five(|s| s.row_jump_moved = Some(false))),
            ["wide: the row jump did not scroll"]
        );
        assert_eq!(
            failures(&five(|s| s.column_jump_moved = Some(false))),
            ["wide: the column jump should scroll: true"]
        );
        let narrow = five(|s| s.column_jump_moved = Some(false));
        assert!(budget_failures("shuffled", &narrow, false, DisplayBackend::X11).is_empty());
        assert_eq!(
            budget_failures("shuffled", &five(|_| {}), false, DisplayBackend::X11),
            ["shuffled: the column jump should scroll: false"]
        );
    }

    #[test]
    fn the_table_has_the_commits_sizes_and_every_reading_with_its_budget() {
        let base = five(|s| s.pss_after_trim_bytes = Some(24_117_248));
        let mut head = five(|_| {});
        head[0].first_rows_us = Some(100_000);
        head[4].first_rows_us = Some(150_000);
        let builds = Builds {
            base_name: "main",
            base_commit: "889e9aa",
            head_commit: "abc1234",
            base_binary_bytes: 2_708_864,
            head_binary_bytes: 2_712_960,
        };
        let fixtures = [FixtureRuns {
            label: "wide 1M x 64",
            column_jump_moves: true,
            base: &base,
            head: &head,
        }];
        let text = table(&builds, &fixtures, DisplayBackend::X11);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [
                "| Measure | main | branch | budget |",
                "| --- | --- | --- | --- |",
                "| Commit | `889e9aa` | `abc1234` | |",
                "| Binary size | 2,708,864 bytes | 2,712,960 bytes | |",
                "| wide 1M x 64: first rows shown, from `main` | 120.00 ms (120.00 ms to 120.00 ms) | 120.00 ms (100.00 ms to 150.00 ms) |  |",
                "| wide 1M x 64: PSS after first paint and trim_heap | 23.00 MiB (23.00 MiB to 23.00 MiB) | 21.93 MiB (21.93 MiB to 21.93 MiB) | 25.00 MiB or less |",
                "| wide 1M x 64: PSS after the jumps, back at the top, and trim_heap | 22.41 MiB (22.41 MiB to 22.41 MiB) | 22.41 MiB (22.41 MiB to 22.41 MiB) | 25.00 MiB or less |",
                "| wide 1M x 64: row jump until on screen | 25.00 ms (25.00 ms to 25.00 ms) | 25.00 ms (25.00 ms to 25.00 ms) | 41.60 ms or less |",
                "| wide 1M x 64: row jump, drawing work for its frame | 4.00 ms (4.00 ms to 4.00 ms) | 4.00 ms (4.00 ms to 4.00 ms) | 16.60 ms or less, and not more than 15% and 1.00 ms over main |",
                "| wide 1M x 64: column jump until on screen | 20.00 ms (20.00 ms to 20.00 ms) | 20.00 ms (20.00 ms to 20.00 ms) | 41.60 ms or less |",
                "| wide 1M x 64: column jump, drawing work for its frame | 3.00 ms (3.00 ms to 3.00 ms) | 3.00 ms (3.00 ms to 3.00 ms) | 16.60 ms or less, and not more than 15% and 1.00 ms over main |",
            ]
        );
    }

    #[test]
    fn a_reading_the_base_lacks_is_n_a() {
        let base = five(|s| s.row_jump_paint_us = None);
        let head = five(|_| {});
        let builds = Builds {
            base_name: "v0.9.0",
            base_commit: "1111111",
            head_commit: "2222222",
            base_binary_bytes: 999,
            head_binary_bytes: 1_000,
        };
        let fixtures = [FixtureRuns {
            label: "shuffled 10M",
            column_jump_moves: false,
            base: &base,
            head: &head,
        }];
        let text = table(&builds, &fixtures, DisplayBackend::X11);
        assert!(text.starts_with("| Measure | v0.9.0 | branch | budget |\n"));
        assert!(text.contains("| Binary size | 999 bytes | 1,000 bytes | |\n"));
        assert!(text.contains(
            "| shuffled 10M: row jump, drawing work for its frame | n/a | 4.00 ms (4.00 ms to 4.00 ms) | 16.60 ms or less, and not more than 15% and 1.00 ms over v0.9.0 |\n"
        ));
    }
}
