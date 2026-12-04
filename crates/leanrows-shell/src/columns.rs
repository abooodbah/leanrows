//! Data columns hidden from one tab's view, and the grid's columns under
//! them ([`ColumnView`]).
//!
//! Hiding a column changes only what the grid shows. The file is never
//! written, and `LeanRows` never held whole columns in memory to begin with:
//! the worker skips decoding a hidden field for the rows it fetches, and the
//! list shows the Row column plus the columns that are still visible.
//!
//! Data columns are numbered from 1, as in the `Column N` headers; 0 is the
//! Row column, which cannot be hidden. A viewport keeps at most 64 data
//! columns, so one bit per column is enough and the set never grows with the
//! file.

use leanrows_core::{SortDirection, SortRequest};

use crate::ImmutableRowCache;
use crate::document_engine::{UiColumnKind, UiColumnLayout};
use crate::localization::{english, fill, strings};

/// The highest data column a viewport holds, and so the highest one that can
/// be hidden. It equals the document engine's 64-field projection cap.
pub const MAX_HIDDEN_COLUMN: usize = 64;

/// A set of hidden data columns, one bit per column.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HiddenColumns(u64);

impl HiddenColumns {
    /// Every column shown.
    pub const NONE: Self = Self(0);

    /// Rebuilds a set from `bits`, as stored in the worker's atomic.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// The set as bits: bit `n - 1` is data column `n`.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether data column `file_column` is hidden. The Row column never is.
    #[must_use]
    pub const fn contains(self, file_column: usize) -> bool {
        match Self::bit(file_column) {
            Some(bit) => self.0 & bit != 0,
            None => false,
        }
    }

    /// How many columns are hidden.
    #[must_use]
    pub const fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    /// How many of the first `data_columns` data columns are shown.
    #[must_use]
    pub fn visible_count(self, data_columns: u8) -> usize {
        self.visible(data_columns).count()
    }

    /// Whether `file_column` can be hidden now: it is a data column of this
    /// view, it is shown, and another data column stays shown.
    #[must_use]
    pub fn can_hide(self, file_column: usize, data_columns: u8) -> bool {
        file_column >= 1
            && file_column <= usize::from(data_columns)
            && file_column <= MAX_HIDDEN_COLUMN
            && !self.contains(file_column)
            && self.visible_count(data_columns) > 1
    }

    /// Hides `file_column` when `can_hide` allows it, and says whether it did.
    pub fn hide(&mut self, file_column: usize, data_columns: u8) -> bool {
        if !self.can_hide(file_column, data_columns) {
            return false;
        }
        if let Some(bit) = Self::bit(file_column) {
            self.0 |= bit;
        }
        true
    }

    /// The data column shown under list column `native_column`. List column
    /// 0 is the Row column; `None` means there is no such list column.
    #[must_use]
    pub fn file_column(self, native_column: usize, data_columns: u8) -> Option<usize> {
        if native_column == 0 {
            return Some(0);
        }
        self.visible(data_columns).nth(native_column - 1)
    }

    /// The list column that shows data column `file_column`, or `None` when
    /// it is hidden or not a column of this view.
    #[must_use]
    pub fn native_column(self, file_column: usize, data_columns: u8) -> Option<usize> {
        if file_column == 0 {
            return Some(0);
        }
        if file_column > usize::from(data_columns) || self.contains(file_column) {
            return None;
        }
        Some(
            self.visible(data_columns)
                .take_while(|c| *c < file_column)
                .count()
                + 1,
        )
    }

    /// The shown data columns of a view with `data_columns` columns, in order.
    pub fn visible(self, data_columns: u8) -> impl Iterator<Item = usize> {
        (1..=usize::from(data_columns)).filter(move |column| !self.contains(*column))
    }

    const fn bit(file_column: usize) -> Option<u64> {
        if file_column == 0 || file_column > MAX_HIDDEN_COLUMN {
            None
        } else {
            Some(1 << (file_column - 1))
        }
    }
}

/// The header title of a data column: `Column 3`, or `C` in a workbook.
#[must_use]
pub fn column_title(kind: UiColumnKind, file_column: usize) -> String {
    match kind {
        UiColumnKind::Preview => strings().preview_column.to_owned(),
        UiColumnKind::Fields => fill(strings().data_column, &[("number", &file_column)]),
        UiColumnKind::Cells => sheet_column_letters(u8::try_from(file_column).unwrap_or(u8::MAX)),
    }
}

/// The status after hiding the column titled `title`.
#[must_use]
pub fn hidden_status(title: &str, sorted_by_it: bool) -> String {
    let mut status = fill(strings().column_hid, &[("title", &title)]);
    if sorted_by_it {
        status.push_str(strings().column_hid_sorted);
    }
    status
}

/// Why data column `file_column` of `data_columns` cannot be hidden.
#[must_use]
pub fn hide_refusal(hidden: HiddenColumns, data_columns: u8, file_column: usize) -> &'static str {
    if file_column == 0 || file_column > usize::from(data_columns) {
        english().column_only_data
    } else if hidden.contains(file_column) {
        english().column_already_hidden
    } else {
        english().column_last_visible
    }
}

/// Spreadsheet column letters for a one-based column: 1 is A, 27 is AA.
#[must_use]
pub fn sheet_column_letters(column: u8) -> String {
    let mut remaining = u32::from(column);
    let mut letters = Vec::new();
    while remaining > 0 {
        let digit = (remaining - 1) % 26;
        letters.push(char::from(b'A' + u8::try_from(digit).unwrap_or(0)));
        remaining = (remaining - 1) / 26;
    }
    letters.iter().rev().collect()
}

/// What a column shown again holds until the worker sends its cells, as on
/// Windows.
pub const LOADING_TEXT: &str = "Loading\u{2026}";

/// The mark after a sorted column's title, ascending and descending.
pub const ASCENDING_MARK: &str = " \u{25b2}";
pub const DESCENDING_MARK: &str = " \u{25bc}";

/// One tab's columns as the grid shows them: grid column 0 is the Row
/// column, and each other grid column shows the next shown column of the
/// file. The GTK window's rule (`leanrows-gtk/src/column_view.rs`), moved
/// here unchanged so every frontend maps columns the same way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnView {
    pub kind: Option<UiColumnKind>,
    pub data_columns: u8,
    pub hidden: HiddenColumns,
    /// The sort the rows are in now.
    pub sorted: Option<SortRequest>,
}

impl ColumnView {
    /// No file: no columns.
    pub const EMPTY: Self = Self {
        kind: None,
        data_columns: 0,
        hidden: HiddenColumns::NONE,
        sorted: None,
    };

    /// The view of a file with `layout`, its `hidden` columns and the
    /// committed sort.
    #[must_use]
    pub fn new(
        layout: Option<UiColumnLayout>,
        hidden: HiddenColumns,
        sorted: Option<SortRequest>,
    ) -> Self {
        layout.map_or(Self::EMPTY, |layout| Self {
            kind: Some(layout.kind()),
            data_columns: layout.data_columns(),
            hidden,
            sorted,
        })
    }

    /// The grid's columns, the Row column included; none without data
    /// columns.
    #[must_use]
    pub fn grid_columns(&self) -> usize {
        if self.data_columns == 0 {
            0
        } else {
            self.hidden.visible_count(self.data_columns) + 1
        }
    }

    /// The file column grid column `native` shows: 0 for the Row column.
    #[must_use]
    pub fn file_column(&self, native: usize) -> Option<usize> {
        if native >= self.grid_columns() {
            return None;
        }
        self.hidden.file_column(native, self.data_columns)
    }

    /// The grid column that shows file column `file_column`, if shown.
    #[must_use]
    pub fn native_column(&self, file_column: usize) -> Option<usize> {
        if self.data_columns == 0 {
            return None;
        }
        self.hidden.native_column(file_column, self.data_columns)
    }

    /// The title of grid column `native`: "Row", "Column 3", or the sheet
    /// letters of a workbook.
    #[must_use]
    pub fn title(&self, native: usize) -> Option<String> {
        let file_column = self.file_column(native)?;
        if file_column == 0 {
            return Some(strings().row_column.to_owned());
        }
        Some(column_title(self.kind?, file_column))
    }

    /// The direction of the sort on grid column `native`, when the rows are
    /// sorted by the file column it shows.
    #[must_use]
    pub fn sort_mark(&self, native: usize) -> Option<SortDirection> {
        let file_column = self.file_column(native)?;
        self.sorted
            .filter(|sort| sort.column + 1 == file_column)
            .map(|sort| sort.direction)
    }

    /// The header text of grid column `native`: its title, with an arrow
    /// when the rows are sorted by it.
    #[must_use]
    pub fn header(&self, native: usize) -> String {
        let mut header = self.title(native).unwrap_or_default();
        match self.sort_mark(native) {
            Some(SortDirection::Ascending) => header.push_str(ASCENDING_MARK),
            Some(SortDirection::Descending) => header.push_str(DESCENDING_MARK),
            None => {}
        }
        header
    }

    /// The file columns the grid shows, the Row column first.
    pub fn shown(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(0)
            .filter(|_| self.data_columns != 0)
            .chain(self.hidden.visible(self.data_columns))
    }

    /// The text grid column `native` shows for display row `row`: the
    /// cached cell of its file column, "Loading..." for a column shown
    /// again before the worker sends it, and `None` while the row is not
    /// cached or has no such field.
    #[must_use]
    pub fn cell_text<'a>(
        &self,
        cache: &'a ImmutableRowCache,
        row: u64,
        native: usize,
    ) -> Option<&'a str> {
        let file_column = self.file_column(native)?;
        if !cache.contains_row(row) {
            return None;
        }
        if file_column != 0 && cache.skipped().contains(file_column) {
            return Some(LOADING_TEXT);
        }
        cache.cell_utf8(row, file_column)
    }

    /// The shown columns a Hide column submenu lists, by file column, with
    /// their titles.
    /// A layout holds at most 64 data columns, the hidden-column limit, so
    /// every shown column can be hidden.
    #[must_use]
    pub fn hide_entries(&self) -> Vec<(usize, String)> {
        let Some(kind) = self.kind else {
            return Vec::new();
        };
        self.hidden
            .visible(self.data_columns)
            .map(|column| (column, column_title(kind, column)))
            .collect()
    }

    /// Whether a Hide column entry can hide anything now.
    #[must_use]
    pub fn can_hide_any(&self) -> bool {
        self.hidden
            .visible(self.data_columns)
            .any(|column| self.hidden.can_hide(column, self.data_columns))
    }

    /// Whether the header menu of file column `file_column` offers Hide
    /// column.
    #[must_use]
    pub fn can_hide(&self, file_column: usize) -> bool {
        self.hidden.can_hide(file_column, self.data_columns)
    }
}

#[cfg(test)]
mod tests {
    use super::{HiddenColumns, MAX_HIDDEN_COLUMN};

    fn hidden(columns: &[usize], data_columns: u8) -> HiddenColumns {
        let mut set = HiddenColumns::NONE;
        for column in columns {
            assert!(set.hide(*column, data_columns), "column {column} hides");
        }
        set
    }

    #[test]
    fn a_hidden_middle_column_maps_headers_to_the_right_file_columns() {
        let set = hidden(&[3], 5);
        // The Row column stays first and is never a data column.
        assert_eq!(set.file_column(0, 5), Some(0));
        assert_eq!(set.file_column(1, 5), Some(1));
        assert_eq!(set.file_column(2, 5), Some(2));
        assert_eq!(set.file_column(3, 5), Some(4));
        assert_eq!(set.file_column(4, 5), Some(5));
        assert_eq!(set.file_column(5, 5), None);
        assert_eq!(set.native_column(0, 5), Some(0));
        assert_eq!(set.native_column(2, 5), Some(2));
        assert_eq!(set.native_column(3, 5), None);
        assert_eq!(set.native_column(4, 5), Some(3));
        assert_eq!(set.native_column(5, 5), Some(4));
        assert_eq!(set.native_column(6, 5), None);
        assert_eq!(set.visible(5).collect::<Vec<_>>(), [1, 2, 4, 5]);
        assert_eq!(set.visible_count(5), 4);
        assert!(set.contains(3));
        assert!(!set.contains(2));
        assert!(!set.contains(0));
    }

    #[test]
    fn several_hidden_columns_including_both_ends_keep_the_order() {
        let set = hidden(&[5, 1, 3], 6);
        assert_eq!(set.visible(6).collect::<Vec<_>>(), [2, 4, 6]);
        assert_eq!(set.file_column(1, 6), Some(2));
        assert_eq!(set.file_column(2, 6), Some(4));
        assert_eq!(set.file_column(3, 6), Some(6));
        assert_eq!(set.file_column(4, 6), None);
        for file in [2, 4, 6] {
            let native = set.native_column(file, 6);
            assert_eq!(native.and_then(|n| set.file_column(n, 6)), Some(file));
        }
        assert_eq!(set.count(), 3);
    }

    #[test]
    fn the_last_visible_column_the_row_column_and_unknown_columns_cannot_be_hidden() {
        let mut set = HiddenColumns::NONE;
        // A one-column view (text, log, JSONL preview, or a one-field CSV).
        assert!(!set.can_hide(1, 1));
        assert!(!set.hide(1, 1));
        assert!(!set.can_hide(0, 3));
        assert!(!set.can_hide(4, 3));
        assert!(set.hide(1, 2));
        assert!(!set.can_hide(2, 2));
        assert!(!set.hide(2, 2));
        // Hiding a hidden column again changes nothing.
        assert!(!set.hide(1, 2));
        assert_eq!(set, hidden(&[1], 2));
        assert_eq!(set.visible(2).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn the_sixty_fourth_column_is_the_last_one_that_can_be_hidden() {
        assert_eq!(MAX_HIDDEN_COLUMN, 64);
        let mut set = HiddenColumns::NONE;
        assert!(set.hide(64, 64));
        assert!(!set.can_hide(65, 64));
        assert!(!set.can_hide(65, u8::MAX));
        assert!(set.contains(64));
        assert!(!set.contains(65));
        assert_eq!(set.native_column(63, 64), Some(63));
        assert_eq!(set.file_column(63, 64), Some(63));
        assert_eq!(set.file_column(64, 64), None);
        for column in 2..=63 {
            assert!(set.hide(column, 64));
        }
        assert_eq!(set.visible(64).collect::<Vec<_>>(), [1]);
        assert!(!set.hide(1, 64));
        assert_eq!(set.bits(), u64::MAX - 1);
    }

    #[test]
    fn columns_found_later_in_the_file_are_visible() {
        let set = hidden(&[2], 3);
        assert_eq!(set.visible_count(3), 2);
        assert_eq!(set.visible_count(5), 4);
        assert_eq!(set.native_column(5, 5), Some(4));
        assert_eq!(set.visible(5).collect::<Vec<_>>(), [1, 3, 4, 5]);
    }

    #[test]
    fn bits_round_trip_through_the_worker_atomic() {
        let set = hidden(&[2, 7], 8);
        assert_eq!(HiddenColumns::from_bits(set.bits()), set);
        assert!(HiddenColumns::NONE.is_empty());
        assert!(!set.is_empty());
        assert_eq!(HiddenColumns::default(), HiddenColumns::NONE);
    }

    #[test]
    fn titles_letters_and_refusals_name_the_column() {
        use super::{column_title, hidden_status, hide_refusal, sheet_column_letters};
        use crate::document_engine::UiColumnKind;
        assert_eq!(column_title(UiColumnKind::Fields, 3), "Column 3");
        assert_eq!(column_title(UiColumnKind::Cells, 28), "AB");
        assert_eq!(column_title(UiColumnKind::Preview, 1), "Preview");
        assert_eq!(sheet_column_letters(1), "A");
        assert_eq!(sheet_column_letters(26), "Z");
        assert_eq!(sheet_column_letters(27), "AA");
        assert!(hidden_status("C", true).len() > hidden_status("C", false).len());
        let mut hidden = HiddenColumns::NONE;
        assert_eq!(
            hide_refusal(hidden, 3, 0),
            crate::localization::english().column_only_data
        );
        assert_eq!(
            hide_refusal(hidden, 3, 4),
            crate::localization::english().column_only_data
        );
        assert!(hidden.hide(2, 3));
        assert_eq!(
            hide_refusal(hidden, 3, 2),
            crate::localization::english().column_already_hidden
        );
        assert_eq!(
            hide_refusal(hidden, 3, 1),
            crate::localization::english().column_last_visible
        );
    }
}

/// The column view's rules, the GTK window's tests
/// (`leanrows-gtk/src/column_view.rs`) unchanged.
#[cfg(test)]
mod view_tests {
    use leanrows_core::{SortDirection, SortMode, SortRequest};

    use super::{ColumnView, HiddenColumns, LOADING_TEXT};
    use crate::document_engine::{UiColumnKind, UiColumnLayout};
    use crate::{CachedRow, DisplayCell, ImmutableRowCache};

    const TEXT_UP: SortRequest = SortRequest {
        column: 2,
        mode: SortMode::Text,
        direction: SortDirection::Ascending,
    };

    fn fields(data_columns: u8, hidden: &[usize]) -> ColumnView {
        let mut set = HiddenColumns::NONE;
        for column in hidden {
            assert!(set.hide(*column, data_columns));
        }
        ColumnView::new(UiColumnLayout::fields(data_columns), set, None)
    }

    fn cells(data_columns: u8) -> ColumnView {
        ColumnView {
            kind: Some(UiColumnKind::Cells),
            data_columns,
            hidden: HiddenColumns::NONE,
            sorted: None,
        }
    }

    #[test]
    fn grid_columns_skip_hidden_file_columns_and_keep_their_titles() {
        let view = fields(4, &[2]);
        assert_eq!(view.grid_columns(), 4);
        let files: Vec<Option<usize>> = (0..5).map(|native| view.file_column(native)).collect();
        assert_eq!(files, [Some(0), Some(1), Some(3), Some(4), None]);
        let titles: Vec<String> = (0..4).map(|native| view.header(native)).collect();
        assert_eq!(titles, ["Row", "Column 1", "Column 3", "Column 4"]);
        assert_eq!(view.title(4), None);
        assert_eq!(view.native_column(3), Some(2));
        assert_eq!(view.native_column(2), None);
        assert_eq!(view.shown().collect::<Vec<_>>(), [0, 1, 3, 4]);
        assert_eq!(fields(4, &[]).shown().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        // No file, and a file whose rows have no fields yet: no columns.
        assert_eq!(ColumnView::EMPTY.grid_columns(), 0);
        assert_eq!(ColumnView::EMPTY.shown().count(), 0);
        assert_eq!(ColumnView::EMPTY.file_column(0), None);
        assert_eq!(fields(0, &[]).grid_columns(), 0);
        assert_eq!(fields(0, &[]).native_column(0), None);
    }

    #[test]
    fn workbook_headers_use_sheet_letters_and_a_preview_has_one_column() {
        let view = cells(28);
        assert_eq!(view.header(1), "A");
        assert_eq!(view.header(28), "AB");
        let preview = ColumnView::new(Some(UiColumnLayout::preview()), HiddenColumns::NONE, None);
        assert_eq!(preview.grid_columns(), 2);
        assert_eq!(preview.header(1), "Preview");
        // One shown column cannot be hidden.
        assert!(!preview.can_hide_any());
        assert!(!preview.can_hide(1));
        assert_eq!(preview.hide_entries(), [(1, String::from("Preview"))]);
    }

    #[test]
    fn the_sorted_column_shows_its_direction_and_a_hidden_one_shows_nothing() {
        let mut view = fields(4, &[]);
        view.sorted = Some(TEXT_UP);
        assert_eq!(view.header(3), "Column 3 \u{25b2}");
        assert_eq!(view.sort_mark(3), Some(SortDirection::Ascending));
        assert_eq!(view.header(2), "Column 2");
        assert_eq!(view.header(0), "Row");
        view.sorted = Some(SortRequest {
            direction: SortDirection::Descending,
            ..TEXT_UP
        });
        assert_eq!(view.header(3), "Column 3 \u{25bc}");
        // Column 3 hidden: column 4 moves to grid column 3 without a mark.
        let mut hidden = fields(4, &[3]);
        hidden.sorted = Some(TEXT_UP);
        assert_eq!(hidden.header(3), "Column 4");
        assert!((0..hidden.grid_columns()).all(|native| hidden.sort_mark(native).is_none()));
    }

    #[test]
    fn cells_come_from_the_file_column_and_a_column_shown_again_loads() {
        let row = |rank, source: u64, fields: &[&str]| {
            let mut cells = vec![DisplayCell::new_utf8(&(source + 1).to_string())];
            cells.extend(fields.iter().map(|field| DisplayCell::new_utf8(field)));
            CachedRow::new_at_rank(rank, source, cells)
        };
        let cache = ImmutableRowCache::new(vec![
            row(0, 1, &["a", "second", "2", "keep"]),
            row(1, 0, &["z", "first"]),
        ]);
        let view = fields(4, &[2]);
        assert_eq!(view.cell_text(&cache, 0, 0), Some("2"));
        assert_eq!(view.cell_text(&cache, 0, 1), Some("a"));
        assert_eq!(view.cell_text(&cache, 0, 2), Some("2"));
        assert_eq!(view.cell_text(&cache, 0, 3), Some("keep"));
        // A short row has no such field; an uncached row shows nothing yet.
        assert_eq!(view.cell_text(&cache, 1, 2), None);
        assert_eq!(view.cell_text(&cache, 2, 1), None);
        assert_eq!(view.cell_text(&cache, 0, 4), None);
        // Rows fetched while column 2 was hidden do not hold it.
        let mut skipped = HiddenColumns::NONE;
        assert!(skipped.hide(2, 4));
        let fetched =
            ImmutableRowCache::with_skipped(vec![row(0, 0, &["z", "", "10", "keep"])], skipped);
        let shown = fields(4, &[]);
        assert_eq!(shown.cell_text(&fetched, 0, 2), Some(LOADING_TEXT));
        assert_eq!(shown.cell_text(&fetched, 0, 3), Some("10"));
        assert_eq!(shown.cell_text(&fetched, 0, 0), Some("1"));
        assert_eq!(shown.cell_text(&fetched, 1, 2), None);
    }

    #[test]
    fn hide_entries_list_the_shown_columns_and_stop_at_the_last_one() {
        let view = fields(3, &[2]);
        assert_eq!(
            view.hide_entries(),
            [(1, String::from("Column 1")), (3, String::from("Column 3"))]
        );
        assert!(view.can_hide_any());
        assert!(view.can_hide(1));
        assert!(!view.can_hide(2));
        assert!(!view.can_hide(0));
        assert!(!view.can_hide(4));
        let last = fields(3, &[1, 2]);
        assert!(!last.can_hide_any());
        assert!(!last.can_hide(3));
        assert!(!ColumnView::EMPTY.can_hide_any());
        assert!(ColumnView::EMPTY.hide_entries().is_empty());
        // The widest view the worker sends: every column has an entry.
        let wide = fields(64, &[]);
        assert_eq!(wide.hide_entries().len(), 64);
        assert_eq!(wide.hide_entries().last().map(|entry| entry.0), Some(64));
    }
}
