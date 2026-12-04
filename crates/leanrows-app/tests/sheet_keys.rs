//! Alt+Page Down and Alt+Page Up in the Windows window, through the
//! accelerator table the executable embeds: they open the next and the
//! previous shown sheet of a workbook from the rows, open nothing from the
//! Find box, and do nothing on a file with one sheet. The window runs its
//! `--sheet-smoke` on two committed fixtures and says whether every step
//! held.
#![cfg(windows)]

use std::path::PathBuf;
use std::process::Command;

#[test]
fn alt_page_down_and_up_switch_sheets_from_the_rows_only() -> Result<(), String> {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let output = Command::new(env!("CARGO_BIN_EXE_leanrows"))
        .arg("--sheet-smoke")
        .arg(fixtures.join("xlsx").join("openpyxl-features.xlsx"))
        .arg(fixtures.join("document-smoke.csv"))
        .output()
        .map_err(|error| format!("cannot run leanrows: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!(
            "exit {:?}; stdout: {stdout}; stderr: {stderr}",
            output.status.code()
        ));
    }
    let receipt = r#"{"schema":"leanrows.sheet-smoke","version":1,"native_workflow":true}"#;
    if !stdout.lines().any(|line| line == receipt) {
        return Err(format!("no receipt; stdout: {stdout}"));
    }
    Ok(())
}
