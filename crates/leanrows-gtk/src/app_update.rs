//! The optional update check in the GTK window, a child of `app`: the
//! settings panel's tick box, the one request made with GIO, the notice
//! bar under the toolbar, and the test-mode commands. The rules are the
//! shared `leanrows_shell::update::Session`; the request's bytes, the
//! answer's reading and the stored values are `update_check`.
//!
//! - Nothing is read or sent at launch. The store is read once the first
//!   table or screen is drawn, and a request starts only when the check is
//!   on and due.
//! - The request has one deadline, `TIMEOUT_SECONDS` from its start; at the
//!   deadline it is cancelled.
//! - In a test mode the release page button reports the address it would
//!   open instead of starting a browser.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gtk4::prelude::*;
use gtk4::{gio, glib};
use leanrows_shell::localization::{fill, strings};
use leanrows_shell::update::{
    self, InstallSource, Session, Store, StoredValues, UpdateValues, Version, check_available,
    current_version,
};

use super::Shell;
use crate::args::Mode;
use crate::settings_panel::SettingsPanel;
use crate::smoke::escape_json;
use crate::update_check::{
    Connection, LaunchPlan, READ_LIMIT, TEST_STORE_FOLDER, UpdateHooks, UpdateValue, answer_body,
    launch_plan, read_values, request_text, write_value,
};

/// The most bytes asked for in one read.
const READ_SIZE: usize = 64 * 1024;

/// Where this launch keeps the update values: the reader's
/// `settings.ini`, a test store, or nowhere.
struct FileStore {
    path: Option<PathBuf>,
}

impl FileStore {
    fn for_values(values: UpdateValues, hooks: &UpdateHooks) -> Self {
        let path = match (values, &hooks.store) {
            (UpdateValues::UserSettings, _) => Some(super::settings::settings_path()),
            (UpdateValues::TestStore, Some(name)) => Some(
                glib::user_config_dir()
                    .join(TEST_STORE_FOLDER)
                    .join(format!("{name}.ini")),
            ),
            (UpdateValues::TestStore | UpdateValues::Memory, _) => None,
        };
        Self { path }
    }

    /// Writes one value into the file, keeping every other line. A file
    /// that cannot be read, or is not a key file, is left alone.
    fn write(&self, value: UpdateValue) -> bool {
        use std::os::unix::fs::DirBuilderExt as _;
        let Some(path) = &self.path else {
            return false;
        };
        if let Some(folder) = path.parent()
            && std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)
                .is_err()
        {
            return false;
        }
        let existing = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(_) => return false,
        };
        write_value(&existing, value)
            .is_some_and(|text| glib::file_set_contents(path, text.as_bytes()).is_ok())
    }
}

impl Store for FileStore {
    fn read(&mut self) -> Option<StoredValues> {
        let text = std::fs::read_to_string(self.path.as_ref()?).ok()?;
        read_values(&text)
    }

    fn write_enabled(&mut self, enabled: bool) -> bool {
        self.write(UpdateValue::Check(enabled))
    }

    fn write_last_check(&mut self, seconds: i64) -> bool {
        self.write(UpdateValue::LastCheck(seconds))
    }

    fn write_dismissed(&mut self, version: Version) -> bool {
        self.write(UpdateValue::Dismissed(version))
    }
}

/// The notice under the toolbar: the version found, the release page
/// button and the dismiss button. Built the first time a notice shows.
struct NoticeBar {
    root: gtk4::Box,
    text: gtk4::Label,
    open: gtk4::Button,
    dismiss: gtk4::Button,
}

impl NoticeBar {
    fn new() -> Self {
        let text = gtk4::Label::new(None);
        text.set_xalign(0.0);
        text.set_wrap(true);
        text.set_hexpand(true);
        let open = gtk4::Button::new();
        let dismiss = gtk4::Button::new();
        dismiss.add_css_class("flat");
        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        root.add_css_class("lr-update-notice");
        root.set_margin_start(8);
        root.set_margin_end(8);
        root.set_margin_top(4);
        root.set_margin_bottom(4);
        root.append(&text);
        root.append(&open);
        root.append(&dismiss);
        Self {
            root,
            text,
            open,
            dismiss,
        }
    }

    fn show(&self, version: Version) {
        let words = strings();
        self.text.set_text(&fill(
            words.update_available,
            &[("version", &version.to_string())],
        ));
        self.open.set_label(words.update_open);
        self.dismiss.set_label(words.update_dismiss);
        self.root.set_visible(true);
    }
}

/// The update part of the shell's state.
pub(super) struct UpdateState {
    plan: LaunchPlan,
    /// `--update-check-now`, the clock a test sets.
    clock: Option<i64>,
    /// A test mode reports the release page instead of opening it.
    test_mode: bool,
    /// Made, reading the store, when the first table or screen is drawn
    /// or the settings panel is first built, whichever comes first.
    session: RefCell<Option<Session>>,
    store: RefCell<FileStore>,
    /// The first table or screen was drawn, so the check was decided.
    decided: Cell<bool>,
    /// A request started, and it ended (an answer, an error or the
    /// deadline).
    started: Cell<bool>,
    finished: Cell<bool>,
    /// A whole `200` answer arrived.
    answered: Cell<bool>,
    /// Set while the tick box is set to the stored choice, so that is not
    /// taken as the reader's click.
    syncing: Cell<bool>,
    notice: RefCell<Option<Rc<NoticeBar>>>,
    /// The release page the button would have opened, in a test mode.
    opened: RefCell<String>,
}

impl UpdateState {
    /// The rules of this launch. Nothing is read yet.
    pub fn new(mode: Mode, hooks: &UpdateHooks) -> Self {
        let smoke_test = matches!(mode, Mode::DocumentSmoke | Mode::Measure);
        let test_mode = mode != Mode::Window;
        let plan = launch_plan(smoke_test, test_mode && !smoke_test, hooks);
        let store = FileStore::for_values(plan.rules.values, hooks);
        Self {
            plan,
            clock: hooks.now,
            test_mode,
            session: RefCell::new(None),
            store: RefCell::new(store),
            decided: Cell::new(false),
            started: Cell::new(false),
            finished: Cell::new(false),
            answered: Cell::new(false),
            syncing: Cell::new(false),
            notice: RefCell::new(None),
            opened: RefCell::new(String::new()),
        }
    }

    /// Runs `action` on the session, making it first if it is not made.
    fn with_session<T>(&self, action: impl FnOnce(&mut Session, &mut FileStore) -> T) -> T {
        let mut store = self.store.borrow_mut();
        let mut slot = self.session.borrow_mut();
        let session = slot.get_or_insert_with(|| {
            Session::new(
                self.plan.rules,
                check_available(InstallSource::Unknown),
                current_version(),
                &mut *store,
            )
        });
        action(session, &mut store)
    }

    /// The version the notice shows, if the session is made and one does.
    fn notice(&self) -> Option<Version> {
        self.session.borrow().as_ref().and_then(Session::notice)
    }

    fn enabled(&self) -> bool {
        self.session.borrow().as_ref().is_some_and(Session::enabled)
    }

    fn now(&self) -> i64 {
        self.clock.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| {
                    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
                })
        })
    }
}

impl Shell {
    /// The first table or screen was drawn: read the store and start the
    /// check if it is on and due. Runs once.
    pub(super) fn update_page_shown(self: &Rc<Self>) {
        let state = &self.update;
        if state.decided.replace(true) {
            return;
        }
        let now = state.now();
        let start = state.with_session(|session, store| session.page_shown(now, store));
        self.sync_update_check();
        if let Some(generation) = start {
            self.start_update_check(generation);
        }
    }

    /// Sends the one request on the main loop and hands its answer to the
    /// session.
    fn start_update_check(self: &Rc<Self>, generation: u32) {
        let Some(endpoint) = self.update.plan.endpoint.clone() else {
            return;
        };
        self.update.started.set(true);
        self.update.finished.set(false);
        let connection = endpoint.connection();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let deadline = Duration::from_secs(update::TIMEOUT_SECONDS.into());
            let body = glib::future_with_timeout(deadline, fetch(connection))
                .await
                .ok()
                .flatten();
            if let Some(shell) = weak.upgrade() {
                shell.update_finished(body.as_deref(), generation);
            }
        });
    }

    fn update_finished(self: &Rc<Self>, body: Option<&[u8]>, generation: u32) {
        self.update.answered.set(body.is_some());
        self.update.finished.set(true);
        self.update
            .with_session(|session, _| session.finished(body, generation));
        self.show_update_notice();
    }

    /// Shows the notice for the version found, or hides it.
    fn show_update_notice(self: &Rc<Self>) {
        let found = self.update.notice();
        let bar = self.update.notice.borrow().clone();
        match (found, bar) {
            (Some(version), Some(bar)) => bar.show(version),
            (Some(version), None) => {
                let Some(chrome) = self.chrome() else {
                    return;
                };
                let bar = Rc::new(NoticeBar::new());
                let weak = Rc::downgrade(self);
                bar.open.connect_clicked(move |_| {
                    if let Some(shell) = weak.upgrade() {
                        shell.open_release_page();
                    }
                });
                let weak = Rc::downgrade(self);
                bar.dismiss.connect_clicked(move |_| {
                    if let Some(shell) = weak.upgrade() {
                        shell.update.with_session(Session::dismiss);
                        shell.show_update_notice();
                    }
                });
                chrome
                    .root
                    .insert_child_after(&bar.root, Some(&chrome.progress));
                bar.show(version);
                *self.update.notice.borrow_mut() = Some(bar);
            }
            (None, Some(bar)) => bar.root.set_visible(false),
            (None, None) => {}
        }
    }

    /// Opens the page built from the version found; a test mode keeps the
    /// address instead.
    fn open_release_page(&self) {
        let Some(url) = self.update.notice().and_then(|version| {
            self.update
                .with_session(|session, _| session.release_page(version))
        }) else {
            return;
        };
        if self.update.test_mode {
            *self.update.opened.borrow_mut() = url;
            return;
        }
        let window = self.window.borrow().clone();
        gtk4::UriLauncher::new(&url).launch(window.as_ref(), None::<&gio::Cancellable>, |_| {});
    }

    /// Wires the panel's tick box when the panel is built, reading the
    /// store if the first screen has not been drawn yet.
    pub(super) fn wire_update_check(self: &Rc<Self>, panel: &SettingsPanel) {
        self.update.with_session(|_, _| ());
        let weak = Rc::downgrade(self);
        panel.update_check.connect_toggled(move |button| {
            if let Some(shell) = weak.upgrade() {
                shell.update_toggled(button.is_active());
            }
        });
        self.sync_update_check();
    }

    /// Sets the tick box to the choice the session holds.
    fn sync_update_check(&self) {
        let panel = self.settings.panel.borrow().clone();
        if let Some(panel) = panel {
            self.update.syncing.set(true);
            panel.update_check.set_active(self.update.enabled());
            self.update.syncing.set(false);
        }
    }

    fn update_toggled(self: &Rc<Self>, enabled: bool) {
        let state = &self.update;
        if state.syncing.get() {
            return;
        }
        let now = state.now();
        let start = state.with_session(|session, store| session.set_enabled(enabled, now, store));
        self.sync_update_check();
        self.show_update_notice();
        if let Some(generation) = start {
            self.start_update_check(generation);
        }
    }

    /// The notice's words again in the language shown now.
    pub(super) fn relabel_update_notice(&self) {
        let found = self.update.notice();
        if let (Some(version), Some(bar)) = (found, self.update.notice.borrow().as_ref()) {
            bar.show(version);
        }
    }

    /// The test commands of this file. Returns `false` for a verb it does
    /// not know.
    pub(super) fn run_update_test_command(self: &Rc<Self>, verb: &str, argument: &str) -> bool {
        match verb {
            "update" => self.print_update_report(verb),
            // A click on the notice's buttons or the panel's tick box.
            "update-click" => {
                let bar = self
                    .update
                    .notice
                    .borrow()
                    .clone()
                    .filter(|bar| bar.root.is_visible());
                let panel = self.settings.panel.borrow().clone();
                match (argument, bar, panel) {
                    ("open", Some(bar), _) => bar.open.emit_clicked(),
                    ("dismiss", Some(bar), _) => bar.dismiss.emit_clicked(),
                    ("check", _, Some(panel)) => {
                        panel
                            .update_check
                            .set_active(!panel.update_check.is_active());
                    }
                    _ => {
                        self.fail(&format!("there is no update button {argument}"));
                        return true;
                    }
                }
                self.print_update_report(verb);
            }
            _ => return false,
        }
        true
    }

    /// The update test's report: what the check did and what the window
    /// shows.
    fn print_update_report(&self, reply: &str) {
        let state = &self.update;
        let notice = state.notice();
        let bar = state.notice.borrow().clone();
        let bar_visible = bar.as_ref().is_some_and(|bar| bar.root.is_visible());
        let button_visible = |pick: fn(&NoticeBar) -> &gtk4::Button| {
            bar.as_ref()
                .is_some_and(|bar| bar_visible && pick(bar).is_visible())
        };
        let panel = self.settings.panel.borrow().clone();
        let check_box = panel.as_ref().map_or("none", |panel| {
            if panel.update_check.is_active() {
                "on"
            } else {
                "off"
            }
        });
        let (check_label, note) = panel
            .as_ref()
            .map_or((String::new(), String::new()), |panel| {
                (
                    panel.update_check_label.text().to_string(),
                    panel.update_note.text().to_string(),
                )
            });
        println!(
            "{{\"schema\":\"leanrows.gtk-update\",\"version\":1,\"reply\":\"{}\",\"decided\":{},\"started\":{},\"finished\":{},\"answered\":{},\"enabled\":{},\"notice\":\"{}\",\"notice_visible\":{bar_visible},\"notice_text\":\"{}\",\"open_visible\":{},\"dismiss_visible\":{},\"check_box\":\"{check_box}\",\"check_label\":\"{}\",\"note\":\"{}\",\"opened\":\"{}\"}}",
            escape_json(reply),
            state.decided.get(),
            state.started.get(),
            state.finished.get(),
            state.answered.get(),
            state.enabled(),
            notice
                .map(|version| version.to_string())
                .unwrap_or_default(),
            escape_json(
                &bar.as_ref()
                    .filter(|_| bar_visible)
                    .map(|bar| bar.text.text().to_string())
                    .unwrap_or_default()
            ),
            button_visible(|bar| &bar.open),
            button_visible(|bar| &bar.dismiss),
            escape_json(&check_label),
            escape_json(&note),
            escape_json(&state.opened.borrow()),
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
}

/// The one request: connect (TLS and the system proxy for GitHub, plain
/// HTTP and no proxy for the test server), send the GET, read until the
/// server closes, and keep the body only of a whole `200` answer. Dropping
/// the future at the deadline cancels the request.
async fn fetch(connection: Connection) -> Option<Vec<u8>> {
    let client = gio::SocketClient::new();
    client.set_tls(connection.tls);
    client.set_enable_proxy(connection.proxy);
    if connection.tls {
        // The answer's length is checked, so a server that closes without
        // TLS's close message, as many HTTPS servers do, still gives it.
        client.connect_event(|_, event, _, stream| {
            if event == gio::SocketClientEvent::TlsHandshaking
                && let Some(tls) =
                    stream.and_then(|stream| stream.downcast_ref::<gio::TlsConnection>())
            {
                tls.set_require_close_notify(false);
            }
        });
    }
    let stream = client
        .connect_to_host_future(&connection.host, connection.port)
        .await
        .ok()?;
    let request = request_text(&connection).into_bytes();
    match stream
        .output_stream()
        .write_all_future(request, glib::Priority::DEFAULT)
        .await
    {
        Ok((_, _, None)) => {}
        _ => return None,
    }
    let input = stream.input_stream();
    let mut answer = Vec::new();
    loop {
        let bytes = input
            .read_bytes_future(READ_SIZE, glib::Priority::DEFAULT)
            .await
            .ok()?;
        if bytes.is_empty() {
            break;
        }
        answer.extend_from_slice(&bytes);
        if answer.len() > READ_LIMIT {
            return None;
        }
    }
    answer_body(&answer)
}
