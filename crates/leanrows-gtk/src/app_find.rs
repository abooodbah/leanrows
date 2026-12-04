//! Find, Go to row, Copy, Reload and zoom for the GTK window, and their
//! test-mode commands. A child of `app`, so it shares the shell's state.
//!
//! The rules are the Windows shell's, from `leanrows-shell::find`: which
//! worker answer belongs to the window's search, the status words, the
//! limits and the row number parser. The worker searches the file's raw
//! UTF-8 bytes, so right-to-left and CJK text is found like any other.

use std::rc::Rc;
use std::sync::Arc;

use gtk4::prelude::*;
use gtk4::{gdk, glib, graphene};
use leanrows_shell::find::{
    ActiveFind, RevealedMatch, find_requested, query_match_to_reveal, query_mode_description,
};
use leanrows_shell::localization::{english, fill, strings, translate_message};
use leanrows_shell::worker::{QueryDirection, WorkerEvent};
use leanrows_shell::zoom::{step_zoom, wheel_notches, zoom_after_notches};

use super::{Shell, failed};
use crate::chrome::GotoBox;
use crate::find_input::{copy_row, find_needle, goto_row};
use crate::ink;
use crate::keys::{Command, LATE_ACCELERATORS};
use crate::smoke::escape_json;

/// The Find part of one tab's state.
#[derive(Default)]
pub(super) struct TabFind {
    pub active: Option<ActiveFind>,
    pub revealed: Option<RevealedMatch>,
}

impl TabFind {
    /// Reads a worker event: the match to show, when it is one not shown
    /// yet. The status strip's Find words come from the shared status.
    pub fn take_event(&mut self, event: &WorkerEvent) -> Option<RevealedMatch> {
        let reveal = query_match_to_reveal(event, self.active.as_ref())
            .filter(|reveal| self.revealed != Some(*reveal));
        if reveal.is_some() {
            self.revealed = reveal;
        }
        reveal
    }
}

impl Shell {
    /// The keys taken after the focused widget and its input method: Find,
    /// Go to row, Copy, Reload and zoom.
    pub(super) fn late_shortcut_controller(self: &Rc<Self>) -> gtk4::ShortcutController {
        let controller = gtk4::ShortcutController::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Bubble);
        for accelerator in LATE_ACCELERATORS {
            let Some(trigger) = gtk4::ShortcutTrigger::parse_string(accelerator.trigger) else {
                continue;
            };
            let command = accelerator.command;
            let weak = Rc::downgrade(self);
            let action = gtk4::CallbackAction::new(move |_, _| match weak.upgrade() {
                Some(shell) if !shell.composing.get() => {
                    shell.run_command(command);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            });
            controller.add_shortcut(gtk4::Shortcut::new(Some(trigger), Some(action)));
        }
        *self.late_shortcuts.borrow_mut() = Some(controller.clone());
        controller
    }

    /// Wires the toolbar's Find controls, Reload and Go to row, and Ctrl
    /// with the wheel over the rows.
    pub(super) fn wire_find_controls(self: &Rc<Self>, chrome: &crate::chrome::Chrome) {
        // Enter is the box's own `activate`, after its input method.
        let weak = Rc::downgrade(self);
        chrome.find.connect_activate(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.find(QueryDirection::Next);
            }
        });
        // Shift+Enter and Esc, also after the input method: the box's text
        // field leaves them alone, so they reach the box.
        let keys = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(shell) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let enter = matches!(
                key,
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
            );
            let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
            let plain = !state.intersects(
                gdk::ModifierType::SHIFT_MASK
                    | gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK,
            );
            if enter && shift {
                shell.find(QueryDirection::Previous);
                glib::Propagation::Stop
            } else if key == gdk::Key::Escape && plain {
                shell.focus_content();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        chrome.find.add_controller(keys);
        // While an input method composes in the box, the shortcuts taken
        // before the box stand down.
        if let Some(text) = chrome.find.delegate().and_downcast::<gtk4::Text>() {
            let weak = Rc::downgrade(self);
            text.connect_preedit_changed(move |_, preedit| {
                if let Some(shell) = weak.upgrade() {
                    shell.composing.set(!preedit.is_empty());
                }
            });
        }
        // Focus that leaves the box ends a composition there, even when the
        // input method keeps its preedit, so the shortcuts come back.
        let focus = gtk4::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.composing.set(false);
            }
        });
        chrome.find.add_controller(focus);
        for (button, direction) in [
            (&chrome.find_previous, QueryDirection::Previous),
            (&chrome.find_next, QueryDirection::Next),
        ] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.find(direction);
                }
            });
        }
        for (button, command) in [
            (&chrome.reload, Command::Reload),
            (&chrome.goto, Command::GoTo),
        ] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.run_command(command);
                }
            });
        }
        let wheel = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        wheel.connect_scroll(move |controller, _, dy| {
            let Some(shell) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            // One wheel notch is 120 units, as on Windows; wheel up zooms in.
            #[allow(clippy::cast_possible_truncation)]
            let delta = (-dy * 120.0).round() as i32;
            let mut pending = shell.wheel_pending.get();
            let notches = wheel_notches(&mut pending, delta);
            shell.wheel_pending.set(pending);
            if notches != 0
                && let Some(grid) = shell.grid()
            {
                shell.zoom_to(zoom_after_notches(grid.zoom(), notches));
            }
            glib::Propagation::Stop
        });
        chrome.scrolled.add_controller(wheel);
    }

    /// The commands of this file; `run_command` sends them here.
    pub(super) fn run_find_command(self: &Rc<Self>, command: Command) {
        match command {
            Command::Find => self.focus_find(),
            Command::FindNext => self.find(QueryDirection::Next),
            Command::FindPrevious => self.find(QueryDirection::Previous),
            Command::GoTo => self.show_goto(),
            Command::Reload => self.reload(),
            Command::Copy => self.copy_active_row(),
            Command::ZoomIn | Command::ZoomOut | Command::ZoomReset => {
                if let Some(grid) = self.grid() {
                    let direction = match command {
                        Command::ZoomIn => 1,
                        Command::ZoomOut => -1,
                        _ => 0,
                    };
                    self.zoom_to(step_zoom(grid.zoom(), direction));
                }
            }
            _ => {}
        }
    }

    /// Ctrl+F: the Find box takes the focus with its text selected.
    fn focus_find(&self) {
        let Some(chrome) = self.chrome() else {
            return;
        };
        if self.tabs.borrow().active().worker.is_none() {
            self.set_status(&failed(
                strings().status_find_failed,
                english().find_no_document,
            ));
            return;
        }
        chrome.find.grab_focus();
        chrome.find.select_region(0, -1);
        self.set_status(strings().find_mode_note);
    }

    /// F3, Shift+F3, Enter, Shift+Enter and the arrow buttons: a new search
    /// when the text or Match case changed, else the next or previous match.
    fn find(&self, direction: QueryDirection) {
        let template = match direction {
            QueryDirection::Next => strings().status_find_next_failed,
            QueryDirection::Previous => strings().status_find_previous_failed,
        };
        match self.start_or_navigate_find(direction) {
            Ok(status) => self.set_status(&status),
            Err(error) => self.set_status(&failed(template, &error)),
        }
    }

    fn start_or_navigate_find(&self, direction: QueryDirection) -> Result<String, String> {
        let chrome = self.chrome().ok_or("the window is not ready")?;
        let needle = find_needle(&chrome.find.text()).map_err(String::from)?;
        let case_sensitive = chrome.match_case.is_active();
        let mut tabs = self.tabs.borrow_mut();
        let tab = tabs.active_mut();
        let worker = tab
            .worker
            .as_ref()
            .ok_or_else(|| String::from(english().find_no_document))?;
        let repeat =
            tab.find.active.as_ref().filter(|active| {
                active.needle == needle && active.case_sensitive == case_sensitive
            });
        if let Some(active) = repeat {
            if !worker.navigate_query(tab.serial, active.query_serial, direction) {
                return Err(String::from("the query navigation request was rejected"));
            }
            tab.find.revealed = None;
            return Ok(find_requested(direction, case_sensitive));
        }
        let query_serial = worker
            .start_query(tab.serial, needle.clone(), case_sensitive)
            .ok_or("the document search request was rejected")?;
        tab.find = TabFind {
            active: Some(ActiveFind {
                query_serial,
                needle,
                case_sensitive,
            }),
            revealed: None,
        };
        Ok(fill(
            strings().find_started,
            &[("mode", &query_mode_description(case_sensitive))],
        ))
    }

    /// Moves the grid to a match, keeping the active column.
    pub(super) fn reveal_match(&self, reveal: RevealedMatch) {
        if let Some(grid) = self.grid() {
            let (_, col) = grid.active_cell();
            grid.select_cell(reveal.absolute_row, col, true);
        }
    }

    /// Ctrl+G and the Go to row button: the Go to row box, built once.
    fn show_goto(self: &Rc<Self>) {
        let (Some(grid), Some(chrome)) = (self.grid(), self.chrome()) else {
            return;
        };
        let goto = self.goto_box(&chrome);
        let (row, _) = grid.active_cell();
        goto.entry.set_text(&row.saturating_add(1).to_string());
        goto.show_error(None);
        goto.popup_under(&chrome.more);
        goto.entry.grab_focus();
        goto.entry.select_region(0, -1);
    }

    fn goto_box(self: &Rc<Self>, chrome: &crate::chrome::Chrome) -> Rc<GotoBox> {
        if let Some(goto) = self.goto.borrow().as_ref() {
            return Rc::clone(goto);
        }
        let goto = Rc::new(GotoBox::new(&chrome.toolbar));
        let weak = Rc::downgrade(self);
        goto.entry.connect_activate(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.go_to_row();
            }
        });
        let weak = Rc::downgrade(self);
        goto.go.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.go_to_row();
            }
        });
        *self.goto.borrow_mut() = Some(Rc::clone(&goto));
        goto
    }

    /// The Go to row box's Go: a row within the indexed rows is selected and
    /// the box closes; anything else is explained under the box. Under a
    /// sort the number is the row's number in the file: the worker says
    /// where the sort put it, and the grid moves there when it answers.
    fn go_to_row(&self) {
        let (Some(grid), Some(goto)) = (self.grid(), self.goto.borrow().clone()) else {
            return;
        };
        let (rows, _) = grid.shape();
        match goto_row(&goto.entry.text(), rows) {
            Ok(row) => {
                let asked = {
                    let tabs = self.tabs.borrow();
                    let tab = tabs.active();
                    let sorted = tab
                        .sort
                        .as_ref()
                        .is_some_and(|sort| sort.committed.is_some());
                    sorted.then(|| {
                        tab.worker
                            .as_ref()
                            .is_some_and(|worker| worker.request_source_row(tab.serial, row))
                    })
                };
                if asked == Some(false) {
                    goto.show_error(Some(&translate_message(
                        "source-row navigation was rejected",
                    )));
                    return;
                }
                goto.popover.popdown();
                if asked.is_none() {
                    let (_, col) = grid.active_cell();
                    grid.select_cell(row, col, true);
                }
                grid.grab_focus();
                self.set_status(&fill(
                    strings().status_selected_row,
                    &[("row", &row.saturating_add(1))],
                ));
            }
            Err(message) => goto.show_error(Some(&message)),
        }
    }

    /// F5 and Reload: the active tab's file is read again in the same tab,
    /// with the same sheet and the separator and encoding the reader chose.
    fn reload(&self) {
        let choices = self.reload_choices();
        self.reopen(choices);
    }

    /// Ctrl+C on the rows: the active row as tab-delimited text.
    fn copy_active_row(&self) {
        let (Some(grid), Some(window)) = (self.grid(), self.window.borrow().clone()) else {
            return;
        };
        let cache = self
            .tabs
            .borrow()
            .active()
            .latest
            .as_ref()
            .map(|event| Arc::clone(&event.cache));
        let (row, _) = grid.active_cell();
        let view = grid.columns();
        let copied = match cache {
            Some(cache) if view.grid_columns() > 0 => copy_row(&cache, row, view.shown()),
            _ => Err("select one or more cached rows first"),
        };
        match copied {
            Ok(text) => {
                window.clipboard().set_text(&text);
                self.set_status(&fill(
                    strings().status_copied,
                    &[("rows", &1), ("bytes", &text.len())],
                ));
            }
            Err(error) => self.set_status(&failed(strings().status_copy_failed, error)),
        }
    }

    /// Sets the rows' zoom and says so.
    fn zoom_to(&self, zoom: u32) {
        if let Some(grid) = self.grid() {
            grid.set_zoom(zoom);
            self.set_status(&fill(strings().status_zoom, &[("percent", &grid.zoom())]));
            self.remember_zoom(grid.zoom());
            self.ensure_viewport();
        }
    }

    /// The test commands of this file. Returns `false` for a verb it does
    /// not know.
    pub(super) fn run_find_test_command(self: &Rc<Self>, verb: &str, argument: &str) -> bool {
        let Some(chrome) = self.chrome() else {
            return false;
        };
        match verb {
            // Text arrives in the box as an input method commits it.
            "find-text" => {
                chrome.find.set_text(argument);
                self.print_find_report(verb);
            }
            "match-case" => {
                chrome.match_case.set_active(argument == "on");
                self.print_find_report(verb);
            }
            "find-activate" => {
                chrome.find.emit_activate();
                self.print_find_report(verb);
            }
            // The box's text widget reports a composition, as an input
            // method that leaves the next key to the window would.
            "preedit" => {
                if let Some(text) = chrome.find.delegate().and_downcast::<gtk4::Text>() {
                    text.emit_by_name::<()>("preedit-changed", &[&argument]);
                }
                self.print_find_report(verb);
            }
            "goto" => {
                self.run_command(Command::GoTo);
                if let Some(goto) = self.goto.borrow().clone() {
                    goto.entry.set_text(argument);
                    goto.entry.emit_activate();
                }
                self.print_find_report(verb);
            }
            "select-cell" => {
                let mut parts = argument.split(' ').map(str::parse::<u64>);
                if let (Some(grid), Some(Ok(row)), Some(Ok(col))) =
                    (self.grid(), parts.next(), parts.next())
                {
                    grid.select_cell(row, usize::try_from(col).unwrap_or(0), true);
                }
                self.wait_for(super::Waiting::FindReport(String::from(verb)));
            }
            "find-report" => self.print_find_report(verb),
            "ink" => self.print_ink_report(argument),
            _ => return false,
        }
        true
    }

    /// The Find test's report.
    pub(super) fn print_find_report(&self, reply: &str) {
        let (Some(grid), Some(chrome)) = (self.grid(), self.chrome()) else {
            return;
        };
        let (rows, columns) = grid.shape();
        let (active_row, active_col) = grid.active_cell();
        let goto = self.goto.borrow().clone();
        let goto_anchor = match goto.as_ref() {
            None => "none",
            Some(goto) if goto.points_at(&chrome.more) => "more",
            Some(_) => "other",
        };
        let (goto_open, goto_text, goto_error) =
            goto.map_or((false, String::new(), String::new()), |goto| {
                (
                    goto.popover.is_visible(),
                    goto.entry.text().to_string(),
                    if goto.error.is_visible() {
                        goto.error.text().to_string()
                    } else {
                        String::new()
                    },
                )
            });
        let revealed = self
            .tabs
            .borrow()
            .active()
            .find
            .revealed
            .map_or(-1, |reveal| {
                i64::try_from(reveal.hit_index).unwrap_or(i64::MAX)
            });
        println!(
            "{{\"schema\":\"leanrows.gtk-find\",\"version\":1,\"reply\":\"{}\",\"status\":\"{}\",\"focus\":\"{}\",\"find_text\":\"{}\",\"match_case\":{},\"composing\":{},\"active_row\":{active_row},\"active_column\":{active_col},\"rows\":{rows},\"columns\":{columns},\"zoom\":{},\"row_height\":{},\"column_width\":{},\"goto_open\":{goto_open},\"goto_text\":\"{}\",\"goto_error\":\"{}\",\"goto_anchor\":\"{goto_anchor}\",\"toplevels\":{},\"revealed_hit\":{revealed}}}",
            escape_json(reply),
            escape_json(&chrome.status.text()),
            self.focus_name(),
            escape_json(&chrome.find.text()),
            chrome.match_case.is_active(),
            self.composing.get(),
            grid.zoom(),
            grid.row_height(),
            grid.col_width(1).unwrap_or(0.0),
            escape_json(&goto_text),
            escape_json(&goto_error),
            gtk4::Window::toplevels().n_items(),
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// Draws the grid as it shows now and checks where each named cell's
    /// text lands. `argument` lists cells as `row:column:kind`, separated by
    /// spaces; the kind is what the test's fixture holds there: `ltr` or
    /// `rtl` text that fits, `ltr-cut` or `rtl-cut` text shortened with an
    /// ellipsis, or `empty`.
    fn print_ink_report(&self, argument: &str) {
        let (Some(grid), Some(window)) = (self.grid(), self.window.borrow().clone()) else {
            return;
        };
        let pixels = match render_widget(&grid, &window) {
            Ok(pixels) => pixels,
            Err(error) => {
                self.fail(&error);
                return;
            }
        };
        let (width, height, data) = pixels;
        let image = ink::Pixels {
            width,
            height,
            stride: width * 4,
            data: &data,
        };
        let mut cells = Vec::new();
        for spec in argument.split(' ').filter(|spec| !spec.is_empty()) {
            let parts: Vec<&str> = spec.split(':').collect();
            let (Some(row), Some(col), Some(kind)) = (
                parts.first().and_then(|value| value.parse::<u64>().ok()),
                parts.get(1).and_then(|value| value.parse::<usize>().ok()),
                parts.get(2),
            ) else {
                cells.push(format!(
                    "{{\"cell\":\"{}\",\"ok\":false,\"error\":\"not row:column:kind\"}}",
                    escape_json(spec)
                ));
                continue;
            };
            let result = grid
                .cell_box(row, col)
                .ok_or_else(|| String::from("the cell is not in view"))
                .and_then(|cell| {
                    let direction = if kind.starts_with("rtl") {
                        ink::Direction::RightToLeft
                    } else {
                        ink::Direction::LeftToRight
                    };
                    match *kind {
                        "empty" => ink::check_empty_cell(&image, cell).map(|()| None),
                        "ltr" | "rtl" | "ltr-cut" | "rtl-cut" => {
                            let padding = crate::grid_layout::CELL_PADDING_X.round();
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let padding = padding as usize;
                            ink::check_text_cell(
                                &image,
                                cell,
                                padding,
                                direction,
                                kind.ends_with("-cut"),
                            )
                            .map(Some)
                        }
                        other => Err(format!("unknown kind {other}")),
                    }
                });
            let unknown = grid.unknown_glyphs(row, col).unwrap_or(-1);
            cells.push(match result {
                Ok(ink) => format!(
                    "{{\"cell\":\"{}\",\"ok\":true,\"unknown_glyphs\":{unknown},\"ink\":\"{}\"}}",
                    escape_json(spec),
                    ink.map_or_else(String::new, |ink| format!("{}..{} x {}..{}", ink.left, ink.right, ink.top, ink.bottom)),
                ),
                Err(error) => format!(
                    "{{\"cell\":\"{}\",\"ok\":false,\"unknown_glyphs\":{unknown},\"error\":\"{}\"}}",
                    escape_json(spec),
                    escape_json(&error)
                ),
            });
        }
        println!(
            "{{\"schema\":\"leanrows.gtk-find\",\"version\":1,\"reply\":\"ink\",\"zoom\":{},\"cells\":[{}]}}",
            grid.zoom(),
            cells.join(",")
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }

    /// The test commands' name for the widget with the keyboard focus.
    pub(super) fn focus_name(&self) -> &'static str {
        let (Some(grid), Some(chrome), Some(window)) =
            (self.grid(), self.chrome(), self.window.borrow().clone())
        else {
            return "none";
        };
        let Some(focus) = GtkWindowExt::focus(&window) else {
            return "none";
        };
        let goto = self.goto.borrow().clone();
        if focus == *grid.upcast_ref::<gtk4::Widget>() {
            "grid"
        } else if focus == *chrome.open.upcast_ref::<gtk4::Widget>() {
            "open"
        } else if focus == *chrome.empty_open.upcast_ref::<gtk4::Widget>() {
            "empty_open"
        } else if focus.is_ancestor(&chrome.find) {
            "find"
        } else if goto.is_some_and(|goto| focus.is_ancestor(&goto.entry)) {
            "goto"
        } else if focus.is_ancestor(&chrome.tabs)
            || focus == *chrome.tabs.upcast_ref::<gtk4::Widget>()
        {
            "tabs"
        } else {
            "other"
        }
    }
}

/// The widget drawn into a texture by the window's renderer, as RGBA bytes
/// with its width and height.
fn render_widget(
    widget: &impl IsA<gtk4::Widget>,
    window: &gtk4::ApplicationWindow,
) -> Result<(usize, usize, Vec<u8>), String> {
    let width = widget.as_ref().width();
    let height = widget.as_ref().height();
    if width <= 0 || height <= 0 {
        return Err(String::from("the grid has no size to draw"));
    }
    let paintable = gtk4::WidgetPaintable::new(Some(widget));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
    let node = snapshot.to_node().ok_or("the grid drew nothing")?;
    let renderer = window.renderer().ok_or("the window has no renderer")?;
    #[allow(clippy::cast_precision_loss)]
    let area = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&area));
    let width = usize::try_from(texture.width()).map_err(|error| error.to_string())?;
    let height = usize::try_from(texture.height()).map_err(|error| error.to_string())?;
    let mut data = vec![0_u8; width * height * 4];
    texture.download(&mut data, width * 4);
    Ok((width, height, data))
}
