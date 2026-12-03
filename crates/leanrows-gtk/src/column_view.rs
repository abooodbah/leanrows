//! The grid's columns under hidden columns and a sort, and the choices of
//! the More menu and the header menu, worked out without GTK so the rules
//! are tested on every target.
//!
//! The rules are the Windows shell's: a hidden column is a view setting of
//! one tab, grid column 0 is the Row column, and each other grid column
//! shows the next shown column of the file. A header click sorts the file
//! column under it. Choosing a separator, an encoding or a sheet opens the
//! same file again in the same tab with that choice.

use leanrows_core::{Separator, SortDirection, SortMode, SortPhase, SortRequest, TextEncoding};
use leanrows_shell::ImmutableRowCache;
use leanrows_shell::choices::{encoding_kept_on_reload, separator_kept_on_reload};
use leanrows_shell::columns::{HiddenColumns, MAX_HIDDEN_COLUMN, column_title};
use leanrows_shell::document_engine::{
    DocumentEncoding, DocumentSeparator, OpenChoices, UiColumnKind, UiColumnLayout,
};
use leanrows_shell::localization::strings;
use leanrows_shell::sorting::next_header_sort;
use leanrows_shell::worker::{WorkerSheets, WorkerSortState};

/// What a column shown again holds until the worker sends its cells, as on
/// Windows.
pub const LOADING_TEXT: &str = "Loading\u{2026}";

/// The mark after a sorted column's title, ascending and descending.
pub const ASCENDING_MARK: &str = " \u{25b2}";
pub const DESCENDING_MARK: &str = " \u{25bc}";

/// One tab's columns as the grid shows them.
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
    #[must_use]
    pub fn hide_entries(&self) -> Vec<(usize, String)> {
        let Some(kind) = self.kind else {
            return Vec::new();
        };
        self.hidden
            .visible(self.data_columns)
            .filter(|column| *column <= MAX_HIDDEN_COLUMN)
            .map(|column| (column, column_title(kind, column)))
            .collect()
    }

    /// Whether a Hide column entry can hide anything now.
    #[must_use]
    pub fn can_hide_any(&self) -> bool {
        self.kind.is_some()
            && self
                .hidden
                .visible(self.data_columns)
                .any(|column| self.hidden.can_hide(column, self.data_columns))
    }

    /// Whether the header menu of file column `file_column` offers Hide
    /// column.
    #[must_use]
    pub fn can_hide(&self, file_column: usize) -> bool {
        self.kind.is_some() && self.hidden.can_hide(file_column, self.data_columns)
    }
}

/// The sort commands of the More menu and the header menu, in their order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SortCommand {
    TextAscending,
    TextDescending,
    NumbersAscending,
    NumbersDescending,
    Restore,
    Cancel,
}

impl SortCommand {
    pub const ALL: [Self; 6] = [
        Self::TextAscending,
        Self::TextDescending,
        Self::NumbersAscending,
        Self::NumbersDescending,
        Self::Restore,
        Self::Cancel,
    ];

    /// The window action that runs the command.
    #[must_use]
    pub const fn action(self) -> &'static str {
        match self {
            Self::TextAscending => "sort-text-ascending",
            Self::TextDescending => "sort-text-descending",
            Self::NumbersAscending => "sort-numbers-ascending",
            Self::NumbersDescending => "sort-numbers-descending",
            Self::Restore => "restore-order",
            Self::Cancel => "cancel-sort",
        }
    }

    /// The menu words, with the Windows mnemonic mark.
    #[must_use]
    pub fn label(self) -> &'static str {
        let text = strings();
        match self {
            Self::TextAscending => text.menu_sort_text_ascending,
            Self::TextDescending => text.menu_sort_text_descending,
            Self::NumbersAscending => text.menu_sort_numbers_ascending,
            Self::NumbersDescending => text.menu_sort_numbers_descending,
            Self::Restore => text.menu_restore_order,
            Self::Cancel => text.menu_cancel_sort,
        }
    }

    /// The sort this command asks for on file column `sort_column` (the
    /// header last clicked; 1 is the first data column): `Some(None)` for
    /// source order, and `None` when it asks for nothing, as Cancel, or a
    /// column the file does not have.
    #[must_use]
    pub fn request(self, sort_column: usize, data_columns: u8) -> Option<Option<SortRequest>> {
        let (mode, direction) = match self {
            Self::Restore => return Some(None),
            Self::Cancel => return None,
            Self::TextAscending => (SortMode::Text, SortDirection::Ascending),
            Self::TextDescending => (SortMode::Text, SortDirection::Descending),
            Self::NumbersAscending => (SortMode::Numeric, SortDirection::Ascending),
            Self::NumbersDescending => (SortMode::Numeric, SortDirection::Descending),
        };
        let column = sort_column.checked_sub(1)?;
        if column >= usize::from(data_columns) {
            return None;
        }
        Some(Some(SortRequest {
            column,
            mode,
            direction,
        }))
    }
}

/// A click on header `native`: the file column it shows, and the sort it
/// asks for after `current` (the sort asked for last, or the one in
/// force). `None` for a header the view does not have.
#[must_use]
pub fn header_click(
    view: &ColumnView,
    current: Option<SortRequest>,
    native: usize,
) -> Option<(usize, Option<SortRequest>)> {
    let file_column = view.file_column(native)?;
    Some((file_column, next_header_sort(current, file_column)))
}

/// The sort state a tab shows from the moment it asks for `request` until
/// the worker answers: the committed order stays.
#[must_use]
pub fn asked_sort(
    serial: u64,
    request: Option<SortRequest>,
    before: Option<&WorkerSortState>,
) -> WorkerSortState {
    WorkerSortState {
        serial,
        request,
        committed: before.and_then(|sort| sort.committed),
        phase: SortPhase::Extracting,
        scanned_bytes: 0,
        source_bytes: 0,
        error: None,
    }
}

/// Whether the rows' order changed between two sort states.
#[must_use]
pub fn order_changed(before: Option<&WorkerSortState>, after: Option<&WorkerSortState>) -> bool {
    before.and_then(|sort| sort.committed) != after.and_then(|sort| sort.committed)
}

/// The sort a header click flips: the one asked for last, else the one in
/// force.
#[must_use]
pub fn current_sort(sort: Option<&WorkerSortState>) -> Option<SortRequest> {
    sort.and_then(|sort| sort.request.or(sort.committed))
}

/// The separator's name in a menu action's target.
#[must_use]
pub const fn separator_key(separator: Separator) -> &'static str {
    match separator {
        Separator::Comma => "comma",
        Separator::Semicolon => "semicolon",
        Separator::Tab => "tab",
        Separator::Pipe => "pipe",
    }
}

/// The separator a menu action's target names.
#[must_use]
pub fn separator_from_key(key: &str) -> Option<Separator> {
    Separator::ALL
        .into_iter()
        .find(|separator| separator_key(*separator) == key)
}

/// The encoding's name in a menu action's target.
#[must_use]
pub const fn encoding_key(encoding: TextEncoding) -> &'static str {
    match encoding {
        TextEncoding::Utf8 => "utf-8",
        TextEncoding::Windows1252 => "windows-1252",
    }
}

/// The encoding a menu action's target names.
#[must_use]
pub fn encoding_from_key(key: &str) -> Option<TextEncoding> {
    TextEncoding::ALL
        .into_iter()
        .find(|encoding| encoding_key(*encoding) == key)
}

/// What Reload opens again: the same sheet, and the separator and encoding
/// the reader chose.
#[must_use]
pub fn reload_choices(
    sheets: Option<&WorkerSheets>,
    separator: Option<DocumentSeparator>,
    encoding: Option<DocumentEncoding>,
) -> OpenChoices {
    OpenChoices {
        sheet: sheets.map(|sheets| sheets.current),
        separator: separator_kept_on_reload(separator),
        encoding: encoding_kept_on_reload(encoding),
    }
}

/// What choosing `chosen` in the Separator menu opens: the file again
/// with it and the chosen encoding, or nothing when the file has no
/// separator or already uses this one.
#[must_use]
pub fn separator_choices(
    separator: Option<DocumentSeparator>,
    encoding: Option<DocumentEncoding>,
    chosen: Separator,
) -> Option<OpenChoices> {
    let current = separator?;
    if current.separator == chosen {
        return None;
    }
    Some(OpenChoices {
        separator: Some(chosen),
        encoding: encoding_kept_on_reload(encoding),
        ..OpenChoices::default()
    })
}

/// What choosing `chosen` in the Encoding menu opens: the file again with
/// it and the chosen separator, or nothing when the file has no encoding
/// or already uses this one.
#[must_use]
pub fn encoding_choices(
    separator: Option<DocumentSeparator>,
    encoding: Option<DocumentEncoding>,
    chosen: TextEncoding,
) -> Option<OpenChoices> {
    let current = encoding?;
    if current.encoding == chosen {
        return None;
    }
    Some(OpenChoices {
        encoding: Some(chosen),
        separator: separator_kept_on_reload(separator),
        ..OpenChoices::default()
    })
}

/// What Next sheet (or Previous sheet) opens: the workbook again at the
/// next shown sheet, wrapping; nothing with fewer than two sheets.
#[must_use]
pub fn sheet_choices(sheets: Option<&WorkerSheets>, forward: bool) -> Option<OpenChoices> {
    let sheet = sheets?.adjacent(forward)?;
    Some(OpenChoices {
        sheet: Some(sheet),
        ..OpenChoices::default()
    })
}

/// What one tab offers in the More menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuFacts {
    /// Whether the tab has a file.
    pub document: bool,
    pub tabs: usize,
    pub sheets: usize,
    pub separator: Option<Separator>,
    pub encoding: Option<TextEncoding>,
    pub columns: ColumnView,
}

/// Which More menu entries are enabled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct MenuState {
    pub close_tab: bool,
    pub next_tab: bool,
    pub sheets: bool,
    pub separator: bool,
    pub encoding: bool,
    pub hide_column: bool,
    pub show_all: bool,
}

/// The More menu's enabled entries for `facts`, as Windows greys them.
#[must_use]
pub fn menu_state(facts: &MenuFacts) -> MenuState {
    MenuState {
        close_tab: facts.document || facts.tabs > 1,
        next_tab: facts.tabs > 1,
        sheets: facts.sheets > 1,
        separator: facts.separator.is_some(),
        encoding: facts.encoding.is_some(),
        hide_column: facts.columns.can_hide_any(),
        show_all: !facts.columns.hidden.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use leanrows_core::{Separator, SortDirection, SortMode, SortPhase, SortRequest, TextEncoding};
    use leanrows_shell::columns::HiddenColumns;
    use leanrows_shell::document_engine::{
        DocumentEncoding, DocumentSeparator, EncodingOrigin, OpenChoices, SeparatorOrigin,
        SheetChoice, UiColumnKind, UiColumnLayout,
    };
    use leanrows_shell::worker::{WorkerSheets, WorkerSortState};
    use leanrows_shell::{CachedRow, DisplayCell, ImmutableRowCache};

    use super::{
        ColumnView, LOADING_TEXT, MenuFacts, MenuState, SortCommand, asked_sort, current_sort,
        encoding_choices, encoding_from_key, encoding_key, header_click, menu_state, order_changed,
        reload_choices, separator_choices, separator_from_key, separator_key, sheet_choices,
    };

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

    fn sort(committed: Option<SortRequest>, request: Option<SortRequest>) -> WorkerSortState {
        WorkerSortState {
            serial: 7,
            request,
            committed,
            phase: SortPhase::Complete,
            scanned_bytes: 1,
            source_bytes: 1,
            error: None,
        }
    }

    fn sheets(current: usize, indexes: &[usize]) -> WorkerSheets {
        WorkerSheets {
            choices: indexes
                .iter()
                .map(|index| SheetChoice {
                    index: *index,
                    name: format!("Sheet {index}"),
                })
                .collect(),
            current,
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

    #[test]
    fn sort_commands_ask_for_the_last_clicked_column() {
        let asked: Vec<Option<Option<SortRequest>>> = SortCommand::ALL
            .into_iter()
            .map(|command| command.request(3, 4))
            .collect();
        let request = |mode, direction| {
            Some(Some(SortRequest {
                column: 2,
                mode,
                direction,
            }))
        };
        assert_eq!(
            asked,
            [
                request(SortMode::Text, SortDirection::Ascending),
                request(SortMode::Text, SortDirection::Descending),
                request(SortMode::Numeric, SortDirection::Ascending),
                request(SortMode::Numeric, SortDirection::Descending),
                Some(None),
                None,
            ]
        );
        // The Row column and a column past the file ask for nothing.
        assert_eq!(SortCommand::TextAscending.request(0, 4), None);
        assert_eq!(
            SortCommand::TextAscending
                .request(4, 4)
                .map(|r| r.map(|r| r.column)),
            Some(Some(3))
        );
        assert_eq!(SortCommand::TextAscending.request(5, 4), None);
        assert_eq!(SortCommand::Restore.request(9, 0), Some(None));
        let actions: Vec<&str> = SortCommand::ALL
            .into_iter()
            .map(SortCommand::action)
            .collect();
        assert_eq!(
            actions,
            [
                "sort-text-ascending",
                "sort-text-descending",
                "sort-numbers-ascending",
                "sort-numbers-descending",
                "restore-order",
                "cancel-sort",
            ]
        );
        assert_eq!(SortCommand::Cancel.label(), "&Cancel sort");
    }

    #[test]
    fn a_header_click_sorts_the_file_column_under_it() {
        let view = fields(4, &[2]);
        // Grid column 2 shows file column 3.
        assert_eq!(header_click(&view, None, 2), Some((3, Some(TEXT_UP))));
        // Again: the direction flips and the mode stays.
        let numeric = SortRequest {
            mode: SortMode::Numeric,
            ..TEXT_UP
        };
        assert_eq!(
            header_click(&view, Some(numeric), 2),
            Some((
                3,
                Some(SortRequest {
                    direction: SortDirection::Descending,
                    ..numeric
                })
            ))
        );
        // The Row header restores source order; past the last header, nothing.
        assert_eq!(header_click(&view, Some(TEXT_UP), 0), Some((0, None)));
        assert_eq!(header_click(&view, None, 4), None);
    }

    #[test]
    fn a_new_sort_keeps_the_committed_order_until_the_worker_answers() {
        let before = sort(Some(TEXT_UP), None);
        let asked = asked_sort(9, None, Some(&before));
        assert_eq!(asked.serial, 9);
        assert_eq!(asked.request, None);
        assert_eq!(asked.committed, Some(TEXT_UP));
        assert_eq!(asked.phase, SortPhase::Extracting);
        assert_eq!(asked.error, None);
        assert_eq!(asked_sort(3, Some(TEXT_UP), None).committed, None);
        assert!(!order_changed(Some(&before), Some(&asked)));
        assert!(order_changed(None, Some(&before)));
        assert!(order_changed(Some(&before), None));
        assert!(!order_changed(None, Some(&sort(None, Some(TEXT_UP)))));
        // A click flips the sort asked for last, before the one in force.
        let numeric = SortRequest {
            mode: SortMode::Numeric,
            ..TEXT_UP
        };
        assert_eq!(
            current_sort(Some(&sort(Some(TEXT_UP), Some(numeric)))),
            Some(numeric)
        );
        assert_eq!(
            current_sort(Some(&sort(Some(TEXT_UP), None))),
            Some(TEXT_UP)
        );
        assert_eq!(current_sort(None), None);
    }

    #[test]
    fn menu_keys_name_each_separator_and_encoding_once() {
        for separator in Separator::ALL {
            assert_eq!(
                separator_from_key(separator_key(separator)),
                Some(separator)
            );
        }
        for encoding in TextEncoding::ALL {
            assert_eq!(encoding_from_key(encoding_key(encoding)), Some(encoding));
        }
        assert_eq!(separator_from_key("colon"), None);
        assert_eq!(encoding_from_key("latin-1"), None);
    }

    #[test]
    fn reopening_keeps_only_the_readers_choices() {
        let chosen = Some(DocumentSeparator {
            separator: Separator::Semicolon,
            origin: SeparatorOrigin::Chosen,
            extension_default: Separator::Comma,
        });
        let detected = Some(DocumentSeparator {
            separator: Separator::Semicolon,
            origin: SeparatorOrigin::Sample,
            extension_default: Separator::Comma,
        });
        let western = Some(DocumentEncoding {
            encoding: TextEncoding::Windows1252,
            origin: EncodingOrigin::Chosen,
        });
        let book = sheets(3, &[1, 3, 4]);
        assert_eq!(
            reload_choices(Some(&book), chosen, western),
            OpenChoices {
                sheet: Some(3),
                separator: Some(Separator::Semicolon),
                encoding: Some(TextEncoding::Windows1252),
            }
        );
        assert_eq!(reload_choices(None, detected, None), OpenChoices::default());
        // A separator: a new one keeps the chosen encoding; the same one
        // and a file without a separator open nothing.
        assert_eq!(
            separator_choices(detected, western, Separator::Pipe),
            Some(OpenChoices {
                separator: Some(Separator::Pipe),
                encoding: Some(TextEncoding::Windows1252),
                sheet: None,
            })
        );
        assert_eq!(
            separator_choices(detected, western, Separator::Semicolon),
            None
        );
        assert_eq!(separator_choices(None, western, Separator::Pipe), None);
        // An encoding keeps the chosen separator, not a detected one.
        assert_eq!(
            encoding_choices(chosen, western, TextEncoding::Utf8),
            Some(OpenChoices {
                encoding: Some(TextEncoding::Utf8),
                separator: Some(Separator::Semicolon),
                sheet: None,
            })
        );
        assert_eq!(
            encoding_choices(detected, western, TextEncoding::Utf8),
            Some(OpenChoices {
                encoding: Some(TextEncoding::Utf8),
                ..OpenChoices::default()
            })
        );
        assert_eq!(
            encoding_choices(chosen, western, TextEncoding::Windows1252),
            None
        );
        assert_eq!(encoding_choices(chosen, None, TextEncoding::Utf8), None);
        // Sheets wrap and need two.
        assert_eq!(
            sheet_choices(Some(&book), true).and_then(|choices| choices.sheet),
            Some(4)
        );
        assert_eq!(
            sheet_choices(Some(&sheets(4, &[1, 3, 4])), true).and_then(|choices| choices.sheet),
            Some(1)
        );
        assert_eq!(
            sheet_choices(Some(&sheets(1, &[1, 3, 4])), false).and_then(|choices| choices.sheet),
            Some(4)
        );
        assert_eq!(sheet_choices(Some(&sheets(1, &[1])), true), None);
        assert_eq!(sheet_choices(None, true), None);
    }

    #[test]
    fn the_more_menu_greys_what_the_tab_cannot_do() {
        let blank = MenuFacts {
            document: false,
            tabs: 1,
            sheets: 0,
            separator: None,
            encoding: None,
            columns: ColumnView::EMPTY,
        };
        assert_eq!(
            menu_state(&blank),
            MenuState {
                close_tab: false,
                next_tab: false,
                sheets: false,
                separator: false,
                encoding: false,
                hide_column: false,
                show_all: false,
            }
        );
        let csv = MenuFacts {
            document: true,
            tabs: 2,
            sheets: 1,
            separator: Some(Separator::Comma),
            encoding: Some(TextEncoding::Utf8),
            columns: fields(3, &[2]),
        };
        assert_eq!(
            menu_state(&csv),
            MenuState {
                close_tab: true,
                next_tab: true,
                sheets: false,
                separator: true,
                encoding: true,
                hide_column: true,
                show_all: true,
            }
        );
        let book = MenuFacts {
            tabs: 1,
            sheets: 2,
            separator: None,
            encoding: None,
            columns: cells(1),
            ..csv
        };
        let state = menu_state(&book);
        assert!(state.close_tab && state.sheets);
        assert!(!state.next_tab && !state.separator && !state.encoding);
        assert!(!state.hide_column && !state.show_all);
        // Two blank tabs: Close tab closes the active one.
        assert!(menu_state(&MenuFacts { tabs: 2, ..blank }).close_tab);
    }
}
