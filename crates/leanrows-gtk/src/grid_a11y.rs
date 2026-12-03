//! What the grid tells a screen reader, worked out without GTK so the rules
//! are tested on every target.
//!
//! The grid gives an accessible object only to the rows and cells the
//! window shows, so their number is bounded by the window size and not by
//! the file. Each object carries its role, its name, its one-based position
//! and the size of the table, as GTK's accessible relations expect.
//!
//! Column 0 of the grid is the row number. It is a row header, and the
//! data columns keep the numbers the column headers show, so "Column 3" is
//! column 3 of the file's columns.

use std::ops::Range;

use leanrows_shell::ImmutableRowCache;
use leanrows_shell::localization::{around, fill, strings};

/// The longest cell value, in bytes, put into a cell's accessible name.
pub const MAX_CELL_NAME_BYTES: usize = 256;

/// `value` as the `int` GTK's accessible relations take: counts and
/// one-based positions past `i32::MAX` are reported as `i32::MAX`.
#[must_use]
pub fn relation_int(value: u64) -> i32 {
    unimplemented!()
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
    unimplemented!()
}

/// One visible row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowFacts {
    /// The one-based row number.
    pub row_index: i32,
    /// The row number as text, as the row number column shows it.
    pub index_text: String,
    /// The shared row name ("Row 5; Column 1: ..."), or "Row 5" while the
    /// worker has not sent the row yet.
    pub name: String,
}

/// The facts for row `row` (zero-based) from `cache`.
#[must_use]
pub fn row_facts(cache: &ImmutableRowCache, row: u64) -> RowFacts {
    unimplemented!()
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
    /// The one-based data column number; `None` for the row number column.
    pub col_index: Option<i32>,
    /// The column's header text ("Row" or "Column 3") in the language shown.
    pub index_text: String,
    /// The cell's text, cut at [`MAX_CELL_NAME_BYTES`]; "(empty)" for an
    /// empty cell and nothing while the worker has not sent the row.
    pub name: String,
}

/// The facts for the cell at grid column `col` of row `row`.
#[must_use]
pub fn cell_facts(cache: &ImmutableRowCache, row: u64, col: usize) -> CellFacts {
    unimplemented!()
}

/// The name the grid itself carries for its active cell, which a screen
/// reader speaks when the keyboard moves it: "Row 5; Column 3: value", in
/// the same words as the shared row names.
#[must_use]
pub fn active_cell_name(cache: &ImmutableRowCache, row: u64, col: usize) -> String {
    unimplemented!()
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
        unimplemented!()
    }

    /// The number of row objects.
    #[must_use]
    pub fn row_slots(&self) -> usize {
        unimplemented!()
    }

    /// The number of cell objects in each row.
    #[must_use]
    pub fn col_slots(&self) -> usize {
        unimplemented!()
    }

    /// The role of each cell in a row, left to right: the row number
    /// column is a row header, the others are grid cells.
    #[must_use]
    pub fn cell_roles(&self) -> Vec<CellRole> {
        unimplemented!()
    }
}

#[cfg(test)]
mod tests {
    use leanrows_shell::{CachedRow, DisplayCell, ImmutableRowCache};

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
        let facts = cell_facts(&cache(), 4, 0);
        assert_eq!(facts.role, CellRole::RowHeader);
        assert_eq!(facts.col_index, None);
        assert_eq!(facts.index_text, "Row");
        assert_eq!(facts.name, "5");
    }

    #[test]
    fn data_cells_keep_the_column_number_the_header_shows() {
        let cache = cache();
        let third = cell_facts(&cache, 4, 3);
        assert_eq!(third.role, CellRole::GridCell);
        assert_eq!(third.col_index, Some(3));
        assert_eq!(third.index_text, "Column 3");
        assert_eq!(third.name, "omega");
        assert_eq!(cell_facts(&cache, 4, 2).name, "(empty)");
        assert_eq!(cell_facts(&cache, 7, 2).name, "");
    }

    #[test]
    fn long_cell_names_are_cut_on_a_character_boundary() {
        let long = "é".repeat(MAX_CELL_NAME_BYTES);
        let cells = vec![DisplayCell::new_utf8("1"), DisplayCell::new_utf8(&long)];
        let cache = ImmutableRowCache::new(vec![CachedRow::new(0, cells)]);
        let name = cell_facts(&cache, 0, 1).name;
        assert_eq!(name.len(), MAX_CELL_NAME_BYTES);
        assert!(long.starts_with(&name));
    }

    #[test]
    fn the_active_cell_name_uses_the_shared_row_and_column_words() {
        let cache = cache();
        assert_eq!(active_cell_name(&cache, 4, 1), "Row 5; Column 1: alpha");
        assert_eq!(active_cell_name(&cache, 4, 2), "Row 5; Column 2: (empty)");
        assert_eq!(active_cell_name(&cache, 4, 0), "Row 5");
    }

    #[test]
    fn only_the_shown_rows_and_columns_get_objects() {
        let span = AccessibleSpan::new(Some((10, 39)), Some(0..9));
        assert_eq!(span.rows, 10..40);
        assert_eq!(span.row_slots(), 30);
        assert_eq!(span.col_slots(), 9);
        assert_eq!(AccessibleSpan::new(None, Some(0..9)).row_slots(), 0);
        assert_eq!(AccessibleSpan::new(Some((3, 2)), Some(0..9)).row_slots(), 0);
        assert_eq!(AccessibleSpan::new(Some((0, 0)), Some(0..0)).col_slots(), 0);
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
