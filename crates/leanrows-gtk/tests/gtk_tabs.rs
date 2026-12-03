//! The window's chrome and tabs on an X display, driven by `--tabs-test`:
//! the empty state, opening files into tabs, switching and closing them by
//! shortcut and by the close button, the tab limit, dropped files, files
//! that fail or hold no rows, and the Open dialog.
//!
//! These need an X display and a session bus, so they are ignored in the
//! ordinary test run. CI runs them under `xvfb-run` and `dbus-run-session`.
//! The tab order rules themselves are the shared model's, tested in
//! `leanrows-shell` (`tabs.rs`).

#![cfg(target_os = "linux")]

mod display;

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use leanrows_shell::tabs::{MAX_OPEN_TABS, SUPPORTED_EXTENSIONS};

/// The longest one command may take to answer.
const STEP_TIMEOUT: Duration = Duration::from_mins(1);

/// A running `--tabs-test` window.
struct App {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl App {
    fn start() -> Result<(Self, String), String> {
        let mut child = Command::new(display::BINARY)
            .arg("--tabs-test")
            .env_remove("GSK_RENDERER")
            .env_remove("GDK_DEBUG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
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
        let ready = app.reply("ready")?;
        Ok((app, ready))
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

    /// Presses a shortcut and returns the report after it.
    fn key(&mut self, trigger: &str) -> Result<String, String> {
        self.run(&format!("key {trigger}"), "key")?;
        self.run("wait", "wait")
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

/// The JSON array of strings under `key`, as written by the app.
fn list(line: &str, key: &str) -> Vec<String> {
    let start = format!("\"{key}\":[");
    let Some(at) = line.find(&start) else {
        return Vec::new();
    };
    let rest = &line[at + start.len()..];
    let inner = &rest[..rest.find(']').unwrap_or(0)];
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split("\",\"")
        .map(|item| item.trim_matches('"').to_owned())
        .collect()
}

/// A folder of generated files, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, String> {
        let path =
            std::env::temp_dir().join(format!("leanrows-tabs-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
        Ok(Self(path))
    }

    /// Writes a CSV of `rows` rows at `relative`.
    fn csv(&self, relative: &str, rows: u64) -> Result<PathBuf, String> {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut body = String::from("name,value\n");
        for row in 1..=rows {
            let _ = writeln!(body, "row{row},{row}");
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

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn files_open_into_tabs_that_switch_like_the_windows_shell() -> Result<(), String> {
    let csv = display::committed_fixture("document-smoke.csv");
    let log = display::committed_fixture("document-smoke.log");
    let (mut app, ready) = App::start()?;

    // The empty window shows the welcome state and its Open button holds
    // the focus.
    assert_eq!(list(&ready, "labels"), ["LeanRows"]);
    assert!(!flag(&ready, "strip_visible"), "{ready}");
    assert!(flag(&ready, "empty_visible") && !flag(&ready, "grid_visible"));
    assert_eq!(text(&ready, "eyebrow"), "LEANROWS");
    assert_eq!(
        text(&ready, "empty_title"),
        "Open large files without loading them all."
    );
    assert!(flag(&ready, "empty_open_visible"));
    assert_eq!(text(&ready, "empty_open_label"), "Open a data file");
    assert!(flag(&ready, "toolbar_visible") && flag(&ready, "open_visible"));
    assert_eq!(text(&ready, "open_label"), "Open file");
    assert!(flag(&ready, "status_visible"));
    assert_eq!(text(&ready, "status"), "Ready");
    assert_eq!(text(&ready, "file_name"), "LeanRows");
    assert_eq!(text(&ready, "file_meta"), "Large-file row viewer");
    assert_eq!(text(&ready, "title"), "LeanRows");
    assert!(!flag(&ready, "progress_visible"));
    assert_eq!(text(&ready, "focus"), "empty_open");
    assert_eq!(count(&ready, "workers"), 0);

    // The first file uses the blank tab; the strip stays hidden.
    let first = app.open(&csv)?;
    assert_eq!(list(&first, "labels"), ["document-smoke.csv"]);
    assert!(!flag(&first, "strip_visible"), "{first}");
    assert!(flag(&first, "grid_visible") && !flag(&first, "empty_visible"));
    assert!(flag(&first, "scan_complete") && !flag(&first, "progress_visible"));
    assert!(text(&first, "status").starts_with("Ready | "), "{first}");
    let bytes = std::fs::metadata(&csv)
        .map_err(|error| error.to_string())?
        .len();
    assert_eq!(
        text(&first, "file_meta"),
        format!("{bytes} bytes | read-only source")
    );
    assert_eq!(text(&first, "file_name"), "document-smoke.csv");
    assert_eq!(text(&first, "title"), "document-smoke.csv - LeanRows");
    assert_eq!(text(&first, "focus"), "grid");
    assert_eq!(count(&first, "workers"), 1);

    // The second file opens a tab after it and the strip shows both.
    let second = app.open(&log)?;
    assert_eq!(
        list(&second, "labels"),
        ["document-smoke.csv", "document-smoke.log"]
    );
    assert_eq!(list(&second, "strip_labels"), list(&second, "labels"));
    assert!(flag(&second, "strip_visible"));
    assert_eq!(count(&second, "strip_pages"), 2);
    assert_eq!(count(&second, "active"), 1);
    assert_eq!(count(&second, "strip_current"), 1);
    assert_eq!(text(&second, "focus"), "grid");
    assert_eq!(count(&second, "workers"), 2);

    // A file already open is shown again, not opened twice.
    let again = app.open(&csv)?;
    assert_eq!(count(&again, "active"), 0);
    assert_eq!(list(&again, "labels").len(), 2);
    assert_eq!(count(&again, "strip_current"), 0);
    assert_eq!(text(&again, "title"), "document-smoke.csv - LeanRows");

    // Shortcuts switch, wrapping at the ends; numbers pick by position and
    // 9 is the last tab.
    for (trigger, active) in [
        ("<Control>Tab", 1),
        ("<Control>Tab", 0),
        ("<Control><Shift>ISO_Left_Tab", 1),
        ("<Control>Page_Up", 0),
        ("<Control>Page_Down", 1),
        ("<Control>1", 0),
        ("<Control>9", 1),
        ("<Control>2", 1),
        ("<Control>8", 1),
    ] {
        let report = app.key(trigger)?;
        assert_eq!(count(&report, "active"), active, "{trigger}: {report}");
        assert_eq!(count(&report, "strip_current"), active, "{trigger}");
        assert_eq!(text(&report, "focus"), "grid", "{trigger}");
    }
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn each_tab_keeps_its_place_and_closing_follows_the_windows_shell() -> Result<(), String> {
    let csv = display::committed_fixture("document-smoke.csv");
    let log = display::committed_fixture("document-smoke.log");
    let scratch = Scratch::new("switch")?;
    let tall = scratch.csv("long.csv", 5_000)?;
    let (mut app, _) = App::start()?;
    let first = app.open(&csv)?;
    app.open(&log)?;

    // Each tab keeps its place in its own file.
    let third = app.open(&tall)?;
    assert_eq!(count(&third, "active"), 2);
    let selected = app.run("select 4000", "select")?;
    assert_eq!(count(&selected, "active_row"), 4000);
    let moved = display::number(&selected, "vertical").unwrap_or_default();
    assert!(moved > 0, "the grid scrolled to row 4001: {selected}");
    let away = app.key("<Control>1")?;
    assert_eq!(count(&away, "active_row"), 0, "{away}");
    assert_eq!(count(&away, "rows"), count(&first, "rows"));
    let back = app.key("<Control>9")?;
    assert_eq!(count(&back, "active_row"), 4000, "{back}");
    // The header line is row 1, so 5,000 data lines make 5,001 rows.
    assert_eq!(count(&back, "rows"), 5_001, "{back}");
    assert_eq!(display::number(&back, "vertical"), Some(moved));

    // The close button closes its own tab; the active tab stays.
    let closed = app.run("close-button 0", "closed")?;
    assert_eq!(list(&closed, "labels"), ["document-smoke.log", "long.csv"]);
    assert_eq!(count(&closed, "active"), 1);
    assert_eq!(count(&closed, "workers"), 2);
    // A middle click closes the tab under the pointer.
    app.open(&csv)?;
    let middle = app.run("middle-click 0", "closed")?;
    assert_eq!(
        list(&middle, "labels"),
        ["long.csv", "document-smoke.csv"],
        "{middle}"
    );
    assert_eq!(count(&middle, "active"), 1, "{middle}");
    app.key("<Control>1")?;
    let shown = app.run("close-button 1", "closed")?;
    assert_eq!(list(&shown, "labels"), ["long.csv"], "{shown}");
    let last = app.open(&log)?;
    assert_eq!(list(&last, "labels"), ["long.csv", "document-smoke.log"]);
    assert_eq!(count(&last, "active"), 1);
    // Closing the active tab at the end shows its left neighbour.
    app.run("key <Control>w", "closed")?;
    let left = app.run("wait", "wait")?;
    assert_eq!(list(&left, "labels"), ["long.csv"]);
    assert_eq!(count(&left, "active_row"), 4000, "{left}");
    assert!(!flag(&left, "strip_visible"));
    assert_eq!(text(&left, "focus"), "grid");
    // Closing the last file leaves the welcome state in a fresh tab.
    app.run("key <Control>F4", "closed")?;
    let fresh = app.run("wait", "wait")?;
    assert_eq!(list(&fresh, "labels"), ["LeanRows"]);
    assert!(flag(&fresh, "empty_visible") && !flag(&fresh, "grid_visible"));
    assert_eq!(text(&fresh, "eyebrow"), "LEANROWS");
    assert_eq!(text(&fresh, "title"), "LeanRows");
    assert_eq!(text(&fresh, "status"), "Ready");
    assert_eq!(text(&fresh, "focus"), "empty_open");
    assert_eq!(count(&fresh, "workers"), 0);
    // The blank tab does not close.
    let still = app.key("<Control>w")?;
    assert_eq!(list(&still, "labels"), ["LeanRows"]);
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_strip_holds_at_most_32_files_and_drops_open_only_supported_files() -> Result<(), String> {
    let scratch = Scratch::new("limit")?;
    let mut files = Vec::new();
    for index in 0..33 {
        files.push(scratch.csv(&format!("file{index:02}.csv"), 3)?);
    }
    let (mut app, _) = App::start()?;
    let one = app.open(&files[0])?;
    for path in &files[1..32] {
        app.run(&format!("open {}", path.display()), "open")?;
    }
    let full = app.run("wait", "wait")?;
    // Each open file keeps its worker and its tab, as on Windows; the cost
    // of a small file's tab stays under half a MiB.
    let per_tab = count(&full, "pss_after_trim_bytes")
        .saturating_sub(count(&one, "pss_after_trim_bytes"))
        / 31;
    println!(
        "PSS after a trim: 1 tab {} bytes, 32 tabs {} bytes, {per_tab} bytes per added tab",
        count(&one, "pss_after_trim_bytes"),
        count(&full, "pss_after_trim_bytes")
    );
    assert!(per_tab <= 512 * 1024, "{per_tab} bytes per tab");
    assert_eq!(list(&full, "labels").len(), 32);
    assert_eq!(count(&full, "strip_pages"), 32);
    assert_eq!(count(&full, "workers"), 32);
    let refused = app.run(&format!("open {}", files[32].display()), "open")?;
    assert_eq!(list(&refused, "labels").len(), 32);
    assert_eq!(
        text(&refused, "status"),
        "Could not open a file: close a tab first; LeanRows keeps at most 32 files open"
    );
    let dropped: Vec<String> = files
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    let too_many = app.run(&format!("drop {}", dropped.join("\t")), "drop")?;
    assert_eq!(
        text(&too_many, "status"),
        "Could not open dropped files: drop at most 32 files at once"
    );
    app.finish()?;

    // A drop opens the supported files in tabs and counts the rest; two
    // files of one name are told apart by their folders.
    let same_a = scratch.csv("a/rows.csv", 2)?;
    let same_b = scratch.csv("b/rows.csv", 2)?;
    let other = scratch.0.join("rows.parquet");
    std::fs::write(&other, b"PAR1").map_err(|error| error.to_string())?;
    let (mut app, _) = App::start()?;
    let report = app.run(
        &format!(
            "drop {}\t{}\t{}",
            same_a.display(),
            other.display(),
            same_b.display()
        ),
        "drop",
    )?;
    assert_eq!(list(&report, "labels"), ["rows.csv (a)", "rows.csv (b)"]);
    assert_eq!(list(&report, "strip_labels"), list(&report, "labels"));
    assert_eq!(
        text(&report, "status"),
        "Skipped 1 unsupported file(s); use CSV, TSV, JSONL, NDJSON, LOG, TXT, or XLSX"
    );
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn a_file_that_fails_or_has_no_rows_shows_its_empty_state() -> Result<(), String> {
    let scratch = Scratch::new("empty")?;
    let missing = scratch.0.join("missing.csv");
    let empty = display::committed_fixture("document-smoke-empty.log");
    let (mut app, _) = App::start()?;
    let failed = app.open(&missing)?;
    assert_eq!(list(&failed, "labels"), ["missing.csv"]);
    assert!(flag(&failed, "empty_visible") && !flag(&failed, "grid_visible"));
    assert_eq!(text(&failed, "eyebrow"), "COULD NOT OPEN");
    assert_eq!(
        text(&failed, "empty_title"),
        "This file could not be displayed."
    );
    assert!(
        text(&failed, "status").starts_with("Could not read file: "),
        "{failed}"
    );
    assert!(!flag(&failed, "progress_visible"));
    assert_eq!(text(&failed, "focus"), "empty_open");

    let nothing = app.open(&empty)?;
    assert_eq!(count(&nothing, "active"), 1);
    assert_eq!(text(&nothing, "eyebrow"), "EMPTY FILE");
    assert_eq!(text(&nothing, "empty_title"), "This file has no rows.");
    assert!(!flag(&nothing, "grid_visible"));
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_open_buttons_and_ctrl_o_show_the_open_dialog() -> Result<(), String> {
    let scratch = Scratch::new("dialog")?;
    let picked = scratch.csv("picked.csv", 3)?;
    std::fs::create_dir_all(scratch.0.join("folder")).map_err(|error| error.to_string())?;
    let (mut app, ready) = App::start()?;
    let pss_before = count(&ready, "pss_after_trim_bytes");
    for command in ["click-open", "click-empty-open", "key <Control>o"] {
        let verb = command.split(' ').next().unwrap_or(command);
        let shown = app.run(command, verb)?;
        assert!(flag(&shown, "dialog_open"), "{command}: {shown}");
        // With no desktop portal (as in CI) GTK shows its own chooser in
        // this process; the bundle has every icon it names, so it loads no
        // SVG and shows no missing-icon marks.
        let state = app.run("report", "report")?;
        assert_eq!(count(&state, "toplevels"), 2, "{command}: {state}");
        assert!(!list(&state, "dialog_icons").is_empty(), "{state}");
        assert_eq!(
            list(&state, "missing_icons"),
            Vec::<String>::new(),
            "{command}"
        );
        let closed = app.run("dialog-cancel", "dialog-closed")?;
        assert!(!flag(&closed, "dialog_open"), "{closed}");
        assert_eq!(text(&closed, "focus"), "empty_open", "{command}");
        assert!(!flag(&closed, "svg_loader"), "{command}: {closed}");
        println!(
            "PSS after the dialog closed and a trim: {} bytes (before {pss_before})",
            count(&closed, "pss_after_trim_bytes"),
        );
    }

    // Picking a file and pressing Open opens it through the dialog's own
    // callback. The dialog shows the file's folder, with a folder and a
    // data file in its list, all drawn from the bundle.
    app.run("click-open", "click-open")?;
    let shown = app.run(
        &format!("dialog-accept {}", picked.display()),
        "dialog-picked",
    )?;
    assert_eq!(
        list(&shown, "missing_icons"),
        Vec::<String>::new(),
        "{shown}"
    );
    let icons = list(&shown, "dialog_icons");
    assert!(
        icons.iter().any(|name| name == "folder-symbolic"),
        "{shown}"
    );
    assert!(
        icons.iter().any(|name| name == "text-x-generic-symbolic"),
        "{shown}"
    );
    let opened = app.reply("dialog-closed")?;
    assert!(!flag(&opened, "dialog_open"), "{opened}");
    let settled = app.run("wait", "wait")?;
    assert_eq!(list(&settled, "labels"), ["picked.csv"], "{settled}");
    assert_eq!(text(&settled, "focus"), "grid", "{settled}");
    assert!(!flag(&settled, "svg_loader"), "{settled}");
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn an_open_or_a_drop_of_exactly_32_files_opens_them_all_and_33_open_none() -> Result<(), String> {
    let scratch = Scratch::new("exact")?;
    let mut files = Vec::new();
    for index in 0..=MAX_OPEN_TABS {
        files.push(scratch.csv(&format!("file{index:02}.csv"), 3)?);
    }
    let joined = |paths: &[PathBuf]| -> String {
        paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\t")
    };

    // The Open dialog's result: 33 files are refused as a whole and the
    // window keeps its blank tab; 32 files open in 32 tabs.
    let (mut app, ready) = App::start()?;
    let refused = app.run(
        &format!("dialog-result {}", joined(&files)),
        "dialog-closed",
    )?;
    assert_eq!(
        text(&refused, "status"),
        "Too many files were selected at once; select fewer files"
    );
    assert_eq!(list(&refused, "labels"), list(&ready, "labels"));
    assert_eq!(count(&refused, "workers"), 0);
    app.run(
        &format!("dialog-result {}", joined(&files[..MAX_OPEN_TABS])),
        "dialog-closed",
    )?;
    let opened = app.run("wait", "wait")?;
    assert_eq!(list(&opened, "labels").len(), MAX_OPEN_TABS, "{opened}");
    assert_eq!(count(&opened, "workers"), 32);
    app.finish()?;

    // A drop of exactly 32 files into an empty window opens them all.
    let (mut app, _) = App::start()?;
    app.run(&format!("drop {}", joined(&files[..MAX_OPEN_TABS])), "drop")?;
    let dropped = app.run("wait", "wait")?;
    assert_eq!(list(&dropped, "labels").len(), MAX_OPEN_TABS, "{dropped}");
    assert!(text(&dropped, "status").starts_with("Ready"), "{dropped}");
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_open_dialog_shows_data_files_first_and_opens_only_once() -> Result<(), String> {
    let (mut app, _) = App::start()?;
    let first = app.run("click-open", "click-open")?;
    assert!(flag(&first, "dialog_open"), "{first}");
    // A second press while the dialog is open shows no second dialog. The
    // chooser maps after the portal call fails, so give it time to appear.
    app.run("click-open", "click-open")?;
    std::thread::sleep(Duration::from_secs(2));
    let state = app.run("report", "report")?;
    assert_eq!(count(&state, "toplevels"), 2, "{state}");

    // The data filter comes first and is chosen; it takes every kind
    // LeanRows reads and nothing else. The second takes every file.
    let filters = app.run("dialog-filters", "dialog-filters")?;
    assert_eq!(
        list(&filters, "filters"),
        ["Data and log files", "All files"],
        "{filters}"
    );
    assert_eq!(text(&filters, "current"), "Data and log files", "{filters}");
    assert_eq!(text(&filters, "default"), "Data and log files", "{filters}");
    let mut supported: Vec<String> = SUPPORTED_EXTENSIONS
        .iter()
        .map(|extension| format!("sample.{extension}"))
        .collect();
    assert_eq!(list(&filters, "data_accepts"), supported, "{filters}");
    supported.extend(["photo.png", "README"].map(String::from));
    assert_eq!(list(&filters, "all_accepts"), supported, "{filters}");

    let closed = app.run("dialog-cancel", "dialog-closed")?;
    assert!(!flag(&closed, "dialog_open"), "{closed}");
    app.finish()
}
