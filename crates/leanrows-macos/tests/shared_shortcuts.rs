//! The macOS shortcut list follows the shared list in `leanrows-shell`: the
//! same rows, in the same order, in the shared words, leaving out only the
//! rows the macOS app has no key or gesture for.

use std::collections::BTreeMap;

use leanrows_shell::localization::english;

/// Shared rows the macOS app does not offer, by their place in
/// `leanrows_shell::shortcuts::SHORTCUTS` and the Windows keys there: the
/// sheet keys (not wired on the Mac yet), the zoom wheel (its words name
/// Ctrl), the More menu's sort entries (the app sorts from the header and
/// its menu), Ctrl+Page Down and Ctrl+Page Up, Ctrl+F4, middle click and
/// the arrow keys on a tab (the native tab bar has its own), and the arrow
/// keys in the theme list (the settings window uses a pop-up).
const LEFT_OUT: [(usize, &str); 10] = [
    (2, "Alt+Page Down"),
    (3, "Alt+Page Up"),
    (12, "Ctrl+wheel"),
    (22, "More menu"),
    (27, "Ctrl+Page Down"),
    (28, "Ctrl+Page Up"),
    (32, "Ctrl+F4"),
    (33, "Middle click"),
    (34, "Left or right arrow"),
    (41, "Up or down arrow"),
];

fn shared_pairs() -> Vec<(usize, &'static str, &'static str)> {
    let text = english();
    leanrows_shell::shortcuts::SHORTCUTS
        .iter()
        .enumerate()
        .map(|(index, row)| (index, row.group(text), row.action(text)))
        .collect()
}

#[test]
fn the_left_out_rows_are_the_ones_named() {
    let text = english();
    for (index, keys) in LEFT_OUT {
        assert_eq!(
            leanrows_shell::shortcuts::SHORTCUTS[index].keys(text),
            keys,
            "shared row {index} moved"
        );
    }
}

#[test]
fn every_shared_row_but_the_left_out_ones_is_listed() {
    let text = english();
    let mut wanted: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for (index, group, action) in shared_pairs() {
        if !LEFT_OUT.iter().any(|(left_out, _)| *left_out == index) {
            *wanted.entry((group, action)).or_default() += 1;
        }
    }
    let mut listed: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for row in leanrows_macos::shortcuts::SHORTCUTS.iter() {
        *listed
            .entry((row.group(text), row.action(text)))
            .or_default() += 1;
    }
    for (pair, count) in &wanted {
        let found = listed.get(pair).copied().unwrap_or_default();
        assert!(found >= *count, "{pair:?}: {count} shared, {found} listed");
    }
    for pair in listed.keys() {
        assert!(wanted.contains_key(pair), "{pair:?} is not a shared row");
    }
}

#[test]
fn the_rows_keep_the_shared_order() {
    let text = english();
    let shared = shared_pairs();
    let mut last = 0;
    for row in leanrows_macos::shortcuts::SHORTCUTS.iter() {
        let pair = (row.group(text), row.action(text));
        let index = shared
            .iter()
            .filter(|(index, ..)| *index >= last)
            .find(|(_, group, action)| (*group, *action) == pair)
            .map(|(index, ..)| *index);
        assert!(
            index.is_some(),
            "{pair:?} comes before an earlier shared row"
        );
        let Some(index) = index else {
            return;
        };
        last = index;
    }
}
