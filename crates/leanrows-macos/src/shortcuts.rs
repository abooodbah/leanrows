//! Every keyboard shortcut and pointer action of the macOS app: the list the
//! settings window shows, and the key equivalents the menus are built from.
//!
//! The words come from the shell's tables (`leanrows_shell::shortcuts`), so
//! the list reads the same as on Windows in all three languages. The keys
//! are the macOS ones, written the way macOS menus write them; key names are
//! the same in every language, as on Windows. Rows the macOS app does not
//! have yet (hiding columns, the More menu, middle click on a tab) are left
//! out rather than listed and broken.

use leanrows_shell::localization::Strings;

/// One string of a language's table.
pub type Text = fn(&Strings) -> &'static str;

/// The modifier keys of a key equivalent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Modifiers {
    None,
    Command,
    CommandShift,
    Shift,
    Control,
    ControlShift,
}

/// What a menu command does. Each has one menu item; some have more keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Open,
    Reload,
    CopyRows,
    GoTo,
    ZoomIn,
    ZoomOut,
    ActualSize,
    Find,
    FindNext,
    FindPrevious,
    NextTab,
    PreviousTab,
    LastTab,
    CloseTab,
    ChangeTheme,
    Settings,
}

/// The key equivalent a menu item carries: the character `AppKit` matches
/// and its modifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuKey {
    pub command: Command,
    pub key: &'static str,
    pub modifiers: Modifiers,
}

/// What a row shows in its key box: key names, or the shell's words for a
/// gesture.
#[derive(Clone, Copy)]
pub enum Keys {
    Name(&'static str),
    Text(Text),
}

/// One row of the list.
#[derive(Clone, Copy)]
pub struct Shortcut {
    group: Text,
    keys: Keys,
    action: Text,
    /// The menu item this row's keys trigger, if it is a menu command.
    pub menu: Option<MenuKey>,
}

impl Shortcut {
    #[must_use]
    pub fn group(&self, strings: &Strings) -> &'static str {
        (self.group)(strings)
    }

    #[must_use]
    pub fn keys(&self, strings: &Strings) -> &'static str {
        match self.keys {
            Keys::Name(name) => name,
            Keys::Text(text) => text(strings),
        }
    }

    #[must_use]
    pub fn action(&self, strings: &Strings) -> &'static str {
        (self.action)(strings)
    }
}

const fn row(group: Text, keys: Keys, action: Text) -> Shortcut {
    Shortcut {
        group,
        keys,
        action,
        menu: None,
    }
}

const fn menu(
    group: Text,
    keys: &'static str,
    action: Text,
    command: Command,
    key: &'static str,
    modifiers: Modifiers,
) -> Shortcut {
    Shortcut {
        group,
        keys: Keys::Name(keys),
        action,
        menu: Some(MenuKey {
            command,
            key,
            modifiers,
        }),
    }
}

/// `AppKit`'s characters for the function and arrow keys
/// (`NSF1FunctionKey` and the rest).
pub const F3_KEY: &str = "\u{F706}";
pub const F5_KEY: &str = "\u{F708}";
pub const F1_KEY: &str = "\u{F704}";
const TAB_KEY: &str = "\t";

/// The list in the order the settings window shows it.
pub const SHORTCUTS: [Shortcut; 33] = [
    menu(
        |s| s.group_file,
        "⌘O",
        |s| s.action_open_files,
        Command::Open,
        "o",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_file,
        "⌘R",
        |s| s.action_reload,
        Command::Reload,
        "r",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_file,
        "F5",
        |s| s.action_reload,
        Command::Reload,
        F5_KEY,
        Modifiers::None,
    ),
    menu(
        |s| s.group_rows,
        "⌘C",
        |s| s.action_copy_rows,
        Command::CopyRows,
        "c",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_rows,
        "⌘L",
        |s| s.action_goto,
        Command::GoTo,
        "l",
        Modifiers::Command,
    ),
    row(
        |s| s.group_rows,
        Keys::Text(|s| s.gesture_arrows),
        |s| s.action_move_rows,
    ),
    row(
        |s| s.group_rows,
        Keys::Name("Page Up"),
        |s| s.action_page_up,
    ),
    row(
        |s| s.group_rows,
        Keys::Name("Page Down"),
        |s| s.action_page_down,
    ),
    menu(
        |s| s.group_rows,
        "⌘+",
        |s| s.action_zoom_in,
        Command::ZoomIn,
        "=",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_rows,
        "⌘-",
        |s| s.action_zoom_out,
        Command::ZoomOut,
        "-",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_rows,
        "⌘0",
        |s| s.action_actual_size,
        Command::ActualSize,
        "0",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_find,
        "⌘F",
        |s| s.action_find,
        Command::Find,
        "f",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_find,
        "⌘G",
        |s| s.action_next_match,
        Command::FindNext,
        "g",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_find,
        "⇧⌘G",
        |s| s.action_previous_match,
        Command::FindPrevious,
        "g",
        Modifiers::CommandShift,
    ),
    menu(
        |s| s.group_find,
        "F3",
        |s| s.action_next_match,
        Command::FindNext,
        F3_KEY,
        Modifiers::None,
    ),
    menu(
        |s| s.group_find,
        "⇧F3",
        |s| s.action_previous_match,
        Command::FindPrevious,
        F3_KEY,
        Modifiers::Shift,
    ),
    row(
        |s| s.group_find_box,
        Keys::Name("Return"),
        |s| s.action_next_match,
    ),
    row(
        |s| s.group_find_box,
        Keys::Name("⇧Return"),
        |s| s.action_previous_match,
    ),
    row(
        |s| s.group_find_box,
        Keys::Name("Esc"),
        |s| s.action_back_to_rows,
    ),
    row(
        |s| s.group_sorting,
        Keys::Text(|s| s.gesture_click_header),
        |s| s.action_sort_header,
    ),
    row(
        |s| s.group_sorting,
        Keys::Text(|s| s.gesture_right_click_header),
        |s| s.action_sort_text_numbers,
    ),
    row(
        |s| s.group_sorting,
        Keys::Text(|s| s.gesture_click_row),
        |s| s.action_restore_order,
    ),
    menu(
        |s| s.group_tabs,
        "⌃Tab",
        |s| s.action_next_tab,
        Command::NextTab,
        TAB_KEY,
        Modifiers::Control,
    ),
    menu(
        |s| s.group_tabs,
        "⌃⇧Tab",
        |s| s.action_previous_tab,
        Command::PreviousTab,
        TAB_KEY,
        Modifiers::ControlShift,
    ),
    row(
        |s| s.group_tabs,
        Keys::Name("⌘1 … ⌘8"),
        |s| s.action_tab_by_position,
    ),
    menu(
        |s| s.group_tabs,
        "⌘9",
        |s| s.action_last_tab,
        Command::LastTab,
        "9",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_tabs,
        "⌘W",
        |s| s.action_close_tab,
        Command::CloseTab,
        "w",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_window,
        "⇧⌘T",
        |s| s.action_change_theme,
        Command::ChangeTheme,
        "t",
        Modifiers::CommandShift,
    ),
    menu(
        |s| s.group_window,
        "⌘,",
        |s| s.action_settings,
        Command::Settings,
        ",",
        Modifiers::Command,
    ),
    menu(
        |s| s.group_window,
        "F1",
        |s| s.action_settings,
        Command::Settings,
        F1_KEY,
        Modifiers::None,
    ),
    row(
        |s| s.group_window,
        Keys::Name("Esc"),
        |s| s.action_close_settings,
    ),
    row(
        |s| s.group_window,
        Keys::Name("Tab"),
        |s| s.action_next_control,
    ),
    row(
        |s| s.group_window,
        Keys::Text(|s| s.gesture_drop_files),
        |s| s.action_open_dropped,
    ),
];

/// The first key equivalent of each command, in list order: the one its
/// menu item shows. Further keys for the same command are hidden items.
#[must_use]
pub fn menu_keys() -> Vec<(MenuKey, bool)> {
    let mut seen: Vec<Command> = Vec::new();
    SHORTCUTS
        .iter()
        .filter_map(|entry| entry.menu)
        .map(|key| {
            let first = !seen.contains(&key.command);
            if first {
                seen.push(key.command);
            }
            (key, first)
        })
        .collect()
}

/// The groups in the order they first appear, in `strings`' language.
#[must_use]
pub fn groups(strings: &Strings) -> Vec<&'static str> {
    let mut groups: Vec<&'static str> = Vec::new();
    for entry in SHORTCUTS {
        let group = entry.group(strings);
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{Command, Modifiers, SHORTCUTS, groups, menu_keys};
    use leanrows_shell::localization::{Language, english, strings_for};
    use std::collections::BTreeSet;

    #[test]
    fn every_row_uses_the_windows_words_for_its_group_and_action() {
        let windows: BTreeSet<(&str, &str)> = leanrows_shell::shortcuts::SHORTCUTS
            .iter()
            .map(|entry| (entry.group(english()), entry.action(english())))
            .collect();
        for entry in SHORTCUTS {
            let pair = (entry.group(english()), entry.action(english()));
            assert!(windows.contains(&pair), "{pair:?} is not a Windows row");
        }
    }

    #[test]
    fn no_key_name_is_a_windows_one() {
        for entry in SHORTCUTS {
            let keys = entry.keys(english());
            for windows in ["Ctrl", "Alt", "Enter", "Middle"] {
                assert!(!keys.contains(windows) || keys == "Ctrl+wheel", "{keys}");
            }
        }
    }

    #[test]
    fn no_two_menu_items_share_a_key() {
        let mut keys = BTreeSet::new();
        for (key, _) in menu_keys() {
            assert!(
                keys.insert((key.key, format!("{:?}", key.modifiers))),
                "{key:?} is used twice"
            );
        }
    }

    #[test]
    fn each_command_shows_its_first_key_and_hides_the_rest() {
        let shown: Vec<Command> = menu_keys()
            .into_iter()
            .filter(|(_, shown)| *shown)
            .map(|(key, _)| key.command)
            .collect();
        let unique: BTreeSet<String> = shown.iter().map(|c| format!("{c:?}")).collect();
        assert_eq!(unique.len(), shown.len());
        let reload: Vec<_> = menu_keys()
            .into_iter()
            .filter(|(key, _)| key.command == Command::Reload)
            .collect();
        assert_eq!(reload.len(), 2);
        assert!(
            reload[0].1 && reload[0].0.key == "r" && reload[0].0.modifiers == Modifiers::Command
        );
        assert!(!reload[1].1);
    }

    #[test]
    fn the_list_reads_in_all_three_languages() {
        for language in Language::ALL {
            let strings = strings_for(language);
            assert_eq!(groups(strings).len(), 7, "{language:?}");
            for entry in SHORTCUTS {
                assert!(!entry.keys(strings).is_empty());
                assert!(!entry.action(strings).is_empty());
            }
        }
        assert_eq!(groups(english())[0], "File");
    }
}
