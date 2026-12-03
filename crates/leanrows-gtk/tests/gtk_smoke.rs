//! The release binary on an X display: the document smoke on the committed
//! fixtures, and a second launch handing its file to the open window over
//! D-Bus.
//!
//! These need an X display and a session bus, so they are ignored in the
//! ordinary test run. CI runs them under `xvfb-run` and `dbus-run-session`.

#![cfg(target_os = "linux")]

mod display;

use std::io::{BufRead as _, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Runs `--document-smoke-test` on a committed fixture and checks the line
/// as the Windows smoke script does: the source size, a first cache at row
/// 0 with 1 to 128 rows, a real row number and preview, the scan counts in
/// order, every shell check true, and the expected first-row cells.
fn check_smoke(relative: &str, expected_cells: Option<&[&str]>) -> Result<(), String> {
    let path = display::committed_fixture(relative);
    let output = display::run(&["--document-smoke-test".as_ref(), path.as_os_str()])?;
    if !output.success {
        return Err(format!(
            "{relative}: the smoke failed\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        ));
    }
    let line = display::json_line(&output.stdout)
        .ok_or_else(|| format!("{relative}: no JSON line in {}", output.stdout))?
        .to_owned();
    println!("{relative}: {line}");
    let number = |key: &str| {
        display::number(&line, key).ok_or_else(|| format!("{relative}: {key} is missing"))
    };
    let flag = |key: &str| {
        display::boolean(&line, key).ok_or_else(|| format!("{relative}: {key} is missing"))
    };
    let length = std::fs::metadata(&path)
        .map_err(|error| error.to_string())?
        .len();
    assert_eq!(
        display::string(&line, "schema"),
        Some("leanrows.document-smoke")
    );
    assert_eq!(number("version")?, 1);
    assert_eq!(number("source_bytes")?, length, "{relative}: source bytes");
    assert_eq!(number("first_row")?, 0);
    assert!((1..=128).contains(&number("row_count")?));
    assert_eq!(display::string(&line, "number"), Some("1"));
    assert!(display::string(&line, "preview").is_some_and(|preview| !preview.is_empty()));
    assert!(number("indexed_rows")? <= number("available_rows")?);
    assert!(number("available_rows")? >= number("row_count")?);
    assert!(number("scanned_bytes")? <= number("source_bytes")?);
    assert!(display::string(&line, "phase").is_some_and(|phase| !phase.is_empty()));
    for check in [
        "controls",
        "accessibility",
        "keyboard_focus",
        "system_colors",
    ] {
        assert!(flag(check)?, "{relative}: shell check {check} is false");
    }
    match expected_cells {
        None => assert!(
            !line.contains("\"table\":"),
            "{relative}: a preview has no table"
        ),
        Some(cells) => {
            let quoted: Vec<String> = cells.iter().map(|cell| format!("\"{cell}\"")).collect();
            let sample = format!("\"sample\":[{}]", quoted.join(","));
            assert!(line.contains(&sample), "{relative}: expected {sample}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_document_smoke_prints_the_windows_line_for_the_committed_fixtures() -> Result<(), String> {
    check_smoke(
        "document-smoke.csv",
        Some(&["alpha", "quoted, value", r"line1\\nline2", ""]),
    )?;
    check_smoke("document-smoke.log", None)?;
    check_smoke(
        "xlsx/libreoffice-document-smoke.xlsx",
        Some(&["alpha", "quoted, value", r"line1\\nline2"]),
    )
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_document_smoke_fails_closed_on_an_empty_file() -> Result<(), String> {
    let path = display::committed_fixture("document-smoke-empty.log");
    let output = display::run(&["--document-smoke-test".as_ref(), path.as_os_str()])?;
    assert!(!output.success, "an empty file must fail the smoke");
    assert!(
        display::json_line(&output.stdout).is_none(),
        "no JSON for an empty file: {}",
        output.stdout
    );
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn a_second_launch_hands_its_file_to_the_open_window() -> Result<(), String> {
    let mut primary = Command::new(display::BINARY)
        .arg("--handover-test")
        .env_remove("GSK_RENDERER")
        .env_remove("GDK_DEBUG")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| format!("cannot start the first launch: {error}"))?;
    let stdout = primary.stdout.take().ok_or("no stdout pipe")?;
    let (lines, received) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let next_line = |what: &str| {
        received
            .recv_timeout(Duration::from_mins(1))
            .map_err(|error| format!("no {what} line from the first launch: {error}"))
    };
    let ready = next_line("ready")?;
    assert!(ready.contains("\"state\":\"ready\""), "{ready}");

    // A test mode runs as its own instance while the window is open: its
    // file is not handed over, and it prints its own line.
    let csv = display::committed_fixture("document-smoke.csv");
    let smoke = display::run(&["--document-smoke-test".as_ref(), csv.as_os_str()])?;
    assert!(
        smoke.success && display::json_line(&smoke.stdout).is_some(),
        "a smoke beside the open window must print its own line\nstdout: {}\nstderr: {}",
        smoke.stdout,
        smoke.stderr
    );

    let path = display::committed_fixture("document-smoke.log");
    let second = display::run(&[path.as_os_str()])?;
    assert!(
        second.success,
        "the second launch must hand over and exit 0\nstdout: {}\nstderr: {}",
        second.stdout, second.stderr
    );

    let opened = next_line("opened")?;
    println!("{opened}");
    assert!(opened.contains("\"state\":\"opened\""), "{opened}");
    assert_eq!(
        display::string(&opened, "path"),
        path.to_str(),
        "the first launch opened another file"
    );
    assert_eq!(
        display::string(&opened, "first_cell"),
        Some("LeanRows document smoke")
    );
    let status = display::wait_with_timeout(primary, Duration::from_secs(30))?;
    assert!(status.success, "the first launch must exit 0");
    Ok(())
}
