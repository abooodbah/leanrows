//! macOS `AppKit` measurement spike using `NSTableView` via `objc2-app-kit`.

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("spike-appkit is supported only on macOS");
    std::process::ExitCode::from(1)
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::Cell;
    use std::io::Write as _;
    use std::process::ExitCode;
    use std::rc::Rc;
    use std::time::Instant;

    use leanrows_port_spike::{CsvDocument, parse_args};
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions,
        NSBackingStoreType, NSControlTextEditingDelegate, NSEvent, NSEventModifierFlags,
        NSEventType, NSScrollView, NSTableColumn, NSTableRowView, NSTableView,
        NSTableViewDataSource, NSTableViewDelegate, NSTextField, NSUserInterfaceItemIdentification,
        NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{
        NSInteger, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer,
    };

    #[derive(Clone, Copy, Debug, Default)]
    struct MachMemory {
        phys_footprint_bytes: u64,
        resident_size_bytes: u64,
        ledger_phys_footprint_peak_bytes: i64,
    }

    #[allow(unsafe_code)]
    fn read_mach_memory() -> Result<MachMemory, String> {
        let mut info = mach2::task_info::task_vm_info::default();
        let word_count = std::mem::size_of::<mach2::task_info::task_vm_info>()
            / std::mem::size_of::<mach2::vm_types::natural_t>();
        let mut count =
            u32::try_from(word_count).map_err(|_| String::from("task_vm_info count overflow"))?;
        // SAFETY: `info` is a stack-allocated `task_vm_info` buffer and `count`
        // holds its size in `natural_t` words, matching `task_info(TASK_VM_INFO)`.
        let kern = unsafe {
            mach2::task::task_info(
                mach2::traps::mach_task_self(),
                mach2::task_info::TASK_VM_INFO,
                (&raw mut info).cast::<mach2::vm_types::integer_t>(),
                &raw mut count,
            )
        };
        if kern != 0 {
            return Err(format!("task_info(TASK_VM_INFO) failed with code {kern}"));
        }
        let phys_footprint_bytes = info.phys_footprint;
        let resident_size_bytes = info.resident_size;
        let ledger_phys_footprint_peak_bytes = info.ledger_phys_footprint_peak;
        Ok(MachMemory {
            phys_footprint_bytes,
            resident_size_bytes,
            ledger_phys_footprint_peak_bytes,
        })
    }

    struct SharedState {
        started: Instant,
        doc: Rc<CsvDocument>,
        exit_after_first_rows: bool,
        recorded: Cell<bool>,
        timed_out: Cell<bool>,
        mtm: MainThreadMarker,
    }

    struct RowViewIvars {
        state: Option<Rc<SharedState>>,
    }

    define_class!(
        // SAFETY: `NSTableRowView` is a `MainThreadOnly` AppKit view subclass and
        // `drawRect:` calls `super` with the same `NSRect` parameter.
        #[unsafe(super(NSTableRowView))]
        #[thread_kind = MainThreadOnly]
        #[name = "LeanRowsSpikeRowView"]
        #[ivars = RowViewIvars]
        struct SpikeRowView;

        impl SpikeRowView {
            #[allow(unsafe_code)]
            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, dirty_rect: NSRect) {
                // SAFETY: Calling superclass `-[NSTableRowView drawRect:]` with
                // valid Objective-C `self` and `NSRect`.
                unsafe {
                    let _: () = msg_send![super(self), drawRect: dirty_rect];
                }
                if let Some(state) = &self.ivars().state {
                    on_row_drawn(state);
                }
            }
        }
    );

    impl SpikeRowView {
        #[allow(unsafe_code)]
        fn new(state: Rc<SharedState>, mtm: MainThreadMarker) -> Retained<Self> {
            let alloc = Self::alloc(mtm).set_ivars(RowViewIvars { state: Some(state) });
            // SAFETY: Calling `-[NSTableRowView initWithFrame:]` on allocated `SpikeRowView`.
            unsafe { msg_send![super(alloc), initWithFrame: NSRect::ZERO] }
        }
    }

    struct TableHandlerIvars {
        state: Rc<SharedState>,
        window: Retained<NSWindow>,
    }

    define_class!(
        // SAFETY: `NSObject` subclass confined to the main thread implementing
        // `NSTableViewDataSource`, `NSTableViewDelegate`, and a timer selector.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "LeanRowsSpikeTableHandler"]
        #[ivars = TableHandlerIvars]
        struct SpikeTableHandler;

        unsafe impl NSObjectProtocol for SpikeTableHandler {}

        unsafe impl NSTableViewDataSource for SpikeTableHandler {
            #[unsafe(method(numberOfRowsInTableView:))]
            fn number_of_rows_in_table_view(&self, _table_view: &NSTableView) -> NSInteger {
                NSInteger::try_from(self.ivars().state.doc.row_count()).unwrap_or(NSInteger::MAX)
            }
        }

        unsafe impl NSControlTextEditingDelegate for SpikeTableHandler {}

        unsafe impl NSTableViewDelegate for SpikeTableHandler {
            #[unsafe(method_id(tableView:rowViewForRow:))]
            fn table_view_row_view_for_row(
                &self,
                _table_view: &NSTableView,
                _row: NSInteger,
            ) -> Option<Retained<NSTableRowView>> {
                let state = Rc::clone(&self.ivars().state);
                let row_view = SpikeRowView::new(state, self.ivars().state.mtm);
                Some(Retained::into_super(row_view))
            }

            #[unsafe(method_id(tableView:viewForTableColumn:row:))]
            fn table_view_view_for_table_column_row(
                &self,
                table_view: &NSTableView,
                table_column: Option<&NSTableColumn>,
                row: NSInteger,
            ) -> Option<Retained<NSView>> {
                self.cell_view_for_row(table_view, table_column, row)
            }
        }

        impl SpikeTableHandler {
            #[unsafe(method(onTimeout:))]
            fn on_timeout(&self, _timer: &NSTimer) {
                let state = &self.ivars().state;
                if !state.recorded.get() {
                    state.timed_out.set(true);
                    eprintln!("spike-appkit timed out after 20s waiting for first row drawRect");
                    stop_app(state.mtm);
                }
                let _ = &self.ivars().window;
            }
        }
    );

    impl SpikeTableHandler {
        #[allow(unsafe_code)]
        fn new(
            state: Rc<SharedState>,
            window: Retained<NSWindow>,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let alloc = Self::alloc(mtm).set_ivars(TableHandlerIvars { state, window });
            // SAFETY: Calling `-[NSObject init]` on allocated `SpikeTableHandler`.
            unsafe { msg_send![super(alloc), init] }
        }

        #[allow(unsafe_code)]
        fn cell_view_for_row(
            &self,
            table_view: &NSTableView,
            table_column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            let column = table_column?;
            let col_id = column.identifier();
            let col_idx = col_id.to_string().parse::<usize>().ok()?;
            let row_u64 = u64::try_from(row).ok()?;
            let text = self.ivars().state.doc.cell_text(row_u64, col_idx);
            let ns_text = NSString::from_str(&text);

            // SAFETY: Calling `-[NSTableView makeViewWithIdentifier:owner:]` on
            // the main thread with a valid identifier and no owner.
            if let Some(reused) = unsafe { table_view.makeViewWithIdentifier_owner(&col_id, None) }
            {
                return match reused.downcast::<NSTextField>() {
                    Ok(label) => {
                        label.setStringValue(&ns_text);
                        Some(Retained::into_super(Retained::into_super(label)))
                    }
                    Err(view) => Some(view),
                };
            }

            let label = NSTextField::labelWithString(&ns_text, self.ivars().state.mtm);
            label.setIdentifier(Some(&col_id));
            Some(Retained::into_super(Retained::into_super(label)))
        }
    }

    fn on_row_drawn(state: &Rc<SharedState>) {
        if state.recorded.get() {
            return;
        }
        state.recorded.set(true);
        let first_rows_ms = state.started.elapsed().as_secs_f64() * 1_000.0;
        match read_mach_memory() {
            Ok(mem) => {
                println!(
                    "{{\"toolkit\":\"appkit\",\"renderer_env\":\"appkit\",\"renderer_actual\":\"AppKit\",\"row_count\":{},\"columns\":{},\"scan_ms\":{:.3},\"start_ms\":0.0,\"first_rows_ms\":{:.3},\"phys_footprint_bytes\":{},\"resident_size_bytes\":{},\"ledger_phys_footprint_peak_bytes\":{}}}",
                    state.doc.row_count(),
                    state.doc.total_columns(),
                    state.doc.scan_ms(),
                    first_rows_ms,
                    mem.phys_footprint_bytes,
                    mem.resident_size_bytes,
                    mem.ledger_phys_footprint_peak_bytes,
                );
                let _ = std::io::stdout().flush();
            }
            Err(error) => {
                eprintln!("{error}");
                state.timed_out.set(true);
            }
        }
        if state.exit_after_first_rows {
            stop_app(state.mtm);
        }
    }

    fn stop_app(mtm: MainThreadMarker) {
        let app = NSApplication::sharedApplication(mtm);
        app.stop(None);
        if let Some(event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        ) {
            app.postEvent_atStart(&event, true);
        }
    }

    #[allow(unsafe_code)]
    fn create_table_window(
        mtm: MainThreadMarker,
        total_columns: usize,
    ) -> (
        Retained<NSWindow>,
        Retained<NSScrollView>,
        Retained<NSTableView>,
    ) {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1000.0, 700.0));
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::Miniaturizable;
        // SAFETY: Creating an `NSWindow` on the main thread with valid rect and backing store.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: `window` stays owned by `Retained<NSWindow>` in `SpikeTableHandler`.
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setTitle(&NSString::from_str("LeanRows AppKit Spike"));

        let scroll_view = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setHasHorizontalScroller(true);
        scroll_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let table_view = NSTableView::initWithFrame(NSTableView::alloc(mtm), frame);
        table_view.setRowHeight(22.0);
        for col_idx in 0..total_columns {
            let id = NSString::from_str(&col_idx.to_string());
            let title = if col_idx == 0 {
                String::from("Row")
            } else {
                format!("Column {col_idx}")
            };
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &id);
            column.setTitle(&NSString::from_str(&title));
            column.setWidth(180.0);
            table_view.addTableColumn(&column);
        }
        (window, scroll_view, table_view)
    }

    #[allow(unsafe_code)]
    pub fn run() -> ExitCode {
        let started = Instant::now();
        let args = match parse_args(std::env::args_os().skip(1)) {
            Ok(args) => args,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::from(2);
            }
        };
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("spike-appkit must run on the main thread");
            return ExitCode::from(1);
        };
        let doc = match CsvDocument::open(&args.path) {
            Ok(doc) => Rc::new(doc),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };
        let total_columns = doc.total_columns();
        let state = Rc::new(SharedState {
            started,
            doc,
            exit_after_first_rows: args.exit_after_first_rows,
            recorded: Cell::new(false),
            timed_out: Cell::new(false),
            mtm,
        });

        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

        let (window, scroll_view, table_view) = create_table_window(mtm, total_columns);
        let handler = SpikeTableHandler::new(Rc::clone(&state), window.clone(), mtm);
        // SAFETY: `handler` lives across the entire `app.run()` call on the main thread.
        unsafe {
            table_view.setDataSource(Some(ProtocolObject::from_ref(&*handler)));
            table_view.setDelegate(Some(ProtocolObject::from_ref(&*handler)));
        }
        scroll_view.setDocumentView(Some(&table_view));
        window.setContentView(Some(&scroll_view));
        table_view.reloadData();

        window.center();
        window.makeKeyAndOrderFront(None);
        window.orderFrontRegardless();
        app.activate();

        if state.exit_after_first_rows {
            // SAFETY: `handler` owns the target selector `onTimeout:` and stays alive for `app.run()`.
            let _timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    20.0,
                    &handler,
                    sel!(onTimeout:),
                    None,
                    false,
                )
            };
        }

        app.run();
        let _keep_handler = handler;

        if state.timed_out.get() {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        }
    }
}
