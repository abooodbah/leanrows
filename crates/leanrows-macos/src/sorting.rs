//! What a header click does to the sort, as in the Windows app
//! (`leanrows-win32/src/native/sorting.rs`, `next_header_sort`, private to
//! that crate): the first click on a column sorts it as text, ascending;
//! another click on the same column turns the order round. Columns here are
//! grid columns: 0 is the row number, which does not sort.

use leanrows_core::{SortDirection, SortMode, SortRequest};

/// The sort after a click on grid column `clicked`, given the current one.
#[must_use]
pub fn next_header_sort(current: Option<SortRequest>, clicked: usize) -> Option<SortRequest> {
    let column = clicked.checked_sub(1)?;
    Some(match current.filter(|request| request.column == column) {
        Some(mut request) => {
            request.direction = match request.direction {
                SortDirection::Ascending => SortDirection::Descending,
                SortDirection::Descending => SortDirection::Ascending,
            };
            request
        }
        None => SortRequest {
            column,
            mode: SortMode::Text,
            direction: SortDirection::Ascending,
        },
    })
}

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
    use super::{header_arrow, next_header_sort};
    use leanrows_core::{SortDirection, SortMode, SortRequest};

    const fn request(column: usize, direction: SortDirection) -> SortRequest {
        SortRequest {
            column,
            mode: SortMode::Text,
            direction,
        }
    }

    #[test]
    fn the_first_click_sorts_text_ascending_and_the_next_turns_it_round() {
        let first = next_header_sort(None, 2);
        assert_eq!(first, Some(request(1, SortDirection::Ascending)));
        assert_eq!(
            next_header_sort(first, 2),
            Some(request(1, SortDirection::Descending))
        );
        assert_eq!(
            next_header_sort(Some(request(1, SortDirection::Descending)), 2),
            Some(request(1, SortDirection::Ascending))
        );
    }

    #[test]
    fn another_column_starts_again_and_the_row_column_does_not_sort() {
        let numbers = SortRequest {
            column: 0,
            mode: SortMode::Numeric,
            direction: SortDirection::Descending,
        };
        assert_eq!(
            next_header_sort(Some(numbers), 3),
            Some(request(2, SortDirection::Ascending))
        );
        assert_eq!(next_header_sort(Some(numbers), 0), None);
    }

    #[test]
    fn only_the_sorted_column_shows_an_arrow() {
        let sorted = Some(request(1, SortDirection::Descending));
        assert_eq!(header_arrow(sorted, 2), Some("\u{25BC}"));
        assert_eq!(header_arrow(sorted, 1), None);
        assert_eq!(header_arrow(sorted, 0), None);
        assert_eq!(header_arrow(None, 2), None);
    }
}
