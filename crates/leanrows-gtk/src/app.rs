//! The GTK application: one window with the chrome, the tabs and the grid,
//! each tab bound to its own shared worker.
//!
//! A launch while a window is open hands its files to that window over
//! D-Bus (the single-instance rule of `GApplication`). The test modes, and a
//! launch with update check hooks, run as their own instance, so a window
//! already open cannot take their file.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use leanrows_linux_bootstrap::{
    RendererDecision, RendererPolicy, configure_pre_gtk_env, trim_heap,
};
use leanrows_shell::chrome::{EmptyKind, event_chrome, file_meta_text};
use leanrows_shell::columns::HiddenColumns;
use leanrows_shell::document_engine::CellEncoding;
use leanrows_shell::localization::{english, fill, strings, translate_message};
use leanrows_shell::places::ResumeGate;
use leanrows_shell::platform::portable_platform;
use leanrows_shell::scroll::ShownRows;
use leanrows_shell::sort_coordinator::SortPermit;
use leanrows_shell::status::worker_status;
use leanrows_shell::tabs::{
    Closed, MAX_OPEN_TABS, OpenPlan, SUPPORTED_EXTENSIONS, TabId, TabSet,
    is_supported_document_path,
};
use leanrows_shell::worker::{Worker, WorkerEvent, WorkerResult, WorkerSortState};

#[path = "app_find.rs"]
mod find;
#[path = "app_places.rs"]
mod places;
#[path = "app_settings.rs"]
mod settings;
#[path = "app_sort.rs"]
mod sort;
#[path = "app_update.rs"]
mod update;

use find::TabFind;
use settings::SettingsState;
use update::UpdateState;

use crate::args::{Mode, USAGE, parse_arguments};
use crate::budget::DisplayBackend;
use crate::chrome::{Chrome, GotoBox, TabChrome};
use crate::column_view::{ColumnView, order_changed};
use crate::frame::FrameRecord;
use crate::grid_a11y::active_cell_name;
use crate::grid_accessible::live_objects;
use crate::grid_layout::ColumnWidths;
use crate::grid_widget::GridView;
use crate::icons::{RESOURCE_PATH, SCALES, SYMBOLIC_SIZE, TITLE_BAR_ICONS};
use crate::keys::{ACCELERATORS, Command};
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

/// The tabs test's own limit: it runs many commands, each quick.
const TABS_TEST_TIMEOUT: Duration = Duration::from_mins(5);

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

    // Before any word is made: the welcome tab below takes its words from
    // the language the saved choice or the system asks for.
    let settings = SettingsState::load();

    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if arguments.runs_alone() {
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
        chrome: RefCell::new(None),
        tabs: RefCell::new(TabSet::new(TabDoc::default())),
        strip: RefCell::new(Vec::new()),
        syncing_strip: Cell::new(false),
        shortcuts: RefCell::new(None),
        late_shortcuts: RefCell::new(None),
        composing: Cell::new(false),
        sheet_key_from_rows: Cell::new(false),
        goto: RefCell::new(None),
        more_model: RefCell::new(None),
        header_menu: RefCell::new(None),
        header_model: RefCell::new(None),
        held_sort: RefCell::new(None),
        wheel_pending: Cell::new(0),
        placing: Cell::new(false),
        drawn_tops: RefCell::new(Vec::new()),
        places_file: places::places_file(&arguments),
        dialog: RefCell::new(None),
        waiting: RefCell::new(None),
        painted_since_change: Cell::new(false),
        probe: RefCell::new(Probe::default()),
        settings,
        update: UpdateState::new(&arguments),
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
            let paths: Vec<PathBuf> = files
                .iter()
                .filter_map(gio::prelude::FileExt::path)
                .collect();
            shell.open_paths(paths);
        });
    });
    if matches!(arguments.mode, Mode::AccessibilityTest | Mode::TabsTest) {
        read_commands();
    }
    if arguments.mode != Mode::Window {
        arm_test_timeout(&shell);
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

/// Fails a test mode that has not finished in its time.
fn arm_test_timeout(shell: &Rc<Shell>) {
    let limit = if shell.mode == Mode::TabsTest {
        TABS_TEST_TIMEOUT
    } else {
        TEST_TIMEOUT
    };
    let timeout_shell = Rc::downgrade(shell);
    glib::timeout_add_local_once(limit, move || {
        if let Some(shell) = timeout_shell.upgrade() {
            let grid = shell
                .grid()
                .map_or_else(|| String::from("no grid"), |grid| grid.scroll_report());
            let tabs = shell.tabs.borrow();
            let document = tabs.active();
            let message = format!(
                "test mode timed out after {} s at {:?}; cached {:?}, pending {:?}; {grid}",
                limit.as_secs(),
                shell.probe.borrow().stage,
                document.cached,
                document.pending,
            );
            drop(tabs);
            shell.fail(&message);
        }
    });
}

fn with_shell(action: impl FnOnce(&Rc<Shell>)) {
    let shell = SHELL.with(|slot| slot.borrow().clone());
    if let Some(shell) = shell {
        action(&shell);
    }
}

/// Reads the test modes' commands from standard input, one per line, and
/// runs each on the main loop in order. The end of input is an empty
/// command.
fn read_commands() {
    std::thread::spawn(|| {
        let stdin = std::io::stdin();
        loop {
            let mut line = String::new();
            let ended = matches!(stdin.read_line(&mut line), Ok(0) | Err(_));
            let command = line.trim_end_matches(['\r', '\n']).to_owned();
            glib::idle_add_full(glib::Priority::DEFAULT, move || {
                let command = command.clone();
                with_shell(|shell| shell.run_test_command(&command));
                glib::ControlFlow::Break
            });
            if ended {
                break;
            }
        }
    });
}

/// Called on a worker thread after each event: queues a main-loop call
/// that takes every event waiting. `idle_add_full` always runs the callback
/// on the main loop, never on the calling thread.
fn wake_ui() {
    glib::idle_add_full(glib::Priority::DEFAULT, || {
        with_shell(Shell::drain_worker_events);
        glib::ControlFlow::Break
    });
}

/// Where the grid was when its tab stopped showing.
#[derive(Clone, Copy, Debug, Default)]
struct TabView {
    vertical: f64,
    horizontal: f64,
    row: u64,
    col: usize,
}

/// One tab: its file, its worker, and what it shows.
struct TabDoc {
    path: Option<PathBuf>,
    /// The path as the file system resolves it, to find a file already open.
    key: Option<PathBuf>,
    worker: Option<Worker>,
    serial: u64,
    cached: CachedRange,
    pending: Option<u64>,
    /// The latest event, kept to show the tab again and for the smoke.
    latest: Option<WorkerEvent>,
    /// The serial of the file that was read to its end once. More rows in
    /// it are new ones.
    read_to_end: Option<u64>,
    view: TabView,
    /// Whether the tab may still move to the remembered place.
    resume: ResumeGate,
    chrome: TabChrome,
    /// The tab's search and the match it last moved to.
    find: TabFind,
    /// The tab's sort as the worker last told it, or as last asked for.
    sort: Option<WorkerSortState>,
    /// The file column the More menu's sort entries sort: the header
    /// clicked last, 1 at first.
    sort_column: usize,
    /// The data columns the tab does not show.
    hidden: HiddenColumns,
    /// The column widths the reader set, kept while another tab shows.
    widths: ColumnWidths,
}

impl Default for TabDoc {
    fn default() -> Self {
        Self {
            path: None,
            key: None,
            worker: None,
            serial: 0,
            cached: CachedRange::default(),
            pending: None,
            latest: None,
            read_to_end: None,
            view: TabView::default(),
            resume: ResumeGate::default(),
            chrome: TabChrome::welcome(),
            find: TabFind::default(),
            sort: None,
            sort_column: 1,
            hidden: HiddenColumns::NONE,
            widths: ColumnWidths::default(),
        }
    }
}

impl TabDoc {
    /// Keeps the latest event.
    fn keep(&mut self, event: WorkerEvent) {
        if event.progress.complete {
            self.read_to_end = Some(event.serial);
        }
        self.latest = Some(event);
    }

    fn is_blank(&self) -> bool {
        self.path.is_none()
    }

    /// Rows, and the columns the grid shows, from the latest event.
    fn shape(&self) -> (u64, ColumnView) {
        let rows = self
            .latest
            .as_ref()
            .map_or(0, |event| event.progress.available_rows);
        (rows, self.column_view())
    }

    /// The file's columns under the tab's hidden columns and sort.
    fn column_view(&self) -> ColumnView {
        ColumnView::new(
            self.latest.as_ref().and_then(|event| event.columns),
            self.hidden,
            self.sort.as_ref().and_then(|sort| sort.committed),
        )
    }

    /// Whether the tab has nothing more to show without a scroll: its scan
    /// finished, or it shows a final empty state.
    fn settled(&self) -> bool {
        matches!(
            self.chrome.empty,
            Some(EmptyKind::Welcome | EmptyKind::Failed(_) | EmptyKind::Empty)
        ) || self
            .latest
            .as_ref()
            .is_some_and(|event| event.progress.complete)
    }
}

/// `template` with its `{error}` filled in, in the language shown now.
fn failed(template: &str, error: &str) -> String {
    fill(template, &[("error", &translate_message(error))])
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

/// A test-mode reply printed once the active tab settles and is drawn.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Waiting {
    /// The accessibility test's ready line.
    AccessibilityReady,
    /// The tabs test's report, named after its command.
    TabsReport(String),
    /// The Find test's report, named after its command.
    FindReport(String),
    /// The settings test's report, named after its command.
    SettingsReport(String),
    /// The remembered places test's report, named after its command.
    PlacesReport(String),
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
    /// The PSS of System V shared memory (MIT-SHM images) after the jumps.
    sysv_shm_after_jumps: u64,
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
    chrome: RefCell<Option<Rc<Chrome>>>,
    tabs: RefCell<TabSet<TabDoc>>,
    /// The tabs and labels the strip shows now.
    strip: RefCell<Vec<(TabId, String)>>,
    /// Set while the strip is rebuilt, so its page signals are not taken as
    /// the reader switching tabs.
    syncing_strip: Cell<bool>,
    shortcuts: RefCell<Option<gtk4::ShortcutController>>,
    late_shortcuts: RefCell<Option<gtk4::ShortcutController>>,
    /// Whether an input method is composing text in the Find box.
    composing: Cell<bool>,
    /// Whether a sheet key opened another sheet from the rows, so the rows
    /// take the keyboard back when that sheet shows and the key works
    /// again.
    sheet_key_from_rows: Cell<bool>,
    /// The Go to row box, once Ctrl+G built it.
    goto: RefCell<Option<Rc<GotoBox>>>,
    /// The More menu as it was made when it last opened.
    more_model: RefCell<Option<gio::Menu>>,
    /// The header menu, once a right-click on a header built it, and its
    /// entries as they were made when it last opened.
    header_menu: RefCell<Option<gtk4::PopoverMenu>>,
    header_model: RefCell<Option<gio::Menu>>,
    /// The sorting permit the sort test holds, as a sort in another tab
    /// would.
    held_sort: RefCell<Option<SortPermit>>,
    /// Ctrl+wheel movement not yet a whole notch.
    wheel_pending: Cell<i32>,
    /// Whether the app itself is moving the grid, so the move is not the
    /// reader's.
    placing: Cell<bool>,
    places_file: Option<PathBuf>,
    /// The top row of each frame drawn with rows since the last report of
    /// the remembered places test.
    drawn_tops: RefCell<Vec<u64>>,
    /// The Open dialog's cancel switch while it is open.
    dialog: RefCell<Option<gio::Cancellable>>,
    waiting: RefCell<Option<Waiting>>,
    /// Whether a frame was drawn since the active tab last changed.
    painted_since_change: Cell<bool>,
    probe: RefCell<Probe>,
    /// The theme, zoom and language choices and the settings panel.
    settings: SettingsState,
    /// The optional update check.
    update: UpdateState,
    exit_code: Cell<u8>,
}

impl Shell {
    fn grid(&self) -> Option<GridView> {
        self.grid.borrow().clone()
    }

    fn chrome(&self) -> Option<Rc<Chrome>> {
        self.chrome.borrow().clone()
    }

    fn wire_scrolling(self: &Rc<Self>, chrome: &Chrome) {
        // Ask for rows as soon as the scroll position changes, before the
        // next frame is drawn, so a jump can be drawn with real cells.
        let weak = Rc::downgrade(self);
        chrome
            .scrolled
            .vadjustment()
            .connect_value_changed(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.ensure_viewport();
                    shell.note_view();
                }
            });
        let weak = Rc::downgrade(self);
        chrome
            .scrolled
            .hadjustment()
            .connect_value_changed(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.note_view();
                }
            });
    }

    fn ensure_window(self: &Rc<Self>) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.present();
            return;
        }
        let grid = GridView::new();
        let chrome = Rc::new(Chrome::new(&grid));
        let window = gtk4::ApplicationWindow::builder()
            .application(&self.app)
            .title("LeanRows")
            .default_width(1000)
            .default_height(700)
            .build();
        window.set_child(Some(&chrome.root));

        self.wire_scrolling(&chrome);
        for button in [&chrome.open, &chrome.empty_open] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.show_open_dialog();
                }
            });
        }
        let weak = Rc::downgrade(self);
        chrome.tabs.connect_switch_page(move |notebook, _, index| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if shell.syncing_strip.get() {
                return;
            }
            let target = usize::try_from(index)
                .ok()
                .and_then(|position| shell.tabs.borrow().id_at(position));
            // The page changes after this handler; switch once it has.
            let keep_strip_focus = notebook.has_focus();
            let weak = Rc::downgrade(&shell);
            glib::idle_add_local_once(move || {
                if let (Some(shell), Some(id)) = (weak.upgrade(), target) {
                    shell.activate_tab(id, !keep_strip_focus);
                }
            });
        });
        self.wire_find_controls(&chrome);
        self.install_actions(&window);
        window.add_controller(self.shortcut_controller());
        window.add_controller(self.late_shortcut_controller());
        window.add_controller(self.drop_target());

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
        *self.grid.borrow_mut() = Some(grid);
        *self.chrome.borrow_mut() = Some(Rc::clone(&chrome));
        *self.window.borrow_mut() = Some(window.clone());
        self.wire_sort_controls(&chrome);
        self.install_settings(&window);
        self.show_active();
        window.present();
        self.focus_content();
        if self.mode == Mode::HandoverTest {
            println!("{{\"schema\":\"leanrows.gtk-handover\",\"version\":1,\"state\":\"ready\"}}");
        }
        match self.mode {
            Mode::TabsTest => self.wait_for(Waiting::TabsReport(String::from("ready"))),
            Mode::AccessibilityTest => self.wait_for(Waiting::AccessibilityReady),
            _ => {}
        }
    }

    /// The file and tab shortcuts, taken before the grid sees the keys, and
    /// left to the Find box's input method while it composes.
    fn shortcut_controller(self: &Rc<Self>) -> gtk4::ShortcutController {
        let controller = gtk4::ShortcutController::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        for accelerator in ACCELERATORS {
            let Some(trigger) = gtk4::ShortcutTrigger::parse_string(accelerator.trigger) else {
                continue;
            };
            let command = accelerator.command;
            let weak = Rc::downgrade(self);
            let action = gtk4::CallbackAction::new(move |_, _| match weak.upgrade() {
                Some(shell) if !shell.composing.get() && shell.takes_key(command) => {
                    shell.run_command(command);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            });
            controller.add_shortcut(gtk4::Shortcut::new(Some(trigger), Some(action)));
        }
        *self.shortcuts.borrow_mut() = Some(controller.clone());
        controller
    }

    /// Files dropped on the window open in tabs.
    fn drop_target(self: &Rc<Self>) -> gtk4::DropTarget {
        let target = gtk4::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let weak = Rc::downgrade(self);
        target.connect_drop(move |_, value, _, _| {
            let (Some(shell), Ok(list)) = (weak.upgrade(), value.get::<gdk::FileList>()) else {
                return false;
            };
            let paths: Vec<PathBuf> = list
                .files()
                .iter()
                .filter_map(gio::prelude::FileExt::path)
                .collect();
            shell.open_dropped(paths);
            true
        });
        target
    }

    /// Whether a shortcut takes its key now. The sheet keys are left to a
    /// text box that has the keyboard, the Find box or Go to row; there
    /// they do nothing, as the menu's Next and Previous sheet would not.
    fn takes_key(&self, command: Command) -> bool {
        if !matches!(command, Command::NextSheet | Command::PreviousSheet) {
            return true;
        }
        let window = self.window.borrow().clone();
        !window
            .and_then(|window| GtkWindowExt::focus(&window))
            .is_some_and(|focus| focus.is::<gtk4::Editable>())
    }

    fn run_command(self: &Rc<Self>, command: Command) {
        match command {
            Command::NextSheet | Command::PreviousSheet => {
                let switched = self.switch_sheet(command == Command::NextSheet);
                self.sheet_key_from_rows.set(switched);
            }
            Command::Open => self.show_open_dialog(),
            Command::CloseTab => {
                let id = self.tabs.borrow().active_id();
                self.close_tab(id);
            }
            Command::NextTab | Command::PreviousTab => {
                let target = self.tabs.borrow().neighbour(command == Command::NextTab);
                if let Some(id) = target {
                    self.activate_tab(id, true);
                }
            }
            Command::Tab(number) => {
                let target = self.tabs.borrow().by_number(number);
                if let Some(id) = target {
                    self.activate_tab(id, true);
                }
            }
            Command::Find
            | Command::FindNext
            | Command::FindPrevious
            | Command::GoTo
            | Command::Reload
            | Command::Copy
            | Command::ZoomIn
            | Command::ZoomOut
            | Command::ZoomReset => self.run_find_command(command),
            Command::ChangeTheme | Command::Settings => self.run_settings_command(command),
        }
    }

    /// The Open dialog: `GtkFileDialog`, which uses the desktop's file
    /// chooser portal when there is one and GTK's own dialog otherwise.
    fn show_open_dialog(self: &Rc<Self>) {
        if self.dialog.borrow().is_some() {
            return;
        }
        let Some(window) = self.window.borrow().clone() else {
            return;
        };
        let dialog = open_dialog();
        let cancel = gio::Cancellable::new();
        *self.dialog.borrow_mut() = Some(cancel.clone());
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(&window), Some(&cancel), move |result| {
            if let Some(shell) = weak.upgrade() {
                shell.finish_open_dialog(result);
            }
        });
    }

    /// The Open dialog's result: at most [`MAX_OPEN_TABS`] files open at
    /// once, and more are refused as a whole.
    fn finish_open_dialog(self: &Rc<Self>, result: Result<gio::ListModel, glib::Error>) {
        self.dialog.borrow_mut().take();
        match result {
            Ok(files) => {
                let paths: Vec<PathBuf> = (0..files.n_items())
                    .filter_map(|index| files.item(index).and_downcast::<gio::File>())
                    .filter_map(|file| file.path())
                    .collect();
                if paths.len() > MAX_OPEN_TABS {
                    self.set_status(strings().open_dialog_too_many);
                } else {
                    self.open_paths(paths);
                }
            }
            Err(error)
                if error.matches(gtk4::DialogError::Dismissed)
                    || error.matches(gtk4::DialogError::Cancelled) =>
            {
                self.focus_content();
            }
            Err(error) => {
                self.set_status(&failed(
                    strings().status_open_one_failed,
                    &error.to_string(),
                ));
            }
        }
        if self.mode == Mode::TabsTest {
            self.print_tabs_report("dialog-closed");
        }
    }

    fn set_status(&self, message: &str) {
        if let Some(chrome) = self.chrome() {
            chrome.set_status(message);
        }
    }

    /// Opens dropped files: at most [`MAX_OPEN_TABS`] at once, and only the
    /// kinds `LeanRows` reads.
    fn open_dropped(self: &Rc<Self>, paths: Vec<PathBuf>) {
        if paths.len() > MAX_OPEN_TABS {
            let error = fill(english().drop_too_many, &[("count", &MAX_OPEN_TABS)]);
            self.set_status(&failed(strings().status_drop_failed, &error));
            return;
        }
        let dropped = paths.len();
        let supported: Vec<PathBuf> = paths
            .into_iter()
            .filter(|path| is_supported_document_path(path))
            .collect();
        let skipped = dropped - supported.len();
        self.open_paths(supported);
        if skipped > 0 {
            self.set_status(&fill(strings().status_drop_skipped, &[("count", &skipped)]));
        }
    }

    /// Opens each file in a tab, as the Windows shell does: a file already
    /// open is shown, the first file uses a blank tab, and the rest go
    /// after the active tab. Failures are counted in the status strip.
    fn open_paths(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let mut failures = 0_usize;
        let mut first_error = None;
        for path in paths {
            if let Err(error) = self.open_path(&path) {
                failures += 1;
                first_error.get_or_insert(error);
            }
        }
        if let Some(error) = first_error {
            let message = if failures == 1 {
                failed(strings().status_open_one_failed, &error)
            } else {
                fill(
                    strings().status_open_many_failed,
                    &[("count", &failures), ("error", &translate_message(&error))],
                )
            };
            if matches!(self.mode, Mode::Window | Mode::TabsTest) {
                self.set_status(&message);
            } else {
                self.fail(&message);
            }
        }
        self.focus_content();
    }

    fn open_path(self: &Rc<Self>, path: &Path) -> Result<(), String> {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let plan = {
            let tabs = self.tabs.borrow();
            let showing = tabs.find(|tab| tab.key.as_ref() == Some(&key));
            tabs.plan_open(showing, tabs.active().is_blank())
        };
        match plan {
            OpenPlan::Showing => Ok(()),
            OpenPlan::Switch(id) => {
                self.activate_tab(id, false);
                Ok(())
            }
            OpenPlan::Full => Err(fill(
                english().status_tabs_limit,
                &[("count", &MAX_OPEN_TABS)],
            )),
            OpenPlan::UseActive => {
                let document = start_document(path, key, self.places_file.as_deref())?;
                *self.tabs.borrow_mut().active_mut() = document;
                self.show_active();
                Ok(())
            }
            OpenPlan::NewAfterActive => {
                let document = start_document(path, key, self.places_file.as_deref())?;
                self.stash_view();
                let added = self.tabs.borrow_mut().insert_after_active(document);
                if added.is_none() {
                    return Err(fill(
                        english().status_tabs_limit,
                        &[("count", &MAX_OPEN_TABS)],
                    ));
                }
                self.show_active();
                Ok(())
            }
        }
    }

    /// Keeps the grid's scroll position, active cell and column widths in
    /// the active tab.
    fn stash_view(&self) {
        let (Some(grid), Some(chrome)) = (self.grid(), self.chrome()) else {
            return;
        };
        let (row, col) = grid.active_cell();
        let view = TabView {
            vertical: chrome.scrolled.vadjustment().value(),
            horizontal: chrome.scrolled.hadjustment().value(),
            row,
            col,
        };
        let widths = grid.widths();
        let mut tabs = self.tabs.borrow_mut();
        let tab = tabs.active_mut();
        tab.view = view;
        tab.widths = widths;
    }

    /// Shows the active tab: its rows, its place, its chrome and the strip.
    fn show_active(&self) {
        let (Some(grid), Some(chrome), Some(window)) =
            (self.grid(), self.chrome(), self.window.borrow().clone())
        else {
            return;
        };
        let (shape, widths, cache, view, tab_chrome, title) = {
            let tabs = self.tabs.borrow();
            let tab = tabs.active();
            let cache = tab
                .latest
                .as_ref()
                .map(|event| Arc::clone(&event.cache))
                .unwrap_or_default();
            let title = tab.path.as_deref().map_or_else(
                || String::from("LeanRows"),
                |path| {
                    let name = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    format!("{name} - LeanRows")
                },
            );
            (
                tab.shape(),
                tab.widths.clone(),
                cache,
                tab.view,
                tab.chrome.clone(),
                title,
            )
        };
        self.placing.set(true);
        grid.set_widths(shape.0, shape.1, widths);
        grid.set_cache(cache);
        grid.select_cell(view.row, view.col, false);
        chrome.scrolled.vadjustment().set_value(view.vertical);
        chrome.scrolled.hadjustment().set_value(view.horizontal);
        self.placing.set(false);
        let resumed = self
            .tabs
            .borrow()
            .active()
            .latest
            .as_ref()
            .and_then(|event| event.resumed);
        self.show_resumed(&grid, resumed);
        chrome.show(&tab_chrome);
        window.set_title(Some(&title));
        self.painted_since_change.set(false);
        self.sync_tab_strip();
        self.ensure_viewport();
    }

    /// Switches to a tab. `focus_grid` gives the grid (or the empty state's
    /// Open button) the keyboard focus, as a click or a shortcut does; arrow
    /// keys in the strip keep it there.
    fn activate_tab(self: &Rc<Self>, id: TabId, focus_grid: bool) {
        if id != self.tabs.borrow().active_id() {
            self.stash_view();
            if !self.tabs.borrow_mut().activate(id) {
                return;
            }
            self.show_active();
        }
        if focus_grid {
            self.focus_content();
        }
    }

    /// Closes a tab after the current event, so a close button is not
    /// removed while its own click runs.
    fn close_tab(self: &Rc<Self>, id: TabId) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(shell) = weak.upgrade() {
                shell.close_tab_now(id);
            }
        });
    }

    fn close_tab_now(self: &Rc<Self>, id: TabId) {
        let closed = self
            .tabs
            .borrow_mut()
            .close(id, TabDoc::is_blank, TabDoc::default);
        match closed {
            Closed::NotOpen => return,
            Closed::Background(document) => {
                // Dropping the tab stops its worker and closes its file.
                drop(document);
                self.sync_tab_strip();
            }
            Closed::Neighbour(document) | Closed::Fresh(document) => {
                drop(document);
                self.show_active();
            }
        }
        self.focus_content();
        if self.mode == Mode::TabsTest {
            self.print_tabs_report("closed");
        }
    }

    /// Gives the keyboard focus to the grid, or to the empty state's Open
    /// button when no rows show.
    /// The rows replace the empty state: the grid takes the focus the empty
    /// state's button held, or the focus it had when a sheet key opened
    /// this sheet.
    fn focus_rows_shown_again(&self, chrome: &Chrome) {
        let focus = self.window.borrow().as_ref().and_then(GtkWindowExt::focus);
        let from_sheet_key = self.sheet_key_from_rows.replace(false);
        if focus.is_none()
            || focus.as_ref() == Some(chrome.empty_open.upcast_ref())
            || from_sheet_key
        {
            self.focus_content();
        }
    }

    fn focus_content(&self) {
        let (Some(grid), Some(chrome)) = (self.grid(), self.chrome()) else {
            return;
        };
        if chrome.scrolled.is_visible() {
            grid.grab_focus();
        } else if chrome.empty_open.is_visible() {
            chrome.empty_open.grab_focus();
        }
    }

    /// Brings the strip in line with the tabs. The pages are made again
    /// only when a label or the count changes.
    fn sync_tab_strip(&self) {
        let Some(chrome) = self.chrome() else {
            return;
        };
        let (entries, selected) = {
            let tabs = self.tabs.borrow();
            let labels = tabs.labels(|tab| tab.path.as_deref());
            let entries: Vec<(TabId, String)> = tabs.iter().map(|tab| tab.id).zip(labels).collect();
            (entries, tabs.active_position())
        };
        self.syncing_strip.set(true);
        if entries == *self.strip.borrow() {
            chrome.tabs.set_current_page(u32::try_from(selected).ok());
        } else {
            let weak = SHELL.with(|slot| slot.borrow().as_ref().map(Rc::downgrade));
            let close: Rc<dyn Fn(TabId)> = Rc::new(move |id| {
                if let Some(shell) = weak.as_ref().and_then(std::rc::Weak::upgrade) {
                    shell.close_tab(id);
                }
            });
            chrome.set_tabs(&entries, selected, &close);
            *self.strip.borrow_mut() = entries;
        }
        self.syncing_strip.set(false);
    }

    fn drain_worker_events(self: &Rc<Self>) {
        let mut events = Vec::new();
        for tab in self.tabs.borrow().iter() {
            if let Some(worker) = tab.state.worker.as_ref() {
                while let Some(event) = worker.poll() {
                    events.push((tab.id, event));
                }
            }
        }
        for (id, event) in events {
            self.apply_event(id, event);
        }
    }

    fn apply_event(self: &Rc<Self>, id: TabId, event: WorkerEvent) {
        let rules = event_chrome(&event);
        let mut reveal = None;
        let active = id == self.tabs.borrow().active_id();
        let failure = match &event.result {
            WorkerResult::Failed { message } => Some(message.clone()),
            WorkerResult::Ready { .. } => None,
        };
        let was_hidden;
        let changed_order;
        let view;
        {
            let mut tabs = self.tabs.borrow_mut();
            let Some(tab) = tabs.get_mut(id) else {
                return;
            };
            if tab.serial != event.serial {
                return;
            }
            was_hidden = tab.chrome.empty.is_some();
            // A new order shows from its first row, as on Windows.
            changed_order = order_changed(tab.sort.as_ref(), event.sort.as_ref());
            tab.sort.clone_from(&event.sort);
            if active {
                reveal = tab.find.take_event(&event);
            } else if changed_order {
                tab.find.revealed = None;
                tab.view.row = 0;
                tab.view.vertical = 0.0;
            }
            view = ColumnView::new(
                event.columns,
                tab.hidden,
                tab.sort.as_ref().and_then(|sort| sort.committed),
            );
            tab.chrome.status = worker_status(&event, tab.find.active.as_ref(), tab.hidden);
            tab.chrome.file_meta = file_meta_text(rules.source_bytes);
            tab.chrome.empty = if rules.grid_visible {
                None
            } else {
                rules.empty_state
            };
            tab.chrome.progress_visible = rules.progress_visible;
            tab.chrome.progress_percent = rules.progress_percent;
            if failure.is_none() {
                tab.cached = CachedRange {
                    first: event.cache_first_row,
                    count: u64::from(event.cached_rows),
                };
                tab.pending = pending_after_answer(tab.pending, event.cache_first_row);
            }
        }
        if let Some(message) = failure {
            self.show_failure(active, &message);
            return;
        }
        if !active {
            if let Some(tab) = self.tabs.borrow_mut().get_mut(id) {
                tab.keep(event);
            }
            return;
        }
        self.show_event_rows(&event, view, changed_order);
        if let Some(reveal) = reveal {
            self.reveal_match(reveal);
        }
        if let Some(chrome) = self.chrome() {
            let tab_chrome = self.tabs.borrow().active().chrome.clone();
            chrome.show(&tab_chrome);
            if was_hidden && tab_chrome.empty.is_none() {
                self.focus_rows_shown_again(&chrome);
            }
        }
        self.painted_since_change.set(false);
        if self.mode == Mode::Measure {
            self.note_row_jump_cache(&event);
        }
        let complete = event.progress.complete;
        let unusable_and_done = complete && !event_is_usable(&event);
        self.tabs.borrow_mut().active_mut().keep(event);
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

    /// Gives the grid the active tab's rows from `event`, shown in `view`.
    /// A new order shows from its first row; the answer to Go to row under
    /// a sort moves to where that row is now.
    fn show_event_rows(&self, event: &WorkerEvent, view: ColumnView, changed_order: bool) {
        let Some(grid) = self.grid() else {
            return;
        };
        let follows_end = !changed_order
            && grid.visible_rows().is_some_and(|(first, last)| {
                let shown = ShownRows {
                    read_to_end: self.tabs.borrow().active().read_to_end == Some(event.serial),
                    first,
                    last,
                    rows: grid.shape().0,
                };
                shown.follows_to(event.progress.available_rows)
            });
        self.placing.set(true);
        grid.set_shape(event.progress.available_rows, view);
        grid.set_cache(Arc::clone(&event.cache));
        let (_, col) = grid.active_cell();
        if changed_order {
            grid.select_cell(0, col, false);
            if let Some(chrome) = self.chrome() {
                chrome.scrolled.vadjustment().set_value(0.0);
            }
        }
        if follows_end {
            grid.scroll_to_last_row();
        }
        self.placing.set(false);
        self.show_resumed(&grid, event.resumed);
        if let Some(rank) = event.reveal_rank {
            grid.select_cell(rank, col, true);
        }
    }

    /// Shows a tab's failure; a test mode other than the tabs test fails.
    fn show_failure(&self, active: bool, message: &str) {
        if active {
            if let Some(chrome) = self.chrome() {
                let tab_chrome = self.tabs.borrow().active().chrome.clone();
                chrome.show(&tab_chrome);
            }
            self.painted_since_change.set(false);
            self.focus_content();
        }
        if !matches!(self.mode, Mode::Window | Mode::TabsTest) {
            self.fail(&format!("the file could not be opened: {message}"));
        }
    }

    /// Notes when the worker's rows for the measured row jump arrived.
    fn note_row_jump_cache(&self, event: &WorkerEvent) {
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

    /// Asks the active tab's worker for rows when a visible row is not
    /// cached and the same request is not already pending.
    fn ensure_viewport(&self) {
        let Some(grid) = self.grid() else {
            return;
        };
        let Some((first, last)) = grid.visible_rows() else {
            return;
        };
        let (total_rows, _) = grid.shape();
        let mut tabs = self.tabs.borrow_mut();
        let document = tabs.active_mut();
        let Some(start) =
            viewport_request(first, last, document.cached, document.pending, total_rows)
        else {
            return;
        };
        let sent = document
            .worker
            .as_ref()
            .is_some_and(|worker| worker.request_viewport(document.serial, start));
        if sent {
            document.pending = Some(start);
        }
    }

    fn after_paint(self: &Rc<Self>) {
        self.ensure_viewport();
        self.painted_since_change.set(true);
        // The update check may start once the window's first frame is
        // drawn.
        self.update_page_shown();
        let Some(grid) = self.grid() else {
            return;
        };
        let frame = grid.last_frame();
        match self.mode {
            Mode::Window => {}
            Mode::DocumentSmoke => self.finish_smoke_when_drawn(&grid, frame),
            Mode::Measure => self.measure_step(&grid, frame),
            Mode::HandoverTest => self.finish_handover_when_drawn(frame),
            Mode::AccessibilityTest | Mode::TabsTest => {
                self.record_drawn_top(frame);
                self.reply_when_settled(&grid, frame);
            }
        }
    }

    /// Runs one test-mode command from standard input.
    fn run_test_command(self: &Rc<Self>, command: &str) {
        let (verb, argument) = command.split_once(' ').unwrap_or((command, ""));
        if self.mode == Mode::AccessibilityTest {
            if self.probe.borrow().stage == Stage::Done {
                return;
            }
            match verb {
                "open" => {
                    self.open_paths(vec![PathBuf::from(argument)]);
                    self.wait_for(Waiting::AccessibilityReady);
                }
                "key" => {
                    self.press(argument);
                    self.wait_for(Waiting::AccessibilityReady);
                }
                _ => self.finish_accessibility_test(),
            }
            return;
        }
        if self.run_part_test_command(verb, argument) {
            return;
        }
        match verb {
            "" => self.app.quit(),
            "open" => {
                self.open_paths(vec![PathBuf::from(argument)]);
                self.print_tabs_report(verb);
            }
            "drop" => {
                // Through the window's own drop target, as a drop from a
                // file manager arrives.
                let files: Vec<gio::File> = argument.split('\t').map(gio::File::for_path).collect();
                let target = self
                    .window
                    .borrow()
                    .as_ref()
                    .and_then(|window| controller::<gtk4::DropTarget>(window.upcast_ref()));
                match target {
                    Some(target) => {
                        let value = glib::BoxedValue(gdk::FileList::from_array(&files).to_value());
                        let _: bool = target.emit_by_name("drop", &[&value, &0.0_f64, &0.0_f64]);
                        self.print_tabs_report(verb);
                    }
                    None => self.fail("the window takes no dropped files"),
                }
            }
            "middle-click" => {
                // Through the tab's own middle-button gesture.
                let gesture = argument.parse::<u32>().ok().and_then(|position| {
                    let chrome = self.chrome()?;
                    let page = chrome.tabs.nth_page(Some(position))?;
                    let tab = chrome.tabs.tab_label(&page)?;
                    controller::<gtk4::GestureClick>(&tab).filter(|gesture| gesture.button() == 2)
                });
                match gesture {
                    // The close runs on the main loop and prints `closed`.
                    Some(gesture) => {
                        gesture.emit_by_name::<()>("released", &[&1_i32, &4.0_f64, &4.0_f64]);
                    }
                    None => self.fail(&format!("tab {argument} has no middle-click close")),
                }
            }
            "dialog-accept" => self.accept_dialog(Path::new(argument)),
            "dialog-result" => self.finish_open_dialog(Ok(file_list(argument))),
            "dialog-filters" => self.print_dialog_filters(),
            "key" => {
                if self.press(argument) {
                    self.print_tabs_report(verb);
                } else {
                    self.fail(&format!("no shortcut is bound to {argument}"));
                }
            }
            "close-button" => {
                let parts = argument.parse::<usize>().ok().and_then(|position| {
                    self.chrome().and_then(|chrome| chrome.tab_parts(position))
                });
                match parts {
                    // The close runs on the main loop and prints `closed`.
                    Some((_, button)) => button.emit_clicked(),
                    None => self.fail(&format!("there is no tab {argument}")),
                }
            }
            "click-open" | "click-empty-open" => {
                let Some(chrome) = self.chrome() else {
                    return;
                };
                if verb == "click-open" {
                    chrome.open.emit_clicked();
                } else {
                    chrome.empty_open.emit_clicked();
                }
                self.print_tabs_report(verb);
            }
            "dialog-cancel" => self.cancel_dialog(),
            "select" => {
                let (Some(grid), Ok(row)) = (self.grid(), argument.parse::<u64>()) else {
                    self.fail(&format!("cannot select row {argument}"));
                    return;
                };
                grid.select_cell(row, 1, true);
                self.wait_for(Waiting::TabsReport(String::from("select")));
            }
            "wait" => self.wait_for(Waiting::TabsReport(String::from("wait"))),
            _ => self.print_tabs_report(verb),
        }
    }

    /// Runs a test command of the Find, sort, settings or update files.
    /// Returns `false` for a verb none of them knows.
    fn run_part_test_command(self: &Rc<Self>, verb: &str, argument: &str) -> bool {
        self.run_find_test_command(verb, argument)
            || self.run_sort_test_command(verb, argument)
            || self.run_settings_test_command(verb, argument)
            || self.run_places_test_command(verb, argument)
            || self.run_update_test_command(verb, argument)
    }

    /// Runs the shortcut bound to `trigger` as a key press would. Returns
    /// whether one is bound.
    fn press(&self, trigger: &str) -> bool {
        let controllers: Vec<gtk4::ShortcutController> = [&self.shortcuts, &self.late_shortcuts]
            .into_iter()
            .filter_map(|slot| slot.borrow().clone())
            .collect();
        let Some(window) = self.window.borrow().clone() else {
            return false;
        };
        let Some(wanted) = gtk4::ShortcutTrigger::parse_string(trigger) else {
            return false;
        };
        let found = controllers
            .iter()
            .flat_map(|controller| {
                (0..controller.n_items())
                    .filter_map(|index| controller.item(index).and_downcast::<gtk4::Shortcut>())
            })
            .find(|shortcut| shortcut.trigger().is_some_and(|bound| bound.equal(&wanted)));
        match found.and_then(|shortcut| shortcut.action()) {
            Some(action) => {
                let _ = action.activate(
                    gtk4::ShortcutActionFlags::empty(),
                    window.upcast_ref::<gtk4::Widget>(),
                    None,
                );
                true
            }
            None => false,
        }
    }

    /// Replies once the active tab has settled and a frame was drawn after
    /// its last change.
    fn wait_for(&self, waiting: Waiting) {
        *self.waiting.borrow_mut() = Some(waiting);
        self.painted_since_change.set(false);
        if let Some(window) = self.window.borrow().as_ref() {
            window.queue_draw();
        }
        if let Some(grid) = self.grid() {
            grid.queue_draw();
        }
    }

    fn reply_when_settled(self: &Rc<Self>, grid: &GridView, frame: FrameRecord) {
        let Some(waiting) = self.waiting.borrow().clone() else {
            return;
        };
        let (settled, shows_rows) = {
            let tabs = self.tabs.borrow();
            let tab = tabs.active();
            (tab.settled(), tab.chrome.empty.is_none())
        };
        if !settled || !self.painted_since_change.get() {
            return;
        }
        match waiting {
            Waiting::AccessibilityReady => {
                if !shows_rows || !frame.shows_first_rows() {
                    return;
                }
                self.waiting.borrow_mut().take();
                self.probe.borrow_mut().stage = Stage::ScanComplete;
                let (rows, cols) = grid.shape();
                let (live_rows, live_cells) = live_objects();
                println!(
                    "{{\"schema\":\"leanrows.gtk-accessibility\",\"version\":1,\"state\":\"ready\",\"pid\":{},\"rows\":{rows},\"columns\":{cols},\"live_row_objects\":{live_rows},\"live_cell_objects\":{live_cells}}}",
                    std::process::id()
                );
                let _ = std::io::Write::flush(&mut std::io::stdout());
            }
            Waiting::TabsReport(reply) => {
                self.waiting.borrow_mut().take();
                self.print_tabs_report(&reply);
            }
            Waiting::FindReport(reply) => {
                self.waiting.borrow_mut().take();
                self.print_find_report(&reply);
            }
            Waiting::SettingsReport(reply) => {
                self.waiting.borrow_mut().take();
                self.print_settings_report(&reply);
            }
            Waiting::PlacesReport(reply) => {
                self.waiting.borrow_mut().take();
                self.print_places_report(&reply);
            }
        }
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

    /// Test only: cancels the Open dialog; its callback prints
    /// `dialog-closed`.
    fn cancel_dialog(&self) {
        let cancel = self.dialog.borrow().clone();
        match cancel {
            Some(cancel) => cancel.cancel(),
            None => self.fail("no Open dialog is open"),
        }
    }

    /// Test only: the filters of GTK's in-process Open dialog, the one
    /// chosen, and which sample file names each takes.
    #[allow(deprecated)]
    fn print_dialog_filters(&self) {
        let Some(main) = self.window.borrow().clone() else {
            return;
        };
        let Some(dialog) = chooser_dialog(main.upcast_ref()) else {
            self.fail("no in-process Open dialog is open");
            return;
        };
        let samples: Vec<String> = SUPPORTED_EXTENSIONS
            .iter()
            .map(|extension| format!("sample.{extension}"))
            .chain(["photo.png", "README"].map(String::from))
            .collect();
        let filters = dialog.filters();
        let all: Vec<gtk4::FileFilter> = (0..filters.n_items())
            .filter_map(|index| filters.item(index).and_downcast::<gtk4::FileFilter>())
            .collect();
        let name = |filter: &gtk4::FileFilter| filter.name().map(String::from).unwrap_or_default();
        let accepts = |filter: Option<&gtk4::FileFilter>| -> Vec<String> {
            let Some(filter) = filter else {
                return Vec::new();
            };
            samples
                .iter()
                .filter(|sample| {
                    let info = gio::FileInfo::new();
                    info.set_display_name(sample);
                    filter.match_(&info)
                })
                .cloned()
                .collect()
        };
        let names: Vec<String> = all.iter().map(name).collect();
        let current = dialog
            .filter()
            .map(|filter| name(&filter))
            .unwrap_or_default();
        // The filter the dialog asks for, which a portal's chooser is
        // given; GTK's own chooser takes the first filter without one.
        let default = open_dialog()
            .default_filter()
            .map(|filter| name(&filter))
            .unwrap_or_default();
        println!(
            "{{\"schema\":\"leanrows.gtk-tabs\",\"version\":1,\"reply\":\"dialog-filters\",\"filters\":{},\"current\":\"{}\",\"default\":\"{}\",\"data_accepts\":{},\"all_accepts\":{}}}",
            json_strings(&names),
            escape_json(&current),
            escape_json(&default),
            json_strings(&accepts(all.first())),
            json_strings(&accepts(all.get(1))),
        );
    }

    /// Test only: picks `path` in GTK's in-process Open dialog and presses
    /// Open; the dialog's own callback opens it and prints `dialog-closed`.
    #[allow(deprecated)]
    fn accept_dialog(self: &Rc<Self>, path: &Path) {
        let Some(main) = self.window.borrow().clone() else {
            return;
        };
        let Some(dialog) = chooser_dialog(main.upcast_ref()) else {
            self.fail("no in-process Open dialog is open");
            return;
        };
        if let Err(error) = dialog.set_file(&gio::File::for_path(path)) {
            self.fail(&format!(
                "the dialog cannot pick {}: {error}",
                path.display()
            ));
            return;
        }
        let weak = Rc::downgrade(self);
        let started = Instant::now();
        let mut picked_ticks = 0_u32;
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let Some(shell) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if dialog.files().n_items() > 0 {
                // A few frames for the file list to draw its rows, whose
                // icons the report then checks.
                picked_ticks += 1;
                if picked_ticks < 6 {
                    return glib::ControlFlow::Continue;
                }
                shell.print_tabs_report("dialog-picked");
                dialog.response(gtk4::ResponseType::Accept);
                return glib::ControlFlow::Break;
            }
            if started.elapsed() > Duration::from_secs(10) {
                shell.fail("the Open dialog never picked the file");
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    /// The tabs test's line: the tabs, the strip, the chrome's words and
    /// visibility, the grid, where the focus is, and the PSS after a trim.
    #[allow(clippy::too_many_lines)]
    fn print_tabs_report(&self, reply: &str) {
        let (Some(grid), Some(chrome), Some(window)) =
            (self.grid(), self.chrome(), self.window.borrow().clone())
        else {
            return;
        };
        let Some(reading) = self.read_around_trim() else {
            return;
        };
        let (labels, active, workers, complete) = {
            let tabs = self.tabs.borrow();
            let labels = tabs.labels(|tab| tab.path.as_deref());
            let workers = tabs.iter().filter(|tab| tab.state.worker.is_some()).count();
            let complete = tabs
                .active()
                .latest
                .as_ref()
                .is_some_and(|event| event.progress.complete);
            (labels, tabs.active_position(), workers, complete)
        };
        let strip_labels: Vec<String> = (0..usize::try_from(chrome.tabs.n_pages()).unwrap_or(0))
            .filter_map(|position| chrome.tab_parts(position).map(|(text, _)| text))
            .collect();
        let focus_name = self.focus_name();
        let (rows, cols) = grid.shape();
        let (active_row, active_col) = grid.active_cell();
        let toplevels = gtk4::Window::toplevels().n_items();
        let (dialog_icons, missing_icons) = dialog_icons(window.upcast_ref());
        let quoted = json_strings;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let percent = (chrome.progress.fraction() * 100.0).round() as u64;
        println!(
            "{{\"schema\":\"leanrows.gtk-tabs\",\"version\":1,\"reply\":\"{}\",\"labels\":{},\"strip_labels\":{},\"active\":{active},\"strip_current\":{},\"strip_visible\":{},\"strip_pages\":{},\"workers\":{workers},\"title\":\"{}\",\"file_name\":\"{}\",\"file_meta\":\"{}\",\"status\":\"{}\",\"toolbar_visible\":{},\"open_label\":\"{}\",\"open_visible\":{},\"status_visible\":{},\"empty_visible\":{},\"eyebrow\":\"{}\",\"empty_title\":\"{}\",\"empty_body\":\"{}\",\"empty_open_visible\":{},\"empty_open_label\":\"{}\",\"grid_visible\":{},\"progress_visible\":{},\"progress_percent\":{percent},\"scan_complete\":{complete},\"rows\":{rows},\"columns\":{cols},\"active_row\":{active_row},\"active_column\":{active_col},\"vertical\":{},\"focus\":\"{focus_name}\",\"dialog_open\":{},\"toplevels\":{toplevels},\"dialog_icons\":{},\"missing_icons\":{},\"pss_after_trim_bytes\":{},\"svg_loader\":{}}}",
            escape_json(reply),
            quoted(&labels),
            quoted(&strip_labels),
            chrome.tabs.current_page().map_or(-1, i64::from),
            chrome.tabs.is_visible(),
            chrome.tabs.n_pages(),
            escape_json(
                &window
                    .title()
                    .map(|title| title.to_string())
                    .unwrap_or_default()
            ),
            escape_json(&chrome.file_name.text()),
            escape_json(&chrome.file_meta.text()),
            escape_json(&chrome.status.text()),
            chrome.toolbar.is_visible(),
            escape_json(
                &chrome
                    .open
                    .label()
                    .map(|label| label.to_string())
                    .unwrap_or_default()
            ),
            chrome.open.is_visible(),
            chrome.status.is_visible(),
            chrome.empty.is_visible(),
            escape_json(&chrome.empty_eyebrow.text()),
            escape_json(&chrome.empty_title.text()),
            escape_json(&chrome.empty_body.text()),
            chrome.empty_open.is_visible(),
            escape_json(
                &chrome
                    .empty_open
                    .label()
                    .map(|label| label.to_string())
                    .unwrap_or_default()
            ),
            chrome.scrolled.is_visible(),
            chrome.progress.is_visible(),
            chrome.scrolled.vadjustment().value(),
            self.dialog.borrow().is_some(),
            quoted(&dialog_icons),
            quoted(&missing_icons),
            reading.after,
            reading.svg_loader,
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    fn finish_smoke_when_drawn(&self, grid: &GridView, frame: FrameRecord) {
        if self.probe.borrow().stage == Stage::Done {
            return;
        }
        let tabs = self.tabs.borrow();
        let Some(event) = tabs.active().latest.as_ref() else {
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
        drop(tabs);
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
            && grid.height() > 0
            && self.chrome_checks();
        // The grid must already hold the keyboard focus the window gave it;
        // the check does not take the focus itself.
        let keyboard_focus = window
            .as_ref()
            .and_then(GtkWindowExt::focus)
            .is_some_and(|focus| focus == *grid.upcast_ref::<gtk4::Widget>());
        grid.select_cell(0, 1, false);
        let accessibility = self
            .tabs
            .borrow()
            .active()
            .latest
            .as_ref()
            .is_some_and(|event| {
                grid.accessible_label() == active_cell_name(&event.cache, 0, 1, &grid.columns())
            })
            && grid.accessible_label().ends_with(first_cell);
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

    /// The Windows smoke's chrome checks for one open file: the toolbar,
    /// the Open button and the status strip show with their words; the
    /// empty state and the tab strip do not; the progress rule shows only
    /// while the scan runs.
    fn chrome_checks(&self) -> bool {
        let Some(chrome) = self.chrome() else {
            return false;
        };
        let tabs = self.tabs.borrow();
        let Some(event) = tabs.active().latest.as_ref() else {
            return false;
        };
        let text = strings();
        let mapped = [
            chrome.toolbar.upcast_ref::<gtk4::Widget>(),
            chrome.open.upcast_ref(),
            chrome.status.upcast_ref(),
            chrome.scrolled.upcast_ref(),
        ]
        .iter()
        .all(|widget| widget.is_mapped());
        let hidden = !chrome.empty.is_visible() && !chrome.tabs.is_visible();
        let words = chrome.open.label().as_deref() == Some(text.open_button)
            && chrome.empty_open.label().as_deref() == Some(text.empty_open_button)
            && chrome.status.text() == worker_status(event, None, HiddenColumns::NONE);
        let progress = chrome.progress.is_visible() != event.progress.complete;
        let checks = [mapped, hidden, words, progress];
        if checks.iter().any(|passed| !passed) {
            eprintln!("document smoke chrome checks (mapped, hidden, words, progress): {checks:?}");
        }
        checks.iter().all(|passed| *passed)
    }

    fn finish_handover_when_drawn(&self, frame: FrameRecord) {
        if self.probe.borrow().stage == Stage::Done || !frame.shows_first_rows() {
            return;
        }
        let tabs = self.tabs.borrow();
        let document = tabs.active();
        let Some(first_cell) = document
            .latest
            .as_ref()
            .and_then(|event| event.cache.cell_utf8(0, 1).map(str::to_owned))
        else {
            return;
        };
        let path = document
            .path
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        drop(tabs);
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
                    .tabs
                    .borrow()
                    .active()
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
                let sysv = match crate::memory::current_sysv_shm_pss_bytes() {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        self.fail(&error);
                        return;
                    }
                };
                let mut probe = self.probe.borrow_mut();
                probe.svg_loader.after_jumps = reading.svg_loader;
                probe.pss_before_scroll_back_trim = reading.before;
                probe.pss_after_scroll_back = reading.after;
                probe.sysv_shm_after_jumps = sysv;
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
            "{{\"schema\":\"leanrows.gtk-measure\",\"version\":1,\"renderer\":\"{}\",\"renderer_mode\":\"{}\",\"renderer_env_applied\":{},\"x11_full_redraw\":{},\"sysv_shm_pss_after_jumps_bytes\":{},\"rows\":{rows},\"columns\":{cols},\"first_rows_us\":{},\"scan_complete_us\":{},\"scan_complete_at_first_rows\":{},\"pss_first_paint_bytes\":{},\"pss_after_trim_bytes\":{},\"row_jump_us\":{},\"row_jump_frames\":{},\"row_jump_moved\":{},\"column_jump_us\":{},\"column_jump_frames\":{},\"column_jump_moved\":{},\"pss_before_scroll_back_trim_bytes\":{},\"pss_after_scroll_back_bytes\":{},\"row_jump_cache_us\":{},\"row_jump_paint_us\":{},\"column_jump_paint_us\":{},\"display_backend\":\"{backend}\",\"client_decorated\":{client_decorated},\"svg_loader_after_first_paint\":{},\"svg_loader_after_jumps\":{},\"title_bar_icons\":\"{}\"}}",
            escape_json(&probe.renderer_name),
            self.renderer.mode.as_str(),
            self.renderer.applied,
            self.renderer.x11_full_redraw,
            probe.sysv_shm_after_jumps,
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

/// The icon names the windows other than `main` show (the Open dialog when
/// GTK draws it itself), and those the icon theme has no file for.
/// The first controller of type `T` on `widget`.
fn controller<T: IsA<gtk4::EventController> + IsA<glib::Object>>(
    widget: &gtk4::Widget,
) -> Option<T> {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items()).find_map(|index| controllers.item(index).and_downcast::<T>())
}

/// The Open dialog with its two filters, data files first and chosen.
fn open_dialog() -> gtk4::FileDialog {
    let text = strings();
    let data = gtk4::FileFilter::new();
    data.set_name(Some(text.open_dialog_data_files));
    for extension in SUPPORTED_EXTENSIONS {
        data.add_suffix(extension);
    }
    let all = gtk4::FileFilter::new();
    all.set_name(Some(text.open_dialog_all_files));
    all.add_pattern("*");
    let filters = gio::ListStore::new::<gtk4::FileFilter>();
    filters.append(&data);
    filters.append(&all);
    gtk4::FileDialog::builder()
        .title(text.open_dialog_title)
        .modal(true)
        .filters(&filters)
        .default_filter(&data)
        .build()
}

/// Test only: the files of a tab-separated path list, as the Open dialog
/// returns them; GTK's own chooser picks only one file in the test.
fn file_list(paths: &str) -> gio::ListModel {
    let files = gio::ListStore::new::<gio::File>();
    for path in paths.split('\t') {
        files.append(&gio::File::for_path(path));
    }
    files.upcast()
}

/// A JSON array of strings.
fn json_strings(items: &[String]) -> String {
    let inner: Vec<String> = items
        .iter()
        .map(|item| format!("\"{}\"", escape_json(item)))
        .collect();
    format!("[{}]", inner.join(","))
}

/// The Open dialog GTK shows in this process when no portal answers.
#[allow(deprecated)]
fn chooser_dialog(main: &gtk4::Window) -> Option<gtk4::FileChooserDialog> {
    let toplevels = gtk4::Window::toplevels();
    (0..toplevels.n_items())
        .filter_map(|index| {
            toplevels
                .item(index)
                .and_downcast::<gtk4::FileChooserDialog>()
        })
        .find(|window| window.upcast_ref::<gtk4::Window>() != main)
}

fn dialog_icons(main: &gtk4::Window) -> (Vec<String>, Vec<String>) {
    // One entry per image: the names GTK tries for it, in order.
    let mut images: Vec<Vec<String>> = Vec::new();
    let toplevels = gtk4::Window::toplevels();
    for index in 0..toplevels.n_items() {
        let Some(window) = toplevels.item(index).and_downcast::<gtk4::Window>() else {
            continue;
        };
        let mut stack = vec![window.upcast::<gtk4::Widget>()];
        while let Some(widget) = stack.pop() {
            // GTK's tooltip window holds a hidden image named
            // `image-missing` as a placeholder; it is never drawn.
            if widget.type_().name() == "GtkTooltipWindow" {
                continue;
            }
            if let Some(image) = widget.downcast_ref::<gtk4::Image>() {
                if let Some(name) = image.icon_name() {
                    images.push(vec![name.to_string()]);
                }
                if let Some(themed) = image.gicon().and_downcast::<gio::ThemedIcon>() {
                    images.push(themed.names().iter().map(ToString::to_string).collect());
                }
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                child = current.next_sibling();
                stack.push(current);
            }
        }
    }
    let theme = gtk4::IconTheme::for_display(&WidgetExt::display(main));
    // An image is missing when the theme has none of its names.
    let mut missing: Vec<String> = images
        .iter()
        .filter(|names| !names.iter().any(|name| theme.has_icon(name)))
        .filter_map(|names| names.first().cloned())
        .collect();
    missing.sort();
    missing.dedup();
    let mut names: Vec<String> = images.into_iter().flatten().collect();
    names.sort();
    names.dedup();
    (names, missing)
}

/// A tab for `path` with a worker reading it.
fn start_document(path: &Path, key: PathBuf, places: Option<&Path>) -> Result<TabDoc, String> {
    let worker =
        Worker::start_with_platform(Arc::new(wake_ui), CellEncoding::Utf8, portable_platform())
            .map_err(|error| format!("the document worker could not start: {error}"))?;
    if let Some(places) = places {
        worker.keep_places_in(places.to_path_buf());
    }
    let serial = worker.submit_path_resuming(path.to_path_buf());
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    Ok(TabDoc {
        path: Some(path.to_path_buf()),
        key: Some(key),
        worker: Some(worker),
        serial,
        chrome: TabChrome::opening(name),
        ..TabDoc::default()
    })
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
