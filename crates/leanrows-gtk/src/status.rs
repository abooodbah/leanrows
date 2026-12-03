//! The status strip's text for a worker event, in the Windows shell's words:
//! the phase, the rows found, the bytes read and the percent, or the reason
//! a file could not be read.

use leanrows_shell::chrome::progress_percent;
use leanrows_shell::localization::{fill, strings, translate_message};
use leanrows_shell::worker::{WorkerEvent, WorkerPhase, WorkerResult};

/// The status line for `event`.
#[must_use]
pub fn event_status(event: &WorkerEvent) -> String {
    let text = strings();
    if let WorkerResult::Failed { message } = &event.result {
        return fill(
            text.status_read_failed,
            &[("error", &translate_message(message))],
        );
    }
    let progress = event.progress;
    let phase = match event.phase {
        WorkerPhase::ViewportReady => text.phase_rows_ready,
        WorkerPhase::Scanning => text.phase_indexing,
        WorkerPhase::Complete => text.status_ready,
        WorkerPhase::Failed => text.phase_failed,
    };
    fill(
        text.status_rows,
        &[
            ("phase", &phase),
            ("rows", &progress.available_rows),
            ("scanned", &progress.scanned_bytes),
            ("total", &progress.source_bytes),
            (
                "percent",
                &progress_percent(progress.scanned_bytes, progress.source_bytes),
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use leanrows_shell::ImmutableRowCache;
    use leanrows_shell::worker::{WorkerEvent, WorkerPhase, WorkerProgress, WorkerResult};

    use super::event_status;

    fn event(phase: WorkerPhase, scanned: u64) -> WorkerEvent {
        WorkerEvent {
            sort: None,
            reveal_rank: None,
            query_rank: None,
            path: PathBuf::from("rows.csv"),
            result: WorkerResult::Ready { size: 400 },
            serial: 1,
            cache: Arc::new(ImmutableRowCache::default()),
            cache_first_row: 0,
            cached_rows: 0,
            columns: None,
            query: None,
            progress: WorkerProgress {
                scanned_bytes: scanned,
                source_bytes: 400,
                indexed_rows: 7,
                available_rows: 9,
                complete: phase == WorkerPhase::Complete,
            },
            phase,
            source_truncated_rows: 0,
            display_truncated_rows: 0,
            escaped_non_utf8_rows: 0,
            sheets: None,
            separator: None,
            encoding: None,
        }
    }

    #[test]
    fn each_phase_names_itself_with_the_rows_bytes_and_percent() {
        assert_eq!(
            event_status(&event(WorkerPhase::ViewportReady, 100)),
            "Rows ready; indexing | 9 rows | 100 / 400 bytes | 25%"
        );
        assert_eq!(
            event_status(&event(WorkerPhase::Scanning, 399)),
            "Indexing | 9 rows | 399 / 400 bytes | 99%"
        );
        assert_eq!(
            event_status(&event(WorkerPhase::Complete, 400)),
            "Ready | 9 rows | 400 / 400 bytes | 100%"
        );
        assert_eq!(
            event_status(&event(WorkerPhase::Failed, 0)),
            "Failed | 9 rows | 0 / 400 bytes | 0%"
        );
    }

    #[test]
    fn a_failed_read_shows_its_reason() {
        let mut failed = event(WorkerPhase::Failed, 0);
        failed.result = WorkerResult::Failed {
            message: String::from("access was denied"),
        };
        assert_eq!(
            event_status(&failed),
            "Could not read file: access was denied"
        );
    }
}
