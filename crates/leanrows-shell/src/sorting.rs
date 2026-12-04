//! The sort rules both shells share: what a header click asks for, and how
//! the status strip names a sort and its progress.

use leanrows_core::{SortDirection, SortMode, SortPhase, SortRequest};

use crate::chrome::progress_percent;
use crate::columns::HiddenColumns;
use crate::localization::{Strings, fill, strings};
use crate::status::failed;
use crate::worker::WorkerEvent;

/// The sort a click on header `clicked` asks for: the Row header (0)
/// restores source order, the sorted column flips its direction and keeps
/// its mode, and another column sorts as text, ascending.
#[must_use]
pub fn next_header_sort(current: Option<SortRequest>, clicked: usize) -> Option<SortRequest> {
    let column = clicked.checked_sub(1)?;
    Some(match current.filter(|r| r.column == column) {
        Some(mut r) => {
            r.direction = match r.direction {
                SortDirection::Ascending => SortDirection::Descending,
                SortDirection::Descending => SortDirection::Ascending,
            };
            r
        }
        None => SortRequest {
            column,
            mode: SortMode::Text,
            direction: SortDirection::Ascending,
        },
    })
}

/// Names a sort for the status strip, marking a sorted column that is
/// hidden: its order stays, and the status is where it shows.
#[must_use]
pub fn sort_description(request: Option<SortRequest>, hidden: HiddenColumns) -> String {
    let text = strings();
    request.map_or(text.sort_source_order.to_owned(), |r| {
        let marker = if hidden.contains(r.column + 1) {
            text.sort_hidden_marker
        } else {
            ""
        };
        let mode = match r.mode {
            SortMode::Text => text.sort_mode_text,
            SortMode::Numeric => text.sort_mode_numbers,
        };
        let direction = match r.direction {
            SortDirection::Ascending => text.sort_ascending,
            SortDirection::Descending => text.sort_descending,
        };
        fill(
            text.sort_column,
            &[
                ("number", &(r.column + 1)),
                ("hidden", &marker),
                ("mode", &mode),
                ("direction", &direction),
            ],
        )
    })
}

/// Where a window offers Cancel sort, which the status strip names while a
/// sort is prepared and while it runs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CancelSort {
    /// In the More menu, as in the Windows and GTK windows.
    #[default]
    InMoreMenu,
    /// In a column header's menu, as in the macOS app, which has no More
    /// menu.
    InHeaderMenu,
}

impl CancelSort {
    /// The status strip while a sort is prepared, in the language shown.
    #[must_use]
    pub fn preparing(self) -> &'static str {
        let text = strings();
        match self {
            Self::InMoreMenu => text.sort_preparing,
            Self::InHeaderMenu => text.mac_sort_preparing,
        }
    }

    /// The template of a running sort's status.
    const fn progress(self, text: &'static Strings) -> &'static str {
        match self {
            Self::InMoreMenu => text.sort_progress,
            Self::InHeaderMenu => text.mac_sort_progress,
        }
    }
}

/// The status strip's sort part for `event`, or `None` when the event
/// carries no sort, for a window with a More menu.
#[must_use]
pub fn sort_status(event: &WorkerEvent, hidden: HiddenColumns) -> Option<String> {
    sort_status_with(event, hidden, CancelSort::InMoreMenu)
}

/// [`sort_status`] for a window that offers Cancel sort in `cancel`.
#[must_use]
pub fn sort_status_with(
    event: &WorkerEvent,
    hidden: HiddenColumns,
    cancel: CancelSort,
) -> Option<String> {
    let sort = event.sort.as_ref()?;
    let text = strings();
    if let Some(error) = &sort.error {
        return Some(failed(text.sort_failed, error));
    }
    let description = sort_description(sort.request, hidden);
    Some(match sort.phase {
        SortPhase::Complete => fill(
            text.sort_ready,
            &[
                ("rows", &event.progress.available_rows),
                ("sort", &description),
            ],
        ),
        SortPhase::Cancelled => text.sort_cancelled.to_owned(),
        phase => {
            let step = match phase {
                SortPhase::Extracting => text.sort_phase_extracting,
                SortPhase::SortingRuns => text.sort_phase_sorting_runs,
                SortPhase::Merging => text.sort_phase_merging,
                _ => text.sort_phase_building_inverse,
            };
            fill(
                cancel.progress(text),
                &[
                    ("sort", &description),
                    ("phase", &step),
                    (
                        "percent",
                        &progress_percent(sort.scanned_bytes, sort.source_bytes),
                    ),
                ],
            )
        }
    })
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_hidden_sorted_column_keeps_the_order_and_the_status_says_so() {
        let request = SortRequest {
            column: 1,
            mode: SortMode::Text,
            direction: SortDirection::Ascending,
        };
        let none = HiddenColumns::NONE;
        assert_eq!(
            sort_description(Some(request), none),
            "column 2 / Text / Ascending"
        );
        let mut hidden = none;
        assert!(hidden.hide(2, 3));
        assert_eq!(
            sort_description(Some(request), hidden),
            "column 2 (hidden) / Text / Ascending"
        );
        let mut other = none;
        assert!(other.hide(3, 3));
        assert_eq!(
            sort_description(Some(request), other),
            "column 2 / Text / Ascending"
        );
        assert_eq!(sort_description(None, hidden), "source order");
    }
    #[test]
    fn row_header_restores_source_and_repeated_click_keeps_numeric_mode() {
        let current = Some(SortRequest {
            column: 2,
            mode: SortMode::Numeric,
            direction: SortDirection::Ascending,
        });
        assert_eq!(next_header_sort(current, 0), None);
        assert_eq!(
            next_header_sort(current, 3),
            Some(SortRequest {
                column: 2,
                mode: SortMode::Numeric,
                direction: SortDirection::Descending
            })
        );
        assert_eq!(
            next_header_sort(current, 1),
            Some(SortRequest {
                column: 0,
                mode: SortMode::Text,
                direction: SortDirection::Ascending
            })
        );
    }
}
