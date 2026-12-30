//! Sort, hidden columns, the separator, encoding and sheet choices, and the
//! More menu and header menu that offer them, for the GTK window, with
//! their test-mode commands. A child of `app`, so it shares the shell's
//! state.
//!
//! The rules are in `column_view` and the shared `leanrows-shell`; this
//! file binds them to GTK. Every menu entry is a window action, so the More
//! menu, the header menu and the test commands run the same code. The menus
//! are made each time they open, from the active tab as it is then.

use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib, graphene};
use leanrows_core::{Separator, SortRequest, TextEncoding};
use leanrows_shell::choices::{encoding_menu_label, separator_menu_label};
use leanrows_shell::columns::{HiddenColumns, column_title, hidden_status, hide_refusal};
use leanrows_shell::document_engine::OpenChoices;
use leanrows_shell::localization::{english, fill, strings, translate_message};
use leanrows_shell::places::ResumeGate;
use leanrows_shell::sort_coordinator::SortCoordinator;

use super::{Shell, TabChrome, TabView, json_strings};
use crate::chrome::Chrome;
use crate::column_view::{
    MenuFacts, SortCommand, asked_sort, current_sort, encoding_choices, encoding_from_key,
    encoding_key, header_click, menu_state, reload_choices, separator_choices, separator_from_key,
    separator_key, sheet_choices,
};
use crate::find_input::gtk_mnemonic;
use crate::grid_layout::ColumnWidths;
use crate::grid_widget::HEADER_RESIZE_GESTURE;
use crate::keys::Command;
use crate::memory::svg_loader_mapped;
use crate::smoke::escape_json;

/// The name of the header's left-click gesture, which sorts.
const HEADER_SORT_GESTURE: &str = "lr-header-sort";

/// The name of the header's right-click gesture, which opens its menu.
const HEADER_MENU_GESTURE: &str = "lr-header-menu";

/// The More menu entries that run a shortcut's command, with the keys the
/// menu shows beside them.
const COMMAND_ACTIONS: [(&str, Command, &str); 14] = [
    ("open", Command::Open, "<Control>o"),
    ("reload", Command::Reload, "F5"),
    ("close-tab", Command::CloseTab, "<Control>w"),
    ("next-tab", Command::NextTab, "<Control>Tab"),
    ("copy", Command::Copy, "<Control>c"),
    ("find", Command::Find, "<Control>f"),
    ("find-next", Command::FindNext, "F3"),
    ("find-previous", Command::FindPrevious, "<Shift>F3"),
    ("goto", Command::GoTo, "<Control>g"),
    ("zoom-in", Command::ZoomIn, "<Control>plus"),
    ("zoom-out", Command::ZoomOut, "<Control>minus"),
    ("zoom-reset", Command::ZoomReset, "<Control>0"),
    ("settings", Command::Settings, "<Control>slash"),
    ("change-theme", Command::ChangeTheme, ""),
];

/// One More menu entry: its words with the Windows mnemonic mark, its
/// action and target, and the keys shown beside it.
fn menu_item(
    label: &str,
    action: &str,
    target: Option<&glib::Variant>,
    keys: &str,
) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(&gtk_mnemonic(label)), None);
    item.set_action_and_target_value(Some(&format!("win.{action}")), target);
    if !keys.is_empty() {
        item.set_attribute_value("accel", Some(&keys.to_variant()));
    }
    item
}

/// The words of `command`'s entry.
fn command_label(command: Command) -> &'static str {
    let text = strings();
    match command {
        Command::Open => text.menu_open,
        Command::Reload => text.menu_reload,
        Command::CloseTab => text.menu_close_tab,
        Command::Copy => text.menu_copy_rows,
        Command::Find => text.menu_focus_find,
        Command::FindNext => text.menu_find_next,
        Command::FindPrevious => text.menu_find_previous,
        Command::GoTo => text.menu_goto,
        Command::ZoomIn => text.menu_zoom_in,
        Command::ZoomOut => text.menu_zoom_out,
        Command::ZoomReset => text.menu_actual_size,
        Command::NextTab | Command::PreviousTab | Command::Tab(_) => text.menu_next_tab,
        Command::NextSheet => text.menu_next_sheet,
        Command::PreviousSheet => text.menu_previous_sheet,
        Command::Settings => text.menu_settings,
        Command::ChangeTheme => text.menu_theme,
    }
}

fn command_item(name: &str) -> gio::MenuItem {
    let (command, keys) = COMMAND_ACTIONS
        .iter()
        .find(|(action, _, _)| *action == name)
        .map_or((Command::Open, ""), |(_, command, keys)| (*command, *keys));
    menu_item(command_label(command), name, None, keys)
}

impl Shell {
    /// The window's actions behind the More menu and the header menu.
    pub(super) fn install_actions(self: &Rc<Self>, window: &gtk4::ApplicationWindow) {
        for (name, command, _) in COMMAND_ACTIONS {
            let weak = Rc::downgrade(self);
            add_action(window, name, None, move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.run_command(command);
                }
            });
        }
        for command in SortCommand::ALL {
            let weak = Rc::downgrade(self);
            add_action(window, command.action(), None, move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.sort_command(command);
                }
            });
        }
        let weak = Rc::downgrade(self);
        add_action(
            window,
            "hide-column",
            Some(glib::VariantTy::UINT64),
            move |target| {
                let column = target
                    .and_then(glib::Variant::get::<u64>)
                    .and_then(|column| usize::try_from(column).ok());
                if let (Some(shell), Some(column)) = (weak.upgrade(), column) {
                    shell.hide_column(column);
                }
            },
        );
        let weak = Rc::downgrade(self);
        add_action(window, "hide-header-column", None, move |_| {
            if let Some(shell) = weak.upgrade() {
                let column = shell.tabs.borrow().active().sort_column;
                shell.hide_column(column);
            }
        });
        let weak = Rc::downgrade(self);
        add_action(window, "show-all-columns", None, move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.show_all_columns();
            }
        });
        for forward in [true, false] {
            let name = if forward {
                "next-sheet"
            } else {
                "previous-sheet"
            };
            let weak = Rc::downgrade(self);
            add_action(window, name, None, move |_| {
                if let Some(shell) = weak.upgrade() {
                    let _ = shell.switch_sheet(forward);
                }
            });
        }
        self.install_choice_actions(window);
    }

    /// The Separator and Encoding choices and Match case: actions with a
    /// state, so their entries show which one is in force.
    fn install_choice_actions(self: &Rc<Self>, window: &gtk4::ApplicationWindow) {
        for name in ["separator", "encoding"] {
            let action = gio::SimpleAction::new_stateful(
                name,
                Some(glib::VariantTy::STRING),
                &"".to_variant(),
            );
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, target| {
                let (Some(shell), Some(key)) =
                    (weak.upgrade(), target.and_then(glib::Variant::str))
                else {
                    return;
                };
                if name == "separator" {
                    shell.choose_separator(key);
                } else {
                    shell.choose_encoding(key);
                }
            });
            window.add_action(&action);
        }
        let action = gio::SimpleAction::new_stateful("match-case", None, &false.to_variant());
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, _| {
            if let Some(chrome) = weak.upgrade().and_then(|shell| shell.chrome()) {
                chrome.match_case.set_active(!chrome.match_case.is_active());
            }
        });
        window.add_action(&action);
    }

    /// The header's clicks and the More menu button.
    pub(super) fn wire_sort_controls(self: &Rc<Self>, chrome: &Chrome) {
        let Some(grid) = self.grid() else {
            return;
        };
        for (button, name) in [(1, HEADER_SORT_GESTURE), (3, HEADER_MENU_GESTURE)] {
            let gesture = gtk4::GestureClick::new();
            gesture.set_button(button);
            gesture.set_name(Some(name));
            let weak = Rc::downgrade(self);
            gesture.connect_pressed(move |gesture, _, x, y| {
                let (Some(shell), Some(grid)) = (
                    weak.upgrade(),
                    gesture
                        .widget()
                        .and_downcast::<crate::grid_widget::GridView>(),
                ) else {
                    return;
                };
                let Some(native) = grid.header_at(x, y) else {
                    return;
                };
                // A press on a divider resizes the column; it does not sort.
                if gesture.button() == 1 && grid.divider_at(x, y).is_some() {
                    return;
                }
                gesture.set_state(gtk4::EventSequenceState::Claimed);
                if gesture.button() == 1 {
                    shell.header_clicked(native);
                } else {
                    shell.show_header_menu(native, x, y);
                }
            });
            grid.add_controller(gesture);
        }
        let weak = Rc::downgrade(self);
        chrome.more.set_create_popup_func(move |button| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            shell.sync_actions();
            let model = shell.more_menu_model();
            match button.popover().and_downcast::<gtk4::PopoverMenu>() {
                Some(popover) => popover.set_menu_model(Some(&model)),
                None => button.set_menu_model(Some(&model)),
            }
            *shell.more_model.borrow_mut() = Some(model);
        });
    }

    /// What the active tab offers in the More menu.
    fn menu_facts(&self) -> MenuFacts {
        let tabs = self.tabs.borrow();
        let tab = tabs.active();
        let event = tab.latest.as_ref();
        MenuFacts {
            document: !tab.is_blank(),
            tabs: tabs.len(),
            sheets: event
                .and_then(|event| event.sheets.as_deref())
                .map_or(0, |sheets| sheets.choices.len()),
            separator: event
                .and_then(|event| event.separator)
                .map(|separator| separator.separator),
            encoding: event
                .and_then(|event| event.encoding)
                .map(|encoding| encoding.encoding),
            columns: tab.column_view(),
        }
    }

    /// Greys the actions the active tab cannot run, and marks the separator,
    /// the encoding and Match case in force.
    fn sync_actions(&self) {
        let Some(window) = self.window.borrow().clone() else {
            return;
        };
        let facts = self.menu_facts();
        let state = menu_state(&facts);
        let action = |name: &str| {
            window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
        };
        for (name, enabled) in [
            ("close-tab", state.close_tab),
            ("next-tab", state.next_tab),
            ("next-sheet", state.sheets),
            ("previous-sheet", state.sheets),
            ("separator", state.separator),
            ("encoding", state.encoding),
            ("hide-column", state.hide_column),
            ("show-all-columns", state.show_all),
        ] {
            if let Some(action) = action(name) {
                action.set_enabled(enabled);
            }
        }
        let separator = facts.separator.map_or("", separator_key);
        let encoding = facts.encoding.map_or("", encoding_key);
        for (name, key) in [("separator", separator), ("encoding", encoding)] {
            if let Some(action) = action(name) {
                action.set_state(&key.to_variant());
            }
        }
        if let (Some(action), Some(chrome)) = (action("match-case"), self.chrome()) {
            action.set_state(&chrome.match_case.is_active().to_variant());
        }
    }

    /// The More menu, in the Windows menu's order: files, tabs and sheets
    /// with the Separator and Encoding choices; copy, Find, Go to row, the
    /// sort and the columns; then settings, zoom and the theme.
    fn more_menu_model(&self) -> gio::Menu {
        let text = strings();
        let columns = self.tabs.borrow().active().column_view();
        let files = gio::Menu::new();
        for name in ["open", "reload", "close-tab", "next-tab"] {
            files.append_item(&command_item(name));
        }
        files.append_item(&menu_item(
            text.menu_next_sheet,
            "next-sheet",
            None,
            "<Alt>Page_Down",
        ));
        files.append_item(&menu_item(
            text.menu_previous_sheet,
            "previous-sheet",
            None,
            "<Alt>Page_Up",
        ));
        let separators = gio::Menu::new();
        for separator in Separator::ALL {
            separators.append_item(&menu_item(
                separator_menu_label(separator),
                "separator",
                Some(&separator_key(separator).to_variant()),
                "",
            ));
        }
        files.append_submenu(Some(&gtk_mnemonic(text.menu_separator)), &separators);
        let encodings = gio::Menu::new();
        for encoding in TextEncoding::ALL {
            encodings.append_item(&menu_item(
                encoding_menu_label(encoding),
                "encoding",
                Some(&encoding_key(encoding).to_variant()),
                "",
            ));
        }
        files.append_submenu(Some(&gtk_mnemonic(text.menu_encoding)), &encodings);

        let edit = gio::Menu::new();
        for name in ["copy", "find", "find-next", "find-previous", "goto"] {
            edit.append_item(&command_item(name));
        }
        for command in SortCommand::ALL {
            edit.append_item(&menu_item(command.label(), command.action(), None, ""));
        }
        let hide = gio::Menu::new();
        for (column, title) in columns.hide_entries() {
            let target = u64::try_from(column).unwrap_or(u64::MAX).to_variant();
            // A title is the reader's to see whole: no mnemonic in it.
            hide.append_item(&menu_item(
                &title.replace('&', "&&"),
                "hide-column",
                Some(&target),
                "",
            ));
        }
        edit.append_submenu(Some(&gtk_mnemonic(text.menu_hide_column_submenu)), &hide);
        edit.append_item(&menu_item(
            text.menu_show_all_columns,
            "show-all-columns",
            None,
            "",
        ));
        edit.append_item(&menu_item(text.menu_match_case, "match-case", None, ""));

        let zoom = gio::Menu::new();
        for name in ["settings", "zoom-in", "zoom-out", "zoom-reset"] {
            zoom.append_item(&command_item(name));
        }
        let theme = self.settings.chosen.get().theme;
        zoom.append_item(&menu_item(
            &fill(text.menu_theme, &[("theme", &theme.label())]),
            "change-theme",
            None,
            "",
        ));
        let menu = gio::Menu::new();
        menu.append_section(None, &files);
        menu.append_section(None, &edit);
        menu.append_section(None, &zoom);
        menu
    }

    /// The menu of a right-click on header `native`: the sort commands for
    /// its column, Hide column and Show all columns, as on Windows.
    fn show_header_menu(&self, native: usize, x: f64, y: f64) {
        let (Some(grid), Some(chrome), Some(window)) =
            (self.grid(), self.chrome(), self.window.borrow().clone())
        else {
            return;
        };
        let view = {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            let view = tab.column_view();
            let Some(column) = view.file_column(native) else {
                return;
            };
            tab.sort_column = column;
            view
        };
        self.sync_actions();
        let column = self.tabs.borrow().active().sort_column;
        if let Some(action) = window
            .lookup_action("hide-header-column")
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(view.can_hide(column));
        }
        let text = strings();
        let sorts = gio::Menu::new();
        for command in SortCommand::ALL {
            sorts.append_item(&menu_item(command.label(), command.action(), None, ""));
        }
        let columns = gio::Menu::new();
        columns.append_item(&menu_item(
            text.menu_hide_column,
            "hide-header-column",
            None,
            "",
        ));
        columns.append_item(&menu_item(
            text.menu_show_all_columns,
            "show-all-columns",
            None,
            "",
        ));
        let model = gio::Menu::new();
        model.append_section(None, &sorts);
        model.append_section(None, &columns);
        let existing = self.header_menu.borrow().clone();
        let popover = existing.unwrap_or_else(|| {
            let popover = gtk4::PopoverMenu::from_model(None::<&gio::MenuModel>);
            popover.set_has_arrow(false);
            // The chrome's box lays the popover out; the grid has no layout
            // manager to do it.
            popover.set_parent(&chrome.root);
            *self.header_menu.borrow_mut() = Some(popover.clone());
            popover
        });
        popover.set_menu_model(Some(&model));
        #[allow(clippy::cast_possible_truncation)]
        let point = grid
            .compute_point(&chrome.root, &graphene::Point::new(x as f32, y as f32))
            .unwrap_or_else(|| graphene::Point::new(0.0, 0.0));
        #[allow(clippy::cast_possible_truncation)]
        popover.set_pointing_to(Some(&gdk::Rectangle::new(
            point.x().round() as i32,
            point.y().round() as i32,
            1,
            1,
        )));
        *self.header_model.borrow_mut() = Some(model);
        popover.popup();
    }

    /// A click on header `native`: the Row header restores source order,
    /// another header sorts its column as text, ascending, and the sorted
    /// header flips the direction.
    fn header_clicked(&self, native: usize) {
        let request = {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            let Some((column, request)) =
                header_click(&tab.column_view(), current_sort(tab.sort.as_ref()), native)
            else {
                return;
            };
            tab.sort_column = column;
            request
        };
        self.submit_sort(request);
    }

    /// Asks the active tab's worker for `request`; the rows keep their
    /// order until it answers.
    fn submit_sort(&self, request: Option<SortRequest>) {
        {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            let Some(worker) = tab.worker.as_ref() else {
                return;
            };
            let serial = worker.request_sort(request);
            tab.sort = Some(asked_sort(serial, request, tab.sort.as_ref()));
            strings().sort_preparing.clone_into(&mut tab.chrome.status);
        }
        self.set_status(strings().sort_preparing);
    }

    /// A sort entry of the More menu or the header menu, on the column whose
    /// header was clicked last.
    fn sort_command(&self, command: SortCommand) {
        let request = {
            let tabs = self.tabs.borrow();
            let tab = tabs.active();
            if command == SortCommand::Cancel {
                if let Some(worker) = tab.worker.as_ref() {
                    worker.cancel_sort();
                }
                return;
            }
            command.request(tab.sort_column, tab.column_view().data_columns)
        };
        if let Some(request) = request {
            self.submit_sort(request);
        }
    }

    /// Hides data column `column` from the active tab's view.
    fn hide_column(&self, column: usize) {
        let status = {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            let view = tab.column_view();
            let mut hidden = tab.hidden;
            let status = match view.kind {
                None => translate_message(english().column_open_first),
                Some(_) if !hidden.hide(column, view.data_columns) => {
                    translate_message(hide_refusal(tab.hidden, view.data_columns, column))
                }
                Some(kind) => {
                    tab.hidden = hidden;
                    if let Some(worker) = tab.worker.as_ref() {
                        worker.set_hidden_columns(hidden);
                    }
                    let sorted_by_it = view.sorted.is_some_and(|sort| sort.column + 1 == column);
                    hidden_status(&column_title(kind, column), sorted_by_it)
                }
            };
            status.clone_into(&mut tab.chrome.status);
            status
        };
        self.show_columns();
        self.set_status(&status);
    }

    /// Shows every column of the active tab again. Rows fetched while
    /// columns were hidden do not hold them, so they are asked for again.
    fn show_all_columns(&self) {
        let status = {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            let status = if tab.hidden.is_empty() {
                strings().column_all_shown.to_owned()
            } else {
                tab.hidden = HiddenColumns::NONE;
                if let Some(worker) = tab.worker.as_ref() {
                    worker.set_hidden_columns(HiddenColumns::NONE);
                }
                let skipped = tab
                    .latest
                    .as_ref()
                    .is_some_and(|event| !event.cache.skipped().is_empty());
                if skipped {
                    tab.cached = crate::viewport::CachedRange::default();
                    tab.pending = None;
                }
                fill(
                    strings().column_showing_all,
                    &[("count", &tab.column_view().data_columns)],
                )
            };
            status.clone_into(&mut tab.chrome.status);
            status
        };
        self.show_columns();
        self.set_status(&status);
    }

    /// Gives the grid the active tab's columns.
    fn show_columns(&self) {
        if let Some(grid) = self.grid() {
            let (rows, view) = self.tabs.borrow().active().shape();
            grid.set_shape(rows, view);
        }
        self.ensure_viewport();
    }

    /// Opens the active tab's file again in the same tab with `choices`:
    /// a new snapshot, every column shown, source order, no search.
    pub(super) fn reopen(&self, choices: OpenChoices) {
        {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            let (Some(path), Some(worker)) = (tab.path.clone(), tab.worker.as_ref()) else {
                return;
            };
            tab.serial = worker.submit_path_choices(path.clone(), choices);
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            tab.cached = crate::viewport::CachedRange::default();
            tab.pending = None;
            tab.find = super::TabFind::default();
            tab.sort = None;
            tab.sort_column = 1;
            tab.hidden = HiddenColumns::NONE;
            tab.widths = ColumnWidths::default();
            tab.latest = None;
            tab.view = TabView::default();
            tab.resume = ResumeGate::default();
            tab.chrome = TabChrome::opening(name);
        }
        self.show_active();
    }

    /// F5 and Reload: the same sheet, and the separator and encoding the
    /// reader chose.
    pub(super) fn reload_choices(&self) -> OpenChoices {
        let tabs = self.tabs.borrow();
        let event = tabs.active().latest.as_ref();
        reload_choices(
            event.and_then(|event| event.sheets.as_deref()),
            event.and_then(|event| event.separator),
            event.and_then(|event| event.encoding),
        )
    }

    fn choose_separator(&self, key: &str) {
        let choices = separator_from_key(key).and_then(|separator| {
            let tabs = self.tabs.borrow();
            let event = tabs.active().latest.as_ref()?;
            separator_choices(event.separator, event.encoding, separator)
        });
        if let Some(choices) = choices {
            self.reopen(choices);
        }
    }

    fn choose_encoding(&self, key: &str) {
        let choices = encoding_from_key(key).and_then(|encoding| {
            let tabs = self.tabs.borrow();
            let event = tabs.active().latest.as_ref()?;
            encoding_choices(event.separator, event.encoding, encoding)
        });
        if let Some(choices) = choices {
            self.reopen(choices);
        }
    }

    /// Opens the next (or previous) shown sheet of a workbook. Returns
    /// whether it did: a file with one sheet stays as it is.
    pub(super) fn switch_sheet(&self, forward: bool) -> bool {
        let choices = {
            let tabs = self.tabs.borrow();
            let event = tabs.active().latest.as_ref();
            sheet_choices(event.and_then(|event| event.sheets.as_deref()), forward)
        };
        let switched = choices.is_some();
        if let Some(choices) = choices {
            self.reopen(choices);
        }
        switched
    }

    /// The test commands of this file. Returns `false` for a verb it does
    /// not know.
    pub(super) fn run_sort_test_command(self: &Rc<Self>, verb: &str, argument: &str) -> bool {
        match verb {
            // Through the header's own gestures, at the middle of a header.
            "header-click" | "header-menu" => {
                let name = if verb == "header-click" {
                    HEADER_SORT_GESTURE
                } else {
                    HEADER_MENU_GESTURE
                };
                let target = self.grid().and_then(|grid| {
                    let native = argument.parse::<usize>().ok()?;
                    let point = grid.header_point(native)?;
                    let gesture = named_gesture::<gtk4::GestureClick>(grid.upcast_ref(), name)?;
                    Some((gesture, point))
                });
                let Some((gesture, (x, y))) = target else {
                    self.fail(&format!("header {argument} cannot be clicked"));
                    return true;
                };
                gesture.emit_by_name::<()>("pressed", &[&1_i32, &x, &y]);
                if verb == "header-click" {
                    self.print_sort_report(verb);
                } else {
                    let model = self.header_model.borrow().clone();
                    let open = self
                        .header_menu
                        .borrow()
                        .as_ref()
                        .is_some_and(WidgetExt::is_visible);
                    self.print_menu_report(verb, model.as_ref(), open);
                }
            }
            "header-drag" => self.drag_header(argument),
            // As a click on the toolbar's button opens it.
            "more-menu" => {
                if let Some(chrome) = self.chrome() {
                    chrome.more.popup();
                    let open = chrome
                        .more
                        .popover()
                        .is_some_and(|popover| popover.is_visible());
                    let model = self.more_model.borrow().clone();
                    self.print_menu_report(verb, model.as_ref(), open);
                }
            }
            // An entry of the open menu, as a click on it: the menu closes,
            // then its action runs, if the menu showed it enabled.
            "menu" => {
                let (name, target) = argument.split_once(' ').unwrap_or((argument, ""));
                self.close_menus();
                let action = self
                    .window
                    .borrow()
                    .as_ref()
                    .and_then(|window| window.lookup_action(name));
                match action {
                    Some(action) if action.is_enabled() => {
                        let target =
                            if target.is_empty() {
                                None
                            } else {
                                Some(target.parse::<u64>().map_or_else(
                                    |_| target.to_variant(),
                                    |column| column.to_variant(),
                                ))
                            };
                        action.activate(target.as_ref());
                        self.print_sort_report(verb);
                    }
                    Some(_) => self.fail(&format!("the menu entry {name} is greyed")),
                    None => self.fail(&format!("there is no menu entry {name}")),
                }
            }
            // The one sorting permit, as a sort in another tab holds it.
            "hold-sort" => {
                let coordinator = SortCoordinator::shared();
                let permit = coordinator.try_acquire(coordinator.request());
                if permit.is_none() {
                    self.fail("the sorting permit is taken");
                    return true;
                }
                *self.held_sort.borrow_mut() = permit;
                self.print_sort_report(verb);
            }
            "release-sort" => {
                self.held_sort.borrow_mut().take();
                self.print_sort_report(verb);
            }
            "sort-report" => self.print_sort_report(verb),
            _ => return false,
        }
        true
    }

    /// Drags the divider of a header, `column pixels`, through the grid's
    /// own gestures. The press reaches the sort gesture too, as a real one
    /// does.
    fn drag_header(&self, argument: &str) {
        let target = self.grid().and_then(|grid| {
            let (native, moved) = argument.split_once(' ')?;
            let moved = moved.parse::<f64>().ok()?;
            let point = grid.divider_point(native.parse().ok()?)?;
            let widget = grid.upcast_ref();
            let sort = named_gesture::<gtk4::GestureClick>(widget, HEADER_SORT_GESTURE)?;
            let drag = named_gesture::<gtk4::GestureDrag>(widget, HEADER_RESIZE_GESTURE)?;
            Some((sort, drag, point, moved))
        });
        let Some((sort, drag, (x, y), moved)) = target else {
            self.fail(&format!("header {argument} cannot be dragged"));
            return;
        };
        sort.emit_by_name::<()>("pressed", &[&1_i32, &x, &y]);
        drag.emit_by_name::<()>("drag-begin", &[&x, &y]);
        for part in [0.5, 1.0] {
            drag.emit_by_name::<()>("drag-update", &[&(moved * part), &0.0_f64]);
        }
        drag.emit_by_name::<()>("drag-end", &[&moved, &0.0_f64]);
        self.print_sort_report("header-drag");
    }

    fn close_menus(&self) {
        if let Some(chrome) = self.chrome() {
            chrome.more.popdown();
        }
        let popover = self.header_menu.borrow().clone();
        if let Some(popover) = popover {
            popover.popdown();
        }
    }

    /// The sort test's report: the grid as it shows now, the active tab's
    /// sort, hidden columns and choices, and each tab's sort.
    fn print_sort_report(&self, reply: &str) {
        let (Some(grid), Some(chrome)) = (self.grid(), self.chrome()) else {
            return;
        };
        let (rows, columns) = grid.shape();
        let view = grid.columns();
        let (active_row, active_col) = grid.active_cell();
        let headers: Vec<String> = (0..columns).map(|native| view.header(native)).collect();
        let widths: Vec<String> = (0..columns)
            .filter_map(|native| grid.col_width(native))
            .map(|width| width.to_string())
            .collect();
        let tabs = self.tabs.borrow();
        let tab = tabs.active();
        let cache = tab
            .latest
            .as_ref()
            .map(|event| std::sync::Arc::clone(&event.cache));
        let cells: Vec<String> = (0..rows.min(8))
            .map(|row| {
                let texts: Vec<String> = (0..columns)
                    .map(|native| {
                        cache
                            .as_ref()
                            .and_then(|cache| view.cell_text(cache, row, native))
                            .unwrap_or_default()
                            .to_owned()
                    })
                    .collect();
                json_strings(&texts)
            })
            .collect();
        let sorts: Vec<String> = tabs
            .iter()
            .map(|tab| sort_words(tab.state.sort.as_ref()))
            .collect();
        let hidden: Vec<String> = (1..=64)
            .filter(|column| tab.hidden.contains(*column))
            .map(|column| column.to_string())
            .collect();
        let skipped: Vec<String> = cache.as_ref().map_or_else(Vec::new, |cache| {
            (1..=64)
                .filter(|column| cache.skipped().contains(*column))
                .map(|column| column.to_string())
                .collect()
        });
        let event = tab.latest.as_ref();
        let sheet = event
            .and_then(|event| event.sheets.as_deref())
            .and_then(leanrows_shell::worker::WorkerSheets::position)
            .map_or(-1, |position| i64::try_from(position).unwrap_or(i64::MAX));
        let separator = event
            .and_then(|event| event.separator)
            .map_or("", |separator| separator_key(separator.separator));
        let encoding = event
            .and_then(|event| event.encoding)
            .map_or("", |encoding| encoding_key(encoding.encoding));
        println!(
            "{{\"schema\":\"leanrows.gtk-sort\",\"version\":1,\"reply\":\"{}\",\"status\":\"{}\",\"rows\":{rows},\"columns\":{columns},\"headers\":{},\"cells\":[{}],\"active_row\":{active_row},\"active_column\":{active_col},\"sort\":\"{}\",\"asked\":\"{}\",\"tab_sorts\":{},\"sort_column\":{},\"widths\":[{}],\"hidden\":[{}],\"skipped\":[{}],\"sheet\":{sheet},\"separator\":\"{separator}\",\"encoding\":\"{encoding}\",\"focus\":\"{}\",\"held\":{}}}",
            escape_json(reply),
            escape_json(&chrome.status.text()),
            json_strings(&headers),
            cells.join(","),
            escape_json(&sort_words(tab.sort.as_ref())),
            escape_json(
                &tab.sort
                    .as_ref()
                    .map_or_else(|| String::from("none"), |sort| order_words(sort.request))
            ),
            json_strings(&sorts),
            tab.sort_column,
            widths.join(","),
            hidden.join(","),
            skipped.join(","),
            self.focus_name(),
            self.held_sort.borrow().is_some(),
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// A menu's entries as the reader sees them: words, action, target,
    /// whether each is enabled and checked, and the keys shown.
    fn print_menu_report(&self, reply: &str, model: Option<&gio::Menu>, open: bool) {
        let Some(window) = self.window.borrow().clone() else {
            return;
        };
        let mut items = Vec::new();
        if let Some(model) = model {
            menu_entries(&window, model.upcast_ref(), "", &mut items);
        }
        println!(
            "{{\"schema\":\"leanrows.gtk-sort\",\"version\":1,\"reply\":\"{}\",\"open\":{open},\"svg_loader\":{},\"items\":[{}]}}",
            escape_json(reply),
            svg_loader_mapped().unwrap_or(false),
            items.join(","),
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
}

/// Adds a plain action named `name` to `window`.
fn add_action(
    window: &gtk4::ApplicationWindow,
    name: &str,
    parameter: Option<&glib::VariantTy>,
    run: impl Fn(Option<&glib::Variant>) + 'static,
) {
    let action = gio::SimpleAction::new(name, parameter);
    action.connect_activate(move |_, target| run(target));
    window.add_action(&action);
}

/// The gesture named `name` on `widget`.
fn named_gesture<T: IsA<gtk4::EventController> + IsA<glib::Object>>(
    widget: &gtk4::Widget,
    name: &str,
) -> Option<T> {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| controllers.item(index).and_downcast::<T>())
        .find(|gesture| gesture.name().as_deref() == Some(name))
}

/// A sort state in a few words for the test reports: its phase, then the
/// order in force. The report's `asked` field is the order asked for last.
fn sort_words(sort: Option<&leanrows_shell::worker::WorkerSortState>) -> String {
    let Some(sort) = sort else {
        return String::from("none");
    };
    format!("{:?} {}", sort.phase, order_words(sort.committed))
}

/// An order as `column:mode:direction` (0-based column), or `source`.
fn order_words(order: Option<SortRequest>) -> String {
    order.map_or_else(
        || String::from("source"),
        |request| {
            format!(
                "{}:{:?}:{:?}",
                request.column, request.mode, request.direction
            )
        },
    )
}

/// Adds the entries of `model` and its sections and submenus to `items`,
/// each submenu's entries under its words.
fn menu_entries(
    window: &gtk4::ApplicationWindow,
    model: &gio::MenuModel,
    path: &str,
    items: &mut Vec<String>,
) {
    for index in 0..model.n_items() {
        let label = model
            .item_attribute_value(index, "label", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>())
            .map(|label| plain_mnemonic(&label))
            .unwrap_or_default();
        if let Some(section) = model.item_link(index, "section") {
            menu_entries(window, &section, path, items);
            continue;
        }
        let words = if path.is_empty() {
            label
        } else {
            format!("{path}/{label}")
        };
        if let Some(submenu) = model.item_link(index, "submenu") {
            menu_entries(window, &submenu, &words, items);
            continue;
        }
        let action = model
            .item_attribute_value(index, "action", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>())
            .unwrap_or_default();
        let target = model.item_attribute_value(index, "target", None);
        let accel = model
            .item_attribute_value(index, "accel", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>())
            .unwrap_or_default();
        let name = action.strip_prefix("win.").unwrap_or(&action);
        let found = window.lookup_action(name);
        let enabled = found
            .as_ref()
            .is_some_and(gio::prelude::ActionExt::is_enabled);
        let checked = found.as_ref().and_then(|action| {
            let state = action.state()?;
            match &target {
                Some(target) => Some(state == *target),
                None => state.get::<bool>(),
            }
        });
        let target_text = target.as_ref().map_or_else(String::new, |target| {
            target
                .str()
                .map_or_else(|| target.print(false).to_string(), str::to_owned)
        });
        items.push(format!(
            "{{\"label\":\"{}\",\"action\":\"{}\",\"target\":\"{}\",\"enabled\":{enabled},\"checked\":{},\"accel\":\"{}\"}}",
            escape_json(&words),
            escape_json(name),
            escape_json(&target_text),
            checked.map_or_else(|| String::from("null"), |checked| checked.to_string()),
            escape_json(&accel),
        ));
    }
}

/// A GTK menu label without its mnemonic underscores.
fn plain_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                out.push('_');
            }
            continue;
        }
        out.push(character);
    }
    out
}
