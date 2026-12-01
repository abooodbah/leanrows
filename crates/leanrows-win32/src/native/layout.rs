//! Pure, DPI-aware geometry for the native `LeanRows` shell.

const BASE_DPI: u32 = 96;
const TOP_BAR_HEIGHT_DIP: i32 = 56;
const PROGRESS_HEIGHT_DIP: i32 = 2;
const TAB_STRIP_HEIGHT_DIP: i32 = 36;
const TAB_MIN_WIDTH_DIP: i32 = 96;
const TAB_MAX_WIDTH_DIP: i32 = 240;
const STATUS_HEIGHT_DIP: i32 = 32;
const SPACE_1_DIP: i32 = 4;
const SPACE_2_DIP: i32 = 8;
const SPACE_3_DIP: i32 = 12;
const SPACE_4_DIP: i32 = 16;
const SPACE_5_DIP: i32 = 20;
const SPACE_6_DIP: i32 = 24;
const SPACE_8_DIP: i32 = 32;
const WORDMARK_SIZE_DIP: i32 = 32;
const CONTROL_HEIGHT_DIP: i32 = 40;
const PRIMARY_TARGET_HEIGHT_DIP: i32 = 44;
const COMPACT_BUTTON_WIDTH_DIP: i32 = 40;
const OPEN_BUTTON_WIDTH_DIP: i32 = 104;
const WIDE_RELOAD_WIDTH_DIP: i32 = 88;
const WIDE_GOTO_WIDTH_DIP: i32 = 96;
/// The dot, its gap and "System", with 16 DIP either side as in `LeanMark`.
const THEME_BUTTON_WIDTH_DIP: i32 = 100;
const NARROW_SEARCH_MIN_WIDTH_DIP: i32 = 132;
const SEARCH_MIN_WIDTH_DIP: i32 = 220;
const SEARCH_MAX_WIDTH_DIP: i32 = 360;
const FILE_IDENTITY_MIN_WIDTH_DIP: i32 = 160;
const FILE_IDENTITY_MAX_WIDTH_DIP: i32 = 440;
const MIN_CLIENT_WIDTH_DIP: i32 = 640;
/// `LeanMark`'s `--settings-width`.
const SETTINGS_PANEL_WIDTH_DIP: i32 = 300;
/// Rows kept beside the panel in a window too narrow for both.
const SETTINGS_MIN_GRID_WIDTH_DIP: i32 = 200;
const MIN_CLIENT_HEIGHT_DIP: i32 = 480;
const NARROW_MAX_WIDTH_DIP: i32 = 760;
const COMPACT_IDENTITY_MAX_WIDTH_DIP: i32 = 560;
const WIDE_MIN_WIDTH_DIP: i32 = 1_180;

/// A Win32-ready rectangle represented as an origin and extent.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct UiRect {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}

impl UiRect {
    const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub(super) const fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    #[must_use]
    pub(super) const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }
}

/// Responsive top-bar variants. Hidden commands remain available in overflow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CommandLayoutMode {
    Narrow,
    Default,
    Wide,
}

/// Shared visual metrics scaled for the window's current monitor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UiMetrics {
    pub(super) dpi: u32,
    pub(super) top_bar_height: i32,
    pub(super) progress_height: i32,
    pub(super) tab_strip_height: i32,
    pub(super) tab_min_width: i32,
    pub(super) tab_max_width: i32,
    pub(super) status_height: i32,
    pub(super) space_1: i32,
    pub(super) space_2: i32,
    pub(super) space_3: i32,
    pub(super) space_4: i32,
    pub(super) space_5: i32,
    pub(super) space_6: i32,
    pub(super) space_8: i32,
    pub(super) wordmark_size: i32,
    pub(super) control_height: i32,
    pub(super) primary_target_height: i32,
    pub(super) compact_button_width: i32,
    pub(super) open_button_width: i32,
    pub(super) wide_reload_width: i32,
    pub(super) wide_goto_width: i32,
    pub(super) theme_button_width: i32,
    pub(super) narrow_search_min_width: i32,
    pub(super) search_min_width: i32,
    pub(super) search_max_width: i32,
    pub(super) file_identity_min_width: i32,
    pub(super) file_identity_max_width: i32,
    pub(super) minimum_client_width: i32,
    pub(super) settings_panel_width: i32,
    pub(super) settings_min_grid_width: i32,
    pub(super) minimum_client_height: i32,
    pub(super) narrow_max_width: i32,
    pub(super) compact_identity_max_width: i32,
    pub(super) wide_min_width: i32,
}

impl UiMetrics {
    /// Zero DPI safely falls back to the Win32 96-DPI baseline.
    #[must_use]
    pub(super) fn for_dpi(dpi: u32) -> Self {
        let dpi = if dpi == 0 { BASE_DPI } else { dpi };
        Self {
            dpi,
            top_bar_height: scale_dip(TOP_BAR_HEIGHT_DIP, dpi),
            progress_height: scale_dip(PROGRESS_HEIGHT_DIP, dpi),
            tab_strip_height: scale_dip(TAB_STRIP_HEIGHT_DIP, dpi),
            tab_min_width: scale_dip(TAB_MIN_WIDTH_DIP, dpi),
            tab_max_width: scale_dip(TAB_MAX_WIDTH_DIP, dpi),
            status_height: scale_dip(STATUS_HEIGHT_DIP, dpi),
            space_1: scale_dip(SPACE_1_DIP, dpi),
            space_2: scale_dip(SPACE_2_DIP, dpi),
            space_3: scale_dip(SPACE_3_DIP, dpi),
            space_4: scale_dip(SPACE_4_DIP, dpi),
            space_5: scale_dip(SPACE_5_DIP, dpi),
            space_6: scale_dip(SPACE_6_DIP, dpi),
            space_8: scale_dip(SPACE_8_DIP, dpi),
            wordmark_size: scale_dip(WORDMARK_SIZE_DIP, dpi),
            control_height: scale_dip(CONTROL_HEIGHT_DIP, dpi),
            primary_target_height: scale_dip(PRIMARY_TARGET_HEIGHT_DIP, dpi),
            compact_button_width: scale_dip(COMPACT_BUTTON_WIDTH_DIP, dpi),
            open_button_width: scale_dip(OPEN_BUTTON_WIDTH_DIP, dpi),
            wide_reload_width: scale_dip(WIDE_RELOAD_WIDTH_DIP, dpi),
            wide_goto_width: scale_dip(WIDE_GOTO_WIDTH_DIP, dpi),
            theme_button_width: scale_dip(THEME_BUTTON_WIDTH_DIP, dpi),
            narrow_search_min_width: scale_dip(NARROW_SEARCH_MIN_WIDTH_DIP, dpi),
            search_min_width: scale_dip(SEARCH_MIN_WIDTH_DIP, dpi),
            search_max_width: scale_dip(SEARCH_MAX_WIDTH_DIP, dpi),
            file_identity_min_width: scale_dip(FILE_IDENTITY_MIN_WIDTH_DIP, dpi),
            file_identity_max_width: scale_dip(FILE_IDENTITY_MAX_WIDTH_DIP, dpi),
            minimum_client_width: scale_dip(MIN_CLIENT_WIDTH_DIP, dpi),
            settings_panel_width: scale_dip(SETTINGS_PANEL_WIDTH_DIP, dpi),
            settings_min_grid_width: scale_dip(SETTINGS_MIN_GRID_WIDTH_DIP, dpi),
            minimum_client_height: scale_dip(MIN_CLIENT_HEIGHT_DIP, dpi),
            narrow_max_width: scale_dip(NARROW_MAX_WIDTH_DIP, dpi),
            compact_identity_max_width: scale_dip(COMPACT_IDENTITY_MAX_WIDTH_DIP, dpi),
            wide_min_width: scale_dip(WIDE_MIN_WIDTH_DIP, dpi),
        }
    }
}

/// Top-bar child rectangles. `None` places that command in overflow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CommandLayout {
    pub(super) mode: CommandLayoutMode,
    pub(super) wordmark: Option<UiRect>,
    pub(super) file_identity: Option<UiRect>,
    pub(super) search_field: UiRect,
    pub(super) previous_match_button: Option<UiRect>,
    pub(super) next_match_button: Option<UiRect>,
    pub(super) reload_button: Option<UiRect>,
    pub(super) goto_button: Option<UiRect>,
    pub(super) theme_button: Option<UiRect>,
    /// The settings button, always shown, just left of Open.
    pub(super) settings_button: UiRect,
    pub(super) open_button: UiRect,
    pub(super) overflow_button: UiRect,
}

impl CommandLayout {
    fn calculate(bar: UiRect, metrics: UiMetrics) -> Self {
        if bar.width <= metrics.narrow_max_width {
            Self::narrow(bar, metrics)
        } else if bar.width < metrics.wide_min_width {
            Self::default_layout(bar, metrics)
        } else {
            Self::wide(bar, metrics)
        }
    }

    fn narrow(bar: UiRect, metrics: UiMetrics) -> Self {
        let inset = metrics.space_3.min(bar.width / 2);
        let left = bar.x.saturating_add(inset);
        let mut right = bar.right().saturating_sub(inset);
        let overflow_button = take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let open_button = take_right(
            &mut right,
            left,
            metrics.open_button_width,
            bar,
            metrics.primary_target_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let settings_button = take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        );
        retreat(&mut right, left, metrics.space_2);

        let show_identity = bar.width > metrics.compact_identity_max_width;
        let identity_width = if show_identity {
            metrics.file_identity_min_width.min(
                right
                    .saturating_sub(left)
                    .saturating_sub(metrics.space_4)
                    .saturating_sub(metrics.narrow_search_min_width)
                    .max(0),
            )
        } else {
            0
        };
        let file_identity = (identity_width > 0).then(|| {
            UiRect::new(
                left,
                centered_y(bar, metrics.control_height),
                identity_width,
                metrics.control_height.min(bar.height),
            )
        });
        let search_left = file_identity.map_or(left, |identity| {
            identity.right().saturating_add(metrics.space_4).min(right)
        });
        let search_field = UiRect::new(
            search_left,
            centered_y(bar, metrics.control_height),
            right.saturating_sub(search_left),
            metrics.control_height.min(bar.height),
        );
        Self {
            mode: CommandLayoutMode::Narrow,
            wordmark: None,
            file_identity,
            search_field,
            previous_match_button: None,
            next_match_button: None,
            reload_button: None,
            goto_button: None,
            theme_button: None,
            settings_button,
            open_button,
            overflow_button,
        }
    }

    fn default_layout(bar: UiRect, metrics: UiMetrics) -> Self {
        let inset = metrics.space_5.min(bar.width / 2);
        let left = bar.x.saturating_add(inset);
        let mut right = bar.right().saturating_sub(inset);
        let overflow_button = take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let open_button = take_right(
            &mut right,
            left,
            metrics.open_button_width,
            bar,
            metrics.primary_target_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let settings_button = take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let theme_button = Some(take_right(
            &mut right,
            left,
            metrics.theme_button_width,
            bar,
            metrics.control_height,
        ));
        retreat(&mut right, left, metrics.space_2);
        let (wordmark, file_identity, search_field) =
            place_identity_and_search(left, right, bar, metrics);
        Self {
            mode: CommandLayoutMode::Default,
            wordmark: Some(wordmark),
            file_identity: Some(file_identity),
            search_field,
            previous_match_button: None,
            next_match_button: None,
            reload_button: None,
            goto_button: None,
            theme_button,
            settings_button,
            open_button,
            overflow_button,
        }
    }

    fn wide(bar: UiRect, metrics: UiMetrics) -> Self {
        let inset = metrics.space_5.min(bar.width / 2);
        let left = bar.x.saturating_add(inset);
        let mut right = bar.right().saturating_sub(inset);
        let overflow_button = take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let open_button = take_right(
            &mut right,
            left,
            metrics.open_button_width,
            bar,
            metrics.primary_target_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let settings_button = take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        );
        retreat(&mut right, left, metrics.space_2);
        let theme_button = Some(take_right(
            &mut right,
            left,
            metrics.theme_button_width,
            bar,
            metrics.control_height,
        ));
        retreat(&mut right, left, metrics.space_2);
        let goto_button = Some(take_right(
            &mut right,
            left,
            metrics.wide_goto_width,
            bar,
            metrics.control_height,
        ));
        retreat(&mut right, left, metrics.space_2);
        let reload_button = Some(take_right(
            &mut right,
            left,
            metrics.wide_reload_width,
            bar,
            metrics.control_height,
        ));
        retreat(&mut right, left, metrics.space_2);
        let next_match_button = Some(take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        ));
        retreat(&mut right, left, metrics.space_1);
        let previous_match_button = Some(take_right(
            &mut right,
            left,
            metrics.compact_button_width,
            bar,
            metrics.control_height,
        ));
        retreat(&mut right, left, metrics.space_2);
        let (wordmark, file_identity, search_field) =
            place_identity_and_search(left, right, bar, metrics);
        Self {
            mode: CommandLayoutMode::Wide,
            wordmark: Some(wordmark),
            file_identity: Some(file_identity),
            search_field,
            previous_match_button,
            next_match_button,
            reload_button,
            goto_button,
            theme_button,
            settings_button,
            open_button,
            overflow_button,
        }
    }
}

/// Complete client geometry for the single-topbar shell and dense grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UiLayout {
    pub(super) metrics: UiMetrics,
    pub(super) client: UiRect,
    pub(super) top_bar: UiRect,
    /// Present only while more than one file is open.
    pub(super) tab_strip: Option<UiRect>,
    pub(super) progress_track: UiRect,
    pub(super) main_content: UiRect,
    pub(super) grid: UiRect,
    pub(super) empty_state: UiRect,
    pub(super) status_strip: UiRect,
    pub(super) commands: CommandLayout,
    /// Present only while the settings panel is open.
    pub(super) settings_panel: Option<UiRect>,
    /// The update notice, present only while it is shown.
    pub(super) notice: Option<UiRect>,
}

impl UiLayout {
    /// Returns non-negative, non-overlapping shell rectangles for any extent.
    /// The tab strip, when shown, sits between the top bar and the grid, and
    /// the progress rule moves down to its bottom edge.
    #[must_use]
    pub(super) fn calculate(
        client_width: i32,
        client_height: i32,
        dpi: u32,
        show_tabs: bool,
    ) -> Self {
        let metrics = UiMetrics::for_dpi(dpi);
        let width = client_width.max(0);
        let height = client_height.max(0);
        let client = UiRect::new(0, 0, width, height);
        let top_height = metrics.top_bar_height.min(height);
        let top_bar = UiRect::new(0, 0, width, top_height);
        let after_top = height.saturating_sub(top_height);
        let status_height = metrics.status_height.min(after_top);
        let status_strip = UiRect::new(
            0,
            height.saturating_sub(status_height),
            width,
            status_height,
        );
        let tab_strip = show_tabs.then(|| {
            UiRect::new(
                0,
                top_bar.bottom(),
                width,
                metrics
                    .tab_strip_height
                    .min(after_top.saturating_sub(status_height)),
            )
        });
        let chrome_bottom = tab_strip.map_or(top_bar.bottom(), UiRect::bottom);
        let main_content = UiRect::new(
            0,
            chrome_bottom,
            width,
            status_strip.y.saturating_sub(chrome_bottom),
        );
        let progress_height = metrics.progress_height.min(height);
        let progress_track = UiRect::new(
            0,
            chrome_bottom.saturating_sub(progress_height / 2),
            width,
            progress_height,
        );
        Self {
            metrics,
            client,
            top_bar,
            tab_strip,
            progress_track,
            main_content,
            grid: main_content,
            empty_state: inset(main_content, metrics.space_8),
            status_strip,
            commands: CommandLayout::calculate(top_bar, metrics),
            settings_panel: None,
            notice: None,
        }
    }

    /// Gives the update notice a strip `height` pixels high under the
    /// chrome, when it is shown; the rows, the empty state and the settings
    /// panel move down.
    #[must_use]
    pub(super) fn with_notice(mut self, height: i32) -> Self {
        let content = self.main_content;
        let height = height.min(content.height).max(0);
        if height == 0 {
            return self;
        }
        self.notice = Some(UiRect::new(content.x, content.y, content.width, height));
        self.main_content = UiRect::new(
            content.x,
            content.y.saturating_add(height),
            content.width,
            content.height.saturating_sub(height),
        );
        self.grid = self.main_content;
        self.empty_state = inset(self.main_content, self.metrics.space_8);
        self
    }

    /// Gives the right edge below the chrome to the settings panel when it is
    /// open, as `LeanMark` does; the rows and the empty state move over.
    #[must_use]
    pub(super) fn with_settings_panel(mut self, open: bool) -> Self {
        if !open {
            return self;
        }
        let content = self.main_content;
        let width = self.metrics.settings_panel_width.min(
            content
                .width
                .saturating_sub(self.metrics.settings_min_grid_width)
                .max(0),
        );
        let panel = UiRect::new(
            content.right().saturating_sub(width),
            content.y,
            width,
            content.height,
        );
        self.grid = UiRect::new(
            content.x,
            content.y,
            panel.x.saturating_sub(content.x),
            content.height,
        );
        self.empty_state = inset(self.grid, self.metrics.space_8);
        self.settings_panel = Some(panel);
        self
    }
}

/// Width of each fixed-width tab when `count` tabs share a strip. Tabs shrink
/// to share the strip down to a readable minimum; past that the native tab
/// control scrolls.
#[must_use]
pub(super) fn tab_item_width(strip_width: i32, count: usize, metrics: UiMetrics) -> i32 {
    let count = i32::try_from(count.max(1)).unwrap_or(i32::MAX);
    let usable = strip_width
        .saturating_sub(metrics.space_3.saturating_mul(2))
        .max(0);
    (usable / count).clamp(metrics.tab_min_width, metrics.tab_max_width)
}

/// The tab control inside the strip, inset by `LeanMark`'s 12 DIP of strip
/// padding at either end.
#[must_use]
pub(super) fn tab_control_rect(strip: UiRect, metrics: UiMetrics) -> UiRect {
    let pad = metrics.space_3.min(strip.width / 2).max(0);
    UiRect::new(
        strip.x.saturating_add(pad),
        strip.y,
        strip.width.saturating_sub(pad.saturating_mul(2)).max(0),
        strip.height,
    )
}

/// `LeanMark`'s search field: a bordered frame the size of the field, with the
/// text line inside it after a 1 px border and 12 DIP of padding on the left
/// and 4 on the right, centred vertically. Returns the frame and the edit.
#[must_use]
pub(super) fn search_field_layout(
    field: UiRect,
    text_height: i32,
    metrics: UiMetrics,
) -> (UiRect, UiRect) {
    let border = 1;
    let left = border + metrics.space_3;
    let right = border + metrics.space_1;
    let height = text_height.min(field.height).max(0);
    let edit = UiRect::new(
        field.x.saturating_add(left),
        field
            .y
            .saturating_add(field.height.saturating_sub(height).max(0) / 2),
        field.width.saturating_sub(left + right).max(0),
        height,
    );
    (field, edit)
}

fn place_identity_and_search(
    left: i32,
    search_right: i32,
    bar: UiRect,
    metrics: UiMetrics,
) -> (UiRect, UiRect, UiRect) {
    let wordmark = UiRect::new(
        left,
        centered_y(bar, metrics.wordmark_size),
        metrics
            .wordmark_size
            .min(search_right.saturating_sub(left).max(0)),
        metrics.wordmark_size.min(bar.height),
    );
    let file_left = wordmark
        .right()
        .saturating_add(metrics.space_3)
        .min(search_right);
    let maximum_search_preserving_identity = search_right
        .saturating_sub(file_left)
        .saturating_sub(metrics.file_identity_min_width)
        .saturating_sub(metrics.space_4)
        .max(0);
    let available_search = search_right
        .saturating_sub(file_left)
        .saturating_sub(metrics.space_4)
        .max(0);
    let search_width = if maximum_search_preserving_identity >= metrics.search_min_width {
        maximum_search_preserving_identity.min(metrics.search_max_width)
    } else {
        available_search.min(metrics.search_min_width)
    };
    let search_field = UiRect::new(
        search_right.saturating_sub(search_width),
        centered_y(bar, metrics.control_height),
        search_width,
        metrics.control_height.min(bar.height),
    );
    let file_right = search_field
        .x
        .saturating_sub(metrics.space_4)
        .max(file_left);
    let file_identity = UiRect::new(
        file_left,
        centered_y(bar, metrics.control_height),
        file_right
            .saturating_sub(file_left)
            .min(metrics.file_identity_max_width),
        metrics.control_height.min(bar.height),
    );
    (wordmark, file_identity, search_field)
}

fn take_right(right: &mut i32, left: i32, desired_width: i32, bar: UiRect, height: i32) -> UiRect {
    let width = desired_width.min(right.saturating_sub(left).max(0));
    *right = right.saturating_sub(width);
    UiRect::new(
        *right,
        centered_y(bar, height),
        width,
        height.min(bar.height),
    )
}

fn retreat(right: &mut i32, left: i32, distance: i32) {
    *right = right.saturating_sub(distance).max(left);
}

fn centered_y(container: UiRect, desired_height: i32) -> i32 {
    let height = desired_height.min(container.height);
    container
        .y
        .saturating_add(container.height.saturating_sub(height) / 2)
}

fn inset(rect: UiRect, distance: i32) -> UiRect {
    let horizontal = distance.min(rect.width / 2);
    let vertical = distance.min(rect.height / 2);
    UiRect::new(
        rect.x.saturating_add(horizontal),
        rect.y.saturating_add(vertical),
        rect.width.saturating_sub(horizontal.saturating_mul(2)),
        rect.height.saturating_sub(vertical.saturating_mul(2)),
    )
}

fn scale_dip(value: i32, dpi: u32) -> i32 {
    let product = i64::from(value).saturating_mul(i64::from(dpi));
    let rounded = product.saturating_add(i64::from(BASE_DPI / 2)) / i64::from(BASE_DPI);
    i32::try_from(rounded).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{
        CommandLayout, CommandLayoutMode, UiLayout, UiMetrics, UiRect, scale_dip,
        search_field_layout, tab_control_rect, tab_item_width,
    };

    const DPIS: [u32; 3] = [96, 144, 192];
    const SIZES: [(i32, i32, CommandLayoutMode); 3] = [
        (640, 480, CommandLayoutMode::Narrow),
        (960, 640, CommandLayoutMode::Default),
        (1_440, 900, CommandLayoutMode::Wide),
    ];

    #[test]
    fn leanmark_rhythm_scales_at_96_144_and_192_dpi() {
        let expected = [
            (96, 56, 2, 32, 32, 40, 44, 12, 20),
            (144, 84, 3, 48, 48, 60, 66, 18, 30),
            (192, 112, 4, 64, 64, 80, 88, 24, 40),
        ];
        for (dpi, top, progress, status, wordmark, control, primary, narrow_pad, pad) in expected {
            let metrics = UiMetrics::for_dpi(dpi);
            assert_eq!(metrics.dpi, dpi);
            assert_eq!(metrics.top_bar_height, top);
            assert_eq!(metrics.progress_height, progress);
            assert_eq!(metrics.status_height, status);
            assert_eq!(metrics.wordmark_size, wordmark);
            assert_eq!(metrics.control_height, control);
            assert_eq!(metrics.primary_target_height, primary);
            assert_eq!(metrics.space_3, narrow_pad);
            assert_eq!(metrics.space_5, pad);
            assert_eq!(metrics.minimum_client_width, scale_dip(640, dpi));
            assert_eq!(metrics.minimum_client_height, scale_dip(480, dpi));
        }
    }

    #[test]
    fn the_update_notice_sits_under_the_chrome_and_moves_the_rows_down() {
        for dpi in DPIS {
            for tabs in [false, true] {
                let width = scale_dip(960, dpi);
                let height = scale_dip(640, dpi);
                let plain = UiLayout::calculate(width, height, dpi, tabs);
                assert_eq!(plain.with_notice(0), plain, "no notice, no change");
                let strip = scale_dip(44, dpi);
                let shown = plain.with_notice(strip);
                let notice = shown.notice.unwrap_or_default();
                assert_eq!(
                    notice,
                    UiRect::new(0, plain.main_content.y, width, strip),
                    "directly under the chrome, the window's width"
                );
                assert_eq!(shown.main_content.y, notice.bottom());
                assert_eq!(shown.main_content.bottom(), plain.main_content.bottom());
                assert_eq!(shown.grid, shown.main_content);
                assert_eq!(shown.status_strip, plain.status_strip);
                assert_eq!(shown.top_bar, plain.top_bar);
                let panel = shown
                    .with_settings_panel(true)
                    .settings_panel
                    .unwrap_or_default();
                assert_eq!(
                    panel.y,
                    notice.bottom(),
                    "the settings panel starts below it"
                );
                assert_eq!(panel.bottom(), shown.main_content.bottom());
            }
        }
        let tiny = UiLayout::calculate(640, 120, 96, false).with_notice(500);
        assert!(tiny.main_content.height >= 0 && tiny.notice.is_some_and(|n| n.height >= 0));
    }

    #[test]
    fn zero_dpi_uses_the_win32_baseline() {
        assert_eq!(UiMetrics::for_dpi(0), UiMetrics::for_dpi(96));
    }

    #[test]
    fn shell_regions_scale_without_a_separate_document_strip() {
        for dpi in DPIS {
            let width = scale_dip(960, dpi);
            let height = scale_dip(640, dpi);
            let layout = UiLayout::calculate(width, height, dpi, false);
            assert_eq!(layout.top_bar, UiRect::new(0, 0, width, scale_dip(56, dpi)));
            assert_eq!(
                layout.progress_track,
                UiRect::new(0, scale_dip(55, dpi), width, scale_dip(2, dpi))
            );
            assert_eq!(
                layout.main_content,
                UiRect::new(0, scale_dip(56, dpi), width, scale_dip(552, dpi))
            );
            assert_eq!(layout.grid, layout.main_content);
            assert_eq!(
                layout.status_strip,
                UiRect::new(0, scale_dip(608, dpi), width, scale_dip(32, dpi))
            );
            assert_eq!(layout.status_strip.bottom(), layout.client.bottom());
            assert_eq!(layout.tab_strip, None);
        }
    }

    #[test]
    fn tab_strip_sits_between_the_top_bar_and_the_grid() {
        for dpi in DPIS {
            let width = scale_dip(960, dpi);
            let height = scale_dip(640, dpi);
            let layout = UiLayout::calculate(width, height, dpi, true);
            assert_eq!(
                layout.tab_strip,
                Some(UiRect::new(
                    0,
                    scale_dip(56, dpi),
                    width,
                    scale_dip(36, dpi)
                ))
            );
            assert_eq!(
                layout.main_content,
                UiRect::new(0, scale_dip(92, dpi), width, scale_dip(516, dpi))
            );
            assert_eq!(layout.grid, layout.main_content);
            assert_eq!(
                layout.progress_track,
                UiRect::new(
                    0,
                    scale_dip(92, dpi) - scale_dip(2, dpi) / 2,
                    width,
                    scale_dip(2, dpi)
                )
            );
            assert_eq!(
                layout.status_strip,
                UiRect::new(0, scale_dip(608, dpi), width, scale_dip(32, dpi))
            );
            assert_eq!(
                layout.commands,
                UiLayout::calculate(width, height, dpi, false).commands
            );
        }
    }

    #[test]
    fn tabs_share_the_strip_between_a_readable_minimum_and_a_maximum() {
        // LeanMark: tabs from 96 to 240 wide, 12 DIP of strip padding.
        let metrics = UiMetrics::for_dpi(96);
        assert_eq!(tab_item_width(960, 1, metrics), 240);
        assert_eq!(tab_item_width(960, 4, metrics), 234);
        assert_eq!(tab_item_width(960, 8, metrics), 117);
        assert_eq!(tab_item_width(960, 32, metrics), 96);
        assert_eq!(tab_item_width(0, 0, metrics), 96);
        assert_eq!(tab_item_width(-5, 3, metrics), 96);
        let scaled = UiMetrics::for_dpi(192);
        assert_eq!(tab_item_width(scale_dip(960, 192), 8, scaled), 234);
    }

    #[test]
    fn tab_control_sits_inside_the_strip_padding() {
        for dpi in DPIS {
            let strip = UiRect::new(
                0,
                scale_dip(56, dpi),
                scale_dip(960, dpi),
                scale_dip(36, dpi),
            );
            let control = tab_control_rect(strip, UiMetrics::for_dpi(dpi));
            assert_eq!(control.x, scale_dip(12, dpi));
            assert_eq!(control.right(), strip.right() - scale_dip(12, dpi));
            assert_eq!((control.y, control.height), (strip.y, strip.height));
        }
        let tiny = tab_control_rect(UiRect::new(0, 0, 10, 36), UiMetrics::for_dpi(96));
        assert!(tiny.width >= 0 && tiny.right() <= 10);
    }

    #[test]
    fn search_text_sits_inside_leanmarks_field() {
        let metrics = UiMetrics::for_dpi(96);
        let field = UiRect::new(300, 8, 272, 40);
        let (frame, edit) = search_field_layout(field, 16, metrics);
        assert_eq!(frame, field);
        // 1 px border and 12 DIP of padding on the left, 4 on the right,
        // and the text line centred.
        assert_eq!(edit, UiRect::new(313, 20, 254, 16));
        let (_, squeezed) = search_field_layout(UiRect::new(0, 0, 10, 10), 16, metrics);
        assert!(squeezed.width >= 0 && squeezed.height <= 10);
    }

    #[test]
    fn responsive_modes_and_rectangles_hold_for_every_dpi_and_size() {
        for dpi in DPIS {
            for (width, height, expected_mode) in SIZES {
                let layout =
                    UiLayout::calculate(scale_dip(width, dpi), scale_dip(height, dpi), dpi, false);
                assert_eq!(layout.commands.mode, expected_mode);
                assert_commands_fit(layout.top_bar, layout.commands);
            }
        }
    }

    #[test]
    fn narrow_matches_leanmark_compaction() {
        let commands = UiLayout::calculate(640, 480, 96, false).commands;
        assert_eq!(commands.mode, CommandLayoutMode::Narrow);
        assert!(commands.wordmark.is_none());
        assert_eq!(commands.file_identity.map(|rect| rect.width), Some(160));
        assert_eq!(commands.search_field.height, 40);
        assert!(commands.theme_button.is_none());
        assert!(commands.reload_button.is_none());
        assert!(commands.goto_button.is_none());
        assert_eq!(commands.open_button.height, 44);
        assert_eq!(commands.overflow_button.width, 40);

        let compact = UiLayout::calculate(560, 480, 96, false).commands;
        assert!(compact.file_identity.is_none());
        assert_eq!(compact.search_field.x, 12);
    }

    #[test]
    fn default_matches_the_core_leanmark_toolbar() {
        let commands = UiLayout::calculate(960, 640, 96, false).commands;
        assert_eq!(commands.mode, CommandLayoutMode::Default);
        assert_eq!(commands.wordmark.map(|rect| rect.width), Some(32));
        assert!(commands.file_identity.is_some());
        assert_eq!(commands.search_field.width, 360);
        // Room for the dot, the gap and the longest label, "System".
        assert_eq!(commands.theme_button.map(|rect| rect.width), Some(100));
        assert_eq!(commands.open_button.width, 104);
        assert!(commands.previous_match_button.is_none());
        assert!(commands.next_match_button.is_none());
    }

    #[test]
    fn wide_exposes_dense_grid_actions_without_changing_the_core_rhythm() {
        let commands = UiLayout::calculate(1_440, 900, 96, false).commands;
        assert_eq!(commands.mode, CommandLayoutMode::Wide);
        assert_eq!(commands.search_field.width, 360);
        assert_eq!(commands.reload_button.map(|rect| rect.width), Some(88));
        assert_eq!(commands.goto_button.map(|rect| rect.width), Some(96));
        assert!(commands.previous_match_button.is_some());
        assert!(commands.next_match_button.is_some());
        assert!(commands.theme_button.is_some());
    }

    #[test]
    fn settings_button_sits_left_of_open_in_every_layout() {
        for dpi in DPIS {
            for (width, height, _) in SIZES {
                let commands =
                    UiLayout::calculate(scale_dip(width, dpi), scale_dip(height, dpi), dpi, false)
                        .commands;
                assert_eq!(commands.settings_button.width, scale_dip(40, dpi));
                assert_eq!(commands.settings_button.height, scale_dip(40, dpi));
                assert_eq!(
                    commands.settings_button.right() + scale_dip(8, dpi),
                    commands.open_button.x
                );
            }
        }
        // LeanMark hides the theme button in a narrow window but keeps the
        // settings button, which can change the theme.
        let narrow = UiLayout::calculate(640, 480, 96, false).commands;
        assert!(narrow.theme_button.is_none());
        let default = UiLayout::calculate(960, 640, 96, false).commands;
        let theme = default.theme_button.map(|rect| rect.right() + 8);
        assert_eq!(theme, Some(default.settings_button.x));
    }

    #[test]
    fn settings_panel_takes_the_right_edge_below_the_chrome() {
        for dpi in DPIS {
            for show_tabs in [false, true] {
                let width = scale_dip(960, dpi);
                let closed = UiLayout::calculate(width, scale_dip(640, dpi), dpi, show_tabs);
                assert_eq!(closed.settings_panel, None);
                let open = closed.with_settings_panel(true);
                let panel = open.settings_panel.unwrap_or_default();
                assert_eq!(panel.width, scale_dip(300, dpi));
                assert_eq!(panel.right(), width);
                assert_eq!(panel.y, closed.main_content.y);
                assert_eq!(panel.bottom(), closed.status_strip.y);
                assert_eq!(open.grid.right(), panel.x);
                assert_eq!(open.grid.x, 0);
                assert!(open.empty_state.right() <= panel.x);
                assert_eq!(open.commands, closed.commands);
                assert_eq!(closed.with_settings_panel(false), closed);
            }
        }
        // A window too narrow for both keeps at least 200 DIP of rows.
        let small = UiLayout::calculate(400, 480, 96, false).with_settings_panel(true);
        assert_eq!(small.grid.width, 200);
    }

    #[test]
    fn scaled_breakpoints_select_the_same_modes() {
        for dpi in DPIS {
            let metrics = UiMetrics::for_dpi(dpi);
            assert_eq!(
                UiLayout::calculate(metrics.narrow_max_width, scale_dip(640, dpi), dpi, false)
                    .commands
                    .mode,
                CommandLayoutMode::Narrow
            );
            assert_eq!(
                UiLayout::calculate(
                    metrics.narrow_max_width + 1,
                    scale_dip(640, dpi),
                    dpi,
                    false
                )
                .commands
                .mode,
                CommandLayoutMode::Default
            );
            assert_eq!(
                UiLayout::calculate(metrics.wide_min_width, scale_dip(640, dpi), dpi, false)
                    .commands
                    .mode,
                CommandLayoutMode::Wide
            );
        }
    }

    #[test]
    fn constrained_extents_saturate_instead_of_overlapping() {
        for (width, height, show_tabs) in [
            (0, 0, false),
            (-20, -10, false),
            (1, 1, false),
            (120, 60, false),
            (320, 100, false),
            (0, 0, true),
            (1, 1, true),
            (120, 60, true),
            (320, 100, true),
        ] {
            let layout = UiLayout::calculate(width, height, 192, show_tabs);
            for rect in [
                Some(layout.client),
                Some(layout.top_bar),
                layout.tab_strip,
                Some(layout.main_content),
                Some(layout.grid),
                Some(layout.empty_state),
                Some(layout.status_strip),
            ]
            .into_iter()
            .flatten()
            {
                assert!(rect.x >= 0 && rect.y >= 0);
                assert!(rect.width >= 0 && rect.height >= 0);
                assert!(rect.right() <= layout.client.right());
                assert!(rect.bottom() <= layout.client.bottom());
            }
            assert_commands_fit(layout.top_bar, layout.commands);
        }
    }

    fn assert_commands_fit(bar: UiRect, commands: CommandLayout) {
        let mut rects: Vec<UiRect> = [
            commands.wordmark,
            commands.file_identity,
            Some(commands.search_field),
            commands.previous_match_button,
            commands.next_match_button,
            commands.reload_button,
            commands.goto_button,
            commands.theme_button,
            Some(commands.settings_button),
            Some(commands.open_button),
            Some(commands.overflow_button),
        ]
        .into_iter()
        .flatten()
        .collect();
        for rect in &rects {
            assert!(rect.x >= bar.x && rect.y >= bar.y);
            assert!(rect.right() <= bar.right() && rect.bottom() <= bar.bottom());
        }
        rects.sort_unstable_by_key(|rect| rect.x);
        for pair in rects.windows(2) {
            assert!(pair[0].right() <= pair[1].x, "overlap: {pair:?}");
        }
    }
}
