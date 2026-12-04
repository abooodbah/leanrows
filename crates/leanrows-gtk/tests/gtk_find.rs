//! Find, Go to row, Copy, Reload and zoom on an X display, driven by
//! `--tabs-test`, and the right-to-left and CJK cells drawn under them.
//!
//! - The scripted tests run each command the way its key or button does.
//! - One test presses real keys through `xdotool`, so the order in which
//!   the window, the Find box and its input method see a key is the one a
//!   person gets. It runs GTK's own input method, whose Ctrl+Shift+U entry
//!   composes text the way `IBus` does; `IBus` itself is not run.
//! - Copy is read back from the X clipboard with `xclip`.
//! - The drawn cells are checked from the grid's pixels: text stays inside
//!   its cell, starts at its own edge (right for Arabic and Hebrew), and
//!   text shortened with an ellipsis fills the cell. What each cell holds
//!   comes from the fixture table here, not from the app.
//!
//! These need an X display, a session bus, `xdotool`, `xclip` and a CJK
//! font, so they are ignored in the ordinary test run. CI runs them under
//! `xvfb-run` and `dbus-run-session` in the X11 job, after the budget.

#![cfg(target_os = "linux")]

mod display;

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The longest one command may take to answer.
const STEP_TIMEOUT: Duration = Duration::from_mins(1);

/// The longest a condition may take to hold after a key or a search.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The rows of the Find fixture, after its header line.
const FIND_ROWS: u64 = 2_000;

/// The Find fixture's special rows, by display row (the header line is
/// row 0): the field each holds.
const SPECIAL: [(u64, &str); 7] = [
    (10, "needle here"),
    (500, "a needle"),
    (700, "NEEDLE"),
    (1_200, "東京タワー"),
    (1_300, "مرحبا بالعالم"),
    (1_400, "שלום עולם"),
    (1_500, "needle end"),
];

/// A running `--tabs-test` window.
struct App {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl App {
    fn start() -> Result<Self, String> {
        Self::start_with(&[])
    }

    fn start_with(environment: &[(&str, &str)]) -> Result<Self, String> {
        let mut command = display::command();
        command
            .arg("--tabs-test")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (name, value) in environment {
            command.env(name, value);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", display::BINARY))?;
        let stdin = child.stdin.take().ok_or("the app has no stdin")?;
        let stdout = child.stdout.take().ok_or("the app has no stdout")?;
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut app = Self {
            child,
            stdin,
            lines,
        };
        app.reply("ready")?;
        Ok(app)
    }

    /// The next report named `reply`; earlier reports are printed and
    /// skipped.
    fn reply(&mut self, reply: &str) -> Result<String, String> {
        let wanted = format!("\"reply\":\"{reply}\"");
        loop {
            let line = self
                .lines
                .recv_timeout(STEP_TIMEOUT)
                .map_err(|_| format!("no {reply} report from the app"))?;
            if !line.starts_with('{') {
                continue;
            }
            println!("app: {line}");
            if line.contains(&wanted) {
                return Ok(line);
            }
        }
    }

    /// Sends one command and returns the report named `reply`.
    fn run(&mut self, command: &str, reply: &str) -> Result<String, String> {
        writeln!(self.stdin, "{command}")
            .map_err(|error| format!("cannot send {command}: {error}"))?;
        self.stdin
            .flush()
            .map_err(|error| format!("cannot send {command}: {error}"))?;
        self.reply(reply)
    }

    /// Opens a file and waits until its tab settles.
    fn open(&mut self, path: &Path) -> Result<String, String> {
        self.run(&format!("open {}", path.display()), "open")?;
        self.run("wait", "wait")
    }

    /// Runs a shortcut's command as its key does, and returns the window's
    /// report from the same moment, before any later worker answer.
    fn key(&mut self, trigger: &str) -> Result<String, String> {
        self.run(&format!("key {trigger}"), "key")
    }

    /// The Find report.
    fn report(&mut self) -> Result<String, String> {
        self.run("find-report", "find-report")
    }

    /// The first Find report for which `holds` is true, within
    /// [`SETTLE_TIMEOUT`].
    fn until(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Result<String, String> {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        loop {
            let line = self.report()?;
            if holds(&line) {
                return Ok(line);
            }
            if Instant::now() > deadline {
                return Err(format!("{what} did not happen: {line}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the active row is `row`.
    fn until_row(&mut self, row: u64) -> Result<String, String> {
        self.until(&format!("a move to row {row}"), |line| {
            count(line, "active_row") == row
        })
    }

    /// Checks that `holds` stays true for a second of Find reports.
    fn stays(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            let line = self.report()?;
            if !holds(&line) {
                return Err(format!("{what} did not hold: {line}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), String> {
        let _ = writeln!(self.stdin);
        drop(self.stdin);
        let status = display::wait_with_timeout(self.child, Duration::from_secs(30))?;
        if status.success {
            Ok(())
        } else {
            Err(String::from("the app did not exit 0"))
        }
    }
}

fn text<'a>(line: &'a str, key: &str) -> &'a str {
    display::string(line, key).unwrap_or_default()
}

fn count(line: &str, key: &str) -> u64 {
    display::number(line, key).unwrap_or(u64::MAX)
}

fn flag(line: &str, key: &str) -> bool {
    display::boolean(line, key).unwrap_or_default()
}

/// A folder of generated files, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, String> {
        let path =
            std::env::temp_dir().join(format!("leanrows-find-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
        Ok(Self(path))
    }

    /// The Find fixture: a header line, then `rows` rows `rowN,value`
    /// whose values are `plainN` except at [`SPECIAL`] rows.
    fn find_fixture(&self, rows: u64) -> Result<PathBuf, String> {
        let path = self.0.join("find.csv");
        let mut body = String::from("name,value\n");
        for row in 1..=rows {
            let value = SPECIAL
                .iter()
                .find(|(special, _)| *special == row)
                .map_or_else(|| format!("plain{row}"), |(_, value)| (*value).to_owned());
            let _ = writeln!(body, "row{row},{value}");
        }
        std::fs::write(&path, body).map_err(|error| error.to_string())?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The X clipboard's text, read by `xclip` while the app owns it.
fn clipboard() -> Result<String, String> {
    let output = Command::new("timeout")
        .args([
            "10",
            "xclip",
            "-o",
            "-selection",
            "clipboard",
            "-t",
            "UTF8_STRING",
        ])
        .output()
        .map_err(|error| format!("cannot run xclip: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "xclip failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}

/// Runs `xdotool` with `arguments`.
fn xdotool(arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("timeout")
        .arg("10")
        .arg("xdotool")
        .args(arguments)
        .output()
        .map_err(|error| format!("cannot run xdotool: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "xdotool {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// What Copy puts on the clipboard for the Find fixture's display `row`.
fn copied_row(row: u64) -> String {
    let value = SPECIAL
        .iter()
        .find(|(special, _)| *special == row)
        .map_or_else(|| format!("plain{row}"), |(_, value)| (*value).to_owned());
    format!("{}\trow{row}\t{value}", row + 1)
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn find_next_and_previous_move_through_the_matches_in_every_script() -> Result<(), String> {
    let scratch = Scratch::new("next")?;
    let fixture = scratch.find_fixture(FIND_ROWS)?;
    let mut app = App::start()?;
    app.open(&fixture)?;

    // Ctrl+F puts the focus in the Find box and says how Find matches.
    let focused = app.key("<Control>f")?;
    assert_eq!(text(&focused, "focus"), "find", "{focused}");
    assert_eq!(
        text(&focused, "status"),
        "Find uses literal raw UTF-8 bytes; case-insensitive matching folds ASCII only"
    );

    // F3 starts a search at the first match; F3 and Shift+F3 step on and
    // back. Without Match case, ASCII letters match in either case.
    app.run("find-text needle", "find-text")?;
    let first = app.key("F3")?;
    assert!(
        text(&first, "status").starts_with("Find started | raw UTF-8 bytes | ASCII-only"),
        "{first}"
    );
    let first = app.until_row(10)?;
    assert!(
        text(&first, "status").contains("match 1 at row 11"),
        "{first}"
    );
    app.key("F3")?;
    app.until_row(500)?;
    app.key("F3")?;
    app.until_row(700)?;
    let back = app.key("<Shift>F3")?;
    assert!(
        text(&back, "status").starts_with("Find previous requested"),
        "{back}"
    );
    app.until_row(500)?;
    // Enter in the box is Find next.
    app.run("find-activate", "find-activate")?;
    app.until_row(700)?;

    // Match case starts a new search that skips NEEDLE.
    app.run("match-case on", "match-case")?;
    app.key("F3")?;
    app.until_row(10)?;
    app.key("F3")?;
    app.until_row(500)?;
    app.key("F3")?;
    let exact = app.until_row(1_500)?;
    assert!(text(&exact, "status").contains("exact case"), "{exact}");
    // A match is shown once. Going elsewhere asks the worker for those
    // rows, and its answer, which still names the match, leaves them shown.
    app.run("goto 21", "goto")?;
    app.until_row(20)?;
    app.stays("the move away from the match", |line| {
        count(line, "active_row") == 20
    })?;
    app.run("match-case off", "match-case")?;

    // Japanese, Arabic and Hebrew text, as an input method commits it.
    for (needle, row) in [("東京", 1_200), ("مرحبا", 1_300), ("שלום", 1_400)] {
        app.run(&format!("find-text {needle}"), "find-text")?;
        app.key("F3")?;
        app.until_row(row)?;
    }

    // An empty box, and the Windows box's length limit: 1,023 UTF-16 units
    // search, 1,024 do not.
    app.run("find-text ", "find-text")?;
    let empty = app.key("F3")?;
    assert_eq!(
        text(&empty, "status"),
        "Find next failed: enter text to find"
    );
    app.run(&format!("find-text {}", "a".repeat(1_024)), "find-text")?;
    let long = app.key("F3")?;
    assert_eq!(
        text(&long, "status"),
        "Find next failed: Find text is too long"
    );
    app.run(&format!("find-text {}", "a".repeat(1_023)), "find-text")?;
    let longest = app.key("F3")?;
    assert!(
        text(&longest, "status").starts_with("Find started"),
        "{longest}"
    );
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn find_explains_what_it_cannot_search() -> Result<(), String> {
    let mut app = App::start()?;
    // No file: Ctrl+F says so and the focus stays where it was.
    let none = app.key("<Control>f")?;
    assert_eq!(
        text(&none, "status"),
        "Find failed: open a document before searching"
    );
    assert_ne!(text(&none, "focus"), "find", "{none}");

    // A workbook: the worker's answer is shown.
    app.open(&display::committed_fixture(
        "xlsx/libreoffice-document-smoke.xlsx",
    ))?;
    app.run("find-text LeanRows", "find-text")?;
    app.key("F3")?;
    app.until("the workbook's Find answer", |line| {
        text(line, "status").contains("Find is not available for .xlsx workbooks yet")
    })?;
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn go_to_row_selects_an_indexed_row_and_explains_the_rest() -> Result<(), String> {
    let scratch = Scratch::new("goto")?;
    let fixture = scratch.find_fixture(FIND_ROWS)?;
    let mut app = App::start()?;
    app.open(&fixture)?;
    let rows = FIND_ROWS + 1;

    let moved = app.run("goto 1500", "goto")?;
    assert!(!flag(&moved, "goto_open"), "{moved}");
    let moved = app.until_row(1_499)?;
    assert_eq!(text(&moved, "focus"), "grid", "{moved}");

    for (typed, message) in [
        (
            "0",
            String::from("Row numbers are 1-based; enter 1 or greater."),
        ),
        (
            "",
            String::from("Enter a row number from 1 through 18,446,744,073,709,551,615."),
        ),
        ("12a", String::from("Use decimal digits only.")),
        (
            "2002",
            format!("row 2002 is not indexed; the current available range is 1 through {rows}"),
        ),
        (
            "18446744073709551616",
            String::from("The row number exceeds the 64-bit document limit."),
        ),
    ] {
        let refused = app.run(&format!("goto {typed}"), "goto")?;
        assert!(flag(&refused, "goto_open"), "{typed}: {refused}");
        // The box shows, pointing at More: the toolbar's Go to row button
        // is left to the More menu at the narrow stage.
        assert_eq!(text(&refused, "goto_anchor"), "more", "{typed}: {refused}");
        assert_eq!(text(&refused, "goto_error"), message, "{typed}");
        assert_eq!(count(&refused, "active_row"), 1_499, "{typed}");
    }
    // The last indexed row is the edge.
    app.run(&format!("goto {rows}"), "goto")?;
    app.until_row(rows - 1)?;
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn copy_puts_the_active_row_on_the_clipboard_as_windows_does() -> Result<(), String> {
    let scratch = Scratch::new("copy")?;
    let fixture = scratch.find_fixture(FIND_ROWS)?;
    let mut app = App::start()?;
    app.open(&fixture)?;
    for row in [1_300, 1_200, 1] {
        app.run(&format!("goto {}", row + 1), "goto")?;
        app.until_row(row)?;
        let copied = app.key("<Control>c")?;
        assert!(
            text(&copied, "status").starts_with("Copied 1 cached row(s) as tab-delimited text ("),
            "{copied}"
        );
        assert_eq!(clipboard()?, copied_row(row), "row {row}");
    }
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn zoom_keys_step_through_the_shared_levels_and_scale_the_columns() -> Result<(), String> {
    let scratch = Scratch::new("zoom")?;
    let fixture = scratch.find_fixture(FIND_ROWS)?;
    let mut app = App::start()?;
    app.open(&fixture)?;
    let actual = app.report()?;
    assert_eq!(count(&actual, "zoom"), 100);
    assert_eq!(count(&actual, "column_width"), 120);
    let row_height = count(&actual, "row_height");
    for (key, zoom, width) in [
        ("<Control>plus", 110, 132),
        ("<Control>equal", 125, 150),
        ("<Control>KP_Add", 150, 180),
        ("<Control>minus", 125, 150),
        ("<Control>KP_Subtract", 110, 132),
        ("<Control>0", 100, 120),
        ("<Control>minus", 90, 108),
        ("<Control>KP_0", 100, 120),
    ] {
        let pressed = app.key(key)?;
        assert_eq!(text(&pressed, "status"), format!("Zoom {zoom}%"), "{key}");
        let line = app.report()?;
        assert_eq!(count(&line, "zoom"), zoom, "{key}: {line}");
        assert_eq!(count(&line, "column_width"), width, "{key}");
        let height = count(&line, "row_height");
        match zoom.cmp(&100) {
            std::cmp::Ordering::Greater => assert!(height > row_height, "{key}: {line}"),
            std::cmp::Ordering::Less => assert!(height <= row_height, "{key}: {line}"),
            std::cmp::Ordering::Equal => assert_eq!(height, row_height, "{key}"),
        }
    }
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn reload_reads_the_file_again_in_the_same_tab() -> Result<(), String> {
    let scratch = Scratch::new("reload")?;
    let fixture = scratch.find_fixture(100)?;
    let mut app = App::start()?;
    app.open(&fixture)?;
    let before = app.report()?;
    assert_eq!(count(&before, "rows"), 101);
    scratch.find_fixture(300)?;
    app.key("F5")?;
    app.until("the reloaded rows", |line| count(line, "rows") == 301)?;
    app.finish()
}

/// The right-to-left and CJK fixture, by display row: what each data cell
/// holds, as the checks name it. Column 0 is the row number, column 1 the
/// script name, column 2 a short field, column 3 a long one and column 4 an
/// empty one.
const SCRIPT_ROWS: [(u64, &str, &str); 6] = [
    (1, "rtl", "rtl-cut"),
    (2, "rtl", "rtl-cut"),
    (3, "ltr", "ltr-cut"),
    (4, "ltr", "ltr-cut"),
    (5, "ltr", "ltr-cut"),
    // "abc שלום" starts left to right; "مرحبا abc" starts right to left.
    (6, "ltr", "rtl"),
];

/// Row 7's last cell holds a letter under and over 54 stacked marks each
/// way, much taller than a row. Its neighbours are empty: row 6's and row
/// 8's last cells and row 7's other fields. Each cell clips its text, so
/// none of the stack reaches them. The stacked cell itself is not checked.
const STACK_NEIGHBOURS: [&str; 9] = [
    "7:0:ltr",
    "7:1:ltr",
    "7:2:empty",
    "7:3:empty",
    "8:0:ltr",
    "8:1:ltr",
    "8:2:empty",
    "8:3:empty",
    "8:4:empty",
];

fn ink_cells() -> String {
    let mut cells = Vec::new();
    for (row, short, long) in SCRIPT_ROWS {
        cells.push(format!("{row}:0:ltr"));
        cells.push(format!("{row}:1:ltr"));
        cells.push(format!("{row}:2:{short}"));
        cells.push(format!("{row}:3:{long}"));
        cells.push(format!("{row}:4:empty"));
    }
    cells.extend(STACK_NEIGHBOURS.iter().map(|cell| (*cell).to_owned()));
    cells.join(" ")
}

/// Checks every cell of an ink report: in its place, and drawn with a font
/// that has every glyph.
fn assert_ink(report: &str, zoom: u64) {
    assert_eq!(count(report, "zoom"), zoom, "{report}");
    let cells = report.matches("\"cell\":").count();
    assert_eq!(
        cells,
        SCRIPT_ROWS.len() * 5 + STACK_NEIGHBOURS.len(),
        "{report}"
    );
    assert!(!report.contains("\"ok\":false"), "zoom {zoom}: {report}");
    assert_eq!(
        report.matches("\"unknown_glyphs\":0,").count(),
        cells,
        "a glyph has no font: {report}"
    );
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn right_to_left_and_cjk_text_stays_in_its_cell_from_its_own_edge() -> Result<(), String> {
    let mut app = App::start()?;
    app.open(&display::committed_fixture("right-to-left-and-cjk.csv"))?;
    // The active cell's border is drawn on the cell's edge pixels; keep it
    // on row 0, which is not checked.
    app.run("select-cell 0 0", "select-cell")?;
    let cells = ink_cells();
    let actual = app.run(&format!("ink {cells}"), "ink")?;
    assert_ink(&actual, 100);
    for _ in 0..3 {
        app.key("<Control>plus")?;
    }
    app.run("select-cell 0 0", "select-cell")?;
    let zoomed = app.run(&format!("ink {cells}"), "ink")?;
    assert_ink(&zoomed, 150);
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn real_keys_reach_the_find_box_the_grid_and_an_input_method() -> Result<(), String> {
    let scratch = Scratch::new("keys")?;
    let fixture = scratch.find_fixture(FIND_ROWS)?;
    // GTK's own input method: Ctrl+Shift+U, hex digits, then Enter
    // compose a character as IBus composes one.
    let mut app = App::start_with(&[("GTK_IM_MODULE", "gtk-im-context-simple")])?;
    app.open(&fixture)?;
    let window = xdotool(&["search", "--sync", "--name", "find.csv - LeanRows"])?;
    let window = window.lines().next().unwrap_or_default().to_owned();
    xdotool(&["windowfocus", "--sync", &window])?;
    let press = |keys: &str| xdotool(&["key", "--clearmodifiers", keys]);

    // Ctrl+F, typing, Enter and Shift+Enter in the box; Esc back to rows.
    press("ctrl+f")?;
    app.until("Ctrl+F", |line| text(line, "focus") == "find")?;
    xdotool(&["type", "--delay", "20", "needle"])?;
    app.until("typing", |line| text(line, "find_text") == "needle")?;
    press("Return")?;
    app.until_row(10)?;
    press("Return")?;
    app.until_row(500)?;
    press("shift+Return")?;
    app.until_row(10)?;
    press("F3")?;
    app.until_row(500)?;
    press("Escape")?;
    app.until("Esc", |line| text(line, "focus") == "grid")?;

    // Ctrl+C on the rows copies the row; in the box it copies the box's
    // own text.
    press("ctrl+c")?;
    assert_eq!(clipboard()?, copied_row(500));
    press("ctrl+f")?;
    app.until("Ctrl+F again", |line| text(line, "focus") == "find")?;
    press("ctrl+c")?;
    assert_eq!(clipboard()?, "needle");

    // Composing: the keys taken before the box (Ctrl+O) and after it (F3)
    // wait for the input method, and the Enter that ends the composition
    // does not search.
    press("ctrl+a")?;
    press("BackSpace")?;
    app.until("clearing the box", |line| {
        text(line, "find_text").is_empty()
    })?;
    press("ctrl+shift+u")?;
    xdotool(&["type", "--delay", "20", "3042"])?;
    app.until("composing", |line| flag(line, "composing"))?;
    press("ctrl+o")?;
    press("F3")?;
    let held = app.report()?;
    assert_eq!(
        count(&held, "toplevels"),
        1,
        "Ctrl+O opened a dialog: {held}"
    );
    assert_eq!(count(&held, "active_row"), 500, "{held}");
    // F3 on the empty box would say "Find next failed".
    assert!(!text(&held, "status").contains("Find next"), "{held}");
    press("Return")?;
    let committed = app.until("the composed character", |line| {
        !flag(line, "composing") && text(line, "find_text") == "あ"
    })?;
    // An Enter that reached the box would have started a search.
    assert!(
        !text(&committed, "status").starts_with("Find started"),
        "{committed}"
    );
    assert_eq!(count(&committed, "active_row"), 500);

    // GTK's own input method keeps F3 while it composes. An input method
    // that passes it on leaves it to the window, which also waits: the box
    // holds "needle", so an F3 that searched would move off row 500.
    app.run("find-text needle", "find-text")?;
    let composing = app.run("preedit あ", "preedit")?;
    assert!(flag(&composing, "composing"), "{composing}");
    let before = text(&composing, "status");
    press("F3")?;
    app.stays("the row and status while composing", |line| {
        count(line, "active_row") == 500 && text(line, "status") == before
    })?;
    let ended = app.run("preedit ", "preedit")?;
    assert!(!flag(&ended, "composing"), "{ended}");
    press("F3")?;
    app.until("F3 after the composition", |line| {
        count(line, "active_row") != 500
    })?;

    // Ctrl+G, a typed row, Enter.
    press("ctrl+g")?;
    app.until("Ctrl+G", |line| {
        flag(line, "goto_open") && text(line, "focus") == "goto"
    })?;
    xdotool(&["type", "--delay", "20", "1500"])?;
    press("Return")?;
    let moved = app.until_row(1_499)?;
    assert!(!flag(&moved, "goto_open"), "{moved}");

    // Ctrl with the wheel over the rows zooms them.
    xdotool(&[
        "mousemove",
        "--window",
        &window,
        "500",
        "400",
        "keydown",
        "ctrl",
        "click",
        "4",
        "keyup",
        "ctrl",
    ])?;
    app.until("Ctrl+wheel", |line| count(line, "zoom") == 110)?;
    // The wheel alone scrolls and leaves the zoom.
    xdotool(&["click", "5"])?;
    app.stays("the zoom after a plain wheel", |line| {
        count(line, "zoom") == 110
    })?;
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn a_click_away_from_a_composition_brings_the_keys_back() -> Result<(), String> {
    let scratch = Scratch::new("click-away")?;
    let fixture = scratch.find_fixture(FIND_ROWS)?;
    let mut app = App::start_with(&[("GTK_IM_MODULE", "gtk-im-context-simple")])?;
    app.open(&fixture)?;
    let window = xdotool(&["search", "--sync", "--name", "find.csv - LeanRows"])?;
    let window = window.lines().next().unwrap_or_default().to_owned();
    xdotool(&["windowfocus", "--sync", &window])?;
    let press = |keys: &str| xdotool(&["key", "--clearmodifiers", keys]);

    // Both shortcut tables wait while the Find box composes. A click on
    // the rows in the middle of a composition ends it, and the keys work
    // again.
    press("ctrl+f")?;
    app.until("Ctrl+F", |line| text(line, "focus") == "find")?;
    press("ctrl+shift+u")?;
    xdotool(&["type", "--delay", "20", "3042"])?;
    app.until("composing", |line| flag(line, "composing"))?;
    xdotool(&["mousemove", "--window", &window, "500", "400", "click", "1"])?;
    app.until("a click on the rows", |line| {
        text(line, "focus") == "grid" && !flag(line, "composing")
    })?;
    press("ctrl+f")?;
    app.until("Ctrl+F after the click", |line| {
        text(line, "focus") == "find"
    })?;
    app.finish()
}
