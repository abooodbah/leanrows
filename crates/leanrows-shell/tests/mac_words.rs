//! The words the status strip uses for a sort and for the copy limit: the
//! Windows and GTK windows keep theirs, and the macOS app gets its own.
//!
//! The Windows and GTK windows offer Cancel sort in their More menu and copy
//! up to 4,096 rows. The macOS app has no More menu: Cancel sort is in a
//! column header's menu. It copies one row, so it cannot select fewer.
//!
//! One test changes the language shown; the others read the tables by
//! language, so they do not race it.

use std::path::PathBuf;
use std::sync::Arc;

use leanrows_core::{SortDirection, SortMode, SortPhase, SortRequest};
use leanrows_shell::ImmutableRowCache;
use leanrows_shell::columns::HiddenColumns;
use leanrows_shell::localization::{
    Language, MESSAGE_KEYS, Strings, english, set_current, strings_for, translate_message_for,
};
use leanrows_shell::sorting::{CancelSort, sort_status, sort_status_with};
use leanrows_shell::status::{worker_status, worker_status_with};
use leanrows_shell::worker::{
    WorkerEvent, WorkerPhase, WorkerProgress, WorkerResult, WorkerSortState,
};

/// The words the Windows and GTK windows show today, pinned by value.
const KEPT: [(Language, &str, &str, &str); 4] = [
    (
        Language::English,
        "Preparing sort; use More > Cancel sort to stop.",
        "Sorting {sort} | {phase} | {percent}% | Cancel: More > Cancel sort",
        "copied text would exceed the 1 MiB clipboard limit; select fewer rows",
    ),
    (
        Language::ChineseSimplified,
        "正在准备排序；可使用“更多 > 取消排序”停止。",
        "正在排序 {sort} | {phase} | {percent}% | 取消：更多 > 取消排序",
        "复制的文本将超过 1 MiB 的剪贴板上限；请少选一些行",
    ),
    (
        Language::Japanese,
        "並べ替えを準備しています。中止するには [その他] > [並べ替えをキャンセル] を使用してください。",
        "並べ替え中 ({sort}) | {phase} | {percent}% | キャンセル：[その他] > [並べ替えをキャンセル]",
        "コピーするテキストがクリップボードの上限 1 MiB を超えます。選択する行を減らしてください",
    ),
    (
        Language::Russian,
        "Подготовка сортировки; чтобы остановить, выберите «Ещё» > «Отменить сортировку».",
        "Сортировка: {sort} | {phase} | {percent}% | Отмена: «Ещё» > «Отменить сортировку»",
        "скопированный текст превысит предел буфера обмена в 1 MiB; выберите меньше строк",
    ),
];

/// The More menu's name in each language, as the Windows and GTK words
/// write it.
fn more_menu(language: Language) -> &'static str {
    match language {
        Language::English => "More",
        Language::ChineseSimplified => "更多",
        Language::Japanese => "その他",
        Language::Russian => "Ещё",
    }
}

/// A menu item's words without the Windows access key: "&Cancel sort" and
/// "取消排序(&C)" become "Cancel sort" and "取消排序".
fn menu_words(title: &str) -> String {
    let mut words = title.to_owned();
    if let Some(start) = words.find("(&")
        && words[start..].find(')') == Some(3)
    {
        words.replace_range(start..start + 4, "");
    }
    words.replace('&', "")
}

/// How the shared list names the gesture that opens a column header's
/// menu, as it reads inside a sentence: "right-click a column header".
fn header_gesture(text: &Strings) -> String {
    let gesture = text.gesture_right_click_header;
    let mut letters = gesture.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

fn sorting_event(phase: SortPhase) -> WorkerEvent {
    WorkerEvent {
        path: PathBuf::from("rows.csv"),
        result: WorkerResult::Ready { size: 400 },
        serial: 3,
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
            serial: 3,
            request: Some(SortRequest {
                column: 1,
                mode: SortMode::Text,
                direction: SortDirection::Ascending,
            }),
            committed: None,
            phase,
            scanned_bytes: 100,
            source_bytes: 400,
            error: None,
        }),
        reveal_rank: None,
        query_rank: None,
        resumed: None,
    }
}

#[test]
fn the_windows_and_gtk_words_are_unchanged() {
    for (language, preparing, progress, copy) in KEPT {
        let text = strings_for(language);
        assert_eq!(text.sort_preparing, preparing, "{}", language.tag());
        assert_eq!(text.sort_progress, progress, "{}", language.tag());
        assert_eq!(text.copy_too_large, copy, "{}", language.tag());
    }
    assert_eq!(CancelSort::default(), CancelSort::InMoreMenu);
}

#[test]
fn the_mac_copy_limit_gives_no_advice_and_arrives_in_every_language() {
    assert!(MESSAGE_KEYS.contains(&"mac_copy_too_large"));
    for language in Language::ALL {
        let text = strings_for(language);
        let mac = text.mac_copy_too_large;
        // The same words as the Windows and GTK message, up to its advice.
        assert!(
            text.copy_too_large.starts_with(mac) && mac.len() < text.copy_too_large.len(),
            "{}: {mac}",
            language.tag()
        );
        assert!(mac.contains("1 MiB"), "{}: {mac}", language.tag());
        assert_eq!(
            translate_message_for(language, english().mac_copy_too_large),
            mac,
            "{}",
            language.tag()
        );
    }
}

/// The macOS words name the column header's menu and its Cancel sort item,
/// in each language, and never the More menu. The Windows and GTK status
/// for the same sort is unchanged.
#[test]
fn the_mac_sort_words_name_the_header_menu_in_every_language() {
    for language in Language::ALL {
        set_current(language);
        let text = strings_for(language);
        let cancel = menu_words(text.menu_cancel_sort);
        let gesture = header_gesture(text);
        let more = more_menu(language);
        let preparing = CancelSort::InHeaderMenu.preparing();
        assert_eq!(preparing, text.mac_sort_preparing, "{}", language.tag());
        let event = sorting_event(SortPhase::Merging);
        let progress = sort_status_with(&event, HiddenColumns::NONE, CancelSort::InHeaderMenu)
            .unwrap_or_default();
        let shown = worker_status_with(&event, None, HiddenColumns::NONE, CancelSort::InHeaderMenu);
        assert_eq!(shown, progress, "{}", language.tag());
        for words in [preparing, progress.as_str()] {
            assert!(words.contains(&cancel), "{}: {words}", language.tag());
            assert!(words.contains(&gesture), "{}: {words}", language.tag());
            assert!(!words.contains(more), "{}: {words}", language.tag());
        }
        assert!(progress.contains("25%"), "{}: {progress}", language.tag());
        assert!(progress.contains(text.sort_phase_merging), "{progress}");

        // The Windows and GTK words, through the same code.
        assert_eq!(CancelSort::InMoreMenu.preparing(), text.sort_preparing);
        let windows = sort_status(&event, HiddenColumns::NONE).unwrap_or_default();
        assert_eq!(
            sort_status_with(&event, HiddenColumns::NONE, CancelSort::InMoreMenu),
            Some(windows.clone())
        );
        assert_eq!(worker_status(&event, None, HiddenColumns::NONE), windows);
        assert!(windows.contains(more), "{}: {windows}", language.tag());
        assert!(!windows.contains(&gesture), "{}: {windows}", language.tag());
    }
    set_current(Language::English);
    let english_progress = sort_status(&sorting_event(SortPhase::Extracting), HiddenColumns::NONE);
    assert_eq!(
        english_progress.as_deref(),
        Some("Sorting column 2 / Text / Ascending | Extracting | 25% | Cancel: More > Cancel sort")
    );
}
