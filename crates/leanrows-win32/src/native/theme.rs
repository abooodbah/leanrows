//! Fixed native theme resources for the `LeanRows` shell.
//!
//! The module owns one small DPI-specific GDI resource set. It never creates
//! resources per row, and high contrast always replaces branded colors with
//! live Windows system colors. Client surfaces remain deliberately opaque so
//! `LeanRows` matches `LeanMark`'s quiet, warm visual language without Mica or
//! Acrylic changing the intended palette.

use std::mem::{size_of, size_of_val};

use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, CreateFontIndirectW, CreateSolidBrush, DeleteObject, FW_NORMAL, FW_SEMIBOLD,
    GetSysColor, HBRUSH, HFONT, HGDIOBJ, LOGFONTW, SYS_COLOR_INDEX,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegCreateKeyW, RegGetValueW, RegSetValueExW,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    NONCLIENTMETRICSW, SPI_GETHIGHCONTRAST, SPI_GETNONCLIENTMETRICS,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{Result as WindowsResult, w};

use crate::ShellError;
use crate::localization::fill;

const BASE_DPI: u32 = 96;
const REGISTRY_THEME_BUFFER_UNITS: usize = 16;

/// The theme choice, shared with the GTK window. Saved here as `Theme`
/// under `HKCU\\Software\\LeanRows`.
pub(super) use leanrows_shell::themes::ThemeMode;

/// What the Windows window adds to a theme choice: where it is saved, and
/// its dot in this window's colour type.
pub(super) trait ThemeModeExt: Sized {
    /// Missing, malformed, or inaccessible state fails safely to System.
    fn load() -> Self;
    /// Returns false on a non-fatal registry failure; it never panics.
    fn save(self) -> bool;
    /// The colour of this theme's dot on the theme button.
    fn swatch(self) -> Swatch;
    /// The saved name as a `REG_SZ` payload: UTF-16LE with its NUL.
    fn registry_data(self) -> Vec<u8>;
}

impl ThemeModeExt for ThemeMode {
    fn load() -> Self {
        load_theme_mode().unwrap_or_default()
    }

    fn save(self) -> bool {
        save_theme_mode(self)
    }

    fn swatch(self) -> Swatch {
        match self.swatch_colors() {
            leanrows_shell::themes::Swatch::Solid(color) => Swatch::Solid(UiColor::from_rgb(color)),
            leanrows_shell::themes::Swatch::Split { left, right } => Swatch::Split {
                left: UiColor::from_rgb(left),
                right: UiColor::from_rgb(right),
            },
        }
    }

    fn registry_data(self) -> Vec<u8> {
        self.name()
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }
}

/// The theme button's dot, `LeanMark`'s `.theme-swatch`: one fixed colour per
/// theme, so the five dots differ on any toolbar. The page colours of the
/// three dark themes are too close to tell apart at this size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Swatch {
    Solid(UiColor),
    /// System: the left half Light's dot, the right half Dark's.
    Split {
        left: UiColor,
        right: UiColor,
    },
}

/// The ring around every dot, the same grey in every theme.
pub(super) const SWATCH_RING: UiColor = UiColor::from_rgb(leanrows_shell::themes::SWATCH_RING);

pub(super) use leanrows_shell::themes::THEME_SHORTCUT;

/// "Dusk", or "System (Dark)", so the name never depends on colour alone.
/// Under Windows high contrast every theme shows system colours, so the name
/// says so.
#[must_use]
pub(super) fn theme_display_name(preference: ThemeMode, effective: EffectiveTheme) -> String {
    let strings = crate::localization::strings();
    if effective == EffectiveTheme::HighContrast {
        return fill(
            strings.theme_high_contrast,
            &[("theme", &preference.label())],
        );
    }
    if preference == ThemeMode::System {
        let shown = if effective.is_dark() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        return fill(strings.theme_system_resolved, &[("theme", &shown.label())]);
    }
    preference.label().to_owned()
}

/// The theme button's tooltip, as in `LeanMark`.
#[must_use]
pub(super) fn theme_tooltip(preference: ThemeMode, effective: EffectiveTheme) -> String {
    fill(
        crate::localization::strings().theme_tooltip,
        &[
            ("theme", &theme_display_name(preference, effective)),
            ("keys", &THEME_SHORTCUT),
        ],
    )
}

/// The theme button's accessible name, as `LeanMark`'s `aria-label`.
#[must_use]
pub(super) fn theme_accessible_name(preference: ThemeMode, effective: EffectiveTheme) -> String {
    fill(
        crate::localization::strings().theme_accessible,
        &[("theme", &theme_display_name(preference, effective))],
    )
}

/// `LeanMark`'s `.wordmark` square: its fill and its letters' colour. Under
/// high contrast it is the surface with primary text and a border.
#[must_use]
pub(super) fn wordmark_colors(effective: EffectiveTheme, palette: Palette) -> (UiColor, UiColor) {
    match effective {
        EffectiveTheme::Light => (
            UiColor::rgb(0x1a, 0x19, 0x17),
            UiColor::rgb(0xff, 0xff, 0xff),
        ),
        EffectiveTheme::Dark => (
            UiColor::rgb(0xfa, 0xf9, 0xf7),
            UiColor::rgb(0x0e, 0x0d, 0x0b),
        ),
        EffectiveTheme::Dim | EffectiveTheme::Dusk => (palette.text_primary, palette.canvas),
        EffectiveTheme::HighContrast => (palette.surface, palette.text_primary),
    }
}

/// Palette selected after system preference and high contrast are applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EffectiveTheme {
    Light,
    Dark,
    Dim,
    Dusk,
    HighContrast,
}

impl EffectiveTheme {
    /// Dark, Dim and Dusk use a dark title bar and dark native controls.
    #[must_use]
    pub(super) const fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::Dim | Self::Dusk)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UiColor {
    red: u8,
    green: u8,
    blue: u8,
}

impl UiColor {
    const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    const fn from_rgb(color: leanrows_shell::themes::Rgb) -> Self {
        Self::rgb(color.red, color.green, color.blue)
    }

    #[must_use]
    pub(super) fn colorref(self) -> COLORREF {
        COLORREF(u32::from(self.red) | (u32::from(self.green) << 8) | (u32::from(self.blue) << 16))
    }

    fn from_colorref(value: u32) -> Self {
        Self::rgb(
            u8::try_from(value & 0xff).unwrap_or_default(),
            u8::try_from((value >> 8) & 0xff).unwrap_or_default(),
            u8::try_from((value >> 16) & 0xff).unwrap_or_default(),
        )
    }
}

/// `LeanMark`-aligned semantic colors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Palette {
    pub(super) canvas: UiColor,
    pub(super) surface: UiColor,
    pub(super) surface_muted: UiColor,
    pub(super) border: UiColor,
    pub(super) text_primary: UiColor,
    pub(super) text_secondary: UiColor,
    pub(super) text_disabled: UiColor,
    pub(super) accent: UiColor,
    pub(super) accent_text: UiColor,
    pub(super) focus: UiColor,
    pub(super) selection: UiColor,
    pub(super) selection_text: UiColor,
    pub(super) find: UiColor,
    pub(super) find_current: UiColor,
    pub(super) warning_surface: UiColor,
    pub(super) danger_surface: UiColor,
}

impl Palette {
    /// A branded theme's colours, shared with the GTK window.
    const fn from_colors(colors: &leanrows_shell::themes::ThemeColors) -> Self {
        Self {
            canvas: UiColor::from_rgb(colors.canvas),
            surface: UiColor::from_rgb(colors.surface),
            surface_muted: UiColor::from_rgb(colors.surface_muted),
            border: UiColor::from_rgb(colors.border),
            text_primary: UiColor::from_rgb(colors.text_primary),
            text_secondary: UiColor::from_rgb(colors.text_secondary),
            text_disabled: UiColor::from_rgb(colors.text_disabled),
            accent: UiColor::from_rgb(colors.accent),
            accent_text: UiColor::from_rgb(colors.accent_text),
            focus: UiColor::from_rgb(colors.focus),
            selection: UiColor::from_rgb(colors.selection),
            selection_text: UiColor::from_rgb(colors.selection_text),
            find: UiColor::from_rgb(colors.find),
            find_current: UiColor::from_rgb(colors.find_current),
            warning_surface: UiColor::from_rgb(colors.warning_surface),
            danger_surface: UiColor::from_rgb(colors.danger_surface),
        }
    }

    #[must_use]
    pub(super) fn for_theme(theme: EffectiveTheme) -> Self {
        match theme {
            EffectiveTheme::Light => light_palette(),
            EffectiveTheme::Dark => dark_palette(),
            EffectiveTheme::Dim => dim_palette(),
            EffectiveTheme::Dusk => dusk_palette(),
            EffectiveTheme::HighContrast => high_contrast_palette(),
        }
    }
}

/// Layout tokens scaled from 96-DPI logical pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UiMetrics {
    pub(super) dpi: u32,
    pub(super) space_1: i32,
    pub(super) space_2: i32,
    pub(super) space_3: i32,
    pub(super) space_4: i32,
    pub(super) space_6: i32,
    pub(super) topbar_height: i32,
    pub(super) wordmark_size: i32,
    pub(super) control_target: i32,
    pub(super) document_strip_height: i32,
    pub(super) table_header_height: i32,
    pub(super) table_row_height: i32,
    pub(super) status_height: i32,
    pub(super) progress_height: i32,
    pub(super) icon_small: i32,
    pub(super) icon_command: i32,
    pub(super) swatch_size: i32,
    pub(super) border_width: i32,
    pub(super) focus_width: i32,
    pub(super) radius_small: i32,
    pub(super) radius_medium: i32,
}

impl UiMetrics {
    #[must_use]
    pub(super) fn for_dpi(dpi: u32) -> Self {
        let dpi = normalized_dpi(dpi);
        Self {
            dpi,
            space_1: scaled(4, dpi),
            space_2: scaled(8, dpi),
            space_3: scaled(12, dpi),
            space_4: scaled(16, dpi),
            space_6: scaled(24, dpi),
            topbar_height: scaled(56, dpi),
            wordmark_size: scaled(32, dpi),
            control_target: scaled(40, dpi),
            document_strip_height: scaled(32, dpi),
            table_header_height: scaled(32, dpi),
            table_row_height: scaled(28, dpi),
            status_height: scaled(28, dpi),
            progress_height: scaled(2, dpi),
            icon_small: scaled(16, dpi),
            icon_command: scaled(20, dpi),
            swatch_size: scaled(10, dpi).max(4),
            border_width: scaled(1, dpi).max(1),
            focus_width: scaled(2, dpi).max(1),
            radius_small: scaled(4, dpi),
            radius_medium: scaled(6, dpi),
        }
    }
}

/// Fixed GDI resources for one top-level window at one DPI.
#[derive(Debug)]
pub(super) struct ThemeResources {
    pub(super) preference: ThemeMode,
    pub(super) effective: EffectiveTheme,
    pub(super) metrics: UiMetrics,
    pub(super) palette: Palette,
    /// The grid's zoom in percent, one of `crate::zoom::ZOOM_LEVELS`.
    pub(super) zoom: u32,
    pub(super) fonts: ThemeFonts,
    pub(super) brushes: ThemeBrushes,
}

impl ThemeResources {
    /// `zoom` is the grid's zoom in percent; only the grid fonts follow it.
    pub(super) fn new(preference: ThemeMode, dpi: u32, zoom: u32) -> Result<Self, ShellError> {
        let effective = effective_theme(preference);
        let metrics = UiMetrics::for_dpi(dpi);
        let palette = Palette::for_theme(effective);
        let zoom = crate::zoom::normalize_zoom(zoom);
        Ok(Self {
            preference,
            effective,
            metrics,
            palette,
            zoom,
            fonts: ThemeFonts::new(metrics.dpi, zoom)?,
            brushes: ThemeBrushes::new(palette, effective)?,
        })
    }

    /// Unsupported attributes are ignored so older Windows versions retain
    /// ordinary native chrome.
    #[must_use]
    pub(super) fn apply_window_chrome(&self, window: HWND) -> DwmChromeResult {
        apply_window_chrome(window, self.effective)
    }
}

#[derive(Debug)]
pub(super) struct ThemeFonts {
    body: OwnedFont,
    semibold: OwnedFont,
    caption: OwnedFont,
    heading: OwnedFont,
    grid: OwnedFont,
    grid_header: OwnedFont,
    title: OwnedFont,
    legend: OwnedFont,
}

impl ThemeFonts {
    fn new(dpi: u32, zoom: u32) -> Result<Self, ShellError> {
        let body_definition = message_logfont(dpi);
        let mut semibold_definition = body_definition;
        semibold_definition.lfWeight = i32::try_from(FW_SEMIBOLD.0).unwrap_or(600);
        let mut caption_definition = body_definition;
        caption_definition.lfHeight = caption_height(body_definition.lfHeight);
        let mut heading_definition = semibold_definition;
        heading_definition.lfHeight = -scaled(28, normalized_dpi(dpi));
        // The rows and their column titles zoom; the rest of the window keeps
        // its size, as in LeanMark only the document zooms.
        // The settings panel's heading and its small group labels.
        let mut title_definition = semibold_definition;
        title_definition.lfHeight = -scaled(16, normalized_dpi(dpi));
        let mut legend_definition = semibold_definition;
        legend_definition.lfHeight = caption_height(body_definition.lfHeight);
        let grid = GridFonts::from_body(body_definition, zoom)?;
        Ok(Self {
            body: OwnedFont::new(&body_definition)?,
            semibold: OwnedFont::new(&semibold_definition)?,
            caption: OwnedFont::new(&caption_definition)?,
            heading: OwnedFont::new(&heading_definition)?,
            grid: grid.grid,
            grid_header: grid.grid_header,
            title: OwnedFont::new(&title_definition)?,
            legend: OwnedFont::new(&legend_definition)?,
        })
    }

    /// Puts zoomed grid fonts in place and returns the previous ones, which
    /// must outlive every control still using them.
    pub(super) fn replace_grid(&mut self, next: GridFonts) -> GridFonts {
        GridFonts {
            grid: std::mem::replace(&mut self.grid, next.grid),
            grid_header: std::mem::replace(&mut self.grid_header, next.grid_header),
        }
    }

    /// The settings panel's heading.
    #[must_use]
    pub(super) const fn title(&self) -> HFONT {
        self.title.0
    }

    /// The settings panel's group labels.
    #[must_use]
    pub(super) const fn legend(&self) -> HFONT {
        self.legend.0
    }

    /// The rows' font at the current zoom.
    #[must_use]
    pub(super) const fn grid(&self) -> HFONT {
        self.grid.0
    }

    /// The column titles' font at the current zoom.
    #[must_use]
    pub(super) const fn grid_header(&self) -> HFONT {
        self.grid_header.0
    }

    #[must_use]
    pub(super) const fn body(&self) -> HFONT {
        self.body.0
    }

    #[must_use]
    pub(super) const fn semibold(&self) -> HFONT {
        self.semibold.0
    }

    #[must_use]
    pub(super) const fn caption(&self) -> HFONT {
        self.caption.0
    }

    #[must_use]
    pub(super) const fn heading(&self) -> HFONT {
        self.heading.0
    }
}

/// The two fonts a zoom step changes: the rows and their column titles.
/// Every other font keeps its size, so a zoom step creates only these.
#[derive(Debug)]
pub(super) struct GridFonts {
    grid: OwnedFont,
    grid_header: OwnedFont,
}

impl GridFonts {
    /// The grid fonts at `zoom` percent for a window at `dpi`, the same
    /// fonts a theme built at that zoom has.
    pub(super) fn new(dpi: u32, zoom: u32) -> Result<Self, ShellError> {
        Self::from_body(message_logfont(dpi), crate::zoom::normalize_zoom(zoom))
    }

    fn from_body(body: LOGFONTW, zoom: u32) -> Result<Self, ShellError> {
        let (grid, grid_header) = grid_definitions(body, zoom);
        Ok(Self {
            grid: OwnedFont::new(&grid)?,
            grid_header: OwnedFont::new(&grid_header)?,
        })
    }
}

/// The rows' font and the column titles' semibold font at `zoom` percent of
/// the body font.
fn grid_definitions(body: LOGFONTW, zoom: u32) -> (LOGFONTW, LOGFONTW) {
    let mut grid = body;
    grid.lfHeight = crate::zoom::scale_by_zoom(body.lfHeight, zoom);
    let mut grid_header = body;
    grid_header.lfWeight = i32::try_from(FW_SEMIBOLD.0).unwrap_or(600);
    grid_header.lfHeight = crate::zoom::scale_by_zoom(body.lfHeight, zoom);
    (grid, grid_header)
}

#[derive(Debug)]
pub(super) struct ThemeBrushes {
    canvas: OwnedBrush,
    surface: OwnedBrush,
    surface_muted: OwnedBrush,
    border: OwnedBrush,
    accent: OwnedBrush,
    swatch_ring: OwnedBrush,
    swatch_ring_color: UiColor,
}

impl ThemeBrushes {
    fn new(palette: Palette, effective: EffectiveTheme) -> Result<Self, ShellError> {
        // LeanMark's forced-colours rule draws the ring in ButtonText.
        let ring = if effective == EffectiveTheme::HighContrast {
            system_color(COLOR_BTNTEXT)
        } else {
            SWATCH_RING
        };
        Ok(Self {
            canvas: OwnedBrush::new(palette.canvas)?,
            surface: OwnedBrush::new(palette.surface)?,
            surface_muted: OwnedBrush::new(palette.surface_muted)?,
            border: OwnedBrush::new(palette.border)?,
            accent: OwnedBrush::new(palette.accent)?,
            swatch_ring: OwnedBrush::new(ring)?,
            swatch_ring_color: ring,
        })
    }

    #[must_use]
    pub(super) const fn swatch_ring(&self) -> HBRUSH {
        self.swatch_ring.0
    }

    /// The ring's colour, for the shell smoke's pixel checks.
    #[must_use]
    pub(super) const fn swatch_ring_color(&self) -> UiColor {
        self.swatch_ring_color
    }

    #[must_use]
    pub(super) const fn canvas(&self) -> HBRUSH {
        self.canvas.0
    }

    #[must_use]
    pub(super) const fn surface(&self) -> HBRUSH {
        self.surface.0
    }

    #[must_use]
    pub(super) const fn surface_muted(&self) -> HBRUSH {
        self.surface_muted.0
    }

    #[must_use]
    pub(super) const fn border(&self) -> HBRUSH {
        self.border.0
    }

    #[must_use]
    pub(super) const fn accent(&self) -> HBRUSH {
        self.accent.0
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct DwmChromeResult {
    pub(super) dark_titlebar: bool,
    pub(super) rounded_corners: bool,
    pub(super) backdrop_disabled: bool,
}

fn effective_theme(preference: ThemeMode) -> EffectiveTheme {
    select_effective_theme(
        preference,
        query_high_contrast().ok(),
        query_system_uses_dark_apps(),
    )
}

fn select_effective_theme(
    preference: ThemeMode,
    high_contrast: Option<bool>,
    system_dark: Option<bool>,
) -> EffectiveTheme {
    // If the accessibility setting cannot be read, fail closed to the system
    // color palette rather than risk obscuring a contrast theme.
    if high_contrast != Some(false) {
        return EffectiveTheme::HighContrast;
    }
    match preference {
        ThemeMode::Dark => EffectiveTheme::Dark,
        ThemeMode::Dim => EffectiveTheme::Dim,
        ThemeMode::Dusk => EffectiveTheme::Dusk,
        ThemeMode::System if system_dark == Some(true) => EffectiveTheme::Dark,
        // A missing or malformed Windows preference safely falls back to the
        // fully supported light palette.
        ThemeMode::Light | ThemeMode::System => EffectiveTheme::Light,
    }
}

fn query_system_uses_dark_apps() -> Option<bool> {
    let mut apps_use_light_theme = 1_u32;
    let mut byte_count = u32::try_from(size_of_val(&apps_use_light_theme)).ok()?;
    // SAFETY: the registry path and value name are static; the DWORD and byte
    // count are valid writable storage for this synchronous bounded read.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut apps_use_light_theme).cast()),
            Some(&raw mut byte_count),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    parse_apps_use_light_theme(apps_use_light_theme, byte_count)
}

fn parse_apps_use_light_theme(value: u32, byte_count: u32) -> Option<bool> {
    if byte_count != u32::try_from(size_of::<u32>()).ok()? {
        return None;
    }
    match value {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

fn query_high_contrast() -> WindowsResult<bool> {
    let structure_size = u32::try_from(size_of::<HIGHCONTRASTW>()).unwrap_or(u32::MAX);
    let mut contrast = HIGHCONTRASTW {
        cbSize: structure_size,
        ..Default::default()
    };
    // SAFETY: contrast is writable and advertises its exact bounded size.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            structure_size,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )?;
    }
    Ok(contrast.dwFlags.contains(HCF_HIGHCONTRASTON))
}

fn light_palette() -> Palette {
    Palette::from_colors(&leanrows_shell::themes::LIGHT)
}

fn dark_palette() -> Palette {
    Palette::from_colors(&leanrows_shell::themes::DARK)
}

fn dim_palette() -> Palette {
    Palette::from_colors(&leanrows_shell::themes::DIM)
}

fn dusk_palette() -> Palette {
    Palette::from_colors(&leanrows_shell::themes::DUSK)
}

fn high_contrast_palette() -> Palette {
    let window = system_color(COLOR_WINDOW);
    let text = system_color(COLOR_WINDOWTEXT);
    let highlight = system_color(COLOR_HIGHLIGHT);
    Palette {
        canvas: window,
        surface: window,
        surface_muted: window,
        border: text,
        text_primary: text,
        text_secondary: text,
        text_disabled: system_color(COLOR_GRAYTEXT),
        accent: highlight,
        accent_text: system_color(COLOR_HIGHLIGHTTEXT),
        focus: text,
        selection: highlight,
        selection_text: system_color(COLOR_HIGHLIGHTTEXT),
        find: highlight,
        find_current: highlight,
        warning_surface: window,
        danger_surface: window,
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> UiColor {
    // SAFETY: index is one of the documented system-color constants above.
    UiColor::from_colorref(unsafe { GetSysColor(index) })
}

const fn normalized_dpi(dpi: u32) -> u32 {
    if dpi == 0 { BASE_DPI } else { dpi }
}

fn scaled(value: u32, dpi: u32) -> i32 {
    let scaled = u64::from(value)
        .saturating_mul(u64::from(dpi))
        .saturating_add(48)
        / 96;
    i32::try_from(scaled).unwrap_or(i32::MAX)
}

fn message_logfont(dpi: u32) -> LOGFONTW {
    let structure_size = u32::try_from(size_of::<NONCLIENTMETRICSW>()).unwrap_or(u32::MAX);
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: structure_size,
        ..Default::default()
    };
    // SAFETY: metrics is writable, correctly sized, and retained for the call.
    let queried = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            structure_size,
            Some((&raw mut metrics).cast()),
            0,
            normalized_dpi(dpi),
        )
    };
    if queried.is_ok() && metrics.lfMessageFont.lfFaceName[0] != 0 {
        metrics.lfMessageFont
    } else {
        fallback_logfont(dpi)
    }
}

fn fallback_logfont(dpi: u32) -> LOGFONTW {
    const SEGOE_UI_VARIABLE_TEXT: [u16; 23] = [
        83, 101, 103, 111, 101, 32, 85, 73, 32, 86, 97, 114, 105, 97, 98, 108, 101, 32, 84, 101,
        120, 116, 0,
    ];
    let mut definition = LOGFONTW {
        lfHeight: -scaled(12, normalized_dpi(dpi)),
        lfWeight: i32::try_from(FW_NORMAL.0).unwrap_or(400),
        ..Default::default()
    };
    definition.lfFaceName[..SEGOE_UI_VARIABLE_TEXT.len()].copy_from_slice(&SEGOE_UI_VARIABLE_TEXT);
    definition
}

fn caption_height(body_height: i32) -> i32 {
    let magnitude = body_height
        .unsigned_abs()
        .saturating_mul(11)
        .saturating_add(6)
        / 12;
    let magnitude = i32::try_from(magnitude).unwrap_or(i32::MAX).max(1);
    if body_height < 0 {
        -magnitude
    } else {
        magnitude
    }
}

fn load_theme_mode() -> Option<ThemeMode> {
    let mut buffer = [0_u16; REGISTRY_THEME_BUFFER_UNITS];
    let mut byte_count = u32::try_from(size_of_val(&buffer)).ok()?;
    // SAFETY: path/name are static; buffer and byte count are valid writable
    // storage for this synchronous bounded read.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\LeanRows"),
            w!("Theme"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&raw mut byte_count),
        )
    };
    if status != ERROR_SUCCESS || byte_count % 2 != 0 {
        return None;
    }
    let units = usize::try_from(byte_count / 2).ok()?.min(buffer.len());
    parse_theme_mode(&buffer[..units])
}

fn parse_theme_mode(value: &[u16]) -> Option<ThemeMode> {
    let end = value
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(value.len());
    String::from_utf16(&value[..end])
        .ok()
        .and_then(|name| ThemeMode::parse(&name))
}

/// The saved interface language choice, `Language` beside `Theme`. A
/// missing, unreadable or unknown value follows the system.
#[must_use]
pub(super) fn load_language_setting() -> crate::localization::LanguageSetting {
    let mut buffer = [0_u16; REGISTRY_THEME_BUFFER_UNITS];
    let Ok(mut byte_count) = u32::try_from(size_of_val(&buffer)) else {
        return crate::localization::LanguageSetting::System;
    };
    // SAFETY: path/name are static; buffer and byte count are valid writable
    // storage for this synchronous bounded read.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\LeanRows"),
            w!("Language"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&raw mut byte_count),
        )
    };
    if status != ERROR_SUCCESS || byte_count % 2 != 0 {
        return crate::localization::LanguageSetting::System;
    }
    let units = usize::try_from(byte_count / 2)
        .unwrap_or_default()
        .min(buffer.len());
    let end = buffer[..units]
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units);
    String::from_utf16(&buffer[..end])
        .map_or(crate::localization::LanguageSetting::System, |name| {
            crate::localization::LanguageSetting::parse(&name)
        })
}

/// Saves the interface language choice. Returns false on a non-fatal
/// registry failure.
pub(super) fn save_language_setting(setting: crate::localization::LanguageSetting) -> bool {
    let mut raw_key = HKEY::default();
    // SAFETY: The root and subkey are fixed; raw_key is valid writable output.
    if unsafe {
        RegCreateKeyW(
            HKEY_CURRENT_USER,
            w!("Software\\LeanRows"),
            &raw mut raw_key,
        )
    } != ERROR_SUCCESS
    {
        return false;
    }
    let key = OwnedRegistryKey(raw_key);
    let data: Vec<u8> = setting
        .name()
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: key is live and data is a complete NUL-terminated REG_SZ payload.
    (unsafe { RegSetValueExW(key.0, w!("Language"), None, REG_SZ, Some(&data)) }) == ERROR_SUCCESS
}

/// The Windows display language as a tag such as `ja-JP`, or empty.
#[must_use]
pub(super) fn system_language_tag() -> String {
    use windows::Win32::Globalization::{
        GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES,
    };
    let mut name = [0_u16; 85];
    // SAFETY: Queries the user's display language; the buffer is writable
    // and LOCALE_NAME_MAX_LENGTH units long.
    let length = unsafe {
        let language = u32::from(GetUserDefaultUILanguage());
        LCIDToLocaleName(language, Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES)
    };
    let length = usize::try_from(length).unwrap_or_default();
    String::from_utf16_lossy(&name[..length.saturating_sub(1).min(name.len())])
}

/// The saved grid zoom, snapped to a level; 100% when missing or unreadable.
#[must_use]
pub(super) fn load_zoom_percent() -> u32 {
    let mut percent = crate::zoom::DEFAULT_ZOOM;
    let Ok(mut byte_count) = u32::try_from(size_of_val(&percent)) else {
        return crate::zoom::DEFAULT_ZOOM;
    };
    // SAFETY: Path and name are static; the DWORD and its byte count are
    // valid writable storage for this synchronous bounded read.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\LeanRows"),
            w!("ZoomPercent"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut percent).cast()),
            Some(&raw mut byte_count),
        )
    };
    if status != ERROR_SUCCESS {
        return crate::zoom::DEFAULT_ZOOM;
    }
    crate::zoom::normalize_zoom(percent)
}

/// Saves the grid zoom as `LeanMark` does, a whole percentage. Returns false
/// on a non-fatal registry failure.
pub(super) fn save_zoom_percent(percent: u32) -> bool {
    let mut raw_key = HKEY::default();
    // SAFETY: The root and subkey are fixed; raw_key is valid writable output.
    if unsafe {
        RegCreateKeyW(
            HKEY_CURRENT_USER,
            w!("Software\\LeanRows"),
            &raw mut raw_key,
        )
    } != ERROR_SUCCESS
    {
        return false;
    }
    let key = OwnedRegistryKey(raw_key);
    let data = percent.to_le_bytes();
    // SAFETY: key is live and data is a complete REG_DWORD payload.
    (unsafe { RegSetValueExW(key.0, w!("ZoomPercent"), None, REG_DWORD, Some(&data)) })
        == ERROR_SUCCESS
}

fn save_theme_mode(mode: ThemeMode) -> bool {
    let mut raw_key = HKEY::default();
    // SAFETY: the root and subkey are fixed; raw_key is valid writable output.
    if unsafe {
        RegCreateKeyW(
            HKEY_CURRENT_USER,
            w!("Software\\LeanRows"),
            &raw mut raw_key,
        )
    } != ERROR_SUCCESS
    {
        return false;
    }
    let key = OwnedRegistryKey(raw_key);
    // UTF-16LE including NUL; every supported Windows target is little-endian.
    let data = mode.registry_data();
    // SAFETY: key is live and data is a complete bounded REG_SZ payload.
    (unsafe { RegSetValueExW(key.0, w!("Theme"), None, REG_SZ, Some(&data)) }) == ERROR_SUCCESS
}

fn apply_window_chrome(window: HWND, theme: EffectiveTheme) -> DwmChromeResult {
    let dark = i32::from(theme.is_dark());
    let corner = if theme == EffectiveTheme::HighContrast {
        DWMWCP_DEFAULT
    } else {
        DWMWCP_ROUND
    };
    DwmChromeResult {
        dark_titlebar: set_dwm_attribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark),
        rounded_corners: set_dwm_attribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corner),
        // Explicitly clear any previous system backdrop. The call is harmless
        // on Windows versions that do not support this documented attribute.
        backdrop_disabled: set_dwm_attribute(window, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE),
    }
}

fn set_dwm_attribute<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    let Ok(size) = u32::try_from(size_of::<T>()) else {
        return false;
    };
    // SAFETY: value matches the documented attribute payload and remains live
    // for the synchronous call. Unsupported attributes fail without mutation.
    unsafe { DwmSetWindowAttribute(window, attribute, std::ptr::from_ref(value).cast(), size) }
        .is_ok()
}

#[derive(Debug)]
struct OwnedFont(HFONT);

impl OwnedFont {
    fn new(definition: &LOGFONTW) -> Result<Self, ShellError> {
        // SAFETY: definition is initialized and retained for the call.
        let handle = unsafe { CreateFontIndirectW(std::ptr::from_ref(definition)) };
        (!handle.0.is_null())
            .then_some(Self(handle))
            .ok_or_else(|| ShellError::new("native theme font creation failed"))
    }
}

impl Drop for OwnedFont {
    fn drop(&mut self) {
        // SAFETY: this wrapper uniquely owns the font; integration must not
        // retain it in a device context beyond a paint operation.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

/// A solid brush deleted when dropped.
#[derive(Debug)]
pub(super) struct OwnedBrush(HBRUSH);

impl OwnedBrush {
    pub(super) fn new(color: UiColor) -> Result<Self, ShellError> {
        // SAFETY: COLORREF is a value-only GDI input.
        let handle = unsafe { CreateSolidBrush(color.colorref()) };
        (!handle.0.is_null())
            .then_some(Self(handle))
            .ok_or_else(|| ShellError::new("native theme brush creation failed"))
    }
}

impl OwnedBrush {
    #[must_use]
    pub(super) const fn handle(&self) -> HBRUSH {
        self.0
    }
}

impl Drop for OwnedBrush {
    fn drop(&mut self) {
        // SAFETY: this wrapper uniquely owns the brush and no DC retains it.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

struct OwnedRegistryKey(HKEY);

impl Drop for OwnedRegistryKey {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns one successful RegCreateKeyW result.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EffectiveTheme, Palette, SWATCH_RING, Swatch, ThemeMode, ThemeModeExt, UiColor, UiMetrics,
        fallback_logfont, grid_definitions, parse_apps_use_light_theme, parse_theme_mode,
        select_effective_theme, theme_accessible_name, theme_display_name, theme_tooltip,
        wordmark_colors,
    };

    #[test]
    fn grid_fonts_scale_the_body_font_and_keep_its_face() {
        let body = fallback_logfont(96);
        assert_eq!(body.lfHeight, -12);
        for (zoom, height) in [(50, -6), (100, -12), (125, -15), (300, -36)] {
            let (grid, header) = grid_definitions(body, zoom);
            assert_eq!(grid.lfHeight, height);
            assert_eq!(header.lfHeight, height);
            assert_eq!(grid.lfWeight, body.lfWeight);
            assert_eq!(header.lfWeight, 600);
            assert_eq!(grid.lfFaceName, body.lfFaceName);
            assert_eq!(header.lfFaceName, body.lfFaceName);
        }
    }

    #[test]
    fn theme_cycle_and_labels_are_stable() {
        // LeanMark's order: System, Light, Dark, Dim, Dusk, then System.
        assert_eq!(ThemeMode::System.next(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.next(), ThemeMode::Dark);
        assert_eq!(ThemeMode::Dark.next(), ThemeMode::Dim);
        assert_eq!(ThemeMode::Dim.next(), ThemeMode::Dusk);
        assert_eq!(ThemeMode::Dusk.next(), ThemeMode::System);
        assert_eq!(ThemeMode::System.label(), "System");
        assert_eq!(ThemeMode::Light.label(), "Light");
        assert_eq!(ThemeMode::Dark.label(), "Dark");
        assert_eq!(ThemeMode::Dim.label(), "Dim");
        assert_eq!(ThemeMode::Dusk.label(), "Dusk");
        assert_eq!(ThemeMode::Dark.registry_data(), b"d\0a\0r\0k\0\0\0");
        assert_eq!(ThemeMode::Dim.registry_data(), b"d\0i\0m\0\0\0");
        assert_eq!(ThemeMode::Dusk.registry_data(), b"d\0u\0s\0k\0\0\0");
        assert_eq!(ThemeMode::ALL.len(), 5);
    }

    #[test]
    fn saved_names_round_trip_for_every_theme() {
        for mode in ThemeMode::ALL {
            let units: Vec<u16> = mode
                .registry_data()
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            assert_eq!(parse_theme_mode(&units), Some(mode));
        }
        let dusk: Vec<u16> = "DUSK\0".encode_utf16().collect();
        assert_eq!(parse_theme_mode(&dusk), Some(ThemeMode::Dusk));
        let partial: Vec<u16> = "dimm\0".encode_utf16().collect();
        assert_eq!(parse_theme_mode(&partial), None);
    }

    #[test]
    fn dim_and_dusk_use_leanmarks_tokens() {
        // assets/reader.css in LeanMark 0.6.0: :root[data-theme="dim"] and
        // :root[data-theme="dusk"]. The accent stays --accent-500.
        let dim = Palette::for_theme(EffectiveTheme::Dim);
        assert_eq!(dim.canvas, UiColor::rgb(0x1e, 0x20, 0x23));
        assert_eq!(dim.surface, UiColor::rgb(0x25, 0x28, 0x2c));
        assert_eq!(dim.surface_muted, UiColor::rgb(0x2d, 0x30, 0x35));
        assert_eq!(dim.border, UiColor::rgb(0x39, 0x3d, 0x43));
        assert_eq!(dim.text_primary, UiColor::rgb(0xc8, 0xcc, 0xd2));
        assert_eq!(dim.text_secondary, UiColor::rgb(0x9e, 0xa4, 0xac));
        assert_eq!(dim.text_disabled, UiColor::rgb(0x6c, 0x72, 0x7a));
        assert_eq!(dim.focus, UiColor::rgb(0x6c, 0x9b, 0xe0));
        assert_eq!(dim.selection, UiColor::rgb(0x34, 0x48, 0x6a));
        assert_eq!(dim.find, UiColor::rgb(0x5c, 0x4d, 0x1f));
        assert_eq!(dim.find_current, UiColor::rgb(0x7a, 0x53, 0x17));
        assert_eq!(dim.accent, UiColor::rgb(0x1d, 0x4e, 0xd8));
        let dusk = Palette::for_theme(EffectiveTheme::Dusk);
        assert_eq!(dusk.canvas, UiColor::rgb(0x22, 0x1e, 0x19));
        assert_eq!(dusk.surface, UiColor::rgb(0x29, 0x24, 0x1e));
        assert_eq!(dusk.surface_muted, UiColor::rgb(0x32, 0x2c, 0x25));
        assert_eq!(dusk.border, UiColor::rgb(0x3f, 0x38, 0x30));
        assert_eq!(dusk.text_primary, UiColor::rgb(0xd4, 0xc8, 0xb4));
        assert_eq!(dusk.text_secondary, UiColor::rgb(0xa9, 0x9c, 0x87));
        assert_eq!(dusk.text_disabled, UiColor::rgb(0x77, 0x6c, 0x5c));
        assert_eq!(dusk.focus, UiColor::rgb(0xc9, 0x9a, 0x62));
        assert_eq!(dusk.selection, UiColor::rgb(0x4d, 0x3f, 0x2c));
        assert_eq!(dusk.find, UiColor::rgb(0x6a, 0x54, 0x20));
        assert_eq!(dusk.find_current, UiColor::rgb(0x82, 0x56, 0x1c));
        assert_eq!(dusk.accent, UiColor::rgb(0x1d, 0x4e, 0xd8));
        // LeanMark's ring is --accent-400 in Light and Dark.
        let dark = Palette::for_theme(EffectiveTheme::Dark);
        assert_eq!(dark.focus, UiColor::rgb(0x3b, 0x82, 0xf6));
    }

    #[test]
    fn theme_dots_use_leanmarks_swatch_colours() {
        // LeanMark's .theme-swatch: one fixed colour per theme and the same
        // #8c8c8c ring in every theme; System is half white, half black.
        assert_eq!(
            ThemeMode::System.swatch(),
            Swatch::Split {
                left: UiColor::rgb(0xff, 0xff, 0xff),
                right: UiColor::rgb(0x00, 0x00, 0x00),
            }
        );
        assert_eq!(
            ThemeMode::Light.swatch(),
            Swatch::Solid(UiColor::rgb(0xff, 0xff, 0xff))
        );
        assert_eq!(
            ThemeMode::Dark.swatch(),
            Swatch::Solid(UiColor::rgb(0x00, 0x00, 0x00))
        );
        assert_eq!(
            ThemeMode::Dim.swatch(),
            Swatch::Solid(UiColor::rgb(0x7f, 0x8a, 0x99))
        );
        assert_eq!(
            ThemeMode::Dusk.swatch(),
            Swatch::Solid(UiColor::rgb(0xc9, 0x8f, 0x4f))
        );
        assert_eq!(SWATCH_RING, UiColor::rgb(0x8c, 0x8c, 0x8c));
    }

    #[test]
    fn theme_names_never_depend_on_colour_alone() {
        use EffectiveTheme::{Dark, Dusk, HighContrast, Light};
        assert_eq!(theme_display_name(ThemeMode::System, Dark), "System (Dark)");
        assert_eq!(
            theme_display_name(ThemeMode::System, Light),
            "System (Light)"
        );
        assert_eq!(theme_display_name(ThemeMode::Dusk, Dusk), "Dusk");
        assert_eq!(
            theme_display_name(ThemeMode::System, HighContrast),
            "System (Windows high contrast)"
        );
        assert_eq!(
            theme_display_name(ThemeMode::Dim, HighContrast),
            "Dim (Windows high contrast)"
        );
        assert_eq!(
            theme_tooltip(ThemeMode::System, Dark),
            "Theme: System (Dark) (Ctrl+Shift+T)"
        );
        assert_eq!(
            theme_accessible_name(ThemeMode::Dusk, Dusk),
            "Theme: Dusk. Activate to change theme."
        );
    }

    #[test]
    fn wordmark_follows_leanmarks_colours() {
        // .wordmark: neutral-900 on white in Light, neutral-50 with
        // neutral-950 text in Dark, and text-primary with canvas text in
        // Dim and Dusk.
        let pair = |theme| {
            let palette = Palette::for_theme(theme);
            wordmark_colors(theme, palette)
        };
        assert_eq!(
            pair(EffectiveTheme::Light),
            (
                UiColor::rgb(0x1a, 0x19, 0x17),
                UiColor::rgb(0xff, 0xff, 0xff)
            )
        );
        assert_eq!(
            pair(EffectiveTheme::Dark),
            (
                UiColor::rgb(0xfa, 0xf9, 0xf7),
                UiColor::rgb(0x0e, 0x0d, 0x0b)
            )
        );
        assert_eq!(
            pair(EffectiveTheme::Dim),
            (
                UiColor::rgb(0xc8, 0xcc, 0xd2),
                UiColor::rgb(0x1e, 0x20, 0x23)
            )
        );
        assert_eq!(
            pair(EffectiveTheme::Dusk),
            (
                UiColor::rgb(0xd4, 0xc8, 0xb4),
                UiColor::rgb(0x22, 0x1e, 0x19)
            )
        );
    }

    #[test]
    fn dim_and_dusk_are_dark_and_apply_as_chosen() {
        for (mode, effective) in [
            (ThemeMode::Dim, EffectiveTheme::Dim),
            (ThemeMode::Dusk, EffectiveTheme::Dusk),
        ] {
            assert_eq!(
                select_effective_theme(mode, Some(false), Some(false)),
                effective
            );
            assert_eq!(
                select_effective_theme(mode, Some(false), Some(true)),
                effective
            );
            assert!(effective.is_dark());
        }
        assert!(EffectiveTheme::Dark.is_dark());
        assert!(!EffectiveTheme::Light.is_dark());
        assert!(!EffectiveTheme::HighContrast.is_dark());
    }

    #[test]
    fn registry_parser_is_bounded_case_insensitive_and_fail_closed() {
        let system: Vec<u16> = "SyStEm\0".encode_utf16().collect();
        let light: Vec<u16> = "LIGHT\0".encode_utf16().collect();
        let dark: Vec<u16> = "dark\0".encode_utf16().collect();
        let invalid: Vec<u16> = "unknown\0".encode_utf16().collect();
        assert_eq!(parse_theme_mode(&system), Some(ThemeMode::System));
        assert_eq!(parse_theme_mode(&light), Some(ThemeMode::Light));
        assert_eq!(parse_theme_mode(&dark), Some(ThemeMode::Dark));
        assert_eq!(parse_theme_mode(&invalid), None);
        assert_eq!(parse_theme_mode(&[]), None);
    }

    #[test]
    fn windows_app_theme_dword_parser_is_strict_and_safe() {
        let dword_bytes = u32::try_from(size_of::<u32>()).unwrap_or_default();
        assert_eq!(parse_apps_use_light_theme(0, dword_bytes), Some(true));
        assert_eq!(parse_apps_use_light_theme(1, dword_bytes), Some(false));
        assert_eq!(parse_apps_use_light_theme(2, dword_bytes), None);
        assert_eq!(parse_apps_use_light_theme(0, dword_bytes - 1), None);
    }

    #[test]
    fn high_contrast_overrides_every_preference_and_unknown_state() {
        for preference in ThemeMode::ALL {
            assert_eq!(
                select_effective_theme(preference, Some(true), Some(false)),
                EffectiveTheme::HighContrast
            );
            assert_eq!(
                select_effective_theme(preference, None, Some(true)),
                EffectiveTheme::HighContrast
            );
        }
    }

    #[test]
    fn system_mode_follows_windows_and_falls_back_safely_to_light() {
        assert_eq!(
            select_effective_theme(ThemeMode::System, Some(false), Some(true)),
            EffectiveTheme::Dark
        );
        assert_eq!(
            select_effective_theme(ThemeMode::System, Some(false), Some(false)),
            EffectiveTheme::Light
        );
        assert_eq!(
            select_effective_theme(ThemeMode::System, Some(false), None),
            EffectiveTheme::Light
        );
    }

    #[test]
    fn explicit_theme_overrides_the_windows_app_preference() {
        assert_eq!(
            select_effective_theme(ThemeMode::Light, Some(false), Some(true)),
            EffectiveTheme::Light
        );
        assert_eq!(
            select_effective_theme(ThemeMode::Dark, Some(false), Some(false)),
            EffectiveTheme::Dark
        );
    }

    #[test]
    fn metrics_scale_and_zero_dpi_is_safe() {
        assert_eq!(UiMetrics::for_dpi(0), UiMetrics::for_dpi(96));
        assert_eq!(UiMetrics::for_dpi(144).topbar_height, 84);
        assert_eq!(UiMetrics::for_dpi(192).control_target, 80);
    }

    #[test]
    fn palettes_retain_leanmark_identity() {
        let light = Palette::for_theme(EffectiveTheme::Light);
        let dark = Palette::for_theme(EffectiveTheme::Dark);
        assert_eq!(light.canvas, UiColor::rgb(0xfa, 0xf9, 0xf7));
        assert_eq!(light.accent, UiColor::rgb(0x1d, 0x4e, 0xd8));
        assert_eq!(dark.canvas, UiColor::rgb(0x0e, 0x0d, 0x0b));
    }
}
