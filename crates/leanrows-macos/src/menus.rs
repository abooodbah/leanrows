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
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags,
    NSMenu, NSMenuItem,
};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::shortcuts::{Command, MenuKey, Modifiers, menu_keys};
use leanrows_shell::themes::ThemeMode;

/// Tags of the hidden Cmd+1 to Cmd+8 items: `TAB_TAG_BASE + n` selects tab n.
pub const TAB_TAG_BASE: isize = 100;
/// Tags of the Hide column submenu's items: `HIDE_TAG_BASE + n` hides data
/// column n.
pub const HIDE_TAG_BASE: isize = 1_000;
/// Tags of the Separator and Encoding submenus' items: the base plus the
/// choice's place in `Separator::ALL` or `TextEncoding::ALL`.
pub const SEPARATOR_TAG_BASE: isize = 2_000;
pub const ENCODING_TAG_BASE: isize = 3_000;

/// The command a menu item with `tag` runs.
#[must_use]
pub fn command_for_tag(tag: isize) -> Option<Command> {
    COMMANDS.get(usize::try_from(tag).ok()?).copied()
}

const COMMANDS: [Command; 20] = [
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
    Command::MatchCase,
    Command::ShowAllColumns,
    Command::NextSheet,
    Command::PreviousSheet,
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
    Columns,
    Window,
}

const fn group_of(command: Command) -> Group {
    match command {
        Command::Settings => Group::App,
        Command::Open
        | Command::Reload
        | Command::CloseTab
        | Command::NextSheet
        | Command::PreviousSheet => Group::File,
        Command::CopyRows
        | Command::GoTo
        | Command::ZoomIn
        | Command::ZoomOut
        | Command::ActualSize => Group::Rows,
        Command::Find | Command::FindNext | Command::FindPrevious | Command::MatchCase => {
            Group::Find
        }
        Command::ShowAllColumns => Group::Columns,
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
        Command::MatchCase => plain(text.menu_match_case),
        Command::ShowAllColumns => plain(text.menu_show_all_columns),
        Command::NextSheet => plain(text.menu_next_sheet),
        Command::PreviousSheet => plain(text.menu_previous_sheet),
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
        Modifiers::Option => NSEventModifierFlags::Option,
    }
}

/// The key the table gives `command`'s own menu item, if any.
fn shown_key(command: Command) -> Option<MenuKey> {
    menu_keys()
        .into_iter()
        .find(|(key, shown)| *shown && key.command == command)
        .map(|(key, _)| key)
}

/// Whether `event` is a key the table gives Next or Previous sheet: the
/// same character with the same modifiers and no others.
fn is_sheet_key(event: &NSEvent) -> bool {
    let held = event.modifierFlags().0
        & (NSEventModifierFlags::Command.0
            | NSEventModifierFlags::Shift.0
            | NSEventModifierFlags::Control.0
            | NSEventModifierFlags::Option.0);
    let typed = event
        .charactersIgnoringModifiers()
        .map(|characters| characters.to_string());
    menu_keys().into_iter().any(|(key, _)| {
        placed_with_choices(key.command)
            && flags(key.modifiers).0 == held
            && typed.as_deref() == Some(key.key)
    })
}

#[allow(unsafe_code)]
mod bar {
    use objc2::rc::Retained;
    use objc2::{MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSEvent, NSMenu};
    use objc2_foundation::{MainThreadMarker, NSObject};

    define_class!(
        // SAFETY: NSMenu may be subclassed, its initializer is called in
        // `MenuBar::new`, and `MenuBar` does not implement `Drop`.
        #[unsafe(super(NSMenu, NSObject))]
        #[thread_kind = MainThreadOnly]
        pub struct MenuBar;

        impl MenuBar {
            /// The menu bar answers Next and Previous sheet's keys only
            /// while the items can act. Otherwise it declines them, even
            /// though the items are off, which would take the key and
            /// beep: the window's first responder gets them, so a text
            /// field moves by word and the rows take them quietly.
            #[unsafe(method(performKeyEquivalent:))]
            fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
                let declined = super::is_sheet_key(event) && !crate::app::sheet_keys_act();
                // SAFETY: `performKeyEquivalent:` takes one NSEvent and
                // returns a BOOL.
                !declined && unsafe { msg_send![super(self), performKeyEquivalent: event] }
            }
        }
    );

    impl MenuBar {
        pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: `init` is NSMenu's initializer.
            unsafe { msg_send![super(this), init] }
        }
    }
}

/// Commands whose items sit with the Separator and Encoding choices, which
/// [`add_choice_items`] places, keys and all.
const fn placed_with_choices(command: Command) -> bool {
    matches!(command, Command::NextSheet | Command::PreviousSheet)
}

/// Builds the menu bar and puts it in place. `target` receives
/// `menuCommand:` with each item's tag, and fills the Hide column submenu
/// when it opens (`menuNeedsUpdate:`). `match_case` checks Match case.
pub fn install(mtm: MainThreadMarker, target: &AnyObject, theme: ThemeMode, match_case: bool) {
    let text = strings();
    let bar = bar::MenuBar::new(mtm);
    let app_menu = submenu(mtm, &bar, "LeanRows");
    let file = submenu(mtm, &bar, text.group_file);
    let rows = submenu(mtm, &bar, text.group_rows);
    let find = submenu(mtm, &bar, text.group_find);
    let columns = submenu(mtm, &bar, text.group_columns);
    let window = submenu(mtm, &bar, text.group_window);
    let menu_for = |group: Group| match group {
        Group::App => &app_menu,
        Group::File => &file,
        Group::Rows => &rows,
        Group::Find => &find,
        Group::Columns => &columns,
        Group::Window => &window,
    };

    for (key, shown) in menu_keys() {
        let MenuKey {
            command,
            key,
            modifiers,
        } = key;
        if placed_with_choices(command) {
            continue;
        }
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

    add_case_and_column_items(mtm, target, theme, match_case, &find, &columns);
    add_choice_items(mtm, target, theme, &file);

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
    application.setMainMenu(Some(&**bar));
}

/// Match case at the end of the Find menu, and the Columns menu: Hide
/// column, which lists the shown columns when it opens, and Show all
/// columns.
fn add_case_and_column_items(
    mtm: MainThreadMarker,
    target: &AnyObject,
    theme: ThemeMode,
    match_case: bool,
    find: &NSMenu,
    columns: &NSMenu,
) {
    let text = strings();
    // Match case, as on Windows and GTK: a check mark, no key.
    find.addItem(&NSMenuItem::separatorItem(mtm));
    let case = add_item(
        mtm,
        find,
        &title_of(Command::MatchCase, theme),
        Some(sel!(menuCommand:)),
        "",
        Some(target),
    );
    case.setTag(tag_of(Command::MatchCase));
    case.setState(if match_case {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });

    // Columns: Hide column lists the shown columns when it opens; Show all
    // columns brings back every hidden one.
    let hide = add_item(
        mtm,
        columns,
        &plain(text.menu_hide_column_submenu),
        None,
        "",
        None,
    );
    let hide_menu = NSMenu::initWithTitle(
        NSMenu::alloc(mtm),
        &NSString::from_str(&plain(text.menu_hide_column_submenu)),
    );
    hide_menu.setAutoenablesItems(false);
    // SAFETY: the delegate is the app delegate, which lives as long as the
    // app and answers `menuNeedsUpdate:`.
    #[allow(unsafe_code)]
    unsafe {
        let () = objc2::msg_send![&hide_menu, setDelegate: target];
    }
    hide.setSubmenu(Some(&hide_menu));
    let show = add_item(
        mtm,
        columns,
        &title_of(Command::ShowAllColumns, theme),
        Some(sel!(menuCommand:)),
        "",
        Some(target),
    );
    show.setTag(tag_of(Command::ShowAllColumns));
}

/// The File menu's choices, as the Windows More menu offers them: the
/// Separator and Encoding submenus, which show the key window's file when
/// they open, and Next and Previous sheet.
fn add_choice_items(mtm: MainThreadMarker, target: &AnyObject, theme: ThemeMode, file: &NSMenu) {
    let text = strings();
    file.addItem(&NSMenuItem::separatorItem(mtm));
    for title in [text.menu_separator, text.menu_encoding] {
        let item = add_item(mtm, file, &plain(title), None, "", None);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&plain(title)));
        menu.setAutoenablesItems(false);
        // SAFETY: the delegate is the app delegate, which lives as long as
        // the app and answers `menuNeedsUpdate:`.
        #[allow(unsafe_code)]
        unsafe {
            let () = objc2::msg_send![&menu, setDelegate: target];
        }
        item.setSubmenu(Some(&menu));
    }
    for command in [Command::NextSheet, Command::PreviousSheet] {
        let key = shown_key(command);
        let item = add_item(
            mtm,
            file,
            &title_of(command, theme),
            Some(sel!(menuCommand:)),
            key.map_or("", |key| key.key),
            Some(target),
        );
        if let Some(key) = key {
            item.setKeyEquivalentModifierMask(flags(key.modifiers));
        }
        item.setTag(tag_of(command));
    }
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
