//! The grid: one `NSView` that draws only the rows and columns on screen.
//!
//! The view is the size of its window. It keeps a fractional top row and a
//! horizontal offset in points instead of a scroll view as tall as the file,
//! and a vertical `NSScroller` of its own maps the top row to the knob. Cell
//! text comes from the worker's [`ImmutableRowCache`] by lookup only: drawing
//! never reads the file or waits for the worker. A scroll to rows that are
//! not cached keeps the last frame for up to [`ROWS_WAIT`]; after that, a row
//! the worker has not sent yet is drawn empty until it arrives, as the GTK
//! grid draws it.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use leanrows_shell::ImmutableRowCache;
use leanrows_shell::zoom::DEFAULT_ZOOM;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSAccessibilityElement, NSAccessibilityPostNotification, NSAccessibilityRowRole,
    NSAccessibilitySelectedRowsChangedNotification, NSAutoresizingMaskOptions, NSControlSize,
    NSEvent, NSEventModifierFlags, NSGraphicsContext, NSPasteboardTypeFileURL, NSResponder,
    NSScroller, NSScrollerPart, NSScrollerStyle, NSView,
};
use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGContext;
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSPoint, NSRect, NSSize, NSString};

use leanrows_shell::columns::ColumnView;
use leanrows_shell::localization::english;

use crate::geometry::{CELL_PADDING_X, Geometry, ROW_PADDING_Y, f64_to_u64};
use crate::row_names::row_name;
use crate::text::CellFont;
use leanrows_shell::places::ViewPlace;
use leanrows_shell::themes::{LIGHT, Rgb, ThemeColors};

/// The size of the grid's text at 100% zoom, in points.
const FONT_SIZE: f64 = 13.0;

/// How long a scroll to rows that are not cached keeps the last frame on
/// screen before it draws the new rows empty.
pub const ROWS_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

/// What one `drawRect:` did, for the app's measurements.
#[derive(Clone, Copy, Debug)]
pub struct FrameRecord {
    pub draw_us: u64,
    pub first_row: Option<u64>,
    pub last_row: Option<u64>,
    /// Every visible row had its cells in the cache.
    pub all_rows_cached: bool,
}

pub struct GridState {
    geometry: Geometry,
    cache: Arc<ImmutableRowCache>,
    /// The fractional row at the top of the body.
    top: f64,
    /// How far the data columns are scrolled left, in points.
    left: f64,
    font: Option<CellFont>,
    scroller: Option<Retained<NSScroller>>,
    /// A scroll moved to rows that were not cached: the last frame stays on
    /// screen until they are, or until [`ROWS_WAIT`] has passed.
    waiting_since: Option<Instant>,
    /// The file's columns as the grid shows them: hidden columns, titles
    /// and the sort arrow, by the shared rule.
    view: ColumnView,
    /// The display row a find, go-to or click landed on, drawn highlighted.
    active_row: Option<u64>,
    palette: &'static ThemeColors,
    /// The zoom in percent; the cell font is `FONT_SIZE` scaled by it.
    zoom: u32,
    /// What `VoiceOver` calls the grid: the file's name.
    label: String,
}

pub struct GridIvars {
    /// The document this grid shows, for the app's callbacks.
    doc: u32,
    state: RefCell<GridState>,
}

#[allow(unsafe_code)]
mod class {
    use super::{
        AnyObject, DefinedClass, GridIvars, NSArray, NSEvent, NSObject, NSRect, NSResponder,
        NSScroller, NSSize, NSString, NSView, Retained, msg_send,
    };
    use objc2::{MainThreadOnly, define_class};

    define_class!(
        // SAFETY:
        // - NSView may be subclassed, and its designated initializer is
        //   called in `GridView::new`.
        // - `GridView` does not implement `Drop`.
        #[unsafe(super(NSView, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = GridIvars]
        pub struct GridView;

        impl GridView {
            #[unsafe(method(isFlipped))]
            fn is_flipped(&self) -> bool {
                true
            }

            #[unsafe(method(isOpaque))]
            fn is_opaque(&self) -> bool {
                true
            }

            #[unsafe(method(acceptsFirstResponder))]
            fn accepts_first_responder(&self) -> bool {
                true
            }

            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, _dirty: NSRect) {
                self.draw();
            }

            #[unsafe(method(scrollWheel:))]
            fn scroll_wheel(&self, event: &NSEvent) {
                self.scroll_by_event(event);
            }

            #[unsafe(method(keyDown:))]
            fn key_down(&self, event: &NSEvent) {
                if !self.handle_key(event) {
                    // SAFETY: `keyDown:` takes one NSEvent, as passed.
                    let () = unsafe { msg_send![super(self), keyDown: event] };
                }
            }

            #[unsafe(method(setFrameSize:))]
            fn set_frame_size(&self, size: NSSize) {
                // SAFETY: `setFrameSize:` takes one NSSize, as passed.
                let () = unsafe { msg_send![super(self), setFrameSize: size] };
                self.layout_scroller();
            }

            #[unsafe(method(mouseDown:))]
            fn mouse_down(&self, event: &NSEvent) {
                self.click(event, false);
            }

            #[unsafe(method(rightMouseDown:))]
            fn right_mouse_down(&self, event: &NSEvent) {
                self.click(event, true);
            }

            #[unsafe(method(viewDidChangeEffectiveAppearance))]
            fn view_did_change_effective_appearance(&self) {
                crate::app::appearance_changed();
            }

            #[unsafe(method(isAccessibilityElement))]
            fn is_accessibility_element(&self) -> bool {
                true
            }

            #[unsafe(method(accessibilityRole))]
            fn accessibility_role(&self) -> *const NSString {
                // SAFETY: an AppKit constant, valid for the process.
                let role: &NSString = unsafe { objc2_app_kit::NSAccessibilityTableRole };
                role
            }

            #[unsafe(method(accessibilityLabel))]
            fn accessibility_label(&self) -> *const NSString {
                // Autoreleased, as an accessor's result is.
                let label = NSString::from_str(&self.ivars().state.borrow().label);
                Retained::autorelease_return(label)
            }

            #[unsafe(method(accessibilityChildren))]
            fn accessibility_children(&self) -> *mut NSArray<AnyObject> {
                Retained::autorelease_return(self.row_elements(false))
            }

            #[unsafe(method(accessibilityRows))]
            fn accessibility_rows(&self) -> *mut NSArray<AnyObject> {
                Retained::autorelease_return(self.row_elements(false))
            }

            #[unsafe(method(accessibilityVisibleRows))]
            fn accessibility_visible_rows(&self) -> *mut NSArray<AnyObject> {
                Retained::autorelease_return(self.row_elements(false))
            }

            #[unsafe(method(accessibilitySelectedRows))]
            fn accessibility_selected_rows(&self) -> *mut NSArray<AnyObject> {
                Retained::autorelease_return(self.row_elements(true))
            }

            #[unsafe(method(draggingEntered:))]
            fn dragging_entered(&self, sender: &AnyObject) -> usize {
                // NSDragOperationCopy for file URLs, none for anything else.
                usize::from(!super::dropped_paths(sender).is_empty())
            }

            #[unsafe(method(performDragOperation:))]
            fn perform_drag_operation(&self, sender: &AnyObject) -> bool {
                let paths = super::dropped_paths(sender);
                for path in &paths {
                    crate::app::open_dropped(path);
                }
                !paths.is_empty()
            }

            #[unsafe(method(scrollerMoved:))]
            fn scroller_moved(&self, sender: &AnyObject) {
                if let Some(scroller) = sender.downcast_ref::<NSScroller>() {
                    self.follow_scroller(scroller);
                }
            }
        }
    );
}

pub use class::GridView;

impl GridView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, doc: u32) -> Retained<Self> {
        let font = CellFont::system(FONT_SIZE);
        let (ascent, descent) = font
            .as_ref()
            .map_or((10.0, 3.0), |f| (f.ascent(), f.descent()));
        let this = Self::alloc(mtm).set_ivars(GridIvars {
            doc,
            state: RefCell::new(GridState {
                geometry: Geometry::new(0, 0, ascent, descent),
                cache: Arc::default(),
                top: 0.0,
                left: 0.0,
                font,
                scroller: None,
                waiting_since: None,
                view: ColumnView::EMPTY,
                active_row: None,
                palette: &LIGHT,
                zoom: DEFAULT_ZOOM,
                label: String::new(),
            }),
        });
        // SAFETY: `initWithFrame:` is NSView's designated initializer.
        #[allow(unsafe_code)]
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.add_scroller(mtm);
        // SAFETY: an AppKit constant; the array holds NSString types.
        #[allow(unsafe_code)]
        let file_url = unsafe { NSPasteboardTypeFileURL };
        this.registerForDraggedTypes(&NSArray::from_slice(&[file_url]));
        this
    }

    fn add_scroller(&self, mtm: MainThreadMarker) {
        let width = NSScroller::scrollerWidthForControlSize_scrollerStyle(
            NSControlSize::Regular,
            NSScrollerStyle::Legacy,
            mtm,
        );
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, 100.0));
        // SAFETY: `initWithFrame:` is NSScroller's designated initializer.
        #[allow(unsafe_code)]
        let scroller: Retained<NSScroller> =
            unsafe { msg_send![NSScroller::alloc(mtm), initWithFrame: frame] };
        scroller.setScrollerStyle(NSScrollerStyle::Legacy);
        scroller.setEnabled(false);
        // SAFETY: the target is this view, which owns the scroller as a
        // subview and so outlives it; `scrollerMoved:` takes the sender.
        #[allow(unsafe_code)]
        unsafe {
            scroller.setTarget(Some(self));
            scroller.setAction(Some(sel!(scrollerMoved:)));
        }
        scroller.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        self.addSubview(&scroller);
        self.ivars().state.borrow_mut().scroller = Some(scroller);
        self.layout_scroller();
    }

    fn scroller_width(&self) -> f64 {
        self.ivars()
            .state
            .borrow()
            .scroller
            .as_ref()
            .map_or(0.0, |scroller| scroller.frame().size.width)
    }

    fn header_height(&self) -> f64 {
        self.ivars().state.borrow().geometry.row_height()
    }

    /// The body: the grid below the header and left of the scroller.
    fn body_size(&self) -> (f64, f64) {
        let bounds = self.bounds();
        let width = (bounds.size.width - self.scroller_width()).max(0.0);
        (width, (bounds.size.height - self.header_height()).max(0.0))
    }

    fn layout_scroller(&self) {
        let bounds = self.bounds();
        let header = self.header_height();
        let state = self.ivars().state.borrow();
        if let Some(scroller) = &state.scroller {
            let width = scroller.frame().size.width;
            scroller.setFrame(NSRect::new(
                NSPoint::new(bounds.size.width - width, header),
                NSSize::new(width, (bounds.size.height - header).max(0.0)),
            ));
        }
        drop(state);
        self.update_scroller();
    }

    /// Sets the knob from the top row and the rows on a page.
    fn update_scroller(&self) {
        let (_, body_height) = self.body_size();
        let state = self.ivars().state.borrow();
        let Some(scroller) = &state.scroller else {
            return;
        };
        let max_top = state.geometry.max_top(body_height);
        let rows = state.geometry.rows();
        if rows == 0 || max_top <= 0.0 {
            scroller.setEnabled(false);
            return;
        }
        #[allow(clippy::cast_precision_loss, reason = "row counts stay far below 2^53")]
        let proportion = (state.geometry.page_rows(body_height) / rows as f64).clamp(0.0, 1.0);
        scroller.setEnabled(true);
        scroller.setKnobProportion(proportion);
        scroller.setDoubleValue(state.top / max_top);
    }

    /// The file has `rows` rows so far, shown through `view`.
    pub fn set_view(&self, rows: u64, view: ColumnView) {
        let (_, body_height) = self.body_size();
        {
            let mut state = self.ivars().state.borrow_mut();
            let (ascent, descent) = state
                .font
                .as_ref()
                .map_or((10.0, 3.0), |font| (font.ascent(), font.descent()));
            let shown = view.grid_columns().saturating_sub(1);
            state.view = view;
            state.geometry = Geometry::new(rows, shown, ascent, descent);
            state.top = state.geometry.clamp_top(state.top, body_height);
        }
        self.update_scroller();
        self.redraw_unless_waiting();
    }

    pub fn set_cache(&self, cache: Arc<ImmutableRowCache>) {
        self.ivars().state.borrow_mut().cache = cache;
        if self.visible_rows_cached() {
            self.ivars().state.borrow_mut().waiting_since = None;
        }
        self.redraw_unless_waiting();
    }

    /// Whether every row on screen is in the cache. The cache holds one run
    /// of rows, so the first and last visible rows decide.
    fn visible_rows_cached(&self) -> bool {
        let (_, body_height) = self.body_size();
        let state = self.ivars().state.borrow();
        state
            .geometry
            .visible_rows(state.top, body_height)
            .is_none_or(|rows| {
                state.cache.contains_row(rows.first) && state.cache.contains_row(rows.last)
            })
    }

    fn redraw_unless_waiting(&self) {
        if self.ivars().state.borrow().waiting_since.is_none() {
            self.setNeedsDisplay(true);
        }
    }

    /// Draws the header arrow for `sort`, the committed sort.
    pub fn set_sort(&self, sort: Option<leanrows_core::SortRequest>) {
        self.ivars().state.borrow_mut().view.sorted = sort;
        self.redraw_unless_waiting();
    }

    pub fn set_active_row(&self, row: Option<u64>) {
        self.ivars().state.borrow_mut().active_row = row;
        self.redraw_unless_waiting();
        // SAFETY: an AppKit constant, posted for this view.
        #[allow(unsafe_code)]
        unsafe {
            NSAccessibilityPostNotification(self, NSAccessibilitySelectedRowsChangedNotification);
        }
    }

    /// Draws in `palette`, one of the shared themes' colours.
    pub fn set_palette(&self, palette: &'static ThemeColors) {
        self.ivars().state.borrow_mut().palette = palette;
        self.setNeedsDisplay(true);
    }

    /// The body colour the grid draws with now, as `#rrggbb`.
    #[must_use]
    pub fn surface_hex(&self) -> String {
        self.ivars().state.borrow().palette.surface.hex()
    }

    /// Sets the zoom in percent: the cell font, and with it the row height.
    pub fn set_zoom(&self, zoom: u32) {
        let font = CellFont::system(FONT_SIZE * f64::from(zoom) / f64::from(DEFAULT_ZOOM));
        let (rows, view) = {
            let mut state = self.ivars().state.borrow_mut();
            if font.is_some() {
                state.font = font;
                state.zoom = zoom;
            }
            (state.geometry.rows(), state.view)
        };
        self.set_view(rows, view);
        self.layout_scroller();
        self.setNeedsDisplay(true);
    }

    /// The zoom in percent.
    #[must_use]
    pub fn zoom(&self) -> u32 {
        self.ivars().state.borrow().zoom
    }

    /// The row height in points, which follows the zoom.
    #[must_use]
    pub fn row_height(&self) -> f64 {
        self.header_height()
    }

    /// `VoiceOver`'s name for the active row, if it is on screen.
    #[must_use]
    pub fn selected_row_name(&self) -> Option<String> {
        let elements = self.row_elements(true);
        let element = elements.firstObject()?;
        // SAFETY: an accessibility element answers `accessibilityLabel` with
        // an NSString or nil.
        #[allow(unsafe_code)]
        let label: Option<Retained<NSString>> = unsafe { msg_send![&*element, accessibilityLabel] };
        label.map(|label| label.to_string())
    }

    /// What `VoiceOver` calls the grid.
    pub fn set_accessibility_name(&self, label: &str) {
        label.clone_into(&mut self.ivars().state.borrow_mut().label);
    }

    /// One accessibility row per row on screen, or only the active one. Each
    /// is named by [`row_name`]: the worker's name for the row, as the
    /// Windows and GTK grids use it, or its number while it is not cached.
    fn row_elements(&self, active_only: bool) -> Retained<NSArray<AnyObject>> {
        let (body_width, body_height) = self.body_size();
        let header = self.header_height();
        let rows: Vec<(u64, f64, String)> = {
            let state = self.ivars().state.borrow();
            let Some(visible) = state.geometry.visible_rows(state.top, body_height) else {
                return NSArray::new();
            };
            let row_height = state.geometry.row_height();
            (visible.first..=visible.last)
                .filter(|row| !active_only || state.active_row == Some(*row))
                .map(|row| {
                    let y = header + u64_to_f64(row - visible.first) * row_height - visible.offset;
                    (row, y, row_name(&state.cache, row))
                })
                .collect()
        };
        let Some(window) = self.window() else {
            return NSArray::new();
        };
        let elements: Vec<Retained<AnyObject>> = rows
            .into_iter()
            .map(|(_, y, name)| {
                let in_view = NSRect::new(
                    NSPoint::new(0.0, y),
                    NSSize::new(body_width, self.header_height()),
                );
                let frame = window.convertRectToScreen(self.convertRect_toView(in_view, None));
                // SAFETY: the role is AppKit's row role, the parent is this
                // view, which is an accessibility element.
                #[allow(unsafe_code)]
                unsafe {
                    NSAccessibilityElement::accessibilityElementWithRole_frame_label_parent(
                        NSAccessibilityRowRole,
                        frame,
                        Some(&NSString::from_str(&name)),
                        Some(self),
                    )
                }
            })
            .collect();
        NSArray::from_retained_slice(&elements)
    }

    /// The tab-separated text of display row `row`: the Row column, then
    /// each shown column, as the Windows app copies a row.
    ///
    /// # Errors
    ///
    /// The message, in English, when the row is not cached or a shown
    /// column is still loading.
    pub fn row_text(&self, row: u64) -> Result<String, &'static str> {
        let state = self.ivars().state.borrow();
        if !state.cache.contains_row(row) {
            return Err(english().copy_not_cached);
        }
        let mut cells = Vec::new();
        for file_column in state.view.shown() {
            if file_column != 0 && state.cache.skipped().contains(file_column) {
                return Err(english().copy_column_loading);
            }
            cells.push(state.cache.cell_utf8(row, file_column).unwrap_or_default());
        }
        Ok(cells.join("\t"))
    }

    /// A click in the header sorts by its column, or opens the sort menu for
    /// it with the secondary button; a click in the body takes the keyboard.
    fn click(&self, event: &NSEvent, secondary: bool) {
        // A Control-click is a secondary click on macOS.
        let secondary = secondary
            || event
                .modifierFlags()
                .contains(NSEventModifierFlags::Control);
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        let (_, body_height) = self.body_size();
        let (column, in_header, row) = {
            let state = self.ivars().state.borrow();
            let row_height = state.geometry.row_height();
            let in_header = point.y < row_height;
            let row = state
                .geometry
                .visible_rows(state.top, body_height)
                .and_then(|rows| {
                    let offset = (point.y - row_height + rows.offset) / row_height;
                    let row = rows.first + f64_to_u64(offset.floor());
                    (point.y >= row_height && row <= rows.last).then_some(row)
                });
            // The click names the file column under it: hidden columns move
            // the others left.
            let column = state
                .geometry
                .column_at(point.x, state.left)
                .and_then(|native| state.view.file_column(native));
            (column, in_header, row)
        };
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
        if !in_header {
            if let Some(row) = row {
                crate::app::row_clicked(self.ivars().doc, row);
            }
            return;
        }
        let Some(column) = column else {
            return;
        };
        if column == 0 {
            // A click on Row restores the file's order, as on Windows.
            if !secondary {
                crate::app::header_clicked(self.ivars().doc, 0);
            }
            return;
        }
        if secondary {
            crate::app::header_menu(self.ivars().doc, column, event, self);
        } else {
            crate::app::header_clicked(self.ivars().doc, column);
        }
    }

    /// Ends a wait for rows that has lasted [`ROWS_WAIT`]: the new rows are
    /// drawn, empty where they are still not cached.
    pub fn end_wait_if_due(&self) {
        let due = {
            let state = self.ivars().state.borrow();
            state
                .waiting_since
                .is_some_and(|since| since.elapsed() >= ROWS_WAIT)
        };
        if due {
            self.ivars().state.borrow_mut().waiting_since = None;
            self.setNeedsDisplay(true);
        }
    }

    /// The rows on screen, first and last, if any.
    #[must_use]
    pub fn visible_rows(&self) -> Option<(u64, u64)> {
        let (_, body_height) = self.body_size();
        let state = self.ivars().state.borrow();
        state
            .geometry
            .visible_rows(state.top, body_height)
            .map(|rows| (rows.first, rows.last))
    }

    /// Ink samples in the body below the header, read back from the view's
    /// own drawing at every second pixel: samples far from the theme's
    /// surface colour. Cell text and row numbers are; the rules are close to
    /// it. A body with no text has none. Used by `--measure-test`.
    #[must_use]
    pub fn body_ink_samples(&self) -> Option<u64> {
        let bounds = self.bounds();
        let rep = self.bitmapImageRepForCachingDisplayInRect(bounds)?;
        self.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        let (wide, high) = (rep.pixelsWide(), rep.pixelsHigh());
        if rep.bitsPerSample() != 8 || !(3..=4).contains(&rep.samplesPerPixel()) || wide <= 0 {
            return None;
        }
        let scale = f64::from(u32::try_from(high).ok()?) / bounds.size.height.max(1.0);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the header is a few dozen pixels high"
        )]
        let header = (self.header_height() * scale).ceil() as isize;
        let surface = self.ivars().state.borrow().palette.surface;
        let mut pixel = [0_usize; 5];
        let mut dark = 0_u64;
        for y in (header..high).step_by(2) {
            for x in (0..wide).step_by(2) {
                // SAFETY: `pixel` holds five samples, more than the three or
                // four this 8-bit representation has, and `x`, `y` are inside
                // its pixel bounds.
                #[allow(unsafe_code)]
                unsafe {
                    rep.getPixel_atX_y(std::ptr::NonNull::from(&mut pixel).cast(), x, y);
                }
                let distance = pixel[0].abs_diff(usize::from(surface.red))
                    + pixel[1].abs_diff(usize::from(surface.green))
                    + pixel[2].abs_diff(usize::from(surface.blue));
                if distance > INK_DISTANCE {
                    dark += 1;
                }
            }
        }
        Some(dark)
    }

    /// The text of grid column `column` (0 is the row number) in display
    /// row `row`, if that row is cached. Used by `--feature-test`.
    #[must_use]
    pub fn cell_text(&self, row: u64, column: usize) -> Option<String> {
        let state = self.ivars().state.borrow();
        state
            .view
            .cell_text(&state.cache, row, column)
            .map(str::to_owned)
    }

    /// How far the columns are scrolled to the left, in points. Used by
    /// `--feature-test`.
    #[must_use]
    pub fn columns_offset(&self) -> f64 {
        self.ivars().state.borrow().left
    }

    /// The title grid column `column` shows. Used by `--feature-test`.
    #[must_use]
    pub fn header_title(&self, column: usize) -> Option<String> {
        self.ivars().state.borrow().view.title(column)
    }

    /// The middle of the header cell of grid column `column`, in window
    /// coordinates, as a click there would report it.
    #[must_use]
    pub fn header_point_in_window(&self, column: usize) -> Option<NSPoint> {
        let (x, middle_y) = {
            let state = self.ivars().state.borrow();
            let (start, width) = state.geometry.column_bounds(column)?;
            let x = if column == 0 {
                start
            } else {
                start - state.left
            };
            (x + width / 2.0, state.geometry.row_height() / 2.0)
        };
        Some(self.convertPoint_toView(NSPoint::new(x, middle_y), None))
    }

    /// Puts `row` at the top of the body, or as near as the end allows.
    pub fn scroll_to_row(&self, row: u64) {
        let (_, body_height) = self.body_size();
        {
            let mut state = self.ivars().state.borrow_mut();
            state.top = state.geometry.top_for_row(row, body_height);
        }
        self.scrolled();
    }

    /// What the grid shows, in the file's own columns: the top row, and the
    /// first data column in view. `None` without rows.
    #[must_use]
    pub fn place(&self) -> Option<ViewPlace> {
        let (row, _) = self.visible_rows()?;
        let (body_width, _) = self.body_size();
        let state = self.ivars().state.borrow();
        let first = state
            .geometry
            .visible_data_columns(state.left, body_width)
            .start;
        let column = state.view.file_column(first)?.saturating_sub(1);
        Some(ViewPlace { row, column })
    }

    /// Shows `place`: its row at the top and its column next to the row
    /// numbers, or as near as the ends allow.
    pub fn show_place(&self, place: ViewPlace) {
        let left = {
            let state = self.ivars().state.borrow();
            let start = |native| state.geometry.column_bounds(native).map(|(x, _)| x);
            state
                .view
                .native_column(place.column.saturating_add(1))
                .and_then(start)
                .zip(start(1))
                .map_or(0.0, |(column, first)| column - first)
        };
        self.ivars().state.borrow_mut().left = self.clamp_left(left);
        self.scroll_to_row(place.row);
    }

    fn clamp_left(&self, left: f64) -> f64 {
        let (body_width, _) = self.body_size();
        let state = self.ivars().state.borrow();
        let numbers = state.geometry.column_bounds(0).map_or(0.0, |(_, w)| w);
        let max_left = (state.geometry.total_width() - numbers - (body_width - numbers)).max(0.0);
        left.clamp(0.0, max_left)
    }

    /// Scrolls by `delta` rows, as a wheel or trackpad does; the end of the
    /// file stops it.
    pub fn scroll_by_rows(&self, delta: f64) {
        self.scroll_rows(delta);
    }

    fn scroll_rows(&self, delta: f64) {
        let (_, body_height) = self.body_size();
        {
            let mut state = self.ivars().state.borrow_mut();
            state.top = state.geometry.clamp_top(state.top + delta, body_height);
        }
        self.scrolled();
    }

    fn scroll_columns(&self, delta: f64) {
        let left = self.clamp_left(self.columns_offset() + delta);
        self.ivars().state.borrow_mut().left = left;
        self.setNeedsDisplay(true);
        crate::app::grid_scrolled(self.ivars().doc);
    }

    fn scrolled(&self) {
        self.update_scroller();
        if self.visible_rows_cached() {
            self.ivars().state.borrow_mut().waiting_since = None;
            self.setNeedsDisplay(true);
        } else {
            // Keep the last frame until the rows arrive, rather than draw
            // empty rows now and the real ones a display refresh later.
            let mut state = self.ivars().state.borrow_mut();
            if state.waiting_since.is_none() {
                state.waiting_since = Some(Instant::now());
            }
            drop(state);
            crate::app::wait_for_rows(self.ivars().doc, ROWS_WAIT);
        }
        crate::app::grid_scrolled(self.ivars().doc);
    }

    fn scroll_by_event(&self, event: &NSEvent) {
        let row_height = self.header_height();
        let (dx, dy) = if event.hasPreciseScrollingDeltas() {
            (event.scrollingDeltaX(), event.scrollingDeltaY())
        } else {
            // A wheel notch is three lines.
            (
                event.scrollingDeltaX() * row_height * 3.0,
                event.scrollingDeltaY() * row_height * 3.0,
            )
        };
        if dy.abs() > 0.0 {
            self.scroll_rows(-dy / row_height);
        }
        if dx.abs() > 0.0 {
            self.scroll_columns(-dx);
        }
    }

    fn follow_scroller(&self, scroller: &NSScroller) {
        let (_, body_height) = self.body_size();
        let page = {
            let state = self.ivars().state.borrow();
            state.geometry.page_rows(body_height).floor().max(1.0)
        };
        let part = scroller.hitPart();
        if part == NSScrollerPart::DecrementPage {
            self.scroll_rows(-page);
        } else if part == NSScrollerPart::IncrementPage {
            self.scroll_rows(page);
        } else {
            {
                let mut state = self.ivars().state.borrow_mut();
                let max_top = state.geometry.max_top(body_height);
                state.top = state
                    .geometry
                    .clamp_top(scroller.doubleValue() * max_top, body_height);
            }
            self.scrolled();
        }
    }

    /// The navigation keys. Returns whether the key was handled.
    fn handle_key(&self, event: &NSEvent) -> bool {
        // Virtual key codes from <HIToolbox/Events.h>.
        const UP: u16 = 0x7E;
        const DOWN: u16 = 0x7D;
        const LEFT: u16 = 0x7B;
        const RIGHT: u16 = 0x7C;
        const PAGE_UP: u16 = 0x74;
        const PAGE_DOWN: u16 = 0x79;
        const HOME: u16 = 0x73;
        const END: u16 = 0x77;
        let command = event
            .modifierFlags()
            .contains(NSEventModifierFlags::Command);
        let option = event.modifierFlags().contains(NSEventModifierFlags::Option);
        let (_, body_height) = self.body_size();
        let page = self
            .ivars()
            .state
            .borrow()
            .geometry
            .page_rows(body_height)
            .floor()
            .max(1.0);
        match event.keyCode() {
            UP if command => self.scroll_to_row(0),
            DOWN if command => self.scroll_to_row(u64::MAX),
            UP => self.scroll_rows(-1.0),
            DOWN => self.scroll_rows(1.0),
            PAGE_UP => self.scroll_rows(-page),
            PAGE_DOWN => self.scroll_rows(page),
            HOME => self.scroll_to_row(0),
            END => self.scroll_to_row(u64::MAX),
            // ⌥← and ⌥→ are the sheet keys; they reach the rows when the
            // menu bar's Previous and Next sheet are off.
            LEFT if option => crate::app::sheet_key(false),
            RIGHT if option => crate::app::sheet_key(true),
            LEFT => self.scroll_columns(-crate::geometry::DATA_COLUMN_WIDTH),
            RIGHT => self.scroll_columns(crate::geometry::DATA_COLUMN_WIDTH),
            _ => return false,
        }
        true
    }

    fn draw(&self) {
        let started = Instant::now();
        let record = self.draw_cells(started);
        crate::app::grid_drew(self.ivars().doc, record);
    }

    #[allow(clippy::too_many_lines, reason = "one pass over the visible cells")]
    fn draw_cells(&self, started: Instant) -> FrameRecord {
        let mut record = FrameRecord {
            draw_us: 0,
            first_row: None,
            last_row: None,
            all_rows_cached: false,
        };
        let Some(graphics) = NSGraphicsContext::currentContext() else {
            return record;
        };
        let context = graphics.CGContext();
        let ctx = Some(&*context);
        let bounds = self.bounds();
        let (body_width, body_height) = self.body_size();
        let state = self.ivars().state.borrow();
        let row_height = state.geometry.row_height();

        // Background, then the header band.
        let palette = state.palette;
        fill(ctx, palette.surface);
        CGContext::fill_rect(ctx, rect(0.0, 0.0, bounds.size.width, bounds.size.height));
        fill(ctx, palette.surface_muted);
        CGContext::fill_rect(ctx, rect(0.0, 0.0, body_width, row_height));

        // Text is drawn the right way up in a flipped view.
        CGContext::set_text_matrix(
            ctx,
            CGAffineTransform {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: -1.0,
                tx: 0.0,
                ty: 0.0,
            },
        );

        let columns = state.geometry.visible_data_columns(state.left, body_width);
        let Some(font) = &state.font else {
            return record;
        };
        let baseline_in_row = (row_height - font.ascent() - font.descent()) / 2.0 + font.ascent();
        let padding = ROW_PADDING_Y / 2.0;
        let column_x = |column: usize| -> Option<(f64, f64)> {
            let (x, width) = state.geometry.column_bounds(column)?;
            Some(if column == 0 {
                (x, width)
            } else {
                (x - state.left, width)
            })
        };

        // Header titles.
        fill(ctx, palette.text_secondary);
        if state.geometry.rows() > 0 {
            for column in std::iter::once(0).chain(columns.clone()) {
                let Some((x, width)) = column_x(column) else {
                    continue;
                };
                draw_clipped(
                    &context,
                    font,
                    &state.view.header(column),
                    x,
                    0.0,
                    width,
                    row_height,
                    baseline_in_row,
                );
            }
        }

        // Body rows.
        let visible = state.geometry.visible_rows(state.top, body_height);
        if let Some(rows) = visible {
            record.first_row = Some(rows.first);
            record.last_row = Some(rows.last);
            let mut all_cached = true;
            CGContext::save_g_state(ctx);
            CGContext::clip_to_rect(ctx, rect(0.0, row_height, body_width, body_height));
            for row in rows.first..=rows.last {
                let index = u64_to_f64(row - rows.first);
                let y = row_height + index * row_height - rows.offset;
                if state.active_row == Some(row) {
                    fill(ctx, palette.find_current);
                    CGContext::fill_rect(ctx, rect(0.0, y, body_width, row_height));
                }
                if !state.cache.contains_row(row) {
                    all_cached = false;
                    continue;
                }
                for column in std::iter::once(0).chain(columns.clone()) {
                    let Some((x, width)) = column_x(column) else {
                        continue;
                    };
                    let Some(text) = state.view.cell_text(&state.cache, row, column) else {
                        continue;
                    };
                    fill(
                        ctx,
                        if column == 0 {
                            palette.text_secondary
                        } else {
                            palette.text_primary
                        },
                    );
                    draw_clipped(
                        &context,
                        font,
                        text,
                        x,
                        y,
                        width,
                        row_height,
                        baseline_in_row,
                    );
                }
                // A rule under each row.
                fill(ctx, palette.border);
                CGContext::fill_rect(ctx, rect(0.0, y + row_height - 1.0, body_width, 1.0));
            }
            CGContext::restore_g_state(ctx);
            record.all_rows_cached = all_cached;
        }

        // The rule under the header and the row-number column's edge.
        fill(ctx, palette.border);
        CGContext::fill_rect(ctx, rect(0.0, row_height - 1.0, body_width, 1.0));
        if let Some((x, width)) = column_x(0) {
            CGContext::fill_rect(ctx, rect(x + width - 1.0, 0.0, 1.0, bounds.size.height));
        }
        let _ = padding;
        record.draw_us = elapsed_us(started);
        record
    }
}

#[allow(clippy::too_many_arguments, reason = "a cell's text, box and baseline")]
fn draw_clipped(
    context: &CGContext,
    font: &CellFont,
    text: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    baseline_in_row: f64,
) {
    let ctx = Some(context);
    CGContext::save_g_state(ctx);
    CGContext::clip_to_rect(ctx, rect(x, y, (width - 1.0).max(0.0), height));
    font.draw(
        context,
        text,
        CGPoint {
            x: x + CELL_PADDING_X,
            y: y + baseline_in_row,
        },
    );
    CGContext::restore_g_state(ctx);
}

/// A sample counts as ink when its channels together are this far from the
/// surface colour: text is, in every theme; the rules between rows are not.
const INK_DISTANCE: usize = 192;

fn fill(ctx: Option<&CGContext>, colour: Rgb) {
    let unit = |channel: u8| f64::from(channel) / 255.0;
    CGContext::set_rgb_fill_color(
        ctx,
        unit(colour.red),
        unit(colour.green),
        unit(colour.blue),
        1.0,
    );
}

/// The file paths a drag carries, if any.
fn dropped_paths(sender: &AnyObject) -> Vec<std::path::PathBuf> {
    // SAFETY: `sender` is the NSDraggingInfo AppKit passes to a drag
    // destination; `draggingPasteboard` returns its pasteboard.
    #[allow(unsafe_code)]
    let pasteboard: Option<Retained<objc2_app_kit::NSPasteboard>> =
        unsafe { msg_send![sender, draggingPasteboard] };
    let Some(pasteboard) = pasteboard else {
        return Vec::new();
    };
    let classes = NSArray::from_slice(&[<objc2_foundation::NSURL as objc2::ClassType>::class()]);
    // SAFETY: the classes array holds NSURL, which the pasteboard can read.
    #[allow(unsafe_code)]
    let objects = unsafe { pasteboard.readObjectsForClasses_options(&classes, None) };
    objects
        .map(|objects| {
            objects
                .iter()
                .filter_map(|object| object.downcast::<objc2_foundation::NSURL>().ok())
                .filter_map(|url| url.to_file_path())
                .collect()
        })
        .unwrap_or_default()
}

const fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width, height },
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "row offsets on screen are small"
)]
const fn u64_to_f64(value: u64) -> f64 {
    value as f64
}

pub fn elapsed_us(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX)
}
