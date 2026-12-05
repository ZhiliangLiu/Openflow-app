use std::path::{Path, PathBuf};

use tokio::sync::broadcast;

pub use canvas::{CanvasChange, CanvasCommand, CanvasDocument};
pub use logging::{FlushOutcome, LogConfig};
pub use types::AppError;
pub use workspace::{FileRevision, WorkspacePath};

pub use crate::{App, AppHandle};

pub struct AppConfig {
    pub(crate) data_directory: PathBuf,
    pub(crate) installation_directory: PathBuf,
    pub(crate) log_config: LogConfig,
}

impl AppConfig {
    pub fn new(
        data_directory: PathBuf,
        installation_directory: PathBuf,
        log_config: LogConfig,
    ) -> Self {
        Self {
            data_directory,
            installation_directory,
            log_config,
        }
    }
}

#[derive(Default)]
#[non_exhaustive]
pub struct PlatformPorts {}

pub struct ProjectLocation(pub(crate) PathBuf);

impl ProjectLocation {
    pub fn new(directory: PathBuf) -> Self {
        Self(directory)
    }
}

#[derive(Clone, Debug)]
pub struct ProjectSummary {
    pub(crate) directory: PathBuf,
    pub(crate) name: String,
}

impl ProjectSummary {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CanvasId(pub(crate) u64);

#[derive(Clone, Debug)]
pub struct CanvasView {
    pub(crate) id: CanvasId,
    pub(crate) path: WorkspacePath,
    pub(crate) document: CanvasDocument,
    pub(crate) edit_revision: u64,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
}

impl CanvasView {
    pub fn id(&self) -> &CanvasId {
        &self.id
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn document(&self) -> &CanvasDocument {
        &self.document
    }

    pub fn edit_revision(&self) -> u64 {
        self.edit_revision
    }

    pub fn can_undo(&self) -> bool {
        self.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.can_redo
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum SaveResolution {
    Reload {
        edit_revision: u64,
    },
    SaveCopy(WorkspacePath),
    Overwrite {
        observed_revision: Option<FileRevision>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExternalFileChange {
    Modified { revision: FileRevision },
    Removed,
}

#[derive(Clone, Debug)]
pub struct CanvasSaveState {
    pub(crate) canvas: CanvasId,
    pub(crate) modified: bool,
    pub(crate) save_error: Option<AppError>,
    pub(crate) external_change: Option<ExternalFileChange>,
}

impl CanvasSaveState {
    pub fn canvas(&self) -> &CanvasId {
        &self.canvas
    }

    pub fn is_modified(&self) -> bool {
        self.modified
    }

    pub fn save_error(&self) -> Option<&AppError> {
        self.save_error.as_ref()
    }

    pub fn external_change(&self) -> Option<&ExternalFileChange> {
        self.external_change.as_ref()
    }
}

pub struct AppSnapshot {
    pub(crate) sequence: u64,
    pub(crate) project: Option<ProjectSummary>,
    pub(crate) canvases: Vec<CanvasSaveState>,
    pub(crate) unavailable: Vec<AppError>,
}

impl AppSnapshot {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn project(&self) -> Option<&ProjectSummary> {
        self.project.as_ref()
    }

    pub fn canvases(&self) -> &[CanvasSaveState] {
        &self.canvases
    }

    pub fn unavailable_capabilities(&self) -> &[AppError] {
        &self.unavailable
    }
}

pub struct AppEvents(pub(crate) Option<broadcast::Receiver<(u64, AppEvent)>>);

impl AppEvents {
    pub async fn next(&mut self) -> Option<AppEventDelivery> {
        match self.0.as_mut()?.recv().await {
            Ok((sequence, event)) => Some(AppEventDelivery::Event { sequence, event }),
            Err(broadcast::error::RecvError::Closed) => {
                self.0 = None;
                None
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                self.0 = None;
                Some(AppEventDelivery::ResyncRequired)
            }
        }
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum AppEventDelivery {
    Event { sequence: u64, event: AppEvent },
    ResyncRequired,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AppEvent {
    ProjectChanged(Option<ProjectSummary>),
    CanvasOpened {
        canvas: CanvasId,
    },
    CanvasChanged {
        canvas: CanvasId,
        change: CanvasChange,
    },
    CanvasDirty {
        canvas: CanvasId,
        dirty: bool,
    },
    CanvasReloaded {
        previous: CanvasId,
        canvas: CanvasId,
    },
    SaveFailed {
        canvas: CanvasId,
        error: AppError,
    },
    SaveSucceeded {
        canvas: CanvasId,
    },
    CanvasCheckFailed {
        canvas: CanvasId,
        error: AppError,
    },
    ExternalChange {
        path: WorkspacePath,
        change: Option<ExternalFileChange>,
    },
    CapabilityUnavailable(AppError),
}
