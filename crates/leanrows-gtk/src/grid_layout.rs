//! Grid layout, hit testing, scroll offsets and keyboard steps for the GTK
//! grid widget. Nothing here uses GTK, so it builds and tests on every target.
//! Ported from the GTK grid spike.

use std::ops::Range;

use leanrows_shell::zoom::{DEFAULT_ZOOM, scale_by_zoom, scale_width};

/// Minimum height of each header or data row in device-independent pixels.
pub const MIN_ROW_HEIGHT: f32 = 22.0;

/// Extra vertical padding added to font ascent + descent when computing row height.
pub const ROW_PADDING_Y: f32 = 8.0;

/// Horizontal cell padding applied on both left and right edges.
pub const CELL_PADDING_X: f32 = 6.0;

/// Default width of each data column in pixels.
pub const DEFAULT_DATA_COL_WIDTH: f32 = 120.0;

/// The narrowest a column can be dragged, in pixels: wide enough to see and
/// to drag back.
pub const MIN_COL_WIDTH: f32 = 24.0;

/// How far from a divider in the header a press still takes hold of it.
pub const DIVIDER_GRAB: f32 = 4.0;

/// The column widths the reader set, by file column (0 for Row), so hiding
/// a column leaves the others theirs.
///
/// Each is kept with the zoom it was set at and always scaled from there,
/// so zooming out and back lands on the same width.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ColumnWidths {
    set: Vec<SetWidth>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SetWidth {
    column: usize,
    width: i32,
    zoom: u32,
}

impl ColumnWidths {
    /// Makes file column `column` `width` pixels wide at `zoom`, in whole
    /// pixels and at least [`MIN_COL_WIDTH`]. Returns whether that changed
    /// its set width.
    pub fn set(&mut self, column: usize, width: f32, zoom: u32) -> bool {
        if !width.is_finite() {
            return false;
        }
        #[allow(clippy::cast_possible_truncation)]
        let width = width.max(MIN_COL_WIDTH).round() as i32;
        let next = SetWidth {
            column,
            width,
            zoom,
        };
        match self.set.iter_mut().find(|set| set.column == column) {
            Some(set) if *set == next => false,
            Some(set) => {
                *set = next;
                true
            }
            None => {
                self.set.push(next);
                true
            }
        }
    }

    /// The width set for file column `column`, at `zoom`.
    #[allow(clippy::cast_precision_loss)]
    fn at(&self, column: usize, zoom: u32) -> Option<f32> {
        self.set
            .iter()
            .find(|set| set.column == column)
            .map(|set| scale_width(set.width, set.zoom, zoom) as f32)
    }
}

/// Visible row window computed from the vertical adjustment and viewport height.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisibleRows {
    /// Zero-based index of the first visible body row.
    pub first_row: u64,
    /// Zero-based index of the last visible body row (inclusive).
    pub last_row: u64,
    /// Sub-row vertical scroll remainder inside `first_row`, in pixels (`[0.0, row_height)`).
    pub subrow_offset_bits: u32,
}

impl VisibleRows {
    /// Returns the sub-row vertical offset in pixels as `f32`.
    #[must_use]
    pub const fn subrow_offset_px(self) -> f32 {
        f32::from_bits(self.subrow_offset_bits)
    }
}

/// Supported keyboard navigation actions for the virtual grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavKey {
    /// Move selection one row up.
    Up,
    /// Move selection one row down.
    Down,
    /// Move selection one column left.
    Left,
    /// Move selection one column right.
    Right,
    /// Move selection one visible page up.
    PageUp,
    /// Move selection one visible page down.
    PageDown,
    /// Jump to first column in the current row.
    Home,
    /// Jump to last column in the current row.
    End,
    /// Jump to top-left cell `(0, 0)`.
    CtrlHome,
    /// Jump to bottom-right cell `(last_row, last_col)`.
    CtrlEnd,
}

/// Virtual row and column geometry shared between painting, scrolling, and input handling.
#[derive(Clone, Debug)]
pub struct GridGeometry {
    total_rows: u64,
    total_cols: usize,
    row_height: f32,
    col_widths: Vec<f32>,
    col_offsets: Vec<f32>,
}

impl GridGeometry {
    /// Builds virtual grid geometry for `total_rows` rows and `total_cols` columns.
    #[must_use]
    pub fn new(total_rows: u64, total_cols: usize, raw_row_height: f32) -> Self {
        Self::with_zoom(total_rows, total_cols, raw_row_height, DEFAULT_ZOOM)
    }

    /// Like [`Self::new`], with the column widths at `zoom` percent, scaled
    /// from their widths at 100% by the shared zoom rule. The row height
    /// comes from the zoomed font, so it is not scaled here.
    #[must_use]
    pub fn with_zoom(total_rows: u64, total_cols: usize, raw_row_height: f32, zoom: u32) -> Self {
        let widths = ColumnWidths::default();
        Self::with_widths(total_rows, total_cols, raw_row_height, zoom, &widths, Some)
    }

    /// Like [`Self::with_zoom`], with the widths the reader set.
    /// `file_column` gives the file column a grid column shows.
    #[must_use]
    pub fn with_widths(
        total_rows: u64,
        total_cols: usize,
        raw_row_height: f32,
        zoom: u32,
        widths: &ColumnWidths,
        file_column: impl Fn(usize) -> Option<usize>,
    ) -> Self {
        let row_height = if raw_row_height.is_finite() {
            raw_row_height.clamp(MIN_ROW_HEIGHT, 96.0)
        } else {
            MIN_ROW_HEIGHT
        };

        let mut col_widths = Vec::with_capacity(total_cols);
        let mut col_offsets = Vec::with_capacity(total_cols.saturating_add(1));
        col_offsets.push(0.0);

        let mut running_x = 0.0_f32;
        for col_idx in 0..total_cols {
            let design = if col_idx == 0 {
                row_index_column_width(total_rows)
            } else {
                DEFAULT_DATA_COL_WIDTH
            };
            let width = file_column(col_idx)
                .and_then(|column| widths.at(column, zoom))
                .unwrap_or_else(|| zoomed_width(design, zoom));
            col_widths.push(width);
            running_x += width;
            col_offsets.push(running_x);
        }

        Self {
            total_rows,
            total_cols,
            row_height,
            col_widths,
            col_offsets,
        }
    }

    /// Computes a clamped row height (`>= MIN_ROW_HEIGHT`) from font ascent and descent in pixels.
    #[must_use]
    pub fn row_height_from_font(ascent_px: f32, descent_px: f32) -> f32 {
        let total = ascent_px.max(0.0) + descent_px.max(0.0) + ROW_PADDING_Y;
        if total.is_finite() {
            total.ceil().clamp(MIN_ROW_HEIGHT, 96.0)
        } else {
            MIN_ROW_HEIGHT
        }
    }

    /// Total logical rows.
    #[must_use]
    pub const fn row_count(&self) -> u64 {
        self.total_rows
    }

    /// Total displayed columns (including column `0` row numbers).
    #[must_use]
    pub const fn col_count(&self) -> usize {
        self.total_cols
    }

    /// Uniform height of the sticky header band and every body row, in pixels.
    #[must_use]
    pub const fn row_height(&self) -> f32 {
        self.row_height
    }

    /// Total pixel width summed across all columns.
    #[must_use]
    pub fn total_width(&self) -> f32 {
        self.col_offsets.last().copied().unwrap_or(0.0)
    }

    /// Returns `(x_start, width)` in virtual canvas coordinates for `col`.
    #[must_use]
    pub fn col_bounds(&self, col: usize) -> Option<(f32, f32)> {
        let x = *self.col_offsets.get(col)?;
        let width = *self.col_widths.get(col)?;
        Some((x, width))
    }

    /// Scrollable body height below the sticky column header band.
    #[must_use]
    pub fn body_height(&self, viewport_height: f32) -> f32 {
        if !viewport_height.is_finite() {
            return 0.0;
        }
        (viewport_height - self.row_height).max(0.0)
    }

    /// Number of visible rows fitting in the body viewport, used as `vadjustment` page size.
    #[must_use]
    pub fn visible_row_page_size(&self, viewport_height: f32) -> f64 {
        let body_h = self.body_height(viewport_height);
        if body_h <= 0.0 || self.row_height <= 0.0 {
            return 0.0;
        }
        f64::from(body_h) / f64::from(self.row_height)
    }

    /// Computes `[first_row ..= last_row]` intersecting the body viewport at vertical scroll `v_scroll`.
    #[must_use]
    pub fn visible_rows(&self, v_scroll: f64, viewport_height: f32) -> Option<VisibleRows> {
        let body_h = self.body_height(viewport_height);
        if self.total_rows == 0 || body_h <= 0.0 {
            return None;
        }

        let last_valid_row = self.total_rows - 1;
        let max_v = u64_to_f64_exact_or_saturating(last_valid_row);
        let clamped_v = if v_scroll.is_finite() {
            v_scroll.clamp(0.0, max_v)
        } else {
            0.0
        };

        let first_f = clamped_v.floor();
        let first_row = f64_to_u64_saturating(first_f).min(last_valid_row);
        let subrow_px = f64_to_f32_nonneg((clamped_v - first_f) * f64::from(self.row_height));

        let span_px = f64::from(body_h) + f64::from(subrow_px);
        let rows_needed =
            f64_to_u64_saturating((span_px / f64::from(self.row_height)).ceil()).max(1);
        let last_row = first_row
            .saturating_add(rows_needed.saturating_sub(1))
            .min(last_valid_row);

        Some(VisibleRows {
            first_row,
            last_row,
            subrow_offset_bits: subrow_px.to_bits(),
        })
    }

    /// Computes the half-open range of columns intersecting `[h_scroll, h_scroll + viewport_width)`.
    #[must_use]
    pub fn visible_cols(&self, h_scroll: f64, viewport_width: f32) -> Option<Range<usize>> {
        if self.total_cols == 0 || !viewport_width.is_finite() || viewport_width <= 0.0 {
            return None;
        }
        let max_w = self.total_width();
        let left = if h_scroll.is_finite() {
            f64_to_f32_nonneg(h_scroll).clamp(0.0, max_w)
        } else {
            0.0
        };
        let right = (left + viewport_width).min(max_w);
        if left >= right {
            return None;
        }

        let first_col = self.col_offsets[1..].partition_point(|&end| end <= left);
        if first_col >= self.total_cols {
            return None;
        }
        let end_col = self.col_offsets[..self.total_cols].partition_point(|&start| start < right);
        (first_col < end_col).then_some(first_col..end_col)
    }

    /// Resolves a widget-local click `(x, y)` inside the body area to `(row, col)`.
    #[must_use]
    pub fn hit_test_cell(
        &self,
        x: f32,
        y: f32,
        h_scroll: f64,
        v_scroll: f64,
        viewport_height: f32,
    ) -> Option<(u64, usize)> {
        if self.total_rows == 0 || self.total_cols == 0 {
            return None;
        }
        if !x.is_finite()
            || !y.is_finite()
            || y < self.row_height
            || y >= viewport_height
            || x < 0.0
        {
            return None;
        }

        let canvas_x = x + f64_to_f32_nonneg(if h_scroll.is_finite() { h_scroll } else { 0.0 });
        let col = self.col_offsets[1..].partition_point(|&end| end <= canvas_x);
        if col >= self.total_cols {
            return None;
        }

        let rel_rows = f64::from((y - self.row_height) / self.row_height);
        let abs_row = (if v_scroll.is_finite() {
            v_scroll.max(0.0)
        } else {
            0.0
        }) + rel_rows;
        let row = f64_to_u64_saturating(abs_row.floor());
        (row < self.total_rows).then_some((row, col))
    }

    /// The column whose header band holds `(x, y)` in the viewport, with
    /// the view scrolled `h_scroll` pixels to the right.
    #[must_use]
    pub fn hit_test_header(&self, x: f32, y: f32, h_scroll: f32) -> Option<usize> {
        if self.total_cols == 0
            || !x.is_finite()
            || !y.is_finite()
            || !h_scroll.is_finite()
            || x < 0.0
            || y < 0.0
            || y >= self.row_height
        {
            return None;
        }
        let canvas_x = x + h_scroll.max(0.0);
        let col = self.col_offsets[1..].partition_point(|&end| end <= canvas_x);
        (col < self.total_cols).then_some(col)
    }

    /// The column whose right edge is within [`DIVIDER_GRAB`] of `(x, y)`
    /// in the header band, with the view scrolled `h_scroll` pixels to the
    /// right.
    #[must_use]
    pub fn hit_test_divider(&self, x: f32, y: f32, h_scroll: f32) -> Option<usize> {
        if self.total_cols == 0
            || !x.is_finite()
            || !y.is_finite()
            || !h_scroll.is_finite()
            || x < 0.0
            || y < 0.0
            || y >= self.row_height
        {
            return None;
        }
        let canvas_x = x + h_scroll.max(0.0);
        let edges = &self.col_offsets[1..];
        let after = edges.partition_point(|&edge| edge < canvas_x);
        let distance = |col: usize| edges.get(col).map(|edge| (edge - canvas_x).abs());
        [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|col| distance(col).map(|far| (col, far)))
            .filter(|(_, far)| *far <= DIVIDER_GRAB)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(col, _)| col)
    }

    /// Computes the updated `(active_row, active_col)` after handling `key`.
    #[must_use]
    pub fn step_selection(
        &self,
        active_row: u64,
        active_col: usize,
        key: NavKey,
        page_rows: u64,
    ) -> (u64, usize) {
        if self.total_rows == 0 || self.total_cols == 0 {
            return (0, 0);
        }
        let max_row = self.total_rows - 1;
        let max_col = self.total_cols - 1;
        let row = active_row.min(max_row);
        let col = active_col.min(max_col);
        let page = page_rows.max(1);

        match key {
            NavKey::Up => (row.saturating_sub(1), col),
            NavKey::Down => (row.saturating_add(1).min(max_row), col),
            NavKey::Left => (row, col.saturating_sub(1)),
            NavKey::Right => (row, col.saturating_add(1).min(max_col)),
            NavKey::PageUp => (row.saturating_sub(page), col),
            NavKey::PageDown => (row.saturating_add(page).min(max_row), col),
            NavKey::Home => (row, 0),
            NavKey::End => (row, max_col),
            NavKey::CtrlHome => (0, 0),
            NavKey::CtrlEnd => (max_row, max_col),
        }
    }

    /// Computes minimal `(new_v_scroll, new_h_scroll)` keeping `(active_row, active_col)` visible.
    #[must_use]
    pub fn adjust_scroll_for_selection(
        &self,
        active_row: u64,
        active_col: usize,
        v_scroll: f64,
        h_scroll: f64,
        viewport_width: f32,
        viewport_height: f32,
    ) -> (f64, f64) {
        let mut next_v = if v_scroll.is_finite() {
            v_scroll.max(0.0)
        } else {
            0.0
        };
        let mut next_h = if h_scroll.is_finite() {
            h_scroll.max(0.0)
        } else {
            0.0
        };

        if self.total_rows > 0 {
            let row = active_row.min(self.total_rows - 1);
            let page_rows = self.visible_row_page_size(viewport_height).max(1.0);
            let row_f = u64_to_f64_exact_or_saturating(row);
            let max_v = (u64_to_f64_exact_or_saturating(self.total_rows) - page_rows).max(0.0);

            if row_f < next_v {
                next_v = row_f;
            } else if row_f + 1.0 > next_v + page_rows {
                next_v = (row_f + 1.0 - page_rows).clamp(0.0, max_v);
            }
            next_v = next_v.clamp(0.0, max_v);
        }

        if let Some((col_x, col_w)) = self.col_bounds(active_col)
            && viewport_width.is_finite()
            && viewport_width > 0.0
        {
            let max_h = (f64::from(self.total_width()) - f64::from(viewport_width)).max(0.0);
            let col_start = f64::from(col_x);
            let col_end = f64::from(col_x + col_w);
            let vp_w = f64::from(viewport_width);
            if col_start < next_h {
                next_h = col_start;
            } else if col_end > next_h + vp_w {
                next_h = (col_end - vp_w).clamp(0.0, max_h);
            }
            next_h = next_h.clamp(0.0, max_h);
        }

        (next_v, next_h)
    }

    /// Returns the vertical scroll value placing `target_row` near the bottom when jumping forward.
    #[must_use]
    pub fn scroll_offset_for_row(&self, target_row: u64, viewport_height: f32) -> f64 {
        if self.total_rows == 0 {
            return 0.0;
        }
        let row = target_row.min(self.total_rows - 1);
        let page_rows = self.visible_row_page_size(viewport_height).max(1.0);
        let max_v = (u64_to_f64_exact_or_saturating(self.total_rows) - page_rows).max(0.0);
        let desired = (u64_to_f64_exact_or_saturating(row) + 1.0 - page_rows).max(0.0);
        desired.min(max_v)
    }

    /// Returns the horizontal scroll offset aligning the right edge of `target_col` in view.
    #[must_use]
    pub fn scroll_offset_for_col(&self, target_col: usize, viewport_width: f32) -> f64 {
        if let Some((col_x, col_w)) = self.col_bounds(target_col)
            && viewport_width.is_finite()
            && viewport_width > 0.0
        {
            let max_h = (f64::from(self.total_width()) - f64::from(viewport_width)).max(0.0);
            let desired = (f64::from(col_x + col_w) - f64::from(viewport_width)).max(0.0);
            return desired.min(max_h);
        }
        0.0
    }
}

/// `design` pixels at `zoom` percent, rounded as the Windows shell rounds.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn zoomed_width(design: f32, zoom: u32) -> f32 {
    scale_by_zoom(design.round() as i32, zoom) as f32
}

fn row_index_column_width(total_rows: u64) -> f32 {
    let digits = total_rows.max(1).ilog10() + 1;
    let clamped_digits = digits.clamp(4, 12);
    #[allow(clippy::cast_precision_loss)]
    let width = (clamped_digits as f32) * 9.0 + 24.0;
    width.clamp(64.0, 140.0)
}

#[allow(clippy::cast_precision_loss)]
const fn u64_to_f64_exact_or_saturating(val: u64) -> f64 {
    val as f64
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn f64_to_u64_saturating(val: f64) -> u64 {
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    #[allow(clippy::cast_precision_loss)]
    if val >= u64::MAX as f64 {
        return u64::MAX;
    }
    val as u64
}

#[allow(clippy::cast_possible_truncation)]
fn f64_to_f32_nonneg(val: f64) -> f32 {
    if !val.is_finite() || val <= 0.0 {
        return 0.0;
    }
    val as f32
}

#[cfg(test)]
mod tests {
    use super::{
        ColumnWidths, DEFAULT_DATA_COL_WIDTH, DIVIDER_GRAB, GridGeometry, MIN_COL_WIDTH,
        MIN_ROW_HEIGHT, NavKey, VisibleRows,
    };

    /// The widths of every column, left to right.
    fn widths(geo: &GridGeometry) -> Vec<f32> {
        (0..geo.col_count())
            .filter_map(|col| geo.col_bounds(col).map(|(_, width)| width))
            .collect()
    }

    /// Row and three data columns with file columns `shown`.
    fn sized(rows: u64, zoom: u32, set: &ColumnWidths, shown: &[usize]) -> GridGeometry {
        GridGeometry::with_widths(rows, shown.len(), 24.0, zoom, set, |native| {
            shown.get(native).copied()
        })
    }

    #[test]
    fn a_set_width_moves_the_columns_after_it_and_survives_more_rows() {
        let mut set = ColumnWidths::default();
        assert!(set.set(2, 200.4, 100));
        // The same width again is no change.
        assert!(!set.set(2, 200.0, 100));
        let geo = sized(1_000, 100, &set, &[0, 1, 2, 3]);
        assert_eq!(widths(&geo), [64.0, 120.0, 200.0, 120.0]);
        assert_eq!(geo.col_bounds(3), Some((384.0, 120.0)));
        assert!((geo.total_width() - 504.0).abs() < f32::EPSILON);
        // The scan finds more rows: Row grows by itself, the set width stays.
        let more = sized(20_000_001, 100, &set, &[0, 1, 2, 3]);
        assert_eq!(widths(&more), [96.0, 120.0, 200.0, 120.0]);
        // A Row column the reader set no longer follows the row count.
        assert!(set.set(0, 80.0, 100));
        assert_eq!(
            widths(&sized(20_000_001, 100, &set, &[0, 1, 2, 3])),
            [80.0, 120.0, 200.0, 120.0]
        );
    }

    #[test]
    fn a_set_width_belongs_to_its_file_column() {
        let mut set = ColumnWidths::default();
        set.set(3, 60.0, 100);
        // File column 2 is hidden, so file column 3 is grid column 2.
        assert_eq!(
            widths(&sized(1_000, 100, &set, &[0, 1, 3])),
            [64.0, 120.0, 60.0]
        );
    }

    #[test]
    fn a_set_width_scales_with_the_zoom_and_comes_back() {
        let mut set = ColumnWidths::default();
        set.set(1, 133.0, 110);
        let at = |zoom| widths(&sized(1_000, zoom, &set, &[0, 1]))[1];
        assert!((at(110) - 133.0).abs() < f32::EPSILON);
        assert!((at(100) - 121.0).abs() < f32::EPSILON);
        assert!((at(50) - 60.0).abs() < f32::EPSILON);
        assert!((at(300) - 363.0).abs() < f32::EPSILON);
        assert!((at(110) - 133.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_column_cannot_be_made_too_narrow_to_find_again() {
        let mut set = ColumnWidths::default();
        for narrow in [MIN_COL_WIDTH - 1.0, 0.0, -500.0] {
            set.set(1, narrow, 100);
            assert!((widths(&sized(9, 100, &set, &[0, 1]))[1] - MIN_COL_WIDTH).abs() < 0.01);
        }
        assert!(!set.set(1, f32::NAN, 100));
        // Zoomed out, its middle is still a header and not a divider.
        let geo = sized(9, 50, &set, &[0, 1]);
        let (start, width) = geo.col_bounds(1).unwrap_or_default();
        assert_eq!(geo.hit_test_divider(start + width / 2.0, 10.0, 0.0), None);
    }

    #[test]
    fn the_divider_is_the_nearest_right_edge_in_the_header() {
        let geo = GridGeometry::new(100, 3, 24.0);
        // Right edges at 64, 184 and 304.
        for (x, column) in [(64.0, 0), (184.0, 1), (304.0, 2)] {
            for near in [x - DIVIDER_GRAB, x, x + DIVIDER_GRAB] {
                assert_eq!(geo.hit_test_divider(near, 10.0, 0.0), Some(column));
            }
            assert_eq!(
                geo.hit_test_divider(x - DIVIDER_GRAB - 0.5, 10.0, 0.0),
                None
            );
            assert_eq!(
                geo.hit_test_divider(x + DIVIDER_GRAB + 0.5, 10.0, 0.0),
                None
            );
        }
        // Only in the header band, and where the view is scrolled to.
        assert_eq!(geo.hit_test_divider(64.0, 23.9, 0.0), Some(0));
        assert_eq!(geo.hit_test_divider(64.0, 24.0, 0.0), None);
        assert_eq!(geo.hit_test_divider(64.0, -1.0, 0.0), None);
        assert_eq!(geo.hit_test_divider(84.0, 10.0, 100.0), Some(1));
        assert_eq!(geo.hit_test_divider(-1.0, 10.0, 65.0), None);
        assert_eq!(geo.hit_test_divider(f32::NAN, 10.0, 0.0), None);
        assert_eq!(
            GridGeometry::new(100, 0, 24.0).hit_test_divider(0.0, 10.0, 0.0),
            None
        );
    }

    #[test]
    fn zoom_scales_the_column_widths_and_returns_to_them() {
        let actual = GridGeometry::new(1_000, 3, 24.0);
        let larger = GridGeometry::with_zoom(1_000, 3, 24.0, 110);
        let smaller = GridGeometry::with_zoom(1_000, 3, 24.0, 50);
        let width = |geo: &GridGeometry, col: usize| geo.col_bounds(col).map(|(_, w)| w);
        assert_eq!(width(&actual, 0), Some(64.0));
        assert_eq!(width(&actual, 1), Some(DEFAULT_DATA_COL_WIDTH));
        assert_eq!(width(&larger, 0), Some(70.0));
        assert_eq!(width(&larger, 1), Some(132.0));
        assert_eq!(width(&smaller, 1), Some(60.0));
        assert_eq!(larger.col_bounds(2), Some((70.0 + 132.0, 132.0)));
        // The row height is the font's, not scaled again.
        assert!((larger.row_height() - 24.0).abs() < f32::EPSILON);
        let back = GridGeometry::with_zoom(1_000, 3, 24.0, 100);
        assert_eq!(width(&back, 1), width(&actual, 1));
    }

    #[test]
    fn row_height_respects_minimum_clamp() {
        assert!(
            (GridGeometry::row_height_from_font(8.0, 3.0) - MIN_ROW_HEIGHT).abs() < f32::EPSILON
        );
        assert!((GridGeometry::row_height_from_font(16.0, 5.0) - 29.0).abs() < f32::EPSILON);
    }

    #[test]
    fn computes_visible_slices_and_column_offsets_in_64_columns() {
        let geo = GridGeometry::new(20_000_001, 64, 24.0);
        assert_eq!(geo.col_count(), 64);
        assert_eq!(geo.row_count(), 20_000_001);
        let (col0_x, col0_w) = geo.col_bounds(0).unwrap_or((0.0, 0.0));
        assert!(col0_x.abs() < f32::EPSILON);
        assert!((col0_w - 96.0).abs() < f32::EPSILON);
        let (col63_x, col63_w) = geo.col_bounds(63).unwrap_or((0.0, 0.0));
        assert!((col63_w - DEFAULT_DATA_COL_WIDTH).abs() < f32::EPSILON);
        assert!((col63_x - (96.0 + 62.0 * DEFAULT_DATA_COL_WIDTH)).abs() < f32::EPSILON);

        let vrows = geo.visible_rows(0.0, 700.0);
        // Header takes 24 px, leaving 676 px => 29 visible rows (indices 0..=28).
        assert_eq!(
            vrows,
            Some(VisibleRows {
                first_row: 0,
                last_row: 28,
                subrow_offset_bits: 0.0_f32.to_bits(),
            })
        );

        let cols_left = geo.visible_cols(0.0, 1000.0);
        assert_eq!(cols_left, Some(0..9));

        let h_end = geo.scroll_offset_for_col(63, 1000.0);
        let cols_right = geo.visible_cols(h_end, 1000.0);
        assert!(
            cols_right
                .as_ref()
                .is_some_and(|r| r.contains(&63) && !r.contains(&0))
        );

        let v_end = geo.scroll_offset_for_row(20_000_000, 700.0);
        let vrows_end = geo.visible_rows(v_end, 700.0);
        assert!(vrows_end.is_some_and(|r| r.last_row == 20_000_000 && r.first_row <= 20_000_000));
    }

    #[test]
    fn handles_hit_test_keyboard_navigation_and_column_headers() {
        let geo = GridGeometry::new(100_000, 64, 24.0);
        // Header y=10 is ignored; body y=30 hits row 0; x=10 hits col 0.
        assert_eq!(geo.hit_test_cell(10.0, 10.0, 0.0, 0.0, 700.0), None);
        assert_eq!(geo.hit_test_cell(10.0, 30.0, 0.0, 0.0, 700.0), Some((0, 0)));
        assert_eq!(
            geo.hit_test_cell(220.0, 60.0, 0.0, 0.0, 700.0),
            Some((1, 2))
        );

        let mut pos = (0_u64, 0_usize);
        pos = geo.step_selection(pos.0, pos.1, NavKey::Down, 28);
        assert_eq!(pos, (1, 0));
        pos = geo.step_selection(pos.0, pos.1, NavKey::Right, 28);
        assert_eq!(pos, (1, 1));
        pos = geo.step_selection(pos.0, pos.1, NavKey::CtrlEnd, 28);
        assert_eq!(pos, (99_999, 63));
        pos = geo.step_selection(pos.0, pos.1, NavKey::CtrlHome, 28);
        assert_eq!(pos, (0, 0));
    }

    #[test]
    fn a_header_click_finds_the_column_under_it() {
        let geo = GridGeometry::new(100, 4, 24.0);
        let (start, width) = geo.col_bounds(1).unwrap_or_default();
        assert_eq!(geo.hit_test_header(10.0, 10.0, 0.0), Some(0));
        assert_eq!(geo.hit_test_header(start, 0.0, 0.0), Some(1));
        assert_eq!(geo.hit_test_header(start - 0.5, 23.9, 0.0), Some(0));
        assert_eq!(geo.hit_test_header(start + width, 10.0, 0.0), Some(2));
        // Below the band, above it, left of it and past the last column.
        assert_eq!(geo.hit_test_header(10.0, 24.0, 0.0), None);
        assert_eq!(geo.hit_test_header(10.0, -1.0, 0.0), None);
        assert_eq!(geo.hit_test_header(-1.0, 10.0, 0.0), None);
        let (last, last_width) = geo.col_bounds(3).unwrap_or_default();
        assert_eq!(
            geo.hit_test_header(last + last_width - 0.5, 10.0, 0.0),
            Some(3)
        );
        assert_eq!(geo.hit_test_header(last + last_width, 10.0, 0.0), None);
        // Scrolled right: the same point is a later column, as in the body.
        assert_eq!(geo.hit_test_header(10.0, 10.0, start), Some(1));
        for x in [5.0, start + 3.0, last + 1.0] {
            assert_eq!(
                geo.hit_test_header(x, 10.0, 40.0),
                geo.hit_test_cell(x, 30.0, 40.0, 0.0, 700.0)
                    .map(|(_, col)| col)
            );
        }
        assert_eq!(
            GridGeometry::new(100, 0, 24.0).hit_test_header(10.0, 10.0, 0.0),
            None
        );
        assert_eq!(geo.hit_test_header(f32::NAN, 10.0, 0.0), None);
    }
}
