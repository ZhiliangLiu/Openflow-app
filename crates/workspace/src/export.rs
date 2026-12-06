use std::sync::Arc;

use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::path::WorkspacePath;
use crate::platform::WorkspaceRoot;

const DEFAULT_MAX_BYTES: u64 = 1024 * 1024 * 1024;
const DEFAULT_MAX_ENTRIES: usize = 10_000;

pub type ArchiveProgressSink = Arc<dyn Fn(ArchiveProgress) + Send + Sync>;

pub struct ArchiveProgress {
    entries: u64,
    bytes: u64,
}

impl ArchiveProgress {
    pub fn entries(&self) -> u64 {
        self.entries
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

pub struct ExportSummary {
    entries: u64,
    bytes: u64,
    archive_bytes: u64,
}

impl ExportSummary {
    pub fn entries(&self) -> u64 {
        self.entries
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn archive_bytes(&self) -> u64 {
        self.archive_bytes
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct ExportOptions {
    overwrite: bool,
    max_bytes: u64,
    max_entries: usize,
    progress: Option<ArchiveProgressSink>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            overwrite: false,
            max_bytes: DEFAULT_MAX_BYTES,
            max_entries: DEFAULT_MAX_ENTRIES,
            progress: None,
        }
    }
}

impl ExportOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_overwrite(mut self, overwrite: bool) -> Self {
        self.overwrite = overwrite;
        self
    }

    pub fn with_limits(mut self, max_bytes: u64, max_entries: usize) -> Self {
        self.max_bytes = max_bytes.min(DEFAULT_MAX_BYTES);
        self.max_entries = max_entries.min(DEFAULT_MAX_ENTRIES);
        self
    }

    pub fn with_progress(mut self, sink: ArchiveProgressSink) -> Self {
        self.progress = Some(sink);
        self
    }

    pub(crate) fn parts(&self) -> (bool, u64, usize, Option<&ArchiveProgressSink>) {
        (
            self.overwrite,
            self.max_bytes,
            self.max_entries,
            self.progress.as_ref(),
        )
    }
}

impl Workspace {
    pub async fn export_project_archive(
        &self,
        destination: &WorkspaceRoot,
        file_name: &WorkspacePath,
        options: ExportOptions,
        cancel: &CancellationToken,
    ) -> Result<ExportSummary, WorkspaceError> {
        let _ = (destination, file_name, options.parts(), cancel);
        Err(WorkspaceError::UnsupportedFilesystem)
    }
}

pub fn project_directory_name(display_name: &str) -> WorkspacePath {
    let _ = display_name;
    match WorkspacePath::parse("Openflow") {
        Ok(path) => path,
        Err(_) => WorkspacePath::root(),
    }
}
