//! The grid's accessible rows and cells: `GtkAccessible` objects that are
//! not widgets, so they cost no layout or drawing. The grid makes them only
//! when a screen reader first asks for its children, and only for the rows
//! and cells the window shows (`grid_a11y` has the rules).

use std::sync::atomic::{AtomicUsize, Ordering};

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;

use crate::grid_a11y::{CellFacts, CellRole, RowFacts};

/// Row and cell objects alive now, for the accessibility test's report.
static LIVE_ROWS: AtomicUsize = AtomicUsize::new(0);
static LIVE_CELLS: AtomicUsize = AtomicUsize::new(0);

/// `(rows, cells)` accessible objects alive now.
#[must_use]
pub fn live_objects() -> (usize, usize) {
    (
        LIVE_ROWS.load(Ordering::Relaxed),
        LIVE_CELLS.load(Ordering::Relaxed),
    )
}

/// Bounds relative to the accessible parent: x, y, width, height.
pub type Bounds = (i32, i32, i32, i32);

mod imp {
    use std::cell::{Cell, RefCell};
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;

    use gtk4::glib;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;

    use super::{Bounds, LIVE_CELLS, LIVE_ROWS};

    fn role_property() -> &'static [glib::ParamSpec] {
        static PROPERTIES: OnceLock<[glib::ParamSpec; 1]> = OnceLock::new();
        PROPERTIES.get_or_init(|| {
            [glib::ParamSpecOverride::for_interface::<gtk4::Accessible>(
                "accessible-role",
            )]
        })
    }

    fn create_context(
        role: gtk4::AccessibleRole,
        accessible: &impl IsA<gtk4::Accessible>,
        display_of: Option<gtk4::Widget>,
    ) -> Option<gtk4::ATContext> {
        let display =
            display_of.map_or_else(gtk4::gdk::Display::default, |widget| Some(widget.display()))?;
        gtk4::ATContext::create(role, accessible, &display)
    }

    #[derive(Default)]
    pub struct GridRowAccessible {
        pub(super) grid: glib::WeakRef<gtk4::Widget>,
        pub(super) next: glib::WeakRef<super::GridRowAccessible>,
        pub(super) cells: RefCell<Vec<super::GridCellAccessible>>,
        pub(super) context: RefCell<Option<gtk4::ATContext>>,
        pub(super) bounds: Cell<Bounds>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridRowAccessible {
        const NAME: &'static str = "LeanRowsGridRow";
        type Type = super::GridRowAccessible;
        type ParentType = glib::Object;
        type Interfaces = (gtk4::Accessible,);
    }

    impl ObjectImpl for GridRowAccessible {
        fn constructed(&self) {
            self.parent_constructed();
            LIVE_ROWS.fetch_add(1, Ordering::Relaxed);
        }

        fn properties() -> &'static [glib::ParamSpec] {
            role_property()
        }

        fn set_property(&self, _id: usize, _value: &glib::Value, _pspec: &glib::ParamSpec) {}

        fn property(&self, _id: usize, _pspec: &glib::ParamSpec) -> glib::Value {
            gtk4::AccessibleRole::Row.to_value()
        }
    }

    impl Drop for GridRowAccessible {
        fn drop(&mut self) {
            LIVE_ROWS.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl AccessibleImpl for GridRowAccessible {
        fn at_context(&self) -> Option<gtk4::ATContext> {
            if let Some(context) = self.context.borrow().as_ref() {
                return Some(context.clone());
            }
            let context =
                create_context(gtk4::AccessibleRole::Row, &*self.obj(), self.grid.upgrade())?;
            *self.context.borrow_mut() = Some(context.clone());
            Some(context)
        }

        fn platform_state(&self, _state: gtk4::AccessiblePlatformState) -> bool {
            false
        }

        fn accessible_parent(&self) -> Option<gtk4::Accessible> {
            self.grid.upgrade().map(Cast::upcast)
        }

        fn first_accessible_child(&self) -> Option<gtk4::Accessible> {
            self.cells.borrow().first().cloned().map(Cast::upcast)
        }

        fn next_accessible_sibling(&self) -> Option<gtk4::Accessible> {
            self.next.upgrade().map(Cast::upcast)
        }

        fn bounds(&self) -> Option<Bounds> {
            Some(self.bounds.get())
        }
    }

    pub struct GridCellAccessible {
        pub(super) row: glib::WeakRef<super::GridRowAccessible>,
        pub(super) next: glib::WeakRef<super::GridCellAccessible>,
        pub(super) role: Cell<gtk4::AccessibleRole>,
        pub(super) focused: Cell<bool>,
        pub(super) context: RefCell<Option<gtk4::ATContext>>,
        pub(super) bounds: Cell<Bounds>,
    }

    impl Default for GridCellAccessible {
        fn default() -> Self {
            Self {
                row: glib::WeakRef::new(),
                next: glib::WeakRef::new(),
                role: Cell::new(gtk4::AccessibleRole::GridCell),
                focused: Cell::new(false),
                context: RefCell::new(None),
                bounds: Cell::new((0, 0, 0, 0)),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridCellAccessible {
        const NAME: &'static str = "LeanRowsGridCell";
        type Type = super::GridCellAccessible;
        type ParentType = glib::Object;
        type Interfaces = (gtk4::Accessible,);
    }

    impl ObjectImpl for GridCellAccessible {
        fn constructed(&self) {
            self.parent_constructed();
            LIVE_CELLS.fetch_add(1, Ordering::Relaxed);
        }

        fn properties() -> &'static [glib::ParamSpec] {
            role_property()
        }

        fn set_property(&self, _id: usize, _value: &glib::Value, _pspec: &glib::ParamSpec) {}

        fn property(&self, _id: usize, _pspec: &glib::ParamSpec) -> glib::Value {
            self.role.get().to_value()
        }
    }

    impl Drop for GridCellAccessible {
        fn drop(&mut self) {
            LIVE_CELLS.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl AccessibleImpl for GridCellAccessible {
        fn at_context(&self) -> Option<gtk4::ATContext> {
            if let Some(context) = self.context.borrow().as_ref() {
                return Some(context.clone());
            }
            let grid = self.row.upgrade().and_then(|row| row.imp().grid.upgrade());
            let context = create_context(self.role.get(), &*self.obj(), grid)?;
            *self.context.borrow_mut() = Some(context.clone());
            Some(context)
        }

        fn platform_state(&self, state: gtk4::AccessiblePlatformState) -> bool {
            state == gtk4::AccessiblePlatformState::Focused
                && self.focused.get()
                && self
                    .row
                    .upgrade()
                    .and_then(|row| row.imp().grid.upgrade())
                    .is_some_and(|grid| grid.has_focus())
        }

        fn accessible_parent(&self) -> Option<gtk4::Accessible> {
            self.row.upgrade().map(Cast::upcast)
        }

        fn first_accessible_child(&self) -> Option<gtk4::Accessible> {
            None
        }

        fn next_accessible_sibling(&self) -> Option<gtk4::Accessible> {
            self.next.upgrade().map(Cast::upcast)
        }

        fn bounds(&self) -> Option<Bounds> {
            Some(self.bounds.get())
        }
    }
}

glib::wrapper! {
    /// One visible row of the grid, for a screen reader.
    pub struct GridRowAccessible(ObjectSubclass<imp::GridRowAccessible>)
        @implements gtk4::Accessible;
}

glib::wrapper! {
    /// One visible cell of the grid, for a screen reader.
    pub struct GridCellAccessible(ObjectSubclass<imp::GridCellAccessible>)
        @implements gtk4::Accessible;
}

impl GridRowAccessible {
    /// A row of `grid` with one cell per role in `cell_roles`.
    #[must_use]
    pub fn new(grid: &gtk4::Widget, cell_roles: &[CellRole]) -> Self {
        let row: Self = glib::Object::new();
        row.imp().grid.set(Some(grid));
        let cells: Vec<GridCellAccessible> = cell_roles
            .iter()
            .map(|role| GridCellAccessible::new(&row, *role))
            .collect();
        for pair in cells.windows(2) {
            pair[0].imp().next.set(Some(&pair[1]));
        }
        *row.imp().cells.borrow_mut() = cells;
        row
    }

    /// Links the row after this one.
    pub fn set_next(&self, next: Option<&Self>) {
        self.imp().next.set(next);
    }

    /// The row's cells, left to right.
    #[must_use]
    pub fn cells(&self) -> Vec<GridCellAccessible> {
        self.imp().cells.borrow().clone()
    }

    /// Gives the row its name, its position and its bounds in the grid.
    pub fn apply(&self, facts: &RowFacts, bounds: Bounds) {
        self.imp().bounds.set(bounds);
        self.update_property(&[gtk4::accessible::Property::Label(&facts.name)]);
        self.update_relation(&[
            gtk4::accessible::Relation::RowIndex(facts.row_index),
            gtk4::accessible::Relation::RowIndexText(&facts.index_text),
        ]);
    }
}

impl GridCellAccessible {
    fn new(row: &GridRowAccessible, role: CellRole) -> Self {
        let cell: Self = glib::Object::new();
        cell.imp().row.set(Some(row));
        cell.imp().role.set(match role {
            CellRole::RowHeader => gtk4::AccessibleRole::RowHeader,
            CellRole::GridCell => gtk4::AccessibleRole::GridCell,
        });
        cell
    }

    /// Whether this is the grid's active cell.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.imp().focused.get()
    }

    /// Gives the cell its name, its position, its bounds in the row and
    /// whether it is the grid's active cell.
    pub fn apply(&self, facts: &CellFacts, row_index: i32, bounds: Bounds, active: bool) {
        self.imp().bounds.set(bounds);
        self.imp().focused.set(active);
        self.update_property(&[gtk4::accessible::Property::Label(&facts.name)]);
        let mut relations = vec![
            gtk4::accessible::Relation::RowIndex(row_index),
            gtk4::accessible::Relation::ColIndexText(&facts.index_text),
        ];
        if let Some(col_index) = facts.col_index {
            relations.push(gtk4::accessible::Relation::ColIndex(col_index));
        }
        self.update_relation(&relations);
        self.update_state(&[gtk4::accessible::State::Selected(Some(active))]);
    }
}
