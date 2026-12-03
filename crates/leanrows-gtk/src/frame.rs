//! What one drawn frame showed, and the questions the smoke and measure
//! modes ask about it. Kept free of GTK so the rules are tested on every
//! target.

/// The row number and the first data cell of a row: the least a frame must
/// draw for the rows to count as shown.
pub const ROW_NUMBER_AND_FIRST_CELL: u64 = 0b11;

/// What the last frame drew, for the smoke and measure modes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FrameRecord {
    /// Frames drawn so far; this record describes the latest one.
    pub frames: u64,
    /// Visible rows of the frame, inclusive.
    pub first_row: u64,
    pub last_row: u64,
    /// The highest row whose cells came from the cache in this frame.
    pub last_cached_row: Option<u64>,
    /// The highest column drawn with a cached cell in this frame.
    pub last_cached_column: Option<usize>,
    /// Columns 0 to 63 of row 0 drawn from the cache, one bit each, in this
    /// frame.
    pub row_zero_columns: u64,
    /// The colour the frame's cell text was drawn in.
    pub text_rgba: [u32; 4],
    /// Whether the frame was drawn with the high contrast palette.
    pub high_contrast: bool,
    /// The colour the frame's body grid lines were drawn in.
    pub grid_line_rgba: [u32; 4],
    /// The colour of the active cell's border, when the frame drew it.
    pub active_border_rgba: Option<[u32; 4]>,
}

impl FrameRecord {
    /// Records a cell drawn from the cache.
    pub fn record_cached_cell(&mut self, row: u64, col: usize) {
        self.last_cached_row = Some(self.last_cached_row.map_or(row, |last| last.max(row)));
        self.last_cached_column = Some(self.last_cached_column.map_or(col, |last| last.max(col)));
        if row == 0 && col < 64 {
            self.row_zero_columns |= 1_u64 << col;
        }
    }

    /// Whether every column in the `required` mask of row 0 was drawn from
    /// the cache.
    #[must_use]
    pub const fn shows_row_zero_columns(&self, required: u64) -> bool {
        self.row_zero_columns & required == required
    }

    /// Whether row 0's number and first cell were drawn from the cache.
    #[must_use]
    pub const fn shows_first_rows(&self) -> bool {
        self.shows_row_zero_columns(ROW_NUMBER_AND_FIRST_CELL)
    }

    /// Whether the last of `total_rows` rows is visible and was drawn with
    /// its cells, not as an empty row waiting for the worker.
    #[must_use]
    pub fn shows_last_row(&self, total_rows: u64) -> bool {
        let Some(last) = total_rows.checked_sub(1) else {
            return false;
        };
        self.last_row == last && self.last_cached_row == Some(last)
    }

    /// Whether the last of `total_columns` columns was drawn with a cell.
    #[must_use]
    pub fn shows_last_column(&self, total_columns: usize) -> bool {
        total_columns
            .checked_sub(1)
            .is_some_and(|last| self.last_cached_column == Some(last))
    }

    /// Whether the frame is back at the top with row 0 drawn.
    #[must_use]
    pub const fn shows_top(&self) -> bool {
        self.first_row == 0 && self.shows_first_rows()
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameRecord, ROW_NUMBER_AND_FIRST_CELL};

    fn drawn(cells: &[(u64, usize)]) -> FrameRecord {
        let mut frame = FrameRecord::default();
        for &(row, col) in cells {
            frame.record_cached_cell(row, col);
        }
        frame
    }

    #[test]
    fn cached_cells_raise_the_highest_row_and_column_and_mark_row_zero() {
        let frame = drawn(&[(0, 0), (0, 2), (5, 1), (3, 7)]);
        assert_eq!(frame.last_cached_row, Some(5));
        assert_eq!(frame.last_cached_column, Some(7));
        assert_eq!(frame.row_zero_columns, 0b101);
        // Column 63 is the last bit; column 64 has none.
        assert_eq!(drawn(&[(0, 63), (0, 64)]).row_zero_columns, 1 << 63);
        assert_eq!(drawn(&[(1, 0)]).row_zero_columns, 0);
    }

    #[test]
    fn row_zero_needs_every_required_column() {
        assert_eq!(ROW_NUMBER_AND_FIRST_CELL, 0b11);
        assert!(drawn(&[(0, 0), (0, 1), (0, 2)]).shows_row_zero_columns(0b111));
        assert!(!drawn(&[(0, 0), (0, 1)]).shows_row_zero_columns(0b111));
        assert!(!drawn(&[(0, 1), (0, 2)]).shows_row_zero_columns(0b111));
        assert!(drawn(&[(0, 0), (0, 1)]).shows_first_rows());
        assert!(!drawn(&[(0, 0)]).shows_first_rows());
        assert!(!drawn(&[(0, 1)]).shows_first_rows());
    }

    #[test]
    fn the_last_row_must_be_visible_and_drawn_from_the_cache() {
        let mut frame = drawn(&[(99, 0)]);
        frame.last_row = 99;
        assert!(frame.shows_last_row(100));
        assert!(!frame.shows_last_row(101));
        assert!(!frame.shows_last_row(0));
        // Visible but still empty: the worker's rows have not arrived.
        let mut empty = drawn(&[(98, 0)]);
        empty.last_row = 99;
        assert!(!empty.shows_last_row(100));
        // Cached but not visible.
        let mut hidden = drawn(&[(99, 0)]);
        hidden.last_row = 98;
        assert!(!hidden.shows_last_row(100));
    }

    #[test]
    fn the_last_column_must_be_drawn_with_a_cell() {
        assert!(drawn(&[(0, 63)]).shows_last_column(64));
        assert!(!drawn(&[(0, 62)]).shows_last_column(64));
        assert!(!drawn(&[(0, 0)]).shows_last_column(0));
        assert!(drawn(&[(0, 0)]).shows_last_column(1));
    }

    #[test]
    fn the_top_needs_row_zero_first_and_drawn() {
        let top = drawn(&[(0, 0), (0, 1)]);
        assert!(top.shows_top());
        let mut scrolled = top;
        scrolled.first_row = 1;
        assert!(!scrolled.shows_top());
        assert!(!drawn(&[(0, 0)]).shows_top());
    }
}
