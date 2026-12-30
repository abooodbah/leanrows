//! The window's side of remembered places (ADR 0008): it tells the worker
//! what the grid shows, moves a reopened file to its place once, and forgets
//! all places from the settings panel. The rules and the store are
//! `leanrows_shell::places`.

use std::path::PathBuf;
use std::rc::Rc;

use gtk4::prelude::*;
use leanrows_shell::localization::strings;
use leanrows_shell::places::{self, ViewPlace};

use super::{Shell, Waiting, failed};
use crate::args::{Arguments, Mode};
use crate::frame::FrameRecord;
use crate::grid_widget::GridView;
use crate::settings_panel::SettingsPanel;
use crate::smoke::escape_json;

/// The store this launch uses: the reader's own for an ordinary window, and
/// only the one a test names otherwise.
pub(super) fn places_file(arguments: &Arguments) -> Option<PathBuf> {
    if arguments.mode == Mode::Window && !arguments.update.given {
        places::default_file()
    } else {
        places::test_file()
    }
}

impl Shell {
    /// Tells the active tab's worker what the grid shows, after the reader
    /// moved it. A sorted view is not a place in the file.
    pub(super) fn note_view(&self) {
        if self.placing.get() {
            return;
        }
        let Some(place) = self.grid().and_then(|grid| grid.place()) else {
            return;
        };
        let mut tabs = self.tabs.borrow_mut();
        let tab = tabs.active_mut();
        let sorted = tab
            .sort
            .as_ref()
            .is_some_and(|sort| sort.committed.is_some());
        if tab.latest.is_none() || sorted {
            return;
        }
        if place != ViewPlace::default() {
            tab.resume.reader_moved();
        }
        if let Some(worker) = tab.worker.as_ref() {
            worker.note_view(tab.serial, place);
        }
    }

    /// Moves the active tab to `resumed` when it was not there yet and the
    /// reader has not moved, sorted or searched.
    pub(super) fn show_resumed(&self, grid: &GridView, resumed: Option<ViewPlace>) {
        if resumed.is_none() {
            return;
        }
        let place = {
            let mut tabs = self.tabs.borrow_mut();
            let tab = tabs.active_mut();
            if tab.sort.is_some() || tab.find.active.is_some() || grid.active_cell().0 != 0 {
                tab.resume.reader_moved();
            }
            tab.resume.take(resumed)
        };
        if let Some(place) = place {
            self.placing.set(true);
            grid.show_place(place);
            self.placing.set(false);
        }
    }

    pub(super) fn wire_places(self: &Rc<Self>, panel: &SettingsPanel) {
        let weak = Rc::downgrade(self);
        panel.places_forget.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.forget_places();
            }
        });
    }

    fn forget_places(&self) {
        let forgotten = self
            .places_file
            .as_deref()
            .map_or(Ok(()), places::forget_all);
        match forgotten {
            Ok(()) => self.set_status(strings().status_places_forgotten),
            Err(error) => {
                self.set_status(&failed(strings().status_places_failed, &error.to_string()));
            }
        }
    }

    /// Notes the row at the top of a frame that drew rows from the cache.
    pub(super) fn record_drawn_top(&self, frame: FrameRecord) {
        let mut tops = self.drawn_tops.borrow_mut();
        if frame.last_cached_row.is_some() && tops.last() != Some(&frame.first_row) {
            tops.push(frame.first_row);
        }
    }

    /// The test commands of this file. Returns `false` for a verb it does
    /// not know.
    pub(super) fn run_places_test_command(self: &Rc<Self>, verb: &str, argument: &str) -> bool {
        match verb {
            "place" => self.wait_for(Waiting::PlacesReport(String::from(verb))),
            // The reader scrolls: `scroll-to ROW COLUMN`, both from 0.
            "scroll-to" => {
                let place = argument.split_once(' ').and_then(|(row, column)| {
                    Some(ViewPlace {
                        row: row.parse().ok()?,
                        column: column.parse().ok()?,
                    })
                });
                match (self.grid(), place) {
                    (Some(grid), Some(place)) => {
                        grid.show_place(place);
                        self.wait_for(Waiting::PlacesReport(String::from(verb)));
                    }
                    _ => self.fail(&format!("cannot scroll to {argument}")),
                }
            }
            "forget-places" => {
                if let Some(chrome) = self.chrome() {
                    self.settings_panel(&chrome).places_forget.emit_clicked();
                }
                self.wait_for(Waiting::PlacesReport(String::from(verb)));
            }
            _ => return false,
        }
        true
    }

    pub(super) fn print_places_report(&self, reply: &str) {
        let (Some(grid), Some(chrome)) = (self.grid(), self.chrome()) else {
            return;
        };
        let place = grid.place().unwrap_or_default();
        let tops = std::mem::take(&mut *self.drawn_tops.borrow_mut());
        println!(
            "{{\"schema\":\"leanrows.gtk-places\",\"version\":1,\"reply\":\"{}\",\"row\":{},\"column\":{},\"active_row\":{},\"drawn_tops\":{tops:?},\"status\":\"{}\"}}",
            escape_json(reply),
            place.row,
            place.column,
            grid.active_cell().0,
            escape_json(&chrome.status.text()),
        );
    }
}
