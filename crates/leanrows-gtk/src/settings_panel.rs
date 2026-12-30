//! The settings panel beside the rows, as on Windows: the theme, the rows'
//! zoom, the interface language, every keyboard shortcut, the optional
//! update check, and the version.
//!
//! The theme and language choices are check buttons bound to the window's
//! `win.theme` and `win.language` actions by their saved names, so GTK
//! keeps the chosen one checked however the choice was made. The panel is
//! built the first time it opens.

use gtk4::prelude::*;
use leanrows_shell::localization::{LanguageSetting, current, fill, strings};
use leanrows_shell::shortcuts::SHORTCUTS;
use leanrows_shell::themes::ThemeMode;

/// The panel's width, as the Windows panel's.
pub const PANEL_WIDTH: i32 = 320;

/// The window action that chooses a theme by its saved name.
pub const THEME_ACTION: &str = "theme";

/// The window action that chooses a language by its saved name.
pub const LANGUAGE_ACTION: &str = "language";

/// The panel's widgets.
pub struct SettingsPanel {
    pub root: gtk4::ScrolledWindow,
    pub title: gtk4::Label,
    pub close: gtk4::Button,
    pub theme_heading: gtk4::Label,
    pub themes: [gtk4::CheckButton; 5],
    pub zoom_heading: gtk4::Label,
    pub zoom_out: gtk4::Button,
    pub zoom_value: gtk4::Label,
    pub zoom_in: gtk4::Button,
    pub zoom_reset: gtk4::Button,
    pub language_heading: gtk4::Label,
    pub languages: [gtk4::CheckButton; 5],
    pub shortcuts_heading: gtk4::Label,
    pub shortcuts: gtk4::ListBox,
    pub places_heading: gtk4::Label,
    /// What the app remembers of a file, and where.
    pub places_note: gtk4::Label,
    pub places_forget: gtk4::Button,
    pub updates_heading: gtk4::Label,
    /// The update check's tick box; its words are `update_check_label`,
    /// which wraps inside the panel.
    pub update_check: gtk4::CheckButton,
    pub update_check_label: gtk4::Label,
    /// What the check sends and to whom.
    pub update_note: gtk4::Label,
    pub version: gtk4::Label,
}

impl SettingsPanel {
    /// Builds the panel, its words in the language shown now.
    #[must_use]
    pub fn new() -> Self {
        let title = heading("lr-settings-title");
        let close = gtk4::Button::with_label("\u{00d7}");
        close.add_css_class("flat");
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        title.set_hexpand(true);
        header.append(&title);
        header.append(&close);

        let theme_heading = heading("lr-settings-heading");
        let themes =
            ThemeMode::ALL.map(|mode| choice(&format!("win.{THEME_ACTION}::{}", mode.name())));
        group(&themes);

        let zoom_heading = heading("lr-settings-heading");
        let zoom_out = gtk4::Button::with_label("\u{2212}");
        let zoom_value = gtk4::Label::new(Some("100%"));
        zoom_value.set_width_chars(5);
        let zoom_in = gtk4::Button::with_label("+");
        let zoom_reset = gtk4::Button::new();
        let zoom_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        zoom_row.append(&zoom_out);
        zoom_row.append(&zoom_value);
        zoom_row.append(&zoom_in);
        zoom_row.append(&zoom_reset);

        let language_heading = heading("lr-settings-heading");
        let languages = LanguageSetting::ALL
            .map(|setting| choice(&format!("win.{LANGUAGE_ACTION}::{}", setting.name())));
        group(&languages);

        let shortcuts_heading = heading("lr-settings-heading");
        let shortcuts = gtk4::ListBox::new();
        shortcuts.add_css_class("lr-shortcuts");
        shortcuts.set_selection_mode(gtk4::SelectionMode::None);

        let (places_heading, places_note, places_forget) = places_controls();

        let (updates_heading, update_check, update_check_label, update_note) = update_controls();

        let version = gtk4::Label::new(None);
        version.set_xalign(0.0);
        version.add_css_class("lr-file-meta");

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        content.add_css_class("lr-settings-panel");
        content.append(&header);
        content.append(&theme_heading);
        append_all(&content, themes.iter().map(Cast::upcast_ref));
        content.append(&zoom_heading);
        content.append(&zoom_row);
        content.append(&language_heading);
        append_all(&content, languages.iter().map(Cast::upcast_ref));
        content.append(&shortcuts_heading);
        content.append(&shortcuts);
        append_all(
            &content,
            [
                places_heading.upcast_ref(),
                places_note.upcast_ref(),
                places_forget.upcast_ref(),
                updates_heading.upcast_ref(),
                update_check.upcast_ref(),
                update_note.upcast_ref(),
                version.upcast_ref(),
            ],
        );

        let root = gtk4::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .width_request(PANEL_WIDTH)
            // The panel keeps its width; its wrapped words ask to expand,
            // which would otherwise take a share of the window.
            .hexpand(false)
            .hexpand_set(true)
            .vexpand(true)
            .build();
        root.add_css_class("lr-settings");

        let panel = Self {
            root,
            title,
            close,
            theme_heading,
            themes,
            zoom_heading,
            zoom_out,
            zoom_value,
            zoom_in,
            zoom_reset,
            language_heading,
            languages,
            shortcuts_heading,
            shortcuts,
            places_heading,
            places_note,
            places_forget,
            updates_heading,
            update_check,
            update_check_label,
            update_note,
            version,
        };
        panel.relabel();
        panel
    }

    /// Writes every word of the panel, and its shortcut list, in the
    /// language shown now.
    pub fn relabel(&self) {
        let text = strings();
        self.root
            .update_property(&[gtk4::accessible::Property::Label(text.settings_title)]);
        self.title.set_text(text.settings_title);
        self.close.set_tooltip_text(Some(text.settings_close));
        self.close
            .update_property(&[gtk4::accessible::Property::Label(text.settings_close)]);
        self.theme_heading.set_text(text.settings_theme);
        for (button, mode) in self.themes.iter().zip(ThemeMode::ALL) {
            button.set_label(Some(mode.label()));
        }
        self.zoom_heading.set_text(text.settings_zoom);
        for (button, words) in [
            (&self.zoom_out, text.action_zoom_out),
            (&self.zoom_in, text.action_zoom_in),
        ] {
            button.set_tooltip_text(Some(words));
            button.update_property(&[gtk4::accessible::Property::Label(words)]);
        }
        self.zoom_reset.set_label(text.settings_zoom_reset);
        self.language_heading.set_text(text.settings_language);
        for (button, setting) in self.languages.iter().zip(LanguageSetting::ALL) {
            button.set_label(Some(&setting.label_in(current())));
        }
        self.shortcuts_heading.set_text(text.settings_shortcuts);
        self.shortcuts
            .update_property(&[gtk4::accessible::Property::Label(
                text.settings_shortcut_list,
            )]);
        self.fill_shortcuts();
        self.places_heading.set_text(text.settings_places);
        self.places_note.set_text(text.settings_places_note);
        self.places_forget.set_label(text.settings_places_forget);
        self.updates_heading.set_text(text.settings_updates);
        self.update_check_label.set_text(text.settings_update_check);
        self.update_note.set_text(text.settings_update_note);
        self.version.set_text(&fill(
            text.settings_version,
            &[("version", &env!("CARGO_PKG_VERSION"))],
        ));
    }

    /// Shows the rows' zoom.
    pub fn show_zoom(&self, percent: u32) {
        self.zoom_value.set_text(&format!("{percent}%"));
    }

    /// The choice button for `mode`.
    #[must_use]
    pub fn theme_choice(&self, mode: ThemeMode) -> &gtk4::CheckButton {
        let index = ThemeMode::ALL
            .iter()
            .position(|item| *item == mode)
            .unwrap_or(0);
        &self.themes[index]
    }

    /// The choice button for `setting`.
    #[must_use]
    pub fn language_choice(&self, setting: LanguageSetting) -> &gtk4::CheckButton {
        let index = LanguageSetting::ALL
            .iter()
            .position(|item| *item == setting)
            .unwrap_or(0);
        &self.languages[index]
    }

    /// The shortcut list's rows: a heading where the group changes, then
    /// each shortcut's keys and what it does.
    fn fill_shortcuts(&self) {
        self.shortcuts.remove_all();
        let text = strings();
        let mut group = "";
        for shortcut in SHORTCUTS {
            let name = shortcut.group(text);
            if name != group {
                group = name;
                let heading = gtk4::Label::new(Some(name));
                heading.set_xalign(0.0);
                heading.add_css_class("lr-shortcut-group");
                let row = gtk4::ListBoxRow::builder()
                    .child(&heading)
                    .activatable(false)
                    .selectable(false)
                    .build();
                self.shortcuts.append(&row);
            }
            let keys = gtk4::Label::new(Some(shortcut.keys(text)));
            keys.add_css_class("lr-keys");
            keys.set_xalign(0.0);
            keys.set_width_chars(12);
            let action = gtk4::Label::new(Some(shortcut.action(text)));
            action.set_xalign(0.0);
            action.set_wrap(true);
            action.set_hexpand(true);
            let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            line.append(&keys);
            line.append(&action);
            let row = gtk4::ListBoxRow::builder()
                .child(&line)
                .activatable(false)
                .selectable(false)
                .build();
            self.shortcuts.append(&row);
        }
    }
}

/// The remembered places' heading, explanation and button.
fn places_controls() -> (gtk4::Label, gtk4::Label, gtk4::Button) {
    let places_heading = heading("lr-settings-heading");
    let places_note = note();
    let places_forget = gtk4::Button::new();
    places_forget.set_halign(gtk4::Align::Start);
    places_forget.update_relation(&[gtk4::accessible::Relation::DescribedBy(&[
        places_note.upcast_ref()
    ])]);
    (places_heading, places_note, places_forget)
}

/// The update check's heading, tick box, its words and its explanation.
fn update_controls() -> (gtk4::Label, gtk4::CheckButton, gtk4::Label, gtk4::Label) {
    let updates_heading = heading("lr-settings-heading");
    let update_check_label = gtk4::Label::new(None);
    update_check_label.set_xalign(0.0);
    update_check_label.set_wrap(true);
    update_check_label.set_hexpand(true);
    let update_check = gtk4::CheckButton::new();
    update_check.set_child(Some(&update_check_label));
    let update_note = note();
    update_check.update_relation(&[
        gtk4::accessible::Relation::LabelledBy(&[update_check_label.upcast_ref()]),
        gtk4::accessible::Relation::DescribedBy(&[update_note.upcast_ref()]),
    ]);
    (
        updates_heading,
        update_check,
        update_check_label,
        update_note,
    )
}

/// A small wrapped explanation.
fn note() -> gtk4::Label {
    let note = gtk4::Label::new(None);
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("lr-file-meta");
    note
}

fn append_all<'a>(content: &gtk4::Box, widgets: impl IntoIterator<Item = &'a gtk4::Widget>) {
    for widget in widgets {
        content.append(widget);
    }
}

fn heading(class: &str) -> gtk4::Label {
    let label = gtk4::Label::new(None);
    label.add_css_class(class);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

/// A choice bound to a window action and its target, written
/// `win.action::target` as GTK's detailed action names.
fn choice(detailed: &str) -> gtk4::CheckButton {
    let button = gtk4::CheckButton::new();
    button.set_detailed_action_name(detailed);
    if let Some(label) = button.child() {
        label.set_hexpand(true);
    }
    button
}

/// Draws a set of choices as radio buttons; the bound action, not the
/// group, decides which is checked.
fn group(buttons: &[gtk4::CheckButton]) {
    if let Some((first, rest)) = buttons.split_first() {
        for button in rest {
            button.set_group(Some(first));
        }
    }
}
