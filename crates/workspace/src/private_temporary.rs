use std::path::Path;
use std::path::PathBuf;

use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::platform::WorkspaceRoot;

pub struct PrivateTemporaryRoot {}

impl PrivateTemporaryRoot {
    pub async fn open(data_directory: &WorkspaceRoot) -> Result<Self, WorkspaceError> {
        let _ = data_directory;
        Err(WorkspaceError::UnsupportedFilesystem)
    }

    pub async fn sweep_abandoned(&self, cancel: &CancellationToken) -> Result<u64, WorkspaceError> {
        let _ = cancel;
        Err(WorkspaceError::UnsupportedFilesystem)
    }

    pub async fn create_directory(
        &self,
        prefix: &str,
    ) -> Result<PrivateTemporaryDirectory, WorkspaceError> {
        let _ = prefix;
        Err(WorkspaceError::UnsupportedFilesystem)
    }
}

pub struct PrivateTemporaryDirectory {
    path: PathBuf,
}

impl PrivateTemporaryDirectory {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn remove(self) -> Result<(), WorkspaceError> {
        Err(WorkspaceError::UnsupportedFilesystem)
    }
}
