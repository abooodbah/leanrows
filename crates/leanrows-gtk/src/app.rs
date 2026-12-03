//! The GTK application: one window with the grid, bound to the shared worker.
//!
//! A launch while a window is open hands its files to that window over
//! D-Bus (the single-instance rule of `GApplication`). The test modes run as their
//! own instance, so a window already open cannot take their file.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use gtk4::{gio, glib};
use leanrows_linux_bootstrap::{
    RendererDecision, RendererPolicy, configure_pre_gtk_env, trim_heap,
};
use leanrows_shell::document_engine::CellEncoding;
use leanrows_shell::platform::portable_platform;
use leanrows_shell::worker::{Worker, WorkerEvent, WorkerResult};

use crate::args::{Mode, USAGE, parse_arguments};
use crate::budget::DisplayBackend;
use crate::frame::FrameRecord;
use crate::grid_a11y::active_cell_name;
use crate::grid_accessible::live_objects;
use crate::grid_widget::GridView;
use crate::icons::{RESOURCE_PATH, SCALES, SYMBOLIC_SIZE, TITLE_BAR_ICONS};
use crate::memory::{current_pss_bytes, svg_loader_mapped};
use crate::smoke::{
    MAX_DOCUMENT_SMOKE_JSON_BYTES, ShellChecks, document_smoke_json, escape_json, event_is_usable,
    evidence_from_event, required_row_zero_columns,
};
use crate::viewport::{CachedRange, pending_after_answer, viewport_request};

/// The `GApplication` and D-Bus name.
pub const APPLICATION_ID: &str = "io.github.abooodbah.leanrows";

/// The bundled icons, compiled from `icons/hicolor` by `build.rs`.
static ICON_BUNDLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icons.gresource"));

/// The longest a test mode waits before it fails.
const TEST_TIMEOUT: Duration = Duration::from_mins(2);

thread_local! {
    static SHELL: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
}

/// Runs the shell and returns the process exit code.
#[must_use]
pub fn run() -> ExitCode {
    let started = Instant::now();
    // First, while the process has one thread: GTK reads these variables
    // when it starts, and the worker thread does not exist yet.
    let renderer = configure_pre_gtk_env(RendererPolicy::from_args(std::env::args_os().skip(1)));
    let Ok(arguments) = parse_arguments(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };

    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if matches!(
        arguments.mode,
        Mode::DocumentSmoke | Mode::Measure | Mode::AccessibilityTest
    ) {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = gtk4::Application::new(Some(APPLICATION_ID), flags);
    let shell = Rc::new(Shell {
        mode: arguments.mode,
        started,
        renderer,
        app: app.clone(),
        window: RefCell::new(None),
        grid: RefCell::new(None),
        worker: RefCell::new(None),
        document: RefCell::new(Document::default()),
        probe: RefCell::new(Probe::default()),
        exit_code: Cell::new(0),
    });
    SHELL.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&shell)));

    app.connect_startup(|_| {
        if let Err(error) = use_bundled_icons() {
            with_shell(|shell| shell.fail(&error));
        }
    });
    app.connect_activate(|_| with_shell(Shell::ensure_window));
    app.connect_open(|_, files, _| {
        with_shell(|shell| {
            shell.ensure_window();
            if let Some(path) = files.first().and_then(gio::prelude::FileExt::path) {
                shell.open_path(&path);
            }
        });
    });
    if arguments.mode == Mode::AccessibilityTest {
        // The test ends when standard input gives a line or ends; the
        // reading thread only queues the report on the main loop.
        std::thread::spawn(|| {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            glib::idle_add_full(glib::Priority::DEFAULT, || {
                with_shell(Shell::finish_accessibility_test);
                glib::ControlFlow::Break
            });
        });
    }
    if arguments.mode != Mode::Window {
        let timeout_shell = Rc::downgrade(&shell);
        glib::timeout_add_local_once(TEST_TIMEOUT, move || {
            if let Some(shell) = timeout_shell.upgrade() {
                let grid = shell
                    .grid()
                    .map_or_else(|| String::from("no grid"), |grid| grid.scroll_report());
                let document = shell.document.borrow();
                let message = format!(
                    "test mode timed out after {} s at {:?}; cached {:?}, pending {:?}; {grid}",
                    TEST_TIMEOUT.as_secs(),
                    shell.probe.borrow().stage,
                    document.cached,
                    document.pending,
                );
                drop(document);
                shell.fail(&message);
            }
        });
    }

    // GApplication reads its own options; the files go after `--` so a file
    // name that starts with `--` stays a file.
    let mut argv = vec![
        std::env::args_os()
            .next()
            .unwrap_or_else(|| "leanrows-gtk".into()),
        "--".into(),
    ];
    argv.extend(
        arguments
            .paths
            .iter()
            .map(|path| path.as_os_str().to_owned()),
    );
    let status = app.run_with_args_os(&argv);

    let code = shell.exit_code.get();
    SHELL.with(|slot| slot.borrow_mut().take());
    drop(shell);
    if code != 0 {
        return ExitCode::from(code);
    }
    if status == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn with_shell(action: impl FnOnce(&Rc<Shell>)) {
    let shell = SHELL.with(|slot| slot.borrow().clone());
    if let Some(shell) = shell {
        action(&shell);
    }
}

/// Called on the worker thread after each event: queues a main-loop call
/// that takes every event waiting. `idle_add_full` always runs the callback
/// on the main loop, never on the calling thread.
fn wake_ui() {
    glib::idle_add_full(glib::Priority::DEFAULT, || {
        with_shell(Shell::drain_worker_events);
        glib::ControlFlow::Break
    });
}

#[derive(Default)]
struct Document {
    serial: u64,
    path: PathBuf,
    cached: CachedRange,
    pending: Option<u64>,
    /// The latest event, kept for the smoke evidence.
    latest: Option<WorkerEvent>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Stage {
    #[default]
    FirstRows,
    ScanComplete,
    /// A jump is queued on the main loop and has not started.
    Queued,
    RowJump,
    ColumnJump,
    Back,
    Done,
}

/// Whether an SVG loader was mapped at each PSS reading.
#[derive(Default)]
struct SvgLoaderSeen {
    after_first_paint: bool,
    after_jumps: bool,
}

/// The PSS right before and right after `trim_heap`, and whether an SVG
/// loader is mapped at that point.
struct TrimReading {
    before: u64,
    after: u64,
    svg_loader: bool,
}

#[derive(Default)]
struct Probe {
    stage: Stage,
    first_rows: Option<Duration>,
    scan_complete: Option<Duration>,
    complete_at_first_rows: bool,
    pss_first_paint: u64,
    pss_after_trim: u64,
    jump_started: Option<Instant>,
    jump_frames_before: u64,
    row_jump: Option<Duration>,
    row_jump_frames: u64,
    row_jump_moved: bool,
    column_jump: Option<Duration>,
    column_jump_moved: bool,
    column_jump_frames: u64,
    pss_before_scroll_back_trim: u64,
    pss_after_scroll_back: u64,
    svg_loader: SvgLoaderSeen,
    renderer_name: String,
    /// When the frame being drawn started painting (the frame clock's
    /// before-paint).
    paint_started: Option<Instant>,
    /// Not gated: when the worker's rows for the row jump arrived.
    row_jump_cache: Option<Duration>,
    row_jump_paint: Option<Duration>,
    column_jump_paint: Option<Duration>,
}

struct Shell {
    mode: Mode,
    started: Instant,
    renderer: RendererDecision,
    app: gtk4::Application,
    window: RefCell<Option<gtk4::ApplicationWindow>>,
    grid: RefCell<Option<GridView>>,
    worker: RefCell<Option<Worker>>,
    document: RefCell<Document>,
    probe: RefCell<Probe>,
    exit_code: Cell<u8>,
}

impl Shell {
    fn grid(&self) -> Option<GridView> {
        self.grid.borrow().clone()
    }

    fn ensure_window(self: &Rc<Self>) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.present();
            return;
        }
        let grid = GridView::new();
        let scrolled = gtk4::ScrolledWindow::builder()
            .child(&grid)
            .hexpand(true)
            .vexpand(true)
            .build();
        let window = gtk4::ApplicationWindow::builder()
            .application(&self.app)
            .title("LeanRows")
            .default_width(1000)
            .default_height(700)
            .child(&scrolled)
            .build();

        // Ask for rows as soon as the scroll position changes, before the
        // next frame is drawn, so a jump can be drawn with real cells.
        let weak = Rc::downgrade(self);
        scrolled.vadjustment().connect_value_changed(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.ensure_viewport();
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_map(move |window| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if let Some(renderer) = window.renderer() {
                renderer
                    .type_()
                    .name()
                    .clone_into(&mut shell.probe.borrow_mut().renderer_name);
            }
            if let Some(clock) = window.frame_clock() {
                let weak = Rc::downgrade(&shell);
                clock.connect_before_paint(move |_| {
                    if let Some(shell) = weak.upgrade() {
                        shell.probe.borrow_mut().paint_started = Some(Instant::now());
                    }
                });
                let weak = Rc::downgrade(&shell);
                clock.connect_after_paint(move |_| {
                    if let Some(shell) = weak.upgrade() {
                        shell.after_paint();
                    }
                });
            }
        });
        *self.grid.borrow_mut() = Some(grid.clone());
        *self.window.borrow_mut() = Some(window.clone());
        // GTK gives the first focus to the grid, the window's only
        // focusable widget; the smoke checks that it holds it.
        window.present();
        if self.mode == Mode::HandoverTest {
            println!("{{\"schema\":\"leanrows.gtk-handover\",\"version\":1,\"state\":\"ready\"}}");
        }
    }

    fn open_path(self: &Rc<Self>, path: &Path) {
        if self.worker.borrow().is_none() {
            match Worker::start_with_platform(
                Arc::new(wake_ui),
                CellEncoding::Utf8,
                portable_platform(),
            ) {
                Ok(worker) => *self.worker.borrow_mut() = Some(worker),
                Err(error) => {
                    self.fail(&format!("the document worker could not start: {error}"));
                    return;
                }
            }
        }
        let serial = self
            .worker
            .borrow()
            .as_ref()
            .map_or(0, |worker| worker.submit_path(path.to_path_buf()));
        *self.document.borrow_mut() = Document {
            serial,
            path: path.to_path_buf(),
            ..Document::default()
        };
        if let Some(grid) = self.grid() {
            grid.set_shape(0, 0);
            grid.set_cache(Arc::default());
        }
        if let Some(window) = self.window.borrow().as_ref() {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            window.set_title(Some(&format!("{name} - LeanRows")));
        }
    }

    fn drain_worker_events(self: &Rc<Self>) {
        loop {
            let event = self.worker.borrow().as_ref().and_then(Worker::poll);
            let Some(event) = event else {
                break;
            };
            self.apply_event(event);
        }
    }

    fn apply_event(self: &Rc<Self>, event: WorkerEvent) {
        if let WorkerResult::Failed { message } = &event.result {
            let message = message.clone();
            if let Some(window) = self.window.borrow().as_ref() {
                window.set_title(Some(&format!("LeanRows - {message}")));
            }
            if self.mode != Mode::Window {
                self.fail(&format!("the file could not be opened: {message}"));
            }
            return;
        }
        let data_columns = event
            .columns
            .map_or(0, |columns| usize::from(columns.data_columns()));
        let total_cols = if data_columns == 0 {
            0
        } else {
            data_columns + 1
        };
        if let Some(grid) = self.grid() {
            grid.set_shape(event.progress.available_rows, total_cols);
            grid.set_cache(Arc::clone(&event.cache));
        }
        {
            let mut document = self.document.borrow_mut();
            document.cached = CachedRange {
                first: event.cache_first_row,
                count: u64::from(event.cached_rows),
            };
            document.pending = pending_after_answer(document.pending, event.cache_first_row);
        }
        if self.mode == Mode::Measure {
            let mut probe = self.probe.borrow_mut();
            let last_cached = event
                .cache_first_row
                .saturating_add(u64::from(event.cached_rows));
            if probe.stage == Stage::RowJump
                && probe.row_jump_cache.is_none()
                && event.progress.available_rows > 0
                && last_cached >= event.progress.available_rows
            {
                probe.row_jump_cache = probe.jump_started.map(|start| start.elapsed());
            }
        }
        let complete = event.progress.complete;
        let unusable_and_done = complete && !event_is_usable(&event);
        self.document.borrow_mut().latest = Some(event);
        if complete {
            let mut probe = self.probe.borrow_mut();
            if probe.scan_complete.is_none() {
                probe.scan_complete = Some(self.started.elapsed());
            }
        }
        if unusable_and_done && self.mode == Mode::DocumentSmoke {
            self.fail("the file has no rows to show");
            return;
        }
        self.ensure_viewport();
        // The row jump starts once the first rows are drawn and the scan
        // has finished, so the last row is the file's last row.
        if complete
            && self.mode == Mode::Measure
            && self.probe.borrow().stage == Stage::ScanComplete
        {
            self.start_row_jump();
        }
    }

    /// Asks the worker for rows when a visible row is not cached and the
    /// same request is not already pending.
    fn ensure_viewport(&self) {
        let Some(grid) = self.grid() else {
            return;
        };
        let Some((first, last)) = grid.visible_rows() else {
            return;
        };
        let (total_rows, _) = grid.shape();
        let mut document = self.document.borrow_mut();
        let Some(start) =
            viewport_request(first, last, document.cached, document.pending, total_rows)
        else {
            return;
        };
        let sent = self
            .worker
            .borrow()
            .as_ref()
            .is_some_and(|worker| worker.request_viewport(document.serial, start));
        if sent {
            document.pending = Some(start);
        }
    }

    fn after_paint(self: &Rc<Self>) {
        self.ensure_viewport();
        let Some(grid) = self.grid() else {
            return;
        };
        let frame = grid.last_frame();
        match self.mode {
            Mode::Window => {}
            Mode::DocumentSmoke => self.finish_smoke_when_drawn(&grid, frame),
            Mode::Measure => self.measure_step(&grid, frame),
            Mode::HandoverTest => self.finish_handover_when_drawn(frame),
            Mode::AccessibilityTest => self.accessibility_ready_when_drawn(&grid, frame),
        }
    }

    /// Prints the ready line once row 0 is drawn and the scan is complete,
    /// so the screen reader client sees the final row count.
    fn accessibility_ready_when_drawn(&self, grid: &GridView, frame: FrameRecord) {
        if self.probe.borrow().stage != Stage::FirstRows || !frame.shows_first_rows() {
            return;
        }
        let complete = self
            .document
            .borrow()
            .latest
            .as_ref()
            .is_some_and(|event| event.progress.complete);
        if !complete {
            return;
        }
        self.probe.borrow_mut().stage = Stage::ScanComplete;
        let (rows, cols) = grid.shape();
        let (live_rows, live_cells) = live_objects();
        println!(
            "{{\"schema\":\"leanrows.gtk-accessibility\",\"version\":1,\"state\":\"ready\",\"pid\":{},\"rows\":{rows},\"columns\":{cols},\"live_row_objects\":{live_rows},\"live_cell_objects\":{live_cells}}}",
            std::process::id()
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// The accessibility test's report: what the grid holds after the
    /// client ran, and the PSS after a heap trim.
    fn finish_accessibility_test(self: &Rc<Self>) {
        if self.probe.borrow().stage != Stage::ScanComplete {
            self.fail("the accessibility test ended before the rows were ready");
            return;
        }
        self.probe.borrow_mut().stage = Stage::Done;
        let Some(grid) = self.grid() else {
            self.fail("the window is gone");
            return;
        };
        let Some(reading) = self.read_around_trim() else {
            return;
        };
        let (rows, cols) = grid.shape();
        let (active_row, active_col) = grid.active_cell();
        let (live_rows, live_cells) = live_objects();
        let (accessible_rows, accessible_cols) = grid.accessible_shape();
        let view = grid.view_span();
        let (view_rows, view_cols) = (view.row_slots(), view.col_slots());
        let (grid_relations, row_relations, cell_relations) = grid.accessible_relations_set();
        let frame = grid.last_frame();
        // The grid lines' opacity as a share of the text's, in thousandths.
        let text_alpha = f32::from_bits(frame.text_rgba[3]);
        let line_alpha = f32::from_bits(frame.grid_line_rgba[3]);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let line_milli = if text_alpha > 0.0 {
            (line_alpha / text_alpha * 1000.0).round() as u32
        } else {
            0
        };
        println!(
            "{{\"schema\":\"leanrows.gtk-accessibility\",\"version\":1,\"state\":\"report\",\"rows\":{rows},\"columns\":{cols},\"active_row\":{active_row},\"active_column\":{active_col},\"accessible_rows\":{accessible_rows},\"accessible_columns\":{accessible_cols},\"view_rows\":{view_rows},\"view_columns\":{view_cols},\"live_row_objects\":{live_rows},\"live_cell_objects\":{live_cells},\"grid_count_relations\":{grid_relations},\"row_position_relations\":{row_relations},\"active_cell_position_relations\":{cell_relations},\"pss_before_trim_bytes\":{},\"pss_after_trim_bytes\":{},\"svg_loader\":{},\"high_contrast\":{},\"frame_high_contrast\":{},\"grid_line_alpha_milli\":{line_milli},\"active_border_drawn\":{},\"active_border_is_text\":{},\"label\":\"{}\"}}",
            reading.before,
            reading.after,
            reading.svg_loader,
            grid.high_contrast(),
            frame.high_contrast,
            frame.active_border_rgba.is_some(),
            frame.active_border_rgba == Some(frame.text_rgba),
            escape_json(&grid.accessible_label()),
        );
        self.app.quit();
    }

    fn finish_smoke_when_drawn(&self, grid: &GridView, frame: FrameRecord) {
        if self.probe.borrow().stage == Stage::Done {
            return;
        }
        let document = self.document.borrow();
        let Some(event) = document.latest.as_ref() else {
            return;
        };
        let Some(required) = required_row_zero_columns(event) else {
            return;
        };
        if !frame.shows_row_zero_columns(required) {
            return;
        }
        let Some(evidence) = evidence_from_event(event) else {
            return;
        };
        drop(document);
        self.probe.borrow_mut().stage = Stage::Done;
        let checks = self.shell_checks(grid, frame, &evidence.preview);
        let json = document_smoke_json(&evidence, checks);
        if json.len() > MAX_DOCUMENT_SMOKE_JSON_BYTES {
            self.fail("the document smoke JSON is longer than its bound");
            return;
        }
        if !checks.all_passed() {
            eprintln!("document smoke shell checks: {checks:?}");
            self.exit_code.set(1);
        }
        println!("{json}");
        self.app.quit();
    }

    fn shell_checks(&self, grid: &GridView, frame: FrameRecord, first_cell: &str) -> ShellChecks {
        let window = self.window.borrow().clone();
        let controls = window.as_ref().is_some_and(WidgetExt::is_mapped)
            && grid.is_mapped()
            && grid.width() > 0
            && grid.height() > 0;
        // The grid must already hold the keyboard focus the window gave it;
        // the check does not take the focus itself.
        let keyboard_focus = window
            .as_ref()
            .and_then(GtkWindowExt::focus)
            .is_some_and(|focus| focus == *grid.upcast_ref::<gtk4::Widget>());
        grid.select_cell(0, 1, false);
        let accessibility =
            self.document.borrow().latest.as_ref().is_some_and(|event| {
                grid.accessible_label() == active_cell_name(&event.cache, 0, 1)
            }) && grid.accessible_label().ends_with(first_cell);
        let theme_text = grid.color();
        let system_colors = grid.has_css_class("view")
            && frame.text_rgba
                == [
                    theme_text.red().to_bits(),
                    theme_text.green().to_bits(),
                    theme_text.blue().to_bits(),
                    theme_text.alpha().to_bits(),
                ];
        ShellChecks {
            controls,
            accessibility,
            keyboard_focus,
            system_colors,
        }
    }

    fn finish_handover_when_drawn(&self, frame: FrameRecord) {
        if self.probe.borrow().stage == Stage::Done || !frame.shows_first_rows() {
            return;
        }
        let document = self.document.borrow();
        let Some(first_cell) = document
            .latest
            .as_ref()
            .and_then(|event| event.cache.cell_utf8(0, 1).map(str::to_owned))
        else {
            return;
        };
        let path = document.path.display().to_string();
        drop(document);
        self.probe.borrow_mut().stage = Stage::Done;
        println!(
            "{{\"schema\":\"leanrows.gtk-handover\",\"version\":1,\"state\":\"opened\",\"path\":\"{}\",\"first_cell\":\"{}\"}}",
            escape_json(&path),
            escape_json(&first_cell)
        );
        self.app.quit();
    }

    fn measure_step(self: &Rc<Self>, grid: &GridView, frame: FrameRecord) {
        let stage = self.probe.borrow().stage;
        match stage {
            Stage::FirstRows => {
                if !frame.shows_first_rows() {
                    return;
                }
                let elapsed = self.started.elapsed();
                let complete = self
                    .document
                    .borrow()
                    .latest
                    .as_ref()
                    .is_some_and(|event| event.progress.complete);
                let Some(reading) = self.read_around_trim() else {
                    return;
                };
                let mut probe = self.probe.borrow_mut();
                probe.svg_loader.after_first_paint = reading.svg_loader;
                probe.first_rows = Some(elapsed);
                probe.complete_at_first_rows = complete;
                probe.pss_first_paint = reading.before;
                probe.pss_after_trim = reading.after;
                probe.stage = Stage::ScanComplete;
                let scan_done = probe.scan_complete.is_some();
                drop(probe);
                if scan_done {
                    self.start_row_jump();
                }
            }
            Stage::ScanComplete | Stage::Queued | Stage::Done => {}
            Stage::RowJump => {
                if !frame.shows_last_row(grid.shape().0) {
                    return;
                }
                let mut probe = self.probe.borrow_mut();
                let Some(paint_started) = probe.paint_started else {
                    drop(probe);
                    self.fail("the row jump's frame has no before-paint time");
                    return;
                };
                probe.row_jump = probe.jump_started.map(|start| start.elapsed());
                probe.row_jump_frames = frame.frames - probe.jump_frames_before;
                probe.row_jump_paint = Some(paint_started.elapsed());
                drop(probe);
                self.queue_jump(Stage::ColumnJump);
            }
            Stage::ColumnJump => {
                if !frame.shows_last_column(grid.shape().1) {
                    return;
                }
                let mut probe = self.probe.borrow_mut();
                let Some(paint_started) = probe.paint_started else {
                    drop(probe);
                    self.fail("the column jump's frame has no before-paint time");
                    return;
                };
                probe.column_jump = probe.jump_started.map(|start| start.elapsed());
                probe.column_jump_frames = frame.frames - probe.jump_frames_before;
                probe.column_jump_paint = Some(paint_started.elapsed());
                drop(probe);
                self.queue_jump(Stage::Back);
            }
            Stage::Back => {
                if !frame.shows_top() {
                    return;
                }
                let Some(reading) = self.read_around_trim() else {
                    return;
                };
                let mut probe = self.probe.borrow_mut();
                probe.svg_loader.after_jumps = reading.svg_loader;
                probe.pss_before_scroll_back_trim = reading.before;
                probe.pss_after_scroll_back = reading.after;
                drop(probe);
                self.probe.borrow_mut().stage = Stage::Done;
                let Some(window) = self.window.borrow().clone() else {
                    self.fail("the window is gone");
                    return;
                };
                self.print_measurement(grid, &window);
                self.app.quit();
            }
        }
    }

    /// Reads PSS, trims the heap, reads PSS again and checks the mappings
    /// for an SVG loader. Fails the measurement when any of them cannot be
    /// read.
    fn read_around_trim(&self) -> Option<TrimReading> {
        let before = current_pss_bytes();
        let _ = trim_heap();
        let after = current_pss_bytes();
        let (Ok(before), Ok(after)) = (before, after) else {
            self.fail("PSS could not be read");
            return None;
        };
        match svg_loader_mapped() {
            Ok(svg_loader) => Some(TrimReading {
                before,
                after,
                svg_loader,
            }),
            Err(error) => {
                self.fail(&error);
                None
            }
        }
    }

    fn start_row_jump(self: &Rc<Self>) {
        self.queue_jump(Stage::RowJump);
    }

    /// Queues the next measured jump on the main loop. The stage changes
    /// when the jump starts, so a frame drawn in between is not counted.
    /// A jump that cannot move (every row or column already fits) still
    /// draws one frame, so the measurement goes on.
    fn queue_jump(self: &Rc<Self>, next: Stage) {
        self.probe.borrow_mut().stage = Stage::Queued;
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            let Some(grid) = shell.grid() else {
                return;
            };
            let frames = grid.last_frame().frames;
            {
                let mut probe = shell.probe.borrow_mut();
                probe.jump_frames_before = frames;
                probe.jump_started = Some(Instant::now());
                probe.stage = next;
            }
            let moved = match next {
                Stage::RowJump => grid.scroll_to_last_row(),
                Stage::ColumnJump => grid.scroll_to_last_col(),
                _ => grid.scroll_to_origin(),
            };
            match next {
                Stage::RowJump => shell.probe.borrow_mut().row_jump_moved = moved,
                Stage::ColumnJump => shell.probe.borrow_mut().column_jump_moved = moved,
                _ => {}
            }
            if !moved {
                grid.queue_draw();
            }
        });
    }

    fn print_measurement(&self, grid: &GridView, window: &gtk4::ApplicationWindow) {
        let display = WidgetExt::display(window);
        let backend = DisplayBackend::from_display_type(display.type_().name())
            .map_or("other", DisplayBackend::as_str);
        let client_decorated = window.has_css_class("csd") || window.has_css_class("solid-csd");
        let icons = title_bar_icon_report(&display);
        let probe = self.probe.borrow();
        let micros = |value: Option<Duration>| {
            value.map_or(0, |duration| {
                u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
            })
        };
        let (rows, cols) = grid.shape();
        println!(
            "{{\"schema\":\"leanrows.gtk-measure\",\"version\":1,\"renderer\":\"{}\",\"renderer_mode\":\"{}\",\"renderer_env_applied\":{},\"rows\":{rows},\"columns\":{cols},\"first_rows_us\":{},\"scan_complete_us\":{},\"scan_complete_at_first_rows\":{},\"pss_first_paint_bytes\":{},\"pss_after_trim_bytes\":{},\"row_jump_us\":{},\"row_jump_frames\":{},\"row_jump_moved\":{},\"column_jump_us\":{},\"column_jump_frames\":{},\"column_jump_moved\":{},\"pss_before_scroll_back_trim_bytes\":{},\"pss_after_scroll_back_bytes\":{},\"row_jump_cache_us\":{},\"row_jump_paint_us\":{},\"column_jump_paint_us\":{},\"display_backend\":\"{backend}\",\"client_decorated\":{client_decorated},\"svg_loader_after_first_paint\":{},\"svg_loader_after_jumps\":{},\"title_bar_icons\":\"{}\"}}",
            escape_json(&probe.renderer_name),
            self.renderer.mode.as_str(),
            self.renderer.applied,
            micros(probe.first_rows),
            micros(probe.scan_complete),
            probe.complete_at_first_rows,
            probe.pss_first_paint,
            probe.pss_after_trim,
            micros(probe.row_jump),
            probe.row_jump_frames,
            probe.row_jump_moved,
            micros(probe.column_jump),
            probe.column_jump_frames,
            probe.column_jump_moved,
            probe.pss_before_scroll_back_trim,
            probe.pss_after_scroll_back,
            micros(probe.row_jump_cache),
            micros(probe.row_jump_paint),
            micros(probe.column_jump_paint),
            probe.svg_loader.after_first_paint,
            probe.svg_loader.after_jumps,
            escape_json(&icons.join(" ")),
        );
    }

    fn fail(&self, message: &str) {
        eprintln!("leanrows-gtk: {message}");
        self.exit_code.set(1);
        self.app.quit();
    }
}

/// Points the display's icon theme at the bundled icons only.
///
/// The system themes are taken off the search path, so a title-bar button
/// cannot fall back to the theme's SVG icon: drawing one would load the
/// gdk-pixbuf SVG loader and librsvg into the process (librsvg alone was
/// 4640 kB of PSS under mutter on ubuntu-24.04).
/// GTK's own resource icons go with them; no widget the window uses needs
/// one.
fn use_bundled_icons() -> Result<(), String> {
    let bundle = gio::Resource::from_data(&glib::Bytes::from_static(ICON_BUNDLE))
        .map_err(|error| format!("the icon bundle cannot be read: {error}"))?;
    gio::resources_register(&bundle);
    let display = gtk4::gdk::Display::default().ok_or("there is no display")?;
    let theme = gtk4::IconTheme::for_display(&display);
    theme.set_search_path(&[]);
    theme.set_resource_path(&[RESOURCE_PATH]);
    Ok(())
}

/// What the window's icon theme resolves the title-bar icons to: one URI
/// per icon and scale, in [`TITLE_BAR_ICONS`] then [`SCALES`] order, and
/// `none` when the lookup has no file.
fn title_bar_icon_report(display: &gtk4::gdk::Display) -> Vec<String> {
    let theme = gtk4::IconTheme::for_display(display);
    let size = i32::try_from(SYMBOLIC_SIZE).unwrap_or(i32::MAX);
    let mut uris = Vec::new();
    for name in TITLE_BAR_ICONS {
        for scale in SCALES {
            let icon = theme.lookup_icon(
                name,
                &[],
                size,
                i32::try_from(scale).unwrap_or(i32::MAX),
                gtk4::TextDirection::Ltr,
                gtk4::IconLookupFlags::empty(),
            );
            uris.push(
                icon.file()
                    .map_or_else(|| String::from("none"), |file| file.uri().to_string()),
            );
        }
    }
    uris
}
