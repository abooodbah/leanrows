//! The optional update check on an X display: the GTK port of
//! `tests/qa/Test-LeanRowsUpdateCheck.ps1`, against a fake GitHub on
//! 127.0.0.1 inside this test, with the clock injected and every launch's
//! update values in a test store (`--update-check-store`). No launch
//! contacts GitHub: every launch here has test hooks, and a launch with
//! test hooks checks only against a 127.0.0.1 address.
//!
//! - Before it says no request was made, each check waits for the window to
//!   report that it decided (`decided`), so a late request cannot pass.
//! - The release page button is clicked in test mode, where the window
//!   reports the address it would open instead of starting a browser.
//!
//! These need an X display and a session bus, so they are ignored in the
//! ordinary test run. CI runs them under `xvfb-run` and `dbus-run-session`.

#![cfg(target_os = "linux")]

mod display;

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use leanrows_shell::localization::{Language, english, strings_for};

/// The longest one command may take to answer.
const STEP_TIMEOUT: Duration = Duration::from_mins(1);

/// The longest a condition may take to hold.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The injected clock of the first launch, and a day.
const START: i64 = 1_764_547_200;
const DAY: i64 = 86_400;

/// A small file to open.
const SMALL_CSV: &str = "name,count\nalpha,1\nbeta,2\n";

/// One request the fake server received: its request line and headers.
#[derive(Clone, Debug)]
struct Request {
    line: String,
    headers: Vec<(String, String)>,
}

/// How the fake server answers.
#[derive(Clone)]
enum Answer {
    /// These bytes, then the connection closes.
    Bytes(Vec<u8>),
    /// A 200 header with no length, then one byte a second until the
    /// window gives up.
    Drip,
    /// A 200 header with no length, then 2 MiB at once, and then the
    /// connection stays open for a minute.
    Flood,
}

/// A fake GitHub on 127.0.0.1 that records every request.
struct FakeGitHub {
    port: u16,
    requests: Arc<Mutex<Vec<Request>>>,
    answer: Arc<Mutex<Answer>>,
}

impl FakeGitHub {
    fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let answer = Arc::new(Mutex::new(Answer::Bytes(Vec::new())));
        let (seen, answers) = (Arc::clone(&requests), Arc::clone(&answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (seen, answers) = (Arc::clone(&seen), Arc::clone(&answers));
                std::thread::spawn(move || serve(stream, &seen, &answers));
            }
        });
        Ok(Self {
            port,
            requests,
            answer,
        })
    }

    fn url_flag(&self) -> String {
        format!("--update-check-url=http://127.0.0.1:{}/latest", self.port)
    }

    fn count(&self) -> usize {
        self.requests.lock().map_or(0, |requests| requests.len())
    }

    fn request(&self, index: usize) -> Option<Request> {
        self.requests
            .lock()
            .ok()
            .and_then(|requests| requests.get(index).cloned())
    }

    fn answer_with(&self, answer: Answer) {
        if let Ok(mut slot) = self.answer.lock() {
            *slot = answer;
        }
    }
}

fn serve(mut stream: TcpStream, seen: &Mutex<Vec<Request>>, answers: &Mutex<Answer>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() {
            return;
        }
        let header = header.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    if let Ok(mut requests) = seen.lock() {
        requests.push(Request {
            line: line.trim_end_matches(['\r', '\n']).to_owned(),
            headers,
        });
    }
    let answer = answers
        .lock()
        .map_or(Answer::Bytes(Vec::new()), |answer| answer.clone());
    match answer {
        Answer::Bytes(bytes) => {
            let _ = stream.write_all(&bytes);
        }
        Answer::Drip => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{");
            for _ in 0..90 {
                std::thread::sleep(Duration::from_secs(1));
                if stream.write_all(b" ").is_err() {
                    break;
                }
            }
        }
        Answer::Flood => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n");
            let _ = stream.write_all(&vec![b' '; 2 * 1024 * 1024]);
            std::thread::sleep(Duration::from_mins(1));
        }
    }
}

/// A 200 answer with `body` and its length.
fn ok(body: &str) -> Answer {
    status_answer("200 OK", body, "")
}

fn status_answer(status: &str, body: &str, extra: &str) -> Answer {
    Answer::Bytes(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes(),
    )
}

/// The same body sent in chunks of seven bytes.
fn chunked(body: &str) -> Answer {
    let mut bytes = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
    for chunk in body.as_bytes().chunks(7) {
        bytes.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        bytes.extend_from_slice(chunk);
        bytes.extend_from_slice(b"\r\n");
    }
    bytes.extend_from_slice(b"0\r\n\r\n");
    Answer::Bytes(bytes)
}

/// The version of this build, and one minor version newer.
fn versions() -> (String, String) {
    let current = env!("CARGO_PKG_VERSION");
    let mut parts = current.split('.');
    let major = parts.next().unwrap_or("0");
    let minor: u32 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    (current.to_owned(), format!("{major}.{}.0", minor + 1))
}

/// A release answer naming `tag`, with addresses the window must never
/// open.
fn release(tag: &str) -> String {
    format!(
        "{{\"url\":\"https://evil.invalid/\",\"html_url\":\"https://evil.invalid/x\",\"tag_name\":\"v{tag}\",\"draft\":false,\"prerelease\":false,\"assets\":[]}}"
    )
}

/// A running `--tabs-test` window with update hooks.
struct App {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl App {
    fn start(
        config: &Path,
        hooks: &[String],
        environment: &[(&str, &str)],
    ) -> Result<Self, String> {
        let mut command = display::command();
        command
            .arg("--tabs-test")
            .args(hooks)
            .env("XDG_CONFIG_HOME", config)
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

    fn run(&mut self, command: &str, reply: &str) -> Result<String, String> {
        writeln!(self.stdin, "{command}")
            .map_err(|error| format!("cannot send {command}: {error}"))?;
        self.stdin
            .flush()
            .map_err(|error| format!("cannot send {command}: {error}"))?;
        self.reply(reply)
    }

    /// The update report.
    fn update(&mut self) -> Result<String, String> {
        self.run("update", "update")
    }

    /// The update report once `holds` is true of it.
    fn until(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Result<String, String> {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        loop {
            let report = self.update()?;
            if holds(&report) {
                return Ok(report);
            }
            if Instant::now() >= deadline {
                return Err(format!("{what} did not happen: {report}"));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// The report once the window decided whether to check, and finished
    /// the check if it started one.
    fn settled(&mut self) -> Result<String, String> {
        self.until("the update decision", |report| {
            flag(report, "decided") && (!flag(report, "started") || flag(report, "finished"))
        })
    }

    /// The process's mapped files.
    fn maps(&self) -> String {
        std::fs::read_to_string(format!("/proc/{}/maps", self.child.id())).unwrap_or_default()
    }

    fn finish(mut self) -> Result<(), String> {
        drop(self.stdin);
        let deadline = Instant::now() + STEP_TIMEOUT;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("the app exited with {status}")),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = self.child.kill();
                    return Err(String::from("the app did not exit"));
                }
            }
        }
    }
}

fn flag(line: &str, key: &str) -> bool {
    display::boolean(line, key) == Some(true)
}

fn text<'a>(line: &'a str, key: &str) -> &'a str {
    display::string(line, key).unwrap_or("")
}

/// A test's own folders: the configuration folder the launches share, and
/// a small file.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Result<Self, String> {
        let root =
            std::env::temp_dir().join(format!("leanrows-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("config/leanrows")).map_err(|error| error.to_string())?;
        std::fs::write(root.join("rows.csv"), SMALL_CSV).map_err(|error| error.to_string())?;
        Ok(Self { root })
    }

    fn config(&self) -> PathBuf {
        self.root.join("config")
    }

    fn csv(&self) -> PathBuf {
        self.root.join("rows.csv")
    }

    /// The test store `name` under the configuration folder.
    fn store(&self, name: &str) -> PathBuf {
        self.config()
            .join("leanrows-tests")
            .join(format!("{name}.ini"))
    }

    fn set_store(&self, name: &str, contents: &str) -> Result<(), String> {
        let path = self.store(name);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        std::fs::write(path, contents).map_err(|error| error.to_string())
    }

    fn read_store(&self, name: &str) -> String {
        std::fs::read_to_string(self.store(name)).unwrap_or_default()
    }

    /// The reader's own settings file.
    fn user_settings(&self) -> PathBuf {
        self.config().join("leanrows/settings.ini")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The value of `key` in the `[Updates]` group of `text`.
fn updates_value(text: &str, key: &str) -> Option<String> {
    let mut in_updates = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(group) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            in_updates = group == "Updates";
        } else if in_updates
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

fn hooks(server: &FakeGitHub, now: i64, store: &str) -> Vec<String> {
    vec![
        server.url_flag(),
        format!("--update-check-now={now}"),
        format!("--update-check-store={store}"),
    ]
}

/// The user's own settings, with the check on, which no test launch may
/// read or change.
const USER_SETTINGS: &str =
    "[Reader]\nTheme=dusk\n\n[Updates]\nCheck=true\nLastCheck=12\nDismissed=0.0.1\n";

/// Phase 2 of the daily test: the check on, one request after the first
/// screen with the fixed headers only, the time saved, and the notice with
/// the release page button. A proxy in the environment is not used for the
/// test address.
fn assert_one_check_with_the_fixed_headers(
    scratch: &Scratch,
    server: &FakeGitHub,
    store: &str,
    newer: &str,
) -> Result<(), String> {
    scratch.set_store(store, "[Updates]\nCheck=true\n")?;
    let mut app = App::start(
        &scratch.config(),
        &hooks(server, START, store),
        &[
            ("http_proxy", "http://127.0.0.1:9/"),
            ("https_proxy", "http://127.0.0.1:9/"),
            ("all_proxy", "http://127.0.0.1:9/"),
            ("no_proxy", ""),
        ],
    )?;
    let report = app.settled()?;
    assert!(
        flag(&report, "started") && flag(&report, "answered"),
        "{report}"
    );
    assert_eq!(text(&report, "notice"), newer, "{report}");
    assert!(flag(&report, "notice_visible"), "{report}");
    assert!(
        flag(&report, "open_visible") && flag(&report, "dismiss_visible"),
        "{report}"
    );
    assert_eq!(server.count(), 1, "with the check on one request arrives");
    let request = server.request(0).ok_or("no request")?;
    assert_eq!(request.line, "GET /latest HTTP/1.1");
    let mut names: Vec<&str> = request
        .headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["accept", "connection", "host", "user-agent"],
        "{request:?}"
    );
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value.as_str())
            .to_owned()
    };
    assert_eq!(header("user-agent"), "LeanRows-update-check");
    assert_eq!(header("accept"), "application/vnd.github+json");
    assert_eq!(header("host"), format!("127.0.0.1:{}", server.port));
    assert_eq!(header("connection"), "close");
    assert_eq!(
        updates_value(&scratch.read_store(store), "LastCheck"),
        Some(START.to_string()),
        "the check time is saved in the test store"
    );
    // The notice's words come from the shared strings.
    assert_eq!(
        text(&report, "notice_text"),
        english().update_available.replace("{version}", newer)
    );
    let opened = app.run("update-click open", "update-click")?;
    assert_eq!(
        text(&opened, "opened"),
        format!("https://github.com/abooodbah/leanrows/releases/tag/v{newer}"),
        "the button opens only the page built from the version"
    );
    let dismissed = app.run("update-click dismiss", "update-click")?;
    assert!(!flag(&dismissed, "notice_visible"), "{dismissed}");
    assert_eq!(text(&dismissed, "notice"), "", "{dismissed}");
    assert_eq!(
        updates_value(&scratch.read_store(store), "Dismissed"),
        Some(newer.to_owned()),
        "the dismissed version is saved"
    );
    app.finish()?;
    assert_eq!(server.count(), 1, "one launch makes one request");

    Ok(())
}

/// A smoke test never checks, and a hook the shell cannot read stops the
/// launch before any window.
fn assert_smoke_and_mistyped_hooks_make_none(
    scratch: &Scratch,
    server: &FakeGitHub,
    store: &str,
) -> Result<(), String> {
    let output = display::command()
        .env("XDG_CONFIG_HOME", scratch.config())
        .arg("--document-smoke-test")
        .args(hooks(server, START + 9 * DAY, store))
        .arg(scratch.csv())
        .output()
        .map_err(|error| error.to_string())?;
    assert!(output.status.success(), "{output:?}");
    for mistyped in [
        "--update-check-url=https://api.github.com/repos/abooodbah/leanrows/releases/latest",
        "--update-check-now=soon",
        "--update-check-store=../settings",
        "--update-check-later",
    ] {
        let output = display::command()
            .env("XDG_CONFIG_HOME", scratch.config())
            .arg(mistyped)
            .output()
            .map_err(|error| error.to_string())?;
        assert_eq!(output.status.code(), Some(2), "{mistyped}: {output:?}");
    }
    assert_eq!(server.count(), 2, "no other launch made a request");

    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_check_asks_once_a_day_only_when_on_and_shows_a_newer_release() -> Result<(), String> {
    let (_, newer) = versions();
    let scratch = Scratch::new("daily")?;
    std::fs::write(scratch.user_settings(), USER_SETTINGS).map_err(|error| error.to_string())?;
    let server = FakeGitHub::start()?;
    server.answer_with(ok(&release(&newer)));
    let store = "qa-daily";

    // 1. Off: an empty store. The window decides, makes no request and
    //    saves no time, and loads no TLS or proxy module.
    scratch.set_store(store, "")?;
    let mut app = App::start(&scratch.config(), &hooks(&server, START, store), &[])?;
    let report = app.settled()?;
    assert!(!flag(&report, "started"), "{report}");
    assert!(!flag(&report, "enabled"), "{report}");
    let maps = app.maps();
    for module in ["libgiognutls", "libgnutls", "libgioopenssl", "libproxy"] {
        assert!(
            !maps.contains(module),
            "{module} is mapped with the check off"
        );
    }
    app.finish()?;
    assert_eq!(server.count(), 0, "with the check off no request arrives");
    assert_eq!(updates_value(&scratch.read_store(store), "LastCheck"), None);

    assert_one_check_with_the_fixed_headers(&scratch, &server, store, &newer)?;

    // 3. An hour later: none.
    let mut app = App::start(&scratch.config(), &hooks(&server, START + 3600, store), &[])?;
    let report = app.settled()?;
    assert!(
        flag(&report, "enabled") && !flag(&report, "started"),
        "{report}"
    );
    app.finish()?;
    assert_eq!(server.count(), 1, "a launch an hour later makes no request");

    // 4. A day later: one more, and the dismissed version stays hidden.
    let mut app = App::start(&scratch.config(), &hooks(&server, START + DAY, store), &[])?;
    let report = app.settled()?;
    assert!(
        flag(&report, "started") && flag(&report, "answered"),
        "{report}"
    );
    assert_eq!(
        text(&report, "notice"),
        "",
        "a dismissed version is not shown again"
    );
    app.finish()?;
    assert_eq!(
        server.count(),
        2,
        "a launch a day later makes one more request"
    );

    // 5. Test hooks without a test address: no request, whatever the store
    //    says, and the store's time stays.
    let mut app = App::start(
        &scratch.config(),
        &[
            format!("--update-check-now={}", START + 9 * DAY),
            format!("--update-check-store={store}"),
        ],
        &[],
    )?;
    let report = app.settled()?;
    assert!(
        flag(&report, "enabled") && !flag(&report, "started"),
        "{report}"
    );
    app.finish()?;
    assert_eq!(
        updates_value(&scratch.read_store(store), "LastCheck"),
        Some((START + DAY).to_string())
    );

    assert_smoke_and_mistyped_hooks_make_none(&scratch, &server, store)?;

    // A test launch with no hook at all, as the other display tests run,
    // keeps the values in memory: the reader's own `Check=true` is not
    // read, and nothing is asked.
    let mut app = App::start(&scratch.config(), &[], &[])?;
    let report = app.settled()?;
    assert!(
        !flag(&report, "enabled") && !flag(&report, "started"),
        "{report}"
    );
    app.finish()?;
    assert_eq!(
        server.count(),
        2,
        "a test launch without hooks asks nothing"
    );

    // The reader's own settings are as they were.
    assert_eq!(
        std::fs::read_to_string(scratch.user_settings()).unwrap_or_default(),
        USER_SETTINGS
    );
    Ok(())
}

/// The notice's words follow a language switch from the panel, and back.
fn assert_the_notice_follows_the_language(app: &mut App, newer: &str) -> Result<(), String> {
    for (choice, language) in [("ja", Language::Japanese), ("en", Language::English)] {
        app.run(&format!("choose language {choice}"), "choose")?;
        let report = app.update()?;
        assert_eq!(
            text(&report, "notice_text"),
            strings_for(language)
                .update_available
                .replace("{version}", newer),
            "{choice}: {report}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_tick_box_turns_the_check_on_and_off_and_drops_a_late_answer() -> Result<(), String> {
    let (_, newer) = versions();
    let scratch = Scratch::new("tick")?;
    let server = FakeGitHub::start()?;
    server.answer_with(ok(&release(&newer)));
    let store = "qa-tick";
    scratch.set_store(store, "[Other]\nKeep=1\n# kept\n")?;

    // Off at first; ticking the box checks at once, since a check is due.
    let mut app = App::start(&scratch.config(), &hooks(&server, START, store), &[])?;
    let report = app.settled()?;
    assert!(!flag(&report, "started"), "{report}");
    assert_eq!(text(&report, "check_box"), "none", "{report}");
    app.run("click settings", "click")?;
    let report = app.update()?;
    assert_eq!(text(&report, "check_box"), "off", "{report}");
    assert_eq!(
        text(&report, "check_label"),
        english().settings_update_check
    );
    assert_eq!(text(&report, "note"), english().settings_update_note);
    app.run("update-click check", "update-click")?;
    let report = app.settled()?;
    assert!(
        flag(&report, "started") && flag(&report, "answered"),
        "{report}"
    );
    assert_eq!(text(&report, "check_box"), "on", "{report}");
    assert_eq!(text(&report, "notice"), newer, "{report}");
    let saved = scratch.read_store(store);
    assert_eq!(
        updates_value(&saved, "Check").as_deref(),
        Some("true"),
        "{saved}"
    );
    assert_eq!(updates_value(&saved, "LastCheck"), Some(START.to_string()));
    assert!(saved.starts_with("[Other]\nKeep=1\n# kept\n"), "{saved}");
    assert_the_notice_follows_the_language(&mut app, &newer)?;

    // Unticking hides the notice and forgets the version found.
    let report = app.run("update-click check", "update-click")?;
    assert_eq!(text(&report, "check_box"), "off", "{report}");
    assert!(!flag(&report, "notice_visible"), "{report}");
    assert_eq!(text(&report, "notice"), "", "{report}");
    assert_eq!(
        updates_value(&scratch.read_store(store), "Check").as_deref(),
        Some("false")
    );
    app.finish()?;
    assert_eq!(server.count(), 1);

    // A check turned off while its answer is on the way keeps nothing,
    // even when turned on again before the answer arrives.
    // The stored line is written with spaces, which a save would rewrite:
    // opening the panel sets the tick box without saving anything.
    scratch.set_store(store, "[Updates]\nCheck = true\n")?;
    server.answer_with(Answer::Drip);
    let mut app = App::start(
        &scratch.config(),
        &hooks(&server, START + 2 * DAY, store),
        &[],
    )?;
    app.until("the check to start", |report| flag(report, "started"))?;
    app.run("click settings", "click")?;
    let saved = scratch.read_store(store);
    assert!(saved.contains("\nCheck = true\n"), "{saved}");
    app.run("update-click check", "update-click")?;
    app.run("update-click check", "update-click")?;
    let started = Instant::now();
    let report = app.settled()?;
    assert!(!flag(&report, "answered"), "{report}");
    assert_eq!(text(&report, "notice"), "", "{report}");
    // The drip-fed answer is given up 30 s after the check started.
    assert!(
        started.elapsed() < Duration::from_secs(40),
        "{:?}",
        started.elapsed()
    );
    app.finish()?;
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn answers_that_are_not_a_newer_release_show_nothing() -> Result<(), String> {
    let (current, newer) = versions();
    let scratch = Scratch::new("answers")?;
    std::fs::write(scratch.csv(), SMALL_CSV).map_err(|error| error.to_string())?;
    let server = FakeGitHub::start()?;
    let store = "qa-answers";
    let big = format!("{}{}", release(&newer), " ".repeat(1024 * 1024));
    let cases: Vec<(&str, Answer, bool)> = vec![
        ("chunked", chunked(&release(&newer)), true),
        ("the same version", ok(&release(&current)), false),
        (
            "a draft",
            ok(&release(&newer).replace("\"draft\":false", "\"draft\":true")),
            false,
        ),
        ("bad JSON", ok("{\"tag_name\":"), false),
        (
            "403",
            status_answer("403 Forbidden", &release(&newer), ""),
            false,
        ),
        (
            "429",
            status_answer("429 Too Many Requests", &release(&newer), ""),
            false,
        ),
        (
            "a redirect",
            status_answer(
                "301 Moved Permanently",
                &release(&newer),
                &format!("Location: http://127.0.0.1:{}/moved\r\n", server.port),
            ),
            false,
        ),
        ("an answer over 1 MiB", ok(&big), false),
        (
            "a short answer",
            Answer::Bytes(b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\n\r\n{}".to_vec()),
            false,
        ),
    ];
    for (day, (name, answer, shows)) in (1_i64..).zip(cases) {
        server.answer_with(answer);
        scratch.set_store(store, "[Updates]\nCheck=true\n")?;
        let before = server.count();
        let mut app = App::start(
            &scratch.config(),
            &hooks(&server, START + day * DAY, store),
            &[],
        )?;
        app.run(&format!("open {}", scratch.csv().display()), "open")?;
        let report = app.settled()?;
        assert!(flag(&report, "started"), "{name}: {report}");
        let expected = if shows { newer.as_str() } else { "" };
        assert_eq!(text(&report, "notice"), expected, "{name}: {report}");
        app.finish()?;
        assert_eq!(
            server.count(),
            before + 1,
            "{name}: one request, no redirect followed"
        );
    }
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_first_save_makes_the_store_folder_for_the_user_only() -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    let (_, newer) = versions();
    let scratch = Scratch::new("folder")?;
    let server = FakeGitHub::start()?;
    server.answer_with(ok(&release(&newer)));
    let store = "qa-folder";
    let folder = scratch.config().join("leanrows-tests");
    let mut app = App::start(&scratch.config(), &hooks(&server, START, store), &[])?;
    let report = app.settled()?;
    assert!(!flag(&report, "started"), "{report}");
    assert!(!folder.exists(), "reading the values made no folder");
    app.run("click settings", "click")?;
    app.run("update-click check", "update-click")?;
    let report = app.settled()?;
    assert!(flag(&report, "answered"), "{report}");
    assert_eq!(
        updates_value(&scratch.read_store(store), "Check").as_deref(),
        Some("true")
    );
    let mode = std::fs::metadata(&folder)
        .map_err(|error| error.to_string())?
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "{mode:o}");
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn an_answer_that_does_not_end_is_dropped_at_the_read_limit() -> Result<(), String> {
    let scratch = Scratch::new("flood")?;
    let server = FakeGitHub::start()?;
    server.answer_with(Answer::Flood);
    let store = "qa-flood";
    scratch.set_store(store, "[Updates]\nCheck=true\n")?;
    let mut app = App::start(&scratch.config(), &hooks(&server, START, store), &[])?;
    let started = Instant::now();
    let report = app.settled()?;
    assert!(
        flag(&report, "started") && !flag(&report, "answered"),
        "{report}"
    );
    assert_eq!(text(&report, "notice"), "", "{report}");
    // Well before the 30 s deadline: reading stopped at the limit.
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    app.finish()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn a_store_that_is_not_a_key_file_reads_as_off_and_is_never_written() -> Result<(), String> {
    let (_, newer) = versions();
    let scratch = Scratch::new("broken")?;
    let server = FakeGitHub::start()?;
    server.answer_with(ok(&release(&newer)));
    let store = "qa-broken";
    let broken = "Check=true
this is not a key file
";
    scratch.set_store(store, broken)?;
    let mut app = App::start(&scratch.config(), &hooks(&server, START, store), &[])?;
    let report = app.settled()?;
    assert!(
        !flag(&report, "enabled") && !flag(&report, "started"),
        "{report}"
    );
    app.run("click settings", "click")?;
    // The tick cannot be saved, so the box shows the stored choice: off.
    let report = app.run("update-click check", "update-click")?;
    assert_eq!(text(&report, "check_box"), "off", "{report}");
    assert!(!flag(&report, "started"), "{report}");
    assert_eq!(scratch.read_store(store), broken);
    app.finish()?;
    assert_eq!(server.count(), 0);
    Ok(())
}
