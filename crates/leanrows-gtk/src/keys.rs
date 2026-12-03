//! The window's keyboard shortcuts for files and tabs, as GTK triggers,
//! each tied to the key names the shared shortcut list shows.

/// What a shortcut does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Open,
    CloseTab,
    NextTab,
    PreviousTab,
    /// Ctrl+1 to Ctrl+8 by position; Ctrl+9 the last tab.
    Tab(u8),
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

/// Every file and tab shortcut. Shift+Tab reaches GTK as `ISO_Left_Tab`.
/// Ctrl+1 to Ctrl+8 share one row of the shared list, so their key names
/// are empty here.
pub const ACCELERATORS: [Accelerator; 16] = [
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
    key("<Control>1", "", Command::Tab(1)),
    key("<Control>2", "", Command::Tab(2)),
    key("<Control>3", "", Command::Tab(3)),
    key("<Control>4", "", Command::Tab(4)),
    key("<Control>5", "", Command::Tab(5)),
    key("<Control>6", "", Command::Tab(6)),
    key("<Control>7", "", Command::Tab(7)),
    key("<Control>8", "", Command::Tab(8)),
    key("<Control>9", "Ctrl+9", Command::Tab(9)),
];

#[cfg(test)]
mod tests {
    use leanrows_shell::localization::english;
    use leanrows_shell::shortcuts::SHORTCUTS;

    use super::{ACCELERATORS, Command};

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
        }
    }

    #[test]
    fn every_named_shortcut_is_a_row_of_the_shared_list_with_the_same_action() {
        let rows = shared_rows();
        for accelerator in ACCELERATORS.iter().filter(|item| !item.keys.is_empty()) {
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
            let found: Vec<Command> = ACCELERATORS
                .iter()
                .filter(|item| item.trigger == trigger)
                .map(|item| item.command)
                .collect();
            assert_eq!(found, [Command::Tab(number)], "{trigger}");
        }
    }

    #[test]
    fn triggers_are_unique() {
        for (index, accelerator) in ACCELERATORS.iter().enumerate() {
            assert!(
                ACCELERATORS[index + 1..]
                    .iter()
                    .all(|other| other.trigger != accelerator.trigger),
                "{} is listed twice",
                accelerator.trigger
            );
        }
    }
}
