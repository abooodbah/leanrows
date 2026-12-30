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
use leanrows_shell::places::ViewPlace;
use leanrows_shell::zoom::{DEFAULT_ZOOM, normalize_zoom};

use crate::column_view::ColumnView;
use crate::contrast::{ActiveBorder, GridPalette, grid_palette, high_contrast};
use crate::frame::FrameRecord;
use crate::grid_a11y::{
    AccessibleSpan, CellRole, active_cell_name, cell_facts, grid_facts, row_facts,
};
use crate::grid_accessible::GridRowAccessible;
use crate::grid_layout::{
    CELL_PADDING_X, ColumnWidths, GridGeometry, MIN_ROW_HEIGHT, NavKey, VisibleRows,
};
use crate::ink;

/// The name of the gesture that drags a header divider.
pub const HEADER_RESIZE_GESTURE: &str = "lr-header-resize";

const ACTIVE_CELL_BORDER_COLOR: gdk::RGBA = gdk::RGBA::new(0.16, 0.45, 0.85, 1.0);

struct GridState {
    cache: Arc<ImmutableRowCache>,
    /// Which file column each grid column shows, and the sort.
    columns: ColumnView,
    /// The widths the reader set in the tab that shows.
    widths: ColumnWidths,
    /// The column being dragged: its file column, and its width in pixels
    /// when the drag began.
    resizing: Option<(usize, f32)>,
    geometry: GridGeometry,
    font_height_px: f32,
    pango_layout: Option<pango::Layout>,
    scratch: String,
    active_row: u64,
    active_col: usize,
    frame: FrameRecord,
    accessible_label: String,
    /// Whether GTK's settings ask for high contrast.
    high_contrast: bool,
    /// The rows' zoom in percent; only the grid zooms.
    zoom: u32,
}

/// The accessible rows the grid has made, once a screen reader asked.
#[derive(Default)]
struct AccessibleTree {
    /// Set when a screen reader first asks for the grid's children; until
    /// then no row or cell object exists.
    requested: bool,
    rows: Vec<GridRowAccessible>,
    /// The roles of each row's cells, left to right.
    roles: Vec<CellRole>,
    /// What the objects were last given, so an unchanged view costs nothing.
    applied: Option<AppliedView>,
}

#[derive(Clone, Debug, PartialEq)]
struct AppliedView {
    span: AccessibleSpan,
    cache: usize,
    columns: ColumnView,
    active: (u64, usize),
    origin_bits: (u32, u32),
    size: (i32, i32),
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            cache: Arc::new(ImmutableRowCache::default()),
            columns: ColumnView::EMPTY,
            widths: ColumnWidths::default(),
            resizing: None,
            geometry: GridGeometry::new(0, 0, MIN_ROW_HEIGHT),
            font_height_px: 16.0,
            pango_layout: None,
            scratch: String::with_capacity(32),
            active_row: 0,
            active_col: 0,
            frame: FrameRecord::default(),
            accessible_label: String::new(),
            high_contrast: false,
            zoom: DEFAULT_ZOOM,
        }
    }
}

impl GridState {
    /// Lays the columns out again for `rows` rows of `row_height`, from the
    /// shown columns, the widths the reader set and the zoom.
    fn lay_out(&mut self, rows: u64, row_height: f32) {
        let columns = self.columns;
        self.geometry = GridGeometry::with_widths(
            rows,
            columns.grid_columns(),
            row_height,
            self.zoom,
            &self.widths,
            |native| columns.file_column(native),
        );
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk4::glib;
    use gtk4::pango;
    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;

    use super::{
        AccessibleTree, FrameRecord, GridGeometry, GridState, PaintCtx, grid_palette,
        i32_to_nonneg_f32, paint_body_cells, paint_header_band, rgba_bits,
    };

    pub struct GridView {
        pub(super) hadjustment: RefCell<Option<gtk4::Adjustment>>,
        pub(super) vadjustment: RefCell<Option<gtk4::Adjustment>>,
        pub(super) hadj_handler: RefCell<Option<(gtk4::Adjustment, glib::SignalHandlerId)>>,
        pub(super) vadj_handler: RefCell<Option<(gtk4::Adjustment, glib::SignalHandlerId)>>,
        pub(super) hscroll_policy: Cell<gtk4::ScrollablePolicy>,
        pub(super) vscroll_policy: Cell<gtk4::ScrollablePolicy>,
        pub(super) state: RefCell<GridState>,
        pub(super) accessible: RefCell<AccessibleTree>,
        /// Whether the pointer shows the resize cursor.
        pub(super) resize_cursor: Cell<bool>,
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
                accessible: RefCell::new(AccessibleTree::default()),
                resize_cursor: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridView {
        const NAME: &'static str = "LeanRowsGridView";
        type Type = super::GridView;
        type ParentType = gtk4::Widget;
        type Interfaces = (gtk4::Scrollable, gtk4::Accessible);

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
            obj.add_resize_controllers();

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

            // High contrast comes from GTK's settings: the theme name, and
            // on GTK 4.20 and newer the interface contrast.
            if let Some(settings) = gtk4::Settings::default() {
                obj.follow_contrast(&settings);
                for property in ["gtk-theme-name", "gtk-interface-contrast"] {
                    if settings.find_property(property).is_none() {
                        continue;
                    }
                    let weak = obj.downgrade();
                    settings.connect_notify_local(Some(property), move |settings, _| {
                        if let Some(grid) = weak.upgrade() {
                            grid.follow_contrast(settings);
                        }
                    });
                }
            }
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
            self.obj().sync_accessible_children();
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            self.paint_snapshot(snapshot);
        }
    }

    impl ScrollableImpl for GridView {}

    impl AccessibleImpl for GridView {
        fn first_accessible_child(&self) -> Option<gtk4::Accessible> {
            let first_request = !self.accessible.borrow().requested;
            if first_request {
                self.accessible.borrow_mut().requested = true;
                self.obj().sync_accessible_children();
            }
            self.accessible
                .borrow()
                .rows
                .first()
                .cloned()
                .map(Cast::upcast)
        }
    }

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
                        grid.sync_accessible_children();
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
            let zoom = self.state.borrow().zoom;
            let font = super::zoomed_font(&ctx, zoom);
            let metrics = ctx.metrics(Some(&font), None);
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
            layout.set_font_description(Some(&font));
            state.pango_layout = Some(layout);
            state.font_height_px = (ascent_px.max(0.0) + descent_px.max(0.0)).max(12.0);
            let rows = state.geometry.row_count();
            state.lay_out(rows, row_height);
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
            let palette = grid_palette(state.high_contrast);
            let mut frame = FrameRecord {
                frames: state.frame.frames.saturating_add(1),
                text_rgba: rgba_bits(&text_color),
                high_contrast: state.high_contrast,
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
                    palette,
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
                palette,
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
    palette: GridPalette,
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

    let stripe = faded(ctx.text_color, ctx.palette.stripe_alpha);
    let active_row_bg = faded(ctx.text_color, ctx.palette.active_row_alpha);
    let grid_line = faded(ctx.text_color, ctx.palette.grid_line_alpha);
    frame.grid_line_rgba = rgba_bits(&grid_line);
    let active_border = match ctx.palette.active_border {
        ActiveBorder::Accent => ACTIVE_CELL_BORDER_COLOR,
        ActiveBorder::Text => *ctx.text_color,
    };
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
                paint_border_box(ctx.snapshot, &cell_rect, &active_border);
                frame.active_border_rgba = Some(rgba_bits(&active_border));
            }

            // Column 0 is the row number the worker wrote; the others are
            // the file's shown fields. A row not yet in the cache stays
            // empty.
            let Some(text) = ctx.state.columns.cell_text(&cache, row, col) else {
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
    ctx.snapshot.append_color(
        &faded(ctx.text_color, ctx.palette.header_alpha),
        &header_rect,
    );
    let grid_line = faded(ctx.text_color, ctx.palette.grid_line_alpha);

    if let Some(col_range) = visible_cols {
        for col in col_range {
            let Some((col_x, col_w)) = ctx.geo.col_bounds(col) else {
                continue;
            };
            let x = col_x - ctx.h_offset;
            let cell_rect = graphene::Rect::new(x, 0.0, col_w, row_h);
            sync_layout_width(ctx.pango_layout, col_w, ctx.last_layout_w);

            ctx.snapshot.push_clip(&cell_rect);
            ctx.state.scratch.clear();
            let header = ctx.state.columns.header(col);
            ctx.state.scratch.push_str(&header);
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
    /// so rows arriving during the scan do not move the view. `columns`
    /// says which file column each grid column shows.
    pub fn set_shape(&self, total_rows: u64, columns: ColumnView) {
        let total_cols = columns.grid_columns();
        let (resized, changed) = {
            let mut state = self.imp().state.borrow_mut();
            let geometry = &state.geometry;
            let resized = geometry.row_count() != total_rows || geometry.col_count() != total_cols;
            let row_h = geometry.row_height();
            let changed = resized || state.columns != columns;
            state.columns = columns;
            if resized {
                state.lay_out(total_rows, row_h);
                state.active_row = state.active_row.min(total_rows.saturating_sub(1));
                state.active_col = state.active_col.min(total_cols.saturating_sub(1));
            }
            (resized, changed)
        };
        if resized {
            let facts = grid_facts(total_rows, total_cols);
            self.update_relation(&[
                gtk4::accessible::Relation::RowCount(facts.row_count),
                gtk4::accessible::Relation::ColCount(facts.col_count),
            ]);
            self.imp().sync_adjustments(self.width(), self.height());
        }
        if changed {
            let (row, col) = self.active_cell();
            self.update_accessible_for_cell(row, col);
            self.queue_draw();
            self.sync_accessible_children();
        }
    }

    /// Which file column each grid column shows, and the sort.
    #[must_use]
    pub fn columns(&self) -> ColumnView {
        self.imp().state.borrow().columns
    }

    /// The widths the reader set, for the tab to keep.
    #[must_use]
    pub fn widths(&self) -> ColumnWidths {
        self.imp().state.borrow().widths.clone()
    }

    /// Shows `columns` with the widths another tab kept. A drag in progress
    /// ends, so it cannot move on to this tab's columns.
    pub fn set_widths(&self, total_rows: u64, columns: ColumnView, widths: ColumnWidths) {
        {
            let mut state = self.imp().state.borrow_mut();
            state.resizing = None;
            state.widths = widths;
        }
        self.set_shape(total_rows, columns);
        self.lay_out_widths();
    }

    /// Lays the columns out again after a width changed.
    fn lay_out_widths(&self) {
        {
            let mut state = self.imp().state.borrow_mut();
            let rows = state.geometry.row_count();
            let row_h = state.geometry.row_height();
            state.lay_out(rows, row_h);
        }
        self.imp().sync_adjustments(self.width(), self.height());
        // The same rows and columns can be in view with other bounds.
        self.imp().accessible.borrow_mut().applied = None;
        self.queue_draw();
        self.sync_accessible_children();
    }

    /// Dragging a header divider sets the width of the column on its left,
    /// and the pointer shows the resize cursor over a divider.
    fn add_resize_controllers(&self) {
        let drag = gtk4::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.set_name(Some(HEADER_RESIZE_GESTURE));
        let weak = self.downgrade();
        drag.connect_drag_begin(move |gesture, x, y| {
            let begun = weak.upgrade().is_some_and(|grid| grid.begin_resize(x, y));
            gesture.set_state(if begun {
                gtk4::EventSequenceState::Claimed
            } else {
                gtk4::EventSequenceState::Denied
            });
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |_, moved, _| {
            if let Some(grid) = weak.upgrade() {
                grid.resize_by(moved);
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(grid) = weak.upgrade() {
                grid.imp().state.borrow_mut().resizing = None;
            }
        });
        self.add_controller(drag);

        let motion = gtk4::EventControllerMotion::new();
        let weak = self.downgrade();
        motion.connect_motion(move |_, x, y| {
            if let Some(grid) = weak.upgrade() {
                let resizing = grid.imp().state.borrow().resizing.is_some();
                grid.show_resize_cursor(resizing || grid.divider_at(x, y).is_some());
            }
        });
        let weak = self.downgrade();
        motion.connect_leave(move |_| {
            if let Some(grid) = weak.upgrade() {
                grid.show_resize_cursor(false);
            }
        });
        self.add_controller(motion);
    }

    fn show_resize_cursor(&self, show: bool) {
        if self.imp().resize_cursor.replace(show) != show {
            self.set_cursor_from_name(show.then_some("col-resize"));
        }
    }

    /// Takes hold of the divider at `(x, y)`; `false` when there is none.
    fn begin_resize(&self, x: f64, y: f64) -> bool {
        let Some(native) = self.divider_at(x, y) else {
            return false;
        };
        let mut state = self.imp().state.borrow_mut();
        let held = state
            .columns
            .file_column(native)
            .zip(state.geometry.col_bounds(native).map(|(_, width)| width));
        state.resizing = held;
        held.is_some()
    }

    /// Makes the held column `moved` pixels wider than when the drag began.
    fn resize_by(&self, moved: f64) {
        let changed = {
            let mut state = self.imp().state.borrow_mut();
            let Some((column, start)) = state.resizing else {
                return;
            };
            let zoom = state.zoom;
            #[allow(clippy::cast_possible_truncation)]
            state.widths.set(column, start + moved as f32, zoom)
        };
        if changed {
            self.lay_out_widths();
        }
    }

    /// The grid column whose divider is at `(x, y)` in the widget.
    #[must_use]
    pub fn divider_at(&self, x: f64, y: f64) -> Option<usize> {
        let h_scroll = self
            .imp()
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let state = self.imp().state.borrow();
        #[allow(clippy::cast_possible_truncation)]
        state
            .geometry
            .hit_test_divider(x as f32, y as f32, h_scroll.max(0.0) as f32)
    }

    /// Where grid column `col`'s divider is in the header, when it is in
    /// view.
    #[must_use]
    pub fn divider_point(&self, col: usize) -> Option<(f64, f64)> {
        let (x, y) = self.header_point(col)?;
        let x = x + f64::from(self.col_width(col)? / 2.0);
        (x < f64::from(self.width())).then_some((x, y))
    }

    /// The grid column whose header is at `(x, y)` in the widget, or `None`
    /// when the point is not on a header.
    #[must_use]
    pub fn header_at(&self, x: f64, y: f64) -> Option<usize> {
        let h_scroll = self
            .imp()
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let state = self.imp().state.borrow();
        #[allow(clippy::cast_possible_truncation)]
        state
            .geometry
            .hit_test_header(x as f32, y as f32, h_scroll.max(0.0) as f32)
    }

    /// The middle of grid column `col`'s header in the widget, when it is
    /// in view.
    #[must_use]
    pub fn header_point(&self, col: usize) -> Option<(f64, f64)> {
        let h_scroll = self
            .imp()
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let state = self.imp().state.borrow();
        let (col_x, col_w) = state.geometry.col_bounds(col)?;
        #[allow(clippy::cast_possible_truncation)]
        let x = col_x - h_scroll.max(0.0) as f32 + col_w / 2.0;
        let width = i32_to_nonneg_f32(self.width());
        if x < 0.0 || x >= width {
            return None;
        }
        Some((f64::from(x), f64::from(state.geometry.row_height() / 2.0)))
    }

    /// Replaces the row cache the cells are drawn from.
    pub fn set_cache(&self, cache: Arc<ImmutableRowCache>) {
        self.imp().state.borrow_mut().cache = cache;
        let (row, col) = self.active_cell();
        self.update_accessible_for_cell(row, col);
        self.queue_draw();
        self.sync_accessible_children();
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
        self.sync_accessible_children();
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

    /// What the viewport shows, in the file's own columns: the top row, and
    /// the first data column in view. `None` before the grid has a size.
    #[must_use]
    pub fn place(&self) -> Option<ViewPlace> {
        let (row, _) = self.visible_rows()?;
        let scroll = self
            .imp()
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let width = i32_to_nonneg_f32(self.width());
        let state = self.imp().state.borrow();
        let first = state.geometry.visible_cols(scroll, width)?.start;
        let column = state.columns.file_column(first)?.saturating_sub(1);
        Some(ViewPlace { row, column })
    }

    /// Shows `place`: its row at the top and its column at the left. The
    /// row's cell becomes the active one, so the keys go on from there.
    pub fn show_place(&self, place: ViewPlace) {
        // The first data column has the row numbers before it.
        let native = if place.column == 0 {
            Some(0)
        } else {
            self.columns().native_column(place.column.saturating_add(1))
        };
        let left = native.and_then(|native| {
            let state = self.imp().state.borrow();
            let left = state.geometry.col_bounds(native)?.0;
            Some((native, f64::from(left)))
        });
        self.select_cell(place.row, left.map_or(0, |(native, _)| native), false);
        let vadj = self.imp().vadjustment.borrow().clone();
        let hadj = self.imp().hadjustment.borrow().clone();
        if let Some(vadj) = vadj {
            #[allow(clippy::cast_precision_loss)]
            vadj.set_value(place.row as f64);
        }
        if let (Some(hadj), Some((_, left))) = (hadj, left) {
            hadj.set_value(left);
        }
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

    /// The rows' zoom in percent.
    #[must_use]
    pub fn zoom(&self) -> u32 {
        self.imp().state.borrow().zoom
    }

    /// Sets the rows' zoom: the grid's font and its column widths. The
    /// vertical position is in rows and stays; the horizontal one keeps
    /// its share of the width. Returns whether the zoom changed.
    pub fn set_zoom(&self, zoom: u32) -> bool {
        let zoom = normalize_zoom(zoom);
        let hadj = self.imp().hadjustment.borrow().clone();
        let share = hadj.as_ref().map_or(0.0, |adj| {
            let span = adj.upper() - adj.page_size();
            if span > 0.0 { adj.value() / span } else { 0.0 }
        });
        {
            let mut state = self.imp().state.borrow_mut();
            if state.zoom == zoom {
                return false;
            }
            state.zoom = zoom;
        }
        self.imp().refresh_font_metrics();
        self.imp().sync_adjustments(self.width(), self.height());
        if let Some(adj) = hadj {
            let span = (adj.upper() - adj.page_size()).max(0.0);
            adj.set_value(share * span);
        }
        self.queue_draw();
        self.sync_accessible_children();
        true
    }

    /// The height of a row and of the header band, in pixels.
    #[must_use]
    pub fn row_height(&self) -> f32 {
        self.imp().state.borrow().geometry.row_height()
    }

    /// The width of column `col`, in pixels.
    #[must_use]
    pub fn col_width(&self, col: usize) -> Option<f32> {
        self.imp()
            .state
            .borrow()
            .geometry
            .col_bounds(col)
            .map(|(_, width)| width)
    }

    /// The cell `(row, col)` in widget pixels, when all of it is in view.
    #[must_use]
    pub fn cell_box(&self, row: u64, col: usize) -> Option<ink::Cell> {
        let v_scroll = self
            .imp()
            .vadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let h_scroll = self
            .imp()
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let width = i32_to_nonneg_f32(self.width());
        let height = i32_to_nonneg_f32(self.height());
        let state = self.imp().state.borrow();
        let rows = state.geometry.visible_rows(v_scroll, height)?;
        if row < rows.first_row || row > rows.last_row {
            return None;
        }
        let row_h = state.geometry.row_height();
        #[allow(clippy::cast_precision_loss)]
        let y = row_h - rows.subrow_offset_px() + (row - rows.first_row) as f32 * row_h;
        let (col_x, col_w) = state.geometry.col_bounds(col)?;
        #[allow(clippy::cast_possible_truncation)]
        let x = col_x - h_scroll.max(0.0) as f32;
        if x < 0.0 || y < row_h || x + col_w > width || y + row_h > height {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some(ink::Cell {
            x: x.round() as usize,
            y: y.round() as usize,
            width: col_w.round() as usize,
            height: row_h.round() as usize,
        })
    }

    /// How many glyphs of the cell's text have no font, laid out as the
    /// grid lays it out; `None` when the row is not cached.
    #[must_use]
    pub fn unknown_glyphs(&self, row: u64, col: usize) -> Option<i32> {
        let state = self.imp().state.borrow();
        let text = state.columns.cell_text(&state.cache, row, col)?;
        let (_, col_w) = state.geometry.col_bounds(col)?;
        let layout = self.create_pango_layout(Some(text));
        layout.set_single_paragraph_mode(true);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_font_description(Some(&zoomed_font(&self.pango_context(), state.zoom)));
        #[allow(clippy::cast_possible_truncation)]
        layout.set_width(((col_w - 2.0 * CELL_PADDING_X).max(1.0) * pango_scale_f32()) as i32);
        Some(layout.unknown_glyphs_count())
    }

    fn update_accessible_for_cell(&self, row: u64, col: usize) {
        let label = {
            let state = self.imp().state.borrow();
            active_cell_name(&state.cache, row, col, &state.columns)
        };
        if label == self.imp().state.borrow().accessible_label {
            return;
        }
        self.update_property(&[gtk4::accessible::Property::Label(&label)]);
        self.imp().state.borrow_mut().accessible_label = label;
    }
}

impl GridView {
    /// Gives the accessible rows and cells the view's rows, columns, names
    /// and active cell. Does nothing until a screen reader has asked for
    /// the grid's children, or when nothing changed since the last call.
    pub fn sync_accessible_children(&self) {
        let imp = self.imp();
        if !imp.accessible.borrow().requested {
            return;
        }
        let v_scroll = imp
            .vadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let h_scroll = imp
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let width = i32_to_nonneg_f32(self.width());
        let height = i32_to_nonneg_f32(self.height());
        let (visible, span, cache, columns, geometry, active) = {
            let state = imp.state.borrow();
            let visible = state.geometry.visible_rows(v_scroll, height);
            let span = AccessibleSpan::new(
                visible.map(|rows| (rows.first_row, rows.last_row)),
                state.geometry.visible_cols(h_scroll, width),
            );
            (
                visible,
                span,
                Arc::clone(&state.cache),
                state.columns,
                state.geometry.clone(),
                (state.active_row, state.active_col),
            )
        };
        #[allow(clippy::cast_possible_truncation)]
        let h_offset = h_scroll.max(0.0) as f32;
        let subrow = visible.map_or(0.0, VisibleRows::subrow_offset_px);
        let view = AppliedView {
            span: span.clone(),
            cache: Arc::as_ptr(&cache) as usize,
            columns,
            active,
            origin_bits: (h_offset.to_bits(), subrow.to_bits()),
            size: (self.width(), self.height()),
        };
        if imp.accessible.borrow().applied.as_ref() == Some(&view) {
            return;
        }

        // A row or cell object keeps its role for life, so the objects are
        // made again when the number of rows, the number of columns or the
        // place of the row header changes; otherwise they are reused.
        let roles = span.cell_roles();
        let rebuild = {
            let tree = imp.accessible.borrow();
            tree.rows.len() != span.row_slots() || tree.roles != roles
        };
        if rebuild {
            let widget = self.upcast_ref::<gtk4::Widget>();
            // A screen reader keeps the rows it has read. Hiding the old
            // rows sends it children-changed (removed) for each, so it drops
            // them; GTK 4.14 has no other way for an accessible that is not a
            // widget to say so. The grid is not borrowed here: GTK walks the
            // grid's children to find each row's index.
            let old = imp.accessible.borrow().rows.clone();
            for row in &old {
                row.update_state(&[gtk4::accessible::State::Hidden(true)]);
            }
            let rows: Vec<GridRowAccessible> = (0..span.row_slots())
                .map(|_| GridRowAccessible::new(widget, &roles))
                .collect();
            for pair in rows.windows(2) {
                pair[0].set_next(Some(&pair[1]));
            }
            // The old objects are dropped outside the borrow: their
            // finalization may call back into the grid.
            let replaced = std::mem::replace(&mut imp.accessible.borrow_mut().rows, rows);
            drop(replaced);
            drop(old);
            imp.accessible.borrow_mut().roles = roles;
            // Each new row is given the grid as parent, which makes its
            // context live when the grid's is, then marked shown, which
            // sends children-changed (added).
            let rows = imp.accessible.borrow().rows.clone();
            for (index, row) in rows.iter().enumerate() {
                row.set_accessible_parent(Some(self), rows.get(index + 1));
                row.update_state(&[gtk4::accessible::State::Hidden(false)]);
            }
        }

        let rows = imp.accessible.borrow().rows.clone();
        let row_h = geometry.row_height();
        let base_y = row_h - subrow;
        for (slot, (row_object, row)) in rows.iter().zip(span.rows.clone()).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let y = base_y + (slot as f32) * row_h;
            let facts = row_facts(&cache, row);
            row_object.apply(&facts, (0, round_px(y), round_px(width), round_px(row_h)));
            for (cell, col) in row_object.cells().iter().zip(span.cols.clone()) {
                let (col_x, col_w) = geometry.col_bounds(col).unwrap_or((0.0, 0.0));
                let bounds = (
                    round_px(col_x - h_offset),
                    0,
                    round_px(col_w),
                    round_px(row_h),
                );
                cell.apply(
                    &cell_facts(&cache, row, col, &columns),
                    facts.row_index,
                    bounds,
                    (row, col) == active,
                );
            }
        }
        imp.accessible.borrow_mut().applied = Some(view);
    }

    /// Reads whether `settings` ask for high contrast, and redraws when
    /// that changed.
    pub fn follow_contrast(&self, settings: &gtk4::Settings) {
        let next = settings_high_contrast(settings);
        let changed = {
            let mut state = self.imp().state.borrow_mut();
            let changed = state.high_contrast != next;
            state.high_contrast = next;
            changed
        };
        if changed {
            self.queue_draw();
        }
    }

    /// Whether the grid draws with the high contrast palette.
    #[must_use]
    pub fn high_contrast(&self) -> bool {
        self.imp().state.borrow().high_contrast
    }

    /// The rows and columns the window shows now: the objects a screen
    /// reader gets once it asks.
    #[must_use]
    pub fn view_span(&self) -> AccessibleSpan {
        let imp = self.imp();
        let v_scroll = imp
            .vadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let h_scroll = imp
            .hadjustment
            .borrow()
            .as_ref()
            .map_or(0.0, gtk4::Adjustment::value);
        let state = imp.state.borrow();
        AccessibleSpan::new(
            state
                .geometry
                .visible_rows(v_scroll, i32_to_nonneg_f32(self.height()))
                .map(|rows| (rows.first_row, rows.last_row)),
            state
                .geometry
                .visible_cols(h_scroll, i32_to_nonneg_f32(self.width())),
        )
    }

    /// The accessible row objects the grid holds, and the cells in each.
    #[must_use]
    pub fn accessible_shape(&self) -> (usize, usize) {
        let tree = self.imp().accessible.borrow();
        let cells = tree.rows.first().map_or(0, |row| row.cells().len());
        (tree.rows.len(), cells)
    }

    /// Whether GTK holds the table size relations on the grid, the row
    /// position relations on every row object, and the position relations
    /// on the active cell's object (a row index, and a column index for a
    /// data cell). The values cannot be read back through GTK; the
    /// `grid_a11y` tests pin them.
    #[must_use]
    pub fn accessible_relations_set(&self) -> (bool, bool, bool) {
        use gtk4::AccessibleRelation as Relation;
        let grid = gtk4::test_accessible_has_relation(self, Relation::RowCount)
            && gtk4::test_accessible_has_relation(self, Relation::ColCount);
        let (_, active_col) = self.active_cell();
        let tree = self.imp().accessible.borrow();
        let rows = !tree.rows.is_empty()
            && tree.rows.iter().all(|row| {
                gtk4::test_accessible_has_relation(row, Relation::RowIndex)
                    && gtk4::test_accessible_has_relation(row, Relation::RowIndexText)
            });
        let active = tree
            .rows
            .iter()
            .flat_map(GridRowAccessible::cells)
            .find(crate::grid_accessible::GridCellAccessible::is_active);
        let cell = active.is_some_and(|cell| {
            gtk4::test_accessible_has_relation(&cell, Relation::RowIndex)
                && gtk4::test_accessible_has_relation(&cell, Relation::ColIndexText)
                && (active_col == 0
                    || gtk4::test_accessible_has_relation(&cell, Relation::ColIndex))
        });
        (grid, rows, cell)
    }
}

#[allow(clippy::cast_possible_truncation)]
fn round_px(value: f32) -> i32 {
    value.round() as i32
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

/// Whether GTK's `settings` ask for high contrast: the theme name, and on
/// GTK 4.20 and newer the interface contrast.
pub fn settings_high_contrast(settings: &gtk4::Settings) -> bool {
    let theme = settings.gtk_theme_name();
    let contrast = settings
        .find_property("gtk-interface-contrast")
        .and_then(|_| {
            settings
                .property_value("gtk-interface-contrast")
                .transform::<i32>()
                .ok()
        })
        .and_then(|value| value.get::<i32>().ok());
    high_contrast(theme.as_deref(), contrast)
}

/// The widget's font at `zoom` percent.
fn zoomed_font(ctx: &pango::Context, zoom: u32) -> pango::FontDescription {
    let mut font = ctx.font_description().unwrap_or_default();
    if font.size() <= 0 || zoom == DEFAULT_ZOOM {
        return font;
    }
    let size = i64::from(font.size()) * i64::from(zoom) / 100;
    let size = i32::try_from(size).unwrap_or(i32::MAX).max(1);
    if font.is_size_absolute() {
        font.set_absolute_size(f64::from(size));
    } else {
        font.set_size(size);
    }
    font
}

#[allow(clippy::cast_precision_loss)]
const fn pango_scale_f32() -> f32 {
    pango::SCALE as f32
}

#[allow(clippy::cast_precision_loss)]
const fn i32_to_nonneg_f32(val: i32) -> f32 {
    if val <= 0 { 0.0 } else { val as f32 }
}
