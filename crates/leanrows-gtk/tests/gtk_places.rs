//! Remembered places in the window on an X display, driven by `--tabs-test`:
//! a file opens where the reader stopped, without its top being drawn first,
//! and the settings panel forgets every place. The rules themselves are the
//! shared crate's, tested in `leanrows-shell` (`places.rs`, `reopening.rs`).
//!
//! These need an X display and a session bus, so they are ignored in the
//! ordinary test run. CI runs them under `xvfb-run` and `dbus-run-session`.

#![cfg(target_os = "linux")]

mod display;

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use leanrows_shell::localization::english;
use leanrows_shell::places::TEST_FOLDER_VARIABLE;

/// The longest one command may take to answer.
const STEP_TIMEOUT: Duration = Duration::from_mins(1);

/// A folder with generated files and the store of places.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, String> {
        let path =
            std::env::temp_dir().join(format!("leanrows-places-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
        Ok(Self(path))
    }

    fn csv(&self, name: &str, rows: u64) -> Result<PathBuf, String> {
        let mut body = String::new();
        for row in 0..rows {
            for column in 0..30 {
                let _ = write!(
                    body,
                    "{}r{row}c{column}",
                    if column == 0 { "" } else { "," }
                );
            }
            body.push('\n');
        }
        let path = self.0.join(name);
        std::fs::write(&path, body).map_err(|error| error.to_string())?;
        Ok(path)
    }

    fn store(&self) -> PathBuf {
        self.0.join("places.txt")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A running `--tabs-test` window that keeps its places in a scratch folder.
struct App {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl App {
    fn start(scratch: &Scratch) -> Result<Self, String> {
        let mut child = display::command()
            .arg("--tabs-test")
            .env(TEST_FOLDER_VARIABLE, &scratch.0)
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

    fn reply(&mut self, reply: &str) -> Result<String, String> {
        let wanted = format!("\"reply\":\"{reply}\"");
        loop {
            let line = self
                .lines
                .recv_timeout(STEP_TIMEOUT)
                .map_err(|_| format!("no {reply} report from the app"))?;
            if line.starts_with('{') && line.contains(&wanted) {
                println!("app: {line}");
                return Ok(line);
            }
        }
    }

    fn run(&mut self, command: &str) -> Result<String, String> {
        writeln!(self.stdin, "{command}").map_err(|error| error.to_string())?;
        self.stdin.flush().map_err(|error| error.to_string())?;
        self.reply(command.split(' ').next().unwrap_or(command))
    }

    /// Opens a file and reports its place once it is complete and drawn.
    fn open(&mut self, path: &Path) -> Result<String, String> {
        self.run(&format!("open {}", path.display()))?;
        self.run("place")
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

fn place(report: &str) -> (u64, u64) {
    let number = |key| display::number(report, key).unwrap_or(u64::MAX);
    (number("row"), number("column"))
}

#[test]
#[ignore = "needs an X display and a session bus"]
fn a_file_opens_where_the_reader_stopped_and_never_draws_its_top() -> Result<(), String> {
    let scratch = Scratch::new("reopen")?;
    let long = scratch.csv("long.csv", 60_000)?;
    let short = scratch.csv("short.csv", 3_000)?;

    let mut app = App::start(&scratch)?;
    assert_eq!(place(&app.open(&long)?), (0, 0));
    let moved = app.run("scroll-to 50000 12")?;
    assert_eq!(place(&moved), (50_000, 12));
    // Switching tabs does not move the first file's place.
    app.open(&short)?;
    app.run("scroll-to 1500 3")?;
    // The app closes at once; both places are saved on the way out.
    app.finish()?;

    let mut app = App::start(&scratch)?;
    app.run("place")?;
    let reopened = app.open(&long)?;
    assert_eq!(place(&reopened), (50_000, 12));
    assert_eq!(display::number(&reopened, "active_row"), Some(50_000));
    assert!(
        reopened.contains("\"drawn_tops\":[50000]"),
        "the top or another place was drawn first: {reopened}"
    );
    let reopened = app.open(&short)?;
    assert_eq!(place(&reopened), (1_500, 3));
    // Reload starts at the top, as before.
    app.run("key F5")?;
    assert_eq!(place(&app.run("place")?), (0, 0));
    app.finish()?;

    let mut app = App::start(&scratch)?;
    assert_eq!(place(&app.open(&short)?), (0, 0));
    app.finish()
}

#[test]
#[ignore = "needs an X display and a session bus"]
fn a_killed_app_keeps_the_place_and_the_settings_panel_forgets_it() -> Result<(), String> {
    let scratch = Scratch::new("forget")?;
    let long = scratch.csv("long.csv", 60_000)?;

    let mut app = App::start(&scratch)?;
    app.open(&long)?;
    app.run("scroll-to 40000 0")?;
    std::thread::sleep(Duration::from_secs(2));
    app.child.kill().map_err(|error| error.to_string())?;
    let _ = app.child.wait();

    let mut app = App::start(&scratch)?;
    assert_eq!(place(&app.open(&long)?), (40_000, 0));
    let forgotten = app.run("forget-places")?;
    assert_eq!(
        display::string(&forgotten, "status"),
        Some(english().status_places_forgotten)
    );
    assert!(!scratch.store().exists());
    // The file stays where it is, and closing does not save it again.
    assert_eq!(place(&forgotten), (40_000, 0));
    app.finish()?;
    assert!(!scratch.store().exists());

    let mut app = App::start(&scratch)?;
    assert_eq!(place(&app.open(&long)?), (0, 0));
    app.finish()
}

/// Asks for the place until `done`, as the file is looked at now and then.
fn place_when(app: &mut App, done: impl Fn((u64, u64)) -> bool) -> Result<u64, String> {
    let until = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let now = place(&app.run("place")?);
        if done(now) {
            return Ok(now.0);
        }
        if std::time::Instant::now() > until {
            return Err(format!("the rows stayed at {now:?}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "needs an X display and a session bus"]
fn a_reader_at_the_end_follows_added_rows_and_another_one_stays() -> Result<(), String> {
    let scratch = Scratch::new("follow")?;
    let path = scratch.csv("live.csv", 5_000)?;
    let add = |rows: u32| {
        let text = (0..rows).fold(String::new(), |text, row| text + &format!("new {row}\n"));
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(|error| error.to_string())
    };
    let mut app = App::start(&scratch)?;
    app.open(&path)?;
    app.run("scroll-to 4999 0")?;
    let end = place_when(&mut app, |(row, _)| row > 4_900)?;
    add(300)?;
    assert_eq!(
        place_when(&mut app, |(row, _)| row >= end + 300)?,
        end + 300
    );

    app.run("scroll-to 1000 0")?;
    add(300)?;
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(place(&app.run("place")?).0, 1_000);
    app.run("scroll-to 9999 0")?;
    assert_eq!(
        place_when(&mut app, |(row, _)| row >= end + 600)?,
        end + 600
    );
    app.finish()
}
