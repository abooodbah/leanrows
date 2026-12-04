//! The arrow a sorted column's header shows.
//!
//! What a header click asks for is the shared rule,
//! [`leanrows_shell::sorting::next_header_sort`]. How a header shows the
//! sort is each window's own, as the GTK grid keeps its arrow in
//! `leanrows-gtk/src/column_view.rs`. Columns here are grid columns: 0 is
//! the row number, which never shows an arrow.

use leanrows_core::{SortDirection, SortRequest};

/// The arrow a header shows for its column, if the committed sort is on it.
#[must_use]
pub fn header_arrow(committed: Option<SortRequest>, grid_column: usize) -> Option<&'static str> {
    let request = committed?;
    if grid_column.checked_sub(1)? != request.column {
        return None;
    }
    Some(match request.direction {
        SortDirection::Ascending => "\u{25B2}",
        SortDirection::Descending => "\u{25BC}",
    })
}

#[cfg(test)]
mod tests {
    use super::header_arrow;
    use leanrows_core::{SortDirection, SortMode, SortRequest};

    #[test]
    fn only_the_sorted_column_shows_an_arrow() {
        let sorted = Some(SortRequest {
            column: 1,
            mode: SortMode::Text,
            direction: SortDirection::Descending,
        });
        assert_eq!(header_arrow(sorted, 2), Some("\u{25BC}"));
        assert_eq!(header_arrow(sorted, 1), None);
        assert_eq!(header_arrow(sorted, 0), None);
        assert_eq!(header_arrow(None, 2), None);
    }
}
