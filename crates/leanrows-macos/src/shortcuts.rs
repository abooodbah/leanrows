//! Every keyboard shortcut and pointer action of the macOS app: the list the
//! settings window shows, and the key equivalents the menus are built from.
//!
//! The rows, their order and their words are the shared list,
//! [`leanrows_shell::shortcuts::SHORTCUTS`], which the Windows and GTK apps
//! show too. What is the macOS app's own is [`MAC_KEYS`]: for each shared
//! row, the macOS keys that do it, written as macOS menus write them, and the
//! menu item each key triggers. A shared row with no macOS keys is left out
//! of the list rather than listed and broken; a row with two (Cmd+R and F5)
//! is listed once for each.

use std::sync::LazyLock;

use leanrows_shell::localization::Strings;
use leanrows_shell::shortcuts::SHORTCUTS as SHARED;

/// The modifier keys of a key equivalent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Modifiers {
    None,
    Command,
    CommandShift,
    Shift,
    Control,
    ControlShift,
    Option,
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
    /// Find compares letters exactly; a menu item with no key.
    MatchCase,
    /// Shows every hidden column; a menu item with no key.
    ShowAllColumns,
    /// A workbook's next or previous shown sheet; menu items with no key.
    NextSheet,
    PreviousSheet,
}

/// The key equivalent a menu item carries: the character `AppKit` matches
/// and its modifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuKey {
    pub command: Command,
    pub key: &'static str,
    pub modifiers: Modifiers,
}

/// One string of a language's table.
pub type Text = fn(&Strings) -> &'static str;

/// One macOS key for a shared row.
#[derive(Clone, Copy, Debug)]
pub struct MacKey {
    /// The keys as the list shows them, or `None` for the shared row's own
    /// words: a gesture, or a key named the same on a Mac (Page Up, Esc).
    name: Option<&'static str>,
    /// Words from the shell's tables in place of the shared ones: the name
    /// of a macOS menu that does what a Windows menu does.
    text: Option<Text>,
    /// The menu item the key triggers, if it is a menu command.
    menu: Option<MenuKey>,
}

/// How the macOS app offers one shared row.
#[derive(Clone, Copy, Debug)]
pub struct MacKeys {
    /// The shared row's keys in English, which a test holds against the
    /// shared list so that a row added or moved there is noticed here.
    pub windows: &'static str,
    keys: &'static [MacKey],
}

const SAME: MacKey = MacKey {
    name: None,
    text: None,
    menu: None,
};

const fn named(name: &'static str) -> MacKey {
    MacKey {
        name: Some(name),
        text: None,
        menu: None,
    }
}

const fn worded(text: Text) -> MacKey {
    MacKey {
        name: None,
        text: Some(text),
        menu: None,
    }
}

const fn menu(
    name: &'static str,
    command: Command,
    key: &'static str,
    modifiers: Modifiers,
) -> MacKey {
    MacKey {
        name: Some(name),
        text: None,
        menu: Some(MenuKey {
            command,
            key,
            modifiers,
        }),
    }
}

const fn row(windows: &'static str, keys: &'static [MacKey]) -> MacKeys {
    MacKeys { windows, keys }
}

/// `AppKit`'s characters for the function keys (`NSF1FunctionKey` and the
/// rest).
pub const F3_KEY: &str = "\u{F706}";
pub const F5_KEY: &str = "\u{F708}";
pub const F1_KEY: &str = "\u{F704}";
pub const LEFT_ARROW_KEY: &str = "\u{F702}";
pub const RIGHT_ARROW_KEY: &str = "\u{F703}";
const TAB_KEY: &str = "\t";

/// The macOS keys for each shared row, in the shared list's order. Command
/// takes Ctrl's place; Cmd+L is go to row and Cmd+G the next match, as in
/// Mac apps; Cmd+, opens the settings as in every Mac app.
pub const MAC_KEYS: [MacKeys; SHARED.len()] = [
    row(
        "Ctrl+O",
        &[menu("⌘O", Command::Open, "o", Modifiers::Command)],
    ),
    row(
        "F5",
        &[
            menu("⌘R", Command::Reload, "r", Modifiers::Command),
            menu("F5", Command::Reload, F5_KEY, Modifiers::None),
        ],
    ),
    // Option and the arrow keys, as Excel for Mac moves between sheets;
    // the grid's own arrows have no Option.
    row(
        "Alt+Page Down",
        &[menu(
            "⌥→",
            Command::NextSheet,
            RIGHT_ARROW_KEY,
            Modifiers::Option,
        )],
    ),
    row(
        "Alt+Page Up",
        &[menu(
            "⌥←",
            Command::PreviousSheet,
            LEFT_ARROW_KEY,
            Modifiers::Option,
        )],
    ),
    row(
        "Ctrl+C",
        &[menu("⌘C", Command::CopyRows, "c", Modifiers::Command)],
    ),
    row(
        "Ctrl+G",
        &[menu("⌘L", Command::GoTo, "l", Modifiers::Command)],
    ),
    row("Arrow keys", &[SAME]),
    row("Page Up", &[SAME]),
    row("Page Down", &[SAME]),
    row(
        "Ctrl++",
        &[menu("⌘+", Command::ZoomIn, "=", Modifiers::Command)],
    ),
    row(
        "Ctrl+-",
        &[menu("⌘-", Command::ZoomOut, "-", Modifiers::Command)],
    ),
    row(
        "Ctrl+0",
        &[menu("⌘0", Command::ActualSize, "0", Modifiers::Command)],
    ),
    // Its words name Ctrl.
    row("Ctrl+wheel", &[]),
    row(
        "Ctrl+F",
        &[menu("⌘F", Command::Find, "f", Modifiers::Command)],
    ),
    row(
        "F3",
        &[
            menu("⌘G", Command::FindNext, "g", Modifiers::Command),
            menu("F3", Command::FindNext, F3_KEY, Modifiers::None),
        ],
    ),
    row(
        "Shift+F3",
        &[
            menu("⇧⌘G", Command::FindPrevious, "g", Modifiers::CommandShift),
            menu("⇧F3", Command::FindPrevious, F3_KEY, Modifiers::Shift),
        ],
    ),
    row("Enter", &[named("Return")]),
    row("Shift+Enter", &[named("⇧Return")]),
    row("Esc", &[SAME]),
    row("Click a column header", &[SAME]),
    row("Right-click a column header", &[SAME]),
    row("Click Row", &[SAME]),
    // There is no More menu: the header and its menu sort, and the
    // Columns menu hides and shows columns.
    row("More menu", &[]),
    row("Right-click a column header", &[SAME]),
    row("More menu", &[worded(|s| s.group_columns)]),
    row(
        "Ctrl+Tab",
        &[menu("⌃Tab", Command::NextTab, TAB_KEY, Modifiers::Control)],
    ),
    row(
        "Ctrl+Shift+Tab",
        &[menu(
            "⌃⇧Tab",
            Command::PreviousTab,
            TAB_KEY,
            Modifiers::ControlShift,
        )],
    ),
    // The native tab bar has its own keys and pointer actions.
    row("Ctrl+Page Down", &[]),
    row("Ctrl+Page Up", &[]),
    row("Ctrl+1 to Ctrl+8", &[named("⌘1 … ⌘8")]),
    row(
        "Ctrl+9",
        &[menu("⌘9", Command::LastTab, "9", Modifiers::Command)],
    ),
    row(
        "Ctrl+W",
        &[menu("⌘W", Command::CloseTab, "w", Modifiers::Command)],
    ),
    row("Ctrl+F4", &[]),
    row("Middle click", &[]),
    row("Left or right arrow", &[]),
    row(
        "Ctrl+Shift+T",
        &[menu(
            "⇧⌘T",
            Command::ChangeTheme,
            "t",
            Modifiers::CommandShift,
        )],
    ),
    row(
        "Ctrl+/",
        &[menu("⌘,", Command::Settings, ",", Modifiers::Command)],
    ),
    row(
        "F1",
        &[menu("F1", Command::Settings, F1_KEY, Modifiers::None)],
    ),
    row("Esc", &[SAME]),
    row("Tab", &[SAME]),
    row("Shift+Tab", &[named("⇧Tab")]),
    // The settings window chooses the theme with a pop-up.
    row("Up or down arrow", &[]),
    row("Drop files", &[SAME]),
];

/// One row of the macOS list: a shared row and one of its macOS keys.
#[derive(Clone, Copy, Debug)]
pub struct Shortcut {
    /// The shared row's place in [`SHARED`].
    shared: usize,
    key: MacKey,
    /// The menu item this row's keys trigger, if it is a menu command.
    pub menu: Option<MenuKey>,
}

impl Shortcut {
    #[must_use]
    pub fn group(&self, strings: &Strings) -> &'static str {
        SHARED[self.shared].group(strings)
    }

    #[must_use]
    pub fn keys(&self, strings: &Strings) -> &'static str {
        match (self.key.name, self.key.text) {
            (Some(name), _) => name,
            (None, Some(text)) => text(strings),
            (None, None) => SHARED[self.shared].keys(strings),
        }
    }

    #[must_use]
    pub fn action(&self, strings: &Strings) -> &'static str {
        SHARED[self.shared].action(strings)
    }
}

/// The list in the order the settings window shows it.
pub static SHORTCUTS: LazyLock<Vec<Shortcut>> = LazyLock::new(|| {
    MAC_KEYS
        .iter()
        .enumerate()
        .flat_map(|(shared, mac)| {
            mac.keys.iter().map(move |key| Shortcut {
                shared,
                key: *key,
                menu: key.menu,
            })
        })
        .collect()
});

/// Each menu key in list order, and whether it is the first key of its
/// command: the one its menu item shows. Further keys for the same command
/// are hidden items.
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
    for entry in SHORTCUTS.iter() {
        let group = entry.group(strings);
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{Command, MAC_KEYS, Modifiers, SHARED, SHORTCUTS, groups, menu_keys};
    use leanrows_shell::localization::{Language, english, strings_for};
    use std::collections::BTreeSet;

    #[test]
    fn the_table_lines_up_with_the_shared_list() {
        for (index, (mac, shared)) in MAC_KEYS.iter().zip(SHARED.iter()).enumerate() {
            assert_eq!(mac.windows, shared.keys(english()), "shared row {index}");
        }
    }

    #[test]
    fn no_key_name_is_a_windows_one() {
        for entry in SHORTCUTS.iter() {
            let keys = entry.keys(english());
            for windows in ["Ctrl", "Alt", "Enter", "Middle"] {
                assert!(!keys.contains(windows), "{keys}");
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
            assert_eq!(groups(strings).len(), 8, "{language:?}");
            for entry in SHORTCUTS.iter() {
                assert!(!entry.keys(strings).is_empty());
                assert!(!entry.action(strings).is_empty());
            }
        }
        assert_eq!(groups(english())[0], "File");
    }
}
