#![forbid(unsafe_code)]

//! Portable application shell primitives, worker coordination, caching, and
//! localization shared across `LeanRows` frontends.

pub mod accessibility;
pub mod choices;
pub mod chrome;
pub mod columns;
pub mod document_engine;
pub mod find;
pub mod localization;
pub mod mailbox;
pub mod model;
pub mod places;
pub mod platform;
pub mod scroll;
pub mod shortcuts;
pub mod sort_coordinator;
pub mod sorting;
pub mod status;
pub mod tabs;
pub mod themes;
pub mod update;
pub mod worker;
pub mod zoom;

pub use accessibility::{AccessibleName, MAX_ACCESSIBLE_NAME_UTF16_UNITS};
pub use mailbox::{CoalescingMailbox, MailboxClosed, SendOutcome};
pub use model::{CachedRow, DisplayCell, ImmutableRowCache, SlidingRowWindow};
