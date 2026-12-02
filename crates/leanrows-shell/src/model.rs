//! Pure, platform-independent viewport and display-cache models.

use std::borrow::Cow;

use crate::AccessibleName;
use crate::accessibility::CellTextSlice;
use crate::columns::HiddenColumns;

/// Microsoft documents 100,000,000 as the virtual list-view item-count limit.
const MAX_NATIVE_ROWS: u32 = 100_000_000;

/// Maps a bounded native list-view window onto a potentially much larger file.
///
/// All absolute positions are `u64`. Arithmetic that crosses the UI/native
/// boundary is checked, and the visible count never exceeds `i32::MAX`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlidingRowWindow {
    total_rows: u64,
    first_row: u64,
    visible_rows: u32,
}

impl SlidingRowWindow {
    /// Creates a window whose visible region starts at row zero.
    #[must_use]
    pub fn new(total_rows: u64, requested_visible_rows: u32) -> Self {
        let native_rows = if requested_visible_rows > MAX_NATIVE_ROWS {
            MAX_NATIVE_ROWS
        } else {
            requested_visible_rows
        };
        let visible_rows = if total_rows < u64::from(native_rows) {
            match u32::try_from(total_rows) {
                Ok(rows) => rows,
                Err(_) => MAX_NATIVE_ROWS,
            }
        } else {
            native_rows
        };
        Self {
            total_rows,
            first_row: 0,
            visible_rows,
        }
    }

    /// Returns the total logical row count.
    #[must_use]
    pub const fn total_rows(self) -> u64 {
        self.total_rows
    }

    /// Returns the first absolute row represented by local row zero.
    #[must_use]
    pub const fn first_row(self) -> u64 {
        self.first_row
    }

    /// Returns the bounded count supplied to `LVM_SETITEMCOUNT`.
    #[must_use]
    pub const fn visible_rows(self) -> u32 {
        self.visible_rows
    }

    /// Replaces the logical row count while preserving a valid window.
    pub fn set_total_rows(&mut self, total_rows: u64) {
        self.total_rows = total_rows;
        self.visible_rows = self
            .visible_rows
            .min(u32::try_from(total_rows).unwrap_or(u32::MAX));
        self.first_row = self.first_row.min(self.max_first_row());
    }

    /// Changes the native window size and clamps it to the logical dataset.
    pub fn set_visible_rows(&mut self, requested: u64) {
        let bounded = requested.min(u64::from(MAX_NATIVE_ROWS));
        self.visible_rows = u32::try_from(bounded.min(self.total_rows)).unwrap_or(MAX_NATIVE_ROWS);
        self.first_row = self.first_row.min(self.max_first_row());
    }

    /// Moves the window to the closest valid absolute starting row.
    pub fn seek(&mut self, requested_first_row: u64) {
        self.first_row = requested_first_row.min(self.max_first_row());
    }

    /// Recenters the native window around an absolute row where possible.
    pub fn center_on(&mut self, absolute_row: u64) {
        let bounded_row = absolute_row.min(self.total_rows.saturating_sub(1));
        let requested_first = bounded_row.saturating_sub(u64::from(self.visible_rows / 2));
        self.seek(requested_first);
    }

    /// Moves the window by a signed logical-row delta using saturating bounds.
    pub fn scroll(&mut self, delta: i64) {
        let candidate = if delta.is_negative() {
            self.first_row.saturating_sub(delta.unsigned_abs())
        } else {
            self.first_row.saturating_add(delta.unsigned_abs())
        };
        self.seek(candidate);
    }

    /// Converts a native list index into an absolute logical row.
    #[must_use]
    pub fn local_to_absolute(self, local_row: i32) -> Option<u64> {
        let local = u32::try_from(local_row).ok()?;
        if local >= self.visible_rows {
            return None;
        }
        let absolute = self.first_row.checked_add(u64::from(local))?;
        (absolute < self.total_rows).then_some(absolute)
    }

    /// Converts an absolute logical row into the current native list index.
    #[must_use]
    pub fn absolute_to_local(self, absolute_row: u64) -> Option<i32> {
        if absolute_row >= self.total_rows {
            return None;
        }
        let local = absolute_row.checked_sub(self.first_row)?;
        if local >= u64::from(self.visible_rows) {
            return None;
        }
        i32::try_from(local).ok()
    }

    const fn max_first_row(self) -> u64 {
        self.total_rows.saturating_sub(self.visible_rows as u64)
    }
}

static EMPTY_UTF16: [u16; 1] = [0];

#[derive(Clone, Debug, Eq, PartialEq)]
enum DisplayCellStorage {
    Utf16(Box<[u16]>),
    Utf8(Box<str>),
}

/// One immutable display cell kept either as NUL-terminated UTF-16 (Windows)
/// or as UTF-8 (Unix/GTK) without keeping a second copy in the cache.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisplayCell {
    storage: DisplayCellStorage,
}

impl DisplayCell {
    /// Encodes a cell once as NUL-terminated UTF-16 outside UI callbacks.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let mut utf16: Vec<u16> = text.encode_utf16().filter(|unit| *unit != 0).collect();
        utf16.push(0);
        Self {
            storage: DisplayCellStorage::Utf16(utf16.into_boxed_slice()),
        }
    }

    /// Encodes a cell once as UTF-8 without storing a UTF-16 copy alongside it.
    #[must_use]
    pub fn new_utf8(text: &str) -> Self {
        let boxed = if text.contains('\0') {
            text.chars()
                .filter(|character| *character != '\0')
                .collect::<String>()
                .into_boxed_str()
        } else {
            Box::from(text)
        };
        Self {
            storage: DisplayCellStorage::Utf8(boxed),
        }
    }

    /// Takes ownership of validated, pre-encoded display text without copying
    /// its UTF-16 payload.
    #[must_use]
    pub fn from_nul_terminated_utf16(utf16: Box<[u16]>) -> Option<Self> {
        let (terminator, text) = utf16.split_last()?;
        if *terminator != 0 || text.contains(&0) {
            return None;
        }
        Some(Self {
            storage: DisplayCellStorage::Utf16(utf16),
        })
    }

    /// Takes ownership of pre-encoded UTF-8 cell text without copying it.
    #[must_use]
    pub fn from_utf8(utf8: Box<str>) -> Option<Self> {
        if utf8.contains('\0') {
            return None;
        }
        Some(Self {
            storage: DisplayCellStorage::Utf8(utf8),
        })
    }

    /// Returns a stable pointer-ready slice including its terminal NUL when stored as UTF-16.
    #[must_use]
    pub fn as_utf16(&self) -> &[u16] {
        match &self.storage {
            DisplayCellStorage::Utf16(utf16) => utf16,
            DisplayCellStorage::Utf8(_) => &EMPTY_UTF16,
        }
    }

    /// Borrows cached UTF-8 directly when this cell is stored as UTF-8.
    #[must_use]
    pub fn as_utf8(&self) -> Option<&str> {
        match &self.storage {
            DisplayCellStorage::Utf8(utf8) => Some(utf8),
            DisplayCellStorage::Utf16(_) => None,
        }
    }

    /// Hands out UTF-8 without retaining a second copy in the cache: borrows
    /// directly from UTF-8 cells, or decodes UTF-16 cells on demand.
    #[must_use]
    pub fn to_utf8(&self) -> Cow<'_, str> {
        match &self.storage {
            DisplayCellStorage::Utf8(utf8) => Cow::Borrowed(utf8),
            DisplayCellStorage::Utf16(utf16) => {
                let payload = utf16.strip_suffix(&[0]).unwrap_or(utf16);
                Cow::Owned(String::from_utf16_lossy(payload))
            }
        }
    }

    pub(crate) fn as_text_slice(&self) -> CellTextSlice<'_> {
        match &self.storage {
            DisplayCellStorage::Utf16(utf16) => CellTextSlice::Utf16(utf16),
            DisplayCellStorage::Utf8(utf8) => CellTextSlice::Utf8(utf8),
        }
    }
}

/// A pre-encoded immutable row ready for native display callbacks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CachedRow {
    absolute_row: u64,
    display_rank: u64,
    cells: Box<[DisplayCell]>,
    accessible_name: AccessibleName,
}

impl CachedRow {
    /// Creates an immutable row from already separated display values.
    #[must_use]
    pub fn new(absolute_row: u64, cells: Vec<DisplayCell>) -> Self {
        let accessible_name = AccessibleName::from_display_cells(
            absolute_row,
            cells.iter().map(DisplayCell::as_text_slice),
        );
        Self::new_with_accessible_name(absolute_row, cells, accessible_name)
    }

    #[must_use]
    pub fn new_at_rank(display_rank: u64, absolute_row: u64, cells: Vec<DisplayCell>) -> Self {
        let name = AccessibleName::from_display_cells(
            absolute_row,
            cells.iter().map(DisplayCell::as_text_slice),
        );
        Self::with_rank_and_name(display_rank, absolute_row, cells, name)
    }

    #[must_use]
    pub fn with_rank_and_name(
        display_rank: u64,
        absolute_row: u64,
        cells: Vec<DisplayCell>,
        accessible_name: AccessibleName,
    ) -> Self {
        Self {
            display_rank,
            absolute_row,
            cells: cells.into_boxed_slice(),
            accessible_name,
        }
    }

    /// Creates an immutable row with a purpose-built semantic accessible name.
    #[must_use]
    pub fn new_with_accessible_name(
        absolute_row: u64,
        cells: Vec<DisplayCell>,
        accessible_name: AccessibleName,
    ) -> Self {
        Self {
            absolute_row,
            display_rank: absolute_row,
            cells: cells.into_boxed_slice(),
            accessible_name,
        }
    }
}

/// Sorted immutable cache swapped only on the UI thread.
///
/// Lookup performs no allocation and no I/O, which keeps
/// `LVN_GETDISPINFOW` deterministic and bounded.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ImmutableRowCache {
    rows: Box<[CachedRow]>,
    /// Data columns the worker left empty because they were hidden when it
    /// fetched these rows.
    skipped: HiddenColumns,
}

impl ImmutableRowCache {
    /// Sorts a new cache block once before it can be queried by the UI.
    #[must_use]
    pub fn new(rows: Vec<CachedRow>) -> Self {
        Self::with_skipped(rows, HiddenColumns::NONE)
    }

    /// Like `new`, for rows fetched without decoding the `skipped` columns.
    #[must_use]
    pub fn with_skipped(mut rows: Vec<CachedRow>, skipped: HiddenColumns) -> Self {
        rows.sort_unstable_by_key(|row| row.display_rank);
        Self {
            rows: rows.into_boxed_slice(),
            skipped,
        }
    }

    /// The data columns these rows do not hold. A column in this set that is
    /// shown again reads as loading until the worker fetches the rows anew.
    #[must_use]
    pub const fn skipped(&self) -> HiddenColumns {
        self.skipped
    }

    /// Returns persistent UTF-16 storage for one cached cell.
    #[must_use]
    pub fn cell(&self, absolute_row: u64, subitem: usize) -> Option<&[u16]> {
        self.row(absolute_row)?
            .cells
            .get(subitem)
            .map(DisplayCell::as_utf16)
    }

    /// Borrows cached UTF-8 storage for one cached cell without allocating.
    #[must_use]
    pub fn cell_utf8(&self, absolute_row: u64, subitem: usize) -> Option<&str> {
        self.row(absolute_row)?
            .cells
            .get(subitem)
            .and_then(DisplayCell::as_utf8)
    }

    /// Hands out UTF-8 for one cached cell without keeping a second copy in the cache.
    #[must_use]
    pub fn cell_to_utf8(&self, absolute_row: u64, subitem: usize) -> Option<Cow<'_, str>> {
        self.row(absolute_row)?
            .cells
            .get(subitem)
            .map(DisplayCell::to_utf8)
    }

    /// Distinguishes a cached row with fewer fields from an uncached row.
    #[must_use]
    pub fn contains_row(&self, absolute_row: u64) -> bool {
        self.row(absolute_row).is_some()
    }

    /// Returns the retained cell count for a cached row without allocation.
    #[must_use]
    pub fn cell_count(&self, absolute_row: u64) -> Option<usize> {
        Some(self.row(absolute_row)?.cells.len())
    }

    #[must_use]
    pub fn source_row(&self, display_rank: u64) -> Option<u64> {
        Some(self.row(display_rank)?.absolute_row)
    }

    /// Returns the precomposed accessible name for one cached row.
    #[must_use]
    pub fn accessible_name(&self, absolute_row: u64) -> Option<&AccessibleName> {
        Some(&self.row(absolute_row)?.accessible_name)
    }

    pub fn accessible_entries(&self) -> impl Iterator<Item = (u64, &AccessibleName)> {
        self.rows
            .iter()
            .map(|row| (row.display_rank, &row.accessible_name))
    }

    fn row(&self, absolute_row: u64) -> Option<&CachedRow> {
        let index = self
            .rows
            .binary_search_by_key(&absolute_row, |row| row.display_rank)
            .ok()?;
        self.rows.get(index)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cache_indexes_rank_without_changing_source_row() {
        let row = super::CachedRow::new_at_rank(0, 900, vec![super::DisplayCell::new("901")]);
        let cache = super::ImmutableRowCache::new(vec![row]);
        assert!(cache.cell(0, 0).is_some());
        assert!(cache.cell(900, 0).is_none());
    }
    use super::{AccessibleName, CachedRow, DisplayCell, ImmutableRowCache, SlidingRowWindow};

    #[test]
    fn mapping_is_checked_at_documented_native_limit_and_u64_boundaries() {
        let mut window = SlidingRowWindow::new(u64::MAX, u32::MAX);
        assert_eq!(window.visible_rows(), 100_000_000);
        window.seek(u64::MAX);

        assert_eq!(window.first_row(), u64::MAX - 100_000_000);
        assert_eq!(window.local_to_absolute(99_999_999), Some(u64::MAX - 1));
        assert_eq!(window.local_to_absolute(100_000_000), None);
        assert_eq!(window.local_to_absolute(-1), None);
        assert_eq!(window.absolute_to_local(u64::MAX - 1), Some(99_999_999));
        assert_eq!(window.absolute_to_local(u64::MAX), None);
    }

    #[test]
    fn recentering_clamps_at_both_dataset_edges() {
        let mut window = SlidingRowWindow::new(u64::MAX, 100_000_000);
        window.center_on(50_000_000);
        assert_eq!(window.first_row(), 0);
        assert_eq!(window.absolute_to_local(50_000_000), Some(50_000_000));

        window.center_on(u64::MAX - 1);
        assert_eq!(window.first_row(), u64::MAX - 100_000_000);
        assert_eq!(window.absolute_to_local(u64::MAX - 1), Some(99_999_999));
    }

    #[test]
    fn window_scroll_saturates_and_clamps() {
        let mut window = SlidingRowWindow::new(250, 25);
        window.scroll(i64::MAX);
        assert_eq!(window.first_row(), 225);
        window.scroll(i64::MIN);
        assert_eq!(window.first_row(), 0);
    }

    #[test]
    fn cache_is_sorted_and_lookup_is_allocation_free() {
        let cache = ImmutableRowCache::new(vec![
            CachedRow::new(7, vec![DisplayCell::new("seven")]),
            CachedRow::new(2, vec![DisplayCell::new("two")]),
        ]);

        assert_eq!(cache.cell(2, 0), Some(&[116, 119, 111, 0][..]));
        assert_eq!(cache.cell(7, 1), None);
        assert_eq!(cache.cell(8, 0), None);
        assert!(cache.contains_row(7));
        assert!(!cache.contains_row(8));
        assert_eq!(cache.cell_count(7), Some(1));
        assert_eq!(cache.cell_count(8), None);

        let name = cache.accessible_name(2).map(AccessibleName::as_utf16);
        let expected: Vec<u16> = "Row 3; Column 1: two\0".encode_utf16().collect();
        assert_eq!(name, Some(expected.as_slice()));
    }

    #[test]
    fn cache_records_the_columns_its_rows_skipped() {
        let row = || {
            CachedRow::new(
                0,
                vec![
                    DisplayCell::new("1"),
                    DisplayCell::new("alpha"),
                    DisplayCell::new(""),
                ],
            )
        };
        let mut hidden = crate::columns::HiddenColumns::NONE;
        assert!(hidden.hide(2, 2));
        let cache = ImmutableRowCache::with_skipped(vec![row()], hidden);
        assert_eq!(cache.skipped(), hidden);
        assert_eq!(cache.cell(0, 1), Some(&[97, 108, 112, 104, 97, 0][..]));
        assert!(ImmutableRowCache::new(vec![row()]).skipped().is_empty());
        assert!(ImmutableRowCache::default().skipped().is_empty());
    }

    #[test]
    fn preencoded_cell_transfer_is_zero_copy_and_fails_closed() {
        let encoded = vec![65_u16, 66, 0].into_boxed_slice();
        let original_pointer = encoded.as_ptr();
        let cell = DisplayCell::from_nul_terminated_utf16(encoded);
        assert!(cell.is_some());
        assert_eq!(
            cell.as_ref().map(DisplayCell::as_utf16),
            Some(&[65, 66, 0][..])
        );
        assert_eq!(
            cell.as_ref().map(|value| value.as_utf16().as_ptr()),
            Some(original_pointer)
        );
        assert!(DisplayCell::from_nul_terminated_utf16(vec![65].into_boxed_slice()).is_none());
        assert!(
            DisplayCell::from_nul_terminated_utf16(vec![65, 0, 66, 0].into_boxed_slice()).is_none()
        );
    }

    #[test]
    fn utf8_cell_transfer_and_lookup_keep_a_single_cache_copy() {
        let encoded: Box<str> = Box::from("alpha\u{2026}");
        let original_pointer = encoded.as_ptr();
        let cell = DisplayCell::from_utf8(encoded);
        assert!(cell.is_some());
        assert_eq!(
            cell.as_ref().and_then(DisplayCell::as_utf8),
            Some("alpha\u{2026}")
        );
        assert_eq!(
            cell.as_ref()
                .and_then(DisplayCell::as_utf8)
                .map(str::as_ptr),
            Some(original_pointer)
        );
        assert_eq!(
            cell.as_ref().map(DisplayCell::to_utf8),
            Some(std::borrow::Cow::Borrowed("alpha\u{2026}"))
        );
        assert!(DisplayCell::from_utf8(Box::from("a\0b")).is_none());

        let sanitized = DisplayCell::new_utf8("row\0value");
        assert_eq!(sanitized.as_utf8(), Some("rowvalue"));

        let utf16_cell = DisplayCell::new("gamma");
        assert_eq!(utf16_cell.as_utf8(), None);
        assert_eq!(utf16_cell.to_utf8().as_ref(), "gamma");

        let cache = ImmutableRowCache::new(vec![CachedRow::new(
            3,
            vec![DisplayCell::new_utf8("4"), DisplayCell::new_utf8("beta")],
        )]);
        assert_eq!(cache.cell_utf8(3, 0), Some("4"));
        assert_eq!(cache.cell_utf8(3, 1), Some("beta"));
        assert_eq!(
            cache.cell_to_utf8(3, 1),
            Some(std::borrow::Cow::Borrowed("beta"))
        );
        let name = cache
            .accessible_name(3)
            .map(AccessibleName::as_utf16)
            .unwrap_or_default();
        let decoded_name = String::from_utf16_lossy(&name[..name.len().saturating_sub(1)]);
        assert_eq!(decoded_name, "Row 4; Column 1: 4; Column 2: beta");
    }
}
