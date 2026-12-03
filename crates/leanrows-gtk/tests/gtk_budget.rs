//! The memory and scroll budget on X11 and under Wayland compositors,
//! measured by the release binary's `--measure-test` mode on the large
//! generated fixtures: 5 runs per fixture, and the median must pass.
//!
//! The job names its display in `LEANROWS_GTK_BACKEND` (`x11` or
//! `wayland`) and the compositor with its version in
//! `LEANROWS_GTK_COMPOSITOR`; every run must report that backend, and the
//! backend sets the PSS limit. `LEANROWS_GTK_CLIENT_DECORATED` says whether
//! GTK must draw the title bar itself there.
//!
//! On every run, after first paint and after the jumps, no SVG loader
//! (librsvg or the gdk-pixbuf SVG loader) may be mapped, and the title-bar
//! icons must resolve to the bundled PNG files at every scale.
//!
//! A scroll jump (to the last row, then to the last column) passes when the
//! drawing work for the frame that shows the target fits in one 60 Hz frame
//! and the target is on screen at most one frame late. The wall-clock time
//! is printed for every run but is not gated on its own: it includes the
//! wait for the next frame of the 60 Hz clock, so a jump that moves nothing
//! already reads about 16.7 ms.
//!
//! These need a display and the fixtures in `LEANROWS_GTK_FIXTURES`, so
//! they are ignored in the ordinary test run. CI runs them under
//! `xvfb-run`, mutter and kwin, each with `dbus-run-session`.

#![cfg(target_os = "linux")]

mod display;

use std::path::{Path, PathBuf};

use leanrows_gtk::budget::{
    DisplayBackend, FRAME_WORK_BUDGET_MICROS, MIN_TRIM_RELEASE_BYTES, ON_SCREEN_BUDGET_MICROS,
    RUNS_PER_FIXTURE, frame_work_within_budget, median, on_screen_within_budget, pss_within_budget,
    trim_released_memory,
};
use leanrows_gtk::icons::{SCALES, TITLE_BAR_ICONS, bundled_uri};

/// One `leanrows.gtk-measure` line.
struct Measurement {
    first_rows_us: u64,
    scan_complete_us: u64,
    complete_at_first_rows: bool,
    pss_first_paint: u64,
    pss_after_trim: u64,
    row_jump_us: u64,
    row_jump_frames: u64,
    row_jump_moved: bool,
    row_jump_cache_us: u64,
    row_jump_paint_us: u64,
    column_jump_us: u64,
    column_jump_frames: u64,
    column_jump_moved: bool,
    column_jump_paint_us: u64,
    pss_before_scroll_back_trim: u64,
    pss_after_scroll_back: u64,
    x11: X11Redraw,
    title_bar: TitleBar,
}

/// Whether the X11 full-redraw setting was on, and the System V shared
/// memory left mapped after the jumps.
struct X11Redraw {
    full_redraw: bool,
    sysv_shm_after_jumps: u64,
}

/// What one run reports about the title bar and the SVG loader.
struct TitleBar {
    client_decorated: bool,
    svg_loader_after_first_paint: bool,
    svg_loader_after_jumps: bool,
    icons: String,
}

/// The display the job says it runs on.
struct Display {
    backend: DisplayBackend,
    compositor: String,
    client_decorated: Option<bool>,
}

fn job_display() -> Result<Display, String> {
    let backend = std::env::var("LEANROWS_GTK_BACKEND").unwrap_or_default();
    let backend = DisplayBackend::from_name(&backend).ok_or(format!(
        "LEANROWS_GTK_BACKEND must be x11 or wayland, not {backend:?}"
    ))?;
    let compositor = std::env::var("LEANROWS_GTK_COMPOSITOR").unwrap_or_default();
    if compositor.is_empty() {
        return Err(String::from(
            "LEANROWS_GTK_COMPOSITOR must name the compositor and its version",
        ));
    }
    let client_decorated = match std::env::var("LEANROWS_GTK_CLIENT_DECORATED").as_deref() {
        Ok("true") => Some(true),
        Ok("false") => Some(false),
        _ => None,
    };
    Ok(Display {
        backend,
        compositor,
        client_decorated,
    })
}

/// The title-bar icon URIs every run must report.
fn bundled_icons() -> String {
    TITLE_BAR_ICONS
        .iter()
        .flat_map(|name| SCALES.iter().map(|scale| bundled_uri(name, *scale)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn fixture(name: &str) -> PathBuf {
    let directory = std::env::var_os("LEANROWS_GTK_FIXTURES").unwrap_or_default();
    PathBuf::from(directory).join(name)
}

fn measure_once(
    path: &Path,
    rows: u64,
    columns: u64,
    display: &Display,
) -> Result<Measurement, String> {
    let output = display::run(&["--measure-test".as_ref(), path.as_os_str()])?;
    if !output.success {
        return Err(format!(
            "--measure-test failed\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        ));
    }
    let line = display::json_line(&output.stdout).ok_or("no JSON line")?;
    println!("{line}");
    let field = |key: &str| display::number(line, key).ok_or(format!("{key} is missing"));
    let flag = |key: &str| display::boolean(line, key).ok_or(format!("{key} is missing"));
    if display::string(line, "schema") != Some("leanrows.gtk-measure") {
        return Err(String::from("not a leanrows.gtk-measure line"));
    }
    // The budget is defined for the Cairo renderer without GL.
    if display::string(line, "renderer") != Some("GskCairoRenderer")
        || display::string(line, "renderer_mode") != Some("cairo-no-gl")
        || !flag("renderer_env_applied")?
    {
        return Err(format!("not measured with the Cairo renderer: {line}"));
    }
    if field("rows")? != rows || field("columns")? != columns {
        return Err(format!(
            "expected {rows} rows and {columns} columns: {line}"
        ));
    }
    let backend = display.backend.as_str();
    if display::string(line, "display_backend") != Some(backend) {
        return Err(format!("not measured on {backend}: {line}"));
    }
    Ok(Measurement {
        first_rows_us: field("first_rows_us")?,
        scan_complete_us: field("scan_complete_us")?,
        complete_at_first_rows: flag("scan_complete_at_first_rows")?,
        pss_first_paint: field("pss_first_paint_bytes")?,
        pss_after_trim: field("pss_after_trim_bytes")?,
        row_jump_us: field("row_jump_us")?,
        row_jump_frames: field("row_jump_frames")?,
        row_jump_moved: flag("row_jump_moved")?,
        row_jump_cache_us: field("row_jump_cache_us")?,
        row_jump_paint_us: field("row_jump_paint_us")?,
        column_jump_us: field("column_jump_us")?,
        column_jump_frames: field("column_jump_frames")?,
        column_jump_moved: flag("column_jump_moved")?,
        column_jump_paint_us: field("column_jump_paint_us")?,
        pss_before_scroll_back_trim: field("pss_before_scroll_back_trim_bytes")?,
        pss_after_scroll_back: field("pss_after_scroll_back_bytes")?,
        x11: X11Redraw {
            full_redraw: flag("x11_full_redraw")?,
            sysv_shm_after_jumps: field("sysv_shm_pss_after_jumps_bytes")?,
        },
        title_bar: TitleBar {
            client_decorated: flag("client_decorated")?,
            svg_loader_after_first_paint: flag("svg_loader_after_first_paint")?,
            svg_loader_after_jumps: flag("svg_loader_after_jumps")?,
            icons: display::string(line, "title_bar_icons")
                .ok_or("title_bar_icons is missing")?
                .to_owned(),
        },
    })
}

fn mib(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64 / 1_048_576.0;
    format!("{value:.2} MiB")
}

fn ms(micros: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = micros as f64 / 1_000.0;
    format!("{value:.2} ms")
}

fn count(value: u64) -> String {
    value.to_string()
}

fn summary(label: &str, values: &[u64], format: fn(u64) -> String) -> String {
    let all: Vec<String> = values.iter().map(|value| format(*value)).collect();
    format!(
        "{label}: median {} (runs: {})",
        median(values).map_or_else(|| String::from("none"), format),
        all.join(", ")
    )
}

/// Measures `name` [`RUNS_PER_FIXTURE`] times, prints every run and checks
/// the medians. `column_jump_moves` says whether the columns are wider than
/// the window, so the jump to the last column must scroll.
fn check_fixture(
    name: &str,
    rows: u64,
    columns: u64,
    column_jump_moves: bool,
) -> Result<Vec<Measurement>, String> {
    let display = job_display()?;
    let path = fixture(name);
    let mut runs = Vec::new();
    for run in 1..=RUNS_PER_FIXTURE {
        runs.push(
            measure_once(&path, rows, columns, &display)
                .map_err(|error| format!("{name} run {run}: {error}"))?,
        );
    }
    print_runs(name, rows, columns, &runs, &display);
    assert_budget(name, &runs, column_jump_moves, &display);
    Ok(runs)
}

/// Prints every run and the medians, gated or not.
fn print_runs(name: &str, rows: u64, columns: u64, runs: &[Measurement], display: &Display) {
    let collect = |field: fn(&Measurement) -> u64| runs.iter().map(field).collect::<Vec<_>>();
    let first_rows = collect(|m| m.first_rows_us);
    let scan_complete = collect(|m| m.scan_complete_us);
    let pss_first_paint = collect(|m| m.pss_first_paint);
    let pss_after_trim = collect(|m| m.pss_after_trim);
    let row_jump = collect(|m| m.row_jump_us);
    let row_frames = collect(|m| m.row_jump_frames);
    let row_cache = collect(|m| m.row_jump_cache_us);
    let row_paint = collect(|m| m.row_jump_paint_us);
    let column_jump = collect(|m| m.column_jump_us);
    let column_frames = collect(|m| m.column_jump_frames);
    let column_paint = collect(|m| m.column_jump_paint_us);
    let pss_before_back_trim = collect(|m| m.pss_before_scroll_back_trim);
    let pss_back = collect(|m| m.pss_after_scroll_back);

    println!("== {name}: {rows} rows x {columns} columns, {RUNS_PER_FIXTURE} runs ==");
    println!(
        "display: {} under {}; title bar drawn by GTK: {}",
        display.backend.as_str(),
        display.compositor,
        runs.iter()
            .map(|m| m.title_bar.client_decorated.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let bundled = bundled_icons();
    println!(
        "title-bar icons from the bundle: {}",
        runs.iter()
            .map(|m| (m.title_bar.icons == bundled).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "SVG loader mapped after first paint: {}; after the jumps: {}",
        runs.iter()
            .map(|m| m.title_bar.svg_loader_after_first_paint.to_string())
            .collect::<Vec<_>>()
            .join(", "),
        runs.iter()
            .map(|m| m.title_bar.svg_loader_after_jumps.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    for (run, m) in runs.iter().enumerate() {
        println!(
            "run {}: first rows at {}, scan complete at {}",
            run + 1,
            ms(m.first_rows_us),
            ms(m.scan_complete_us)
        );
    }
    let lines = [
        summary("first rows shown", &first_rows, ms),
        summary("scan complete", &scan_complete, ms),
        summary("PSS after first paint", &pss_first_paint, mib),
        summary("PSS after first paint and trim_heap", &pss_after_trim, mib),
        summary("row jump: drawing work for the frame", &row_paint, ms),
        summary("row jump: until on screen (wall clock)", &row_jump, ms),
        summary("row jump: frames", &row_frames, count),
        summary("row jump: rows in the cache after", &row_cache, ms),
        summary("column jump: drawing work for the frame", &column_paint, ms),
        summary(
            "column jump: until on screen (wall clock)",
            &column_jump,
            ms,
        ),
        summary("column jump: frames", &column_frames, count),
        summary(
            "PSS after the jumps, back at the top",
            &pss_before_back_trim,
            mib,
        ),
        summary(
            "PSS after the jumps, back at the top, and trim_heap",
            &pss_back,
            mib,
        ),
    ];
    for line in lines {
        println!("{line}");
    }
    println!(
        "budget: PSS {} or less; drawing work {} or less; on screen within {}",
        mib(display.backend.pss_budget_bytes()),
        ms(FRAME_WORK_BUDGET_MICROS),
        ms(ON_SCREEN_BUDGET_MICROS)
    );
}

/// Checks the medians against the backend's budget, and every run for SVG
/// loaders and the title bar.
fn assert_budget(name: &str, runs: &[Measurement], column_jump_moves: bool, display: &Display) {
    let collect = |field: fn(&Measurement) -> u64| runs.iter().map(field).collect::<Vec<_>>();
    let pss_first_paint = collect(|m| m.pss_first_paint);
    let pss_after_trim = collect(|m| m.pss_after_trim);
    let row_jump = collect(|m| m.row_jump_us);
    let row_paint = collect(|m| m.row_jump_paint_us);
    let column_jump = collect(|m| m.column_jump_us);
    let column_paint = collect(|m| m.column_jump_paint_us);
    let pss_before_back_trim = collect(|m| m.pss_before_scroll_back_trim);
    let pss_back = collect(|m| m.pss_after_scroll_back);

    let limit = display.backend.pss_budget_bytes();

    assert!(
        runs.iter()
            .all(|m| !m.title_bar.svg_loader_after_first_paint),
        "{name}: an SVG loader is mapped after first paint"
    );
    assert!(
        runs.iter().all(|m| !m.title_bar.svg_loader_after_jumps),
        "{name}: an SVG loader is mapped after the jumps"
    );
    let bundled = bundled_icons();
    assert!(
        runs.iter().all(|m| m.title_bar.icons == bundled),
        "{name}: the title-bar icons do not resolve to the bundled files: {}",
        runs.first().map_or("", |m| m.title_bar.icons.as_str())
    );
    if let Some(expected) = display.client_decorated {
        assert!(
            runs.iter()
                .all(|m| m.title_bar.client_decorated == expected),
            "{name}: GTK should draw the title bar under {}: {expected}",
            display.compositor
        );
    }
    // On X11 the window repaints in full, so no MIT-SHM image stays mapped
    // after the jumps (it held 2.5 MiB of PSS under Xvfb without it).
    // Wayland never gets the setting.
    let on_x11 = display.backend == DisplayBackend::X11;
    assert!(
        runs.iter().all(|m| m.x11.full_redraw == on_x11),
        "{name}: GSK_DEBUG=full-redraw should be set exactly on X11 (x11: {on_x11})"
    );
    assert!(
        runs.iter().all(|m| m.x11.sysv_shm_after_jumps == 0),
        "{name}: System V shared memory is mapped after the jumps: {} bytes of PSS",
        runs.iter()
            .map(|m| m.x11.sysv_shm_after_jumps)
            .max()
            .unwrap_or(0)
    );
    // The PSS readings must be taken after a trim that gave memory back.
    assert!(
        trim_released_memory(&pss_first_paint, &pss_after_trim),
        "{name}: trim_heap after first paint gave back less than {MIN_TRIM_RELEASE_BYTES} bytes"
    );
    if display.backend.gates_trim_after_jumps() {
        assert!(
            trim_released_memory(&pss_before_back_trim, &pss_back),
            "{name}: trim_heap after the jumps gave back less than {MIN_TRIM_RELEASE_BYTES} bytes"
        );
    }
    assert!(
        pss_within_budget(&pss_after_trim, limit),
        "{name}: median PSS after first paint and trim_heap is over the budget"
    );
    assert!(
        pss_within_budget(&pss_back, limit),
        "{name}: median PSS after the jumps and back at the top is over the budget"
    );
    assert!(
        runs.iter().all(|m| m.row_jump_moved),
        "{name}: the row jump did not scroll"
    );
    assert!(
        runs.iter()
            .all(|m| m.column_jump_moved == column_jump_moves),
        "{name}: the column jump should scroll: {column_jump_moves}"
    );
    assert!(
        frame_work_within_budget(&row_paint),
        "{name}: median drawing work for the row jump's frame is over one frame"
    );
    assert!(
        on_screen_within_budget(&row_jump),
        "{name}: median row jump is on screen more than one frame late"
    );
    assert!(
        frame_work_within_budget(&column_paint),
        "{name}: median drawing work for the column jump's frame is over one frame"
    );
    assert!(
        on_screen_within_budget(&column_jump),
        "{name}: median column jump is on screen more than one frame late"
    );
}

#[test]
#[ignore = "needs a display and LEANROWS_GTK_FIXTURES; CI runs it under Xvfb, mutter and kwin"]
fn ten_million_rows_show_first_rows_before_the_scan_ends_and_meet_the_budget() -> Result<(), String>
{
    // 3 columns fit in the window, so the column jump has nothing to scroll.
    let runs = check_fixture("shuffled-10000000.csv", 10_000_000, 3, false)?;
    // The two events in order, on every run; both times are printed above.
    for (run, m) in runs.iter().enumerate() {
        assert!(
            !m.complete_at_first_rows && m.first_rows_us < m.scan_complete_us,
            "run {}: the first rows were not shown before the scan finished",
            run + 1
        );
    }
    Ok(())
}

#[test]
#[ignore = "needs a display and LEANROWS_GTK_FIXTURES; CI runs it under Xvfb, mutter and kwin"]
fn one_million_rows_by_64_columns_meet_the_budget() -> Result<(), String> {
    check_fixture("wide_1m_64cols.csv", 1_000_000, 64, true).map(|_| ())
}
