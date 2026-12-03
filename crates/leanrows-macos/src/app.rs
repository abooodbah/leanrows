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
use leanrows_core::{SortDirection, SortMode, SortRequest};
use leanrows_shell::localization::strings;
use leanrows_shell::worker::{QueryDirection, Worker};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags, NSMenu,
    NSMenuItem, NSOpenPanel, NSView,
};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::args::{Arguments, Mode};
use crate::doc::Doc;
use crate::features::Walk;
use crate::grid_view::{FrameRecord, GridView, elapsed_us};
use crate::measure::Measurement;
use crate::memory::{phys_footprint, trim_heap};

/// A test run that has not finished by then fails.
const TEST_DEADLINE: Duration = Duration::from_mins(5);
/// At most this many files are open, as on Windows.
const MAX_DOCUMENTS: usize = 32;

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
}

/// Sort menu commands, in the order the Windows header menu lists them.
const SORT_TEXT_ASCENDING: isize = 0;
const SORT_TEXT_DESCENDING: isize = 1;
const SORT_NUMBERS_ASCENDING: isize = 2;
const SORT_NUMBERS_DESCENDING: isize = 3;
const SORT_SOURCE_ORDER: isize = 4;
const SORT_CANCEL: isize = 5;
const SORT_COMMANDS: isize = 8;

#[allow(unsafe_code)]
mod delegate {
    use super::{AnyObject, MainThreadMarker, Retained, msg_send};
    use objc2::{MainThreadOnly, define_class};
    use objc2_app_kit::{
        NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSWindowDelegate,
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
        unsafe impl NSWindowDelegate for Delegate {
            #[unsafe(method(windowWillClose:))]
            fn window_will_close(&self, notification: &NSNotification) {
                super::window_closing(notification);
            }
        }

        impl Delegate {
            #[unsafe(method(openDocument:))]
            fn open_document(&self, _sender: Option<&AnyObject>) {
                super::show_open_panel();
            }

            #[unsafe(method(findSubmitted:))]
            fn find_submitted(&self, _sender: Option<&AnyObject>) {
                super::find_from_field();
            }

            #[unsafe(method(goToSubmitted:))]
            fn go_to_submitted(&self, _sender: Option<&AnyObject>) {
                super::with_key_doc(crate::doc::Doc::go_to);
            }

            #[unsafe(method(focusFind:))]
            fn focus_find(&self, _sender: Option<&AnyObject>) {
                super::with_key_doc(|doc| {
                    doc.window.makeFirstResponder(Some(&doc.find));
                });
            }

            #[unsafe(method(focusGoTo:))]
            fn focus_go_to(&self, _sender: Option<&AnyObject>) {
                super::with_key_doc(|doc| {
                    doc.window.makeFirstResponder(Some(&doc.goto));
                });
            }

            #[unsafe(method(findNext:))]
            fn find_next(&self, _sender: Option<&AnyObject>) {
                super::with_key_doc(|doc| doc.find(super::QueryDirection::Next));
            }

            #[unsafe(method(findPrevious:))]
            fn find_previous(&self, _sender: Option<&AnyObject>) {
                super::with_key_doc(|doc| doc.find(super::QueryDirection::Previous));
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
    install_menus(mtm, &delegate);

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

/// The menu bar. `AppKit` adds the window tab items (Show Next Tab, Merge
/// All Windows) to the Window menu itself.
fn install_menus(mtm: MainThreadMarker, delegate: &delegate::Delegate) {
    let text = strings();
    let bar = NSMenu::new(mtm);
    let target: &AnyObject = delegate;

    let app_menu = submenu(mtm, &bar, "LeanRows");
    add_item(
        mtm,
        &app_menu,
        text.menu_exit,
        Some(sel!(terminate:)),
        "q",
        None,
    );

    let file = submenu(mtm, &bar, "File");
    add_item(
        mtm,
        &file,
        text.menu_open,
        Some(sel!(openDocument:)),
        "o",
        Some(target),
    );
    add_item(
        mtm,
        &file,
        text.menu_close_tab,
        Some(sel!(performClose:)),
        "w",
        None,
    );

    let find = submenu(mtm, &bar, "Find");
    add_item(
        mtm,
        &find,
        text.menu_focus_find,
        Some(sel!(focusFind:)),
        "f",
        Some(target),
    );
    // Find next and previous: Cmd+G and Shift+Cmd+G, as in every macOS
    // app, and F3 and Shift+F3, as on Windows, in hidden items.
    for (key, hidden) in [("g", false), ("\u{F706}", true)] {
        let modifiers = if hidden {
            NSEventModifierFlags::empty()
        } else {
            NSEventModifierFlags::Command
        };
        let next = add_item(
            mtm,
            &find,
            text.menu_find_next,
            Some(sel!(findNext:)),
            key,
            Some(target),
        );
        next.setKeyEquivalentModifierMask(modifiers);
        let previous = add_item(
            mtm,
            &find,
            text.menu_find_previous,
            Some(sel!(findPrevious:)),
            key,
            Some(target),
        );
        previous.setKeyEquivalentModifierMask(modifiers | NSEventModifierFlags::Shift);
        for item in [next, previous] {
            item.setHidden(hidden);
            item.setAllowsKeyEquivalentWhenHidden(hidden);
        }
    }
    // Go to row: Cmd+L, as Go to Line in macOS editors; Cmd+G is Find Next.
    add_item(
        mtm,
        &find,
        text.menu_goto,
        Some(sel!(focusGoTo:)),
        "l",
        Some(target),
    );

    let window = submenu(mtm, &bar, "Window");
    add_item(
        mtm,
        &window,
        "Minimize",
        Some(sel!(performMiniaturize:)),
        "m",
        None,
    );
    NSApplication::sharedApplication(mtm).setWindowsMenu(Some(&window));
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
}

fn submenu(mtm: MainThreadMarker, bar: &NSMenu, title: &str) -> Retained<NSMenu> {
    let title = NSString::from_str(title);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    let item = NSMenuItem::new(mtm);
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
    menu
}

fn add_item(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    title: &str,
    action: Option<Sel>,
    key: &str,
    target: Option<&AnyObject>,
) -> Retained<NSMenuItem> {
    // SAFETY: the action is a selector the target (or the responder chain,
    // for `None`) answers, taking the sender.
    #[allow(unsafe_code)]
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(&title.replace('&', "")),
            action,
            &NSString::from_str(key),
        )
    };
    // SAFETY: the target is the app delegate, which lives as long as the app.
    #[allow(unsafe_code)]
    unsafe {
        item.setTarget(target);
    }
    menu.addItem(&item);
    item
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
            None if app.docs.len() >= MAX_DOCUMENTS => {
                if let Some(doc) = app.docs.first() {
                    doc.set_status(strings().status_tabs_limit);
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
    let _ = with_app(|app| {
        let key = app
            .docs
            .iter()
            .position(|doc| doc.window.isKeyWindow())
            .or_else(|| (!app.docs.is_empty()).then_some(0));
        if let Some(index) = key {
            body(&mut app.docs[index]);
        }
    });
}

fn find_from_field() {
    let previous = MainThreadMarker::new()
        .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
        .is_some_and(|event| event.modifierFlags().contains(NSEventModifierFlags::Shift));
    with_key_doc(|doc| {
        doc.find(if previous {
            QueryDirection::Previous
        } else {
            QueryDirection::Next
        });
    });
}

fn drain_doc(id: u32) {
    if with_app(|app| app.drain(id)).is_none() {
        DispatchQueue::main().exec_async(move || drain_doc(id));
    }
}

/// The grid moved: ask for its rows now, or on the next main-queue turn if
/// the app is busy further up the stack.
pub fn grid_scrolled(doc: u32) {
    if with_doc(doc, Doc::ensure_viewport).is_none() {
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

/// The sort menu for grid column `column`, as the Windows header menu.
pub fn header_menu(_doc: u32, column: usize, event: &NSEvent, view: &GridView) {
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
    let view: &NSView = view;
    NSMenu::popUpContextMenu_withEvent_forView(&menu, event, view);
}

fn sort_command(tag: isize) {
    let column = usize::try_from(tag / SORT_COMMANDS).unwrap_or(0);
    let command = tag % SORT_COMMANDS;
    with_key_doc(|doc| {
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
    /// Adds an empty document window and returns its index.
    pub(crate) fn new_doc(&mut self) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let target: &AnyObject = &self.delegate;
        let doc = Doc::new(self.mtm, id, &*self.delegate, target);
        if self.docs.is_empty() {
            doc.window.center();
        }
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
            let outcome = doc.apply(&event);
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
                self.step = Step::Done;
                self.finish();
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
            self.measurement.body_ink_samples = doc.grid.body_ink_samples();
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
