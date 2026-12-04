//! The status strip's text for a worker event, in both shells: a failure,
//! the sort's progress, Find's progress, or the sheet, separator, encoding
//! and rows, with how many columns are hidden.

use crate::choices::{encoding_status_prefix, separator_status_prefix};
use crate::chrome::progress_percent;
use crate::columns::HiddenColumns;
use crate::find::{ActiveFind, failure_requires_reload, query_status};
use crate::localization::{fill, strings, translate_message};
use crate::sorting::{CancelSort, sort_status_with};
use crate::worker::{WorkerEvent, WorkerPhase, WorkerResult};

/// A failure template filled with the translated error.
pub(crate) fn failed(template: &str, error: &dyn std::fmt::Display) -> String {
    fill(
        template,
        &[("error", &translate_message(&error.to_string()))],
    )
}

/// The status strip text for a worker event, for a window with a More
/// menu. When columns are hidden it says how many, or, while Find is
/// showing, that Find still searches them.
#[must_use]
pub fn worker_status(
    event: &WorkerEvent,
    active_find: Option<&ActiveFind>,
    hidden: HiddenColumns,
) -> String {
    worker_status_with(event, active_find, hidden, CancelSort::InMoreMenu)
}

/// [`worker_status`] for a window that offers Cancel sort in `cancel`.
#[must_use]
pub fn worker_status_with(
    event: &WorkerEvent,
    active_find: Option<&ActiveFind>,
    hidden: HiddenColumns,
    cancel: CancelSort,
) -> String {
    let (mut status, kind) = event_status_with(event, active_find, hidden, cancel);
    if hidden.is_empty() {
        return status;
    }
    let text = strings();
    match kind {
        StatusKind::Failure => {}
        StatusKind::Find => status.push_str(text.status_hidden_searched),
        StatusKind::Rows => match hidden.count() {
            1 => status.push_str(text.status_one_hidden),
            count => status.push_str(&fill(text.status_many_hidden, &[("count", &count)])),
        },
    }
    status
}

/// Which part of a worker event the status strip shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusKind {
    Failure,
    Find,
    Rows,
}

#[must_use]
pub fn event_status(
    event: &WorkerEvent,
    active_find: Option<&ActiveFind>,
    hidden: HiddenColumns,
) -> (String, StatusKind) {
    event_status_with(event, active_find, hidden, CancelSort::InMoreMenu)
}

/// [`event_status`] for a window that offers Cancel sort in `cancel`.
#[must_use]
pub fn event_status_with(
    event: &WorkerEvent,
    active_find: Option<&ActiveFind>,
    hidden: HiddenColumns,
    cancel: CancelSort,
) -> (String, StatusKind) {
    let text = strings();
    if let WorkerResult::Failed { message } = &event.result {
        let reload = if failure_requires_reload(message) {
            text.status_file_changed
        } else {
            ""
        };
        let mut status = failed(text.status_read_failed, message);
        status.push_str(reload);
        return (status, StatusKind::Failure);
    }
    if let Some(sort) = &event.sort
        && (!matches!(sort.phase, leanrows_core::SortPhase::Complete) || active_find.is_none())
        && let Some(status) = sort_status_with(event, hidden, cancel)
    {
        let kind = if sort.error.is_some() {
            StatusKind::Failure
        } else {
            StatusKind::Rows
        };
        return (status, kind);
    }
    if let Some(query) = event.query.as_ref()
        && let Some(active) = active_find
        && active.query_serial == query.query_serial
    {
        return (query_status(query, active.case_sensitive), StatusKind::Find);
    }
    let progress = event.progress;
    let percent = progress_percent(progress.scanned_bytes, progress.source_bytes);
    let phase = match event.phase {
        WorkerPhase::ViewportReady => text.phase_rows_ready,
        WorkerPhase::Scanning => text.phase_indexing,
        WorkerPhase::Complete => text.status_ready,
        WorkerPhase::Failed => text.phase_failed,
    };
    let mut status = String::new();
    if let Some(sheets) = event.sheets.as_deref()
        && let Some(position) = sheets.position()
    {
        let name: String = sheets.choices[position]
            .name
            .chars()
            .take(64)
            .map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect();
        status.push_str(&fill(
            text.status_sheet,
            &[
                ("number", &(position + 1)),
                ("count", &sheets.choices.len()),
                ("name", &name),
            ],
        ));
    }
    status.push_str(&separator_status_prefix(event.separator));
    status.push_str(&encoding_status_prefix(event.encoding));
    status.push_str(&fill(
        text.status_rows,
        &[
            ("phase", &phase),
            ("rows", &progress.available_rows),
            ("scanned", &progress.scanned_bytes),
            ("total", &progress.source_bytes),
            ("percent", &percent),
        ],
    ));
    if event.source_truncated_rows > 0
        || event.display_truncated_rows > 0
        || event.escaped_non_utf8_rows > 0
    {
        status.push_str(&fill(
            text.status_warnings,
            &[
                ("source", &event.source_truncated_rows),
                ("display", &event.display_truncated_rows),
                ("escaped", &event.escaped_non_utf8_rows),
            ],
        ));
    }
    (status, StatusKind::Rows)
}
