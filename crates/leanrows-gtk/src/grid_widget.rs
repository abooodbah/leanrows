//! The grid: one GTK widget that draws only the visible cells with
//! `gtk4::Snapshot` and one reused `pango::Layout`, so the number of live
//! widgets and accessible objects stays fixed however large the file is.
//!
//! The cells come from the shared worker's row cache. Rows outside the cache
//! are drawn empty until the worker sends them. Ported from the GTK grid
//! spike, with the spike's own CSV reader replaced by the worker's cache.

use std::sync::Arc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::graphene;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use leanrows_shell::ImmutableRowCache;

use crate::frame::FrameRecord;
use crate::grid_layout::{
    CELL_PADDING_X, GridGeometry, MIN_ROW_HEIGHT, NavKey, VisibleRows,
    format_accessible_cell_label, write_column_header,
};

const ACTIVE_CELL_BORDER_COLOR: gdk::RGBA = gdk::RGBA::new(0.16, 0.45, 0.85, 1.0);

struct GridState {
    cache: Arc<ImmutableRowCache>,
    geometry: GridGeometry,
    font_height_px: f32,
    pango_layout: Option<pango::Layout>,
    scratch: String,
    active_row: u64,
    active_col: usize,
    frame: FrameRecord,
    accessible_label: String,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            cache: Arc::new(ImmutableRowCache::default()),
            geometry: GridGeometry::new(0, 0, MIN_ROW_HEIGHT),
            font_height_px: 16.0,
            pango_layout: None,
            scratch: String::with_capacity(32),
            active_row: 0,
            active_col: 0,
            frame: FrameRecord::default(),
            accessible_label: String::new(),
        }
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk4::glib;
    use gtk4::pango;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;

    use super::{
        FrameRecord, GridGeometry, GridState, PaintCtx, i32_to_nonneg_f32, paint_body_cells,
        paint_header_band, rgba_bits,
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
        const NAME: &'static str = "LeanRowsGridView";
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
            // The theme's view colours: GTK draws the background, and the
            // cell text uses the widget's foreground colour.
            obj.add_css_class("view");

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
            let text_color = obj.color();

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

            let geo = state.geometry.clone();
            let row_h = geo.row_height();
            let text_y_offset = ((row_h - state.font_height_px) * 0.5).max(1.0);
            #[allow(clippy::cast_possible_truncation)]
            let h_offset = h_scroll.max(0.0) as f32;
            let visible_cols = geo.visible_cols(h_scroll, width);
            let visible_rows = geo.visible_rows(v_scroll, height);
            let mut last_layout_w = -1.0_f32;
            let mut frame = FrameRecord {
                frames: state.frame.frames.saturating_add(1),
                text_rgba: rgba_bits(&text_color),
                ..FrameRecord::default()
            };

            if let (Some(rows_slice), Some(col_range)) = (visible_rows, visible_cols.clone()) {
                frame.first_row = rows_slice.first_row;
                frame.last_row = rows_slice.last_row;
                let mut ctx = PaintCtx {
                    snapshot,
                    state,
                    geo: &geo,
                    pango_layout: &pango_layout,
                    width,
                    h_offset,
                    text_y_offset,
                    text_color: &text_color,
                    last_layout_w: &mut last_layout_w,
                };
                paint_body_cells(&mut ctx, rows_slice, col_range, height, &mut frame);
            }

            let mut hdr_ctx = PaintCtx {
                snapshot,
                state,
                geo: &geo,
                pango_layout: &pango_layout,
                width,
                h_offset,
                text_y_offset,
                text_color: &text_color,
                last_layout_w: &mut last_layout_w,
            };
            paint_header_band(&mut hdr_ctx, visible_cols);
            state.frame = frame;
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
    text_color: &'a gdk::RGBA,
    last_layout_w: &'a mut f32,
}

/// `color` with its alpha scaled to `alpha`, for lines and bands drawn in
/// the theme's text colour.
fn faded(color: &gdk::RGBA, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        color.alpha() * alpha,
    )
}

fn rgba_bits(color: &gdk::RGBA) -> [u32; 4] {
    [
        color.red().to_bits(),
        color.green().to_bits(),
        color.blue().to_bits(),
        color.alpha().to_bits(),
    ]
}

fn paint_body_cells(
    ctx: &mut PaintCtx<'_>,
    rows_slice: VisibleRows,
    col_range: std::ops::Range<usize>,
    height: f32,
    frame: &mut FrameRecord,
) {
    let row_h = ctx.geo.row_height();
    let body_h = (height - row_h).max(0.0);
    if body_h <= 0.0 {
        return;
    }

    let stripe = faded(ctx.text_color, 0.04);
    let active_row_bg = faded(ctx.text_color, 0.08);
    let grid_line = faded(ctx.text_color, 0.15);
    let cache = Arc::clone(&ctx.state.cache);
    let body_rect = graphene::Rect::new(0.0, row_h, ctx.width, body_h);
    ctx.snapshot.push_clip(&body_rect);

    let base_y = row_h - rows_slice.subrow_offset_px();
    for row in rows_slice.first_row..=rows_slice.last_row {
        let rel = usize::try_from(row - rows_slice.first_row).unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        let y = base_y + (rel as f32) * row_h;
        let is_active_row = row == ctx.state.active_row;

        if is_active_row {
            let row_rect = graphene::Rect::new(0.0, y, ctx.width, row_h);
            ctx.snapshot.append_color(&active_row_bg, &row_rect);
        } else if row % 2 == 1 {
            let row_rect = graphene::Rect::new(0.0, y, ctx.width, row_h);
            ctx.snapshot.append_color(&stripe, &row_rect);
        }

        for col in col_range.clone() {
            let Some((col_x, col_w)) = ctx.geo.col_bounds(col) else {
                continue;
            };
            let x = col_x - ctx.h_offset;
            let cell_rect = graphene::Rect::new(x, y, col_w, row_h);

            if is_active_row && col == ctx.state.active_col {
                paint_border_box(ctx.snapshot, &cell_rect, &ACTIVE_CELL_BORDER_COLOR);
            }

            // Column 0 is the row number the worker wrote; the others are
            // the file's fields. A row not yet in the cache stays empty.
            let Some(text) = cache.cell_utf8(row, col) else {
                continue;
            };
            frame.record_cached_cell(row, col);
            sync_layout_width(ctx.pango_layout, col_w, ctx.last_layout_w);
            ctx.snapshot.push_clip(&cell_rect);
            ctx.pango_layout.set_text(text);
            ctx.snapshot.save();
            ctx.snapshot.translate(&graphene::Point::new(
                x + CELL_PADDING_X,
                y + ctx.text_y_offset,
            ));
            ctx.snapshot.append_layout(ctx.pango_layout, ctx.text_color);
            ctx.snapshot.restore();
            ctx.snapshot.pop();
        }

        let hline = graphene::Rect::new(0.0, y + row_h - 1.0, ctx.width, 1.0);
        ctx.snapshot.append_color(&grid_line, &hline);
    }

    for col in col_range {
        if let Some((col_x, col_w)) = ctx.geo.col_bounds(col) {
            let line_x = (col_x + col_w - ctx.h_offset) - 1.0;
            let vline = graphene::Rect::new(line_x, row_h, 1.0, body_h);
            ctx.snapshot.append_color(&grid_line, &vline);
        }
    }

    ctx.snapshot.pop();
}

fn paint_header_band(ctx: &mut PaintCtx<'_>, visible_cols: Option<std::ops::Range<usize>>) {
    let row_h = ctx.geo.row_height();
    let header_rect = graphene::Rect::new(0.0, 0.0, ctx.width, row_h);
    ctx.snapshot
        .append_color(&faded(ctx.text_color, 0.07), &header_rect);
    let grid_line = faded(ctx.text_color, 0.15);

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
            ctx.snapshot.append_layout(ctx.pango_layout, ctx.text_color);
            ctx.snapshot.restore();
            ctx.snapshot.pop();

            let vline = graphene::Rect::new(x + col_w - 1.0, 0.0, 1.0, row_h);
            ctx.snapshot.append_color(&grid_line, &vline);
        }
    }
    let hdr_bottom = graphene::Rect::new(0.0, row_h - 1.0, ctx.width, 1.0);
    ctx.snapshot.append_color(&grid_line, &hdr_bottom);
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
    /// The grid widget: draws the visible cells of the worker's row cache.
    pub struct GridView(ObjectSubclass<imp::GridView>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Scrollable;
}

impl GridView {
    /// Creates an empty grid.
    #[must_use]
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Sets the number of rows and columns (column 0 is the row number). The
    /// selection and the scroll position are kept, clamped to the new size,
    /// so rows arriving during the scan do not move the view.
    pub fn set_shape(&self, total_rows: u64, total_cols: usize) {
        let changed = {
            let mut state = self.imp().state.borrow_mut();
            let geometry = &state.geometry;
            if geometry.row_count() == total_rows && geometry.col_count() == total_cols {
                false
            } else {
                let row_h = geometry.row_height();
                state.geometry = GridGeometry::new(total_rows, total_cols, row_h);
                state.active_row = state.active_row.min(total_rows.saturating_sub(1));
                state.active_col = state.active_col.min(total_cols.saturating_sub(1));
                true
            }
        };
        if changed {
            self.imp().sync_adjustments(self.width(), self.height());
            self.queue_draw();
        }
    }

    /// Replaces the row cache the cells are drawn from.
    pub fn set_cache(&self, cache: Arc<ImmutableRowCache>) {
        self.imp().state.borrow_mut().cache = cache;
        let (row, col) = self.active_cell();
        self.update_accessible_for_cell(row, col);
        self.queue_draw();
    }

    /// The rows the viewport shows now, inclusive, from the vertical scroll
    /// position and the widget height.
    #[must_use]
    pub fn visible_rows(&self) -> Option<(u64, u64)> {
        let v_scroll = self
            .imp()
            .vadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let height = i32_to_nonneg_f32(self.height());
        self.imp()
            .state
            .borrow()
            .geometry
            .visible_rows(v_scroll, height)
            .map(|rows| (rows.first_row, rows.last_row))
    }

    /// Returns `(active_row, active_col)`.
    #[must_use]
    pub fn active_cell(&self) -> (u64, usize) {
        let state = self.imp().state.borrow();
        (state.active_row, state.active_col)
    }

    /// What the last frame drew.
    #[must_use]
    pub fn last_frame(&self) -> FrameRecord {
        self.imp().state.borrow().frame
    }

    /// The accessible label last given to the grid.
    #[must_use]
    pub fn accessible_label(&self) -> String {
        self.imp().state.borrow().accessible_label.clone()
    }

    /// Selects `(row, col)` (clamped), updates the grid's accessible label,
    /// optionally scrolls it into view, and redraws.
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
            let targets = ensure_visible.then(|| {
                state
                    .geometry
                    .adjust_scroll_for_selection(r, c, v_cur, h_cur, vp_w, vp_h)
            });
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

    /// Moves the selection to the cell under a click, without scrolling.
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

    /// Handles a navigation key: moves the selection and scrolls to it.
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

    /// Scrolls so the last row is at the bottom of the viewport. Returns
    /// whether the scroll position changed.
    pub fn scroll_to_last_row(&self) -> bool {
        let vp_h = i32_to_nonneg_f32(self.height());
        let next_v = {
            let state = self.imp().state.borrow();
            let last = state.geometry.row_count().saturating_sub(1);
            state.geometry.scroll_offset_for_row(last, vp_h)
        };
        let vadj = self.imp().vadjustment.borrow().clone();
        vadj.is_some_and(|vadj| set_adjustment_value(&vadj, next_v))
    }

    /// Scrolls so the last column is at the right edge of the viewport.
    /// Returns whether the scroll position changed.
    pub fn scroll_to_last_col(&self) -> bool {
        let vp_w = i32_to_nonneg_f32(self.width());
        let next_h = {
            let state = self.imp().state.borrow();
            let last = state.geometry.col_count().saturating_sub(1);
            state.geometry.scroll_offset_for_col(last, vp_w)
        };
        let hadj = self.imp().hadjustment.borrow().clone();
        hadj.is_some_and(|hadj| set_adjustment_value(&hadj, next_h))
    }

    /// Scrolls back to the first row and column. Returns whether the scroll
    /// position changed.
    pub fn scroll_to_origin(&self) -> bool {
        let vadj = self.imp().vadjustment.borrow().clone();
        let hadj = self.imp().hadjustment.borrow().clone();
        let vertical = vadj.is_some_and(|vadj| set_adjustment_value(&vadj, 0.0));
        let horizontal = hadj.is_some_and(|hadj| set_adjustment_value(&hadj, 0.0));
        vertical || horizontal
    }

    /// The scroll positions and sizes, for a test-mode failure message.
    #[must_use]
    pub fn scroll_report(&self) -> String {
        let describe = |adjustment: Option<&gtk4::Adjustment>| {
            adjustment.map_or_else(
                || String::from("none"),
                |adj| format!("{}/{} page {}", adj.value(), adj.upper(), adj.page_size()),
            )
        };
        format!(
            "size {}x{}, vertical {}, horizontal {}, frame {:?}",
            self.width(),
            self.height(),
            describe(self.imp().vadjustment.borrow().as_ref()),
            describe(self.imp().hadjustment.borrow().as_ref()),
            self.last_frame()
        )
    }

    /// The number of rows and columns, column 0 included.
    #[must_use]
    pub fn shape(&self) -> (u64, usize) {
        let state = self.imp().state.borrow();
        (state.geometry.row_count(), state.geometry.col_count())
    }

    fn update_accessible_for_cell(&self, row: u64, col: usize) {
        let label = {
            let state = self.imp().state.borrow();
            let value = state.cache.cell_utf8(row, col).unwrap_or("");
            format_accessible_cell_label(row, col, value)
        };
        if label == self.imp().state.borrow().accessible_label {
            return;
        }
        self.update_property(&[gtk4::accessible::Property::Label(&label)]);
        self.imp().state.borrow_mut().accessible_label = label;
    }
}

impl Default for GridView {
    fn default() -> Self {
        Self::new()
    }
}

/// Sets `value` and returns whether the adjustment moved.
fn set_adjustment_value(adjustment: &gtk4::Adjustment, value: f64) -> bool {
    let before = adjustment.value();
    adjustment.set_value(value);
    (adjustment.value() - before).abs() > f64::EPSILON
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
