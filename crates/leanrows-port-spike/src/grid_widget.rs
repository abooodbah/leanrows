//! Custom 2D-virtualized GTK 4 grid widget using `gtk4::Snapshot` and one reused
//! `pango::Layout` (`O(1)` live widgets and `O(1)` accessibility node).

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::graphene;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;

use crate::CsvDocument;
use crate::grid_layout::{
    CELL_PADDING_X, GridGeometry, MIN_ROW_HEIGHT, NavKey, format_accessible_cell_label,
    write_column_header,
};

const BG_COLOR: gdk::RGBA = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
const STRIPE_COLOR: gdk::RGBA = gdk::RGBA::new(0.97, 0.98, 0.99, 1.0);
const HEADER_BG_COLOR: gdk::RGBA = gdk::RGBA::new(0.94, 0.95, 0.97, 1.0);
const GRID_LINE_COLOR: gdk::RGBA = gdk::RGBA::new(0.83, 0.85, 0.89, 1.0);
const TEXT_COLOR: gdk::RGBA = gdk::RGBA::new(0.10, 0.12, 0.15, 1.0);
const HEADER_TEXT_COLOR: gdk::RGBA = gdk::RGBA::new(0.18, 0.21, 0.26, 1.0);
const ACTIVE_ROW_BG_COLOR: gdk::RGBA = gdk::RGBA::new(0.92, 0.95, 1.0, 1.0);
const ACTIVE_CELL_BG_COLOR: gdk::RGBA = gdk::RGBA::new(0.84, 0.90, 0.99, 1.0);
const ACTIVE_CELL_BORDER_COLOR: gdk::RGBA = gdk::RGBA::new(0.16, 0.45, 0.85, 1.0);

/// Paint and interaction counters exposed by [`GridView`] for deterministic probing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GridRenderMetrics {
    /// Total cells painted across frames so far.
    pub cells_painted: u64,
    /// Total `snapshot()` frames painted.
    pub paint_calls: u64,
    /// Highest 0-based row index painted so far.
    pub max_painted_row: u64,
    /// Highest 0-based column index painted so far.
    pub max_painted_col: usize,
    /// Active selected row index.
    pub active_row: u64,
    /// Active selected column index.
    pub active_col: usize,
    /// Latest accessible label applied to the single grid node.
    pub last_accessible_label: String,
}

struct GridState {
    doc: Option<Rc<CsvDocument>>,
    geometry: GridGeometry,
    font_height_px: f32,
    pango_layout: Option<pango::Layout>,
    scratch: String,
    active_row: u64,
    active_col: usize,
    cells_painted: u64,
    paint_calls: u64,
    max_painted_row: u64,
    max_painted_col: usize,
    last_accessible_label: String,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            doc: None,
            geometry: GridGeometry::new(0, 0, MIN_ROW_HEIGHT),
            font_height_px: 16.0,
            pango_layout: None,
            scratch: String::with_capacity(32),
            active_row: 0,
            active_col: 0,
            cells_painted: 0,
            paint_calls: 0,
            max_painted_row: 0,
            max_painted_col: 0,
            last_accessible_label: String::new(),
        }
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk4::glib;
    use gtk4::graphene;
    use gtk4::pango;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;

    use super::{
        BG_COLOR, GridGeometry, GridState, PaintCtx, i32_to_nonneg_f32, paint_body_cells,
        paint_header_band,
    };

    pub struct GridView {
        pub(super) hadjustment: RefCell<Option<gtk4::Adjustment>>,
        pub(super) vadjustment: RefCell<Option<gtk4::Adjustment>>,
        pub(super) hadj_handler: RefCell<Option<(gtk4::Adjustment, glib::SignalHandlerId)>>,
        pub(super) vadj_handler: RefCell<Option<(gtk4::Adjustment, glib::SignalHandlerId)>>,
        pub(super) hscroll_policy: Cell<gtk4::ScrollablePolicy>,
        pub(super) vscroll_policy: Cell<gtk4::ScrollablePolicy>,
        pub(super) state: RefCell<GridState>,
    }

    impl Default for GridView {
        fn default() -> Self {
            Self {
                hadjustment: RefCell::new(None),
                vadjustment: RefCell::new(None),
                hadj_handler: RefCell::new(None),
                vadj_handler: RefCell::new(None),
                hscroll_policy: Cell::new(gtk4::ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(gtk4::ScrollablePolicy::Minimum),
                state: RefCell::new(GridState::default()),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridView {
        const NAME: &'static str = "LeanRowsProbeGridView";
        type Type = super::GridView;
        type ParentType = gtk4::Widget;
        type Interfaces = (gtk4::Scrollable,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_accessible_role(gtk4::AccessibleRole::Grid);
        }
    }

    impl ObjectImpl for GridView {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_focusable(true);

            let click = gtk4::GestureClick::new();
            let obj_click = obj.downgrade();
            click.connect_pressed(move |_, _, x, y| {
                if let Some(grid) = obj_click.upgrade() {
                    grid.grab_focus();
                    grid.select_at_point(x, y);
                }
            });
            obj.add_controller(click);

            let key_ctrl = gtk4::EventControllerKey::new();
            let obj_key = obj.downgrade();
            key_ctrl.connect_key_pressed(move |_, key, _, mods| {
                if let Some(grid) = obj_key.upgrade()
                    && grid.handle_key_action(key, mods)
                {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            obj.add_controller(key_ctrl);
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::OnceLock<[glib::ParamSpec; 4]> =
                std::sync::OnceLock::new();
            PROPERTIES.get_or_init(|| {
                [
                    glib::ParamSpecOverride::for_interface::<gtk4::Scrollable>("hadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk4::Scrollable>("vadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk4::Scrollable>("hscroll-policy"),
                    glib::ParamSpecOverride::for_interface::<gtk4::Scrollable>("vscroll-policy"),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "hadjustment" => {
                    if let Ok(adj) = value.get::<Option<gtk4::Adjustment>>() {
                        self.set_adjustment(true, adj);
                    }
                }
                "vadjustment" => {
                    if let Ok(adj) = value.get::<Option<gtk4::Adjustment>>() {
                        self.set_adjustment(false, adj);
                    }
                }
                "hscroll-policy" => {
                    if let Ok(policy) = value.get::<gtk4::ScrollablePolicy>() {
                        self.hscroll_policy.set(policy);
                    }
                }
                "vscroll-policy" => {
                    if let Ok(policy) = value.get::<gtk4::ScrollablePolicy>() {
                        self.vscroll_policy.set(policy);
                    }
                }
                _ => {}
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "hadjustment" => self.hadjustment.borrow().to_value(),
                "vadjustment" => self.vadjustment.borrow().to_value(),
                "hscroll-policy" => self.hscroll_policy.get().to_value(),
                "vscroll-policy" => self.vscroll_policy.get().to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }
    }

    impl WidgetImpl for GridView {
        fn realize(&self) {
            self.parent_realize();
            self.refresh_font_metrics();
            let obj = self.obj();
            self.sync_adjustments(obj.width(), obj.height());
        }

        fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk4::Orientation::Horizontal => (64, 600, -1, -1),
                _ => (64, 400, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.sync_adjustments(width, height);
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            self.paint_snapshot(snapshot);
        }
    }

    impl ScrollableImpl for GridView {}

    impl GridView {
        fn set_adjustment(&self, is_horizontal: bool, next_adj: Option<gtk4::Adjustment>) {
            let handler_slot = if is_horizontal {
                &self.hadj_handler
            } else {
                &self.vadj_handler
            };
            if let Some((prev_adj, prev_id)) = handler_slot.borrow_mut().take() {
                prev_adj.disconnect(prev_id);
            }

            if let Some(adj) = &next_adj {
                let obj_weak = self.obj().downgrade();
                let sig_id = adj.connect_value_changed(move |_| {
                    if let Some(grid) = obj_weak.upgrade() {
                        grid.queue_draw();
                    }
                });
                *handler_slot.borrow_mut() = Some((adj.clone(), sig_id));
            }

            let adj_slot = if is_horizontal {
                &self.hadjustment
            } else {
                &self.vadjustment
            };
            *adj_slot.borrow_mut() = next_adj;

            let obj = self.obj();
            self.sync_adjustments(obj.width(), obj.height());
        }

        pub(super) fn refresh_font_metrics(&self) {
            let obj = self.obj();
            let ctx = obj.pango_context();
            let metrics = ctx.metrics(None, None);
            let scale = f64::from(pango::SCALE).max(1.0);
            #[allow(clippy::cast_possible_truncation)]
            let ascent_px = (f64::from(metrics.ascent()) / scale) as f32;
            #[allow(clippy::cast_possible_truncation)]
            let descent_px = (f64::from(metrics.descent()) / scale) as f32;
            let row_height = GridGeometry::row_height_from_font(ascent_px, descent_px);

            let mut state = self.state.borrow_mut();
            let layout = obj.create_pango_layout(None);
            layout.set_single_paragraph_mode(true);
            layout.set_ellipsize(pango::EllipsizeMode::End);
            state.pango_layout = Some(layout);
            state.font_height_px = (ascent_px.max(0.0) + descent_px.max(0.0)).max(12.0);
            let rows = state.geometry.row_count();
            let cols = state.geometry.col_count();
            state.geometry = GridGeometry::new(rows, cols, row_height);
        }

        pub(super) fn sync_adjustments(&self, width: i32, height: i32) {
            let vp_w = i32_to_nonneg_f32(width);
            let vp_h = i32_to_nonneg_f32(height);
            let (total_w, row_count, page_rows) = {
                let state = self.state.borrow();
                (
                    f64::from(state.geometry.total_width()),
                    state.geometry.row_count(),
                    state.geometry.visible_row_page_size(vp_h),
                )
            };

            if let Some(hadj) = self.hadjustment.borrow().as_ref() {
                let page_w = f64::from(vp_w).max(1.0);
                let upper_w = total_w.max(page_w);
                let max_h = (upper_w - page_w).max(0.0);
                let cur_h = hadj.value().clamp(0.0, max_h);
                hadj.configure(cur_h, 0.0, upper_w, 40.0, (page_w * 0.9).max(1.0), page_w);
            }

            if let Some(vadj) = self.vadjustment.borrow().as_ref() {
                #[allow(clippy::cast_precision_loss)]
                let upper_rows = (row_count as f64).max(1.0);
                let effective_page = if page_rows > 0.0 {
                    page_rows.min(upper_rows)
                } else {
                    1.0
                };
                let max_v = (upper_rows - effective_page).max(0.0);
                let cur_v = vadj.value().clamp(0.0, max_v);
                vadj.configure(cur_v, 0.0, upper_rows, 1.0, effective_page, effective_page);
            }
        }

        fn paint_snapshot(&self, snapshot: &gtk4::Snapshot) {
            let obj = self.obj();
            let width = i32_to_nonneg_f32(obj.width());
            let height = i32_to_nonneg_f32(obj.height());
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let h_scroll = self
                .hadjustment
                .borrow()
                .as_ref()
                .map_or(0.0, gtk4::Adjustment::value);
            let v_scroll = self
                .vadjustment
                .borrow()
                .as_ref()
                .map_or(0.0, gtk4::Adjustment::value);

            let full_rect = graphene::Rect::new(0.0, 0.0, width, height);
            snapshot.append_color(&BG_COLOR, &full_rect);

            let mut state_ref = self.state.borrow_mut();
            let state = &mut *state_ref;
            if state.pango_layout.is_none() {
                let layout = obj.create_pango_layout(None);
                layout.set_single_paragraph_mode(true);
                layout.set_ellipsize(pango::EllipsizeMode::End);
                state.pango_layout = Some(layout);
            }
            let Some(pango_layout) = state.pango_layout.clone() else {
                return;
            };
            let Some(doc) = state.doc.clone() else {
                return;
            };

            let geo = state.geometry.clone();
            let row_h = geo.row_height();
            let text_y_offset = ((row_h - state.font_height_px) * 0.5).max(1.0);
            #[allow(clippy::cast_possible_truncation)]
            let h_offset = h_scroll.max(0.0) as f32;
            let visible_cols = geo.visible_cols(h_scroll, width);
            let visible_rows = geo.visible_rows(v_scroll, height);
            let mut last_layout_w = -1.0_f32;
            let mut painted_this_frame = 0_u64;

            if let (Some(rows_slice), Some(col_range)) = (visible_rows, visible_cols.clone()) {
                let mut ctx = PaintCtx {
                    snapshot,
                    state,
                    geo: &geo,
                    pango_layout: &pango_layout,
                    width,
                    h_offset,
                    text_y_offset,
                    last_layout_w: &mut last_layout_w,
                };
                painted_this_frame =
                    paint_body_cells(&mut ctx, &doc, rows_slice, col_range, height);
            }

            let mut hdr_ctx = PaintCtx {
                snapshot,
                state,
                geo: &geo,
                pango_layout: &pango_layout,
                width,
                h_offset,
                text_y_offset,
                last_layout_w: &mut last_layout_w,
            };
            paint_header_band(&mut hdr_ctx, visible_cols);

            state.paint_calls = state.paint_calls.saturating_add(1);
            state.cells_painted = state.cells_painted.saturating_add(painted_this_frame);
        }
    }
}

struct PaintCtx<'a> {
    snapshot: &'a gtk4::Snapshot,
    state: &'a mut GridState,
    geo: &'a GridGeometry,
    pango_layout: &'a pango::Layout,
    width: f32,
    h_offset: f32,
    text_y_offset: f32,
    last_layout_w: &'a mut f32,
}

fn paint_body_cells(
    ctx: &mut PaintCtx<'_>,
    doc: &CsvDocument,
    rows_slice: crate::grid_layout::VisibleRows,
    col_range: std::ops::Range<usize>,
    height: f32,
) -> u64 {
    let row_h = ctx.geo.row_height();
    let body_h = (height - row_h).max(0.0);
    if body_h <= 0.0 {
        return 0;
    }

    doc.ensure_window(rows_slice.first_row, rows_slice.last_row);
    let body_rect = graphene::Rect::new(0.0, row_h, ctx.width, body_h);
    ctx.snapshot.push_clip(&body_rect);

    let mut painted = 0_u64;
    let base_y = row_h - rows_slice.subrow_offset_px();
    for row in rows_slice.first_row..=rows_slice.last_row {
        let rel = usize::try_from(row - rows_slice.first_row).unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        let y = base_y + (rel as f32) * row_h;
        let is_active_row = row == ctx.state.active_row;

        if is_active_row {
            let row_rect = graphene::Rect::new(0.0, y, ctx.width, row_h);
            ctx.snapshot.append_color(&ACTIVE_ROW_BG_COLOR, &row_rect);
        } else if row % 2 == 1 {
            let row_rect = graphene::Rect::new(0.0, y, ctx.width, row_h);
            ctx.snapshot.append_color(&STRIPE_COLOR, &row_rect);
        }

        doc.with_data_row(row, |cells| {
            for col in col_range.clone() {
                let Some((col_x, col_w)) = ctx.geo.col_bounds(col) else {
                    continue;
                };
                let x = col_x - ctx.h_offset;
                let cell_rect = graphene::Rect::new(x, y, col_w, row_h);

                if is_active_row && col == ctx.state.active_col {
                    ctx.snapshot.append_color(&ACTIVE_CELL_BG_COLOR, &cell_rect);
                    paint_border_box(ctx.snapshot, &cell_rect, &ACTIVE_CELL_BORDER_COLOR);
                }

                sync_layout_width(ctx.pango_layout, col_w, ctx.last_layout_w);
                ctx.snapshot.push_clip(&cell_rect);
                if col == 0 {
                    ctx.state.scratch.clear();
                    let _ = write!(ctx.state.scratch, "{}", row.saturating_add(1));
                    ctx.pango_layout.set_text(&ctx.state.scratch);
                } else if let Some(val) = col.checked_sub(1).and_then(|idx| cells.get(idx)) {
                    ctx.pango_layout.set_text(val);
                } else {
                    ctx.pango_layout.set_text("");
                }
                ctx.snapshot.save();
                ctx.snapshot.translate(&graphene::Point::new(
                    x + CELL_PADDING_X,
                    y + ctx.text_y_offset,
                ));
                ctx.snapshot.append_layout(ctx.pango_layout, &TEXT_COLOR);
                ctx.snapshot.restore();
                ctx.snapshot.pop();

                painted = painted.saturating_add(1);
                if row > ctx.state.max_painted_row {
                    ctx.state.max_painted_row = row;
                }
                if col > ctx.state.max_painted_col {
                    ctx.state.max_painted_col = col;
                }
            }
        });

        let hline = graphene::Rect::new(0.0, y + row_h - 1.0, ctx.width, 1.0);
        ctx.snapshot.append_color(&GRID_LINE_COLOR, &hline);
    }

    for col in col_range {
        if let Some((col_x, col_w)) = ctx.geo.col_bounds(col) {
            let line_x = (col_x + col_w - ctx.h_offset) - 1.0;
            let vline = graphene::Rect::new(line_x, row_h, 1.0, body_h);
            ctx.snapshot.append_color(&GRID_LINE_COLOR, &vline);
        }
    }

    ctx.snapshot.pop();
    painted
}

fn paint_header_band(ctx: &mut PaintCtx<'_>, visible_cols: Option<std::ops::Range<usize>>) {
    let row_h = ctx.geo.row_height();
    let header_rect = graphene::Rect::new(0.0, 0.0, ctx.width, row_h);
    ctx.snapshot.append_color(&HEADER_BG_COLOR, &header_rect);

    if let Some(col_range) = visible_cols {
        for col in col_range {
            let Some((col_x, col_w)) = ctx.geo.col_bounds(col) else {
                continue;
            };
            let x = col_x - ctx.h_offset;
            let cell_rect = graphene::Rect::new(x, 0.0, col_w, row_h);
            sync_layout_width(ctx.pango_layout, col_w, ctx.last_layout_w);

            ctx.snapshot.push_clip(&cell_rect);
            write_column_header(&mut ctx.state.scratch, col);
            ctx.pango_layout.set_text(&ctx.state.scratch);
            ctx.snapshot.save();
            ctx.snapshot
                .translate(&graphene::Point::new(x + CELL_PADDING_X, ctx.text_y_offset));
            ctx.snapshot
                .append_layout(ctx.pango_layout, &HEADER_TEXT_COLOR);
            ctx.snapshot.restore();
            ctx.snapshot.pop();

            let vline = graphene::Rect::new(x + col_w - 1.0, 0.0, 1.0, row_h);
            ctx.snapshot.append_color(&GRID_LINE_COLOR, &vline);
        }
    }
    let hdr_bottom = graphene::Rect::new(0.0, row_h - 1.0, ctx.width, 1.0);
    ctx.snapshot.append_color(&GRID_LINE_COLOR, &hdr_bottom);
}

fn sync_layout_width(pango_layout: &pango::Layout, col_w: f32, last_layout_w: &mut f32) {
    let inner_w = (col_w - 2.0 * CELL_PADDING_X).max(1.0);
    if (inner_w - *last_layout_w).abs() > f32::EPSILON {
        #[allow(clippy::cast_possible_truncation)]
        let pango_w = (inner_w * pango_scale_f32()) as i32;
        pango_layout.set_width(pango_w);
        *last_layout_w = inner_w;
    }
}

glib::wrapper! {
    /// Custom 2D-virtualized grid widget rendered via `gtk4::Snapshot` and one `pango::Layout`.
    pub struct GridView(ObjectSubclass<imp::GridView>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Scrollable;
}

impl GridView {
    /// Creates an empty [`GridView`].
    #[must_use]
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Binds `doc` to this grid, updates virtual dimensions and adjustments, and resets active cell.
    pub fn set_document(&self, doc: Rc<CsvDocument>) {
        let row_count = doc.row_count();
        let total_cols = doc.total_columns();
        {
            let mut state = self.imp().state.borrow_mut();
            let row_h = state.geometry.row_height();
            state.doc = Some(doc);
            state.geometry = GridGeometry::new(row_count, total_cols, row_h);
            state.active_row = 0;
            state.active_col = 0;
            state.cells_painted = 0;
            state.paint_calls = 0;
            state.max_painted_row = 0;
            state.max_painted_col = 0;
        }
        self.imp().sync_adjustments(self.width(), self.height());
        if row_count > 0 && total_cols > 0 {
            self.update_accessible_for_cell(0, 0);
        }
        self.queue_draw();
    }

    /// Returns `(active_row, active_col)`.
    #[must_use]
    pub fn active_cell(&self) -> (u64, usize) {
        let state = self.imp().state.borrow();
        (state.active_row, state.active_col)
    }

    /// Selects `(row, col)` (clamped to document bounds), updates the single `GridView`
    /// accessible label, optionally scrolls into view, and schedules redraw.
    pub fn select_cell(&self, row: u64, col: usize, ensure_visible: bool) {
        let (clamped_row, clamped_col, adj_targets) = {
            let mut state = self.imp().state.borrow_mut();
            let rows = state.geometry.row_count();
            let cols = state.geometry.col_count();
            if rows == 0 || cols == 0 {
                return;
            }
            let r = row.min(rows - 1);
            let c = col.min(cols - 1);
            state.active_row = r;
            state.active_col = c;

            let v_cur = self
                .imp()
                .vadjustment
                .borrow()
                .as_ref()
                .map_or(0.0, gtk4::Adjustment::value);
            let h_cur = self
                .imp()
                .hadjustment
                .borrow()
                .as_ref()
                .map_or(0.0, gtk4::Adjustment::value);
            let vp_w = i32_to_nonneg_f32(self.width());
            let vp_h = i32_to_nonneg_f32(self.height());
            let targets = if ensure_visible {
                Some(
                    state
                        .geometry
                        .adjust_scroll_for_selection(r, c, v_cur, h_cur, vp_w, vp_h),
                )
            } else {
                None
            };
            (r, c, targets)
        };

        if let Some((next_v, next_h)) = adj_targets {
            if let Some(vadj) = self.imp().vadjustment.borrow().as_ref() {
                vadj.set_value(next_v);
            }
            if let Some(hadj) = self.imp().hadjustment.borrow().as_ref() {
                hadj.set_value(next_h);
            }
        }

        self.update_accessible_for_cell(clamped_row, clamped_col);
        self.queue_draw();
    }

    /// Resolves a pointer click `(x, y)` inside `GridView` and moves selection without scrolling.
    pub fn select_at_point(&self, x: f64, y: f64) {
        let h_cur = self
            .imp()
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let v_cur = self
            .imp()
            .vadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let vp_h = i32_to_nonneg_f32(self.height());
        #[allow(clippy::cast_possible_truncation)]
        let hit = self
            .imp()
            .state
            .borrow()
            .geometry
            .hit_test_cell(x as f32, y as f32, h_cur, v_cur, vp_h);
        if let Some((row, col)) = hit {
            self.select_cell(row, col, false);
        }
    }

    /// Processes a navigation key press, updating selection, scrolling, and accessibility state.
    #[must_use]
    pub fn handle_key_action(&self, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
        let nav = match key {
            gdk::Key::Up => NavKey::Up,
            gdk::Key::Down => NavKey::Down,
            gdk::Key::Left => NavKey::Left,
            gdk::Key::Right => NavKey::Right,
            gdk::Key::Page_Up => NavKey::PageUp,
            gdk::Key::Page_Down => NavKey::PageDown,
            gdk::Key::Home if ctrl => NavKey::CtrlHome,
            gdk::Key::Home => NavKey::Home,
            gdk::Key::End if ctrl => NavKey::CtrlEnd,
            gdk::Key::End => NavKey::End,
            _ => return false,
        };

        let vp_h = i32_to_nonneg_f32(self.height());
        let (next_row, next_col) = {
            let state = self.imp().state.borrow();
            let page_rows_f = state.geometry.visible_row_page_size(vp_h).floor().max(1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let page_rows = page_rows_f as u64;
            state
                .geometry
                .step_selection(state.active_row, state.active_col, nav, page_rows)
        };
        self.select_cell(next_row, next_col, true);
        true
    }

    /// Scrolls the vertical adjustment so `target_row` becomes visible at the viewport bottom.
    pub fn scroll_to_row(&self, target_row: u64) {
        let vp_h = i32_to_nonneg_f32(self.height());
        let next_v = self
            .imp()
            .state
            .borrow()
            .geometry
            .scroll_offset_for_row(target_row, vp_h);
        if let Some(vadj) = self.imp().vadjustment.borrow().as_ref() {
            vadj.set_value(next_v);
        }
        self.queue_draw();
    }

    /// Scrolls the horizontal adjustment so `target_col` becomes visible on the right.
    pub fn scroll_to_col(&self, target_col: usize) {
        let vp_w = i32_to_nonneg_f32(self.width());
        let next_h = self
            .imp()
            .state
            .borrow()
            .geometry
            .scroll_offset_for_col(target_col, vp_w);
        if let Some(hadj) = self.imp().hadjustment.borrow().as_ref() {
            hadj.set_value(next_h);
        }
        self.queue_draw();
    }

    /// Returns a snapshot of paint counts, active cell coordinates, and accessible label.
    #[must_use]
    pub fn metrics_snapshot(&self) -> GridRenderMetrics {
        let state = self.imp().state.borrow();
        GridRenderMetrics {
            cells_painted: state.cells_painted,
            paint_calls: state.paint_calls,
            max_painted_row: state.max_painted_row,
            max_painted_col: state.max_painted_col,
            active_row: state.active_row,
            active_col: state.active_col,
            last_accessible_label: state.last_accessible_label.clone(),
        }
    }

    fn update_accessible_for_cell(&self, row: u64, col: usize) {
        let label = {
            let doc_opt = self.imp().state.borrow().doc.clone();
            match doc_opt {
                Some(_doc) if col == 0 => {
                    let text = row.saturating_add(1).to_string();
                    format_accessible_cell_label(row, col, &text)
                }
                Some(doc) => doc.with_data_row(row, |cells| {
                    let value = col
                        .checked_sub(1)
                        .and_then(|idx| cells.get(idx))
                        .map_or("", String::as_str);
                    format_accessible_cell_label(row, col, value)
                }),
                None => format_accessible_cell_label(row, col, ""),
            }
        };
        self.update_property(&[gtk4::accessible::Property::Label(&label)]);
        self.imp().state.borrow_mut().last_accessible_label = label;
    }
}

impl Default for GridView {
    fn default() -> Self {
        Self::new()
    }
}

fn paint_border_box(snapshot: &gtk4::Snapshot, rect: &graphene::Rect, color: &gdk::RGBA) {
    let x = rect.x();
    let y = rect.y();
    let w = rect.width();
    let h = rect.height();
    let border = 2.0_f32;
    if w <= border * 2.0 || h <= border * 2.0 {
        return;
    }
    snapshot.append_color(color, &graphene::Rect::new(x, y, w, border));
    snapshot.append_color(color, &graphene::Rect::new(x, y + h - border, w, border));
    snapshot.append_color(color, &graphene::Rect::new(x, y, border, h));
    snapshot.append_color(color, &graphene::Rect::new(x + w - border, y, border, h));
}

#[allow(clippy::cast_precision_loss)]
const fn pango_scale_f32() -> f32 {
    pango::SCALE as f32
}

#[allow(clippy::cast_precision_loss)]
const fn i32_to_nonneg_f32(val: i32) -> f32 {
    if val <= 0 { 0.0 } else { val as f32 }
}
