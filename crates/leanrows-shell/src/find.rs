//! Find, Go to row and Copy rules every shell shares: which search a
//! worker answer belongs to, the Find status words, the row number parser
//! and the limits. Moved from the Windows shell so the GTK window behaves
//! and speaks the same.

use crate::chrome::progress_percent;
use crate::localization::{fill, strings, translate_message};
use crate::worker::{QueryDirection, WorkerEvent, WorkerQueryPhase, WorkerQueryState};

/// The most rows one copy takes.
pub const MAX_COPY_ROWS: usize = 4_096;
/// The most bytes one copy puts on the clipboard (UTF-16 on Windows).
pub const MAX_COPY_BYTES: usize = 1_024 * 1_024;
/// Find text must be shorter than this many UTF-16 units.
pub const MAX_FIND_UTF16_UNITS: usize = 1_024;

/// The search the window runs: the worker's serial for it, and what it
/// looks for.
#[derive(Debug, Eq, PartialEq)]
pub struct ActiveFind {
    pub query_serial: u64,
    pub needle: Vec<u8>,
    pub case_sensitive: bool,
}

/// The match the window last moved to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RevealedMatch {
    pub query_serial: u64,
    pub hit_index: u64,
    pub absolute_row: u64,
}

/// The match a worker answer asks the window to show: only for the
/// window's own search, and only when a match is ready.
#[must_use]
pub fn query_match_to_reveal(
    event: &WorkerEvent,
    active: Option<&ActiveFind>,
) -> Option<RevealedMatch> {
    let query = event.query.as_ref()?;
    if active.is_none_or(|active| active.query_serial != query.query_serial) {
        return None;
    }
    if query.phase != WorkerQueryPhase::MatchReady {
        return None;
    }
    Some(RevealedMatch {
        query_serial: query.query_serial,
        hit_index: query.active_hit_index?,
        absolute_row: event.query_rank.or(query.active_row)?,
    })
}

/// "next" or "previous", for the status line.
#[must_use]
pub fn query_direction_label(direction: QueryDirection) -> &'static str {
    match direction {
        QueryDirection::Next => strings().find_next_word,
        QueryDirection::Previous => strings().find_previous_word,
    }
}

/// How the search compares letters, for the status line.
#[must_use]
pub fn query_mode_description(case_sensitive: bool) -> &'static str {
    if case_sensitive {
        strings().find_exact_case
    } else {
        strings().find_ascii_case
    }
}

/// The status line after F3 or Shift+F3.
#[must_use]
pub fn find_requested(direction: QueryDirection, case_sensitive: bool) -> String {
    fill(
        strings().find_requested,
        &[
            ("direction", &query_direction_label(direction)),
            ("mode", &query_mode_description(case_sensitive)),
        ],
    )
}

/// The status line while Find runs or has a match.
#[must_use]
pub fn query_status(query: &WorkerQueryState, case_sensitive: bool) -> String {
    let text = strings();
    let phase = match query.phase {
        WorkerQueryPhase::Searching => text.find_phase_searching,
        WorkerQueryPhase::MatchReady => text.find_phase_match_ready,
        WorkerQueryPhase::Complete => text.find_phase_complete,
        WorkerQueryPhase::QuotaExceeded => text.find_phase_quota,
        WorkerQueryPhase::Failed => text.find_phase_failed,
    };
    let percent = progress_percent(query.scanned_bytes, query.source_bytes);
    let active = match (query.active_hit_index, query.active_row) {
        (Some(hit), Some(row)) => fill(
            text.find_active_match,
            &[
                ("number", &hit.saturating_add(1)),
                ("row", &row.saturating_add(1)),
            ],
        ),
        _ => String::new(),
    };
    let reload = if failure_requires_reload(&query.message) {
        text.find_file_changed
    } else {
        ""
    };
    fill(
        text.find_status,
        &[
            ("phase", &phase),
            ("message", &translate_message(&query.message)),
            ("scanned", &query.scanned_bytes),
            ("total", &query.source_bytes),
            ("percent", &percent),
            ("hits", &query.stored_hits),
            ("active", &active),
            ("mode", &query_mode_description(case_sensitive)),
            ("reload", &reload),
        ],
    )
}

/// Whether a worker failure means the file changed under it, so the user
/// must reload.
#[must_use]
pub fn failure_requires_reload(message: &str) -> bool {
    let folded = message.to_ascii_lowercase();
    folded.contains("source changed")
        || folded.contains("snapshot is no longer trustworthy")
        || folded.contains("open document changed")
}

/// The zero-based row for a typed 1-based row number, given as UTF-16
/// units: decimal digits only, at least 1, within 64 bits.
///
/// # Errors
/// The message to show when the text is empty, holds anything but digits,
/// is 0, or is too large.
pub fn parse_one_based_row(input: &[u16]) -> Result<u64, &'static str> {
    let text = strings();
    if input.is_empty() {
        return Err(text.goto_empty);
    }
    let mut value = 0_u64;
    for unit in input {
        let digit = match *unit {
            48..=57 => u64::from(*unit - 48),
            _ => return Err(text.goto_digits),
        };
        value = value
            .checked_mul(10)
            .and_then(|current| current.checked_add(digit))
            .ok_or(text.goto_too_large)?;
    }
    value.checked_sub(1).ok_or(text.goto_zero)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::{
        ActiveFind, RevealedMatch, failure_requires_reload, parse_one_based_row,
        query_match_to_reveal, query_status,
    };
    use crate::worker::{
        WorkerEvent, WorkerPhase, WorkerProgress, WorkerQueryPhase, WorkerQueryState, WorkerResult,
    };
    use crate::{CachedRow, DisplayCell, ImmutableRowCache};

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
            columns: Some(crate::document_engine::UiColumnLayout::preview()),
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

    fn match_ready() -> WorkerQueryState {
        WorkerQueryState {
            query_serial: 19,
            phase: WorkerQueryPhase::MatchReady,
            scanned_bytes: 50,
            source_bytes: 100,
            stored_hits: 4,
            active_hit_index: Some(2),
            active_row: Some(41),
            message: String::from("Match 3 (4 stored)."),
        }
    }

    #[test]
    fn query_status_and_match_reveal_are_explicit_and_stale_safe() {
        let query = match_ready();
        let status = query_status(&query, false);
        assert!(status.contains("match 3 at row 42"));
        assert!(status.contains("50%"));
        assert!(status.contains("raw UTF-8 bytes"));
        assert!(status.contains("ASCII-only case-insensitive; non-ASCII bytes remain exact"));
        let mut changed = query.clone();
        changed.phase = WorkerQueryPhase::Failed;
        changed.message = String::from("Search stopped because the source changed");
        assert!(query_status(&changed, false).contains("automatic reload is disabled"));

        let mut event = ready_event();
        event.query = Some(query);
        let active = ActiveFind {
            query_serial: 19,
            needle: b"row".to_vec(),
            case_sensitive: false,
        };
        assert_eq!(
            query_match_to_reveal(&event, Some(&active)),
            Some(RevealedMatch {
                query_serial: 19,
                hit_index: 2,
                absolute_row: 41,
            })
        );
        let stale = ActiveFind {
            query_serial: 20,
            needle: b"row".to_vec(),
            case_sensitive: false,
        };
        assert_eq!(query_match_to_reveal(&event, Some(&stale)), None);
    }

    #[test]
    fn one_based_row_parser_is_checked_across_u64_boundaries() {
        assert_eq!(parse_one_based_row(&[49]), Ok(0));
        assert_eq!(parse_one_based_row(&[49, 48, 48]), Ok(99));
        let maximum: Vec<u16> = u64::MAX.to_string().encode_utf16().collect();
        assert_eq!(parse_one_based_row(&maximum), Ok(u64::MAX - 1));
        let overflow: Vec<u16> = "18446744073709551616".encode_utf16().collect();
        assert!(parse_one_based_row(&overflow).is_err());
        assert!(parse_one_based_row(&[48]).is_err());
        assert!(parse_one_based_row(&[49, 32]).is_err());
        assert!(parse_one_based_row(&[]).is_err());
    }

    #[test]
    fn a_changed_file_asks_for_a_reload() {
        assert!(failure_requires_reload(
            "the open document changed (RevisionChanged)"
        ));
        assert!(failure_requires_reload(
            "the open document snapshot is no longer trustworthy"
        ));
        assert!(!failure_requires_reload("access was denied"));
    }
}
