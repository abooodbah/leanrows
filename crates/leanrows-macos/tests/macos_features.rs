//! Find, header sort, go to row and window tabs in the macOS app.
//!
//! The app runs with `--feature-test` on `wide_1m_64cols.csv`, which
//! `.github/scripts/write_gtk_fixtures.py` writes: the cell in row `r` and
//! field `c` (both from 0) is `r{r}_c{c}`. The walk:
//!
//! 1. presses Cmd+F, types `r500000_c7` and Return: the grid marks row
//!    500000;
//! 2. clicks the header of the first field: as text, ascending, the first row
//!    is `r0_c0`;
//! 3. clicks it again: descending, the first row is `r9_c0` (`_` sorts after
//!    the digits, so `r9_c0` is the largest);
//! 4. presses Cmd+L, types 750000 and Return: in the sorted view that is the
//!    file's row, and the Row column of the marked row says 750000;
//! 5. opens `tests/fixtures/document-smoke.csv`: it joins the first window as
//!    a second tab;
//! 6. closes that tab: one document is left.
//!
//! This needs a logged-in macOS session and the fixtures in
//! `LEANROWS_MACOS_FIXTURES`, so it is ignored by default:
//!
//! ```sh
//! LEANROWS_MACOS_FIXTURES=/tmp/fixtures \
//!   cargo test --release -p leanrows-macos --test macos_features -- --ignored --nocapture
//! ```
#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::process::Command;

/// The value after `"key":` in a one-line JSON object, as written: a number,
/// `true`, `false` or `null` as is, a string without its quotes.
fn value(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let rest = &line[start..];
    if let Some(text) = rest.strip_prefix('"') {
        let mut out = String::new();
        let mut escaped = false;
        for character in text.chars() {
            match (escaped, character) {
                (false, '\\') => escaped = true,
                (false, '"') => return Some(out),
                (_, c) => {
                    escaped = false;
                    out.push(c);
                }
            }
        }
        None
    } else {
        Some(
            rest.chars()
                .take_while(|c| *c != ',' && *c != '}')
                .collect(),
        )
    }
}

#[test]
fn the_reader_takes_strings_numbers_and_null() {
    let line = r#"{"a":"r0_c0","b":12,"c":null,"d":"say \"hi\"","e":true}"#;
    assert_eq!(value(line, "a").as_deref(), Some("r0_c0"));
    assert_eq!(value(line, "b").as_deref(), Some("12"));
    assert_eq!(value(line, "c").as_deref(), Some("null"));
    assert_eq!(value(line, "d").as_deref(), Some("say \"hi\""));
    assert_eq!(value(line, "e").as_deref(), Some("true"));
    assert_eq!(value(line, "f"), None);
}

#[test]
#[ignore = "needs a macOS session and the large fixtures; the macOS CI job runs it"]
fn find_sort_go_to_and_tabs_work_from_the_keyboard_and_header() -> Result<(), String> {
    let directory = std::env::var_os("LEANROWS_MACOS_FIXTURES")
        .ok_or("LEANROWS_MACOS_FIXTURES must name the folder with the large fixtures")?;
    let wide = PathBuf::from(directory).join("wide_1m_64cols.csv");
    let smoke =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/document-smoke.csv");
    let output = Command::new(env!("CARGO_BIN_EXE_leanrows-macos"))
        .arg("--feature-test")
        .arg(&wide)
        .arg(&smoke)
        .output()
        .map_err(|error| format!("could not start the app: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find(|line| line.starts_with("{\"schema\":\"leanrows.macos-features\""))
        .ok_or_else(|| {
            format!(
                "no result (exit {:?}); stderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr)
            )
        })?;
    println!("{line}");
    let check = |key: &str, expected: &str| match value(line, key) {
        Some(found) if found == expected => Ok(()),
        found => Err(format!("{key}: expected {expected}, found {found:?}")),
    };
    check("error", "null")?;
    check("find_focused", "true")?;
    check("find_row", "500000")?;
    check("ascending_first", "r0_c0")?;
    check("descending_first", "r9_c0")?;
    check("go_to_row_number", "750000")?;
    check("tabs_after_open", "2")?;
    check("documents_after_close", "1")?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("the app exited with {:?}", output.status.code()))
    }
}
