//! The GTK 4 window and grid for `LeanRows` on Linux.
//!
//! The modules that do not use GTK (arguments, grid layout, viewport
//! requests, frame records, the smoke JSON, PSS and maps reading, the
//! bundled icon names, the budget rule, the benchmark table, the settings
//! file, the theme CSS and the update check's rules) build on every target,
//! so their tests run on Windows and macOS too. The window, the grid widget and the
//! application are Linux only.

pub mod args;
pub mod benchmark;
pub mod budget;
pub mod column_view;
pub mod contrast;
pub mod find_input;
pub mod frame;
pub mod grid_a11y;
pub mod grid_layout;
pub mod icons;
pub mod ink;
pub mod keys;
pub mod memory;
pub mod settings_file;
pub mod smoke;
pub mod theme_css;
pub mod update_check;
pub mod viewport;

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod chrome;
#[cfg(target_os = "linux")]
mod grid_accessible;
#[cfg(target_os = "linux")]
mod grid_widget;
#[cfg(target_os = "linux")]
mod settings_panel;

#[cfg(target_os = "linux")]
pub use app::{APPLICATION_ID, run};
