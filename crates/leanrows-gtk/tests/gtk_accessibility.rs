//! The grid as a screen reader sees it: the release binary read over
//! AT-SPI by `atspi_grid.py`, with the keyboard moved by xdotool on X11.
//!
//! These need a display, a session bus with the accessibility bus
//! (at-spi2-core) and python3-gi with the Atspi typelib; the keyboard and
//! high contrast tests also need X11, xdotool and xsettingsd. They are
//! ignored in the ordinary test run; CI runs them in the GTK jobs.

#![cfg(target_os = "linux")]

mod display;

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use leanrows_gtk::budget::{DisplayBackend, RUNS_PER_FIXTURE, median, pss_within_budget};
use leanrows_shell::AccessibleName;

/// The longest the app may take to show its rows, and the longest the
/// screen reader client may run.
const STEP_TIMEOUT: Duration = Duration::from_secs(150);

/// The generated fixture: `ROWS` rows of `COLUMNS` cells, `r{row}c{col}`.
const ROWS: u64 = 1000;
const COLUMNS: u64 = 5;

/// What the client does after reading the tree.
#[derive(Clone, Copy)]
enum Keys {
    /// Ask for the report as soon as the app is ready; no client runs.
    NoClient,
    /// Read the tree only.
    None,
    /// Ctrl+End only.
    End,
    /// The whole key sequence of `atspi_grid.py`.
    All,
}

fn write_fixture(directory: &Path) -> Result<PathBuf, String> {
    let path = directory.join("accessibility-1000x5.csv");
    let mut text = String::new();
    for row in 1..=ROWS {
        let cells: Vec<String> = (1..=COLUMNS).map(|col| format!("r{row}c{col}")).collect();
        text.push_str(&cells.join(","));
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|error| format!("cannot write the fixture: {error}"))?;
    Ok(path)
}

/// The app's two lines and the client's line from one run.
struct Run {
    ready: String,
    client: String,
    report: String,
    /// The `Gtk-WARNING` lines the app wrote to standard error.
    gtk_warnings: Vec<String>,
}

/// Starts the app on `fixture`, waits for its ready line, runs the client
/// for a file of `rows` rows and `columns` data columns, then asks the app
/// for its report on standard input.
fn run(fixture: &Path, rows: u64, columns: u64, keys: Keys) -> Result<Run, String> {
    let mut app = Command::new(display::BINARY)
        .args(["--accessibility-test".as_ref(), fixture.as_os_str()])
        .env_remove("GSK_RENDERER")
        .env_remove("GDK_DEBUG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start {}: {error}", display::BINARY))?;
    let stdin = app.stdin.take();
    let warnings = read_gtk_warnings(&mut app)?;
    let lines = read_lines(&mut app)?;
    let result = drive(&app, stdin, &lines, (rows, columns), keys);
    if result.is_err() {
        let _ = app.kill();
    }
    let _ = app.wait();
    let gtk_warnings = warnings
        .join()
        .map_err(|_| String::from("the standard error reader panicked"))?;
    result.map(|run| Run {
        gtk_warnings,
        ..run
    })
}

/// Copies the app's standard error to the test's, and keeps the
/// `Gtk-WARNING` lines.
fn read_gtk_warnings(app: &mut Child) -> Result<std::thread::JoinHandle<Vec<String>>, String> {
    let stderr = app.stderr.take().ok_or("the app has no stderr")?;
    Ok(std::thread::spawn(move || {
        let mut warnings = Vec::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            if line.contains("Gtk-WARNING") {
                warnings.push(line);
            }
        }
        warnings
    }))
}

fn read_lines(app: &mut Child) -> Result<mpsc::Receiver<String>, String> {
    let stdout = app.stdout.take().ok_or("the app has no stdout")?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    Ok(receiver)
}

fn next_json(lines: &mpsc::Receiver<String>, what: &str) -> Result<String, String> {
    loop {
        let line = lines
            .recv_timeout(STEP_TIMEOUT)
            .map_err(|_| format!("no {what} line from the app"))?;
        if line.starts_with('{') {
            println!("app {what}: {line}");
            return Ok(line);
        }
    }
}

fn ask_for_report(
    stdin: Option<ChildStdin>,
    lines: &mpsc::Receiver<String>,
) -> Result<String, String> {
    let mut stdin = stdin.ok_or("the app has no stdin")?;
    stdin
        .write_all(b"report\n")
        .map_err(|error| format!("cannot ask the app for its report: {error}"))?;
    drop(stdin);
    next_json(lines, "report")
}

fn drive(
    app: &Child,
    stdin: Option<ChildStdin>,
    lines: &mpsc::Receiver<String>,
    (rows, columns): (u64, u64),
    keys: Keys,
) -> Result<Run, String> {
    let ready = next_json(lines, "ready")?;
    let pid = display::number(&ready, "pid").ok_or("the ready line has no pid")?;
    if pid != u64::from(app.id()) {
        return Err(format!("the ready line names pid {pid}, not {}", app.id()));
    }
    let mode = match keys {
        Keys::NoClient => {
            let report = ask_for_report(stdin, lines)?;
            return Ok(Run {
                ready,
                client: String::new(),
                report,
                gtk_warnings: Vec::new(),
            });
        }
        Keys::None => None,
        Keys::End => Some("end"),
        Keys::All => Some("all"),
    };

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/atspi_grid.py");
    let mut client = Command::new("python3");
    client
        .arg(&script)
        .arg(pid.to_string())
        .arg(rows.to_string())
        .arg(columns.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if let Some(mode) = mode {
        client.args(["--keys", mode]);
    }
    let child = client
        .spawn()
        .map_err(|error| format!("cannot start the AT-SPI client: {error}"))?;
    let output = display::wait_with_timeout(child, STEP_TIMEOUT)?;
    let client = display::json_line(&output.stdout)
        .ok_or_else(|| format!("no JSON line from the client: {}", output.stdout))?
        .to_owned();
    println!("client: {client}");
    let report = ask_for_report(stdin, lines)?;
    if !output.success {
        return Err(format!("the client failed: {client}"));
    }
    Ok(Run {
        ready,
        client,
        report,
        gtk_warnings: Vec::new(),
    })
}

fn text<'a>(line: &'a str, key: &str) -> &'a str {
    display::string(line, key).unwrap_or("<missing>")
}

fn count(line: &str, key: &str) -> u64 {
    display::number(line, key).unwrap_or(u64::MAX)
}

fn flag(line: &str, key: &str) -> Option<bool> {
    display::boolean(line, key)
}

/// The grid's own objects match what it shows: one row object per visible
/// row, one cell object per visible column in each, none left over from an
/// earlier view, and the size and position relations are set.
fn assert_objects_match_the_view(report: &str) {
    let rows = count(report, "accessible_rows");
    let cols = count(report, "accessible_columns");
    assert!((1..=64).contains(&rows), "{report}");
    assert!((1..=64).contains(&cols), "{report}");
    assert_eq!(rows, count(report, "view_rows"), "{report}");
    assert_eq!(cols, count(report, "view_columns"), "{report}");
    assert_eq!(count(report, "live_row_objects"), rows, "{report}");
    assert_eq!(count(report, "live_cell_objects"), rows * cols, "{report}");
    assert_eq!(flag(report, "grid_count_relations"), Some(true), "{report}");
    assert_eq!(
        flag(report, "row_position_relations"),
        Some(true),
        "{report}"
    );
    assert_eq!(
        flag(report, "active_cell_position_relations"),
        Some(true),
        "{report}"
    );
}

/// After the keys, the client made the window shorter and then turned the
/// mouse wheel: the grid's row objects followed both, and the grid told the
/// reader when it replaced them.
fn assert_the_rows_follow_the_view(client: &str, visible: u64) {
    // A shorter window shows fewer rows, and the grid keeps one object per
    // row it shows (the app report compares them with the view).
    let resized = count(client, "rows_after_resize");
    assert!(
        resized >= 1 && resized < visible,
        "{resized} rows after the resize, {visible} before: {client}"
    );
    // The grid tells a screen reader its rows were replaced, so the reader
    // drops the ones it held.
    assert!(
        count(client, "children_removed_after_resize") >= 1,
        "{client}"
    );
    assert!(
        count(client, "children_added_after_resize") >= 1,
        "{client}"
    );
    // The mouse wheel scrolls the view without moving the active cell; the
    // row objects follow the view.
    let after_wheel = count(client, "first_row_after_wheel");
    assert!(
        after_wheel > 1 && after_wheel < ROWS,
        "first row {after_wheel} after the wheel: {client}"
    );
}

#[test]
#[ignore = "needs X11, the accessibility bus and xdotool; CI runs it"]
fn a_screen_reader_reads_the_visible_rows_and_follows_the_keyboard() -> Result<(), String> {
    let directory = std::env::temp_dir().join(format!("leanrows-a11y-{}", std::process::id()));
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let fixture = write_fixture(&directory)?;
    let result = run(&fixture, ROWS, COLUMNS, Keys::All);
    let _ = std::fs::remove_dir_all(&directory);
    let run = result?;

    // No accessible row or cell exists before a client asks.
    assert_eq!(count(&run.ready, "live_row_objects"), 0, "{}", run.ready);
    assert_eq!(count(&run.ready, "live_cell_objects"), 0, "{}", run.ready);
    assert_eq!(count(&run.ready, "rows"), ROWS);

    let client = &run.client;
    assert_eq!(text(client, "error"), "", "{client}");
    assert_eq!(text(client, "grid_role"), "table", "{client}");
    let visible = count(client, "grid_rows");
    assert!(
        (1..=64).contains(&visible),
        "visible rows {visible}: {client}"
    );
    assert_eq!(text(client, "row_roles"), "table row", "{client}");

    let first_cells: Vec<String> = (1..=COLUMNS).map(|col| format!("r1c{col}")).collect();
    let shared = AccessibleName::from_utf8_cells(0, first_cells.iter().map(String::as_str));
    let units = shared.as_utf16();
    let expected_first = String::from_utf16_lossy(&units[..units.len() - 1]);
    assert_eq!(text(client, "first_row_name"), expected_first, "{client}");
    assert_eq!(text(client, "first_row_index_text"), "1", "{client}");
    assert_eq!(count(client, "first_row_cells"), COLUMNS + 1, "{client}");
    assert_eq!(text(client, "header_role"), "row header", "{client}");
    assert_eq!(text(client, "header_name"), "1", "{client}");
    assert_eq!(text(client, "cell_role"), "table cell", "{client}");
    assert_eq!(text(client, "cell_name"), "r1c1", "{client}");
    assert_eq!(text(client, "cell_column_text"), "Column 1", "{client}");

    // Each key moved the selected cell where it should: row text, column
    // text and the cell's name, in order. Page Down moves one page.
    let steps: Vec<&str> = text(client, "key_steps").split('|').collect();
    let page_down = steps
        .get(6)
        .and_then(|step| step.strip_prefix("Page_Down="))
        .and_then(|step| step.split('/').next())
        .and_then(|row| row.parse::<u64>().ok())
        .unwrap_or(0);
    assert!(
        page_down > 3 && page_down <= 3 + visible,
        "Page Down reached row {page_down}: {client}"
    );
    let expected = [
        "Down=2/Row/2".to_owned(),
        "Down=3/Row/3".to_owned(),
        "Right=3/Column 1/r3c1".to_owned(),
        "Right=3/Column 2/r3c2".to_owned(),
        format!("End=3/Column {COLUMNS}/r3c{COLUMNS}"),
        "Home=3/Row/3".to_owned(),
        format!("Page_Down={page_down}/Row/{page_down}"),
        "Page_Up=3/Row/3".to_owned(),
        format!("ctrl+End={ROWS}/Column {COLUMNS}/r{ROWS}c{COLUMNS}"),
        "ctrl+Home=1/Row/1".to_owned(),
    ];
    assert_eq!(steps, expected, "{client}");

    // Ctrl+End: the last row is read with the shared row name.
    assert_eq!(text(client, "last_row_index_text"), ROWS.to_string());
    assert!(
        text(client, "last_row_name").starts_with(&format!("Row {ROWS}; Column 1: r{ROWS}c1")),
        "{client}"
    );
    assert_eq!(text(client, "last_cell_role"), "table cell", "{client}");
    assert!(
        text(client, "last_cell_states").contains("focused"),
        "{client}"
    );
    // Every column fits in the window, so the row number column is still
    // the row's first cell.
    assert_eq!(
        text(client, "last_row_first_cell_role"),
        "row header",
        "{client}"
    );

    // A screen reader is told by events: the focused grid's name changes
    // to the active cell at each key.
    let names: Vec<&str> = text(client, "grid_name_events").split('|').collect();
    let end_name = format!("Row {ROWS}; Column {COLUMNS}: r{ROWS}c{COLUMNS}");
    assert!(names.contains(&end_name.as_str()), "{client}");
    assert!(names.contains(&"Row 3; Column 2: r3c2"), "{client}");
    assert_eq!(names.last().copied(), Some("Row 1"), "{client}");
    assert_eq!(text(client, "grid_name_after_keys"), "Row 1", "{client}");

    assert_the_rows_follow_the_view(client, visible);

    let report = &run.report;
    assert_eq!(count(report, "active_row"), 0, "{report}");
    assert_eq!(count(report, "active_column"), 0, "{report}");
    assert_objects_match_the_view(report);
    assert_eq!(flag(report, "svg_loader"), Some(false), "{report}");
    // Without a high contrast setting the grid draws its light lines.
    assert_eq!(flag(report, "high_contrast"), Some(false), "{report}");
    assert_eq!(flag(report, "frame_high_contrast"), Some(false), "{report}");
    assert_eq!(count(report, "grid_line_alpha_milli"), 150, "{report}");
    assert_eq!(flag(report, "active_border_drawn"), Some(true), "{report}");
    assert_eq!(
        flag(report, "active_border_is_text"),
        Some(false),
        "{report}"
    );
    Ok(())
}

/// An XSETTINGS manager that gives the display a theme name, as a desktop
/// does, until it is dropped.
struct ThemeSettings {
    manager: Child,
    directory: PathBuf,
}

impl ThemeSettings {
    fn start(theme: &str) -> Result<Self, String> {
        let directory =
            std::env::temp_dir().join(format!("leanrows-xsettings-{}", std::process::id()));
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let config = directory.join("xsettingsd.conf");
        std::fs::write(&config, format!("Net/ThemeName \"{theme}\"\n"))
            .map_err(|error| error.to_string())?;
        let manager = Command::new("xsettingsd")
            .arg("-c")
            .arg(&config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("cannot start xsettingsd: {error}"))?;
        // xsettingsd takes the XSETTINGS selection when it starts; give it
        // a moment before GTK opens the display.
        std::thread::sleep(Duration::from_secs(1));
        Ok(Self { manager, directory })
    }
}

impl Drop for ThemeSettings {
    fn drop(&mut self) {
        let _ = self.manager.kill();
        let _ = self.manager.wait();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

#[test]
#[ignore = "needs X11 and xsettingsd; CI runs it"]
fn the_grid_follows_the_high_contrast_setting() -> Result<(), String> {
    let directory = std::env::temp_dir().join(format!("leanrows-a11y-hc-{}", std::process::id()));
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let fixture = write_fixture(&directory)?;
    let result = ThemeSettings::start("HighContrast").and_then(|settings| {
        let run = run(&fixture, ROWS, COLUMNS, Keys::NoClient);
        drop(settings);
        run
    });
    let _ = std::fs::remove_dir_all(&directory);
    let report = result?.report;
    assert_eq!(flag(&report, "high_contrast"), Some(true), "{report}");
    assert_eq!(flag(&report, "frame_high_contrast"), Some(true), "{report}");
    assert_eq!(count(&report, "grid_line_alpha_milli"), 600, "{report}");
    assert_eq!(flag(&report, "active_border_drawn"), Some(true), "{report}");
    assert_eq!(
        flag(&report, "active_border_is_text"),
        Some(true),
        "{report}"
    );
    Ok(())
}

/// One large fixture: its file name, rows, data columns and the text of
/// its last cell.
struct LargeFixture {
    name: &'static str,
    rows: u64,
    columns: u64,
    last_cell: &'static str,
}

const LARGE_FIXTURES: [LargeFixture; 2] = [
    LargeFixture {
        name: "shuffled-10000000.csv",
        rows: 10_000_000,
        columns: 2,
        last_cell: "row-009999999",
    },
    LargeFixture {
        name: "wide_1m_64cols.csv",
        rows: 1_000_000,
        columns: 63,
        last_cell: "r999999_c62",
    },
];

#[test]
#[ignore = "needs a display, the accessibility bus and LEANROWS_GTK_FIXTURES; CI runs it"]
fn the_memory_budget_holds_while_a_screen_reader_reads_the_grid() -> Result<(), String> {
    let directory = std::env::var_os("LEANROWS_GTK_FIXTURES")
        .map(PathBuf::from)
        .ok_or("LEANROWS_GTK_FIXTURES is not set")?;
    let backend_name =
        std::env::var("LEANROWS_GTK_BACKEND").map_err(|_| "LEANROWS_GTK_BACKEND is not set")?;
    let backend = DisplayBackend::from_name(&backend_name)
        .ok_or_else(|| format!("unknown LEANROWS_GTK_BACKEND {backend_name}"))?;
    // Keys need xdotool on X11; under Wayland the client reads the tree only.
    let keys = match backend {
        DisplayBackend::X11 => Keys::End,
        DisplayBackend::Wayland => Keys::None,
    };
    let limit = backend.pss_budget_bytes();
    for fixture in &LARGE_FIXTURES {
        let path = directory.join(fixture.name);
        let mut pss = Vec::with_capacity(RUNS_PER_FIXTURE);
        for attempt in 1..=RUNS_PER_FIXTURE {
            let run = run(&path, fixture.rows, fixture.columns, keys)?;
            let client = &run.client;
            assert_eq!(text(client, "error"), "", "{client}");
            if matches!(keys, Keys::End) {
                assert_eq!(
                    text(client, "last_cell_name"),
                    fixture.last_cell,
                    "{client}"
                );
                assert_eq!(
                    text(client, "last_row_index_text"),
                    fixture.rows.to_string(),
                    "{client}"
                );
            }
            let report = &run.report;
            if matches!(keys, Keys::End) {
                // The row number column is the first cell only while the
                // window shows it: Ctrl+End scrolls it away on the wide file.
                let all_columns_shown = count(report, "view_columns") == fixture.columns + 1;
                let first_role = if all_columns_shown {
                    "row header"
                } else {
                    "table cell"
                };
                assert_eq!(
                    text(client, "last_row_first_cell_role"),
                    first_role,
                    "{client}"
                );
                // When the row number column scrolls away the rows are made
                // again, and the reader is told.
                if !all_columns_shown {
                    assert!(count(client, "children_removed_events") >= 1, "{client}");
                    assert!(count(client, "children_added_events") >= 1, "{client}");
                }
            }
            assert_objects_match_the_view(report);
            assert_eq!(flag(report, "svg_loader"), Some(false), "{report}");
            // The window shows its progress rule while the file is read; no
            // part of it may report a size GTK refuses.
            assert_eq!(
                run.gtk_warnings,
                Vec::<String>::new(),
                "{}: GTK warned",
                fixture.name
            );
            let after = count(report, "pss_after_trim_bytes");
            println!(
                "{} run {attempt} ({backend_name}): PSS with a screen reader, after trim {:.2} MiB, {} row and {} cell objects",
                fixture.name,
                mib(after),
                count(report, "live_row_objects"),
                count(report, "live_cell_objects"),
            );
            pss.push(after);
        }
        let middle = median(&pss).unwrap_or(u64::MAX);
        println!(
            "{}: median PSS with a screen reader, after trim, {:.2} MiB (limit {:.0} MiB)",
            fixture.name,
            mib(middle),
            mib(limit)
        );
        assert!(
            pss_within_budget(&pss, limit),
            "{}: median PSS with a screen reader {:.2} MiB is over {:.0} MiB",
            fixture.name,
            mib(middle),
            mib(limit)
        );
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Runs the client once on the app with process id `pid`, reading the tree
/// only, and returns its line.
fn read_tree(pid: u64, rows: u64, columns: u64) -> Result<String, String> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/atspi_grid.py");
    let child = Command::new("python3")
        .arg(&script)
        .arg(pid.to_string())
        .arg(rows.to_string())
        .arg(columns.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| format!("cannot start the AT-SPI client: {error}"))?;
    let output = display::wait_with_timeout(child, STEP_TIMEOUT)?;
    let line = display::json_line(&output.stdout)
        .ok_or_else(|| format!("no JSON line from the client: {}", output.stdout))?
        .to_owned();
    println!("client: {line}");
    if !output.success {
        return Err(format!("the client failed: {line}"));
    }
    Ok(line)
}

/// A second file of `SECOND_ROWS` rows of `SECOND_COLUMNS` cells,
/// `t{row}x{col}`.
const SECOND_ROWS: u64 = 200;
const SECOND_COLUMNS: u64 = 3;

fn write_second_fixture(directory: &Path) -> Result<PathBuf, String> {
    let path = directory.join("accessibility-200x3.csv");
    let mut text = String::new();
    for row in 1..=SECOND_ROWS {
        let cells: Vec<String> = (1..=SECOND_COLUMNS)
            .map(|col| format!("t{row}x{col}"))
            .collect();
        text.push_str(&cells.join(","));
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|error| format!("cannot write the fixture: {error}"))?;
    Ok(path)
}

/// The ready line after a tab change: the grid kept one cell object per
/// visible column of the file it now shows.
fn assert_ready_objects(ready: &str, columns_with_header: u64) {
    let rows = count(ready, "live_row_objects");
    assert!((1..=64).contains(&rows), "{ready}");
    assert_eq!(
        count(ready, "live_cell_objects"),
        rows * columns_with_header,
        "{ready}"
    );
}

#[test]
#[ignore = "needs a display, the accessibility bus and xdotool; CI runs it"]
fn a_screen_reader_reads_the_file_of_the_tab_it_switches_to() -> Result<(), String> {
    let directory = std::env::temp_dir().join(format!("leanrows-a11y-tabs-{}", std::process::id()));
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let result = (|| {
        let first = write_fixture(&directory)?;
        let second = write_second_fixture(&directory)?;
        let mut app = Command::new(display::BINARY)
            .args(["--accessibility-test".as_ref(), first.as_os_str()])
            .env_remove("GSK_RENDERER")
            .env_remove("GDK_DEBUG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", display::BINARY))?;
        let mut stdin = app.stdin.take().ok_or("the app has no stdin")?;
        let lines = read_lines(&mut app)?;
        let mut send = |line: String| {
            writeln!(stdin, "{line}")
                .and_then(|()| stdin.flush())
                .map_err(|error| format!("cannot send {line}: {error}"))
        };
        let steps = (|| {
            let ready = next_json(&lines, "ready")?;
            let pid = count(&ready, "pid");
            let tree = read_tree(pid, ROWS, COLUMNS)?;
            assert_eq!(text(&tree, "cell_name"), "r1c1", "{tree}");
            assert_eq!(count(&tree, "first_row_cells"), COLUMNS + 1, "{tree}");

            // The second file opens in a new tab: the reader finds its rows
            // and only its columns.
            send(format!("open {}", second.display()))?;
            let opened = next_json(&lines, "ready after open")?;
            assert_eq!(count(&opened, "rows"), SECOND_ROWS, "{opened}");
            assert_eq!(count(&opened, "columns"), SECOND_COLUMNS + 1, "{opened}");
            assert_ready_objects(&opened, SECOND_COLUMNS + 1);
            let tree = read_tree(pid, SECOND_ROWS, SECOND_COLUMNS)?;
            assert_eq!(text(&tree, "cell_name"), "t1x1", "{tree}");
            assert_eq!(text(&tree, "first_row_index_text"), "1", "{tree}");
            assert_eq!(
                count(&tree, "first_row_cells"),
                SECOND_COLUMNS + 1,
                "{tree}"
            );

            // Back to the first tab with Ctrl+Tab: the first file again.
            send(String::from("key <Control>Tab"))?;
            let back = next_json(&lines, "ready after switch")?;
            assert_eq!(count(&back, "rows"), ROWS, "{back}");
            assert_ready_objects(&back, COLUMNS + 1);
            let tree = read_tree(pid, ROWS, COLUMNS)?;
            assert_eq!(text(&tree, "cell_name"), "r1c1", "{tree}");
            assert_eq!(count(&tree, "first_row_cells"), COLUMNS + 1, "{tree}");

            send(String::from("report"))?;
            let report = next_json(&lines, "report")?;
            assert_objects_match_the_view(&report);
            Ok::<(), String>(())
        })();
        drop(stdin);
        if steps.is_err() {
            let _ = app.kill();
        }
        let _ = app.wait();
        steps
    })();
    let _ = std::fs::remove_dir_all(&directory);
    result
}
