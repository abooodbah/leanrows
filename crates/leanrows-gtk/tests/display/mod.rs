//! Helpers for the tests that run the release binary on an X display.

#![allow(dead_code, reason = "each test file uses a different part")]

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The binary under test, built by Cargo for this test target.
pub const BINARY: &str = env!("CARGO_BIN_EXE_leanrows-gtk");

/// The longest one launch may take before the test kills it.
pub const RUN_TIMEOUT: Duration = Duration::from_mins(3);

/// What one launch printed and how it exited.
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// A committed fixture, as an absolute path without `..`, the form GTK
/// gives a file handed over from another launch.
pub fn committed_fixture(relative: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(relative);
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// The launches this test process made, to give each its own folder.
static LAUNCHES: AtomicUsize = AtomicUsize::new(0);

/// A new, empty folder for one launch's settings.
pub fn scratch_config() -> PathBuf {
    let launch = LAUNCHES.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "leanrows-test-config-{}-{launch}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    directory
}

/// The binary under test, set up so no launch depends on another or on the
/// machine: it keeps its settings in a new scratch folder, so a theme,
/// zoom or language one launch saves never reaches the next, and it runs in
/// the C locale with no `LANGUAGE`, so it shows English unless a test asks
/// for another language. GTK picks its renderer and debug output itself.
pub fn command() -> Command {
    command_for(BINARY.as_ref())
}

/// [`command`] for another build of the binary, such as the base build the
/// benchmark compares with.
pub fn command_for(binary: &std::ffi::OsStr) -> Command {
    let mut command = Command::new(binary);
    command
        .env_remove("GSK_RENDERER")
        .env_remove("GDK_DEBUG")
        .env("XDG_CONFIG_HOME", scratch_config())
        .env_remove("LEANROWS_TEST_PLACES_DIR")
        .env_remove("LANGUAGE")
        .env("LC_ALL", "C.UTF-8")
        .env_remove("LC_MESSAGES")
        .env("LANG", "C.UTF-8");
    command
}

/// Runs the binary with `arguments`, killing it after [`RUN_TIMEOUT`].
pub fn run(arguments: &[&std::ffi::OsStr]) -> Result<Output, String> {
    run_binary(BINARY.as_ref(), arguments)
}

/// Runs `binary` with `arguments` as [`run`] runs the binary under test.
pub fn run_binary(
    binary: &std::ffi::OsStr,
    arguments: &[&std::ffi::OsStr],
) -> Result<Output, String> {
    run_binary_with(binary, arguments, &[])
}

/// [`run_binary`] with more environment variables.
pub fn run_binary_with(
    binary: &std::ffi::OsStr,
    arguments: &[&std::ffi::OsStr],
    variables: &[(&str, &std::ffi::OsStr)],
) -> Result<Output, String> {
    let child = command_for(binary)
        .args(arguments)
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start {}: {error}", binary.display()))?;
    wait_with_timeout(child, RUN_TIMEOUT)
}

/// Waits for `child`, killing it after `limit`.
pub fn wait_with_timeout(mut child: Child, limit: Duration) -> Result<Output, String> {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_string(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                return Ok(Output {
                    success: status.success(),
                    stdout,
                    stderr,
                });
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "the launch did not exit within {} s",
                    limit.as_secs()
                ));
            }
            Err(error) => return Err(format!("waiting for the launch failed: {error}")),
        }
    }
}

/// Checks that `line` is a `leanrows.gtk-measure` line measured as the
/// budget is defined: with the Cairo renderer without GL, on `backend`, on a
/// fixture of `rows` by `columns`.
pub fn valid_measure_line(
    line: &str,
    rows: u64,
    columns: u64,
    backend: leanrows_gtk::budget::DisplayBackend,
) -> Result<(), String> {
    if string(line, "schema") != Some("leanrows.gtk-measure") {
        return Err(String::from("not a leanrows.gtk-measure line"));
    }
    if string(line, "renderer") != Some("GskCairoRenderer")
        || string(line, "renderer_mode") != Some("cairo-no-gl")
        || boolean(line, "renderer_env_applied") != Some(true)
    {
        return Err(format!("not measured with the Cairo renderer: {line}"));
    }
    if number(line, "rows") != Some(rows) || number(line, "columns") != Some(columns) {
        return Err(format!(
            "expected {rows} rows and {columns} columns: {line}"
        ));
    }
    let name = backend.as_str();
    if string(line, "display_backend") != Some(name) {
        return Err(format!("not measured on {name}: {line}"));
    }
    Ok(())
}

/// The last line of `stdout` that starts with `{`.
pub fn json_line(stdout: &str) -> Option<&str> {
    stdout.lines().rev().find(|line| line.starts_with('{'))
}

/// The unsigned number after `"key":` in a flat JSON line.
pub fn number(line: &str, key: &str) -> Option<u64> {
    let start = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let digits: String = line[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// The boolean after `"key":` in a flat JSON line.
pub fn boolean(line: &str, key: &str) -> Option<bool> {
    let start = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let rest = &line[start..];
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// The string after `"key":` in a flat JSON line, without unescaping.
pub fn string<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let rest = &line[start..];
    let mut escaped = false;
    for (index, character) in rest.char_indices() {
        match character {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return Some(&rest[..index]),
            _ => escaped = false,
        }
    }
    None
}
