//! Linux GTK 4 measurement spike using `GtkColumnView` and a virtual `GListModel`.

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("spike-gtk is supported only on Linux");
    std::process::ExitCode::from(1)
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::{Cell, RefCell};
    use std::io::Write as _;
    use std::process::ExitCode;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gtk4::gio;
    use gtk4::glib;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;
    use leanrows_port_spike::{CsvDocument, json_escape, parse_args};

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
            const NAME: &'static str = "LeanRowsSpikeCsvRow";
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
            const NAME: &'static str = "LeanRowsSpikeVirtualModel";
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
    struct ProcMemory {
        pss_bytes: u64,
        rss_bytes: u64,
    }

    fn read_smaps_rollup() -> Result<ProcMemory, String> {
        let text = std::fs::read_to_string("/proc/self/smaps_rollup")
            .map_err(|error| format!("failed to read /proc/self/smaps_rollup: {error}"))?;
        let mut mem = ProcMemory::default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("Pss:") {
                mem.pss_bytes = parse_kib_field(rest)?;
            } else if let Some(rest) = line.strip_prefix("Rss:") {
                mem.rss_bytes = parse_kib_field(rest)?;
            }
        }
        Ok(mem)
    }

    fn parse_kib_field(rest: &str) -> Result<u64, String> {
        let kib = rest
            .split_whitespace()
            .next()
            .ok_or_else(|| String::from("missing kB number in smaps_rollup"))?
            .parse::<u64>()
            .map_err(|error| format!("invalid kB number in smaps_rollup: {error}"))?;
        Ok(kib * 1_024)
    }

    struct MeasurementState {
        started: Instant,
        doc: Rc<CsvDocument>,
        exit_after_first_rows: bool,
        scroll_to_last: bool,
        saw_bound_row: Cell<bool>,
        bound_calls: Cell<u64>,
        max_bound_row: Cell<u32>,
        first_rows_recorded: Cell<bool>,
        first_rows_ms: Cell<f64>,
        first_mem: Cell<ProcMemory>,
        scroll_requested: Cell<bool>,
        scroll_started: Cell<Option<Instant>>,
        saw_last_row_bind: Cell<bool>,
        scroll_done: Cell<bool>,
        exit_code: Cell<u8>,
        renderer_name: RefCell<String>,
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

        let doc = match CsvDocument::open(&args.path) {
            Ok(doc) => Rc::new(doc),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };

        let state = Rc::new(MeasurementState {
            started,
            doc,
            exit_after_first_rows: args.exit_after_first_rows,
            scroll_to_last: args.scroll_to_last,
            saw_bound_row: Cell::new(false),
            bound_calls: Cell::new(0),
            max_bound_row: Cell::new(0),
            first_rows_recorded: Cell::new(false),
            first_rows_ms: Cell::new(0.0),
            first_mem: Cell::new(ProcMemory::default()),
            scroll_requested: Cell::new(false),
            scroll_started: Cell::new(None),
            saw_last_row_bind: Cell::new(false),
            scroll_done: Cell::new(false),
            exit_code: Cell::new(0),
            renderer_name: RefCell::new(String::from("unknown")),
        });

        let app = gtk4::Application::builder()
            .application_id("io.github.abooodbah.LeanRowsPortSpike")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();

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

    fn append_csv_columns(
        column_view: &gtk4::ColumnView,
        state: &Rc<MeasurementState>,
        last_row_index: u32,
    ) {
        for col_idx in 0..state.doc.total_columns() {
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
                let text = state_bind.doc.cell_text(u64::from(row_idx), col_idx);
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

    fn build_window(app: &gtk4::Application, state: &Rc<MeasurementState>) {
        let row_count_u32 = u32::try_from(state.doc.row_count()).unwrap_or(u32::MAX);
        let last_row_index = row_count_u32.saturating_sub(1);
        let model = VirtualCsvModel::new(row_count_u32);
        let selection = gtk4::NoSelection::new(Some(model));
        let column_view = gtk4::ColumnView::new(Some(selection));
        append_csv_columns(&column_view, state, last_row_index);

        let scrolled = gtk4::ScrolledWindow::builder()
            .child(&column_view)
            .hexpand(true)
            .vexpand(true)
            .build();
        let window = gtk4::ApplicationWindow::builder()
            .application(app)
            .title("LeanRows GTK Spike")
            .default_width(1000)
            .default_height(700)
            .child(&scrolled)
            .build();

        let state_map = Rc::clone(state);
        let app_map = app.clone();
        let window_map = window.clone();
        let column_view_map = column_view.clone();

        column_view.connect_map(move |view| {
            if let Some(renderer) = window_map.renderer() {
                renderer
                    .type_()
                    .name()
                    .clone_into(&mut state_map.renderer_name.borrow_mut());
            }
            let Some(clock) = view.frame_clock() else {
                eprintln!("frame clock unavailable after map");
                state_map.exit_code.set(1);
                app_map.quit();
                return;
            };
            let state_paint = Rc::clone(&state_map);
            let app_paint = app_map.clone();
            let cv_paint = column_view_map.clone();
            clock.connect_after_paint(move |_| {
                on_after_paint(&state_paint, &app_paint, &cv_paint, last_row_index);
            });
        });

        if state.exit_after_first_rows || state.scroll_to_last {
            let state_timeout = Rc::clone(state);
            let app_timeout = app.clone();
            glib::timeout_add_local_once(Duration::from_secs(20), move || {
                if !state_timeout.first_rows_recorded.get()
                    || (state_timeout.scroll_to_last && !state_timeout.scroll_done.get())
                {
                    eprintln!(
                        "spike-gtk timed out after 20s (first_rows={}, scroll_requested={}, saw_last_bind={}, max_bound_row={})",
                        state_timeout.first_rows_recorded.get(),
                        state_timeout.scroll_requested.get(),
                        state_timeout.saw_last_row_bind.get(),
                        state_timeout.max_bound_row.get(),
                    );
                    state_timeout.exit_code.set(1);
                    app_timeout.quit();
                }
            });
        }

        window.present();
    }

    fn on_after_paint(
        state: &Rc<MeasurementState>,
        app: &gtk4::Application,
        column_view: &gtk4::ColumnView,
        last_row_index: u32,
    ) {
        if !state.first_rows_recorded.get() {
            if state.doc.row_count() > 0 && !state.saw_bound_row.get() {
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
            state.first_rows_recorded.set(true);
            state.first_rows_ms.set(first_ms);
            state.first_mem.set(mem);

            if state.scroll_to_last {
                let state_scroll = Rc::clone(state);
                let cv_scroll = column_view.clone();
                glib::idle_add_local_once(move || {
                    state_scroll.scroll_requested.set(true);
                    state_scroll.scroll_started.set(Some(Instant::now()));
                    if state_scroll.doc.row_count() == 0 {
                        state_scroll.saw_last_row_bind.set(true);
                    } else {
                        cv_scroll.scroll_to(
                            last_row_index,
                            None,
                            gtk4::ListScrollFlags::NONE,
                            None,
                        );
                    }
                });
                return;
            }

            if state.exit_after_first_rows {
                print_summary(state, None, None);
                app.quit();
            }
            return;
        }

        if state.scroll_to_last && state.scroll_requested.get() && !state.scroll_done.get() {
            if state.doc.row_count() > 0 && !state.saw_last_row_bind.get() {
                return;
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
            state.scroll_done.set(true);
            print_summary(state, Some(scroll_ms), Some(post_mem));
            app.quit();
        }
    }

    fn print_summary(
        state: &MeasurementState,
        scroll_redraw_ms: Option<f64>,
        post_scroll_mem: Option<ProcMemory>,
    ) {
        let gsk_env = std::env::var("GSK_RENDERER").unwrap_or_else(|_| String::from("default"));
        let gsk_actual = state.renderer_name.borrow();
        let mem = state.first_mem.get();
        let scroll_json = match (scroll_redraw_ms, post_scroll_mem) {
            (Some(ms), Some(after)) => format!(
                ",\"scroll_redraw_ms\":{ms:.3},\"scroll_max_bound_row\":{},\"post_scroll_pss_bytes\":{},\"post_scroll_rss_bytes\":{}",
                state.max_bound_row.get(),
                after.pss_bytes,
                after.rss_bytes
            ),
            _ => String::new(),
        };
        println!(
            "{{\"toolkit\":\"gtk4\",\"renderer_env\":\"{}\",\"renderer_actual\":\"{}\",\"row_count\":{},\"columns\":{},\"scan_ms\":{:.3},\"start_ms\":0.0,\"first_rows_ms\":{:.3},\"pss_bytes\":{},\"rss_bytes\":{},\"bound_calls\":{}{}}}",
            json_escape(&gsk_env),
            json_escape(&gsk_actual),
            state.doc.row_count(),
            state.doc.total_columns(),
            state.doc.scan_ms(),
            state.first_rows_ms.get(),
            mem.pss_bytes,
            mem.rss_bytes,
            state.bound_calls.get(),
            scroll_json,
        );
        let _ = std::io::stdout().flush();
    }
}
