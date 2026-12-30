//! Remembered places in the macOS app: `--measure-test` opens a file, jumps
//! to its last row and quits, and the next launch draws that place first.
//! The rules themselves are the shared crate's, tested in `leanrows-shell`
//! (`places.rs`, `reopening.rs`).
//!
//! It needs a logged-in macOS session, so it is ignored by default:
//!
//! ```sh
//! cargo test --release -p leanrows-macos --test macos_places -- --ignored --nocapture
//! ```
#![cfg(target_os = "macos")]

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use leanrows_shell::places::TEST_FOLDER_VARIABLE;

const ROWS: u64 = 60_000;

/// The row at the top of the first frame that showed rows.
fn first_shown_row(file: &Path, store: &Path) -> Result<u64, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_leanrows-macos"))
        .arg("--measure-test")
        .arg(file)
        .env(TEST_FOLDER_VARIABLE, store)
        .output()
        .map_err(|error| format!("could not start the app: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("{stdout}");
    let key = "\"first_shown_row\":";
    let start = stdout.find(key).ok_or("no first row in the report")? + key.len();
    let digits: String = stdout[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits
        .parse()
        .map_err(|_| format!("no first row: {stdout}"))
}

#[test]
#[ignore = "needs a logged-in macOS session"]
fn the_next_launch_draws_the_place_the_last_one_was_closed_at() -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("leanrows-mac-places-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let file = folder.join("rows.csv");
    let mut text = String::new();
    for row in 0..ROWS {
        let _ = writeln!(text, "{row},name {row},{}", row * 7);
    }
    std::fs::write(&file, text).map_err(|error| error.to_string())?;

    // The first launch starts at the top and ends on the last page.
    assert_eq!(first_shown_row(&file, &folder)?, 0);
    let reopened = first_shown_row(&file, &folder)?;
    assert!(
        reopened > ROWS - 200 && reopened < ROWS,
        "the second launch drew row {reopened} first"
    );

    // Without the store the file opens at the top.
    std::fs::remove_file(folder.join("places.txt")).map_err(|error| error.to_string())?;
    assert_eq!(first_shown_row(&file, &folder)?, 0);
    std::fs::remove_dir_all(&folder).map_err(|error| error.to_string())
}
