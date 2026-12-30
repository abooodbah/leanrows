//! The application: its menus, its documents, and the test modes.
//!
//! Each document (`crate::doc::Doc`) owns a window and a worker. A worker's
//! wake function queues one drain of that document on the main dispatch
//! queue; the drain applies every waiting event and asks for the rows its
//! grid shows when they are not cached.
//!
//! The app makes no network request: there is no update check, telemetry or
//! account, and nothing a file names is fetched.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchTime};
use leanrows_core::{Separator, SortDirection, SortMode, SortRequest, TextEncoding};
use leanrows_shell::choices::{encoding_menu_label, separator_menu_label};
use leanrows_shell::localization::{LanguageSetting, fill, set_current, strings};
use leanrows_shell::places;
use leanrows_shell::tabs::MAX_OPEN_TABS;
use leanrows_shell::worker::{QueryDirection, Worker};
use leanrows_shell::zoom::step_zoom;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags, NSMenu,
    NSOpenPanel, NSView,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSUserDefaults};

use crate::args::{Arguments, Mode};
use crate::doc::{Doc, FileChoices};
use crate::features::Walk;
use crate::grid_view::{FrameRecord, GridView, elapsed_us};
use crate::measure::Measurement;
use crate::memory::{phys_footprint, trim_heap};
use crate::menus::{
    ENCODING_TAG_BASE, HIDE_TAG_BASE, SEPARATOR_TAG_BASE, TAB_TAG_BASE, add_item, command_for_tag,
    plain,
};
use crate::prefs::{Prefs, store, system_language_tag};
use crate::settings_window::SettingsWindow;
use crate::shortcuts::Command;
use leanrows_shell::themes::{
    DARK, DIM, DUSK, EffectiveTheme, LIGHT, ThemeColors, ThemeMode, select_effective_theme,
};

/// A test run that has not finished by then fails.
const TEST_DEADLINE: Duration = Duration::from_mins(5);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Where a `--measure-test` run is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    /// Waiting for the first rows and the complete index.
    Loading,
    /// Jumped to the last row at this instant; waiting for its rows.
    Jumping(Instant),
    /// The last rows were drawn; waiting for the frame to finish.
    Landed,
    /// Jumped back to the first row; waiting for its rows.
    Returning,
    Done,
}

pub(crate) struct App {
    pub(crate) mtm: MainThreadMarker,
    pub(crate) started: Instant,
    pub(crate) mode: Mode,
    pub(crate) docs: Vec<Doc>,
    next_id: u32,
    delegate: Retained<delegate::Delegate>,
    pub(crate) measurement: Measurement,
    pub(crate) step: Step,
    drawn_once: bool,
    pub(crate) walk: Walk,
    /// The second file of a feature run, opened as a tab during the walk.
    pub(crate) second: Option<PathBuf>,
    /// The third file of a feature run, a workbook, opened as a tab.
    pub(crate) third: Option<PathBuf>,
    pub(crate) prefs: Prefs,
    /// Where the settings are saved; `None` in the test modes.
    store: Option<Retained<NSUserDefaults>>,
    /// The remembered places' store: the reader's own in an ordinary run,
    /// and only the one a test names in the test modes.
    places: Option<PathBuf>,
    pub(crate) settings: Option<SettingsWindow>,
    /// Match case in the Find menu, for every window, as the Windows
    /// window's one Find box has one setting. Not saved, as on Windows.
    pub(crate) match_case: bool,
}

/// Sort menu commands, in the order the Windows header menu lists them.
const SORT_TEXT_ASCENDING: isize = 0;
const SORT_TEXT_DESCENDING: isize = 1;
const SORT_NUMBERS_ASCENDING: isize = 2;
const SORT_NUMBERS_DESCENDING: isize = 3;
const SORT_SOURCE_ORDER: isize = 4;
pub(crate) const SORT_CANCEL: isize = 5;
/// The header menu's column commands, after the sort ones, as on Windows.
pub(crate) const COLUMN_HIDE: isize = 6;
pub(crate) const COLUMN_SHOW_ALL: isize = 7;
const SORT_COMMANDS: isize = 8;

#[allow(unsafe_code)]
mod delegate {
    use super::{AnyObject, MainThreadMarker, Retained, msg_send};
    use objc2::{MainThreadOnly, define_class};
    use objc2_app_kit::{
        NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSMenu, NSMenuDelegate,
        NSWindowDelegate,
    };
    use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSURL};

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and `Delegate`
        // does not implement `Drop`.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        pub struct Delegate;

        // SAFETY: `NSObjectProtocol` has no safety requirements.
        unsafe impl NSObjectProtocol for Delegate {}

        // SAFETY: each method's signature is the protocol's.
        unsafe impl NSApplicationDelegate for Delegate {
            #[unsafe(method(application:openURLs:))]
            fn open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
                for url in urls {
                    if let Some(path) = url.to_file_path() {
                        super::open_path(&path);
                    }
                }
            }

            #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
            fn terminate_after_last_window(&self, _application: &NSApplication) -> bool {
                true
            }

            #[unsafe(method(applicationShouldTerminate:))]
            fn should_terminate(
                &self,
                _application: &NSApplication,
            ) -> NSApplicationTerminateReply {
                super::shut_down();
                NSApplicationTerminateReply::TerminateNow
            }
        }

        // SAFETY: each method's signature is the protocol's.
        unsafe impl NSMenuDelegate for Delegate {
            /// The Hide column submenu lists the key window's shown columns
            /// each time it opens.
            #[unsafe(method(menuNeedsUpdate:))]
            fn menu_needs_update(&self, menu: &NSMenu) {
                super::fill_menu(menu);
            }
        }

        // SAFETY: each method's signature is the protocol's.
        unsafe impl NSWindowDelegate for Delegate {
            #[unsafe(method(windowWillClose:))]
            fn window_will_close(&self, notification: &NSNotification) {
                super::window_closing(notification);
            }
        }

        impl Delegate {
            /// Next and Previous sheet are on only while they can act; every
            /// other item stays on, as before.
            #[unsafe(method(validateMenuItem:))]
            fn validate_menu_item(&self, item: &objc2_app_kit::NSMenuItem) -> bool {
                super::menu_item_acts(item.tag())
            }

            #[unsafe(method(menuCommand:))]
            fn menu_command(&self, sender: Option<&AnyObject>) {
                if let Some(tag) = super::tag_of_sender(sender) {
                    super::run_tag(tag);
                }
            }

            #[unsafe(method(themeChosen:))]
            fn theme_chosen(&self, sender: Option<&AnyObject>) {
                if let Some(index) = super::selected_index(sender) {
                    super::choose_theme(index);
                }
            }

            #[unsafe(method(languageChosen:))]
            fn language_chosen(&self, sender: Option<&AnyObject>) {
                if let Some(index) = super::selected_index(sender) {
                    super::choose_language(index);
                }
            }

            #[unsafe(method(forgetPlaces:))]
            fn forget_places(&self, _sender: Option<&AnyObject>) {
                super::forget_places();
            }

            #[unsafe(method(findSubmitted:))]
            fn find_submitted(&self, _sender: Option<&AnyObject>) {
                super::find_from_field();
            }

            #[unsafe(method(goToSubmitted:))]
            fn go_to_submitted(&self, _sender: Option<&AnyObject>) {
                super::with_key_doc(crate::doc::Doc::go_to);
            }

            /// Esc in the find or go-to field goes back to the rows.
            #[unsafe(method(control:textView:doCommandBySelector:))]
            fn control_command(
                &self,
                _control: &AnyObject,
                _view: &AnyObject,
                command: objc2::runtime::Sel,
            ) -> bool {
                if command == objc2::sel!(cancelOperation:) {
                    super::with_key_doc(|doc| {
                        doc.window.makeFirstResponder(Some(&doc.grid));
                    });
                    true
                } else {
                    false
                }
            }

            #[unsafe(method(sortMenu:))]
            fn sort_menu(&self, sender: Option<&AnyObject>) {
                if let Some(item) =
                    sender.and_then(|s| s.downcast_ref::<objc2_app_kit::NSMenuItem>())
                {
                    super::sort_command(item.tag());
                }
            }
        }
    );

    impl Delegate {
        pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: `init` is NSObject's designated initializer.
            unsafe { msg_send![super(this), init] }
        }
    }
}

/// Runs the app until it quits. Returns the exit code for a test mode.
#[must_use]
pub fn run(arguments: &Arguments, started: Instant) -> i32 {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("leanrows-macos must start on the main thread");
        return 1;
    };
    let application = NSApplication::sharedApplication(mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let delegate = delegate::Delegate::new(mtm);
    application.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    // The test modes start from the defaults in Light, whatever this Mac
    // is set to, and save nothing.
    let store = (arguments.mode == Mode::Normal).then(store).flatten();
    let prefs = store.as_deref().map_or(
        Prefs {
            theme: ThemeMode::Light,
            ..Prefs::defaults()
        },
        Prefs::load,
    );
    set_current(prefs.language.resolve(&system_language_tag()));
    crate::menus::install(mtm, &delegate, prefs.theme, false);

    APP.with(|cell| {
        *cell.borrow_mut() = Some(App {
            mtm,
            started,
            mode: arguments.mode.clone(),
            docs: Vec::new(),
            next_id: 1,
            delegate,
            measurement: Measurement::default(),
            step: Step::Loading,
            drawn_once: false,
            walk: Walk::default(),
            second: arguments.paths.get(1).cloned(),
            third: arguments.paths.get(2).cloned(),
            prefs,
            store,
            places: if arguments.mode == Mode::Normal {
                places::default_file()
            } else {
                places::test_file()
            },
            settings: None,
            match_case: false,
        });
    });

    // An empty window first, so the window shows before any file is read.
    let _ = with_app(App::new_doc);
    #[allow(deprecated, reason = "an unbundled launch must activate itself")]
    application.activateIgnoringOtherApps(true);

    let first_only = arguments.mode != Mode::Normal;
    for (index, path) in arguments.paths.iter().enumerate() {
        if first_only && index > 0 {
            break;
        }
        open_path(path);
    }
    if arguments.mode != Mode::Normal {
        run_after(TEST_DEADLINE, || {
            fail_test("the test did not finish in time");
        });
    }
    application.run();
    0
}

fn show_open_panel() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(true);
    panel.setCanChooseDirectories(false);
    if panel.runModal() == objc2_app_kit::NSModalResponseOK {
        for url in &panel.URLs() {
            if let Some(path) = url.to_file_path() {
                open_path(&path);
            }
        }
    }
}

/// Opens `path` in the empty window if there is one, or in a new window that
/// macOS adds as a tab of the front one.
pub(crate) fn open_path(path: &Path) {
    let _ = with_app(|app| {
        let reuse = app.docs.iter().position(|doc| doc.path.is_none());
        let index = match reuse {
            Some(index) => index,
            None if app.docs.len() >= MAX_OPEN_TABS => {
                if let Some(doc) = app.docs.first() {
                    doc.set_status(&fill(
                        strings().status_tabs_limit,
                        &[("count", &MAX_OPEN_TABS)],
                    ));
                }
                return;
            }
            None => app.new_doc(),
        };
        let doc = &mut app.docs[index];
        if let Err(error) = doc.open(path, drain_doc) {
            doc.set_status(&error);
            doc.last_error = Some(error);
        }
        doc.window.makeKeyAndOrderFront(None);
    });
}

fn window_closing(notification: &objc2_foundation::NSNotification) {
    let Some(object) = notification.object() else {
        return;
    };
    let closed = |app: &mut App| {
        if let Some(index) = app.docs.iter().position(|doc| {
            let window: &AnyObject = &doc.window;
            let object: &AnyObject = &object;
            std::ptr::eq(window, object)
        }) {
            // Dropping the worker stops its thread and removes its scratch.
            app.docs.remove(index);
        }
    };
    if with_app(closed).is_none() {
        DispatchQueue::main().exec_async(move || {
            let _ = with_app(|app| app.docs.retain(|doc| doc.window.isVisible()));
        });
    }
}

/// Runs `body` with the app, unless it is already borrowed further up the
/// stack; the caller then tries again on the next main-queue turn.
pub(crate) fn with_app<R>(body: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().map(body)
    })
}

#[allow(
    clippy::option_option,
    reason = "the outer None means the app is busy, the inner one that the document is gone"
)]
fn with_doc<R>(id: u32, body: impl FnOnce(&mut Doc) -> R) -> Option<Option<R>> {
    with_app(|app| app.docs.iter_mut().find(|doc| doc.id == id).map(body))
}

/// Runs `body` with the document of the key window, or the first one.
fn with_key_doc(body: impl FnOnce(&mut Doc)) {
    let _ = key_doc_value(body);
}

/// What `body` gives for the document of the key window, or the first one;
/// `None` when there is no document or the app is busy.
fn key_doc_value<R>(body: impl FnOnce(&mut Doc) -> R) -> Option<R> {
    with_app(|app| {
        let key = app
            .docs
            .iter()
            .position(|doc| doc.window.isKeyWindow())
            .or_else(|| (!app.docs.is_empty()).then_some(0));
        key.map(|index| body(&mut app.docs[index]))
    })
    .flatten()
}

/// Whether the menu item with `tag` can act now.
fn menu_item_acts(tag: isize) -> bool {
    match command_for_tag(tag) {
        Some(Command::NextSheet | Command::PreviousSheet) => sheet_keys_act(),
        _ => true,
    }
}

/// Whether Next and Previous sheet act now: the key window's file is a
/// workbook with more than one shown sheet, and no text field has the
/// keyboard. In a text field, ⌥← and ⌥→ move by word, so the items are
/// off and the menu bar leaves the keys to the field.
pub(crate) fn sheet_keys_act() -> bool {
    key_doc_value(|doc| doc.can_switch_sheet() && !doc.text_field_has_keyboard()).unwrap_or(false)
}

/// ⌥← or ⌥→ in the rows, when the menu bar did not take it. It opens the
/// sheet if the items can act, and is taken either way, so the columns do
/// not scroll and nothing beeps.
pub(crate) fn sheet_key(forward: bool) {
    if sheet_keys_act() {
        run_command(if forward {
            Command::NextSheet
        } else {
            Command::PreviousSheet
        });
    }
}

fn find_from_field() {
    let previous = MainThreadMarker::new()
        .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
        .is_some_and(|event| event.modifierFlags().contains(NSEventModifierFlags::Shift));
    find_in_key_doc(if previous {
        QueryDirection::Previous
    } else {
        QueryDirection::Next
    });
}

/// Finds in the key window's file with the Match case setting.
fn find_in_key_doc(direction: QueryDirection) {
    let case_sensitive = with_app(|app| app.match_case).unwrap_or_default();
    with_key_doc(|doc| doc.find(direction, case_sensitive));
}

/// Fills a submenu that shows the key window's file when it opens: Hide
/// column, Separator or Encoding, told apart by their titles.
fn fill_menu(menu: &NSMenu) {
    let title = menu.title().to_string();
    let text = strings();
    if title == plain(text.menu_separator) {
        fill_choice_menu(menu, true);
    } else if title == plain(text.menu_encoding) {
        fill_choice_menu(menu, false);
    } else {
        fill_hide_menu(menu);
    }
}

/// The Separator (or Encoding) submenu: every choice, the one in use
/// checked; none can be chosen for a file without one, such as a
/// workbook.
fn fill_choice_menu(menu: &NSMenu, separators: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    menu.removeAllItems();
    let Some(target) = with_app(|app| app.delegate.clone()) else {
        return;
    };
    let target: &AnyObject = &target;
    let mut choices = FileChoices::default();
    with_key_doc(|doc| choices = doc.choices());
    let entries: Vec<(String, bool, bool)> = if separators {
        Separator::ALL
            .iter()
            .map(|separator| {
                (
                    plain(separator_menu_label(*separator)),
                    choices.separator.is_some(),
                    choices
                        .separator
                        .is_some_and(|current| current.separator == *separator),
                )
            })
            .collect()
    } else {
        TextEncoding::ALL
            .iter()
            .map(|encoding| {
                (
                    plain(encoding_menu_label(*encoding)),
                    choices.encoding.is_some(),
                    choices
                        .encoding
                        .is_some_and(|current| current.encoding == *encoding),
                )
            })
            .collect()
    };
    let base = if separators {
        SEPARATOR_TAG_BASE
    } else {
        ENCODING_TAG_BASE
    };
    for (index, (title, enabled, checked)) in entries.into_iter().enumerate() {
        let item = add_item(
            mtm,
            menu,
            &title,
            Some(sel!(menuCommand:)),
            "",
            Some(target),
        );
        item.setTag(base + isize::try_from(index).unwrap_or(0));
        item.setEnabled(enabled);
        item.setState(if checked {
            objc2_app_kit::NSControlStateValueOn
        } else {
            objc2_app_kit::NSControlStateValueOff
        });
    }
}

/// Fills the Hide column submenu with the key window's shown columns; the
/// last shown one cannot be hidden, as on Windows.
fn fill_hide_menu(menu: &NSMenu) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    menu.removeAllItems();
    let Some(target) = with_app(|app| app.delegate.clone()) else {
        return;
    };
    let target: &AnyObject = &target;
    let mut view = None;
    with_key_doc(|doc| view = Some(doc.column_view()));
    let Some(view) = view else {
        return;
    };
    for (column, title) in view.hide_entries() {
        let item = add_item(
            mtm,
            menu,
            &title,
            Some(sel!(menuCommand:)),
            "",
            Some(target),
        );
        item.setTag(HIDE_TAG_BASE + isize::try_from(column).unwrap_or(0));
        item.setEnabled(view.can_hide(column));
    }
}

fn drain_doc(id: u32) {
    if with_app(|app| app.drain(id)).is_none() {
        DispatchQueue::main().exec_async(move || drain_doc(id));
    }
}

/// The grid moved: ask for its rows and note its place now, or on the next main-queue turn if
/// the app is busy further up the stack.
pub fn grid_scrolled(doc: u32) {
    let scrolled = |doc: &mut Doc| {
        doc.ensure_viewport();
        doc.note_view();
    };
    if with_doc(doc, scrolled).is_none() {
        DispatchQueue::main().exec_async(move || grid_scrolled(doc));
    }
}

/// The grid is keeping its last frame until its rows arrive; draw anyway
/// once `wait` has passed.
pub fn wait_for_rows(doc: u32, wait: Duration) {
    run_after(wait, move || {
        if with_doc(doc, |doc| doc.grid.end_wait_if_due()).is_none() {
            DispatchQueue::main().exec_async(move || {
                let _ = with_doc(doc, |doc| doc.grid.end_wait_if_due());
            });
        }
    });
}

/// The grid finished one `drawRect:`.
pub fn grid_drew(doc: u32, record: FrameRecord) {
    if with_app(|app| app.after_draw(doc, record)).is_none() {
        DispatchQueue::main().exec_async(move || grid_drew(doc, record));
    }
}

/// A click on the header of grid column `column`.
pub fn header_clicked(doc: u32, column: usize) {
    if with_doc(doc, |doc| doc.header_clicked(column)).is_none() {
        DispatchQueue::main().exec_async(move || header_clicked(doc, column));
    }
}

/// The header menu for file column `column`, as on Windows: the sorts,
/// then Hide column and Show all columns.
pub fn header_menu(doc: u32, column: usize, event: &NSEvent, view: &GridView) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(target) = with_app(|app| app.delegate.clone()) else {
        return;
    };
    let target: &AnyObject = &target;
    let text = strings();
    let menu = NSMenu::new(mtm);
    let base = isize::try_from(column).unwrap_or(0) * SORT_COMMANDS;
    for (title, command) in [
        (text.menu_sort_text_ascending, SORT_TEXT_ASCENDING),
        (text.menu_sort_text_descending, SORT_TEXT_DESCENDING),
        (text.menu_sort_numbers_ascending, SORT_NUMBERS_ASCENDING),
        (text.menu_sort_numbers_descending, SORT_NUMBERS_DESCENDING),
        (text.menu_restore_order, SORT_SOURCE_ORDER),
        (text.menu_cancel_sort, SORT_CANCEL),
    ] {
        let item = add_item(mtm, &menu, title, Some(sel!(sortMenu:)), "", Some(target));
        item.setTag(base + command);
    }
    menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
    let can_hide = with_doc(doc, |doc| doc.column_view().can_hide(column))
        .flatten()
        .unwrap_or_default();
    menu.setAutoenablesItems(false);
    for (title, command) in [
        (text.menu_hide_column, COLUMN_HIDE),
        (text.menu_show_all_columns, COLUMN_SHOW_ALL),
    ] {
        let item = add_item(mtm, &menu, title, Some(sel!(sortMenu:)), "", Some(target));
        item.setTag(base + command);
        item.setEnabled(command != COLUMN_HIDE || can_hide);
    }
    let view: &NSView = view;
    NSMenu::popUpContextMenu_withEvent_forView(&menu, event, view);
}

/// Runs header menu command `command` for file column `column`, as a
/// choice in that column's header menu does.
pub(crate) fn header_menu_command(column: usize, command: isize) {
    sort_command(isize::try_from(column).unwrap_or(0) * SORT_COMMANDS + command);
}

fn sort_command(tag: isize) {
    let column = usize::try_from(tag / SORT_COMMANDS).unwrap_or(0);
    let command = tag % SORT_COMMANDS;
    with_key_doc(|doc| {
        match command {
            COLUMN_HIDE => return doc.hide_column(column),
            COLUMN_SHOW_ALL => return doc.show_all_columns(),
            _ => {}
        }
        let Some(column) = column.checked_sub(1) else {
            return;
        };
        let request = |mode, direction| {
            Some(SortRequest {
                column,
                mode,
                direction,
            })
        };
        match command {
            SORT_TEXT_ASCENDING => {
                doc.request_sort(request(SortMode::Text, SortDirection::Ascending));
            }
            SORT_TEXT_DESCENDING => {
                doc.request_sort(request(SortMode::Text, SortDirection::Descending));
            }
            SORT_NUMBERS_ASCENDING => {
                doc.request_sort(request(SortMode::Numeric, SortDirection::Ascending));
            }
            SORT_NUMBERS_DESCENDING => {
                doc.request_sort(request(SortMode::Numeric, SortDirection::Descending));
            }
            SORT_SOURCE_ORDER => doc.request_sort(None),
            SORT_CANCEL => doc.cancel_sort(),
            _ => {}
        }
    });
}

fn tag_of_sender(sender: Option<&AnyObject>) -> Option<isize> {
    let sender = sender?;
    // SAFETY: menu items and buttons both answer `tag` with an NSInteger.
    #[allow(unsafe_code)]
    let tag: isize = unsafe { msg_send![sender, tag] };
    Some(tag)
}

fn selected_index(sender: Option<&AnyObject>) -> Option<usize> {
    let popup = sender?.downcast_ref::<objc2_app_kit::NSPopUpButton>()?;
    usize::try_from(popup.indexOfSelectedItem()).ok()
}

/// Runs the menu item or button with `tag`.
pub(crate) fn run_tag(tag: isize) {
    if tag >= ENCODING_TAG_BASE {
        let index = usize::try_from(tag - ENCODING_TAG_BASE).unwrap_or(usize::MAX);
        if let Some(encoding) = TextEncoding::ALL.get(index).copied() {
            with_key_doc(|doc| doc.choose_encoding(encoding));
        }
    } else if tag >= SEPARATOR_TAG_BASE {
        let index = usize::try_from(tag - SEPARATOR_TAG_BASE).unwrap_or(usize::MAX);
        if let Some(separator) = Separator::ALL.get(index).copied() {
            with_key_doc(|doc| doc.choose_separator(separator));
        }
    } else if tag > HIDE_TAG_BASE {
        let column = usize::try_from(tag - HIDE_TAG_BASE).unwrap_or(0);
        with_key_doc(|doc| doc.hide_column(column));
    } else if (TAB_TAG_BASE + 1..=TAB_TAG_BASE + 8).contains(&tag) {
        select_tab(usize::try_from(tag - TAB_TAG_BASE - 1).unwrap_or(0));
    } else if let Some(command) = command_for_tag(tag) {
        run_command(command);
    }
}

/// Runs one menu command. Commands that open panels or close windows run
/// outside the app's borrow, since `AppKit` calls back into the app.
pub(crate) fn run_command(command: Command) {
    match command {
        Command::Open => show_open_panel(),
        Command::Reload => with_key_doc(Doc::reload),
        Command::NextSheet => with_key_doc(|doc| doc.switch_sheet(true)),
        Command::PreviousSheet => with_key_doc(|doc| doc.switch_sheet(false)),
        Command::CopyRows => with_key_doc(|doc| doc.copy_active_row()),
        Command::GoTo => with_key_doc(|doc| {
            doc.window.makeFirstResponder(Some(&doc.goto));
        }),
        Command::Find => with_key_doc(|doc| {
            doc.window.makeFirstResponder(Some(&doc.find));
        }),
        Command::FindNext => find_in_key_doc(QueryDirection::Next),
        Command::FindPrevious => find_in_key_doc(QueryDirection::Previous),
        Command::MatchCase => {
            let _ = with_app(|app| {
                app.match_case = !app.match_case;
                crate::menus::install(app.mtm, &app.delegate, app.prefs.theme, app.match_case);
            });
        }
        Command::ShowAllColumns => with_key_doc(Doc::show_all_columns),
        Command::ZoomIn => change_zoom(1),
        Command::ZoomOut => change_zoom(-1),
        Command::ActualSize => change_zoom(0),
        Command::ChangeTheme => {
            let _ = with_app(|app| app.set_theme(app.prefs.theme.next()));
        }
        Command::Settings => show_settings(),
        Command::NextTab | Command::PreviousTab | Command::LastTab | Command::CloseTab => {
            let Some(window) = key_window() else {
                return;
            };
            match command {
                Command::NextTab => window.selectNextTab(None),
                Command::PreviousTab => window.selectPreviousTab(None),
                Command::LastTab => select_tab(usize::MAX),
                _ => window.performClose(None),
            }
        }
    }
}

fn key_window() -> Option<Retained<objc2_app_kit::NSWindow>> {
    let mtm = MainThreadMarker::new()?;
    let application = NSApplication::sharedApplication(mtm);
    application
        .keyWindow()
        .or_else(|| with_app(|app| app.docs.first().map(|doc| doc.window.clone())).flatten())
}

/// Shows tab `position` of the key window's group, counted from 0; past
/// the end means the last tab.
fn select_tab(position: usize) {
    let Some(window) = key_window() else {
        return;
    };
    let tabs = window
        .tabbedWindows()
        .map_or_else(|| vec![window.clone()], |tabs| tabs.to_vec());
    if let Some(tab) = tabs.get(position.min(tabs.len().saturating_sub(1))) {
        tab.makeKeyAndOrderFront(None);
    }
}

fn change_zoom(direction: i32) {
    let _ = with_app(|app| app.set_zoom(step_zoom(app.prefs.zoom, direction)));
}

fn choose_theme(index: usize) {
    if let Some(theme) = ThemeMode::ALL.get(index).copied() {
        let _ = with_app(|app| app.set_theme(theme));
    }
}

fn choose_language(index: usize) {
    if let Some(language) = LanguageSetting::ALL.get(index).copied() {
        // The settings window is rebuilt, so this runs after its pop-up
        // has finished with the click.
        DispatchQueue::main().exec_async(move || {
            let _ = with_app(|app| app.set_language(language));
        });
    }
}

fn show_settings() {
    let shown = with_app(|app| {
        if app.settings.is_none() {
            let target: &AnyObject = &app.delegate;
            app.settings = Some(SettingsWindow::new(app.mtm, target, app.prefs));
        }
        app.settings.as_ref().map(|settings| settings.panel.clone())
    })
    .flatten();
    if let Some(panel) = shown {
        panel.makeKeyAndOrderFront(None);
    }
}

/// A click on display row `row` of document `doc`'s grid.
pub fn row_clicked(doc: u32, row: u64) {
    if with_doc(doc, |doc| doc.select_row(row)).is_none() {
        DispatchQueue::main().exec_async(move || row_clicked(doc, row));
    }
}

/// A file dropped on a grid opens in a tab, as on Windows.
pub fn open_dropped(path: &Path) {
    let path = path.to_path_buf();
    DispatchQueue::main().exec_async(move || open_path(&path));
}

/// The system appearance changed: a grid that follows it is drawn again.
pub fn appearance_changed() {
    DispatchQueue::main().exec_async(|| {
        let _ = with_app(App::apply_theme);
    });
}

/// Whether macOS is in Dark Mode.
fn system_is_dark(mtm: MainThreadMarker) -> bool {
    // SAFETY: AppKit constants naming the two system appearances.
    #[allow(unsafe_code)]
    let (aqua, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    NSApplication::sharedApplication(mtm)
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[aqua, dark]))
        .is_some_and(|name| &*name == dark)
}

/// The last step of a measure run: jump to the last rows, which are not
/// cached after the return to the top, then scroll down three more times in
/// the same main-queue turn, before the worker can answer. The end of the
/// file holds the rows on screen still, so the grid should ask once.
fn count_requests_for_one_stop() {
    let Some((grid, before)) = with_app(|app| {
        app.docs
            .first()
            .map(|doc| (doc.grid.clone(), doc.viewport_requests))
    })
    .flatten() else {
        return;
    };
    grid.scroll_to_row(u64::MAX);
    for _ in 0..3 {
        grid.scroll_by_rows(1.0);
    }
    let _ = with_app(|app| {
        let after = app.docs.first().map_or(before, |doc| doc.viewport_requests);
        app.measurement.nudge_requests = Some(after - before);
        app.finish();
    });
}

/// The theme drawn for `preference`, by the shared rule. macOS has no
/// Windows high contrast mode, so it is off, and System follows Dark Mode.
fn effective_theme(mtm: MainThreadMarker, preference: ThemeMode) -> EffectiveTheme {
    select_effective_theme(preference, Some(false), Some(system_is_dark(mtm)))
}

/// The shared colours of `theme`. High contrast is never chosen on macOS
/// (see [`effective_theme`]); it would take Light's.
const fn colors_for(theme: EffectiveTheme) -> &'static ThemeColors {
    match theme {
        EffectiveTheme::Light | EffectiveTheme::HighContrast => &LIGHT,
        EffectiveTheme::Dark => &DARK,
        EffectiveTheme::Dim => &DIM,
        EffectiveTheme::Dusk => &DUSK,
    }
}

/// The settings window's button: every remembered place goes, and each
/// window says so.
fn forget_places() {
    let _ = with_app(|app| {
        let forgotten = app.places.as_deref().map_or(Ok(()), places::forget_all);
        let status = match forgotten {
            Ok(()) => strings().status_places_forgotten.to_owned(),
            Err(error) => {
                crate::status_words::failed(strings().status_places_failed, &error.to_string())
            }
        };
        for doc in &app.docs {
            doc.set_status(&status);
        }
    });
}

fn shut_down() {
    APP.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut()
            && let Some(app) = slot.as_mut()
        {
            // Dropping the workers stops their threads and removes their
            // scratch markers before the process exits.
            app.docs.clear();
        }
    });
}

fn fail_test(message: &str) {
    let _ = with_app(|app| {
        if app.mode != Mode::Normal && app.step != Step::Done {
            app.fail(message);
        }
    });
}

/// Runs `work` on the main queue after `delay`.
pub(crate) fn run_after(delay: Duration, work: impl FnOnce() + Send + 'static) {
    match DispatchTime::try_from(delay) {
        Ok(when) => {
            let _ = DispatchQueue::main().after(when, work);
        }
        Err(()) => DispatchQueue::main().exec_async(work),
    }
}

/// Quits from the main queue: through `AppKit` for success, so the app ends
/// as a user's quit would, or at once with a failing exit code.
pub(crate) fn quit(code: i32) {
    shut_down();
    if code != 0 {
        std::process::exit(code);
    }
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
}

impl App {
    fn save_prefs(&self) {
        if let Some(store) = &self.store {
            self.prefs.save(store);
        }
    }

    /// Draws every grid in the theme, and gives each window the matching
    /// light or dark chrome.
    pub(crate) fn apply_theme(&mut self) {
        let effective = effective_theme(self.mtm, self.prefs.theme);
        let palette = colors_for(effective);
        // SAFETY: AppKit constants naming the two system appearances.
        #[allow(unsafe_code)]
        let name = unsafe {
            if effective.is_dark() {
                NSAppearanceNameDarkAqua
            } else {
                NSAppearanceNameAqua
            }
        };
        let appearance = (self.prefs.theme != ThemeMode::System)
            .then(|| NSAppearance::appearanceNamed(name))
            .flatten();
        for doc in &self.docs {
            doc.grid.set_palette(palette);
            doc.window.setAppearance(appearance.as_deref());
        }
        if let Some(settings) = &self.settings {
            settings.panel.setAppearance(appearance.as_deref());
        }
    }

    pub(crate) fn set_theme(&mut self, theme: ThemeMode) {
        self.prefs.theme = theme;
        self.save_prefs();
        self.apply_theme();
        if let Some(settings) = &self.settings {
            settings.set_theme(theme);
        }
        // The Window menu's theme item names the theme.
        crate::menus::install(self.mtm, &self.delegate, theme, self.match_case);
    }

    pub(crate) fn set_zoom(&mut self, zoom: u32) {
        self.prefs.zoom = zoom;
        self.save_prefs();
        for doc in &self.docs {
            doc.grid.set_zoom(zoom);
        }
        for doc in &mut self.docs {
            doc.ensure_viewport();
        }
        if let Some(settings) = &self.settings {
            settings.set_zoom(zoom);
        }
    }

    /// Shows the interface in `language`: the menus, every window's fields
    /// and status, and the settings window, which is built again.
    pub(crate) fn set_language(&mut self, language: LanguageSetting) {
        self.prefs.language = language;
        self.save_prefs();
        set_current(language.resolve(&system_language_tag()));
        crate::menus::install(self.mtm, &self.delegate, self.prefs.theme, self.match_case);
        for doc in &self.docs {
            doc.relabel();
        }
        if let Some(old) = self.settings.take() {
            let visible = old.panel.isVisible();
            old.panel.orderOut(None);
            let target: &AnyObject = &self.delegate;
            let settings = SettingsWindow::new(self.mtm, target, self.prefs);
            if visible {
                settings.show();
            }
            self.settings = Some(settings);
        }
    }

    /// Adds an empty document window and returns its index.
    pub(crate) fn new_doc(&mut self) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let target: &AnyObject = &self.delegate;
        let mut doc = Doc::new(self.mtm, id, &*self.delegate, target);
        doc.places.clone_from(&self.places);
        if self.docs.is_empty() {
            doc.window.center();
        }
        doc.grid.set_zoom(self.prefs.zoom);
        doc.grid
            .set_palette(colors_for(effective_theme(self.mtm, self.prefs.theme)));
        doc.window.makeKeyAndOrderFront(None);
        self.docs.push(doc);
        self.docs.len() - 1
    }

    fn drain(&mut self, id: u32) {
        let Some(index) = self.docs.iter().position(|doc| doc.id == id) else {
            return;
        };
        self.docs[index].woken.store(false, Ordering::Release);
        loop {
            let doc = &mut self.docs[index];
            let Some(event) = doc.worker.as_ref().and_then(Worker::poll) else {
                break;
            };
            let outcome = doc.apply(event);
            if index == 0 {
                if outcome.failed {
                    let message = doc.last_error.clone().unwrap_or_default();
                    self.fail(&message);
                    return;
                }
                if outcome.scan_completed {
                    self.measurement.scan_complete_us = Some(elapsed_us(self.started));
                    self.advance();
                }
            }
        }
        self.docs[index].ensure_viewport();
        if self.mode == Mode::Feature {
            self.walk_tick();
        }
    }

    fn after_draw(&mut self, doc: u32, record: FrameRecord) {
        // The measurements follow the first document.
        if self.docs.first().is_none_or(|first| first.id != doc) {
            return;
        }
        if !self.drawn_once {
            self.drawn_once = true;
            self.measurement.window_visible_us = Some(elapsed_us(self.started));
        }
        let rows = self.docs[0].rows;
        let shows_rows = record.all_rows_cached && record.first_row.is_some() && rows > 0;
        if shows_rows && self.measurement.first_rows_us.is_none() {
            self.measurement.first_rows_us = Some(elapsed_us(self.started));
            self.measurement.first_shown_row = record.first_row;
            self.measurement.footprint_first_paint = phys_footprint();
            if let Mode::Hold(seconds) = self.mode {
                println!(
                    "leanrows.macos-hold first_rows_us={}",
                    self.measurement.first_rows_us.unwrap_or_default()
                );
                run_after(Duration::from_secs(u64::from(seconds)), || quit(0));
            }
            self.advance();
        }
        match self.step {
            Step::Jumping(jumped) => {
                self.measurement.row_jump_frames += 1;
                let at_end = record.last_row == Some(rows.saturating_sub(1));
                if shows_rows && at_end {
                    self.measurement.row_jump_draw_us = Some(record.draw_us);
                    // The frame is flushed to the window server when this
                    // run-loop pass ends; the next main-queue turn is after it.
                    DispatchQueue::main().exec_async(move || {
                        let _ = with_app(|app| {
                            app.measurement.row_jump_on_screen_us = Some(elapsed_us(jumped));
                            app.step = Step::Returning;
                            app.docs[0].grid.scroll_to_row(0);
                        });
                    });
                    self.step = Step::Landed;
                }
            }
            Step::Returning if shows_rows && record.first_row == Some(0) => {
                trim_heap();
                self.measurement.footprint_back_at_top = phys_footprint();
                self.measurement.body_ink_samples = self.docs[0].grid.body_ink_samples();
                self.step = Step::Done;
                // Outside this borrow, so each scroll asks the worker at once.
                DispatchQueue::main().exec_async(count_requests_for_one_stop);
            }
            _ => {}
        }
        if self.mode == Mode::Feature {
            self.walk_tick();
        }
    }

    /// In a measure run: once the first rows are shown and the index is
    /// complete, trim the caches, read the footprint, and jump to the end.
    fn advance(&mut self) {
        if self.mode != Mode::Measure || self.step != Step::Loading {
            return;
        }
        let Some(doc) = self.docs.first() else {
            return;
        };
        if self.measurement.first_rows_us.is_none() || !doc.scan_complete {
            return;
        }
        trim_heap();
        self.measurement.footprint_after_index = phys_footprint();
        self.step = Step::Jumping(Instant::now());
        doc.grid.scroll_to_row(u64::MAX);
    }

    fn finish(&mut self) {
        if let Some(doc) = self.docs.first() {
            self.measurement.rows = doc.rows;
            self.measurement.data_columns = doc.data_columns;
        }
        println!("{}", self.measurement.to_json());
        DispatchQueue::main().exec_async(|| quit(0));
    }

    pub(crate) fn fail(&mut self, message: &str) {
        match self.mode {
            Mode::Normal => {}
            Mode::Feature => {
                self.step = Step::Done;
                self.walk.error = Some(message.to_owned());
                println!("{}", self.walk.to_json());
                DispatchQueue::main().exec_async(|| quit(1));
            }
            Mode::Measure | Mode::Hold(_) => {
                if let Some(doc) = self.docs.first() {
                    self.measurement.rows = doc.rows;
                    self.measurement.data_columns = doc.data_columns;
                }
                self.measurement.error = Some(message.to_owned());
                self.step = Step::Done;
                println!("{}", self.measurement.to_json());
                DispatchQueue::main().exec_async(|| quit(1));
            }
        }
    }
}
