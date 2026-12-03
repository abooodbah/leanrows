//! What the grid tells a screen reader, worked out without GTK so the rules
//! are tested on every target.
//!
//! The grid gives an accessible object only to the rows and cells the
//! window shows, so their number is bounded by the window size and not by
//! the file. Each object carries its role, its name, its one-based position
//! and the size of the table, as GTK's accessible relations expect.
//!
//! Column 0 of the grid is the row number. It is a row header, and the
//! data columns keep the titles the column headers show, so "Column 3" is
//! column 3 of the file's columns even while columns before it are hidden.
//! Under a sort, a row's number is its row in the file, as the Row column
//! shows it, and its position is where the sort put it.

use std::ops::Range;

use leanrows_shell::ImmutableRowCache;
use leanrows_shell::localization::{around, strings};

use crate::column_view::ColumnView;

/// The longest cell value, in bytes, put into a cell's accessible name.
pub const MAX_CELL_NAME_BYTES: usize = 256;

/// `value` as the `int` GTK's accessible relations take: counts and
/// one-based positions past `i32::MAX` are reported as `i32::MAX`.
#[must_use]
pub fn relation_int(value: u64) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The size of the table a screen reader is told: every row of the file,
/// and the data columns (the row number column is a row header).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GridFacts {
    pub row_count: i32,
    pub col_count: i32,
}

/// The table size for a grid of `total_rows` rows and `total_cols` grid
/// columns, the row number column included.
#[must_use]
pub fn grid_facts(total_rows: u64, total_cols: usize) -> GridFacts {
    let data_columns = u64::try_from(total_cols.saturating_sub(1)).unwrap_or(u64::MAX);
    GridFacts {
        row_count: relation_int(total_rows),
        col_count: relation_int(data_columns),
    }
}

/// One visible row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowFacts {
    /// The one-based position of the row in the grid.
    pub row_index: i32,
    /// The row number as text, as the row number column shows it: the
    /// row's number in the file.
    pub index_text: String,
    /// The shared row name ("Row 5; Column 1: ..."), or "Row 5" while the
    /// worker has not sent the row yet.
    pub name: String,
}

/// The facts for display row `row` (zero-based) from `cache`.
#[must_use]
pub fn row_facts(cache: &ImmutableRowCache, row: u64) -> RowFacts {
    let number = row.saturating_add(1);
    let source_number = file_row_number(cache, row);
    let name = cache.accessible_name(row).map_or_else(
        || {
            let (before, after) = around(strings().accessible_row, "row");
            format!("{before}{number}{after}")
        },
        |name| {
            let units = name.as_utf16();
            String::from_utf16_lossy(units.strip_suffix(&[0]).unwrap_or(units))
        },
    );
    RowFacts {
        row_index: relation_int(number),
        index_text: source_number.to_string(),
        name,
    }
}

/// The one-based number in the file of display row `row`: its position
/// until the worker sends it.
fn file_row_number(cache: &ImmutableRowCache, row: u64) -> u64 {
    cache.source_row(row).unwrap_or(row).saturating_add(1)
}

/// What a cell is to a screen reader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellRole {
    /// Column 0, the row number.
    RowHeader,
    /// A data cell.
    GridCell,
}

/// One visible cell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CellFacts {
    pub role: CellRole,
    /// The one-based position among the shown data columns; `None` for the
    /// row number column.
    pub col_index: Option<i32>,
    /// The column's title ("Row", "Column 3" or "C") in the language shown.
    pub index_text: String,
    /// The cell's text, cut at [`MAX_CELL_NAME_BYTES`]; "(empty)" for an
    /// empty cell and nothing while the worker has not sent the row.
    pub name: String,
}

/// The facts for the cell at grid column `col` of row `row`, in `view`.
#[must_use]
pub fn cell_facts(cache: &ImmutableRowCache, row: u64, col: usize, view: &ColumnView) -> CellFacts {
    let text = strings();
    let index_text = view.title(col).unwrap_or_default();
    let (role, col_index) = if col == 0 {
        (CellRole::RowHeader, None)
    } else {
        let number = u64::try_from(col).unwrap_or(u64::MAX);
        (CellRole::GridCell, Some(relation_int(number)))
    };
    let name = match view.cell_text(cache, row, col) {
        None => String::new(),
        Some("") => text.accessible_empty.to_owned(),
        Some(value) => truncate_utf8(value, MAX_CELL_NAME_BYTES).to_owned(),
    };
    CellFacts {
        role,
        col_index,
        index_text,
        name,
    }
}

/// The name the grid itself carries for its active cell, which a screen
/// reader speaks when the keyboard moves it: "Row 5; Column 3: value", in
/// the same words as the shared row names: the row's number in the file
/// and the column's number in the file.
#[must_use]
pub fn active_cell_name(
    cache: &ImmutableRowCache,
    row: u64,
    col: usize,
    view: &ColumnView,
) -> String {
    let text = strings();
    let (row_before, row_after) = around(text.accessible_row, "row");
    let mut name = format!("{row_before}{}{row_after}", file_row_number(cache, row));
    if col > 0
        && let Some(file_column) = view.file_column(col)
    {
        let (col_before, col_after) = around(text.accessible_column, "number");
        name.push_str(col_before);
        name.push_str(&file_column.to_string());
        name.push_str(col_after);
        name.push_str(&cell_facts(cache, row, col, view).name);
    }
    name
}

/// The rows and columns that get accessible objects: the ones the window
/// shows now.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AccessibleSpan {
    pub rows: Range<u64>,
    pub cols: Range<usize>,
}

impl AccessibleSpan {
    /// The span for the inclusive visible rows and the visible columns.
    #[must_use]
    pub fn new(visible_rows: Option<(u64, u64)>, visible_cols: Option<Range<usize>>) -> Self {
        match (visible_rows, visible_cols) {
            (Some((first, last)), Some(cols)) if first <= last && !cols.is_empty() => Self {
                rows: first..last.saturating_add(1),
                cols,
            },
            _ => Self::default(),
        }
    }

    /// The number of row objects.
    #[must_use]
    pub fn row_slots(&self) -> usize {
        usize::try_from(self.rows.end - self.rows.start).unwrap_or(usize::MAX)
    }

    /// The number of cell objects in each row.
    #[must_use]
    pub fn col_slots(&self) -> usize {
        self.cols.len()
    }

    /// The role of each cell in a row, left to right: the row number
    /// column is a row header, the others are grid cells.
    #[must_use]
    pub fn cell_roles(&self) -> Vec<CellRole> {
        self.cols
            .clone()
            .map(|col| {
                if col == 0 {
                    CellRole::RowHeader
                } else {
                    CellRole::GridCell
                }
            })
            .collect()
    }
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use leanrows_shell::columns::HiddenColumns;
    use leanrows_shell::document_engine::UiColumnLayout;
    use leanrows_shell::{CachedRow, DisplayCell, ImmutableRowCache};

    use crate::column_view::ColumnView;

    use super::{
        AccessibleSpan, CellRole, GridFacts, MAX_CELL_NAME_BYTES, active_cell_name, cell_facts,
        grid_facts, relation_int, row_facts,
    };

    fn cache() -> ImmutableRowCache {
        let cells = ["5", "alpha", "", "omega"]
            .iter()
            .map(|text| DisplayCell::new_utf8(text))
            .collect();
        ImmutableRowCache::new(vec![CachedRow::new(4, cells)])
    }

    fn view(data_columns: u8, hidden: &[usize]) -> ColumnView {
        let mut set = HiddenColumns::NONE;
        for column in hidden {
            assert!(set.hide(*column, data_columns));
        }
        ColumnView::new(UiColumnLayout::fields(data_columns), set, None)
    }

    #[test]
    fn counts_past_the_int_range_are_reported_as_its_maximum() {
        assert_eq!(relation_int(0), 0);
        assert_eq!(relation_int(10_000_000), 10_000_000);
        assert_eq!(relation_int(2_147_483_647), i32::MAX);
        assert_eq!(relation_int(2_147_483_648), i32::MAX);
        assert_eq!(relation_int(u64::MAX), i32::MAX);
    }

    #[test]
    fn the_table_size_counts_every_row_and_the_data_columns() {
        assert_eq!(
            grid_facts(10_000_000, 65),
            GridFacts {
                row_count: 10_000_000,
                col_count: 64
            }
        );
        assert_eq!(
            grid_facts(0, 0),
            GridFacts {
                row_count: 0,
                col_count: 0
            }
        );
    }

    #[test]
    fn a_row_is_named_by_the_shared_row_name_and_counted_from_one() {
        let cache = cache();
        let facts = row_facts(&cache, 4);
        assert_eq!(facts.row_index, 5);
        assert_eq!(facts.index_text, "5");
        let shared = cache.accessible_name(4).map(|name| {
            let units = name.as_utf16();
            String::from_utf16_lossy(&units[..units.len() - 1])
        });
        assert_eq!(Some(facts.name.clone()), shared);
        assert!(facts.name.starts_with("Row 5;"), "{}", facts.name);
    }

    #[test]
    fn a_row_not_yet_sent_is_named_by_its_number_alone() {
        let facts = row_facts(&cache(), 9);
        assert_eq!(facts.name, "Row 10");
        assert_eq!(facts.row_index, 10);
    }

    #[test]
    fn the_row_number_column_is_a_row_header_without_a_data_column_number() {
        let facts = cell_facts(&cache(), 4, 0, &view(3, &[]));
        assert_eq!(facts.role, CellRole::RowHeader);
        assert_eq!(facts.col_index, None);
        assert_eq!(facts.index_text, "Row");
        assert_eq!(facts.name, "5");
    }

    #[test]
    fn data_cells_keep_the_column_number_the_header_shows() {
        let cache = cache();
        let all = view(3, &[]);
        let third = cell_facts(&cache, 4, 3, &all);
        assert_eq!(third.role, CellRole::GridCell);
        assert_eq!(third.col_index, Some(3));
        assert_eq!(third.index_text, "Column 3");
        assert_eq!(third.name, "omega");
        assert_eq!(cell_facts(&cache, 4, 2, &all).name, "(empty)");
        assert_eq!(cell_facts(&cache, 7, 2, &all).name, "");
        // Column 2 hidden: grid column 2 is the second shown column and
        // keeps the title and the text of file column 3.
        let hidden = cell_facts(&cache, 4, 2, &view(3, &[2]));
        assert_eq!(hidden.col_index, Some(2));
        assert_eq!(hidden.index_text, "Column 3");
        assert_eq!(hidden.name, "omega");
        assert_eq!(
            active_cell_name(&cache, 4, 2, &view(3, &[2])),
            "Row 5; Column 3: omega"
        );
    }

    #[test]
    fn a_sorted_row_keeps_its_number_in_the_file_at_its_new_position() {
        let cells = ["9", "late"]
            .iter()
            .map(|text| DisplayCell::new_utf8(text))
            .collect();
        let cache = ImmutableRowCache::new(vec![CachedRow::new_at_rank(0, 8, cells)]);
        let facts = row_facts(&cache, 0);
        assert_eq!(facts.row_index, 1);
        assert_eq!(facts.index_text, "9");
        assert!(facts.name.starts_with("Row 9;"), "{}", facts.name);
        assert_eq!(
            active_cell_name(&cache, 0, 1, &view(1, &[])),
            "Row 9; Column 1: late"
        );
        assert_eq!(active_cell_name(&cache, 0, 0, &view(1, &[])), "Row 9");
    }

    #[test]
    fn long_cell_names_are_cut_on_a_character_boundary() {
        // One ASCII byte, then two-byte characters: the limit falls inside
        // a character, so the name stops one byte short of it.
        let long = format!("a{}", "é".repeat(MAX_CELL_NAME_BYTES));
        let cells = vec![DisplayCell::new_utf8("1"), DisplayCell::new_utf8(&long)];
        let cache = ImmutableRowCache::new(vec![CachedRow::new(0, cells)]);
        let name = cell_facts(&cache, 0, 1, &view(1, &[])).name;
        assert_eq!(name.len(), MAX_CELL_NAME_BYTES - 1);
        assert!(long.starts_with(&name));
        let fits = "b".repeat(MAX_CELL_NAME_BYTES);
        let cells = vec![DisplayCell::new_utf8("1"), DisplayCell::new_utf8(&fits)];
        let cache = ImmutableRowCache::new(vec![CachedRow::new(0, cells)]);
        assert_eq!(cell_facts(&cache, 0, 1, &view(1, &[])).name, fits);
    }

    #[test]
    fn the_active_cell_name_uses_the_shared_row_and_column_words() {
        let cache = cache();
        let all = view(3, &[]);
        assert_eq!(
            active_cell_name(&cache, 4, 1, &all),
            "Row 5; Column 1: alpha"
        );
        assert_eq!(
            active_cell_name(&cache, 4, 2, &all),
            "Row 5; Column 2: (empty)"
        );
        assert_eq!(active_cell_name(&cache, 4, 0, &all), "Row 5");
    }

    #[test]
    fn only_the_shown_rows_and_columns_get_objects() {
        let span = AccessibleSpan::new(Some((10, 39)), Some(0..9));
        assert_eq!(span.rows, 10..40);
        assert_eq!(span.row_slots(), 30);
        assert_eq!(span.col_slots(), 9);
        assert_eq!(AccessibleSpan::new(None, Some(0..9)).row_slots(), 0);
        assert_eq!(AccessibleSpan::new(None, None), AccessibleSpan::default());
        assert_eq!(AccessibleSpan::new(Some((5, 2)), Some(0..9)).row_slots(), 0);
        let no_columns = AccessibleSpan::new(Some((0, 0)), Some(0..0));
        assert_eq!((no_columns.row_slots(), no_columns.col_slots()), (0, 0));
    }

    #[test]
    fn the_row_header_is_first_only_while_column_0_is_shown() {
        let at_left = AccessibleSpan::new(Some((0, 1)), Some(0..3));
        assert_eq!(
            at_left.cell_roles(),
            [CellRole::RowHeader, CellRole::GridCell, CellRole::GridCell]
        );
        let scrolled = AccessibleSpan::new(Some((0, 1)), Some(5..8));
        assert_eq!(scrolled.cell_roles(), [CellRole::GridCell; 3]);
    }
}
