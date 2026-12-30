//! Reopening a file where the reader stopped, in the Windows window. The
//! executable runs its `--places-smoke` twice on the same files, with the
//! store in a folder of this test: the first launch scrolls the file and
//! leaves, the second must open it there and then forgets the place from the
//! settings panel.
#![cfg(windows)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn launch(folder: &Path, reopened: bool) -> Result<(), String> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let output = Command::new(env!("CARGO_BIN_EXE_leanrows"))
        .env("LEANROWS_TEST_PLACES_DIR", folder)
        .arg("--places-smoke")
        .arg(folder.join("long and wide.csv"))
        .arg(fixtures.join("document-smoke.csv"))
        .output()
        .map_err(|error| format!("cannot run leanrows: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let receipt =
        format!(r#"{{"schema":"leanrows.places-smoke","version":1,"reopened":{reopened}}}"#);
    if !output.status.success() || !stdout.lines().any(|line| line == receipt) {
        return Err(format!(
            "exit {:?}; stdout: {stdout}; stderr: {stderr}",
            output.status.code()
        ));
    }
    Ok(())
}

#[test]
fn a_second_launch_opens_the_file_where_the_first_one_left_it() -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("leanrows places {}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut csv = String::new();
    for row in 0..3_000 {
        for column in 0..12 {
            let _ = write!(csv, "r{row}c{column},");
        }
        csv.push_str("end\r\n");
    }
    let result = std::fs::write(folder.join("long and wide.csv"), csv)
        .map_err(|error| error.to_string())
        .and_then(|()| launch(&folder, false))
        .and_then(|()| launch(&folder, true));
    let _ = std::fs::remove_dir_all(&folder);
    result
}
