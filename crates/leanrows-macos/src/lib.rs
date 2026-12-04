//! `LeanRows` for macOS: an `AppKit` window whose grid draws only the visible
//! rows with Core Text, fed by `leanrows-shell` as the GTK app is.
//!
//! The modules without `AppKit` build and test on every platform; the window
//! itself builds only on macOS.

pub mod args;
pub mod geometry;
pub mod measure;
pub mod row_names;
pub mod shortcuts;
pub mod sorting;
pub mod theme;
pub mod viewport;

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod doc;
#[cfg(target_os = "macos")]
mod features;
#[cfg(target_os = "macos")]
mod grid_view;
#[cfg(target_os = "macos")]
mod memory;
#[cfg(target_os = "macos")]
mod menus;
#[cfg(target_os = "macos")]
mod prefs;
#[cfg(target_os = "macos")]
mod settings_window;
#[cfg(target_os = "macos")]
mod text;

#[cfg(target_os = "macos")]
pub use app::run;
