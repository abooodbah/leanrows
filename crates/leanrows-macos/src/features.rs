//! `--feature-test`: a scripted walk through find, sort, go to row and tabs.
//!
//! The walk opens the first file, then drives the app through its menus,
//! fields and header with `AppKit` events, the way a user would, and checks
//! what the grid shows after each step. It prints one JSON line and quits.
//! The macOS CI job runs it on `wide_1m_64cols.csv`, whose cell in row `r`
//! and field `c` (both from 0) is `r{r}_c{c}`.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use dispatch2::DispatchQueue;
use leanrows_core::{SortDirection, SortPhase};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSMenuItem, NSSearchField,
    NSTextField, NSWindow,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSString};

use leanrows_shell::localization::{around, strings};

use crate::app::{App, open_path, quit, run_after, with_app};
use crate::grid_view::GridView;
use crate::menus::{ENCODING_TAG_BASE, SEPARATOR_TAG_BASE, tag_of};
use crate::shortcuts::{Command, LEFT_ARROW_KEY, RIGHT_ARROW_KEY};
use leanrows_core::{Separator, TextEncoding};

/// The row the find step searches for, counted from 0.
pub const FIND_ROW: u64 = 500_000;
/// The row the go-to step types, counted from 1 as the Row column shows.
pub const GO_TO_ROW: u64 = 750_000;
/// A step that has not finished by then fails the walk.
const STEP_LIMIT: Duration = Duration::from_mins(1);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Stage {
    #[default]
    Loading,
    OneSheetKey,
    Finding,
    SortingAscending,
    SortingDescending,
    GoingTo,
    Copying,
    OpeningTab,
    ClosingTab,
    MatchCase,
    Separator,
    Encoding,
    Reloading,
    Workbook,
    NextSheet,
    PreviousSheet,
    SheetKeyInFind,
    ClosingWorkbook,
    Settings,
    Done,
}

impl Stage {
    const fn name(self) -> &'static str {
        match self {
            Self::Loading => "loading the first file",
            Self::OneSheetKey => "Option-Right on a file with one sheet",
            Self::Finding => "find",
            Self::SortingAscending => "the ascending header sort",
            Self::SortingDescending => "the descending header sort",
            Self::GoingTo => "go to row",
            Self::Copying => "copying the row",
            Self::OpeningTab => "opening the second file as a tab",
            Self::ClosingTab => "closing the tab",
            Self::MatchCase => "the Match case search",
            Self::Separator => "Separator > Semicolon",
            Self::Encoding => "Encoding > Windows-1252",
            Self::Reloading => "Reload",
            Self::Workbook => "opening the workbook",
            Self::NextSheet => "Option-Right on the workbook",
            Self::PreviousSheet => "Option-Left on the workbook",
            Self::SheetKeyInFind => "Option-Left in the find field",
            Self::ClosingWorkbook => "closing the workbook",
            Self::Settings => "zoom, theme, settings and language",
            Self::Done => "done",
        }
    }
}

/// What the walk saw. Each field stays `None` until its step ends.
#[derive(Debug, Default)]
pub struct Walk {
    pub stage: Stage,
    started: Option<Instant>,
    /// Cmd+F put the keyboard in the find field.
    pub find_focused: Option<bool>,
    /// The status strip once the first file is indexed.
    pub status_after_load: Option<String>,
    /// The display row the find landed on.
    pub find_row: Option<u64>,
    pub find_us: Option<u64>,
    /// Grid column 1 (field 0) of the first display row after one header
    /// click.
    pub ascending_first: Option<String>,
    /// The same after a second click.
    pub descending_first: Option<String>,
    /// The status strip just after the first header click, while the sort
    /// is prepared.
    pub status_after_sort_click: Option<String>,
    /// The first sort progress line the status strip showed during that
    /// sort.
    pub status_while_sorting: Option<String>,
    /// The Row column of the row go-to landed on, in the sorted view.
    pub go_to_row_number: Option<String>,
    /// Windows in the first window's tab group after the second file opened.
    pub tabs_after_open: Option<usize>,
    /// Open documents after the tab closed.
    pub documents_after_close: Option<usize>,
    /// `VoiceOver`'s name for the selected row after go-to.
    pub accessible_selected: Option<String>,
    /// The clipboard after Cmd+C on that row.
    pub copied: Option<String>,
    /// The zoom after Cmd+=, and whether the rows grew with it.
    pub zoom_after: Option<u32>,
    pub rows_grew: Option<bool>,
    /// The theme after Shift+Cmd+T.
    pub theme_after: Option<String>,
    /// The grid's body colour after that change.
    pub surface_after_theme: Option<String>,
    /// Shortcut rows in the settings window after Cmd+,.
    pub settings_rows: Option<usize>,
    /// The File menu's title and the find field's cue after Japanese was
    /// chosen in the settings window.
    pub file_menu_title: Option<String>,
    /// The Row column's header after that.
    pub row_header: Option<String>,
    /// Grid column 1's header after hiding the first field, and after
    /// showing every column again.
    pub header_after_hide: Option<String>,
    pub header_after_show: Option<String>,
    /// The file column a click on grid column 1 sorts while the first
    /// field is hidden, counted from 1.
    pub sort_column_after_hidden_click: Option<usize>,
    /// Matches of a search with Match case on.
    pub match_case_hits: Option<u64>,
    /// Data columns after Separator > Semicolon on the comma-separated file.
    pub columns_after_semicolon: Option<usize>,
    /// The encoding after Encoding > Windows-1252.
    pub encoding_after_choice: Option<String>,
    /// Whether Reload kept both choices.
    pub choices_kept_on_reload: Option<bool>,
    /// On the first file, which has one sheet: whether Option-Right left
    /// the file and the columns as they were, whether the File menu's Next
    /// sheet was on, and whether a plain Right arrow, sent the same way,
    /// scrolled the columns, which shows the keys reach the rows.
    pub one_sheet_key_kept: Option<bool>,
    pub next_sheet_on_one_sheet: Option<bool>,
    pub right_arrow_scrolled: Option<bool>,
    /// The File menu's key equivalents for Next and Previous sheet: the
    /// key's character in hex, then the modifier mask.
    pub sheet_menu_keys: Option<String>,
    /// Whether Next sheet was on with the workbook's rows holding the
    /// keyboard.
    pub next_sheet_on_workbook: Option<bool>,
    /// The workbook's shown sheet, counted from 1, before Option-Right,
    /// after it, and after Option-Left.
    pub sheet_before_next: Option<usize>,
    pub sheet_after_next: Option<usize>,
    pub sheet_after_previous: Option<usize>,
    /// In the workbook's find field: whether Next sheet was on, whether a
    /// menu item took Option-Left (when none does, the field gets it), and
    /// the shown sheet after it.
    pub next_sheet_on_in_find: Option<bool>,
    pub menu_took_key_in_find: Option<bool>,
    pub sheet_kept_in_find: Option<usize>,
    /// The serial a step waits to see replaced.
    waiting_for_serial: u64,
    pub find_cue: Option<String>,
    pub error: Option<String>,
}

fn json_text(value: Option<&str>) -> String {
    value.map_or_else(
        || "null".to_owned(),
        |text| {
            let mut out = String::from("\"");
            for character in text.chars() {
                match character {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    c if u32::from(c) < 0x20 => {
                        let _ = write!(out, "\\u{:04x}", u32::from(c));
                    }
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        },
    )
}

fn json_number<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "null".to_owned(), |number| number.to_string())
}

impl Walk {
    /// One JSON line, `null` for each step that did not finish.
    #[must_use]
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\"schema\":\"leanrows.macos-features\",",
                "\"status_after_load\":{},",
                "\"find_focused\":{},\"find_row\":{},\"find_us\":{},",
                "\"ascending_first\":{},\"descending_first\":{},",
                "\"status_after_sort_click\":{},\"status_while_sorting\":{},",
                "\"go_to_row_number\":{},",
                "\"tabs_after_open\":{},\"documents_after_close\":{},",
                "\"accessible_selected\":{},\"copied\":{},",
                "\"zoom_after\":{},\"rows_grew\":{},\"theme_after\":{},",
                "\"surface_after_theme\":{},",
                "\"settings_rows\":{},\"file_menu_title\":{},\"find_cue\":{},",
                "\"row_header\":{},\"header_after_hide\":{},\"header_after_show\":{},",
                "\"sort_column_after_hidden_click\":{},",
                "\"match_case_hits\":{},\"columns_after_semicolon\":{},",
                "\"encoding_after_choice\":{},\"choices_kept_on_reload\":{},",
                "\"one_sheet_key_kept\":{},\"next_sheet_on_one_sheet\":{},",
                "\"right_arrow_scrolled\":{},",
                "\"sheet_menu_keys\":{},\"next_sheet_on_workbook\":{},",
                "\"sheet_before_next\":{},\"sheet_after_next\":{},\"sheet_after_previous\":{},",
                "\"next_sheet_on_in_find\":{},\"menu_took_key_in_find\":{},",
                "\"sheet_kept_in_find\":{},",
                "\"error\":{}}}"
            ),
            json_text(self.status_after_load.as_deref()),
            json_number(self.find_focused),
            json_number(self.find_row),
            json_number(self.find_us),
            json_text(self.ascending_first.as_deref()),
            json_text(self.descending_first.as_deref()),
            json_text(self.status_after_sort_click.as_deref()),
            json_text(self.status_while_sorting.as_deref()),
            json_text(self.go_to_row_number.as_deref()),
            json_number(self.tabs_after_open),
            json_number(self.documents_after_close),
            json_text(self.accessible_selected.as_deref()),
            json_text(self.copied.as_deref()),
            json_number(self.zoom_after),
            json_number(self.rows_grew),
            json_text(self.theme_after.as_deref()),
            json_text(self.surface_after_theme.as_deref()),
            json_number(self.settings_rows),
            json_text(self.file_menu_title.as_deref()),
            json_text(self.find_cue.as_deref()),
            json_text(self.row_header.as_deref()),
            json_text(self.header_after_hide.as_deref()),
            json_text(self.header_after_show.as_deref()),
            json_number(self.sort_column_after_hidden_click),
            json_number(self.match_case_hits),
            json_number(self.columns_after_semicolon),
            json_text(self.encoding_after_choice.as_deref()),
            json_number(self.choices_kept_on_reload),
            json_number(self.one_sheet_key_kept),
            json_number(self.next_sheet_on_one_sheet),
            json_number(self.right_arrow_scrolled),
            json_text(self.sheet_menu_keys.as_deref()),
            json_number(self.next_sheet_on_workbook),
            json_number(self.sheet_before_next),
            json_number(self.sheet_after_next),
            json_number(self.sheet_after_previous),
            json_number(self.next_sheet_on_in_find),
            json_number(self.menu_took_key_in_find),
            json_number(self.sheet_kept_in_find),
            json_text(self.error.as_deref()),
        )
    }
}

impl App {
    /// Moves the walk on when the step it waits for has finished. Called
    /// after each worker drain and each frame; the next step's events are
    /// sent on a later main-queue turn, outside the app's borrow.
    pub(crate) fn walk_tick(&mut self) {
        let Some(doc) = self.docs.first() else {
            return;
        };
        match self.walk.stage {
            Stage::Loading if doc.scan_complete && doc.rows > 0 => {
                self.walk.status_after_load = Some(doc.status_text());
                self.begin(Stage::OneSheetKey);
                later(option_right_on_one_sheet);
            }
            Stage::Finding if doc.active_row.is_some() => {
                self.walk.find_row = doc.active_row;
                self.walk.find_us = self.walk.started.map(crate::grid_view::elapsed_us);
                self.begin(Stage::SortingAscending);
                later(|| click_header(1));
            }
            Stage::SortingAscending => {
                let status = doc.status_text();
                if self.walk.status_while_sorting.is_none()
                    && status.starts_with(sort_progress_start())
                {
                    self.walk.status_while_sorting = Some(status);
                }
                if let Some(text) = sorted_first(self, SortDirection::Ascending) {
                    self.walk.ascending_first = Some(text);
                    self.begin(Stage::SortingDescending);
                    later(|| click_header(1));
                }
            }
            Stage::SortingDescending => {
                if let Some(text) = sorted_first(self, SortDirection::Descending)
                    && self.walk.ascending_first.as_ref() != Some(&text)
                {
                    self.walk.descending_first = Some(text);
                    self.begin(Stage::GoingTo);
                    later(go_to_by_keyboard);
                }
            }
            Stage::GoingTo => {
                if let Some(row) = doc.active_row
                    && let Some(text) = doc.grid.cell_text(row, 0)
                {
                    self.walk.go_to_row_number = Some(text);
                    self.walk.accessible_selected = doc.grid.selected_row_name();
                    self.begin(Stage::Copying);
                    later(copy_by_keyboard);
                }
            }
            Stage::OpeningTab => {
                if self.docs.len() == 2 && self.docs[1].rows > 0 {
                    self.walk.tabs_after_open = doc
                        .window
                        .tabbedWindows()
                        .map_or(Some(1), |windows| Some(windows.count()));
                    self.begin(Stage::ClosingTab);
                    later(close_last_window);
                }
            }
            Stage::ClosingTab if self.docs.len() == 1 => {
                self.walk.documents_after_close = Some(self.docs.len());
                self.begin(Stage::MatchCase);
                later(hide_and_show_then_match_case);
            }
            Stage::MatchCase => {
                if let Some(hits) = doc.finished_search_hits() {
                    self.walk.match_case_hits = Some(hits);
                    self.begin(Stage::Separator);
                    later(|| {
                        crate::app::run_command(Command::MatchCase);
                        crate::app::run_tag(
                            SEPARATOR_TAG_BASE
                                + choice_index(&Separator::ALL, &Separator::Semicolon),
                        );
                    });
                }
            }
            _ => self.choices_tick(),
        }
    }

    /// The walk's steps through the File menu's choices: Separator,
    /// Encoding, Reload, and a workbook's Next sheet.
    fn choices_tick(&mut self) {
        let Some(doc) = self.docs.first() else {
            return;
        };
        match self.walk.stage {
            Stage::Separator => {
                let choices = doc.choices();
                let semicolon = choices
                    .separator
                    .is_some_and(|current| current.separator == Separator::Semicolon);
                if semicolon && doc.data_columns > 0 {
                    self.walk.columns_after_semicolon = Some(doc.data_columns);
                    self.begin(Stage::Encoding);
                    later(|| {
                        crate::app::run_tag(
                            ENCODING_TAG_BASE
                                + choice_index(&TextEncoding::ALL, &TextEncoding::Windows1252),
                        );
                    });
                }
            }
            Stage::Encoding => {
                if let Some(encoding) = doc
                    .choices()
                    .encoding
                    .filter(|current| current.encoding == TextEncoding::Windows1252)
                {
                    self.walk.encoding_after_choice = Some(encoding.encoding.name().to_owned());
                    self.walk.waiting_for_serial = doc.serial;
                    self.begin(Stage::Reloading);
                    later(|| crate::app::run_command(Command::Reload));
                }
            }
            Stage::Reloading if doc.serial != self.walk.waiting_for_serial => {
                let choices = doc.choices();
                if let (Some(separator), Some(encoding)) = (choices.separator, choices.encoding) {
                    self.walk.choices_kept_on_reload = Some(
                        separator.separator == Separator::Semicolon
                            && encoding.encoding == TextEncoding::Windows1252,
                    );
                    self.begin(Stage::Workbook);
                    later(open_third_file);
                }
            }
            Stage::Workbook => {
                if let Some(book) = self.docs.get(1)
                    && let Some((position, _)) = book.choices().sheets
                {
                    self.walk.sheet_before_next = Some(position + 1);
                    self.walk.waiting_for_serial = book.serial;
                    self.begin(Stage::NextSheet);
                    later(option_right_on_the_workbook_rows);
                }
            }
            Stage::NextSheet => {
                if let Some(book) = self.docs.get(1)
                    && book.serial != self.walk.waiting_for_serial
                    && let Some((position, _)) = book.choices().sheets
                {
                    self.walk.sheet_after_next = Some(position + 1);
                    self.walk.waiting_for_serial = book.serial;
                    self.begin(Stage::PreviousSheet);
                    // Wherever the keyboard is once the sheet opened.
                    later(|| {
                        let _ = option_arrow_on(1, false);
                    });
                }
            }
            Stage::PreviousSheet => {
                if let Some(book) = self.docs.get(1)
                    && book.serial != self.walk.waiting_for_serial
                    && let Some((position, _)) = book.choices().sheets
                {
                    self.walk.sheet_after_previous = Some(position + 1);
                    self.begin(Stage::SheetKeyInFind);
                    later(option_left_in_find);
                }
            }
            Stage::ClosingWorkbook if self.docs.len() == 1 => {
                self.begin(Stage::Settings);
                later(zoom_theme_and_settings);
            }
            _ => {}
        }
    }

    fn begin(&mut self, stage: Stage) {
        self.walk.stage = stage;
        self.walk.started = Some(Instant::now());
        run_after(STEP_LIMIT, move || {
            let _ = with_app(|app| {
                if app.walk.stage == stage {
                    app.fail(&format!("{} did not finish in time", stage.name()));
                }
            });
        });
    }
}

/// Grid column 1 of display row 0 once a sort by field 0 in `direction` is
/// committed and complete, and the first row is cached.
fn sorted_first(app: &App, direction: SortDirection) -> Option<String> {
    let doc = app.docs.first()?;
    let sort = doc.sort.as_ref()?;
    let committed = sort.committed?;
    if sort.phase != SortPhase::Complete
        || committed.column != 0
        || committed.direction != direction
    {
        return None;
    }
    doc.grid.cell_text(0, 1)
}

fn later(step: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(step);
}

struct Controls {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    grid: Retained<GridView>,
    find: Retained<NSSearchField>,
    goto: Retained<NSTextField>,
}

fn controls() -> Option<Controls> {
    with_app(|app| {
        let doc = app.docs.first()?;
        Some(Controls {
            mtm: app.mtm,
            window: doc.window.clone(),
            grid: doc.grid.clone(),
            find: doc.find.clone(),
            goto: doc.goto.clone(),
        })
    })
    .flatten()
}

fn fail_walk(message: &str) {
    let _ = with_app(|app| app.fail(message));
}

/// A key press with Command, sent through the menu bar as `AppKit` sends one.
fn command_key(controls: &Controls, key: &str) -> bool {
    command_key_with(controls, key, NSEventModifierFlags::Command)
}

fn command_key_with(controls: &Controls, key: &str, modifiers: NSEventModifierFlags) -> bool {
    let key = NSString::from_str(key);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::new(0.0, 0.0),
        modifiers,
        0.0,
        controls.window.windowNumber(),
        None,
        &key,
        &key,
        false,
        0,
    );
    let menu = NSApplication::sharedApplication(controls.mtm).mainMenu();
    match (event, menu) {
        (Some(event), Some(menu)) => menu.performKeyEquivalent(&event),
        _ => false,
    }
}

/// Types `text` into `field` and presses Return.
fn submit(field: &NSTextField, text: &str) {
    field.setStringValue(&NSString::from_str(text));
    let target = field.target();
    let target: Option<&AnyObject> = target.as_deref();
    // SAFETY: the field's own action and target, set when the window was
    // built; the action takes the sender.
    #[allow(unsafe_code)]
    unsafe {
        field.sendAction_to(field.action(), target);
    }
}

fn find_by_keyboard() {
    let Some(controls) = controls() else {
        return fail_walk("no window for find");
    };
    if !command_key(&controls, "f") {
        return fail_walk("Cmd+F found no menu item");
    }
    let focused = controls.find.currentEditor().is_some();
    let _ = with_app(|app| app.walk.find_focused = Some(focused));
    let needle = format!("r{FIND_ROW}_c7");
    submit(&controls.find, &needle);
}

/// A primary click on the header of grid column `column`.
fn click_header(column: usize) {
    let Some(controls) = controls() else {
        return fail_walk("no window for the header click");
    };
    controls.grid.scroll_to_row(0);
    let Some(location) = controls.grid.header_point_in_window(column) else {
        return fail_walk("the header has no such column");
    };
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDown,
        location,
        NSEventModifierFlags::empty(),
        0.0,
        controls.window.windowNumber(),
        None,
        0,
        1,
        1.0,
    );
    match event {
        Some(event) => controls.grid.mouseDown(&event),
        None => fail_walk("could not make a mouse event"),
    }
    let _ = with_app(|app| {
        if app.walk.status_after_sort_click.is_none() {
            app.walk.status_after_sort_click = app.docs.first().map(crate::doc::Doc::status_text);
        }
    });
}

/// How a running sort's status line starts in the language shown, before
/// the sort's name: "Sorting " in English.
fn sort_progress_start() -> &'static str {
    around(strings().mac_sort_progress, "sort").0
}

fn go_to_by_keyboard() {
    let Some(controls) = controls() else {
        return fail_walk("no window for go to row");
    };
    let _ = with_app(|app| {
        if let Some(doc) = app.docs.first_mut() {
            doc.active_row = None;
        }
    });
    if !command_key(&controls, "l") {
        return fail_walk("Cmd+L found no menu item");
    }
    submit(&controls.goto, &GO_TO_ROW.to_string());
}

fn copy_by_keyboard() {
    let Some(controls) = controls() else {
        return fail_walk("no window to copy from");
    };
    if !command_key(&controls, "c") {
        return fail_walk("Cmd+C found no menu item");
    }
    // SAFETY: an AppKit constant naming plain text.
    #[allow(unsafe_code)]
    let kind = unsafe { objc2_app_kit::NSPasteboardTypeString };
    let copied = objc2_app_kit::NSPasteboard::generalPasteboard()
        .stringForType(kind)
        .map(|text| text.to_string());
    let _ = with_app(|app| {
        app.walk.copied = copied;
        app.begin(Stage::OpeningTab);
    });
    open_second_file();
}

/// Cmd+= and Shift+Cmd+T, then Cmd+, and the language pop-up.
fn zoom_theme_and_settings() {
    let Some(controls) = controls() else {
        return fail_walk("no window for the settings steps");
    };
    let before = controls.grid.row_height();
    if !command_key(&controls, "=") {
        return fail_walk("Cmd+= found no menu item");
    }
    let after = controls.grid.row_height();
    let zoom = controls.grid.zoom();
    if !command_key_with(
        &controls,
        "t",
        NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
    ) {
        return fail_walk("Shift+Cmd+T found no menu item");
    }
    if !command_key(&controls, ",") {
        return fail_walk("Cmd+, found no menu item");
    }
    let found = with_app(|app| {
        app.walk.zoom_after = Some(zoom);
        app.walk.rows_grew = Some(after > before);
        app.walk.theme_after = Some(app.prefs.theme.name().to_owned());
        app.walk.surface_after_theme = app.docs.first().map(|doc| doc.grid.surface_hex());
        app.settings.as_ref().map(|settings| {
            (
                settings.panel.isVisible(),
                settings.shortcut_rows,
                settings.language.clone(),
            )
        })
    })
    .flatten();
    let Some((visible, rows, language)) = found else {
        return fail_walk("Cmd+, opened no settings window");
    };
    let _ = with_app(|app| app.walk.settings_rows = visible.then_some(rows));
    // Japanese is the fourth choice: System, English, Simplified Chinese,
    // Japanese, then Russian.
    language.selectItemAtIndex(3);
    let target = language.target();
    // SAFETY: the pop-up's own action and target; the action takes the
    // sender.
    #[allow(unsafe_code)]
    unsafe {
        language.sendAction_to(language.action(), target.as_deref());
    }
    run_after(Duration::from_millis(300), || {
        let Some(controls) = self::controls() else {
            return fail_walk("no window after the language change");
        };
        let title = NSApplication::sharedApplication(controls.mtm)
            .mainMenu()
            .and_then(|bar| bar.itemAtIndex(1))
            .map(|item| item.title().to_string());
        let cue = controls.find.placeholderString().map(|cue| cue.to_string());
        let row_header = controls.grid.header_title(0);
        let _ = with_app(|app| {
            app.walk.file_menu_title = title;
            app.walk.row_header = row_header;
            app.walk.find_cue = cue;
            app.walk.stage = Stage::Done;
            println!("{}", app.walk.to_json());
        });
        DispatchQueue::main().exec_async(|| quit(0));
    });
}

/// Hides the first field from its header menu and shows it again, then
/// turns Match case on and searches for an upper-case text no cell holds.
fn hide_and_show_then_match_case() {
    let Some(controls) = controls() else {
        return fail_walk("no window for the column steps");
    };
    crate::app::header_menu_command(1, crate::app::COLUMN_HIDE);
    let hidden = controls.grid.header_title(1);
    // A click on grid column 1 now sorts the second field; the sort is
    // cancelled at once.
    click_header(1);
    let sorted = with_app(|app| {
        app.docs.first().and_then(|doc| {
            doc.sort
                .as_ref()
                .and_then(|sort| sort.request)
                .map(|request| request.column + 1)
        })
    })
    .flatten();
    crate::app::header_menu_command(2, crate::app::SORT_CANCEL);
    crate::app::header_menu_command(1, crate::app::COLUMN_SHOW_ALL);
    let shown = controls.grid.header_title(1);
    let _ = with_app(|app| {
        app.walk.header_after_hide = hidden;
        app.walk.sort_column_after_hidden_click = sorted;
        app.walk.header_after_show = shown;
    });
    crate::app::run_command(Command::MatchCase);
    submit(&controls.find, &format!("R{FIND_ROW}_C7"));
}

/// The place of `value` in `all`, as a menu tag offset.
fn choice_index<T: PartialEq>(all: &[T], value: &T) -> isize {
    all.iter()
        .position(|candidate| candidate == value)
        .and_then(|index| isize::try_from(index).ok())
        .unwrap_or(-1)
}

fn open_third_file() {
    let Some(path) = with_app(|app| app.third.clone()).flatten() else {
        return fail_walk("the feature test needs a third file");
    };
    open_path(&path);
}

fn open_second_file() {
    let Some(path) = with_app(|app| app.second.clone()).flatten() else {
        return fail_walk("the feature test needs a second file");
    };
    open_path(&path);
}

/// ⌥← or ⌥→ as the keyboard sends it, to document `index`'s window, routed
/// as `AppKit` routes a key press: the menu bar's key equivalents first,
/// then, if no item took it, the window, which hands it to its first
/// responder. Arrow keys carry the function and keypad flags. Returns
/// whether a menu item took the key.
fn option_arrow_on(index: usize, forward: bool) -> bool {
    arrow_on(index, forward, true)
}

/// The Left or Right arrow, with Option when `option`, routed as
/// [`option_arrow_on`] routes it.
fn arrow_on(index: usize, forward: bool, option: bool) -> bool {
    let Some((mtm, window)) =
        with_app(|app| app.docs.get(index).map(|doc| (app.mtm, doc.window.clone()))).flatten()
    else {
        fail_walk("no window for the Option key");
        return false;
    };
    let (code, key) = if forward {
        (0x7C, RIGHT_ARROW_KEY)
    } else {
        (0x7B, LEFT_ARROW_KEY)
    };
    let characters = NSString::from_str(key);
    let option = if option {
        NSEventModifierFlags::Option.0
    } else {
        0
    };
    let flags = NSEventModifierFlags(
        option | NSEventModifierFlags::NumericPad.0 | NSEventModifierFlags::Function.0,
    );
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::new(0.0, 0.0),
        flags,
        0.0,
        window.windowNumber(),
        None,
        &characters,
        &characters,
        false,
        code,
    );
    let Some(event) = event else {
        fail_walk("could not make a key event");
        return false;
    };
    let took = NSApplication::sharedApplication(mtm)
        .mainMenu()
        .is_some_and(|menu| menu.performKeyEquivalent(&event));
    if !took {
        window.sendEvent(&event);
    }
    took
}

/// The File menu's item for `command`, checked by the menu's own
/// validation as when it opens or takes a key.
fn file_menu_item(mtm: MainThreadMarker, command: Command) -> Option<Retained<NSMenuItem>> {
    let file = NSApplication::sharedApplication(mtm)
        .mainMenu()?
        .itemAtIndex(1)?
        .submenu()?;
    file.update();
    file.itemWithTag(tag_of(command))
}

fn next_sheet_on(mtm: MainThreadMarker) -> Option<bool> {
    file_menu_item(mtm, Command::NextSheet).map(|item| item.isEnabled())
}

/// The key equivalent of `command`'s File menu item: the character in hex
/// and the modifier mask.
fn menu_key(mtm: MainThreadMarker, command: Command) -> String {
    file_menu_item(mtm, command).map_or_else(String::new, |item| {
        let key = item.keyEquivalent().to_string();
        let hex: Vec<String> = key
            .chars()
            .map(|c| format!("{:04X}", u32::from(c)))
            .collect();
        format!("{}+{}", hex.join(""), item.keyEquivalentModifierMask().0)
    })
}

/// The first file has one sheet: Option-Right with its rows holding the
/// keyboard must open nothing and leave the columns where they were.
fn option_right_on_one_sheet() {
    let Some(controls) = controls() else {
        return fail_walk("no window for the one-sheet key");
    };
    controls.window.makeFirstResponder(Some(&controls.grid));
    let next_on = next_sheet_on(controls.mtm);
    let before = with_app(|app| app.docs.first().map(|doc| doc.serial)).flatten();
    let offset = controls.grid.columns_offset();
    let _ = option_arrow_on(0, true);
    run_after(Duration::from_millis(300), move || {
        let after = with_app(|app| {
            app.docs
                .first()
                .map(|doc| (doc.serial, doc.grid.columns_offset()))
        })
        .flatten();
        let kept = before.is_some_and(|serial| after == Some((serial, offset)));
        let _ = with_app(|app| {
            app.walk.one_sheet_key_kept = Some(kept);
            app.walk.next_sheet_on_one_sheet = next_on;
        });
        // The same route with a plain Right arrow scrolls the columns.
        let _ = arrow_on(0, true, false);
        run_after(Duration::from_millis(300), move || {
            let scrolled = with_app(|app| app.docs.first().map(|doc| doc.grid.columns_offset()))
                .flatten()
                .is_some_and(|now| now > offset);
            let _ = arrow_on(0, false, false);
            let _ = with_app(|app| {
                app.walk.right_arrow_scrolled = Some(scrolled);
                app.begin(Stage::Finding);
            });
            later(find_by_keyboard);
        });
    });
}

/// The workbook's rows take the keyboard, then Option-Right.
fn option_right_on_the_workbook_rows() {
    let Some((mtm, window, grid)) = with_app(|app| {
        app.docs
            .get(1)
            .map(|doc| (app.mtm, doc.window.clone(), doc.grid.clone()))
    })
    .flatten() else {
        return fail_walk("no workbook window");
    };
    window.makeFirstResponder(Some(&grid));
    let keys = format!(
        "{} {}",
        menu_key(mtm, Command::NextSheet),
        menu_key(mtm, Command::PreviousSheet)
    );
    let on = next_sheet_on(mtm);
    let _ = with_app(|app| {
        app.walk.sheet_menu_keys = Some(keys);
        app.walk.next_sheet_on_workbook = on;
    });
    let _ = option_arrow_on(1, true);
}

/// The workbook's find field has the keyboard: Next sheet must be off, no
/// menu item may take Option-Left, so the field gets it, and no sheet may
/// open.
fn option_left_in_find() {
    let Some((mtm, window, find)) = with_app(|app| {
        app.docs
            .get(1)
            .map(|doc| (app.mtm, doc.window.clone(), doc.find.clone()))
    })
    .flatten() else {
        return fail_walk("no workbook window");
    };
    find.setStringValue(&NSString::from_str("ab cd"));
    window.makeFirstResponder(Some(&find));
    let on = next_sheet_on(mtm);
    let before = with_app(|app| app.docs.get(1).map(|doc| doc.serial)).flatten();
    let took = option_arrow_on(1, false);
    run_after(Duration::from_millis(500), move || {
        let _ = with_app(|app| {
            app.walk.next_sheet_on_in_find = on;
            app.walk.menu_took_key_in_find = Some(took);
            if let Some(book) = app.docs.get(1)
                && Some(book.serial) == before
            {
                app.walk.sheet_kept_in_find =
                    book.choices().sheets.map(|(position, _)| position + 1);
            }
            app.begin(Stage::ClosingWorkbook);
        });
        later(close_last_window);
    });
}

fn close_last_window() {
    let Some(window) = with_app(|app| app.docs.last().map(|doc| doc.window.clone())).flatten()
    else {
        return fail_walk("no tab to close");
    };
    window.performClose(None);
}

#[cfg(test)]
mod tests {
    use super::Walk;

    #[test]
    fn an_unfinished_walk_is_one_json_line_with_nulls() {
        let walk = Walk {
            find_row: Some(500_000),
            ascending_first: Some("r0_c1".to_owned()),
            error: Some("go to row did not \"finish\"".to_owned()),
            ..Walk::default()
        };
        assert_eq!(
            walk.to_json(),
            concat!(
                "{\"schema\":\"leanrows.macos-features\",",
                "\"status_after_load\":null,",
                "\"find_focused\":null,\"find_row\":500000,\"find_us\":null,",
                "\"ascending_first\":\"r0_c1\",\"descending_first\":null,",
                "\"status_after_sort_click\":null,\"status_while_sorting\":null,",
                "\"go_to_row_number\":null,",
                "\"tabs_after_open\":null,\"documents_after_close\":null,",
                "\"accessible_selected\":null,\"copied\":null,",
                "\"zoom_after\":null,\"rows_grew\":null,\"theme_after\":null,",
                "\"surface_after_theme\":null,",
                "\"settings_rows\":null,\"file_menu_title\":null,\"find_cue\":null,",
                "\"row_header\":null,\"header_after_hide\":null,\"header_after_show\":null,",
                "\"sort_column_after_hidden_click\":null,",
                "\"match_case_hits\":null,\"columns_after_semicolon\":null,",
                "\"encoding_after_choice\":null,\"choices_kept_on_reload\":null,",
                "\"one_sheet_key_kept\":null,\"next_sheet_on_one_sheet\":null,",
                "\"right_arrow_scrolled\":null,",
                "\"sheet_menu_keys\":null,\"next_sheet_on_workbook\":null,",
                "\"sheet_before_next\":null,\"sheet_after_next\":null,\"sheet_after_previous\":null,",
                "\"next_sheet_on_in_find\":null,\"menu_took_key_in_find\":null,",
                "\"sheet_kept_in_find\":null,",
                "\"error\":\"go to row did not \\\"finish\\\"\"}"
            )
        );
    }
}
