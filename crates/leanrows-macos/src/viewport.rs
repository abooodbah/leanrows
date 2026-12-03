//! When the grid asks the worker for rows.
//!
//! This is the rule of the GTK grid (`leanrows-gtk/src/viewport.rs`), kept
//! here unchanged because this crate may not depend on the GTK crate. The
//! worker keeps one cache of up to [`VIEWPORT_ROWS`] rows. A request cancels
//! the worker's current step, so the grid asks only when a visible row is
//! missing from the cache and the same rows are not already on their way.

/// Rows the worker returns for one viewport request.
pub const VIEWPORT_ROWS: u64 = 128;

/// The rows the worker's cache holds: `first` and the `count` rows after it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CachedRange {
    pub first: u64,
    pub count: u64,
}

impl CachedRange {
    /// Whether every row from `first` to `last` (inclusive) is cached.
    #[must_use]
    pub const fn covers(self, first: u64, last: u64) -> bool {
        first >= self.first && last < self.first.saturating_add(self.count)
    }
}

/// The first row to request so that the visible rows `first..=last` end up
/// in the cache, or `None` when they are cached already or that request is
/// pending. The request starts a little above the visible rows, so a small
/// scroll in either direction stays inside the cache.
#[must_use]
pub fn viewport_request(
    first: u64,
    last: u64,
    cached: CachedRange,
    pending: Option<u64>,
    total_rows: u64,
) -> Option<u64> {
    if total_rows == 0 || first > last {
        return None;
    }
    let last = last.min(total_rows - 1);
    let first = first.min(last);
    if cached.covers(first, last) {
        return None;
    }
    let visible = last - first + 1;
    let margin = VIEWPORT_ROWS.saturating_sub(visible) / 2;
    let latest_start = total_rows.saturating_sub(VIEWPORT_ROWS);
    let start = first.saturating_sub(margin).min(latest_start).min(first);
    if pending == Some(start) {
        return None;
    }
    Some(start)
}

/// The pending request after the worker answers with a cache that starts
/// at `cache_first_row`. An answer for the pending row ends the request, so
/// the same rows can be asked for again: during the scan, an answer near the
/// end can hold fewer rows than the window shows, and the rest are asked for
/// once they are indexed.
#[must_use]
pub fn pending_after_answer(pending: Option<u64>, cache_first_row: u64) -> Option<u64> {
    pending.filter(|start| *start != cache_first_row)
}

#[cfg(test)]
mod tests {
    use super::{CachedRange, VIEWPORT_ROWS, pending_after_answer, viewport_request};

    const TEN_MILLION: u64 = 10_000_000;

    #[test]
    fn cached_visible_rows_need_no_request() {
        let cached = CachedRange {
            first: 0,
            count: VIEWPORT_ROWS,
        };
        assert_eq!(viewport_request(0, 27, cached, None, TEN_MILLION), None);
        // The last cached row is 127; row 128 is one past the cache.
        assert_eq!(viewport_request(100, 127, cached, None, TEN_MILLION), None);
        assert_eq!(
            viewport_request(101, 128, cached, None, TEN_MILLION),
            Some(101 - 50)
        );
    }

    #[test]
    fn a_jump_requests_rows_around_the_visible_ones() {
        let cached = CachedRange {
            first: 0,
            count: VIEWPORT_ROWS,
        };
        // 28 visible rows leave 100 spare rows, 50 above the first one.
        assert_eq!(
            viewport_request(5_000_000, 5_000_027, cached, None, TEN_MILLION),
            Some(4_999_950)
        );
    }

    #[test]
    fn a_jump_to_the_end_requests_the_last_full_cache() {
        let cached = CachedRange {
            first: 0,
            count: VIEWPORT_ROWS,
        };
        assert_eq!(
            viewport_request(TEN_MILLION - 28, TEN_MILLION - 1, cached, None, TEN_MILLION),
            Some(TEN_MILLION - VIEWPORT_ROWS)
        );
    }

    #[test]
    fn near_the_top_the_request_starts_at_row_zero() {
        let empty = CachedRange::default();
        assert_eq!(viewport_request(10, 37, empty, None, TEN_MILLION), Some(0));
        assert_eq!(viewport_request(0, 27, empty, None, 20), Some(0));
    }

    #[test]
    fn a_pending_request_for_the_same_rows_is_not_sent_again() {
        let empty = CachedRange::default();
        assert_eq!(
            viewport_request(5_000_000, 5_000_027, empty, Some(4_999_950), TEN_MILLION),
            None
        );
        assert_eq!(
            viewport_request(5_000_001, 5_000_028, empty, Some(4_999_950), TEN_MILLION),
            Some(4_999_951)
        );
    }

    #[test]
    fn an_answer_for_the_pending_row_ends_the_request() {
        assert_eq!(pending_after_answer(Some(4_999_950), 4_999_950), None);
        assert_eq!(pending_after_answer(Some(4_999_950), 0), Some(4_999_950));
        assert_eq!(pending_after_answer(None, 0), None);
        // Ended, the same request can be sent again.
        let empty = CachedRange::default();
        assert_eq!(
            viewport_request(5_000_000, 5_000_027, empty, None, TEN_MILLION),
            Some(4_999_950)
        );
    }

    #[test]
    fn rows_past_the_end_are_clamped_and_an_empty_file_asks_nothing() {
        let empty = CachedRange::default();
        assert_eq!(viewport_request(0, 27, empty, None, 0), None);
        assert_eq!(viewport_request(30, 10, empty, None, 100), None);
        assert_eq!(viewport_request(90, 200, empty, None, 100), Some(0));
    }
}
