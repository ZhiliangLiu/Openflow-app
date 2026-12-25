mod clipboard;
mod document;
mod error;
mod film;
mod layout;
mod session;
mod structure;
mod zones;

pub mod contracts;

pub use contracts::*;

pub const LOG_EVENTS: logging::LogEvents =
    logging::LogEvents::new(&["canvas.arrangement_completed", "canvas.view_patch_applied"]);
