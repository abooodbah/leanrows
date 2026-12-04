//! What `VoiceOver` calls a grid row.
//!
//! The worker composes an accessible name for every row it caches, leaving
//! hidden columns out and keeping each column's number in the file. The
//! Windows grid (`leanrows-win32/src/native/accessibility.rs`) and the GTK
//! grid (`leanrows-gtk/src/grid_a11y.rs`, `row_facts`) both read that name,
//! and name a row the worker has not sent yet by its number alone. This is
//! the same rule.

use leanrows_shell::ImmutableRowCache;
use leanrows_shell::localization::{around, strings};

/// The name of display row `display_row` (counted from 0): the worker's
/// name for it when it is cached, otherwise "Row N" with N counted from 1.
#[must_use]
pub fn row_name(cache: &ImmutableRowCache, display_row: u64) -> String {
    cache.accessible_name(display_row).map_or_else(
        || {
            let (before, after) = around(strings().accessible_row, "row");
            format!("{before}{}{after}", display_row.saturating_add(1))
        },
        |name| {
            let units = name.as_utf16();
            String::from_utf16_lossy(units.strip_suffix(&[0]).unwrap_or(units))
        },
    )
}
