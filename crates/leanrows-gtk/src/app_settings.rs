//! Themes, the settings panel and the interface language for the GTK
//! window, and their test-mode commands. A child of `app`, so it shares the
//! shell's state.
//!
//! The choices are saved in `settings.ini` under the user's configuration
//! folder (see `settings_file`). The language is chosen before the window
//! makes any word; a later choice writes every word again at once.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib, graphene};
use leanrows_shell::chrome::{event_chrome, file_meta_text};
use leanrows_shell::localization::{LanguageSetting, current, fill, set_current, strings};
use leanrows_shell::status::worker_status;
use leanrows_shell::themes::{
    ThemeMode, select_effective_theme, theme_accessible_name, theme_tooltip,
};

use super::{Shell, TabDoc, Waiting};
use crate::chrome::TabChrome;
use crate::grid_widget::settings_high_contrast;
use crate::keys::Command;
use crate::settings_file::{ReaderSettings, SETTINGS_FILE, SETTINGS_FOLDER};
use crate::settings_panel::{LANGUAGE_ACTION, SettingsPanel, THEME_ACTION};
use crate::smoke::escape_json;
use crate::theme_css::{desktop_is_dark, painted_colors, prefers_dark, theme_css};

/// The settings part of the shell's state.
pub(super) struct SettingsState {
    /// The reader's choices as saved.
    pub chosen: Cell<ReaderSettings>,
    /// The system's language, as `GLib` names it (`ja_JP.UTF-8`, `C`).
    pub system_tag: String,
    /// The panel, once it was first opened.
    pub panel: RefCell<Option<Rc<SettingsPanel>>>,
    pub open: Cell<bool>,
    /// Where the focus goes back to when the panel closes.
    pub return_focus: RefCell<Option<gtk4::Widget>>,
    /// The chosen theme's colours, while a theme paints its own.
    pub provider: RefCell<Option<gtk4::CssProvider>>,
    /// The desktop's dark preference, kept while a theme sets GTK's own.
    pub desktop_dark: Cell<Option<bool>>,
}

impl SettingsState {
    /// Reads the saved choices and shows the language they ask for. Runs
    /// before the window makes any word, the welcome tab's included.
    pub fn load() -> Self {
        let chosen = std::fs::read_to_string(settings_path())
            .map(|text| ReaderSettings::parse(&text))
            .unwrap_or_default();
        let system_tag = glib::language_names()
            .first()
            .map(ToString::to_string)
            .unwrap_or_default();
        set_current(chosen.language.resolve(&system_tag));
        Self {
            chosen: Cell::new(chosen),
            system_tag,
            panel: RefCell::new(None),
            open: Cell::new(false),
            return_focus: RefCell::new(None),
            provider: RefCell::new(None),
            desktop_dark: Cell::new(None),
        }
    }
}

/// `$XDG_CONFIG_HOME/leanrows/settings.ini`, or `~/.config/...` when it is
/// unset, empty or relative, as `GLib` reads it.
fn settings_path() -> PathBuf {
    glib::user_config_dir()
        .join(SETTINGS_FOLDER)
        .join(SETTINGS_FILE)
}

/// Writes `chosen` into the settings file, keeping every other line. A
/// file that exists but cannot be read is left alone, so its other groups
/// are never lost.
fn save(chosen: ReaderSettings) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt as _;
    let path = settings_path();
    if let Some(folder) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(|error| error.to_string())?;
    }
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.to_string()),
    };
    glib::file_set_contents(&path, chosen.write_into(&existing).as_bytes())
        .map_err(|error| error.to_string())
}

impl Shell {
    /// The window's `theme` and `language` actions, which the panel's
    /// choices are bound to, the theme and settings buttons, and the
    /// desktop settings the theme follows.
    pub(super) fn install_settings(self: &Rc<Self>, window: &gtk4::ApplicationWindow) {
        let chosen = self.settings.chosen.get();
        let theme = gio::SimpleAction::new_stateful(
            THEME_ACTION,
            Some(glib::VariantTy::STRING),
            &chosen.theme.name().to_variant(),
        );
        let weak = Rc::downgrade(self);
        theme.connect_change_state(move |action, value| {
            let Some(mode) = value
                .and_then(glib::Variant::str)
                .and_then(ThemeMode::parse)
            else {
                return;
            };
            action.set_state(&mode.name().to_variant());
            if let Some(shell) = weak.upgrade() {
                shell.choose_theme(mode);
            }
        });
        window.add_action(&theme);
        let language = gio::SimpleAction::new_stateful(
            LANGUAGE_ACTION,
            Some(glib::VariantTy::STRING),
            &chosen.language.name().to_variant(),
        );
        let weak = Rc::downgrade(self);
        language.connect_change_state(move |action, value| {
            let Some(name) = value.and_then(glib::Variant::str) else {
                return;
            };
            let setting = LanguageSetting::parse(name);
            action.set_state(&setting.name().to_variant());
            if let Some(shell) = weak.upgrade() {
                shell.choose_language(setting);
            }
        });
        window.add_action(&language);

        if let Some(chrome) = self.chrome() {
            let weak = Rc::downgrade(self);
            chrome.theme.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.run_settings_command(Command::ChangeTheme);
                }
            });
            let weak = Rc::downgrade(self);
            chrome.settings.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.run_settings_command(Command::Settings);
                }
            });
            chrome
                .settings
                .update_state(&[gtk4::accessible::State::Expanded(Some(false))]);
        }
        if let Some(settings) = gtk4::Settings::default() {
            for property in ["gtk-theme-name", "gtk-interface-contrast"] {
                if settings.find_property(property).is_none() {
                    continue;
                }
                let weak = Rc::downgrade(self);
                settings.connect_notify_local(Some(property), move |_, _| {
                    if let Some(shell) = weak.upgrade() {
                        shell.apply_theme();
                    }
                });
            }
            let weak = Rc::downgrade(self);
            settings.connect_notify_local(
                Some("gtk-application-prefer-dark-theme"),
                move |settings, _| {
                    if let Some(shell) = weak.upgrade() {
                        shell.follow_desktop_dark(settings);
                    }
                },
            );
        }
        if let Some(grid) = self.grid() {
            grid.set_zoom(chosen.zoom);
        }
        self.apply_theme();
    }

    /// The theme and settings shortcuts and buttons.
    pub(super) fn run_settings_command(self: &Rc<Self>, command: Command) {
        match command {
            Command::ChangeTheme => {
                let next = self.settings.chosen.get().theme.next();
                self.change_action_state(THEME_ACTION, next.name());
            }
            Command::Settings => {
                if self.settings.open.get() {
                    self.close_settings();
                } else {
                    self.open_settings();
                }
            }
            _ => {}
        }
    }

    /// Sets a window action's state, as a click on the panel's choice does.
    fn change_action_state(&self, action: &str, name: &str) {
        let action = self
            .window
            .borrow()
            .as_ref()
            .and_then(|window| window.lookup_action(action));
        if let Some(action) = action {
            action.change_state(&name.to_variant());
        }
    }

    fn choose_theme(&self, mode: ThemeMode) {
        let mut chosen = self.settings.chosen.get();
        if chosen.theme == mode {
            return;
        }
        chosen.theme = mode;
        self.settings.chosen.set(chosen);
        self.apply_theme();
        if let Err(error) = save(chosen) {
            self.set_status(&fill(strings().status_theme_failed, &[("error", &error)]));
        }
    }

    fn choose_language(&self, setting: LanguageSetting) {
        let mut chosen = self.settings.chosen.get();
        if chosen.language == setting {
            return;
        }
        chosen.language = setting;
        self.settings.chosen.set(chosen);
        set_current(setting.resolve(&self.settings.system_tag));
        self.relabel();
        if save(chosen).is_err() {
            self.set_status(strings().status_language_failed);
        }
    }

    /// Keeps the rows' zoom for the next launch and shows it in the panel.
    pub(super) fn remember_zoom(&self, zoom: u32) {
        if let Some(panel) = self.settings.panel.borrow().as_ref() {
            panel.show_zoom(zoom);
        }
        let mut chosen = self.settings.chosen.get();
        if chosen.zoom == zoom {
            return;
        }
        chosen.zoom = zoom;
        self.settings.chosen.set(chosen);
        if let Err(error) = save(chosen) {
            self.set_status(&fill(strings().status_zoom_failed, &[("error", &error)]));
        }
    }

    /// Paints the chosen theme: its colours on top of GTK's theme, and GTK's
    /// own dark controls for the dark themes. System, and any theme while
    /// high contrast is on, leave the desktop's theme alone.
    fn apply_theme(&self) {
        let preference = self.settings.chosen.get().theme;
        let settings = gtk4::Settings::default();
        let high_contrast = settings.as_ref().is_some_and(settings_high_contrast);
        match painted_colors(preference, high_contrast) {
            Some(colors) => {
                let mut slot = self.settings.provider.borrow_mut();
                let provider = slot.get_or_insert_with(|| {
                    let provider = gtk4::CssProvider::new();
                    if let Some(display) = gdk::Display::default() {
                        gtk4::style_context_add_provider_for_display(
                            &display,
                            &provider,
                            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
                        );
                    }
                    provider
                });
                provider.load_from_string(&theme_css(colors));
            }
            None => {
                if let (Some(provider), Some(display)) = (
                    self.settings.provider.borrow_mut().take(),
                    gdk::Display::default(),
                ) {
                    gtk4::style_context_remove_provider_for_display(&display, &provider);
                }
            }
        }
        if let Some(settings) = settings {
            match prefers_dark(preference, high_contrast) {
                Some(wanted) => {
                    let now = settings.is_gtk_application_prefer_dark_theme();
                    if self.settings.desktop_dark.get().is_none() {
                        self.settings.desktop_dark.set(Some(now));
                    }
                    if now != wanted {
                        settings.set_gtk_application_prefer_dark_theme(wanted);
                    }
                }
                None => {
                    if let Some(desktop) = self.settings.desktop_dark.take() {
                        settings.set_gtk_application_prefer_dark_theme(desktop);
                    }
                }
            }
        }
        self.show_theme_name();
    }

    /// The desktop changed its dark preference: while a theme sets GTK's
    /// own, keep the desktop's for later and put the theme's back.
    fn follow_desktop_dark(&self, settings: &gtk4::Settings) {
        let preference = self.settings.chosen.get().theme;
        let now = settings.is_gtk_application_prefer_dark_theme();
        if let Some(wanted) = prefers_dark(preference, settings_high_contrast(settings))
            && now != wanted
        {
            self.settings.desktop_dark.set(Some(now));
            settings.set_gtk_application_prefer_dark_theme(wanted);
        }
        self.show_theme_name();
    }

    /// The theme button's dot, name, tooltip and screen reader name. Under
    /// the desktop's high contrast the name says so, as Windows does.
    fn show_theme_name(&self) {
        let Some(chrome) = self.chrome() else {
            return;
        };
        let preference = self.settings.chosen.get().theme;
        let settings = gtk4::Settings::default();
        let high_contrast = settings.as_ref().is_some_and(settings_high_contrast);
        let desktop_dark = settings.is_some_and(|settings| {
            let prefers = self
                .settings
                .desktop_dark
                .get()
                .unwrap_or_else(|| settings.is_gtk_application_prefer_dark_theme());
            desktop_is_dark(settings.gtk_theme_name().as_deref(), prefers)
        });
        let effective = select_effective_theme(preference, Some(high_contrast), Some(desktop_dark));
        chrome.show_theme(
            preference,
            &theme_tooltip(preference, effective),
            &theme_accessible_name(preference, effective),
        );
    }

    /// Writes every word the window shows in the language shown now: the
    /// chrome, each tab's own text, the strip, the Go to row box, the theme
    /// button and the panel. Menus are made when they open, so they follow
    /// on their own.
    fn relabel(&self) {
        let Some(chrome) = self.chrome() else {
            return;
        };
        chrome.relabel();
        {
            let mut tabs = self.tabs.borrow_mut();
            let ids: Vec<_> = tabs.iter().map(|tab| tab.id).collect();
            for id in ids {
                if let Some(tab) = tabs.get_mut(id) {
                    relabel_tab(tab);
                }
            }
        }
        // Make the strip's tabs again: their close buttons carry words.
        self.strip.borrow_mut().clear();
        self.sync_tab_strip();
        chrome.show(&self.tabs.borrow().active().chrome);
        if let Some(goto) = self.goto.borrow().as_ref() {
            goto.relabel();
        }
        if let Some(panel) = self.settings.panel.borrow().as_ref() {
            panel.relabel();
        }
        self.relabel_update_notice();
        self.show_theme_name();
        if let Some(grid) = self.grid() {
            grid.queue_draw();
        }
    }

    /// Shows the panel beside the rows, building it the first time, and
    /// moves the focus to the chosen theme.
    fn open_settings(self: &Rc<Self>) {
        let Some(chrome) = self.chrome() else {
            return;
        };
        let panel = self.settings_panel(&chrome);
        let focus = self.window.borrow().as_ref().and_then(GtkWindowExt::focus);
        *self.settings.return_focus.borrow_mut() = focus;
        self.settings.open.set(true);
        panel.root.set_visible(true);
        chrome
            .settings
            .update_state(&[gtk4::accessible::State::Expanded(Some(true))]);
        panel
            .theme_choice(self.settings.chosen.get().theme)
            .grab_focus();
    }

    /// Hides the panel and gives the focus back.
    fn close_settings(&self) {
        let (Some(chrome), Some(panel)) = (self.chrome(), self.settings.panel.borrow().clone())
        else {
            return;
        };
        if !self.settings.open.replace(false) {
            return;
        }
        panel.root.set_visible(false);
        chrome
            .settings
            .update_state(&[gtk4::accessible::State::Expanded(Some(false))]);
        let back = self.settings.return_focus.borrow_mut().take();
        match back {
            Some(widget) if widget.is_drawable() && widget.is_focusable() => {
                widget.grab_focus();
            }
            _ => {
                chrome.settings.grab_focus();
            }
        }
    }

    /// The panel, built and placed beside the rows the first time.
    pub(super) fn settings_panel(
        self: &Rc<Self>,
        chrome: &crate::chrome::Chrome,
    ) -> Rc<SettingsPanel> {
        if let Some(panel) = self.settings.panel.borrow().as_ref() {
            return Rc::clone(panel);
        }
        let panel = Rc::new(SettingsPanel::new());
        let weak = Rc::downgrade(self);
        panel.close.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.close_settings();
            }
        });
        for (button, command) in [
            (&panel.zoom_out, Command::ZoomOut),
            (&panel.zoom_in, Command::ZoomIn),
            (&panel.zoom_reset, Command::ZoomReset),
        ] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.run_command(command);
                }
            });
        }
        // Esc closes the panel when the focus is in it.
        let keys = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if key == gdk::Key::Escape
                && modifiers.is_empty()
                && let Some(shell) = weak.upgrade()
            {
                shell.close_settings();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        panel.root.add_controller(keys);
        if let Some(grid) = self.grid() {
            panel.show_zoom(grid.zoom());
        }
        chrome.body.append(&panel.root);
        *self.settings.panel.borrow_mut() = Some(Rc::clone(&panel));
        self.wire_places(&panel);
        self.wire_update_check(&panel);
        panel
    }

    /// The test commands of this file. Returns `false` for a verb it does
    /// not know.
    pub(super) fn run_settings_test_command(self: &Rc<Self>, verb: &str, argument: &str) -> bool {
        match verb {
            "settings" => self.wait_for(Waiting::SettingsReport(String::from(verb))),
            "labels" => self.print_labels_report(),
            "label-widths" => self.print_label_widths(),
            // A click on one of the panel's choices: `choose theme dusk`.
            "choose" => {
                let (kind, name) = argument.split_once(' ').unwrap_or((argument, ""));
                let panel = self.settings.panel.borrow().clone();
                let button = panel.and_then(|panel| match kind {
                    "theme" => ThemeMode::parse(name).map(|mode| panel.theme_choice(mode).clone()),
                    "language" => Some(panel.language_choice(LanguageSetting::parse(name)).clone()),
                    _ => None,
                });
                match button {
                    Some(button) => {
                        button.activate();
                        self.wait_for(Waiting::SettingsReport(String::from(verb)));
                    }
                    None => self.fail(&format!("the open panel has no choice {argument}")),
                }
            }
            // A click on a button: the theme or settings button, or the
            // panel's close and zoom buttons.
            "click" => {
                let chrome = self.chrome();
                let panel = self.settings.panel.borrow().clone();
                let button = match (argument, chrome, panel) {
                    ("theme", Some(chrome), _) => Some(chrome.theme.clone()),
                    ("settings", Some(chrome), _) => Some(chrome.settings.clone()),
                    ("settings-close", _, Some(panel)) => Some(panel.close.clone()),
                    ("zoom-in", _, Some(panel)) => Some(panel.zoom_in.clone()),
                    ("zoom-out", _, Some(panel)) => Some(panel.zoom_out.clone()),
                    ("zoom-reset", _, Some(panel)) => Some(panel.zoom_reset.clone()),
                    _ => None,
                };
                match button {
                    Some(button) => {
                        button.emit_clicked();
                        self.wait_for(Waiting::SettingsReport(String::from(verb)));
                    }
                    None => self.fail(&format!("there is no button {argument}")),
                }
            }
            // The desktop changes GTK's dark preference, as a settings
            // portal or XSETTINGS change does: `desktop-dark true`.
            "desktop-dark" => {
                if let Some(settings) = gtk4::Settings::default() {
                    settings.set_gtk_application_prefer_dark_theme(argument == "true");
                }
                self.wait_for(Waiting::SettingsReport(String::from(verb)));
            }
            _ => return false,
        }
        true
    }

    /// The settings test's report: the choices, what the window paints, and
    /// the saved file.
    pub(super) fn print_settings_report(&self, reply: &str) {
        let (Some(grid), Some(chrome), Some(window)) =
            (self.grid(), self.chrome(), self.window.borrow().clone())
        else {
            return;
        };
        let chosen = self.settings.chosen.get();
        let settings = gtk4::Settings::default();
        let high_contrast = settings.as_ref().is_some_and(settings_high_contrast);
        let prefer_dark = settings
            .as_ref()
            .is_some_and(gtk4::Settings::is_gtk_application_prefer_dark_theme);
        let path = settings_path();
        let file = std::fs::read_to_string(&path).unwrap_or_default();
        let panel = self.settings.panel.borrow().clone();
        let (theme_radio, language_radio, shortcut_rows, zoom_value) = panel.as_ref().map_or_else(
            || (String::new(), String::new(), 0, String::new()),
            |panel| {
                let theme = ThemeMode::ALL
                    .into_iter()
                    .find(|mode| panel.theme_choice(*mode).is_active())
                    .map_or("", ThemeMode::name);
                let language = LanguageSetting::ALL
                    .into_iter()
                    .find(|setting| panel.language_choice(*setting).is_active())
                    .map_or("", LanguageSetting::name);
                let mut rows = 0;
                while panel.shortcuts.row_at_index(rows).is_some() {
                    rows += 1;
                }
                (
                    theme.to_owned(),
                    language.to_owned(),
                    rows,
                    panel.zoom_value.text().to_string(),
                )
            },
        );
        let pixel = |widget: &gtk4::Widget| sample(widget, &window).unwrap_or_default();
        let grid_color = grid.color();
        println!(
            "{{\"schema\":\"leanrows.gtk-settings\",\"version\":1,\"reply\":\"{}\",\"language\":\"{}\",\"language_setting\":\"{}\",\"system_tag\":\"{}\",\"theme\":\"{}\",\"high_contrast\":{high_contrast},\"painted\":{},\"prefer_dark\":{prefer_dark},\"zoom\":{},\"grid_zoom\":{},\"settings_path\":\"{}\",\"settings_file\":\"{}\",\"panel_built\":{},\"panel_open\":{},\"panel_visible\":{},\"focus\":\"{}\",\"theme_label\":\"{}\",\"theme_tooltip\":\"{}\",\"swatch\":\"{}\",\"settings_tooltip\":\"{}\",\"theme_radio\":\"{theme_radio}\",\"language_radio\":\"{language_radio}\",\"shortcut_rows\":{shortcut_rows},\"zoom_value\":\"{}\",\"toolbar_pixel\":\"{}\",\"status_pixel\":\"{}\",\"empty_pixel\":\"{}\",\"grid_color\":\"{}\",\"status\":\"{}\"}}",
            escape_json(reply),
            current().tag(),
            chosen.language.name(),
            escape_json(&self.settings.system_tag),
            chosen.theme.name(),
            self.settings.provider.borrow().is_some(),
            chosen.zoom,
            grid.zoom(),
            escape_json(&path.display().to_string()),
            escape_json(&file),
            panel.is_some(),
            self.settings.open.get(),
            panel.as_ref().is_some_and(|panel| panel.root.is_drawable()),
            self.settings_focus_name(),
            escape_json(&chrome.theme_label.text()),
            escape_json(&chrome.theme.tooltip_text().unwrap_or_default()),
            chrome
                .theme_swatch
                .css_classes()
                .iter()
                .find(|class| class.starts_with("lr-swatch-"))
                .map_or("", |class| class.as_str()),
            escape_json(&chrome.settings.tooltip_text().unwrap_or_default()),
            escape_json(&zoom_value),
            pixel(chrome.toolbar.upcast_ref()),
            pixel(chrome.status.upcast_ref()),
            pixel(chrome.empty.upcast_ref()),
            hex(grid_color.red(), grid_color.green(), grid_color.blue()),
            escape_json(&chrome.status.text()),
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// The focused widget, by the panel's names where it is in the panel.
    fn settings_focus_name(&self) -> String {
        let focus = self.window.borrow().as_ref().and_then(GtkWindowExt::focus);
        if let (Some(focus), Some(panel)) = (&focus, self.settings.panel.borrow().as_ref()) {
            for mode in ThemeMode::ALL {
                if focus.is_ancestor(panel.theme_choice(mode))
                    || focus == panel.theme_choice(mode).upcast_ref::<gtk4::Widget>()
                {
                    return format!("theme:{}", mode.name());
                }
            }
            if focus.is_ancestor(&panel.root) {
                return String::from("panel");
            }
        }
        if let (Some(focus), Some(chrome)) = (&focus, self.chrome()) {
            if focus == chrome.settings.upcast_ref::<gtk4::Widget>() {
                return String::from("settings");
            }
            if focus == chrome.theme.upcast_ref::<gtk4::Widget>() {
                return String::from("theme");
            }
        }
        self.focus_name().to_owned()
    }

    /// Every word the window shows, in tree order: each label's text and
    /// each widget's tooltip. A language switch must give the same list as
    /// a launch in that language.
    fn print_labels_report(&self) {
        let Some(window) = self.window.borrow().clone() else {
            return;
        };
        let mut words = Vec::new();
        collect_words(window.upcast_ref(), &mut words);
        let list: Vec<String> = words
            .iter()
            .map(|word| format!("\"{}\"", escape_json(word)))
            .collect();
        println!(
            "{{\"schema\":\"leanrows.gtk-labels\",\"version\":1,\"reply\":\"labels\",\"language\":\"{}\",\"title\":\"{}\",\"words\":[{}]}}",
            current().tag(),
            escape_json(&window.title().unwrap_or_default()),
            list.join(",")
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// The label width check: the window's narrowest width, the settings
    /// panel's width, and for every shown label the width of its text as
    /// Pango lays it out, the width GTK gave it inside its padding, whether
    /// Pango cut it short, the glyphs no font had, and the font families
    /// Pango drew it with.
    fn print_label_widths(&self) {
        let Some(window) = self.window.borrow().clone() else {
            return;
        };
        let Some(root) = window.child() else {
            return;
        };
        let (minimum, _, _, _) = root.measure(gtk4::Orientation::Horizontal, -1);
        let panel_width = self
            .settings
            .panel
            .borrow()
            .as_ref()
            .filter(|panel| panel.root.is_visible())
            .map_or(0, |panel| panel.root.width());
        let mut labels = Vec::new();
        collect_labels(&root, &mut labels);
        let entries: Vec<String> = labels
            .iter()
            .map(|label| {
                let layout = label.layout();
                // The text's own width: `measure` counts the CSS padding
                // too, which `width` does not.
                let natural = layout.pixel_size().0;
                format!(
                    "{{\"text\":\"{}\",\"natural\":{natural},\"width\":{},\"ellipsized\":{},\"wraps\":{},\"unknown_glyphs\":{},\"families\":\"{}\"}}",
                    escape_json(&label.text()),
                    label.width(),
                    layout.is_ellipsized(),
                    label.wraps(),
                    layout.unknown_glyphs_count(),
                    escape_json(&families(&layout).join(";")),
                )
            })
            .collect();
        println!(
            "{{\"schema\":\"leanrows.gtk-label-widths\",\"version\":1,\"reply\":\"label-widths\",\"language\":\"{}\",\"window_width\":{},\"minimum_width\":{minimum},\"panel_width\":{panel_width},\"labels\":[{}]}}",
            current().tag(),
            root.width(),
            entries.join(",")
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
}

/// A tab's own words again in the language shown now: the welcome text, or
/// the status and size from its latest event.
fn relabel_tab(tab: &mut TabDoc) {
    if tab.is_blank() {
        tab.chrome = TabChrome::welcome();
        return;
    }
    match tab.latest.as_ref() {
        Some(event) => {
            tab.chrome.status = worker_status(event, tab.find.active.as_ref(), tab.hidden);
            tab.chrome.file_meta = file_meta_text(event_chrome(event).source_bytes);
        }
        None => tab.chrome = TabChrome::opening(tab.chrome.file_name.clone()),
    }
}

/// Each label's text and each widget's tooltip under `widget`, in tree
/// order, leaving out what is hidden: a hidden label is written again
/// before it shows.
fn collect_words(widget: &gtk4::Widget, words: &mut Vec<String>) {
    if !widget.is_visible() {
        return;
    }
    if let Some(label) = widget.downcast_ref::<gtk4::Label>() {
        words.push(format!("label:{}", label.text()));
    }
    if let Some(tooltip) = widget.tooltip_text() {
        words.push(format!("tooltip:{tooltip}"));
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        collect_words(&next, words);
        child = next.next_sibling();
    }
}

/// Every shown label with text under `widget`.
fn collect_labels(widget: &gtk4::Widget, labels: &mut Vec<gtk4::Label>) {
    if !widget.is_drawable() {
        return;
    }
    if let Some(label) = widget.downcast_ref::<gtk4::Label>()
        && !label.text().is_empty()
    {
        labels.push(label.clone());
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        collect_labels(&next, labels);
        child = next.next_sibling();
    }
}

/// The font families Pango drew `layout` with, in run order, each once.
fn families(layout: &gtk4::pango::Layout) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut runs = layout.iter();
    loop {
        if let Some(run) = runs.run_readonly() {
            let family = run
                .item()
                .analysis()
                .font()
                .describe()
                .family()
                .map(|name| name.to_string())
                .unwrap_or_default();
            if !names.contains(&family) {
                names.push(family);
            }
        }
        if !runs.next_run() {
            break;
        }
    }
    names
}

/// The colour `widget` draws at its inner top-left corner, as `#rrggbb`.
fn sample(widget: &gtk4::Widget, window: &gtk4::ApplicationWindow) -> Option<String> {
    let (width, height) = (widget.width(), widget.height());
    if width <= 2 || height <= 2 {
        return None;
    }
    let paintable = gtk4::WidgetPaintable::new(Some(widget));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
    let node = snapshot.to_node()?;
    let renderer = window.renderer()?;
    #[allow(clippy::cast_precision_loss)]
    let area = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&area));
    let mut downloader = gdk::TextureDownloader::new(&texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let start = stride * 2 + 2 * 4;
    let pixel = bytes.get(start..start + 3)?;
    Some(format!("#{:02x}{:02x}{:02x}", pixel[0], pixel[1], pixel[2]))
}

/// A colour of 0.0 to 1.0 channels as `#rrggbb`.
fn hex(red: f32, green: f32, blue: f32) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(red), byte(green), byte(blue))
}
