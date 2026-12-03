//! The application: one window with the grid, and the worker that feeds it.
//!
//! The worker (`leanrows_shell::worker::Worker`) owns the document on its own
//! thread, as in the GTK app. When it has an event it calls the wake
//! function, which queues one drain on the main dispatch queue; the drain
//! takes every waiting event, gives the grid its shape and cache, and asks
//! for the rows the grid shows if they are not cached.
//!
//! The app makes no network request: there is no update check, telemetry or
//! account, and nothing a file names is fetched.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchTime};
use leanrows_shell::document_engine::CellEncoding;
use leanrows_shell::platform::portable_platform;
use leanrows_shell::worker::{Worker, WorkerEvent, WorkerResult};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use crate::args::{Arguments, Mode};
use crate::grid_view::{FrameRecord, GridView, elapsed_us};
use crate::measure::Measurement;
use crate::memory::{phys_footprint, trim_heap};
use crate::viewport::{CachedRange, pending_after_answer, viewport_request};

/// A measure or hold run that has not finished by then fails.
const TEST_DEADLINE: Duration = Duration::from_mins(5);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Where a `--measure-test` run is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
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

struct App {
    started: Instant,
    mode: Mode,
    window: Retained<NSWindow>,
    grid: Retained<GridView>,
    worker: Option<Worker>,
    serial: u64,
    cached: CachedRange,
    pending: Option<u64>,
    rows: u64,
    data_columns: usize,
    scan_complete: bool,
    woken: Arc<AtomicBool>,
    measurement: Measurement,
    step: Step,
    drawn_once: bool,
}

#[allow(unsafe_code)]
mod delegate {
    use super::{
        MainThreadMarker, NSApplicationDelegate, NSApplicationTerminateReply, NSArray, NSObject,
        NSObjectProtocol, NSURL, Retained, msg_send,
    };
    use objc2::{MainThreadOnly, define_class};
    use objc2_app_kit::NSApplication;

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
                super::open_urls(urls);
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

    let window = make_window(mtm);
    let content = window.contentView().map_or_else(
        || NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1100.0, 720.0)),
        |view| view.bounds(),
    );
    let grid = GridView::new(mtm, content);
    grid.setAutoresizingMask(
        objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
            | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    window.setContentView(Some(&grid));
    window.makeFirstResponder(Some(&grid));

    let woken = Arc::new(AtomicBool::new(false));
    APP.with(|cell| {
        *cell.borrow_mut() = Some(App {
            started,
            mode: arguments.mode.clone(),
            window: window.clone(),
            grid,
            worker: None,
            serial: 0,
            cached: CachedRange::default(),
            pending: None,
            rows: 0,
            data_columns: 0,
            scan_complete: false,
            woken,
            measurement: Measurement::default(),
            step: Step::Loading,
            drawn_once: false,
        });
    });

    window.center();
    window.makeKeyAndOrderFront(None);
    #[allow(deprecated, reason = "an unbundled launch must activate itself")]
    application.activateIgnoringOtherApps(true);

    if let Some(path) = arguments.paths.first() {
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

fn make_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1100.0, 720.0));
    // SAFETY: `releasedWhenClosed` is turned off below, as a window made
    // outside a window controller must be.
    #[allow(unsafe_code)]
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: the app keeps a strong reference to the window.
    #[allow(unsafe_code)]
    unsafe {
        window.setReleasedWhenClosed(false);
    }
    window.setTitle(&NSString::from_str("LeanRows"));
    window.setContentMinSize(NSSize::new(480.0, 320.0));
    window
}

fn open_urls(urls: &NSArray<NSURL>) {
    // One window shows one file; the first file of a batch is opened.
    if let Some(path) = urls.iter().find_map(|url| url.to_file_path()) {
        open_path(&path);
    }
}

fn open_path(path: &Path) {
    with_app(|app| {
        if app.worker.is_none() {
            let woken = Arc::clone(&app.woken);
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                if !woken.swap(true, Ordering::AcqRel) {
                    DispatchQueue::main().exec_async(drain_events);
                }
            });
            match Worker::start_with_platform(wake, CellEncoding::Utf8, portable_platform()) {
                Ok(worker) => app.worker = Some(worker),
                Err(error) => {
                    app.fail(&format!("LeanRows could not start reading files: {error}"));
                    return;
                }
            }
        }
        let Some(worker) = &app.worker else {
            return;
        };
        app.serial = worker.submit_path(PathBuf::from(path));
        app.cached = CachedRange::default();
        app.pending = None;
        app.rows = 0;
        app.data_columns = 0;
        app.scan_complete = false;
        app.grid.set_shape(0, 0);
        app.grid.set_cache(Arc::default());
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        app.window.setTitle(&NSString::from_str(&name));
    });
}

/// Runs `body` with the app, unless it is already borrowed further up the
/// stack; the caller then tries again on the next main-queue turn.
fn with_app<R>(body: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().map(body)
    })
}

fn drain_events() {
    let again = with_app(|app| {
        app.woken.store(false, Ordering::Release);
        while let Some(event) = app.worker.as_ref().and_then(Worker::poll) {
            app.apply(&event);
        }
        app.ensure_viewport();
    });
    if again.is_none() {
        DispatchQueue::main().exec_async(drain_events);
    }
}

/// The grid moved: ask for its rows now, or on the next main-queue turn if
/// the app is busy further up the stack.
pub fn grid_scrolled() {
    if with_app(App::ensure_viewport).is_none() {
        DispatchQueue::main().exec_async(grid_scrolled);
    }
}

/// The grid is keeping its last frame until its rows arrive; draw anyway
/// once `wait` has passed.
pub fn wait_for_rows(wait: Duration) {
    run_after(wait, || {
        if with_app(|app| app.grid.end_wait_if_due()).is_none() {
            DispatchQueue::main().exec_async(|| {
                let _ = with_app(|app| app.grid.end_wait_if_due());
            });
        }
    });
}

/// The grid finished one `drawRect:`.
pub fn grid_drew(record: FrameRecord) {
    if with_app(|app| app.after_draw(record)).is_none() {
        DispatchQueue::main().exec_async(move || grid_drew(record));
    }
}

fn shut_down() {
    APP.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut()
            && let Some(app) = slot.as_mut()
        {
            // Dropping the worker stops its thread and removes its scratch
            // marker before the process exits.
            app.worker = None;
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
fn run_after(delay: Duration, work: impl FnOnce() + Send + 'static) {
    match DispatchTime::try_from(delay) {
        Ok(when) => {
            let _ = DispatchQueue::main().after(when, work);
        }
        Err(()) => DispatchQueue::main().exec_async(work),
    }
}

/// Quits from the main queue: through `AppKit` for success, so the app ends
/// as a user's quit would, or at once with a failing exit code.
fn quit(code: i32) {
    shut_down();
    if code != 0 {
        std::process::exit(code);
    }
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
}

impl App {
    fn apply(&mut self, event: &WorkerEvent) {
        if event.serial != self.serial {
            return;
        }
        if let WorkerResult::Failed { message } = &event.result {
            self.fail(message);
            return;
        }
        if let Some(columns) = event.columns {
            self.data_columns = usize::from(columns.data_columns());
        }
        self.rows = event.progress.available_rows;
        self.grid.set_shape(self.rows, self.data_columns);
        self.grid.set_cache(Arc::clone(&event.cache));
        self.cached = CachedRange {
            first: event.cache_first_row,
            count: u64::from(event.cached_rows),
        };
        self.pending = pending_after_answer(self.pending, event.cache_first_row);
        if event.progress.complete && !self.scan_complete {
            self.scan_complete = true;
            self.measurement.scan_complete_us = Some(elapsed_us(self.started));
            self.advance();
        }
    }

    fn ensure_viewport(&mut self) {
        let Some((first, last)) = self.grid.visible_rows() else {
            return;
        };
        let Some(start) = viewport_request(first, last, self.cached, self.pending, self.rows)
        else {
            return;
        };
        if let Some(worker) = &self.worker
            && worker.request_viewport(self.serial, start)
        {
            self.pending = Some(start);
        }
    }

    fn after_draw(&mut self, record: FrameRecord) {
        if !self.drawn_once {
            self.drawn_once = true;
            self.measurement.window_visible_us = Some(elapsed_us(self.started));
        }
        let shows_rows = record.all_rows_cached && record.first_row.is_some() && self.rows > 0;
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
                let at_end = record.last_row == Some(self.rows.saturating_sub(1));
                if shows_rows && at_end {
                    self.measurement.row_jump_draw_us = Some(record.draw_us);
                    // The frame is flushed to the window server when this
                    // run-loop pass ends; the next main-queue turn is after it.
                    DispatchQueue::main().exec_async(move || {
                        let _ = with_app(|app| {
                            app.measurement.row_jump_on_screen_us = Some(elapsed_us(jumped));
                            app.step = Step::Returning;
                            app.grid.scroll_to_row(0);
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
    }

    /// In a measure run: once the first rows are shown and the index is
    /// complete, trim the caches, read the footprint, and jump to the end.
    fn advance(&mut self) {
        if self.mode != Mode::Measure || self.step != Step::Loading {
            return;
        }
        if self.measurement.first_rows_us.is_none() || !self.scan_complete {
            return;
        }
        trim_heap();
        self.measurement.footprint_after_index = phys_footprint();
        let jumped = Instant::now();
        self.step = Step::Jumping(jumped);
        self.grid.scroll_to_row(u64::MAX);
    }

    fn finish(&mut self) {
        self.measurement.body_ink_samples = self.grid.body_ink_samples();
        self.measurement.rows = self.rows;
        self.measurement.data_columns = self.data_columns;
        println!("{}", self.measurement.to_json());
        DispatchQueue::main().exec_async(|| quit(0));
    }

    fn fail(&mut self, message: &str) {
        match self.mode {
            Mode::Normal => {
                self.window
                    .setTitle(&NSString::from_str(&format!("LeanRows: {message}")));
            }
            Mode::Measure | Mode::Hold(_) => {
                self.measurement.rows = self.rows;
                self.measurement.data_columns = self.data_columns;
                self.measurement.error = Some(message.to_owned());
                self.step = Step::Done;
                println!("{}", self.measurement.to_json());
                DispatchQueue::main().exec_async(|| quit(1));
            }
        }
    }
}
