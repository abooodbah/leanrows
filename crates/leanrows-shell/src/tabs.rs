//! The open-file tabs every frontend shows: the limit, the labels, and the
//! order rules for opening, switching and closing.
//!
//! One tab is always active. A window with no file has one blank tab, and
//! opening a file there uses it instead of adding a second tab.

use std::path::Path;

/// The most files one window keeps open.
pub const MAX_OPEN_TABS: usize = 32;

/// The label a tab without a file shows.
pub const BLANK_TAB_LABEL: &str = "LeanRows";

/// The file extensions the open dialog offers and a drop opens, in lower
/// case; any letter case matches.
pub const SUPPORTED_EXTENSIONS: [&str; 7] = ["csv", "tsv", "jsonl", "ndjson", "log", "txt", "xlsx"];

/// Whether a dropped file is one `LeanRows` opens.
#[must_use]
pub fn is_supported_document_path(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "csv" | "tsv" | "jsonl" | "ndjson" | "log" | "txt" | "xlsx"
            )
        })
}

/// Tab labels for a set of open files: the file name, plus the parent folder
/// when two open files share a name.
#[must_use]
pub fn labels(paths: &[Option<&Path>]) -> Vec<String> {
    let names: Vec<String> = paths
        .iter()
        .map(|path| {
            path.and_then(Path::file_name).map_or_else(
                || String::from(BLANK_TAB_LABEL),
                |name| name.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let folded: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let shared = folded
                .iter()
                .enumerate()
                .any(|(other, candidate)| other != index && *candidate == folded[index]);
            let parent = paths[index]
                .and_then(Path::parent)
                .and_then(Path::file_name);
            match parent {
                Some(parent) if shared => format!("{name} ({})", parent.to_string_lossy()),
                _ => name.clone(),
            }
        })
        .collect()
}

// The order rules, on a strip of tab ids: the rules the Windows shell
// follows for its tabs. `TabSet` below calls them.

/// Where a new tab goes in `order`: right after the `active` tab, or at
/// the end when the active tab is not in the strip.
#[must_use]
pub fn insert_position<Id: PartialEq>(order: &[Id], active: &Id) -> usize {
    order
        .iter()
        .position(|id| id == active)
        .map_or(order.len(), |index| index + 1)
}

/// The tab that shows when the active tab at `position` closes: its right
/// neighbour, or its left one at the end of the strip; `None` when it is
/// the only tab.
#[must_use]
pub fn neighbour_on_close<Id: Copy>(order: &[Id], position: usize) -> Option<Id> {
    order
        .get(position + 1)
        .or_else(|| position.checked_sub(1).and_then(|left| order.get(left)))
        .copied()
}

/// The tab Ctrl+Tab (`forward`) or Ctrl+Shift+Tab shows, wrapping at the
/// ends; `None` with fewer than two tabs.
#[must_use]
pub fn switch_target<Id: Copy + PartialEq>(order: &[Id], active: &Id, forward: bool) -> Option<Id> {
    let count = order.len();
    if count < 2 {
        return None;
    }
    let position = order.iter().position(|id| id == active)?;
    let next = if forward {
        (position + 1) % count
    } else {
        (position + count - 1) % count
    };
    order.get(next).copied()
}

/// The tab Ctrl+`number` picks: 1 to 8 by position, 9 the last tab.
#[must_use]
pub fn numbered_tab<Id: Copy>(order: &[Id], number: u8) -> Option<Id> {
    let position = match number {
        1..=8 => usize::from(number - 1),
        9 => order.len().checked_sub(1)?,
        _ => return None,
    };
    order.get(position).copied()
}

/// A tab's identity; it stays the same while the tab moves in the strip.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TabId(u64);

/// One open tab and what the frontend keeps for it.
#[derive(Debug)]
pub struct Tab<T> {
    pub id: TabId,
    pub state: T,
}

/// Where a file being opened goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenPlan {
    /// The active tab already shows the file.
    Showing,
    /// Another tab shows the file; switch to it.
    Switch(TabId),
    /// The active tab is blank; open the file in it.
    UseActive,
    /// Open the file in a new tab right after the active one.
    NewAfterActive,
    /// Every tab is in use; close one first.
    Full,
}

/// What closing a tab did.
#[derive(Debug)]
pub enum Closed<T> {
    /// No tab has that id, or it is the window's only blank tab.
    NotOpen,
    /// A tab that was not showing closed; the active tab stays.
    Background(T),
    /// The active tab closed and its neighbour (the right one, or the left
    /// one at the end of the strip) is active now.
    Neighbour(T),
    /// The last tab closed and a fresh blank tab is active now.
    Fresh(T),
}

/// The tabs of one window, in strip order.
#[derive(Debug)]
pub struct TabSet<T> {
    tabs: Vec<Tab<T>>,
    active: TabId,
    next_id: u64,
}

impl<T> TabSet<T> {
    /// One blank tab, active.
    pub fn new(blank: T) -> Self {
        Self {
            tabs: vec![Tab {
                id: TabId(0),
                state: blank,
            }],
            active: TabId(0),
            next_id: 1,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Always false: a window keeps at least one tab.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// The tabs in strip order.
    pub fn iter(&self) -> impl Iterator<Item = &Tab<T>> {
        self.tabs.iter()
    }

    #[must_use]
    pub fn active_id(&self) -> TabId {
        self.active
    }

    /// The active tab's place in the strip.
    #[must_use]
    pub fn active_position(&self) -> usize {
        self.position(self.active).unwrap_or_default()
    }

    #[must_use]
    pub fn position(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// The tab at a place in the strip.
    #[must_use]
    pub fn id_at(&self, position: usize) -> Option<TabId> {
        self.tabs.get(position).map(|tab| tab.id)
    }

    #[must_use]
    pub fn get(&self, id: TabId) -> Option<&T> {
        self.tabs
            .iter()
            .find(|tab| tab.id == id)
            .map(|tab| &tab.state)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut T> {
        self.tabs
            .iter_mut()
            .find(|tab| tab.id == id)
            .map(|tab| &mut tab.state)
    }

    /// The active tab's state.
    ///
    /// # Panics
    /// Never: the active id always names an open tab.
    #[must_use]
    pub fn active(&self) -> &T {
        let position = self.active_position();
        &self.tabs[position].state
    }

    /// The active tab's state, to change.
    pub fn active_mut(&mut self) -> &mut T {
        let position = self.active_position();
        &mut self.tabs[position].state
    }

    /// Where a file goes. `showing` says which tab shows the file already,
    /// if any; `active_is_blank` says whether the active tab has no file.
    #[must_use]
    pub fn plan_open(&self, showing: Option<TabId>, active_is_blank: bool) -> OpenPlan {
        match showing {
            Some(id) if id == self.active => OpenPlan::Showing,
            Some(id) if self.position(id).is_some() => OpenPlan::Switch(id),
            _ if active_is_blank => OpenPlan::UseActive,
            _ if self.tabs.len() >= MAX_OPEN_TABS => OpenPlan::Full,
            _ => OpenPlan::NewAfterActive,
        }
    }

    /// The first tab whose state matches.
    pub fn find(&self, matches: impl Fn(&T) -> bool) -> Option<TabId> {
        self.tabs
            .iter()
            .find(|tab| matches(&tab.state))
            .map(|tab| tab.id)
    }

    /// Adds a tab right after the active one and makes it active. Returns
    /// `None`, and keeps `state` out, when [`MAX_OPEN_TABS`] are open.
    pub fn insert_after_active(&mut self, state: T) -> Option<TabId> {
        if self.tabs.len() >= MAX_OPEN_TABS {
            return None;
        }
        let id = self.take_id();
        let position = insert_position(&self.order(), &self.active);
        self.tabs.insert(position, Tab { id, state });
        self.active = id;
        Some(id)
    }

    /// Makes a tab active. Returns whether the tab is open.
    pub fn activate(&mut self, id: TabId) -> bool {
        if self.position(id).is_none() {
            return false;
        }
        self.active = id;
        true
    }

    /// Whether closing `id` does anything: every tab closes except the
    /// window's only tab while it is blank.
    #[must_use]
    pub fn closable(&self, id: TabId, is_blank: impl Fn(&T) -> bool) -> bool {
        match self.position(id) {
            None => false,
            Some(_) if self.tabs.len() > 1 => true,
            Some(position) => !is_blank(&self.tabs[position].state),
        }
    }

    /// Closes a tab. Closing the active tab makes its right neighbour active,
    /// or its left one at the end of the strip; closing the last tab leaves
    /// one fresh blank tab from `blank`.
    pub fn close(
        &mut self,
        id: TabId,
        is_blank: impl Fn(&T) -> bool,
        blank: impl FnOnce() -> T,
    ) -> Closed<T> {
        if !self.closable(id, is_blank) {
            return Closed::NotOpen;
        }
        let Some(position) = self.position(id) else {
            return Closed::NotOpen;
        };
        let neighbour = neighbour_on_close(&self.order(), position);
        let removed = self.tabs.remove(position).state;
        if id != self.active {
            return Closed::Background(removed);
        }
        if let Some(next) = neighbour {
            self.active = next;
            return Closed::Neighbour(removed);
        }
        let fresh = self.take_id();
        self.tabs.push(Tab {
            id: fresh,
            state: blank(),
        });
        self.active = fresh;
        Closed::Fresh(removed)
    }

    /// The tab after the active one, or before it, wrapping at the ends;
    /// `None` with fewer than two tabs.
    #[must_use]
    pub fn neighbour(&self, forward: bool) -> Option<TabId> {
        switch_target(&self.order(), &self.active, forward)
    }

    /// The tab Ctrl+`number` picks: 1 to 8 by position, 9 the last tab.
    #[must_use]
    pub fn by_number(&self, number: u8) -> Option<TabId> {
        numbered_tab(&self.order(), number)
    }

    /// The labels in strip order, from each tab's file.
    pub fn labels<'a>(&'a self, path: impl Fn(&'a T) -> Option<&'a Path>) -> Vec<String> {
        let paths: Vec<Option<&Path>> = self.tabs.iter().map(|tab| path(&tab.state)).collect();
        labels(&paths)
    }

    /// The tab ids in strip order.
    fn order(&self) -> Vec<TabId> {
        self.tabs.iter().map(|tab| tab.id).collect()
    }

    fn take_id(&mut self) -> TabId {
        let id = TabId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        id
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::{Path, PathBuf};

    use super::{
        BLANK_TAB_LABEL, Closed, MAX_OPEN_TABS, OpenPlan, SUPPORTED_EXTENSIONS, TabId, TabSet,
        insert_position, is_supported_document_path, labels, neighbour_on_close, numbered_tab,
        switch_target,
    };

    type Tabs = TabSet<Option<PathBuf>>;
    type Outcome = Result<(), Box<dyn Error>>;

    #[test]
    fn labels_add_the_folder_only_when_file_names_collide() {
        let first = Path::new("/logs/2026/app.log");
        let second = Path::new("/archive/APP.LOG");
        let third = Path::new("/data/rows.csv");
        assert_eq!(
            labels(&[Some(first), Some(second), Some(third), None]),
            vec![
                String::from("app.log (2026)"),
                String::from("APP.LOG (archive)"),
                String::from("rows.csv"),
                String::from("LeanRows"),
            ]
        );
        assert_eq!(BLANK_TAB_LABEL, "LeanRows");
    }

    #[test]
    fn every_offered_extension_opens_in_any_case_and_others_do_not() {
        for extension in SUPPORTED_EXTENSIONS {
            let lower = format!("rows.{extension}");
            let upper = format!("rows.{}", extension.to_ascii_uppercase());
            assert!(is_supported_document_path(Path::new(&lower)), "{lower}");
            assert!(is_supported_document_path(Path::new(&upper)), "{upper}");
        }
        for other in ["book.xlsm", "rows.parquet", "rows", "rows.csv.gz", ".csv"] {
            assert!(!is_supported_document_path(Path::new(other)), "{other}");
        }
    }

    // The order rules on a strip of ids, as the Windows shell keeps them
    // (`tab_order` and `tab_id` in its window state).

    #[test]
    fn a_new_tab_goes_right_after_the_active_one() {
        let order = [10_usize, 11, 12];
        assert_eq!(insert_position(&order, &10), 1);
        assert_eq!(insert_position(&order, &11), 2);
        assert_eq!(insert_position(&order, &12), 3);
        // An active tab missing from the strip puts the new one at the end.
        assert_eq!(insert_position(&order, &99), 3);
        assert_eq!(insert_position::<usize>(&[], &1), 0);
    }

    #[test]
    fn closing_the_active_tab_shows_its_right_neighbour_or_the_left_one_at_the_end() {
        let order = [10_usize, 11, 12];
        assert_eq!(neighbour_on_close(&order, 0), Some(11));
        assert_eq!(neighbour_on_close(&order, 1), Some(12));
        assert_eq!(neighbour_on_close(&order, 2), Some(11));
        assert_eq!(neighbour_on_close(&[10_usize], 0), None);
    }

    #[test]
    fn switching_wraps_at_both_ends_and_needs_two_tabs() {
        let order = [10_usize, 11, 12];
        assert_eq!(switch_target(&order, &10, true), Some(11));
        assert_eq!(switch_target(&order, &12, true), Some(10));
        assert_eq!(switch_target(&order, &10, false), Some(12));
        assert_eq!(switch_target(&order, &11, false), Some(10));
        assert_eq!(switch_target(&[10_usize], &10, true), None);
        assert_eq!(switch_target(&order, &99, true), None);
    }

    #[test]
    fn numbers_one_to_eight_pick_by_place_and_nine_picks_the_last() {
        let order: Vec<usize> = (100..110).collect();
        for number in 1..=8_u8 {
            assert_eq!(numbered_tab(&order, number), Some(99 + usize::from(number)));
        }
        assert_eq!(numbered_tab(&order, 9), Some(109));
        assert_eq!(numbered_tab(&[100_usize, 101], 3), None);
        assert_eq!(numbered_tab(&[100_usize, 101], 9), Some(101));
        assert_eq!(numbered_tab(&[100_usize], 0), None);
        assert_eq!(numbered_tab(&[100_usize], 10), None);
        assert_eq!(numbered_tab::<usize>(&[], 9), None);
    }

    fn blank() -> Tabs {
        TabSet::new(None)
    }

    fn is_blank(state: Option<&PathBuf>) -> bool {
        state.is_none()
    }

    fn close(tabs: &mut Tabs, id: TabId) -> Closed<Option<PathBuf>> {
        tabs.close(id, |state| is_blank(state.as_ref()), || None)
    }

    fn closable(tabs: &Tabs, id: TabId) -> bool {
        tabs.closable(id, |state| is_blank(state.as_ref()))
    }

    fn file(name: &str) -> PathBuf {
        PathBuf::from(format!("/data/{name}"))
    }

    /// The tab showing `name`, as `plan_open` is asked.
    fn showing(tabs: &Tabs, name: &str) -> Option<TabId> {
        let wanted = file(name);
        tabs.find(|state| state.as_ref() == Some(&wanted))
    }

    fn tab(tabs: &Tabs, name: &str) -> Result<TabId, String> {
        showing(tabs, name).ok_or_else(|| format!("{name} is not open"))
    }

    fn names(tabs: &Tabs) -> Vec<String> {
        tabs.labels(|state| state.as_deref())
    }

    fn active_name(tabs: &Tabs) -> Option<String> {
        tabs.active()
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
    }

    /// Opens `name` the way a frontend does, following the plan.
    fn open(tabs: &mut Tabs, name: &str) -> OpenPlan {
        let plan = tabs.plan_open(showing(tabs, name), tabs.active().is_none());
        match plan {
            OpenPlan::Switch(id) => assert!(tabs.activate(id)),
            OpenPlan::UseActive => *tabs.active_mut() = Some(file(name)),
            OpenPlan::NewAfterActive => {
                assert!(tabs.insert_after_active(Some(file(name))).is_some());
            }
            OpenPlan::Showing | OpenPlan::Full => {}
        }
        plan
    }

    #[test]
    fn the_first_file_uses_the_blank_tab_and_later_ones_go_after_the_active_tab() -> Outcome {
        let mut tabs = blank();
        assert_eq!(names(&tabs), ["LeanRows"]);
        assert_eq!(open(&mut tabs, "a.csv"), OpenPlan::UseActive);
        assert_eq!(names(&tabs), ["a.csv"]);
        assert_eq!(open(&mut tabs, "b.csv"), OpenPlan::NewAfterActive);
        assert_eq!(open(&mut tabs, "c.csv"), OpenPlan::NewAfterActive);
        assert_eq!(names(&tabs), ["a.csv", "b.csv", "c.csv"]);
        assert_eq!(tabs.active_position(), 2);
        // From the first tab a new file lands right after it, not at the end.
        let first = tabs.id_at(0).ok_or("no first tab")?;
        assert!(tabs.activate(first));
        assert_eq!(open(&mut tabs, "d.csv"), OpenPlan::NewAfterActive);
        assert_eq!(names(&tabs), ["a.csv", "d.csv", "b.csv", "c.csv"]);
        assert_eq!(tabs.active_position(), 1);
        assert_eq!(active_name(&tabs).as_deref(), Some("d.csv"));
        Ok(())
    }

    #[test]
    fn an_open_file_is_shown_again_instead_of_opening_twice() -> Outcome {
        let mut tabs = blank();
        open(&mut tabs, "a.csv");
        open(&mut tabs, "b.csv");
        assert_eq!(open(&mut tabs, "b.csv"), OpenPlan::Showing);
        let a = tab(&tabs, "a.csv")?;
        assert_eq!(open(&mut tabs, "a.csv"), OpenPlan::Switch(a));
        assert_eq!(tabs.active_id(), a);
        assert_eq!(tabs.len(), 2);
        // A tab id that is not open is never a switch target.
        assert_eq!(
            tabs.plan_open(Some(TabId(999)), false),
            OpenPlan::NewAfterActive
        );
        assert!(!tabs.activate(TabId(999)));
        assert_eq!(tabs.active_id(), a);
        Ok(())
    }

    #[test]
    fn the_strip_holds_at_most_the_limit() -> Outcome {
        let mut tabs = blank();
        for index in 0..MAX_OPEN_TABS {
            let plan = open(&mut tabs, &format!("{index}.csv"));
            assert_ne!(plan, OpenPlan::Full, "file {index}");
        }
        assert_eq!(MAX_OPEN_TABS, 32);
        assert_eq!(tabs.len(), MAX_OPEN_TABS);
        assert_eq!(open(&mut tabs, "one-more.csv"), OpenPlan::Full);
        assert!(tabs.insert_after_active(Some(file("forced.csv"))).is_none());
        assert_eq!(tabs.len(), MAX_OPEN_TABS);
        // The files already open still switch at the limit.
        let first = tabs.id_at(0).ok_or("no first tab")?;
        assert_eq!(open(&mut tabs, "0.csv"), OpenPlan::Switch(first));
        // A blank active tab still takes a file at the limit.
        assert_eq!(tabs.plan_open(None, true), OpenPlan::UseActive);
        // One tab under the limit still opens a new one.
        let last = tabs.id_at(MAX_OPEN_TABS - 1).ok_or("no last tab")?;
        assert!(matches!(close(&mut tabs, last), Closed::Background(_)));
        assert_eq!(tabs.plan_open(None, false), OpenPlan::NewAfterActive);
        Ok(())
    }

    #[test]
    fn closing_the_active_tab_shows_its_right_neighbour_then_its_left_one() -> Outcome {
        let mut tabs = blank();
        for name in ["a.csv", "b.csv", "c.csv"] {
            open(&mut tabs, name);
        }
        let b = tab(&tabs, "b.csv")?;
        assert!(tabs.activate(b));
        assert!(matches!(close(&mut tabs, b), Closed::Neighbour(Some(_))));
        assert_eq!(names(&tabs), ["a.csv", "c.csv"]);
        assert_eq!(active_name(&tabs).as_deref(), Some("c.csv"));
        // At the end of the strip the left neighbour takes over.
        let c = tabs.active_id();
        assert!(matches!(close(&mut tabs, c), Closed::Neighbour(_)));
        assert_eq!(names(&tabs), ["a.csv"]);
        assert_eq!(active_name(&tabs).as_deref(), Some("a.csv"));
        Ok(())
    }

    #[test]
    fn closing_a_background_tab_keeps_the_active_one() -> Outcome {
        let mut tabs = blank();
        for name in ["a.csv", "b.csv", "c.csv"] {
            open(&mut tabs, name);
        }
        let active = tabs.active_id();
        let a = tab(&tabs, "a.csv")?;
        let Closed::Background(state) = close(&mut tabs, a) else {
            return Err("closing a background tab did not report it".into());
        };
        assert_eq!(state, Some(file("a.csv")));
        assert_eq!(tabs.active_id(), active);
        assert_eq!(names(&tabs), ["b.csv", "c.csv"]);
        assert!(matches!(close(&mut tabs, TabId(999)), Closed::NotOpen));
        assert_eq!(tabs.len(), 2);
        Ok(())
    }

    #[test]
    fn closing_the_last_file_leaves_one_fresh_blank_tab() {
        let mut tabs = blank();
        let first = tabs.active_id();
        // The only blank tab does not close.
        assert!(!closable(&tabs, first));
        assert!(matches!(close(&mut tabs, first), Closed::NotOpen));
        assert_eq!(tabs.active_id(), first);

        open(&mut tabs, "a.csv");
        assert!(closable(&tabs, first));
        assert!(matches!(close(&mut tabs, first), Closed::Fresh(Some(_))));
        assert_eq!(names(&tabs), ["LeanRows"]);
        assert!(tabs.active().is_none());
        assert_ne!(tabs.active_id(), first);
        assert_eq!(tabs.len(), 1);
        assert!(!tabs.is_empty());

        // A blank tab next to a file closes like any other.
        open(&mut tabs, "b.csv");
        assert!(tabs.insert_after_active(None).is_some());
        let blank_tab = tabs.active_id();
        assert!(closable(&tabs, blank_tab));
        assert!(matches!(
            close(&mut tabs, blank_tab),
            Closed::Neighbour(None)
        ));
    }

    #[test]
    fn switching_wraps_and_numbers_pick_by_position_with_nine_the_last() {
        let mut tabs = blank();
        assert_eq!(tabs.neighbour(true), None);
        assert_eq!(tabs.neighbour(false), None);
        for name in ["a.csv", "b.csv", "c.csv"] {
            open(&mut tabs, name);
        }
        let ids: Vec<TabId> = tabs.iter().map(|tab| tab.id).collect();
        assert_eq!(tabs.active_id(), ids[2]);
        assert_eq!(tabs.neighbour(true), Some(ids[0]));
        assert_eq!(tabs.neighbour(false), Some(ids[1]));
        assert!(tabs.activate(ids[0]));
        assert_eq!(tabs.neighbour(false), Some(ids[2]));
        assert_eq!(tabs.neighbour(true), Some(ids[1]));

        assert_eq!(tabs.by_number(1), Some(ids[0]));
        assert_eq!(tabs.by_number(3), Some(ids[2]));
        assert_eq!(tabs.by_number(4), None);
        assert_eq!(tabs.by_number(8), None);
        assert_eq!(tabs.by_number(9), Some(ids[2]));
        assert_eq!(tabs.by_number(0), None);
        assert_eq!(tabs.by_number(10), None);
        for index in 3..9 {
            open(&mut tabs, &format!("{index}.csv"));
        }
        assert_eq!(tabs.len(), 9);
        assert_eq!(tabs.by_number(8), tabs.id_at(7));
        assert_eq!(tabs.by_number(9), tabs.id_at(8));
    }

    #[test]
    fn ids_stay_with_their_tabs_and_are_not_reused() -> Outcome {
        let mut tabs = blank();
        open(&mut tabs, "a.csv");
        open(&mut tabs, "b.csv");
        let b = tabs.active_id();
        let a = tab(&tabs, "a.csv")?;
        assert!(matches!(close(&mut tabs, a), Closed::Background(_)));
        open(&mut tabs, "c.csv");
        let c = tabs.active_id();
        assert_ne!(c, a);
        assert_ne!(c, b);
        assert_eq!(tabs.position(b), Some(0));
        assert_eq!(tabs.get(b).cloned().flatten(), Some(file("b.csv")));
        if let Some(state) = tabs.get_mut(b) {
            *state = Some(file("renamed.csv"));
        }
        assert_eq!(names(&tabs), ["renamed.csv", "c.csv"]);
        assert!(tabs.get(TabId(999)).is_none());
        Ok(())
    }
}
