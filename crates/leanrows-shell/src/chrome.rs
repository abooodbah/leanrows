//! What a worker event shows around the grid, in every frontend: the empty
//! state that replaces the grid, the progress rule, and the percent read.

use crate::localization::{fill, strings, translate_message};
use crate::worker::{WorkerEvent, WorkerPhase, WorkerResult};

/// The eyebrow over the welcome text; the product name in every language.
pub const WELCOME_EYEBROW: &str = "LEANROWS";

/// The empty state the window shows when no rows do.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum EmptyKind {
    #[default]
    Welcome,
    Opening,
    /// A file failed to open; the reason as the worker wrote it.
    Failed(String),
    Empty,
    Indexing,
}

impl EmptyKind {
    /// The eyebrow, title and body in the language shown now.
    #[must_use]
    pub fn text(&self) -> [String; 3] {
        let text = strings();
        let [eyebrow, title, body] = match self {
            Self::Welcome => [WELCOME_EYEBROW, text.welcome_caption, text.welcome_body],
            Self::Opening => [text.opening_eyebrow, text.opening_title, text.opening_body],
            Self::Failed(reason) => {
                return [
                    text.failed_eyebrow.to_owned(),
                    text.failed_title.to_owned(),
                    translate_message(reason),
                ];
            }
            Self::Empty => [text.empty_eyebrow, text.empty_title, text.empty_body],
            Self::Indexing => [
                text.indexing_eyebrow,
                text.indexing_title,
                text.indexing_body,
            ],
        };
        [eyebrow.to_owned(), title.to_owned(), body.to_owned()]
    }
}

/// What one worker event shows in the chrome, for the active tab or for a
/// tab that is not showing.
#[derive(Debug, Eq, PartialEq)]
pub struct EventChrome {
    pub source_bytes: Option<u64>,
    pub grid_visible: bool,
    pub progress_visible: bool,
    pub progress_percent: u64,
    /// The empty state to show when the grid is hidden.
    pub empty_state: Option<EmptyKind>,
}

#[must_use]
pub fn event_chrome(event: &WorkerEvent) -> EventChrome {
    let source_bytes = match &event.result {
        WorkerResult::Ready { size } => Some(*size),
        WorkerResult::Failed { .. } => None,
    };
    let (grid_visible, empty_state) = match &event.result {
        WorkerResult::Failed { message } => (false, Some(EmptyKind::Failed(message.clone()))),
        WorkerResult::Ready { .. }
            if event.progress.complete && event.progress.available_rows == 0 =>
        {
            (false, Some(EmptyKind::Empty))
        }
        WorkerResult::Ready { .. } if event.cached_rows > 0 => (true, None),
        WorkerResult::Ready { .. } => (false, Some(EmptyKind::Indexing)),
    };
    EventChrome {
        source_bytes,
        grid_visible,
        progress_visible: !matches!(event.phase, WorkerPhase::Complete | WorkerPhase::Failed)
            || event.sort.as_ref().is_some_and(|s| {
                !matches!(
                    s.phase,
                    leanrows_core::SortPhase::Complete | leanrows_core::SortPhase::Cancelled
                )
            }),
        progress_percent: progress_percent(
            event.progress.scanned_bytes,
            event.progress.source_bytes,
        ),
        empty_state,
    }
}

/// The line under the file name: its size once known.
#[must_use]
pub fn file_meta_text(source_bytes: Option<u64>) -> String {
    source_bytes.map_or_else(
        || strings().file_meta_opening.to_owned(),
        |bytes| fill(strings().file_meta_bytes, &[("bytes", &bytes)]),
    )
}

/// How much of the source was read, from 0 to 100; an empty source is done.
#[must_use]
pub fn progress_percent(scanned_bytes: u64, source_bytes: u64) -> u64 {
    if source_bytes == 0 {
        return 100;
    }
    u64::try_from(u128::from(scanned_bytes).saturating_mul(100) / u128::from(source_bytes))
        .unwrap_or(100)
        .min(100)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::{EmptyKind, event_chrome, file_meta_text, progress_percent};
    use crate::document_engine::UiColumnLayout;
    use crate::model::{CachedRow, DisplayCell, ImmutableRowCache};
    use crate::worker::{WorkerEvent, WorkerPhase, WorkerProgress, WorkerResult};

    fn ready_event() -> WorkerEvent {
        WorkerEvent {
            sort: None,
            reveal_rank: None,
            query_rank: None,
            resumed: None,
            path: PathBuf::from("fixture.log"),
            result: WorkerResult::Ready { size: 12 },
            serial: 7,
            cache: Arc::new(ImmutableRowCache::new(vec![CachedRow::new(
                0,
                vec![DisplayCell::new("1"), DisplayCell::new("row value")],
            )])),
            cache_first_row: 0,
            cached_rows: 1,
            columns: Some(UiColumnLayout::preview()),
            query: None,
            progress: WorkerProgress {
                scanned_bytes: 0,
                source_bytes: 12,
                indexed_rows: 0,
                available_rows: 1,
                complete: false,
            },
            phase: WorkerPhase::ViewportReady,
            source_truncated_rows: 0,
            display_truncated_rows: 0,
            escaped_non_utf8_rows: 0,
            sheets: None,
            separator: None,
            encoding: None,
        }
    }

    #[test]
    fn event_chrome_is_shared_by_active_and_background_tabs() {
        let ready = ready_event();
        let chrome = event_chrome(&ready);
        assert!(chrome.grid_visible && chrome.progress_visible);
        assert_eq!(chrome.empty_state, None);
        assert_eq!(chrome.source_bytes, Some(12));

        let mut failed = ready_event();
        failed.result = WorkerResult::Failed {
            message: String::from("access was denied"),
        };
        failed.phase = WorkerPhase::Failed;
        let chrome = event_chrome(&failed);
        assert!(!chrome.grid_visible && !chrome.progress_visible);
        assert_eq!(
            chrome.empty_state,
            Some(EmptyKind::Failed(String::from("access was denied")))
        );

        let mut empty = ready_event();
        empty.cached_rows = 0;
        empty.progress.complete = true;
        empty.progress.available_rows = 0;
        empty.phase = WorkerPhase::Complete;
        assert_eq!(
            event_chrome(&empty)
                .empty_state
                .map(|kind| kind.text()[0].clone()),
            Some(String::from("EMPTY FILE"))
        );
        assert_eq!(file_meta_text(None), "Opening local file...");
        assert_eq!(file_meta_text(Some(12)), "12 bytes | read-only source");
    }

    #[test]
    fn rows_not_cached_yet_show_the_indexing_state_and_done_hides_the_rule() {
        let mut indexing = ready_event();
        indexing.cached_rows = 0;
        indexing.phase = WorkerPhase::Scanning;
        let chrome = event_chrome(&indexing);
        assert!(!chrome.grid_visible && chrome.progress_visible);
        assert_eq!(chrome.empty_state, Some(EmptyKind::Indexing));

        let mut done = ready_event();
        done.phase = WorkerPhase::Complete;
        done.progress.complete = true;
        done.progress.scanned_bytes = 12;
        let chrome = event_chrome(&done);
        assert!(chrome.grid_visible && !chrome.progress_visible);
        assert_eq!(chrome.progress_percent, 100);
        assert_eq!(EmptyKind::Welcome.text()[0], "LEANROWS");
        assert_eq!(EmptyKind::default(), EmptyKind::Welcome);
    }

    #[test]
    fn progress_is_a_bounded_percent() {
        assert_eq!(progress_percent(0, 0), 100);
        assert_eq!(progress_percent(0, 200), 0);
        assert_eq!(progress_percent(1, 200), 0);
        assert_eq!(progress_percent(2, 200), 1);
        assert_eq!(progress_percent(199, 200), 99);
        assert_eq!(progress_percent(200, 200), 100);
        assert_eq!(progress_percent(400, 200), 100);
        assert_eq!(progress_percent(u64::MAX, 1), 100);
        assert_eq!(progress_percent(u64::MAX / 2, u64::MAX), 49);
    }
}
