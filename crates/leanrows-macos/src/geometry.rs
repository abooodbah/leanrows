//! Row and column geometry of the macOS grid.
//!
//! The grid is one view the size of the window. It never makes a view as tall
//! as the file: the scroll position is a fractional top row, so ten million
//! rows cost the same to lay out as ten. Row height follows the font, as in
//! the GTK grid (`leanrows-gtk/src/grid_layout.rs`), and every row is the
//! same height.

use std::ops::Range;

/// The smallest row height, in points.
pub const MIN_ROW_HEIGHT: f64 = 22.0;
/// Space above and below the text in a row, in points, together.
pub const ROW_PADDING_Y: f64 = 8.0;
/// Space left of the text in a cell, in points.
pub const CELL_PADDING_X: f64 = 6.0;
/// The width of a data column, in points.
pub const DATA_COLUMN_WIDTH: f64 = 120.0;

/// The rows a body of a given height shows: `first..=last`, with the first
/// row drawn `offset` points above the top of the body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisibleRows {
    pub first: u64,
    pub last: u64,
    pub offset: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    rows: u64,
    /// Data columns, not counting the row-number column.
    data_columns: usize,
    row_height: f64,
    row_number_width: f64,
}

impl Geometry {
    /// `ascent` and `descent` are the font's, in points.
    #[must_use]
    pub fn new(rows: u64, data_columns: usize, ascent: f64, descent: f64) -> Self {
        Self {
            rows,
            data_columns,
            row_height: row_height(ascent, descent),
            row_number_width: row_number_width(rows),
        }
    }

    #[must_use]
    pub const fn rows(&self) -> u64 {
        self.rows
    }

    #[must_use]
    pub const fn data_columns(&self) -> usize {
        self.data_columns
    }

    #[must_use]
    pub const fn row_height(&self) -> f64 {
        self.row_height
    }

    /// Rows that fit in `body_height` points, counting a partly shown row.
    #[must_use]
    pub fn page_rows(&self, body_height: f64) -> f64 {
        (body_height.max(0.0) / self.row_height).max(1.0)
    }

    /// The largest top row: the last row then sits at the bottom of the body.
    #[must_use]
    pub fn max_top(&self, body_height: f64) -> f64 {
        (u64_to_f64(self.rows) - self.page_rows(body_height).floor()).max(0.0)
    }

    /// `top` kept between the first row and [`Self::max_top`].
    #[must_use]
    pub fn clamp_top(&self, top: f64, body_height: f64) -> f64 {
        if top.is_finite() {
            top.clamp(0.0, self.max_top(body_height))
        } else {
            0.0
        }
    }

    /// The rows shown when the body starts at fractional row `top`.
    #[must_use]
    pub fn visible_rows(&self, top: f64, body_height: f64) -> Option<VisibleRows> {
        if self.rows == 0 || body_height <= 0.0 {
            return None;
        }
        let top = self.clamp_top(top, body_height);
        let first = f64_to_u64(top.floor()).min(self.rows - 1);
        let offset = (top - top.floor()) * self.row_height;
        let shown = f64_to_u64(((body_height + offset) / self.row_height).ceil()).max(1);
        let last = first.saturating_add(shown - 1).min(self.rows - 1);
        Some(VisibleRows {
            first,
            last,
            offset,
        })
    }

    /// The left edge and width of column `column`; column 0 holds row numbers.
    #[must_use]
    pub fn column_bounds(&self, column: usize) -> Option<(f64, f64)> {
        if column == 0 {
            return Some((0.0, self.row_number_width));
        }
        if column > self.data_columns {
            return None;
        }
        let before = usize_to_f64(column - 1) * DATA_COLUMN_WIDTH;
        Some((self.row_number_width + before, DATA_COLUMN_WIDTH))
    }

    /// The width of every column together.
    #[must_use]
    pub fn total_width(&self) -> f64 {
        self.row_number_width + usize_to_f64(self.data_columns) * DATA_COLUMN_WIDTH
    }

    /// The data columns that `width` points show, starting `left` points
    /// into the columns. The row-number column is always shown.
    #[must_use]
    pub fn visible_data_columns(&self, left: f64, width: f64) -> Range<usize> {
        if self.data_columns == 0 {
            return 1..1;
        }
        let start = (left.max(0.0) / DATA_COLUMN_WIDTH).floor();
        let end =
            ((left.max(0.0) + (width - self.row_number_width).max(0.0)) / DATA_COLUMN_WIDTH).ceil();
        let first = f64_to_usize(start).min(self.data_columns - 1) + 1;
        let last = f64_to_usize(end).clamp(1, self.data_columns) + 1;
        first..last.max(first + 1)
    }

    /// The grid column under `x` points from the left edge, with the data
    /// columns scrolled `left` points; column 0 holds row numbers.
    #[must_use]
    pub fn column_at(&self, x: f64, left: f64) -> Option<usize> {
        if x < 0.0 {
            return None;
        }
        if x < self.row_number_width {
            return Some(0);
        }
        let column =
            f64_to_usize(((x - self.row_number_width + left.max(0.0)) / DATA_COLUMN_WIDTH).floor())
                + 1;
        (column <= self.data_columns).then_some(column)
    }

    /// The top row that puts `row` at the top of the body, kept in range.
    #[must_use]
    pub fn top_for_row(&self, row: u64, body_height: f64) -> f64 {
        self.clamp_top(u64_to_f64(row), body_height)
    }
}

/// Text height plus padding, never below [`MIN_ROW_HEIGHT`], in whole points.
#[must_use]
pub fn row_height(ascent: f64, descent: f64) -> f64 {
    let text = ascent.abs() + descent.abs();
    (text + ROW_PADDING_Y).ceil().max(MIN_ROW_HEIGHT)
}

/// Wide enough for the largest row number, as in the GTK grid.
#[must_use]
pub fn row_number_width(rows: u64) -> f64 {
    let digits = rows.max(1).ilog10() + 1;
    (f64::from(digits.clamp(4, 12)) * 9.0 + 24.0).clamp(64.0, 140.0)
}

/// The header text: "Row", then "Column 1", "Column 2", and so on.
#[must_use]
pub fn column_title(column: usize) -> String {
    if column == 0 {
        "Row".to_owned()
    } else {
        format!("Column {column}")
    }
}

#[allow(clippy::cast_precision_loss, reason = "row counts stay far below 2^53")]
const fn u64_to_f64(value: u64) -> f64 {
    value as f64
}

#[allow(clippy::cast_precision_loss, reason = "column counts are at most 64")]
const fn usize_to_f64(value: usize) -> f64 {
    value as f64
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is finite, not negative and checked against u64::MAX"
)]
pub(crate) fn f64_to_u64(value: f64) -> u64 {
    if !value.is_finite() || value <= 0.0 {
        0
    } else if value >= u64_to_f64(u64::MAX) {
        u64::MAX
    } else {
        value as u64
    }
}

fn f64_to_usize(value: f64) -> usize {
    usize::try_from(f64_to_u64(value)).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::{
        DATA_COLUMN_WIDTH, Geometry, MIN_ROW_HEIGHT, VisibleRows, column_title, row_height,
        row_number_width,
    };

    const TEN_MILLION: u64 = 10_000_000;

    fn grid(rows: u64, columns: usize) -> Geometry {
        // 13-point text: rows are 22 points high.
        Geometry::new(rows, columns, 10.0, 3.0)
    }

    #[test]
    fn rows_follow_the_font_and_never_get_smaller_than_the_minimum() {
        assert!((row_height(10.0, 3.0) - MIN_ROW_HEIGHT).abs() < f64::EPSILON);
        assert!((row_height(20.0, 6.0) - 34.0).abs() < f64::EPSILON);
        assert!((row_height(20.2, -6.1) - 35.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_first_page_shows_the_first_rows() {
        let geometry = grid(TEN_MILLION, 2);
        assert_eq!(
            geometry.visible_rows(0.0, 440.0),
            Some(VisibleRows {
                first: 0,
                last: 19,
                offset: 0.0
            })
        );
    }

    #[test]
    fn a_fractional_top_shows_one_more_partial_row() {
        let geometry = grid(TEN_MILLION, 2);
        let rows = geometry.visible_rows(1.5, 440.0).unwrap_or(VisibleRows {
            first: 0,
            last: 0,
            offset: 0.0,
        });
        assert_eq!((rows.first, rows.last), (1, 21));
        assert!((rows.offset - 11.0).abs() < 1e-9);
    }

    #[test]
    fn the_last_rows_of_ten_million_sit_at_the_bottom() {
        let geometry = grid(TEN_MILLION, 2);
        let top = geometry.top_for_row(u64::MAX, 440.0);
        assert!((top - 9_999_980.0).abs() < f64::EPSILON);
        let rows = geometry.visible_rows(top, 440.0);
        assert_eq!(
            rows.map(|r| (r.first, r.last)),
            Some((9_999_980, 9_999_999))
        );
        assert!((geometry.clamp_top(f64::NAN, 440.0)).abs() < f64::EPSILON);
        assert!((geometry.clamp_top(-5.0, 440.0)).abs() < f64::EPSILON);
    }

    #[test]
    fn short_files_and_empty_bodies() {
        let geometry = grid(3, 1);
        assert_eq!(geometry.visible_rows(0.0, 440.0).map(|r| r.last), Some(2));
        assert!((geometry.max_top(440.0)).abs() < f64::EPSILON);
        assert_eq!(grid(0, 1).visible_rows(0.0, 440.0), None);
        assert_eq!(geometry.visible_rows(0.0, 0.0), None);
    }

    #[test]
    fn columns_start_after_the_row_numbers() {
        let geometry = grid(TEN_MILLION, 64);
        let numbers = row_number_width(TEN_MILLION);
        assert_eq!(geometry.column_bounds(0), Some((0.0, numbers)));
        assert_eq!(
            geometry.column_bounds(1),
            Some((numbers, DATA_COLUMN_WIDTH))
        );
        assert_eq!(geometry.column_bounds(65), None);
        assert_eq!(geometry.visible_data_columns(0.0, numbers + 250.0), 1..4);
        assert_eq!(
            geometry.visible_data_columns(DATA_COLUMN_WIDTH * 63.0, 2_000.0),
            64..65
        );
        assert_eq!(grid(5, 0).visible_data_columns(0.0, 500.0), 1..1);
        assert!(
            (geometry.total_width() - (numbers + 64.0 * DATA_COLUMN_WIDTH)).abs() < f64::EPSILON
        );
    }

    #[test]
    fn a_click_finds_its_column_with_the_columns_scrolled_or_not() {
        let geometry = grid(TEN_MILLION, 3);
        let numbers = row_number_width(TEN_MILLION);
        assert_eq!(geometry.column_at(5.0, 0.0), Some(0));
        assert_eq!(geometry.column_at(numbers + 1.0, 0.0), Some(1));
        assert_eq!(
            geometry.column_at(numbers + DATA_COLUMN_WIDTH + 1.0, 0.0),
            Some(2)
        );
        assert_eq!(
            geometry.column_at(numbers + 1.0, DATA_COLUMN_WIDTH),
            Some(2)
        );
        assert_eq!(
            geometry.column_at(numbers + 3.0 * DATA_COLUMN_WIDTH + 1.0, 0.0),
            None
        );
        assert_eq!(geometry.column_at(-1.0, 0.0), None);
    }

    #[test]
    fn titles_name_the_row_and_each_column() {
        assert_eq!(column_title(0), "Row");
        assert_eq!(column_title(3), "Column 3");
    }
}
