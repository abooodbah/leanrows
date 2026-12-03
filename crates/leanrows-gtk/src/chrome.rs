//! The window's chrome around the grid: the toolbar with the Find box and
//! the More menu button, the progress rule, the tab strip, the empty state
//! and the status strip, and the Go to row box.
//!
//! The words come from the shared interface strings; nothing here is new
//! text. The tab strip is a `GtkNotebook` whose pages are empty: the one
//! grid below it shows the active tab, as on Windows, and the notebook only
//! gives each open file a tab that screen readers and the keyboard know.

use std::rc::Rc;

use gtk4::prelude::*;
use leanrows_shell::chrome::EmptyKind;
use leanrows_shell::localization::strings;
use leanrows_shell::tabs::TabId;

use crate::find_input::{gtk_mnemonic, plain_label};
use crate::grid_widget::GridView;
use crate::icons::{FIND_NEXT_ICON, FIND_PREVIOUS_ICON, MORE_ICON, TAB_CLOSE_ICON};

/// The chrome's own rules, on top of the system theme; the themes of a
/// later story replace the colours. The progress node also gets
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
    pub open: gtk4::Button,
    /// The More menu, as the Windows toolbar's "..." button: its menu is
    /// made each time it opens.
    pub more: gtk4::MenuButton,
    pub progress: gtk4::ProgressBar,
    pub tabs: gtk4::Notebook,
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

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.append(&toolbar);
        root.append(&progress);
        root.append(&tabs);
        root.append(&scrolled);
        root.append(&empty);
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
            open,
            more,
            progress,
            tabs,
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
        toolbar.append(&open);
        toolbar.append(&more);
        Self {
            toolbar,
            file_name,
            file_meta,
            controls,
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
    /// case, previous and next, then Reload and Go to row.
    fn append_to(&self, toolbar: &gtk4::Box) {
        toolbar.append(&self.find);
        toolbar.append(&self.match_case);
        let steps = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
        steps.append(&self.find_previous);
        steps.append(&self.find_next);
        toolbar.append(&steps);
        toolbar.append(&self.reload);
        toolbar.append(&self.goto);
    }
}

/// The Go to row box: a popover under the toolbar's Go to row button with
/// the Windows dialog's words. It is built on the first Ctrl+G.
pub struct GotoBox {
    pub popover: gtk4::Popover,
    pub entry: gtk4::Entry,
    pub error: gtk4::Label,
    pub go: gtk4::Button,
}

impl GotoBox {
    /// Builds the box under `button`.
    #[must_use]
    pub fn new(button: &gtk4::Button) -> Self {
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
        popover.set_parent(button);
        Self {
            popover,
            entry,
            error,
            go,
        }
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

/// A toolbar button that shows a bundled icon, with its words as the
/// tooltip and the accessible name.
fn icon_button(icon: &str, words: &str) -> gtk4::Button {
    let button = gtk4::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(words));
    button.update_property(&[gtk4::accessible::Property::Label(words)]);
    button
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
    provider.load_from_string(CSS);
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
