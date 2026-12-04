//! The menu bar, built from the shortcut table so that every key the
//! settings window lists is a key the menus answer.
//!
//! Each command has one visible item with its first key; a second key for
//! the same command (F5 beside Cmd+R, F3 beside Cmd+G) is a hidden item that
//! still answers its key. The titles come from the shell's current language,
//! and the bar is built again when the language changes.

use leanrows_shell::localization::{fill, strings};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::shortcuts::{Command, MenuKey, Modifiers, menu_keys};
use leanrows_shell::themes::ThemeMode;

/// Tags of the hidden Cmd+1 to Cmd+8 items: `TAB_TAG_BASE + n` selects tab n.
pub const TAB_TAG_BASE: isize = 100;

/// The command a menu item with `tag` runs.
#[must_use]
pub fn command_for_tag(tag: isize) -> Option<Command> {
    COMMANDS.get(usize::try_from(tag).ok()?).copied()
}

const COMMANDS: [Command; 16] = [
    Command::Open,
    Command::Reload,
    Command::CopyRows,
    Command::GoTo,
    Command::ZoomIn,
    Command::ZoomOut,
    Command::ActualSize,
    Command::Find,
    Command::FindNext,
    Command::FindPrevious,
    Command::NextTab,
    Command::PreviousTab,
    Command::LastTab,
    Command::CloseTab,
    Command::ChangeTheme,
    Command::Settings,
];

/// The tag of the menu item that runs `command`.
#[must_use]
pub fn tag_of(command: Command) -> isize {
    COMMANDS
        .iter()
        .position(|known| *known == command)
        .and_then(|index| isize::try_from(index).ok())
        .unwrap_or(-1)
}

/// A menu title from the shell's tables: without the Windows access-key
/// ampersand, and with an ellipsis character as macOS writes it.
#[must_use]
pub fn plain(title: &str) -> String {
    title.replace('&', "").replace("...", "…")
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Group {
    App,
    File,
    Rows,
    Find,
    Window,
}

const fn group_of(command: Command) -> Group {
    match command {
        Command::Settings => Group::App,
        Command::Open | Command::Reload | Command::CloseTab => Group::File,
        Command::CopyRows
        | Command::GoTo
        | Command::ZoomIn
        | Command::ZoomOut
        | Command::ActualSize => Group::Rows,
        Command::Find | Command::FindNext | Command::FindPrevious => Group::Find,
        Command::NextTab | Command::PreviousTab | Command::LastTab | Command::ChangeTheme => {
            Group::Window
        }
    }
}

fn title_of(command: Command, theme: ThemeMode) -> String {
    let text = strings();
    match command {
        Command::Open => plain(text.menu_open),
        Command::Reload => plain(text.menu_reload),
        Command::CopyRows => plain(text.menu_copy_rows),
        Command::GoTo => plain(text.menu_goto),
        Command::ZoomIn => plain(text.menu_zoom_in),
        Command::ZoomOut => plain(text.menu_zoom_out),
        Command::ActualSize => plain(text.menu_actual_size),
        Command::Find => plain(text.menu_focus_find),
        Command::FindNext => plain(text.menu_find_next),
        Command::FindPrevious => plain(text.menu_find_previous),
        Command::NextTab => plain(text.menu_next_tab),
        Command::PreviousTab => plain(text.action_previous_tab),
        Command::LastTab => plain(text.action_last_tab),
        Command::CloseTab => plain(text.menu_close_tab),
        Command::ChangeTheme => fill(text.menu_theme, &[("theme", &theme.label())]),
        Command::Settings => plain(text.menu_settings),
    }
}

const fn flags(modifiers: Modifiers) -> NSEventModifierFlags {
    match modifiers {
        Modifiers::None => NSEventModifierFlags::empty(),
        Modifiers::Command => NSEventModifierFlags::Command,
        Modifiers::CommandShift => {
            NSEventModifierFlags(NSEventModifierFlags::Command.0 | NSEventModifierFlags::Shift.0)
        }
        Modifiers::Shift => NSEventModifierFlags::Shift,
        Modifiers::Control => NSEventModifierFlags::Control,
        Modifiers::ControlShift => {
            NSEventModifierFlags(NSEventModifierFlags::Control.0 | NSEventModifierFlags::Shift.0)
        }
    }
}

/// Builds the menu bar and puts it in place. `target` receives
/// `menuCommand:` with each item's tag.
pub fn install(mtm: MainThreadMarker, target: &AnyObject, theme: ThemeMode) {
    let text = strings();
    let bar = NSMenu::new(mtm);
    let app_menu = submenu(mtm, &bar, "LeanRows");
    let file = submenu(mtm, &bar, text.group_file);
    let rows = submenu(mtm, &bar, text.group_rows);
    let find = submenu(mtm, &bar, text.group_find);
    let window = submenu(mtm, &bar, text.group_window);
    let menu_for = |group: Group| match group {
        Group::App => &app_menu,
        Group::File => &file,
        Group::Rows => &rows,
        Group::Find => &find,
        Group::Window => &window,
    };

    for (key, shown) in menu_keys() {
        let MenuKey {
            command,
            key,
            modifiers,
        } = key;
        let item = add_item(
            mtm,
            menu_for(group_of(command)),
            &title_of(command, theme),
            Some(sel!(menuCommand:)),
            key,
            Some(target),
        );
        item.setKeyEquivalentModifierMask(flags(modifiers));
        item.setTag(tag_of(command));
        if !shown {
            item.setHidden(true);
            item.setAllowsKeyEquivalentWhenHidden(true);
        }
    }

    // Cmd+1 to Cmd+8 select a tab by its place, as Ctrl+1 to Ctrl+8 on
    // Windows; the settings window lists them as one row.
    for position in 1..=8_isize {
        let item = add_item(
            mtm,
            &window,
            &plain(text.action_tab_by_position),
            Some(sel!(menuCommand:)),
            &position.to_string(),
            Some(target),
        );
        item.setTag(TAB_TAG_BASE + position);
        item.setHidden(true);
        item.setAllowsKeyEquivalentWhenHidden(true);
    }

    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(
        mtm,
        &app_menu,
        &plain(text.menu_exit),
        Some(sel!(terminate:)),
        "q",
        None,
    );
    window.addItem(&NSMenuItem::separatorItem(mtm));
    add_item(
        mtm,
        &window,
        "Minimize",
        Some(sel!(performMiniaturize:)),
        "m",
        None,
    );
    let application = NSApplication::sharedApplication(mtm);
    application.setWindowsMenu(Some(&window));
    application.setMainMenu(Some(&bar));
}

fn submenu(mtm: MainThreadMarker, bar: &NSMenu, title: &str) -> Retained<NSMenu> {
    let title = NSString::from_str(&plain(title));
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    let item = NSMenuItem::new(mtm);
    item.setTitle(&title);
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
    menu
}

/// Adds an item to `menu`. A `None` target sends the action along the
/// responder chain.
pub fn add_item(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    title: &str,
    action: Option<Sel>,
    key: &str,
    target: Option<&AnyObject>,
) -> Retained<NSMenuItem> {
    // SAFETY: the action is a selector the target (or the responder chain,
    // for `None`) answers, taking the sender.
    #[allow(unsafe_code)]
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(&plain(title)),
            action,
            &NSString::from_str(key),
        )
    };
    // SAFETY: the target is the app delegate, which lives as long as the app.
    #[allow(unsafe_code)]
    unsafe {
        item.setTarget(target);
    }
    menu.addItem(&item);
    item
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, command_for_tag, plain, tag_of};

    #[test]
    fn every_command_has_its_own_tag() {
        for command in COMMANDS {
            assert_eq!(command_for_tag(tag_of(command)), Some(command));
        }
        assert_eq!(command_for_tag(-1), None);
        assert_eq!(command_for_tag(101), None);
    }

    #[test]
    fn titles_lose_the_access_key_and_use_an_ellipsis() {
        assert_eq!(plain("&Open..."), "Open…");
        assert_eq!(plain("Zoom o&ut"), "Zoom out");
    }
}
