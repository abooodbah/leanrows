//! The window's chrome around the grid: the toolbar with the Find box, the
//! theme and settings buttons and the More menu button, the progress rule,
//! the tab strip, the empty state and the status strip, and the Go to row
//! box.
//!
//! The words come from the shared interface strings; nothing here is new
//! text. The tab strip is a `GtkNotebook` whose pages are empty: the one
//! grid below it shows the active tab, as on Windows, and the notebook only
//! gives each open file a tab that screen readers and the keyboard know.

use std::rc::Rc;

use gtk4::prelude::*;
use leanrows_shell::chrome::EmptyKind;
use leanrows_shell::localization::{fill, strings};
use leanrows_shell::tabs::TabId;
use leanrows_shell::themes::ThemeMode;

use crate::find_input::{gtk_mnemonic, plain_label};
use crate::grid_widget::GridView;
use crate::icons::{FIND_NEXT_ICON, FIND_PREVIOUS_ICON, MORE_ICON, SETTINGS_ICON, TAB_CLOSE_ICON};
use crate::theme_css::{swatch_class, swatch_css};

/// The settings shortcut the settings button's tooltip names.
pub const SETTINGS_SHORTCUT: &str = "Ctrl+/";

/// The chrome's own rules, on top of the system theme; a chosen theme's
/// colours go on top of these. The progress node also gets
/// `margin: 0`: GTK's theme gives it `margin: 0 -1px` to cover the trough
/// border, and with the borders removed here it would measure -2 px wide.
const CSS: &str = "
.lr-toolbar { padding: 6px 10px; border-bottom: 1px solid alpha(currentColor, 0.15); }
.lr-wordmark { font-weight: bold; font-size: 0.8em; padding: 2px 5px; border-radius: 6px;
  background: alpha(currentColor, 0.12); }
.lr-file-name { font-weight: bold; }
.lr-file-meta { font-size: 0.85em; opacity: 0.7; }
progressbar.lr-progress > trough { min-height: 2px; border-radius: 0; border: none; }
progressbar.lr-progress > trough > progress { min-height: 2px; border-radius: 0; border: none; margin: 0; }
notebook.lr-tabs > header { border-bottom: 1px solid alpha(currentColor, 0.15); }
notebook.lr-tabs > header > tabs > tab { padding: 2px 4px 2px 10px; min-height: 0; }
notebook.lr-tabs > stack { min-height: 0; }
.lr-tab-close { min-width: 20px; min-height: 20px; padding: 0; }
.lr-empty { padding: 24px; }
.lr-empty-eyebrow { font-size: 0.8em; font-weight: bold; opacity: 0.7; }
.lr-empty-title { font-size: 1.4em; font-weight: bold; }
.lr-status { padding: 3px 10px; font-size: 0.85em; border-top: 1px solid alpha(currentColor, 0.15); }
.lr-settings { border-left: 1px solid alpha(currentColor, 0.15); }
.lr-settings-panel { padding: 12px 16px; }
.lr-settings-title { font-weight: bold; font-size: 1.1em; }
.lr-settings-heading { font-size: 0.8em; font-weight: bold; opacity: 0.7; margin-top: 8px; }
.lr-shortcut-group { font-weight: bold; margin-top: 6px; }
.lr-keys { font-family: monospace; opacity: 0.8; }
list.lr-shortcuts, list.lr-shortcuts > row { background: none; padding: 1px 0; }
";

/// What one tab shows in the chrome.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TabChrome {
    pub file_name: String,
    pub file_meta: String,
    /// The empty state shown instead of the grid, or `None` for the grid.
    pub empty: Option<EmptyKind>,
    pub status: String,
    pub progress_visible: bool,
    pub progress_percent: u64,
}

impl TabChrome {
    /// A tab with no file: the welcome text.
    #[must_use]
    pub fn welcome() -> Self {
        let text = strings();
        Self {
            file_name: String::from(leanrows_shell::tabs::BLANK_TAB_LABEL),
            file_meta: text.idle_file_meta.to_owned(),
            empty: Some(EmptyKind::Welcome),
            status: text.status_ready.to_owned(),
            progress_visible: false,
            progress_percent: 0,
        }
    }

    /// A tab whose file was just asked for.
    #[must_use]
    pub fn opening(file_name: String) -> Self {
        let text = strings();
        Self {
            file_name,
            file_meta: text.file_meta_opening.to_owned(),
            empty: Some(EmptyKind::Opening),
            status: text.status_opening.to_owned(),
            progress_visible: true,
            progress_percent: 0,
        }
    }
}

/// The chrome's widgets.
pub struct Chrome {
    pub root: gtk4::Box,
    pub toolbar: gtk4::Box,
    pub file_name: gtk4::Label,
    pub file_meta: gtk4::Label,
    pub find: gtk4::Entry,
    pub match_case: gtk4::CheckButton,
    pub find_previous: gtk4::Button,
    pub find_next: gtk4::Button,
    pub reload: gtk4::Button,
    pub goto: gtk4::Button,
    /// The theme button: the theme's dot and its name.
    pub theme: gtk4::Button,
    pub theme_swatch: gtk4::Box,
    pub theme_label: gtk4::Label,
    pub settings: gtk4::Button,
    pub open: gtk4::Button,
    /// The More menu, as the Windows toolbar's "..." button: its menu is
    /// made each time it opens.
    pub more: gtk4::MenuButton,
    pub progress: gtk4::ProgressBar,
    pub tabs: gtk4::Notebook,
    /// The row under the toolbar: the tabs and the grid, and the settings
    /// panel beside them once it is first opened.
    pub body: gtk4::Box,
    pub scrolled: gtk4::ScrolledWindow,
    pub empty: gtk4::Box,
    pub empty_eyebrow: gtk4::Label,
    pub empty_title: gtk4::Label,
    pub empty_body: gtk4::Label,
    pub empty_open: gtk4::Button,
    pub status: gtk4::Label,
}

impl Chrome {
    /// Builds the chrome around `grid`.
    #[must_use]
    pub fn new(grid: &GridView) -> Self {
        let text = strings();
        install_css();

        let ToolbarParts {
            toolbar,
            file_name,
            file_meta,
            controls,
            theme,
            theme_swatch,
            theme_label,
            settings,
            open,
            more,
        } = ToolbarParts::new();
        let FindControls {
            find,
            match_case,
            find_previous,
            find_next,
            reload,
            goto,
        } = controls;

        let progress = gtk4::ProgressBar::new();
        progress.add_css_class("lr-progress");
        progress.set_visible(false);

        let tabs = gtk4::Notebook::new();
        tabs.add_css_class("lr-tabs");
        tabs.set_show_border(false);
        tabs.set_scrollable(true);
        tabs.set_focus_on_click(false);
        tabs.set_vexpand(false);
        tabs.set_visible(false);
        tabs.update_property(&[gtk4::accessible::Property::Label(text.tab_strip_name)]);

        let scrolled = gtk4::ScrolledWindow::builder()
            .child(grid)
            .hexpand(true)
            .vexpand(true)
            .build();

        let empty_eyebrow = label("lr-empty-eyebrow");
        let empty_title = label("lr-empty-title");
        empty_title.set_wrap(true);
        empty_title.set_justify(gtk4::Justification::Center);
        let empty_body = gtk4::Label::new(None);
        empty_body.set_wrap(true);
        empty_body.set_max_width_chars(60);
        empty_body.set_justify(gtk4::Justification::Center);
        let empty_open = gtk4::Button::with_label(text.empty_open_button);
        empty_open.add_css_class("suggested-action");
        empty_open.set_halign(gtk4::Align::Center);
        let empty = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        empty.add_css_class("lr-empty");
        empty.set_valign(gtk4::Align::Center);
        empty.set_vexpand(true);
        empty.append(&empty_eyebrow);
        empty.append(&empty_title);
        empty.append(&empty_body);
        empty.append(&empty_open);

        let status = label("lr-status");
        status.set_xalign(0.0);
        status.set_ellipsize(gtk4::pango::EllipsizeMode::End);

        let body = body(&tabs, &scrolled, &empty);

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.append(&toolbar);
        root.append(&progress);
        root.append(&body);
        root.append(&status);

        Self {
            root,
            toolbar,
            file_name,
            file_meta,
            find,
            match_case,
            find_previous,
            find_next,
            reload,
            goto,
            theme,
            theme_swatch,
            theme_label,
            settings,
            open,
            more,
            progress,
            tabs,
            body,
            scrolled,
            empty,
            empty_eyebrow,
            empty_title,
            empty_body,
            empty_open,
            status,
        }
    }

    /// Shows one tab's chrome.
    pub fn show(&self, chrome: &TabChrome) {
        self.file_name.set_text(&chrome.file_name);
        self.file_meta.set_text(&chrome.file_meta);
        self.status.set_text(&chrome.status);
        self.progress.set_visible(chrome.progress_visible);
        #[allow(clippy::cast_precision_loss)]
        self.progress
            .set_fraction(chrome.progress_percent.min(100) as f64 / 100.0);
        if let Some(kind) = &chrome.empty {
            let [eyebrow, title, body] = kind.text();
            self.empty_eyebrow.set_text(&eyebrow);
            self.empty_title.set_text(&title);
            self.empty_body.set_text(&body);
        }
        self.empty.set_visible(chrome.empty.is_some());
        self.scrolled.set_visible(chrome.empty.is_none());
    }

    /// Writes every word the chrome shows in the language shown now. The
    /// tab strip's tabs, the theme button and the shown tab's own text are
    /// written by their owners.
    pub fn relabel(&self) {
        let text = strings();
        self.open.set_label(text.open_button);
        self.empty_open.set_label(text.empty_open_button);
        self.match_case.set_label(Some(text.match_case));
        self.reload.set_label(text.reload_button);
        self.goto.set_label(text.goto_button);
        self.find.set_placeholder_text(Some(text.find_cue));
        self.find
            .update_property(&[gtk4::accessible::Property::Label(text.find_cue)]);
        name(&self.find_previous, &plain_label(text.menu_find_previous));
        name(&self.find_next, &plain_label(text.menu_find_next));
        name(&self.more, text.gesture_more_menu);
        self.tabs
            .update_property(&[gtk4::accessible::Property::Label(text.tab_strip_name)]);
        self.settings.set_tooltip_text(Some(&fill(
            text.settings_tooltip,
            &[("keys", &SETTINGS_SHORTCUT)],
        )));
        self.settings
            .update_property(&[gtk4::accessible::Property::Label(text.settings_button_name)]);
    }

    /// Shows `mode`'s dot and name on the theme button, with `tooltip` and
    /// the screen reader name `accessible`.
    pub fn show_theme(&self, mode: ThemeMode, tooltip: &str, accessible: &str) {
        for other in ThemeMode::ALL {
            self.theme_swatch.remove_css_class(&swatch_class(other));
        }
        self.theme_swatch.add_css_class(&swatch_class(mode));
        self.theme_label.set_text(mode.label());
        self.theme.set_tooltip_text(Some(tooltip));
        self.theme
            .update_property(&[gtk4::accessible::Property::Label(accessible)]);
    }

    /// Writes a message to the status strip until the next file event.
    pub fn set_status(&self, message: &str) {
        self.status.set_text(message);
    }

    /// Gives the strip one page per tab, `selected` current; `close` runs
    /// for a tab's close button or a middle click on the tab. The strip
    /// shows only with two tabs or more, as on Windows.
    pub fn set_tabs(&self, tabs: &[(TabId, String)], selected: usize, close: &Rc<dyn Fn(TabId)>) {
        while self.tabs.n_pages() > 0 {
            self.tabs.remove_page(None);
        }
        for (id, text) in tabs {
            let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            let tab = tab_label(text, *id, close);
            self.tabs.append_page(&page, Some(&tab));
        }
        self.tabs.set_current_page(u32::try_from(selected).ok());
        self.tabs.set_visible(tabs.len() > 1);
    }

    /// The label text and close button of the strip's tab at `position`.
    #[must_use]
    pub fn tab_parts(&self, position: usize) -> Option<(String, gtk4::Button)> {
        let page = self.tabs.nth_page(u32::try_from(position).ok())?;
        let tab = self.tabs.tab_label(&page)?;
        let name = tab.first_child()?.downcast::<gtk4::Label>().ok()?;
        let close = name.next_sibling()?.downcast::<gtk4::Button>().ok()?;
        Some((name.text().to_string(), close))
    }
}

/// The toolbar: the wordmark, the file's name and size, the Find
/// controls, Open and More.
struct ToolbarParts {
    toolbar: gtk4::Box,
    file_name: gtk4::Label,
    file_meta: gtk4::Label,
    controls: FindControls,
    theme: gtk4::Button,
    theme_swatch: gtk4::Box,
    theme_label: gtk4::Label,
    settings: gtk4::Button,
    open: gtk4::Button,
    more: gtk4::MenuButton,
}

impl ToolbarParts {
    fn new() -> Self {
        let text = strings();
        let wordmark = gtk4::Label::new(Some("LR"));
        wordmark.add_css_class("lr-wordmark");
        let file_name = label("lr-file-name");
        file_name.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        let file_meta = label("lr-file-meta");
        let identity = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        identity.append(&file_name);
        identity.append(&file_meta);
        identity.set_hexpand(true);
        let controls = FindControls::new();
        // The theme button: a dot drawn by CSS and the theme's name. The app
        // writes both, with the tooltip, once it knows the saved theme.
        let theme_swatch = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        theme_swatch.add_css_class("lr-swatch");
        theme_swatch.set_valign(gtk4::Align::Center);
        let theme_label = gtk4::Label::new(None);
        let theme_content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        theme_content.append(&theme_swatch);
        theme_content.append(&theme_label);
        let theme = gtk4::Button::builder().child(&theme_content).build();
        // An icon, as the Windows toolbar's compact settings button; its
        // words are the tooltip and the screen reader name.
        let settings = gtk4::Button::from_icon_name(SETTINGS_ICON);
        settings.set_tooltip_text(Some(&fill(
            text.settings_tooltip,
            &[("keys", &SETTINGS_SHORTCUT)],
        )));
        settings.update_property(&[gtk4::accessible::Property::Label(text.settings_button_name)]);
        let open = gtk4::Button::with_label(text.open_button);
        let more = gtk4::MenuButton::builder()
            .icon_name(MORE_ICON)
            .tooltip_text(text.gesture_more_menu)
            .build();
        more.update_property(&[gtk4::accessible::Property::Label(text.gesture_more_menu)]);
        let toolbar = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .accessible_role(gtk4::AccessibleRole::Toolbar)
            .css_classes(["lr-toolbar"])
            .build();
        toolbar.append(&wordmark);
        toolbar.append(&identity);
        controls.append_to(&toolbar);
        // The Windows toolbar's order: the theme, settings, Open, More.
        toolbar.append(&theme);
        toolbar.append(&settings);
        toolbar.append(&open);
        toolbar.append(&more);
        Self {
            toolbar,
            file_name,
            file_meta,
            controls,
            theme,
            theme_swatch,
            theme_label,
            settings,
            open,
            more,
        }
    }
}

/// The toolbar's Find controls, Reload and Go to row.
struct FindControls {
    find: gtk4::Entry,
    match_case: gtk4::CheckButton,
    find_previous: gtk4::Button,
    find_next: gtk4::Button,
    reload: gtk4::Button,
    goto: gtk4::Button,
}

impl FindControls {
    fn new() -> Self {
        let text = strings();
        let find = gtk4::Entry::builder()
            .placeholder_text(text.find_cue)
            .width_chars(18)
            .build();
        find.update_property(&[gtk4::accessible::Property::Label(text.find_cue)]);
        Self {
            find,
            match_case: gtk4::CheckButton::with_label(text.match_case),
            find_previous: icon_button(FIND_PREVIOUS_ICON, &plain_label(text.menu_find_previous)),
            find_next: icon_button(FIND_NEXT_ICON, &plain_label(text.menu_find_next)),
            reload: gtk4::Button::with_label(text.reload_button),
            goto: gtk4::Button::with_label(text.goto_button),
        }
    }

    /// Adds the controls in the Windows toolbar's order: the box, Match
    /// case, previous and next, then Reload and Go to row. All but the box
    /// start hidden, as the Windows toolbar's default layout hides the
    /// arrows, Reload and Go to row: each is in the More menu, and the
    /// window's minimum width stays at 960 px or less in every language.
    fn append_to(&self, toolbar: &gtk4::Box) {
        toolbar.append(&self.find);
        toolbar.append(&self.match_case);
        let steps = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        steps.append(&self.find_previous);
        steps.append(&self.find_next);
        toolbar.append(&steps);
        toolbar.append(&self.reload);
        toolbar.append(&self.goto);
        self.match_case.set_visible(false);
        steps.set_visible(false);
        self.reload.set_visible(false);
        self.goto.set_visible(false);
    }
}

/// The Go to row box: a popover under the toolbar's More button with the
/// Windows dialog's words. It is built on the first Ctrl+G.
pub struct GotoBox {
    pub popover: gtk4::Popover,
    pub entry: gtk4::Entry,
    pub error: gtk4::Label,
    pub go: gtk4::Button,
}

impl GotoBox {
    /// Builds the box in `toolbar`. [`GotoBox::popup_under`] points it at
    /// a button there: a `GtkMenuButton` places only its own menu, so the
    /// box cannot be More's child.
    #[must_use]
    pub fn new(toolbar: &gtk4::Box) -> Self {
        let text = strings();
        let entry = gtk4::Entry::builder()
            .input_purpose(gtk4::InputPurpose::Digits)
            .width_chars(20)
            .activates_default(false)
            .build();
        let label = gtk4::Label::with_mnemonic(&gtk_mnemonic(text.goto_label));
        label.set_mnemonic_widget(Some(&entry));
        label.set_xalign(0.0);
        let error = gtk4::Label::new(None);
        error.set_xalign(0.0);
        error.set_wrap(true);
        error.set_max_width_chars(40);
        error.add_css_class("error");
        error.set_visible(false);
        let go = gtk4::Button::with_mnemonic(&gtk_mnemonic(text.goto_ok));
        go.add_css_class("suggested-action");
        go.set_halign(gtk4::Align::End);
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        content.append(&label);
        content.append(&entry);
        content.append(&error);
        content.append(&go);
        let popover = gtk4::Popover::builder().child(&content).build();
        popover.update_property(&[gtk4::accessible::Property::Label(text.goto_title)]);
        popover.set_parent(toolbar);
        Self {
            popover,
            entry,
            error,
            go,
        }
    }

    /// Shows the box pointing at `button`, a widget in the toolbar.
    pub fn popup_under(&self, button: &impl IsA<gtk4::Widget>) {
        if let Some(bounds) = self
            .popover
            .parent()
            .and_then(|toolbar| button.compute_bounds(&toolbar))
        {
            self.popover
                .set_pointing_to(Some(&pointing_rectangle(&bounds)));
        }
        self.popover.popup();
    }

    /// Whether the box shows, pointing at `button`.
    #[must_use]
    pub fn points_at(&self, button: &impl IsA<gtk4::Widget>) -> bool {
        let pointing = self.popover.pointing_to();
        self.popover.is_mapped()
            && self
                .popover
                .parent()
                .and_then(|toolbar| button.compute_bounds(&toolbar))
                .is_some_and(|bounds| pointing == (true, pointing_rectangle(&bounds)))
    }

    /// Writes the box's words in the language shown now.
    pub fn relabel(&self) {
        let text = strings();
        if let Some(label) = self
            .popover
            .child()
            .and_then(|content| content.first_child())
            .and_downcast::<gtk4::Label>()
        {
            label.set_text_with_mnemonic(&gtk_mnemonic(text.goto_label));
        }
        self.go.set_label(&gtk_mnemonic(text.goto_ok));
        self.popover
            .update_property(&[gtk4::accessible::Property::Label(text.goto_title)]);
    }

    /// Shows a message under the box, or hides it.
    pub fn show_error(&self, message: Option<&str>) {
        self.error.set_text(message.unwrap_or_default());
        self.error.set_visible(message.is_some());
        let state = gtk4::accessible::State::Invalid(if message.is_some() {
            gtk4::AccessibleInvalidState::True
        } else {
            gtk4::AccessibleInvalidState::False
        });
        self.entry.update_state(&[state]);
    }
}

/// `bounds`, a widget's allocation in whole pixels, as a popover's
/// pointing rectangle.
#[allow(clippy::cast_possible_truncation)]
fn pointing_rectangle(bounds: &gtk4::graphene::Rect) -> gtk4::gdk::Rectangle {
    gtk4::gdk::Rectangle::new(
        bounds.x() as i32,
        bounds.y() as i32,
        bounds.width() as i32,
        bounds.height() as i32,
    )
}

/// A toolbar button that shows a bundled icon, with its words as the
/// tooltip and the accessible name.
fn icon_button(icon: &str, words: &str) -> gtk4::Button {
    let button = gtk4::Button::from_icon_name(icon);
    name(&button, words);
    button
}

/// Gives `widget` its words as the tooltip and the accessible name.
fn name(widget: &impl IsA<gtk4::Widget>, words: &str) {
    let widget = widget.upcast_ref::<gtk4::Widget>();
    widget.set_tooltip_text(Some(words));
    widget.update_property(&[gtk4::accessible::Property::Label(words)]);
}

/// A tab's label: the file name and a close button. A middle click on the
/// tab closes it too.
fn tab_label(text: &str, id: TabId, close: &Rc<dyn Fn(TabId)>) -> gtk4::Box {
    let name = gtk4::Label::new(Some(text));
    name.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    name.set_max_width_chars(28);
    let button = gtk4::Button::from_icon_name(TAB_CLOSE_ICON);
    button.add_css_class("flat");
    button.add_css_class("lr-tab-close");
    button.set_focus_on_click(false);
    let words = strings().action_close_tab;
    button.set_tooltip_text(Some(words));
    button.update_property(&[gtk4::accessible::Property::Label(words)]);
    let on_close = Rc::clone(close);
    button.connect_clicked(move |_| on_close(id));
    let tab = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    tab.append(&name);
    tab.append(&button);
    let middle = gtk4::GestureClick::new();
    middle.set_button(2);
    let on_close = Rc::clone(close);
    middle.connect_released(move |gesture, _, _, _| {
        gesture.set_state(gtk4::EventSequenceState::Claimed);
        on_close(id);
    });
    tab.add_controller(middle);
    tab
}

/// The row under the toolbar: the tabs, the grid and the empty state in a
/// column, which the settings panel joins on its right once opened.
fn body(tabs: &gtk4::Notebook, scrolled: &gtk4::ScrolledWindow, empty: &gtk4::Box) -> gtk4::Box {
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.set_hexpand(true);
    content.append(tabs);
    content.append(scrolled);
    content.append(empty);
    let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.append(&content);
    body
}

fn label(class: &str) -> gtk4::Label {
    let label = gtk4::Label::new(None);
    label.add_css_class(class);
    label.set_xalign(0.0);
    label
}

fn install_css() {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&format!("{CSS}{}", swatch_css()));
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
