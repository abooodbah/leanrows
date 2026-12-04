//! The status strip's words where the Mac differs from the Windows and GTK
//! windows. Those windows offer Cancel sort in their More menu and copy up
//! to 4,096 rows; this app has no More menu, offers Cancel sort in a column
//! header's menu, and copies one row. The words come from the shared
//! tables, in the language shown.

use leanrows_shell::columns::HiddenColumns;
use leanrows_shell::find::ActiveFind;
use leanrows_shell::localization::{english, fill, strings, translate_message};
use leanrows_shell::sorting::CancelSort;
use leanrows_shell::status::worker_status_with;
use leanrows_shell::worker::WorkerEvent;

/// Where the app offers Cancel sort: a column header's menu.
pub const CANCEL_SORT: CancelSort = CancelSort::InHeaderMenu;

/// The status strip for a worker event: what the Windows and GTK strips
/// say, with a running sort's Cancel sort in the header menu.
#[must_use]
pub fn event_status(
    event: &WorkerEvent,
    active_find: Option<&ActiveFind>,
    hidden: HiddenColumns,
) -> String {
    worker_status_with(event, active_find, hidden, CANCEL_SORT)
}

/// The status strip while a sort is prepared.
#[must_use]
pub fn sort_preparing() -> &'static str {
    CANCEL_SORT.preparing()
}

/// The status strip when the active row's text is over the clipboard
/// limit. Selecting fewer rows cannot help when one row is copied, so it
/// gives no advice.
#[must_use]
pub fn copy_too_large() -> String {
    failed(strings().status_copy_failed, &english().mac_copy_too_large)
}

/// A failure template filled with the translated error, as the shared
/// status strip fills its own.
#[must_use]
pub fn failed(template: &str, error: &dyn std::fmt::Display) -> String {
    fill(
        template,
        &[("error", &translate_message(&error.to_string()))],
    )
}
