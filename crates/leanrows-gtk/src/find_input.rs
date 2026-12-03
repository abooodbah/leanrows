//! What the Find box, the Go to row box and Copy accept and produce, kept
//! free of GTK so the rules are tested on every target. The limits and the
//! row number parser are the Windows shell's, from `leanrows-shell`.

use leanrows_shell::ImmutableRowCache;
use leanrows_shell::find::{MAX_COPY_BYTES, MAX_FIND_UTF16_UNITS, parse_one_based_row};
use leanrows_shell::localization::{english, fill, strings};

/// The bytes Find looks for: the box's text as UTF-8.
///
/// # Errors
/// The message (in English, translated where it is shown) when the box is
/// empty, or holds as many UTF-16 units as the Windows box's limit or more.
pub fn find_needle(text: &str) -> Result<Vec<u8>, &'static str> {
    if text.is_empty() {
        return Err(english().find_empty);
    }
    if text.encode_utf16().count() >= MAX_FIND_UTF16_UNITS {
        return Err(english().find_too_long);
    }
    Ok(text.as_bytes().to_vec())
}

/// The zero-based row for the Go to row box's text: a 1-based row number,
/// within the rows indexed so far.
///
/// # Errors
/// The message to show under the box, in the language shown now.
pub fn goto_row(text: &str, indexed_rows: u64) -> Result<u64, String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let row = parse_one_based_row(&units).map_err(String::from)?;
    if row >= indexed_rows {
        return Err(fill(
            strings().status_row_not_indexed,
            &[("row", &row.saturating_add(1)), ("total", &indexed_rows)],
        ));
    }
    Ok(row)
}

/// One row as Copy puts it on the clipboard: the row number, then each
/// field, separated by tabs, with no line ending, as the Windows shell
/// copies a row. `columns` are the file columns shown, the row number
/// column (0) first, so hidden columns are left out.
///
/// # Errors
/// The message (in English, translated where it is shown) when the row is
/// not in the cache, a column is still loading, or the text would pass
/// [`MAX_COPY_BYTES`] bytes of UTF-8.
pub fn copy_row(
    cache: &ImmutableRowCache,
    row: u64,
    columns: impl IntoIterator<Item = usize>,
) -> Result<String, &'static str> {
    if !cache.contains_row(row) {
        return Err(english().copy_not_cached);
    }
    let mut text = String::new();
    for column in columns {
        if column != 0 {
            push_copy(&mut text, "\t")?;
        }
        if cache.skipped().contains(column) {
            return Err(english().copy_column_loading);
        }
        match cache.cell_to_utf8(row, column) {
            Some(cell) => push_copy(&mut text, &cell)?,
            None if column != 0 => {}
            None => return Err("a cached row-number cell is missing"),
        }
    }
    Ok(text)
}

fn push_copy(text: &mut String, part: &str) -> Result<(), &'static str> {
    if text.len().saturating_add(part.len()) > MAX_COPY_BYTES {
        return Err(english().copy_too_large);
    }
    text.push_str(part);
    Ok(())
}

/// A Windows menu label as a GTK label with a mnemonic: `&` marks the
/// mnemonic as `_` does in GTK, `&&` is a literal `&`, and a literal `_` is
/// doubled.
#[must_use]
pub fn gtk_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len() + 2);
    let mut chars = label.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '&' if chars.peek() == Some(&'&') => {
                chars.next();
                out.push('&');
            }
            '&' => out.push('_'),
            '_' => out.push_str("__"),
            other => out.push(other),
        }
    }
    out
}

/// A Windows menu label without its mnemonic mark, for a tooltip or an
/// accessible name.
#[must_use]
pub fn plain_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '&' {
            if chars.peek() == Some(&'&') {
                chars.next();
                out.push('&');
            }
            continue;
        }
        out.push(character);
    }
    out
}

#[cfg(test)]
mod tests {
    use leanrows_shell::find::{MAX_COPY_BYTES, MAX_FIND_UTF16_UNITS};
    use leanrows_shell::localization::{english, strings};
    use leanrows_shell::{CachedRow, DisplayCell, ImmutableRowCache};

    use super::{copy_row, find_needle, goto_row, gtk_mnemonic, plain_label};

    fn cache(rows: &[(u64, &[&str])]) -> ImmutableRowCache {
        ImmutableRowCache::new(
            rows.iter()
                .map(|(row, cells)| {
                    CachedRow::new(
                        *row,
                        cells
                            .iter()
                            .map(|cell| DisplayCell::new_utf8(cell))
                            .collect(),
                    )
                })
                .collect(),
        )
    }

    #[test]
    fn find_takes_the_text_as_utf8_below_the_windows_limit() {
        assert_eq!(find_needle("abc"), Ok(b"abc".to_vec()));
        assert_eq!(find_needle("東京"), Ok("東京".as_bytes().to_vec()));
        assert_eq!(find_needle("مرحبا"), Ok("مرحبا".as_bytes().to_vec()));
        assert_eq!(find_needle(""), Err(english().find_empty));
        // The limit counts UTF-16 units, as the Windows box does: a
        // character outside the Basic Multilingual Plane counts two.
        let below = "a".repeat(MAX_FIND_UTF16_UNITS - 1);
        assert!(find_needle(&below).is_ok());
        let at = "a".repeat(MAX_FIND_UTF16_UNITS);
        assert_eq!(find_needle(&at), Err(english().find_too_long));
        let pair_below = format!("{}\u{1F600}", "a".repeat(MAX_FIND_UTF16_UNITS - 3));
        assert!(find_needle(&pair_below).is_ok());
        let pair_at = format!("{}\u{1F600}", "a".repeat(MAX_FIND_UTF16_UNITS - 2));
        assert_eq!(find_needle(&pair_at), Err(english().find_too_long));
    }

    #[test]
    fn go_to_row_takes_a_one_based_number_within_the_indexed_rows() {
        let text = strings();
        assert_eq!(goto_row("1", 10), Ok(0));
        assert_eq!(goto_row("10", 10), Ok(9));
        assert_eq!(
            goto_row("11", 10),
            Err(String::from(
                "row 11 is not indexed; the current available range is 1 through 10"
            ))
        );
        assert_eq!(goto_row("0", 10), Err(String::from(text.goto_zero)));
        assert_eq!(goto_row("", 10), Err(String::from(text.goto_empty)));
        assert_eq!(goto_row(" 1", 10), Err(String::from(text.goto_digits)));
        assert_eq!(goto_row("١", 10), Err(String::from(text.goto_digits)));
        assert_eq!(
            goto_row("18446744073709551616", u64::MAX),
            Err(String::from(text.goto_too_large))
        );
    }

    #[test]
    fn a_row_copies_as_its_number_and_fields_separated_by_tabs() {
        let rows = cache(&[(4, &["5", "مرحبا", "", "東京"]), (5, &["6", "only"])]);
        assert_eq!(
            copy_row(&rows, 4, 0..4),
            Ok(String::from("5\tمرحبا\t\t東京"))
        );
        // A row with fewer fields than the file has columns copies them
        // empty, as on Windows.
        assert_eq!(copy_row(&rows, 5, 0..4), Ok(String::from("6\tonly\t\t")));
        assert_eq!(copy_row(&rows, 6, 0..4), Err(english().copy_not_cached));
        let no_number = cache(&[(0, &[])]);
        assert!(copy_row(&no_number, 0, 0..2).is_err());
        // Column 2 hidden: the copy leaves it out, as the grid does.
        assert_eq!(
            copy_row(&rows, 4, [0, 1, 3]),
            Ok(String::from("5\tمرحبا\t東京"))
        );
    }

    #[test]
    fn a_copy_holds_at_most_one_mebibyte_of_utf8() {
        // "1", a tab, and the field: exactly the limit, then one byte over.
        let field = "x".repeat(MAX_COPY_BYTES - 2);
        let rows = cache(&[(0, &["1", &field])]);
        assert_eq!(
            copy_row(&rows, 0, 0..2).map(|text| text.len()),
            Ok(MAX_COPY_BYTES)
        );
        let over = "x".repeat(MAX_COPY_BYTES - 1);
        let rows = cache(&[(0, &["1", &over])]);
        assert_eq!(copy_row(&rows, 0, 0..2), Err(english().copy_too_large));
    }

    #[test]
    fn windows_mnemonics_become_gtk_mnemonics_or_go() {
        assert_eq!(
            gtk_mnemonic("&Row number (1-based):"),
            "_Row number (1-based):"
        );
        assert_eq!(gtk_mnemonic("Find &next"), "Find _next");
        assert_eq!(gtk_mnemonic("Copy && paste"), "Copy & paste");
        assert_eq!(gtk_mnemonic("snake_case"), "snake__case");
        assert_eq!(plain_label("Find &previous"), "Find previous");
        assert_eq!(plain_label("Copy && paste"), "Copy & paste");
        assert_eq!(plain_label("&Go"), "Go");
    }
}
