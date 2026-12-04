//! The window's keyboard shortcuts, as GTK triggers, each tied to the key
//! names the shared shortcut list shows.
//!
//! Two tables, for two moments of a key press:
//! - [`ACCELERATORS`], the file, sheet, tab, theme and settings keys, are
//!   taken before any widget sees the key, so the tab strip does not take
//!   Ctrl+Page Up for itself, the grid does not take Alt+Page Down as Page
//!   Down, and a text box does not take Ctrl+/ (GTK's select all). They
//!   stand down while an input method is composing in the Find box, and
//!   the sheet keys stand down while a text box has the keyboard.
//! - [`LATE_ACCELERATORS`], Find, Go to row, Copy, Reload and zoom, are
//!   taken after the focused widget and its input method had the key. So
//!   Ctrl+C in a text box copies the box's text, and an input method keeps
//!   the keys it uses while composing.

/// What a shortcut does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Open,
    CloseTab,
    NextTab,
    PreviousTab,
    /// Ctrl+1 to Ctrl+8 by position; Ctrl+9 the last tab.
    Tab(u8),
    /// The next shown sheet of a workbook, wrapping.
    NextSheet,
    /// The previous shown sheet of a workbook, wrapping.
    PreviousSheet,
    Find,
    FindNext,
    FindPrevious,
    GoTo,
    Reload,
    Copy,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    /// The next theme, as the theme button.
    ChangeTheme,
    /// Opens or closes the settings panel.
    Settings,
}

/// One shortcut: the GTK trigger, the key names in the shared list, and the
/// command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Accelerator {
    pub trigger: &'static str,
    pub keys: &'static str,
    pub command: Command,
}

const fn key(trigger: &'static str, keys: &'static str, command: Command) -> Accelerator {
    Accelerator {
        trigger,
        keys,
        command,
    }
}

/// Every file, sheet, tab, theme and settings shortcut. Shift+Tab reaches
/// GTK as `ISO_Left_Tab`. Ctrl+1 to Ctrl+8 share one row of the shared
/// list, so their key names are empty here.
pub const ACCELERATORS: [Accelerator; 21] = [
    key("<Control>o", "Ctrl+O", Command::Open),
    key("<Control>w", "Ctrl+W", Command::CloseTab),
    key("<Control>F4", "Ctrl+F4", Command::CloseTab),
    key("<Control>Tab", "Ctrl+Tab", Command::NextTab),
    key("<Control>Page_Down", "Ctrl+Page Down", Command::NextTab),
    key(
        "<Control><Shift>ISO_Left_Tab",
        "Ctrl+Shift+Tab",
        Command::PreviousTab,
    ),
    key("<Control>Page_Up", "Ctrl+Page Up", Command::PreviousTab),
    key("<Alt>Page_Down", "Alt+Page Down", Command::NextSheet),
    key("<Alt>Page_Up", "Alt+Page Up", Command::PreviousSheet),
    key("<Control>1", "", Command::Tab(1)),
    key("<Control>2", "", Command::Tab(2)),
    key("<Control>3", "", Command::Tab(3)),
    key("<Control>4", "", Command::Tab(4)),
    key("<Control>5", "", Command::Tab(5)),
    key("<Control>6", "", Command::Tab(6)),
    key("<Control>7", "", Command::Tab(7)),
    key("<Control>8", "", Command::Tab(8)),
    key("<Control>9", "Ctrl+9", Command::Tab(9)),
    key("<Control><Shift>t", "Ctrl+Shift+T", Command::ChangeTheme),
    key("<Control>slash", "Ctrl+/", Command::Settings),
    key("F1", "F1", Command::Settings),
];

/// Find, Go to row, Copy, Reload and zoom. The Windows accelerator table
/// also zooms with Ctrl+= and the keypad's plus, minus and 0; those share
/// a row of the shared list with the main key, so their names are empty.
/// GTK matches `<Control>plus` whether or not Shift was needed to type it.
pub const LATE_ACCELERATORS: [Accelerator; 13] = [
    key("<Control>f", "Ctrl+F", Command::Find),
    key("F3", "F3", Command::FindNext),
    key("<Shift>F3", "Shift+F3", Command::FindPrevious),
    key("<Control>g", "Ctrl+G", Command::GoTo),
    key("F5", "F5", Command::Reload),
    key("<Control>c", "Ctrl+C", Command::Copy),
    key("<Control>plus", "Ctrl++", Command::ZoomIn),
    key("<Control>equal", "", Command::ZoomIn),
    key("<Control>KP_Add", "", Command::ZoomIn),
    key("<Control>minus", "Ctrl+-", Command::ZoomOut),
    key("<Control>KP_Subtract", "", Command::ZoomOut),
    key("<Control>0", "Ctrl+0", Command::ZoomReset),
    key("<Control>KP_0", "", Command::ZoomReset),
];

/// The Find box's own keys, taken by the box after its input method: Enter
/// (the box's `activate`), Shift+Enter and Esc.
pub const FIND_BOX_KEYS: [&str; 3] = ["Enter", "Shift+Enter", "Esc"];

/// The settings panel's own key: Esc closes it, taken by the panel when
/// the focus is in it.
pub const SETTINGS_PANEL_KEYS: [&str; 1] = ["Esc"];

/// Keys GTK or the grid handle with no shortcut of ours: Tab and Shift+Tab
/// move the focus, Page Up and Page Down move the grid's rows.
pub const BUILT_IN_KEYS: [&str; 4] = ["Tab", "Shift+Tab", "Page Up", "Page Down"];

#[cfg(test)]
mod tests {
    use leanrows_shell::localization::english;
    use leanrows_shell::shortcuts::SHORTCUTS;

    use super::{
        ACCELERATORS, BUILT_IN_KEYS, Command, FIND_BOX_KEYS, LATE_ACCELERATORS, SETTINGS_PANEL_KEYS,
    };

    /// The shared list's rows as (key names, action words) in English.
    fn shared_rows() -> Vec<(&'static str, &'static str)> {
        let text = english();
        SHORTCUTS
            .iter()
            .map(|row| (row.keys(text), row.action(text)))
            .collect()
    }

    fn action_words(command: Command) -> &'static str {
        let text = english();
        match command {
            Command::Open => text.action_open_files,
            Command::CloseTab => text.action_close_tab,
            Command::NextTab => text.action_next_tab,
            Command::PreviousTab => text.action_previous_tab,
            Command::Tab(9) => text.action_last_tab,
            Command::Tab(_) => text.action_tab_by_position,
            Command::NextSheet => text.action_next_sheet,
            Command::PreviousSheet => text.action_previous_sheet,
            Command::Find => text.action_find,
            Command::FindNext => text.action_next_match,
            Command::FindPrevious => text.action_previous_match,
            Command::GoTo => text.action_goto,
            Command::Reload => text.action_reload,
            Command::Copy => text.action_copy_rows,
            Command::ZoomIn => text.action_zoom_in,
            Command::ZoomOut => text.action_zoom_out,
            Command::ZoomReset => text.action_actual_size,
            Command::ChangeTheme => text.action_change_theme,
            Command::Settings => text.action_settings,
        }
    }

    fn all() -> impl Iterator<Item = &'static super::Accelerator> {
        ACCELERATORS.iter().chain(LATE_ACCELERATORS.iter())
    }

    #[test]
    fn every_named_shortcut_is_a_row_of_the_shared_list_with_the_same_action() {
        let rows = shared_rows();
        for accelerator in all().filter(|item| !item.keys.is_empty()) {
            let wanted = (accelerator.keys, action_words(accelerator.command));
            assert!(
                rows.contains(&wanted),
                "{} is not listed as {wanted:?}",
                accelerator.trigger
            );
        }
    }

    #[test]
    fn the_numbered_tabs_follow_the_shared_gesture_and_nine_is_the_last() {
        let text = english();
        assert!(
            shared_rows().contains(&(text.gesture_tab_numbers, text.action_tab_by_position)),
            "the shared list names Ctrl+1 to Ctrl+8 as one gesture"
        );
        for number in 1..=9_u8 {
            let trigger = format!("<Control>{number}");
            let found: Vec<Command> = all()
                .filter(|item| item.trigger == trigger)
                .map(|item| item.command)
                .collect();
            assert_eq!(found, [Command::Tab(number)], "{trigger}");
        }
    }

    #[test]
    fn triggers_are_unique_across_both_tables() {
        let triggers: Vec<&str> = all().map(|item| item.trigger).collect();
        for (index, trigger) in triggers.iter().enumerate() {
            assert!(
                !triggers[index + 1..].contains(trigger),
                "{trigger} is listed twice"
            );
        }
    }

    #[test]
    fn the_zoom_keys_are_the_windows_tables_and_share_their_rows() {
        let triggers = |command: Command| -> Vec<&str> {
            LATE_ACCELERATORS
                .iter()
                .filter(|item| item.command == command)
                .map(|item| item.trigger)
                .collect()
        };
        assert_eq!(
            triggers(Command::ZoomIn),
            ["<Control>plus", "<Control>equal", "<Control>KP_Add"]
        );
        assert_eq!(
            triggers(Command::ZoomOut),
            ["<Control>minus", "<Control>KP_Subtract"]
        );
        assert_eq!(
            triggers(Command::ZoomReset),
            ["<Control>0", "<Control>KP_0"]
        );
    }

    /// Every named key of the shared list is taken by a shortcut, the Find
    /// box, the settings panel or GTK itself.
    #[test]
    fn every_named_key_of_the_shared_list_is_bound() {
        let text = english();
        let bound: Vec<&str> = all()
            .map(|item| item.keys)
            .chain(BUILT_IN_KEYS)
            .filter(|keys| !keys.is_empty())
            .collect();
        let mut unbound: Vec<(&str, &str)> = Vec::new();
        for row in SHORTCUTS {
            let keys = row.keys(text);
            let named = row.names_keys();
            let in_find_box =
                row.group(text) == text.group_find_box && FIND_BOX_KEYS.contains(&keys);
            let in_panel = row.action(text) == text.action_close_settings
                && SETTINGS_PANEL_KEYS.contains(&keys);
            if named && !in_find_box && !in_panel && !bound.contains(&keys) {
                unbound.push((keys, row.action(text)));
            }
        }
        assert_eq!(unbound, []);
    }
}
