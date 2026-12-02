//! Instrumented GTK 4 memory analysis probe covering baselines (b)-(d), `/proc/self/smaps`,
//! `malloc_trim(0)`, `malloc_info(0, ...)`, GTK settings knobs, vertical/horizontal scrolling,
//! and `leanrows-linux-bootstrap` software-renderer detection.

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("probe-gtk is supported only on Linux");
    std::process::ExitCode::from(1)
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::{Cell, RefCell};
    use std::ffi::CString;
    use std::io::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gtk4::gio;
    use gtk4::glib;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;
    use leanrows_core_probe::smaps::{
        RollupMemory, breakdown_to_json, json_escape, read_smaps_breakdown, read_smaps_rollup,
    };
    use leanrows_linux_bootstrap::{
        RendererDecision, RendererPolicy, configure_pre_gtk_env, trim_heap,
    };
    use leanrows_port_spike::CsvDocument;
    use leanrows_port_spike::grid_widget::GridView;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum BaselineKind {
        EmptyWindow,
        EmptyColumnView,
        Spike,
        PangoGrid,
    }

    impl BaselineKind {
        const fn as_str(self) -> &'static str {
            match self {
                Self::EmptyWindow => "empty-window",
                Self::EmptyColumnView => "empty-column-view",
                Self::Spike => "spike",
                Self::PangoGrid => "pango-grid",
            }
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum StartupEnvMode {
        Inherited,
        BootstrapAuto,
        BootstrapCairoNoGl,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum ScrollAction {
        None,
        VerticalLast,
        HorizontalCol(usize),
        InteractionSmoke,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum DiagnosticsMode {
        FirstPaintOnly,
        TrimAfterFirstPaint,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum ExitPolicy {
        KeepOpen,
        ExitAfterMeasurement,
    }

    struct ProbeArgs {
        baseline: BaselineKind,
        path: Option<PathBuf>,
        columns: usize,
        timeout_secs: u64,
        exit_policy: ExitPolicy,
        dump_smaps: Option<PathBuf>,
        diagnostics_mode: DiagnosticsMode,
        malloc_info: Option<PathBuf>,
        icon_theme: Option<String>,
        gtk_theme: Option<String>,
        disable_animations: bool,
        startup_mode: StartupEnvMode,
        scroll_action: ScrollAction,
    }

    mod imp_row {
        use std::cell::Cell;

        use gtk4::glib;
        use gtk4::subclass::prelude::*;

        #[derive(Default)]
        pub struct CsvRowObject {
            pub row_index: Cell<u32>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for CsvRowObject {
            const NAME: &'static str = "LeanRowsProbeCsvRow";
            type Type = super::CsvRowObject;
            type ParentType = glib::Object;
        }

        impl ObjectImpl for CsvRowObject {}
    }

    glib::wrapper! {
        pub struct CsvRowObject(ObjectSubclass<imp_row::CsvRowObject>);
    }

    impl CsvRowObject {
        #[must_use]
        pub fn new(row_index: u32) -> Self {
            let obj: Self = glib::Object::new();
            obj.imp().row_index.set(row_index);
            obj
        }

        #[must_use]
        pub fn row_index(&self) -> u32 {
            self.imp().row_index.get()
        }
    }

    mod imp_model {
        use std::cell::Cell;

        use gtk4::gio;
        use gtk4::glib;
        use gtk4::prelude::*;
        use gtk4::subclass::prelude::*;

        #[derive(Default)]
        pub struct VirtualCsvModel {
            pub count: Cell<u32>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for VirtualCsvModel {
            const NAME: &'static str = "LeanRowsProbeVirtualModel";
            type Type = super::VirtualCsvModel;
            type ParentType = glib::Object;
            type Interfaces = (gio::ListModel,);
        }

        impl ObjectImpl for VirtualCsvModel {}

        impl ListModelImpl for VirtualCsvModel {
            fn item_type(&self) -> glib::Type {
                super::CsvRowObject::static_type()
            }

            fn n_items(&self) -> u32 {
                self.count.get()
            }

            fn item(&self, position: u32) -> Option<glib::Object> {
                if position >= self.count.get() {
                    return None;
                }
                Some(super::CsvRowObject::new(position).upcast())
            }
        }
    }

    glib::wrapper! {
        pub struct VirtualCsvModel(ObjectSubclass<imp_model::VirtualCsvModel>)
            @implements gio::ListModel;
    }

    impl VirtualCsvModel {
        #[must_use]
        pub fn new(row_count: u32) -> Self {
            let model: Self = glib::Object::new();
            model.imp().count.set(row_count);
            model
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    struct HorizontalAdjStats {
        value: f64,
        upper: f64,
        page_size: f64,
    }

    struct MeasurementState {
        started: Instant,
        baseline: BaselineKind,
        doc: Option<Rc<CsvDocument>>,
        empty_columns: usize,
        timeout_secs: u64,
        exit_policy: ExitPolicy,
        dump_smaps: Option<PathBuf>,
        diagnostics_mode: DiagnosticsMode,
        malloc_info: Option<PathBuf>,
        scroll_action: ScrollAction,
        bootstrap_decision: Option<RendererDecision>,
        saw_bound_row: Cell<bool>,
        bound_calls: Cell<u64>,
        max_bound_row: Cell<u32>,
        recorded: Cell<bool>,
        first_rows_ms: Cell<f64>,
        first_mem: Cell<RollupMemory>,
        post_trim_mem: Cell<Option<RollupMemory>>,
        scroll_requested: Cell<bool>,
        saw_last_row_bind: Cell<bool>,
        scroll_done: Cell<bool>,
        scroll_started: Cell<Option<Instant>>,
        pre_scroll_h_val: Cell<f64>,
        pre_scroll_paint_calls: Cell<u64>,
        scroll_ms: Cell<Option<f64>>,
        post_scroll_mem: Cell<Option<RollupMemory>>,
        h_adj_stats: Cell<Option<HorizontalAdjStats>>,
        grid_view: RefCell<Option<GridView>>,
        interaction_ok: Cell<Option<bool>>,
        exit_code: Cell<u8>,
        renderer_name: RefCell<String>,
    }

    #[allow(unsafe_code)]
    fn write_malloc_info(path: &Path) -> Result<(), String> {
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| String::from("malloc_info path contains interior NUL"))?;
        let c_mode = CString::new("w").map_err(|_| String::from("invalid fopen mode"))?;
        // SAFETY: `c_path` and `c_mode` are valid NUL-terminated strings; we check for
        // NULL and always pass a valid `FILE*` to `malloc_info` and `fclose`.
        unsafe {
            let fp = libc::fopen(c_path.as_ptr(), c_mode.as_ptr());
            if fp.is_null() {
                return Err(format!("fopen failed for {}", path.display()));
            }
            let rc = libc::malloc_info(0, fp);
            let close_rc = libc::fclose(fp);
            if rc != 0 {
                return Err(format!("malloc_info failed with code {rc}"));
            }
            if close_rc != 0 {
                return Err(format!("fclose failed with code {close_rc}"));
            }
        }
        Ok(())
    }

    fn parse_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<ProbeArgs, String> {
        let mut iter = args.into_iter();
        let mut parsed = ProbeArgs {
            baseline: BaselineKind::Spike,
            path: None,
            columns: 0,
            timeout_secs: 20,
            exit_policy: ExitPolicy::KeepOpen,
            dump_smaps: None,
            diagnostics_mode: DiagnosticsMode::FirstPaintOnly,
            malloc_info: None,
            icon_theme: None,
            gtk_theme: None,
            disable_animations: false,
            startup_mode: StartupEnvMode::Inherited,
            scroll_action: ScrollAction::None,
        };

        while let Some(arg) = iter.next() {
            apply_arg(&arg, &mut iter, &mut parsed)?;
        }

        if matches!(
            parsed.baseline,
            BaselineKind::Spike | BaselineKind::PangoGrid
        ) && parsed.path.is_none()
        {
            return Err(String::from(
                "usage: probe-gtk [--baseline empty-window|empty-column-view|spike|pango-grid] [FILE] [options]",
            ));
        }
        Ok(parsed)
    }

    fn apply_arg(
        arg: &std::ffi::OsStr,
        iter: &mut impl Iterator<Item = std::ffi::OsString>,
        parsed: &mut ProbeArgs,
    ) -> Result<(), String> {
        if arg == "--exit-after-first-rows" {
            parsed.exit_policy = ExitPolicy::ExitAfterMeasurement;
        } else if arg == "--trim-after-first-paint" {
            parsed.diagnostics_mode = DiagnosticsMode::TrimAfterFirstPaint;
        } else if arg == "--disable-animations" {
            parsed.disable_animations = true;
        } else if arg == "--in-app-cairo-nogl" || arg == "--bootstrap-cairo-nogl" {
            parsed.startup_mode = StartupEnvMode::BootstrapCairoNoGl;
        } else if arg == "--bootstrap-auto" {
            parsed.startup_mode = StartupEnvMode::BootstrapAuto;
        } else if arg == "--scroll-to-last" {
            parsed.scroll_action = ScrollAction::VerticalLast;
        } else if arg == "--interaction-smoke" {
            parsed.scroll_action = ScrollAction::InteractionSmoke;
        } else if arg == "--scroll-to-col" {
            let val = next_str(iter, "--scroll-to-col")?;
            let col = val
                .parse::<usize>()
                .map_err(|_| format!("invalid --scroll-to-col value: {val}"))?;
            parsed.scroll_action = ScrollAction::HorizontalCol(col);
        } else if arg == "--baseline" {
            let val = next_str(iter, "--baseline")?;
            parsed.baseline = match val.as_str() {
                "empty-window" => BaselineKind::EmptyWindow,
                "empty-column-view" => BaselineKind::EmptyColumnView,
                "spike" => BaselineKind::Spike,
                "pango-grid" => BaselineKind::PangoGrid,
                _ => return Err(format!("unknown baseline: {val}")),
            };
        } else if arg == "--columns" {
            let val = next_str(iter, "--columns")?;
            parsed.columns = val
                .parse::<usize>()
                .map_err(|_| format!("invalid --columns value: {val}"))?;
        } else if arg == "--timeout-secs" {
            let val = next_str(iter, "--timeout-secs")?;
            parsed.timeout_secs = val
                .parse::<u64>()
                .map_err(|_| format!("invalid --timeout-secs value: {val}"))?;
        } else if arg == "--dump-smaps" {
            parsed.dump_smaps = Some(next_path(iter, "--dump-smaps")?);
        } else if arg == "--malloc-info" {
            parsed.malloc_info = Some(next_path(iter, "--malloc-info")?);
        } else if arg == "--icon-theme" {
            parsed.icon_theme = Some(next_str(iter, "--icon-theme")?);
        } else if arg == "--gtk-theme" {
            parsed.gtk_theme = Some(next_str(iter, "--gtk-theme")?);
        } else if arg.to_str().is_some_and(|s| s.starts_with("--")) {
            return Err(format!("unknown option: {}", arg.to_string_lossy()));
        } else if parsed.path.is_some() {
            return Err(String::from("expected at most one CSV file path"));
        } else {
            parsed.path = Some(PathBuf::from(arg));
        }
        Ok(())
    }

    fn next_str(
        iter: &mut impl Iterator<Item = std::ffi::OsString>,
        flag: &str,
    ) -> Result<String, String> {
        let val = iter
            .next()
            .ok_or_else(|| format!("{flag} requires a value"))?;
        val.into_string()
            .map_err(|_| format!("{flag} value must be valid UTF-8"))
    }

    fn next_path(
        iter: &mut impl Iterator<Item = std::ffi::OsString>,
        flag: &str,
    ) -> Result<PathBuf, String> {
        iter.next()
            .map(PathBuf::from)
            .ok_or_else(|| format!("{flag} requires a path"))
    }

    pub fn run() -> ExitCode {
        let started = Instant::now();
        let args = match parse_args(std::env::args_os().skip(1)) {
            Ok(args) => args,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::from(2);
            }
        };

        let effective_startup = if args.baseline == BaselineKind::PangoGrid
            && args.startup_mode == StartupEnvMode::Inherited
        {
            StartupEnvMode::BootstrapAuto
        } else {
            args.startup_mode
        };
        let bootstrap_decision = match effective_startup {
            StartupEnvMode::Inherited => None,
            StartupEnvMode::BootstrapAuto => {
                Some(configure_pre_gtk_env(RendererPolicy::AutoSoftwareFallback))
            }
            StartupEnvMode::BootstrapCairoNoGl => {
                Some(configure_pre_gtk_env(RendererPolicy::ForceCairoNoGl))
            }
        };

        let doc = if matches!(args.baseline, BaselineKind::Spike | BaselineKind::PangoGrid) {
            let Some(path) = &args.path else {
                eprintln!("missing CSV file path for baseline");
                return ExitCode::from(2);
            };
            match CsvDocument::open(path) {
                Ok(doc) => Some(Rc::new(doc)),
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::from(1);
                }
            }
        } else {
            None
        };

        let state = Rc::new(MeasurementState {
            started,
            baseline: args.baseline,
            doc,
            empty_columns: args.columns,
            timeout_secs: args.timeout_secs,
            exit_policy: args.exit_policy,
            dump_smaps: args.dump_smaps,
            diagnostics_mode: args.diagnostics_mode,
            malloc_info: args.malloc_info,
            scroll_action: args.scroll_action,
            bootstrap_decision,
            saw_bound_row: Cell::new(false),
            bound_calls: Cell::new(0),
            max_bound_row: Cell::new(0),
            recorded: Cell::new(false),
            first_rows_ms: Cell::new(0.0),
            first_mem: Cell::new(RollupMemory::default()),
            post_trim_mem: Cell::new(None),
            scroll_requested: Cell::new(false),
            saw_last_row_bind: Cell::new(false),
            scroll_done: Cell::new(false),
            scroll_started: Cell::new(None),
            pre_scroll_h_val: Cell::new(0.0),
            pre_scroll_paint_calls: Cell::new(0),
            scroll_ms: Cell::new(None),
            post_scroll_mem: Cell::new(None),
            h_adj_stats: Cell::new(None),
            grid_view: RefCell::new(None),
            interaction_ok: Cell::new(None),
            exit_code: Cell::new(0),
            renderer_name: RefCell::new(String::from("unknown")),
        });

        let app = gtk4::Application::builder()
            .application_id("io.github.abooodbah.LeanRowsPortSpikeProbe")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();

        let icon_theme = args.icon_theme;
        let gtk_theme = args.gtk_theme;
        let disable_animations = args.disable_animations;
        app.connect_startup(move |_| {
            apply_gtk_settings(
                icon_theme.as_deref(),
                gtk_theme.as_deref(),
                disable_animations,
            );
        });

        let state_activate = Rc::clone(&state);
        app.connect_activate(move |app| {
            build_window(app, &state_activate);
        });

        let status = app.run_with_args::<&str>(&[]);
        if state.exit_code.get() != 0 {
            return ExitCode::from(state.exit_code.get());
        }
        status.into()
    }

    fn apply_gtk_settings(
        icon_theme: Option<&str>,
        gtk_theme: Option<&str>,
        disable_animations: bool,
    ) {
        let Some(settings) = gtk4::Settings::default() else {
            return;
        };
        if let Some(theme) = icon_theme {
            settings.set_gtk_icon_theme_name(Some(theme));
        }
        if let Some(theme) = gtk_theme {
            settings.set_gtk_theme_name(Some(theme));
        }
        if disable_animations {
            settings.set_gtk_enable_animations(false);
        }
    }

    fn append_csv_columns(
        column_view: &gtk4::ColumnView,
        doc: &Rc<CsvDocument>,
        state: &Rc<MeasurementState>,
        last_row_index: u32,
    ) {
        for col_idx in 0..doc.total_columns() {
            let title = if col_idx == 0 {
                String::from("Row")
            } else {
                format!("Column {col_idx}")
            };
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(|_, obj| {
                let Some(list_item) = obj.downcast_ref::<gtk4::ListItem>() else {
                    return;
                };
                let label = gtk4::Label::new(None);
                label.set_xalign(0.0);
                label.set_single_line_mode(true);
                list_item.set_child(Some(&label));
            });

            let state_bind = Rc::clone(state);
            let doc_bind = Rc::clone(doc);
            factory.connect_bind(move |_, obj| {
                let Some(list_item) = obj.downcast_ref::<gtk4::ListItem>() else {
                    return;
                };
                let Some(label) = list_item.child().and_downcast::<gtk4::Label>() else {
                    return;
                };
                let Some(row_obj) = list_item.item().and_downcast::<CsvRowObject>() else {
                    return;
                };
                let row_idx = row_obj.row_index();
                let text = doc_bind.cell_text(u64::from(row_idx), col_idx);
                label.set_text(&text);

                state_bind.saw_bound_row.set(true);
                state_bind
                    .bound_calls
                    .set(state_bind.bound_calls.get().saturating_add(1));
                if row_idx > state_bind.max_bound_row.get() {
                    state_bind.max_bound_row.set(row_idx);
                }
                if state_bind.scroll_requested.get() && row_idx >= last_row_index.saturating_sub(50)
                {
                    state_bind.saw_last_row_bind.set(true);
                }
            });

            let column = gtk4::ColumnViewColumn::new(Some(&title), Some(factory));
            column_view.append_column(&column);
        }
    }

    fn append_empty_columns(column_view: &gtk4::ColumnView, count: usize) {
        for col_idx in 0..count {
            let title = if col_idx == 0 {
                String::from("Row")
            } else {
                format!("Column {col_idx}")
            };
            let factory = gtk4::SignalListItemFactory::new();
            let column = gtk4::ColumnViewColumn::new(Some(&title), Some(factory));
            column_view.append_column(&column);
        }
    }

    fn build_window(app: &gtk4::Application, state: &Rc<MeasurementState>) {
        let window_builder = gtk4::ApplicationWindow::builder()
            .application(app)
            .title("LeanRows GTK Memory Probe")
            .default_width(1000)
            .default_height(700);

        let (window, column_view_opt, grid_view_opt, scrolled_opt) = match state.baseline {
            BaselineKind::EmptyWindow => (window_builder.build(), None, None, None),
            BaselineKind::EmptyColumnView => {
                let column_view = gtk4::ColumnView::new(None::<gtk4::NoSelection>);
                append_empty_columns(&column_view, state.empty_columns);
                let scrolled = gtk4::ScrolledWindow::builder()
                    .child(&column_view)
                    .hexpand(true)
                    .vexpand(true)
                    .build();
                (
                    window_builder.child(&scrolled).build(),
                    Some(column_view),
                    None,
                    Some(scrolled),
                )
            }
            BaselineKind::Spike => {
                let Some(doc) = state.doc.as_ref() else {
                    state.exit_code.set(1);
                    app.quit();
                    return;
                };
                let row_count_u32 = u32::try_from(doc.row_count()).unwrap_or(u32::MAX);
                let last_row_index = row_count_u32.saturating_sub(1);
                let model = VirtualCsvModel::new(row_count_u32);
                let selection = gtk4::NoSelection::new(Some(model));
                let column_view = gtk4::ColumnView::new(Some(selection));
                append_csv_columns(&column_view, doc, state, last_row_index);
                let scrolled = gtk4::ScrolledWindow::builder()
                    .child(&column_view)
                    .hexpand(true)
                    .vexpand(true)
                    .build();
                (
                    window_builder.child(&scrolled).build(),
                    Some(column_view),
                    None,
                    Some(scrolled),
                )
            }
            BaselineKind::PangoGrid => {
                let Some(doc) = state.doc.as_ref() else {
                    state.exit_code.set(1);
                    app.quit();
                    return;
                };
                let grid = GridView::new();
                grid.set_document(Rc::clone(doc));
                *state.grid_view.borrow_mut() = Some(grid.clone());
                let scrolled = gtk4::ScrolledWindow::builder()
                    .child(&grid)
                    .hexpand(true)
                    .vexpand(true)
                    .build();
                (
                    window_builder.child(&scrolled).build(),
                    None,
                    Some(grid),
                    Some(scrolled),
                )
            }
        };

        hook_frame_clock(
            &window,
            app,
            state,
            column_view_opt.as_ref(),
            grid_view_opt.as_ref(),
            scrolled_opt.as_ref(),
        );
        if state.exit_policy == ExitPolicy::ExitAfterMeasurement
            || state.scroll_action != ScrollAction::None
        {
            schedule_timeout(app, state);
        }
        window.present();
    }

    fn hook_frame_clock(
        window: &gtk4::ApplicationWindow,
        app: &gtk4::Application,
        state: &Rc<MeasurementState>,
        column_view: Option<&gtk4::ColumnView>,
        grid_view: Option<&GridView>,
        scrolled: Option<&gtk4::ScrolledWindow>,
    ) {
        let state_map = Rc::clone(state);
        let app_map = app.clone();
        let window_map = window.clone();
        let cv_map = column_view.cloned();
        let gv_map = grid_view.cloned();
        let sw_map = scrolled.cloned();

        window.connect_map(move |win| {
            if let Some(renderer) = window_map.renderer() {
                renderer
                    .type_()
                    .name()
                    .clone_into(&mut state_map.renderer_name.borrow_mut());
            }
            let Some(clock) = win.frame_clock() else {
                eprintln!("frame clock unavailable after map");
                state_map.exit_code.set(1);
                app_map.quit();
                return;
            };
            let state_paint = Rc::clone(&state_map);
            let app_paint = app_map.clone();
            let cv_paint = cv_map.clone();
            let gv_paint = gv_map.clone();
            let sw_paint = sw_map.clone();
            clock.connect_after_paint(move |_| {
                on_after_paint(
                    &state_paint,
                    &app_paint,
                    cv_paint.as_ref(),
                    gv_paint.as_ref(),
                    sw_paint.as_ref(),
                );
            });
        });
    }

    fn schedule_timeout(app: &gtk4::Application, state: &Rc<MeasurementState>) {
        let state_timeout = Rc::clone(state);
        let app_timeout = app.clone();
        let secs = state.timeout_secs;
        glib::timeout_add_local_once(Duration::from_secs(secs), move || {
            let waiting_scroll = state_timeout.scroll_action != ScrollAction::None
                && !state_timeout.scroll_done.get();
            if !state_timeout.recorded.get() || waiting_scroll {
                eprintln!(
                    "probe-gtk timed out after {secs}s (recorded={}, scroll_requested={}, scroll_done={}, saw_last_bind={}, max_bound_row={})",
                    state_timeout.recorded.get(),
                    state_timeout.scroll_requested.get(),
                    state_timeout.scroll_done.get(),
                    state_timeout.saw_last_row_bind.get(),
                    state_timeout.max_bound_row.get(),
                );
                state_timeout.exit_code.set(1);
                app_timeout.quit();
            }
        });
    }

    fn on_after_paint(
        state: &Rc<MeasurementState>,
        app: &gtk4::Application,
        column_view: Option<&gtk4::ColumnView>,
        grid_view: Option<&GridView>,
        scrolled: Option<&gtk4::ScrolledWindow>,
    ) {
        if !state.recorded.get() {
            let needs_rows = state.doc.as_ref().is_some_and(|d| d.row_count() > 0);
            let saw_first = if let Some(grid) = grid_view {
                grid.metrics_snapshot().paint_calls > 0
            } else {
                state.saw_bound_row.get()
            };
            if needs_rows && !saw_first {
                return;
            }

            let first_ms = state.started.elapsed().as_secs_f64() * 1_000.0;
            let mem = match read_smaps_rollup() {
                Ok(mem) => mem,
                Err(error) => {
                    eprintln!("{error}");
                    state.exit_code.set(1);
                    app.quit();
                    return;
                }
            };
            state.recorded.set(true);
            state.first_rows_ms.set(first_ms);
            state.first_mem.set(mem);

            if let Err(error) = capture_diagnostics(state, mem) {
                eprintln!("{error}");
                state.exit_code.set(1);
                app.quit();
                return;
            }

            match state.scroll_action {
                ScrollAction::None => {
                    if state.exit_policy == ExitPolicy::ExitAfterMeasurement {
                        print_summary(state);
                        app.quit();
                    }
                    return;
                }
                ScrollAction::VerticalLast
                | ScrollAction::HorizontalCol(_)
                | ScrollAction::InteractionSmoke => {
                    schedule_scroll(state, app, column_view, grid_view, scrolled);
                    return;
                }
            }
        }

        if state.scroll_action != ScrollAction::None
            && state.scroll_requested.get()
            && !state.scroll_done.get()
        {
            finalize_scroll_after_paint(state, app, grid_view, scrolled);
        }
    }

    fn schedule_scroll(
        state: &Rc<MeasurementState>,
        app: &gtk4::Application,
        column_view: Option<&gtk4::ColumnView>,
        grid_view: Option<&GridView>,
        scrolled: Option<&gtk4::ScrolledWindow>,
    ) {
        if column_view.is_none() && grid_view.is_none() {
            eprintln!("scroll requested without ColumnView or GridView");
            state.exit_code.set(1);
            app.quit();
            return;
        }
        let cv_opt = column_view.cloned();
        let gv_opt = grid_view.cloned();
        let sw_opt = scrolled.cloned();
        let row_count = state.doc.as_ref().map_or(0, |d| d.row_count());
        let last_row_u64 = row_count.saturating_sub(1);
        let last_row_u32 = u32::try_from(last_row_u64).unwrap_or(u32::MAX);
        let total_cols = state.doc.as_ref().map_or(0, |d| d.total_columns());
        let st = Rc::clone(state);

        glib::idle_add_local_once(move || {
            if let Some(sw) = &sw_opt {
                st.pre_scroll_h_val.set(sw.hadjustment().value());
            }
            if let Some(grid) = &gv_opt {
                st.pre_scroll_paint_calls
                    .set(grid.metrics_snapshot().paint_calls);
            }
            st.scroll_requested.set(true);
            st.scroll_started.set(Some(Instant::now()));

            match st.scroll_action {
                ScrollAction::None => {}
                ScrollAction::VerticalLast => {
                    if row_count == 0 {
                        st.saw_last_row_bind.set(true);
                    } else if let Some(grid) = &gv_opt {
                        grid.scroll_to_row(last_row_u64);
                    } else if let Some(cv) = &cv_opt {
                        cv.scroll_to(last_row_u32, None, gtk4::ListScrollFlags::NONE, None);
                    }
                }
                ScrollAction::HorizontalCol(target_col) => {
                    if let Some(grid) = &gv_opt {
                        grid.scroll_to_col(target_col);
                    } else if let Some(cv) = &cv_opt
                        && let Ok(col_idx) = u32::try_from(target_col)
                        && let Some(col_obj) = cv
                            .columns()
                            .item(col_idx)
                            .and_downcast::<gtk4::ColumnViewColumn>()
                        && row_count > 0
                    {
                        cv.scroll_to(0, Some(&col_obj), gtk4::ListScrollFlags::NONE, None);
                    }
                    if let Some(sw) = &sw_opt {
                        sw.queue_draw();
                    }
                }
                ScrollAction::InteractionSmoke => {
                    let ok = gv_opt
                        .as_ref()
                        .is_some_and(|grid| run_interaction_smoke(grid, last_row_u64, total_cols));
                    st.interaction_ok.set(Some(ok));
                }
            }
        });
    }

    fn run_interaction_smoke(grid: &GridView, last_row_index: u64, total_cols: usize) -> bool {
        let max_col = total_cols.saturating_sub(1);
        let mut ok = grid.active_cell() == (0, 0);
        ok &= grid.handle_key_action(gtk4::gdk::Key::Down, gtk4::gdk::ModifierType::empty());
        ok &= grid.active_cell() == (1.min(last_row_index), 0);
        ok &= grid.handle_key_action(gtk4::gdk::Key::Right, gtk4::gdk::ModifierType::empty());
        ok &= grid.active_cell() == (1.min(last_row_index), 1.min(max_col));
        ok &= grid.handle_key_action(gtk4::gdk::Key::End, gtk4::gdk::ModifierType::CONTROL_MASK);

        let end_metrics = grid.metrics_snapshot();
        let expected_prefix = if max_col == 0 {
            format!("Row {}, Row:", last_row_index.saturating_add(1))
        } else {
            format!(
                "Row {}, Column {max_col}:",
                last_row_index.saturating_add(1)
            )
        };
        ok &= end_metrics.active_row == last_row_index
            && end_metrics.active_col == max_col
            && end_metrics
                .last_accessible_label
                .starts_with(&expected_prefix);

        for (key, mods) in [
            (gtk4::gdk::Key::Up, gtk4::gdk::ModifierType::empty()),
            (gtk4::gdk::Key::Left, gtk4::gdk::ModifierType::empty()),
            (gtk4::gdk::Key::Page_Up, gtk4::gdk::ModifierType::empty()),
            (gtk4::gdk::Key::Home, gtk4::gdk::ModifierType::CONTROL_MASK),
            (gtk4::gdk::Key::Page_Down, gtk4::gdk::ModifierType::empty()),
            (gtk4::gdk::Key::End, gtk4::gdk::ModifierType::CONTROL_MASK),
        ] {
            ok &= grid.handle_key_action(key, mods);
        }
        ok
    }

    fn is_scroll_complete(
        state: &MeasurementState,
        grid_view: Option<&GridView>,
        scrolled: Option<&gtk4::ScrolledWindow>,
    ) -> bool {
        let row_count = state.doc.as_ref().map_or(0, |d| d.row_count());
        let last_row = row_count.saturating_sub(1);
        if let Some(grid) = grid_view {
            let m = grid.metrics_snapshot();
            if m.paint_calls <= state.pre_scroll_paint_calls.get() {
                return false;
            }
            return match state.scroll_action {
                ScrollAction::None => true,
                ScrollAction::VerticalLast | ScrollAction::InteractionSmoke => {
                    row_count == 0 || m.max_painted_row >= last_row.saturating_sub(50)
                }
                ScrollAction::HorizontalCol(target_col) => {
                    if let Some(sw) = scrolled {
                        let hadj = sw.hadjustment();
                        let can_scroll_h = hadj.upper() > hadj.page_size() && target_col > 0;
                        if can_scroll_h && hadj.value() <= state.pre_scroll_h_val.get() {
                            return false;
                        }
                    }
                    row_count == 0 || m.max_painted_col >= target_col
                }
            };
        }

        match state.scroll_action {
            ScrollAction::None | ScrollAction::InteractionSmoke => true,
            ScrollAction::VerticalLast => row_count == 0 || state.saw_last_row_bind.get(),
            ScrollAction::HorizontalCol(target_col) => {
                if let Some(sw) = scrolled {
                    let hadj = sw.hadjustment();
                    let can_scroll_h = hadj.upper() > hadj.page_size() && target_col > 0;
                    if can_scroll_h && hadj.value() <= state.pre_scroll_h_val.get() {
                        return false;
                    }
                }
                true
            }
        }
    }

    fn finalize_scroll_after_paint(
        state: &Rc<MeasurementState>,
        app: &gtk4::Application,
        grid_view: Option<&GridView>,
        scrolled: Option<&gtk4::ScrolledWindow>,
    ) {
        if !is_scroll_complete(state, grid_view, scrolled) {
            return;
        }
        if let Some(sw) = scrolled {
            let hadj = sw.hadjustment();
            state.h_adj_stats.set(Some(HorizontalAdjStats {
                value: hadj.value(),
                upper: hadj.upper(),
                page_size: hadj.page_size(),
            }));
        }

        let scroll_ms = state
            .scroll_started
            .get()
            .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1_000.0);
        let post_mem = match read_smaps_rollup() {
            Ok(mem) => mem,
            Err(error) => {
                eprintln!("{error}");
                state.exit_code.set(1);
                app.quit();
                return;
            }
        };
        if let Some(dump_path) = &state.dump_smaps {
            let after_scroll_path = append_suffix(dump_path, ".after_scroll.json");
            match read_smaps_breakdown("probe-gtk")
                .map(|breakdown| breakdown_to_json(post_mem, &breakdown))
            {
                Ok(json) => {
                    if let Err(error) = std::fs::write(&after_scroll_path, json) {
                        eprintln!("failed to write post-scroll smaps json: {error}");
                        state.exit_code.set(1);
                        app.quit();
                        return;
                    }
                }
                Err(error) => {
                    eprintln!("{error}");
                    state.exit_code.set(1);
                    app.quit();
                    return;
                }
            }
        }

        state.scroll_ms.set(Some(scroll_ms));
        state.post_scroll_mem.set(Some(post_mem));
        state.scroll_done.set(true);
        print_summary(state);
        app.quit();
    }

    fn capture_diagnostics(state: &MeasurementState, pre_mem: RollupMemory) -> Result<(), String> {
        if let Some(dump_path) = &state.dump_smaps {
            let breakdown = read_smaps_breakdown("probe-gtk")?;
            let json = breakdown_to_json(pre_mem, &breakdown);
            std::fs::write(dump_path, json)
                .map_err(|error| format!("failed to write smaps json: {error}"))?;
        }
        if let Some(malloc_path) = &state.malloc_info {
            write_malloc_info(malloc_path)?;
        }

        if state.diagnostics_mode == DiagnosticsMode::TrimAfterFirstPaint {
            trim_heap();
            let after_mem = read_smaps_rollup()?;
            state.post_trim_mem.set(Some(after_mem));

            if let Some(dump_path) = &state.dump_smaps {
                let after_path = append_suffix(dump_path, ".after_trim.json");
                let breakdown = read_smaps_breakdown("probe-gtk")?;
                let json = breakdown_to_json(after_mem, &breakdown);
                std::fs::write(&after_path, json)
                    .map_err(|error| format!("failed to write post-trim smaps json: {error}"))?;
            }
            if let Some(malloc_path) = &state.malloc_info {
                let after_path = append_suffix(malloc_path, ".after_trim.xml");
                write_malloc_info(&after_path)?;
            }
        }
        Ok(())
    }

    fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
        let mut os = path.as_os_str().to_os_string();
        os.push(suffix);
        PathBuf::from(os)
    }

    fn print_summary(state: &MeasurementState) {
        let gsk_env = std::env::var("GSK_RENDERER").unwrap_or_else(|_| String::from("default"));
        let gdk_debug_env = std::env::var("GDK_DEBUG").unwrap_or_else(|_| String::from("unset"));
        let gsk_actual = state.renderer_name.borrow();
        let mem = state.first_mem.get();
        let (row_count, cols, scan_ms) = match &state.doc {
            Some(doc) => (doc.row_count(), doc.total_columns(), doc.scan_ms()),
            None => (0, state.empty_columns, 0.0),
        };
        let (bootstrap_mode, bootstrap_signal) = match state.bootstrap_decision {
            Some(d) => (d.mode.as_str(), d.signal.as_str()),
            None => ("inherited", "none"),
        };
        let post_trim_json = match state.post_trim_mem.get() {
            Some(after) => format!(
                ",\"post_trim_pss_bytes\":{},\"post_trim_rss_bytes\":{},\"post_trim_private_clean_bytes\":{},\"post_trim_private_dirty_bytes\":{},\"post_trim_shared_bytes\":{},\"post_trim_uss_bytes\":{}",
                after.pss_bytes,
                after.rss_bytes,
                after.private_clean_bytes,
                after.private_dirty_bytes,
                after.shared_bytes(),
                after.uss_bytes(),
            ),
            None => String::new(),
        };
        let grid_metrics = state
            .grid_view
            .borrow()
            .as_ref()
            .map(GridView::metrics_snapshot);
        let grid_json = grid_metrics.as_ref().map_or_else(
            || String::from(",\"cells_painted\":0,\"paint_calls\":0"),
            |gm| {
                format!(
                    ",\"cells_painted\":{},\"paint_calls\":{},\"max_painted_row\":{},\"max_painted_col\":{},\"active_row\":{},\"active_col\":{},\"accessible_label\":\"{}\"",
                    gm.cells_painted,
                    gm.paint_calls,
                    gm.max_painted_row,
                    gm.max_painted_col,
                    gm.active_row,
                    gm.active_col,
                    json_escape(&gm.last_accessible_label),
                )
            },
        );
        let interaction_json = state
            .interaction_ok
            .get()
            .map_or_else(String::new, |ok| format!(",\"interaction_ok\":{ok}"));
        let post_scroll_json = format_post_scroll_json(state, grid_metrics.as_ref());
        println!(
            "{{\"baseline\":\"{}\",\"renderer_env\":\"{}\",\"gdk_debug_env\":\"{}\",\"renderer_actual\":\"{}\",\"bootstrap_mode\":\"{}\",\"bootstrap_signal\":\"{}\",\"row_count\":{},\"columns\":{},\"scan_ms\":{:.3},\"first_rows_ms\":{:.3},\"pss_bytes\":{},\"rss_bytes\":{},\"private_clean_bytes\":{},\"private_dirty_bytes\":{},\"shared_bytes\":{},\"uss_bytes\":{},\"anonymous_bytes\":{},\"bound_calls\":{}{}{}{}{}}}",
            state.baseline.as_str(),
            json_escape(&gsk_env),
            json_escape(&gdk_debug_env),
            json_escape(&gsk_actual),
            bootstrap_mode,
            bootstrap_signal,
            row_count,
            cols,
            scan_ms,
            state.first_rows_ms.get(),
            mem.pss_bytes,
            mem.rss_bytes,
            mem.private_clean_bytes,
            mem.private_dirty_bytes,
            mem.shared_bytes(),
            mem.uss_bytes(),
            mem.anonymous_bytes,
            state.bound_calls.get(),
            grid_json,
            interaction_json,
            post_trim_json,
            post_scroll_json,
        );
        let _ = std::io::stdout().flush();
    }

    fn format_post_scroll_json(
        state: &MeasurementState,
        grid_metrics: Option<&leanrows_port_spike::grid_widget::GridRenderMetrics>,
    ) -> String {
        let (Some(ms), Some(smem)) = (state.scroll_ms.get(), state.post_scroll_mem.get()) else {
            return String::new();
        };
        let hadj_json = state.h_adj_stats.get().map_or_else(String::new, |stats| {
            format!(
                ",\"h_adj_value\":{:.2},\"h_adj_upper\":{:.2},\"h_adj_page_size\":{:.2}",
                stats.value, stats.upper, stats.page_size
            )
        });
        let max_row = grid_metrics.map_or_else(
            || u64::from(state.max_bound_row.get()),
            |gm| gm.max_painted_row,
        );
        format!(
            ",\"scroll_ms\":{ms:.3},\"post_scroll_pss_bytes\":{},\"post_scroll_rss_bytes\":{},\"post_scroll_uss_bytes\":{},\"post_scroll_private_clean_bytes\":{},\"post_scroll_private_dirty_bytes\":{},\"post_scroll_shared_bytes\":{},\"scroll_max_bound_row\":{}{hadj_json}",
            smem.pss_bytes,
            smem.rss_bytes,
            smem.uss_bytes(),
            smem.private_clean_bytes,
            smem.private_dirty_bytes,
            smem.shared_bytes(),
            max_row,
        )
    }
}
