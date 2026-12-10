mod adapters;
mod agent_queries;
mod asset_library;
mod canvas_run;
mod canvas_slot;
pub mod contracts;
mod credentials;
mod directories;
mod documents;
mod media_generation;
mod operations;
mod personalization;
pub mod playback {
    pub use media::playback::{
        AudioMetadata, FakePlaybackBackend, FrameStep, OpenRequest, PixelSize, PlaybackArbiter,
        PlaybackBackend, PlaybackError, PlaybackEvent, PlaybackEventSink, PlaybackMetadata,
        PlaybackRate, PlaybackSnapshot, PlaybackStatus, PlaybackWork, SeekMode, SessionId,
        VideoMetadata, VideoPixels, native_backend,
    };
}

mod platform_entry;
mod project;
mod project_checks;
mod project_library;
mod project_overview;
mod provider_settings;
mod runtime;
mod save;
mod startup;
mod tasks;
mod text_search;
mod updates;
mod watcher;

#[cfg(feature = "test-support")]
pub mod test_support;

pub use contracts::*;
pub use runtime::AppHandle;
pub use startup::App;

pub(crate) use canvas::CanvasSession;
pub(crate) use canvas_slot::CanvasSlot;
pub(crate) use logging::LogGuard;
pub(crate) use runtime::{Project, Shared, State, app_error, join_error};
pub(crate) use std::collections::HashMap;
pub(crate) use std::sync::{Arc, Mutex as StateMutex, Weak};
pub(crate) use std::time::Duration;
pub(crate) use tokio::sync::{Mutex, broadcast};
pub(crate) use workspace::{
    ProjectEditLease, ProjectRegistry, Workspace, WorkspaceEntryKey, WorkspaceError, WorkspaceRoot,
};
