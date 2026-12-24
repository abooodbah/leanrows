//! Sort, hidden columns, the Separator and Encoding menus and workbook
//! sheets on an X display, driven by `--tabs-test`: the GTK port of the
//! Windows `--sort-smoke` and its hidden-column run, on the same files.
//!
//! - Header clicks go through the grid's own header gestures, at the middle
//!   of the header, so the hit test picks the column.
//! - Menu entries run through the window's actions, after the More menu or
//!   the header menu was opened, so an entry the menu greys cannot run.
//! - The sorting permit is held through the shared coordinator, as a sort
//!   in another tab holds it, to sort a tab in the background and to cancel
//!   a sort that is waiting, without racing a four-row sort.
//! - What each cell holds comes from the fixtures written here.
//! - The sort scratch goes to a folder of the test's own (`XDG_CACHE_HOME`),
//!   which must hold no sort folder after the app exits, and the fixtures
//!   must be unchanged.
//!
//! These need an X display, a session bus and `xclip`, so they are ignored
//! in the ordinary test run. CI runs them under `xvfb-run` and
//! `dbus-run-session` in the X11 job.

#![cfg(target_os = "linux")]

mod display;

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The longest one command may take to answer.
const STEP_TIMEOUT: Duration = Duration::from_mins(1);

/// The longest a condition may take to hold after a command.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The Windows sort smoke's fixture: four rows, a word and a number. The
/// two large numbers differ only past 2^53.
const SORT_CSV: &str = "z,10\na,2\nm,9007199254740993\nb,9007199254740992\n";

/// The second tab of the sort smoke.
const SORT_TAB_LOG: &str = "other tab\n";

/// The hidden-column fixture: a name, a word only one row holds, the sort
/// smoke's numbers and a constant tag.
const COLUMNS_CSV: &str = "z,first,10,keep\na,second,2,keep\nm,third,9007199254740993,keep\nb,fourth,9007199254740992,keep\n";

/// The separator and encoding fixture, UTF-8: comma-separated, with a
/// semicolon inside the second field.
const CHOICES_CSV: &str = "café,a;b\nx,y;z\n";

/// A running `--tabs-test` window.
struct App {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl App {
    fn start(cache: &Path) -> Result<Self, String> {
        let mut child = display::command()
            .arg("--tabs-test")
            .env("XDG_CACHE_HOME", cache)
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

    /// Opens a file (or shows its tab) and waits until its tab settles.
    fn open(&mut self, path: &Path) -> Result<String, String> {
        self.run(&format!("open {}", path.display()), "open")?;
        self.run("wait", "wait")?;
        self.report()
    }

    fn report(&mut self) -> Result<String, String> {
        self.run("sort-report", "sort-report")
    }

    /// The first sort report for which `holds` is true, within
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

    /// Waits until the rows are sorted as `sort` says (the report's words:
    /// `Complete 0:Text:Ascending`, or `Complete source`) and the Row
    /// column shows the source rows `order` (zero-based), top to bottom.
    fn until_sorted(&mut self, sort: &str, order: &[u64]) -> Result<String, String> {
        let numbers: Vec<String> = order.iter().map(|row| (row + 1).to_string()).collect();
        self.until(&format!("the order {sort} {numbers:?}"), |line| {
            text(line, "sort") == sort && row_numbers(line) == numbers
        })
    }

    /// Opens the More menu, then runs its entry `entry`.
    fn more(&mut self, entry: &str) -> Result<String, String> {
        self.run("more-menu", "more-menu")?;
        self.run(&format!("menu {entry}"), "menu")
    }

    /// Opens the menu of header `native`, then runs its entry `entry`.
    fn header_menu(&mut self, native: usize, entry: &str) -> Result<String, String> {
        self.run(&format!("header-menu {native}"), "header-menu")?;
        self.run(&format!("menu {entry}"), "menu")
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

/// The JSON string at the start of `rest` (after its opening quote),
/// unescaped, and what follows it.
fn json_string(rest: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = rest.char_indices();
    while let Some((index, character)) = chars.next() {
        match character {
            '"' => return Some((out, &rest[index + 1..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{08}'),
                'f' => out.push('\u{0C}'),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next().map(|c| c.1)).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

/// The array of strings at the start of `rest` (after its `[`), and what
/// follows it.
fn json_strings(mut rest: &str) -> Option<(Vec<String>, &str)> {
    let mut items = Vec::new();
    loop {
        rest = rest.trim_start_matches([',', ' ']);
        if let Some(after) = rest.strip_prefix(']') {
            return Some((items, after));
        }
        let (item, after) = json_string(rest.strip_prefix('"')?)?;
        items.push(item);
        rest = after;
    }
}

/// The array of strings after `"key":`.
fn strings(line: &str, key: &str) -> Vec<String> {
    let marker = format!("\"{key}\":[");
    line.find(&marker)
        .and_then(|start| json_strings(&line[start + marker.len()..]))
        .map(|(items, _)| items)
        .unwrap_or_default()
}

/// The report's cells: one array of grid column texts per row.
fn cells(line: &str) -> Vec<Vec<String>> {
    let marker = "\"cells\":[";
    let Some(start) = line.find(marker) else {
        return Vec::new();
    };
    let mut rest = &line[start + marker.len()..];
    let mut rows = Vec::new();
    loop {
        rest = rest.trim_start_matches([',', ' ']);
        if rest.starts_with(']') {
            return rows;
        }
        let Some((row, after)) = rest.strip_prefix('[').and_then(json_strings) else {
            return rows;
        };
        rows.push(row);
        rest = after;
    }
}

/// The Row column, top to bottom.
fn row_numbers(line: &str) -> Vec<String> {
    cells(line)
        .into_iter()
        .filter_map(|row| row.into_iter().next())
        .collect()
}

/// The text of grid column `native` in display row `row`.
fn cell(line: &str, row: usize, native: usize) -> String {
    cells(line)
        .get(row)
        .and_then(|row| row.get(native))
        .cloned()
        .unwrap_or_default()
}

/// The entries of a menu report, each as its JSON object.
fn menu_items(line: &str) -> Vec<&str> {
    let Some(start) = line.find("\"items\":[") else {
        return Vec::new();
    };
    line[start + 9..]
        .split("},{")
        .map(|item| item.trim_start_matches('{').trim_end_matches("}]}"))
        .collect()
}

/// The menu entry whose words are `label`.
fn menu_item<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    menu_items(line)
        .into_iter()
        .find(|item| text(&format!("{{{item}}}"), "label") == label)
}

fn item_flag(item: &str, key: &str) -> Option<bool> {
    display::boolean(&format!("{{{item}}}"), key)
}

/// A folder of generated files and the app's cache, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, String> {
        let path =
            std::env::temp_dir().join(format!("leanrows-sort-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("cache")).map_err(|error| error.to_string())?;
        Ok(Self(path))
    }

    fn write(&self, name: &str, body: &[u8]) -> Result<PathBuf, String> {
        let path = self.0.join(name);
        std::fs::write(&path, body).map_err(|error| error.to_string())?;
        Ok(path)
    }

    fn cache(&self) -> PathBuf {
        self.0.join("cache")
    }

    /// Fails when the app left a sort folder in its cache, or a fixture
    /// changed.
    fn check_left_clean(&self, fixtures: &[(&Path, &[u8])]) -> Result<(), String> {
        let sort_cache = self.cache().join("leanrows").join("sort-cache");
        if let Ok(entries) = std::fs::read_dir(&sort_cache) {
            let left: Vec<String> = entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            if !left.is_empty() {
                return Err(format!(
                    "the sort left {left:?} in {}",
                    sort_cache.display()
                ));
            }
        }
        for (path, body) in fixtures {
            let now = std::fs::read(path).map_err(|error| error.to_string())?;
            if now != *body {
                return Err(format!("{} changed", path.display()));
            }
        }
        Ok(())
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

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn header_clicks_and_menu_entries_sort_and_go_to_row_finds_the_file_row() -> Result<(), String> {
    let scratch = Scratch::new("order")?;
    let sort = scratch.write("sort.csv", SORT_CSV.as_bytes())?;
    let other = scratch.write("sort.sort-tab.log", SORT_TAB_LOG.as_bytes())?;
    let mut app = App::start(&scratch.cache())?;
    let opened = app.open(&sort)?;
    assert_eq!(strings(&opened, "headers"), ["Row", "Column 1", "Column 2"]);
    assert_eq!(row_numbers(&opened), ["1", "2", "3", "4"]);

    // A click on the first data header sorts it as text, ascending; a
    // second click flips the direction. The header shows the direction, and
    // the new order shows from its first row.
    app.run("select 2", "select")?;
    let clicked = app.run("header-click 1", "header-click")?;
    assert_eq!(
        text(&clicked, "status"),
        "Preparing sort; use More > Cancel sort to stop."
    );
    let up = app.until_sorted("Complete 0:Text:Ascending", &[1, 3, 2, 0])?;
    assert_eq!(
        strings(&up, "headers"),
        ["Row", "Column 1 \u{25b2}", "Column 2"]
    );
    assert_eq!(count(&up, "active_row"), 0);
    app.run("header-click 1", "header-click")?;
    let down = app.until_sorted("Complete 0:Text:Descending", &[0, 2, 3, 1])?;
    assert_eq!(
        strings(&down, "headers"),
        ["Row", "Column 1 \u{25bc}", "Column 2"]
    );

    // The header menu of the second column offers the sort entries for it,
    // Hide column, and Show all columns greyed while nothing is hidden.
    let menu = app.run("header-menu 2", "header-menu")?;
    assert!(menu.contains("\"open\":true"), "{menu}");
    for label in [
        "Sort text ascending",
        "Sort numbers ascending",
        "Restore source order",
        "Cancel sort",
        "Hide column",
    ] {
        let item = menu_item(&menu, label).ok_or(format!("no {label} in {menu}"))?;
        assert_eq!(item_flag(item, "enabled"), Some(true), "{item}");
    }
    let show_all = menu_item(&menu, "Show all columns").ok_or("no Show all columns")?;
    assert_eq!(item_flag(show_all, "enabled"), Some(false), "{show_all}");
    // Numbers order the large values past 2^53 correctly.
    app.run("menu sort-numbers-ascending", "menu")?;
    let numbers = app.until_sorted("Complete 1:Numeric:Ascending", &[1, 0, 3, 2])?;
    assert_eq!(count(&numbers, "sort_column"), 2);

    // Go to row takes the row's number in the file and selects it where the
    // sort put it: file row 3 is display row 3. Row 5 is not in the file.
    let refused = app.run("goto 5", "goto")?;
    assert!(text(&refused, "goto_error").contains('4'), "{refused}");
    app.run("goto 3", "goto")?;
    app.until("Go to row 3 under the sort", |line| {
        count(line, "active_row") == 3
    })?;
    // The rows around it fill in as well.
    app.until("the rows above row 3", |line| cell(line, 0, 1) == "a")?;
    // Copy takes the selected row as the grid shows it.
    let copied = app.run("key <Control>c", "key")?;
    assert!(
        text(&copied, "status").starts_with("Copied 1 cached row(s)"),
        "{copied}"
    );
    assert_eq!(clipboard()?, "3\tm\t9007199254740993");

    // Find moves to a match where the sort put it.
    app.run("match-case on", "match-case")?;
    app.run("find-text z,10", "find-text")?;
    app.run("find-activate", "find-activate")?;
    app.until("Find moving to z,10", |line| count(line, "active_row") == 1)?;

    // Another tab, then back: the order stays. Then numbers descending and
    // source order from the More menu.
    let second = app.open(&other)?;
    assert_eq!(count(&second, "rows"), 1);
    app.open(&sort)?;
    app.until_sorted("Complete 1:Numeric:Ascending", &[1, 0, 3, 2])?;
    app.more("sort-numbers-descending")?;
    app.until_sorted("Complete 1:Numeric:Descending", &[2, 3, 0, 1])?;
    app.more("restore-order")?;
    let restored = app.until_sorted("Complete source", &[0, 1, 2, 3])?;
    assert_eq!(
        strings(&restored, "headers"),
        ["Row", "Column 1", "Column 2"]
    );
    app.finish()?;
    scratch.check_left_clean(&[
        (&sort, SORT_CSV.as_bytes()),
        (&other, SORT_TAB_LOG.as_bytes()),
    ])
}

/// The column widths of a report, Row first.
fn widths(line: &str) -> Vec<u32> {
    line.split_once("\"widths\":[")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| {
            list.split(',')
                .filter_map(|width| width.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn dragging_a_header_divider_sets_the_width_each_tab_keeps() -> Result<(), String> {
    let scratch = Scratch::new("widths")?;
    let first = scratch.write("first.csv", COLUMNS_CSV.as_bytes())?;
    // As many rows and columns as the first, so only the tab tells them apart.
    let second = scratch.write("second.csv", COLUMNS_CSV.as_bytes())?;
    let mut app = App::start(&scratch.cache())?;
    assert_eq!(widths(&app.open(&first)?), [64, 120, 120, 120, 120]);

    // The press on the divider resizes and does not sort.
    let wider = app.run("header-drag 2 45", "header-drag")?;
    assert_eq!(widths(&wider), [64, 120, 165, 120, 120]);
    assert_eq!(text(&wider, "asked"), "none");
    assert_eq!(text(&wider, "sort"), "none");
    // Dragged far left, the column stops at the narrowest width.
    let narrow = app.run("header-drag 3 -500", "header-drag")?;
    assert_eq!(widths(&narrow), [64, 120, 165, 24, 120]);

    // Hiding a column leaves the others their widths, and it comes back
    // with its own.
    let hidden = app.header_menu(1, "hide-header-column")?;
    assert_eq!(widths(&hidden), [64, 165, 24, 120]);
    app.more("show-all-columns")?;
    assert_eq!(widths(&app.report()?), [64, 120, 165, 24, 120]);

    // The other tab has its own widths; the first tab's come back with it.
    assert_eq!(widths(&app.open(&second)?), [64, 120, 120, 120, 120]);
    app.run("header-drag 1 30", "header-drag")?;
    assert_eq!(widths(&app.open(&first)?), [64, 120, 165, 24, 120]);
    assert_eq!(widths(&app.open(&second)?), [64, 150, 120, 120, 120]);

    // The widths follow the zoom and return.
    app.run("key <Control>plus", "key")?;
    assert_eq!(widths(&app.report()?), [70, 165, 132, 132, 132]);
    assert_eq!(widths(&app.open(&first)?), [70, 132, 182, 26, 132]);
    app.run("key <Control>0", "key")?;
    assert_eq!(widths(&app.report()?), [64, 120, 165, 24, 120]);

    // Reload opens the file again with the usual widths, as on Windows.
    app.run("key F5", "key")?;
    app.until("the reload", |line| {
        count(line, "rows") == 4 && widths(line) == [64, 120, 120, 120, 120]
    })?;
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn a_sort_finishes_in_a_background_tab_and_cancel_stops_a_waiting_sort() -> Result<(), String> {
    let scratch = Scratch::new("background")?;
    let sort = scratch.write("sort.csv", SORT_CSV.as_bytes())?;
    let other = scratch.write("sort.sort-tab.log", SORT_TAB_LOG.as_bytes())?;
    let mut app = App::start(&scratch.cache())?;
    app.open(&sort)?;
    app.run("select 3", "select")?;

    // While another sort holds the permit, the click's sort waits; the tab
    // goes to the background, and the sort finishes there once it may run.
    app.run("hold-sort", "hold-sort")?;
    app.run("header-click 1", "header-click")?;
    app.open(&other)?;
    app.run("release-sort", "release-sort")?;
    app.until("the background sort", |line| {
        strings(line, "tab_sorts").first().map(String::as_str) == Some("Complete 0:Text:Ascending")
    })?;
    // Back on its tab: the new order shows from its first row, so no row
    // stays selected for a file row that moved.
    let back = app.open(&sort)?;
    assert_eq!(row_numbers(&back), ["2", "4", "3", "1"], "{back}");
    assert_eq!(count(&back, "active_row"), 0, "{back}");
    app.more("restore-order")?;
    app.until_sorted("Complete source", &[0, 1, 2, 3])?;

    // Two clicks before the worker answers: the second flips the sort the
    // first asked for.
    app.run("hold-sort", "hold-sort")?;
    // The tab knows what it asked for the moment the header is clicked,
    // before the worker says it has the request.
    let first = app.run("header-click 1", "header-click")?;
    assert_eq!(text(&first, "asked"), "0:Text:Ascending", "{first}");
    let second = app.run("header-click 1", "header-click")?;
    assert_eq!(text(&second, "asked"), "0:Text:Descending", "{second}");
    app.run("release-sort", "release-sort")?;
    app.until_sorted("Complete 0:Text:Descending", &[0, 2, 3, 1])?;
    app.more("restore-order")?;
    app.until_sorted("Complete source", &[0, 1, 2, 3])?;

    // Cancel stops a sort that waits for the permit; the order stays.
    app.run("hold-sort", "hold-sort")?;
    app.run("header-click 1", "header-click")?;
    app.more("cancel-sort")?;
    let cancelled = app.until("the cancel", |line| {
        text(line, "sort").starts_with("Cancelled")
    })?;
    assert_eq!(row_numbers(&cancelled), ["1", "2", "3", "4"]);
    assert_eq!(
        text(&cancelled, "status"),
        "Sort cancelled | previous order retained"
    );
    app.run("release-sort", "release-sort")?;

    // A More menu sort entry sorts the column whose header was clicked
    // last, and the Row header restores source order.
    app.run("header-click 2", "header-click")?;
    app.until_sorted("Complete 1:Text:Ascending", &[0, 1, 3, 2])?;
    app.more("sort-numbers-descending")?;
    app.until_sorted("Complete 1:Numeric:Descending", &[2, 3, 0, 1])?;
    app.run("header-click 0", "header-click")?;
    app.until_sorted("Complete source", &[0, 1, 2, 3])?;
    app.finish()?;
    scratch.check_left_clean(&[
        (&sort, SORT_CSV.as_bytes()),
        (&other, SORT_TAB_LOG.as_bytes()),
    ])
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn hidden_columns_keep_their_data_sort_find_and_tab_and_reload_shows_them() -> Result<(), String> {
    let scratch = Scratch::new("columns")?;
    let sort = scratch.write("sort.csv", SORT_CSV.as_bytes())?;
    let columns = scratch.write("sort.columns.csv", COLUMNS_CSV.as_bytes())?;
    let mut app = App::start(&scratch.cache())?;
    let opened = app.open(&columns)?;
    let all = ["Row", "Column 1", "Column 2", "Column 3", "Column 4"];
    assert_eq!(strings(&opened, "headers"), all);

    // A middle column: the columns after it move left with their data.
    let hidden = app.header_menu(2, "hide-header-column")?;
    assert_eq!(
        strings(&hidden, "headers"),
        ["Row", "Column 1", "Column 3", "Column 4"]
    );
    assert_eq!(
        cells(&hidden).first().cloned().unwrap_or_default(),
        ["1", "z", "10", "keep"]
    );
    assert_eq!(
        text(&hidden, "status"),
        "Hid Column 2 from the view. The file is unchanged."
    );
    assert!(hidden.contains("\"hidden\":[2]"), "{hidden}");

    // A click on the second data header sorts file column 3, not column 2:
    // the text order of 10, 2, ...993, ...992 is rows 1, 2, 4, 3.
    app.run("header-click 2", "header-click")?;
    let sorted = app.until_sorted("Complete 2:Text:Ascending", &[0, 1, 3, 2])?;
    // The rows fetched for the new order leave the hidden column out.
    assert!(sorted.contains("\"skipped\":[2]"), "{sorted}");
    assert_eq!(cell(&sorted, 1, 2), "2");
    assert_eq!(
        strings(&sorted, "headers"),
        ["Row", "Column 1", "Column 3 \u{25b2}", "Column 4"]
    );

    // Hiding the sorted column keeps the order, and says so.
    let hid_sorted = app.more("hide-column 3")?;
    assert_eq!(
        strings(&hid_sorted, "headers"),
        ["Row", "Column 1", "Column 4"]
    );
    assert!(
        text(&hid_sorted, "status").ends_with("Rows stay sorted by it."),
        "{hid_sorted}"
    );
    assert_eq!(row_numbers(&hid_sorted), ["1", "2", "4", "3"]);
    assert_eq!(text(&hid_sorted, "sort"), "Complete 2:Text:Ascending");
    // Copy leaves the hidden columns out.
    app.run("select 0", "select")?;
    app.run("key <Control>c", "key")?;
    assert_eq!(clipboard()?, "1\tz\tkeep");

    // The last shown column stays.
    app.more("hide-column 1")?;
    let last = app.report()?;
    assert_eq!(strings(&last, "headers"), ["Row", "Column 4"]);
    let menu = app.run("header-menu 1", "header-menu")?;
    let hide = menu_item(&menu, "Hide column").ok_or("no Hide column")?;
    assert_eq!(item_flag(hide, "enabled"), Some(false), "{hide}");
    let more = app.run("more-menu", "more-menu")?;
    assert!(menu_item(&more, "Hide column/Column 4").is_some(), "{more}");
    assert_eq!(
        menu_item(&more, "Hide column/Column 4").and_then(|item| item_flag(item, "enabled")),
        Some(false)
    );

    // Each tab keeps its own hidden columns.
    let other = app.open(&sort)?;
    assert_eq!(strings(&other, "headers"), ["Row", "Column 1", "Column 2"]);
    let back = app.open(&columns)?;
    assert_eq!(strings(&back, "headers"), ["Row", "Column 4"]);

    // Find still searches hidden columns: "second" is only in column 2.
    app.run("find-text second", "find-text")?;
    app.run("find-activate", "find-activate")?;
    let found = app.until("Find in a hidden column", |line| {
        count(line, "active_row") == 1
    })?;
    assert!(found.contains("hidden columns are searched too"), "{found}");

    // Show all columns brings every column back, and its cells.
    let showing = app.more("show-all-columns")?;
    assert_eq!(text(&showing, "status"), "Showing all 4 columns.");
    assert_eq!(
        strings(&showing, "headers"),
        all.map(|title| {
            if title == "Column 3" {
                "Column 3 \u{25b2}"
            } else {
                title
            }
        })
    );
    let fetched = app.until("the cells shown again", |line| {
        cell(line, 1, 2) == "second" && !line.contains("Loading")
    })?;
    assert_eq!(cell(&fetched, 1, 3), "2");

    // Reload shows every column and source order again.
    app.header_menu(2, "hide-header-column")?;
    // The sort goes the moment Reload is chosen, before the worker answers.
    let reloading = app.more("reload")?;
    assert_eq!(text(&reloading, "sort"), "none", "{reloading}");
    assert!(reloading.contains("\"hidden\":[]"), "{reloading}");
    let reloaded = app.until("the reloaded file", |line| {
        count(line, "rows") == 4 && cell(line, 0, 2) == "first"
    })?;
    assert_eq!(strings(&reloaded, "headers"), all);
    assert_eq!(text(&reloaded, "sort"), "none");
    app.finish()?;
    scratch.check_left_clean(&[
        (&sort, SORT_CSV.as_bytes()),
        (&columns, COLUMNS_CSV.as_bytes()),
    ])
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn separator_encoding_and_sheet_entries_open_the_file_again_with_the_choice() -> Result<(), String>
{
    let scratch = Scratch::new("choices")?;
    let choices = scratch.write("choices.csv", CHOICES_CSV.as_bytes())?;
    let mut app = App::start(&scratch.cache())?;
    let opened = app.open(&choices)?;
    assert_eq!(
        cells(&opened).first().cloned().unwrap_or_default(),
        ["1", "café", "a;b"]
    );
    let menu = app.run("more-menu", "more-menu")?;
    let comma = menu_item(&menu, "Separator/Comma (,)").ok_or("no Comma entry")?;
    assert_eq!(item_flag(comma, "checked"), Some(true), "{comma}");
    assert_eq!(item_flag(comma, "enabled"), Some(true), "{comma}");
    let utf8 = menu_item(&menu, "Encoding/UTF-8").ok_or("no UTF-8 entry")?;
    assert_eq!(item_flag(utf8, "checked"), Some(true), "{utf8}");
    let next_sheet = menu_item(&menu, "Next sheet").ok_or("no Next sheet")?;
    assert_eq!(
        item_flag(next_sheet, "enabled"),
        Some(false),
        "{next_sheet}"
    );

    // A hidden column, then a separator: the file opens again with it,
    // every column shown.
    app.more("hide-column 1")?;
    app.more("separator semicolon")?;
    let semicolon = app.until("the semicolon", |line| {
        text(line, "separator") == "semicolon"
    })?;
    assert_eq!(
        strings(&semicolon, "headers"),
        ["Row", "Column 1", "Column 2"]
    );
    let semicolon = app.until("the semicolon rows", |line| cell(line, 0, 1) == "café,a")?;
    assert_eq!(cell(&semicolon, 0, 2), "b");
    assert!(
        text(&semicolon, "status").starts_with("Separator: semicolon (chosen) | "),
        "{semicolon}"
    );
    // Reload keeps the chosen separator.
    app.run("key F5", "key")?;
    app.until("the reloaded semicolon rows", |line| {
        count(line, "rows") == 2 && cell(line, 0, 1) == "café,a"
    })?;

    // An encoding keeps the chosen separator.
    app.more("encoding windows-1252")?;
    let western = app.until("the Windows-1252 rows", |line| {
        cell(line, 0, 1) == "cafÃ©,a"
    })?;
    assert!(
        text(&western, "status")
            .starts_with("Separator: semicolon (chosen) | Encoding: Windows-1252 (chosen) | "),
        "{western}"
    );
    let menu = app.run("more-menu", "more-menu")?;
    let chosen = menu_item(&menu, "Encoding/Windows-1252 (Western European)").ok_or("no entry")?;
    assert_eq!(item_flag(chosen, "checked"), Some(true), "{chosen}");
    app.run("menu encoding utf-8", "menu")?;
    app.until("the UTF-8 rows", |line| cell(line, 0, 1) == "café,a")?;

    // A workbook: Next and Previous sheet open its shown sheets in turn,
    // wrapping, with the sheet's column letters.
    let book = display::committed_fixture("xlsx/openpyxl-features.xlsx");
    let types = app.open(&book)?;
    assert!(
        text(&types, "status").starts_with("Sheet 1 of 3: Types | "),
        "{types}"
    );
    assert_eq!(
        strings(&types, "headers").get(1).map(String::as_str),
        Some("A")
    );
    let menu = app.run("more-menu", "more-menu")?;
    let separator = menu_item(&menu, "Separator/Comma (,)").ok_or("no Comma entry")?;
    assert_eq!(item_flag(separator, "enabled"), Some(false), "{separator}");
    app.run("menu previous-sheet", "menu")?;
    let last = app.until("the last sheet", |line| count(line, "sheet") == 2)?;
    let last = if cell(&last, 0, 1).is_empty() {
        app.until("the last sheet's rows", |line| !cell(line, 0, 1).is_empty())?
    } else {
        last
    };
    assert_eq!(cell(&last, 0, 1), "second visible sheet");
    assert!(
        text(&last, "status").starts_with("Sheet 3 of 3: Second visible | "),
        "{last}"
    );
    app.more("next-sheet")?;
    app.until("the first sheet again", |line| {
        count(line, "sheet") == 0 && cell(line, 0, 1) == "kind"
    })?;
    // A workbook column is hidden under its letter.
    let hid = app.more("hide-column 1")?;
    assert_eq!(
        text(&hid, "status"),
        "Hid A from the view. The file is unchanged."
    );
    app.finish()?;
    scratch.check_left_clean(&[(&choices, CHOICES_CSV.as_bytes())])
}

/// Runs xdotool, which types on the X display as a keyboard would.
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
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Alt+Page Down and Alt+Page Up, typed on the display, open the next and
/// previous shown sheet of a workbook while the rows have the keyboard, as
/// the More menu's entries do. In the Find box they are the box's keys and
/// open nothing; on a file with one sheet they do nothing, and the rows do
/// not take them as Page Down and Page Up.
#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn alt_page_down_and_up_switch_sheets_from_the_rows_only() -> Result<(), String> {
    let scratch = Scratch::new("sheet-keys")?;
    let choices = scratch.write("choices.csv", CHOICES_CSV.as_bytes())?;
    let book = display::committed_fixture("xlsx/openpyxl-features.xlsx");
    let mut app = App::start(&scratch.cache())?;
    let first = app.open(&book)?;
    assert!(
        text(&first, "status").starts_with("Sheet 1 of 3: Types | "),
        "{first}"
    );
    let menu = app.run("more-menu", "more-menu")?;
    for (label, keys) in [
        ("Next sheet", "<Alt>Page_Down"),
        ("Previous sheet", "<Alt>Page_Up"),
    ] {
        let item = menu_item(&menu, label).ok_or(format!("no {label}"))?;
        assert_eq!(
            display::string(&format!("{{{item}}}"), "accel"),
            Some(keys),
            "{item}"
        );
    }
    let window = xdotool(&["search", "--sync", "--name", " - LeanRows"])?;
    let window = window.lines().next().unwrap_or_default().to_owned();
    xdotool(&["windowfocus", "--sync", &window])?;
    let press = |keys: &str| xdotool(&["key", "--clearmodifiers", keys]);
    // Esc closes the menu; Ctrl+F and Esc give the rows the keyboard.
    press("Escape")?;
    press("ctrl+f")?;
    app.until("Ctrl+F", |line| text(line, "focus") == "find")?;
    press("Escape")?;
    app.until("the rows have the keyboard", |line| {
        text(line, "focus") == "grid"
    })?;

    // From the rows: the next sheet, then back.
    press("alt+Page_Down")?;
    let second = app.until("the second sheet", |line| count(line, "sheet") == 1)?;
    assert!(
        text(&second, "status").starts_with("Sheet 2 of 3: "),
        "{second}"
    );
    press("alt+Page_Up")?;
    let back = app.until("the first sheet again", |line| {
        count(line, "sheet") == 0 && cell(line, 0, 1) == "kind"
    })?;
    let row = count(&back, "active_row");

    // In the Find box the keys open nothing.
    press("ctrl+f")?;
    app.until("Ctrl+F", |line| text(line, "focus") == "find")?;
    press("alt+Page_Down")?;
    press("alt+Page_Up")?;
    press("alt+Page_Down")?;
    app.run("wait", "wait")?;
    let kept = app.report()?;
    assert_eq!(count(&kept, "sheet"), 0, "{kept}");
    assert_eq!(text(&kept, "focus"), "find", "{kept}");
    assert_eq!(count(&kept, "rows"), count(&back, "rows"), "{kept}");
    assert_eq!(cell(&kept, 0, 1), "kind", "{kept}");
    press("Escape")?;
    app.until("Esc", |line| text(line, "focus") == "grid")?;
    assert_eq!(count(&app.report()?, "active_row"), row);

    // A file with one sheet: nothing opens and the rows do not move.
    let single = app.open(&choices)?;
    assert_eq!(count(&single, "sheet"), u64::MAX, "{single}");
    app.until("the rows have the keyboard", |line| {
        text(line, "focus") == "grid"
    })?;
    let before = app.report()?;
    press("alt+Page_Down")?;
    press("alt+Page_Up")?;
    press("alt+Page_Down")?;
    app.run("wait", "wait")?;
    let after = app.report()?;
    for key in ["status", "focus"] {
        assert_eq!(text(&after, key), text(&before, key), "{key}: {after}");
    }
    for key in ["rows", "active_row", "sheet"] {
        assert_eq!(count(&after, key), count(&before, key), "{key}: {after}");
    }
    app.finish()?;
    scratch.check_left_clean(&[(&choices, CHOICES_CSV.as_bytes())])
}
