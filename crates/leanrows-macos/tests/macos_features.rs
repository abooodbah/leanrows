//! Find, header sort, go to row and window tabs in the macOS app.
//!
//! The app runs with `--feature-test` on `wide_1m_64cols.csv`, which
//! `.github/scripts/write_gtk_fixtures.py` writes: the cell in row `r` and
//! field `c` (both from 0) is `r{r}_c{c}`. The walk:
//!
//! 0. presses Option-Right on that file, which has one sheet: nothing
//!    opens, the columns stay where they are, and the File menu's Next
//!    sheet is off; a plain Right arrow scrolls the columns;
//! 1. presses Cmd+F, types `r500000_c7` and Return: the grid marks row
//!    500000;
//! 2. clicks the header of the first field: as text, ascending, the first row
//!    is `r0_c0`; while the sort is prepared and while it runs, the status
//!    strip says Cancel sort is in a column header's menu;
//! 3. clicks it again: descending, the first row is `r9_c0` (`_` sorts after
//!    the digits, so `r9_c0` is the largest);
//! 4. presses Cmd+L, types 750000 and Return: in the sorted view that is the
//!    file's row, and the Row column of the marked row says 750000;
//! 5. opens `tests/fixtures/document-smoke.csv`: it joins the first window as
//!    a second tab;
//! 6. closes that tab: one document is left;
//! 7. in between, after go-to: `VoiceOver`'s name for the selected row is
//!    the shell's row name, and Cmd+C copies the row as tab-separated text;
//! 8. presses Cmd+=: the zoom is 110% and the rows are taller;
//! 9. presses Shift+Cmd+T: the theme after Light is Dark;
//! 10. presses Cmd+,: the settings window lists every macOS shortcut;
//! 11. chooses Japanese there: the menus and the find field read Japanese.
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
        let mut characters = text.chars();
        while let Some(character) = characters.next() {
            match character {
                '"' => return Some(out),
                '\\' => match characters.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'u' => {
                        let hex: String = characters.by_ref().take(4).collect();
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    other => out.push(other),
                },
                other => out.push(other),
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
    let line = r#"{"a":"r0_c0","b":12,"c":null,"d":"say \"hi\"","e":true,"t":"1\u0009x\\y"}"#;
    assert_eq!(value(line, "a").as_deref(), Some("r0_c0"));
    assert_eq!(value(line, "b").as_deref(), Some("12"));
    assert_eq!(value(line, "c").as_deref(), Some("null"));
    assert_eq!(value(line, "d").as_deref(), Some("say \"hi\""));
    assert_eq!(value(line, "e").as_deref(), Some("true"));
    assert_eq!(value(line, "t").as_deref(), Some("1\tx\\y"));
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
    let workbook = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/xlsx/openpyxl-features.xlsx");
    let output = Command::new(env!("CARGO_BIN_EXE_leanrows-macos"))
        .arg("--feature-test")
        .arg(&wide)
        .arg(&smoke)
        .arg(&workbook)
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
    // The status strip once the file is indexed: the shared status words,
    // with every placeholder filled.
    let status = value(line, "status_after_load").unwrap_or_default();
    if !status.contains("1000000 rows") || status.contains('{') {
        return Err(format!("status_after_load: {status:?}"));
    }
    check("find_focused", "true")?;
    check("find_row", "500000")?;
    check("ascending_first", "r0_c0")?;
    check("descending_first", "r9_c0")?;
    // The app has no More menu: the status names the header menu's Cancel
    // sort while the sort is prepared and while it runs.
    let english = leanrows_shell::localization::english();
    check("status_after_sort_click", english.mac_sort_preparing)?;
    let cancel = english
        .mac_sort_progress
        .rsplit(" | ")
        .next()
        .unwrap_or_default();
    let running = value(line, "status_while_sorting").unwrap_or_default();
    if !running.starts_with("Sorting column 1 / Text / Ascending | ") || !running.ends_with(cancel)
    {
        return Err(format!("status_while_sorting: {running:?}"));
    }
    check("go_to_row_number", "750000")?;
    check("tabs_after_open", "2")?;
    check("documents_after_close", "1")?;
    let selected = value(line, "accessible_selected").unwrap_or_default();
    if !selected.starts_with("Row 750000; Column 1: r749999_c0; Column 2: r749999_c1") {
        return Err(format!("accessible_selected: {selected}"));
    }
    let copied = value(line, "copied").unwrap_or_default();
    if !copied.starts_with("750000\tr749999_c0\tr749999_c1\t") || copied.contains('\n') {
        return Err(format!("copied: {copied:?}"));
    }
    check("zoom_after", "110")?;
    check("rows_grew", "true")?;
    check("theme_after", "dark")?;
    // The grid paints Dark's body colour from the shared themes.
    check(
        "surface_after_theme",
        &leanrows_shell::themes::DARK.surface.hex(),
    )?;
    // The macOS list has 36 rows (`shortcuts::SHORTCUTS`): the shared rows
    // the app offers, once for each macOS key. The number is written out so
    // that a row added or dropped shows here.
    check("settings_rows", "38")?;
    let japanese =
        leanrows_shell::localization::strings_for(leanrows_shell::localization::Language::Japanese);
    check("file_menu_title", japanese.group_file)?;
    check("find_cue", japanese.find_cue)?;
    check("row_header", japanese.row_column)?;
    // Hiding the first field from its header menu: the next field's title
    // moves into its place, and Show all columns puts it back.
    check("header_after_hide", "Column 2")?;
    check("header_after_show", "Column 1")?;
    // While the first field is hidden, a click on grid column 1 sorts the
    // second field, the one its header names.
    check("sort_column_after_hidden_click", "2")?;
    // With Match case on, R500000_C7 matches nothing: every cell is lower
    // case.
    check("match_case_hits", "0")?;
    // Separator > Semicolon opens the comma-separated file again as one
    // column; Encoding > Windows-1252 is reported as chosen; Reload keeps
    // both choices.
    check("columns_after_semicolon", "1")?;
    check("encoding_after_choice", "Windows-1252")?;
    check("choices_kept_on_reload", "true")?;
    // Next sheet moves the workbook from its first shown sheet to the
    // second.
    // Option-Right and Option-Left open the next and previous sheet from
    // the rows, as the File menu's items, whose key equivalents they are.
    // On a file with one sheet they open nothing and the columns stay,
    // though a plain Right arrow sent the same way scrolls them. In the
    // find field the items are off, no menu item takes the key, so the
    // field gets it, and no sheet opens.
    check("one_sheet_key_kept", "true")?;
    check("next_sheet_on_one_sheet", "false")?;
    check("right_arrow_scrolled", "true")?;
    check("sheet_menu_keys", "F703+524288 F702+524288")?;
    check("next_sheet_on_workbook", "true")?;
    check("sheet_before_next", "1")?;
    check("sheet_after_next", "2")?;
    check("sheet_after_previous", "1")?;
    check("next_sheet_on_in_find", "false")?;
    check("menu_took_key_in_find", "false")?;
    check("sheet_kept_in_find", "1")?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("the app exited with {:?}", output.status.code()))
    }
}
