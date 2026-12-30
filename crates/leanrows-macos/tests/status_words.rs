//! The Mac status strip names the column header's menu for Cancel sort and
//! gives no advice at the copy limit, in each language. This is the only
//! test in this file, so it can change the language shown.

use std::path::PathBuf;
use std::sync::Arc;

use leanrows_core::{SortDirection, SortMode, SortPhase, SortRequest};
use leanrows_macos::status_words::{
    CANCEL_SORT, copy_too_large, event_status, failed, sort_preparing,
};
use leanrows_shell::ImmutableRowCache;
use leanrows_shell::columns::HiddenColumns;
use leanrows_shell::localization::{Language, Strings, english, fill, set_current, strings_for};
use leanrows_shell::sorting::CancelSort;
use leanrows_shell::worker::{
    WorkerEvent, WorkerPhase, WorkerProgress, WorkerResult, WorkerSortState,
};

/// The header menu's Cancel sort item, as the Mac menu shows it, without
/// the Windows access key: "&Cancel sort" and "取消排序(&C)" become
/// "Cancel sort" and "取消排序".
fn cancel_item(text: &Strings) -> String {
    let title = text.menu_cancel_sort;
    let without_key = match title.find("(&") {
        Some(start) => format!("{}{}", &title[..start], &title[start + 4..]),
        None => title.to_owned(),
    };
    without_key.replace('&', "")
}

/// The shared list's gesture for the header menu, as it reads in a
/// sentence: "right-click a column header".
fn header_gesture(text: &Strings) -> String {
    let mut letters = text.gesture_right_click_header.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// The More menu's name in the Windows and GTK words.
fn more_menu(language: Language) -> &'static str {
    match language {
        Language::English => "More",
        Language::ChineseSimplified => "更多",
        Language::Japanese => "その他",
        Language::Russian => "Ещё",
    }
}

fn sorting_event() -> WorkerEvent {
    WorkerEvent {
        path: PathBuf::from("rows.csv"),
        result: WorkerResult::Ready { size: 400 },
        serial: 5,
        cache: Arc::new(ImmutableRowCache::new(Vec::new())),
        cache_first_row: 0,
        cached_rows: 0,
        columns: None,
        progress: WorkerProgress {
            scanned_bytes: 400,
            source_bytes: 400,
            indexed_rows: 9,
            available_rows: 9,
            complete: true,
        },
        phase: WorkerPhase::Complete,
        source_truncated_rows: 0,
        display_truncated_rows: 0,
        escaped_non_utf8_rows: 0,
        query: None,
        sheets: None,
        separator: None,
        encoding: None,
        sort: Some(WorkerSortState {
            serial: 5,
            request: Some(SortRequest {
                column: 0,
                mode: SortMode::Numeric,
                direction: SortDirection::Descending,
            }),
            committed: None,
            phase: SortPhase::SortingRuns,
            scanned_bytes: 200,
            source_bytes: 400,
            error: None,
        }),
        reveal_rank: None,
        query_rank: None,
        resumed: None,
    }
}

#[test]
fn the_mac_status_names_the_header_menu_and_gives_no_copy_advice_in_each_language() {
    assert_eq!(CANCEL_SORT, CancelSort::InHeaderMenu);
    for language in Language::ALL {
        set_current(language);
        let text = strings_for(language);
        let tag = language.tag();
        let cancel = cancel_item(text);
        let gesture = header_gesture(text);
        let more = more_menu(language);

        let preparing = sort_preparing();
        let running = event_status(&sorting_event(), None, HiddenColumns::NONE);
        assert!(running.contains("50%"), "{tag}: {running}");
        for words in [preparing, running.as_str()] {
            assert!(words.contains(&cancel), "{tag}: {words}");
            assert!(words.contains(&gesture), "{tag}: {words}");
            assert!(!words.contains(more), "{tag}: {words}");
        }

        // The copy limit in the language shown, without the advice to
        // select fewer rows.
        let copy = copy_too_large();
        assert_eq!(
            copy,
            fill(
                text.status_copy_failed,
                &[("error", &text.mac_copy_too_large)]
            ),
            "{tag}"
        );
        let windows = failed(text.status_copy_failed, &english().copy_too_large);
        assert_ne!(copy, windows, "{tag}");
        assert!(windows.starts_with(&copy), "{tag}: {windows}");
        if language != Language::English {
            assert!(
                !copy.contains(english().mac_copy_too_large),
                "{tag}: {copy}"
            );
        }
    }
    set_current(Language::English);
}
