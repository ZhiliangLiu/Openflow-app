use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use futures::future::BoxFuture;

use crate::contracts::{
    AgentError, ExecutionEnvironment, WorkspaceDirectoryEntry, WorkspaceFileMetadata,
    WorkspaceFiles,
};

#[derive(Clone)]
pub(crate) struct SandboxedFiles {
    files: Arc<dyn WorkspaceFiles>,
    environment: ExecutionEnvironment,
}

#[expect(
    dead_code,
    reason = "the adapter exposes the full workspace file port for tools"
)]
impl SandboxedFiles {
    pub(crate) fn new(files: Arc<dyn WorkspaceFiles>, environment: ExecutionEnvironment) -> Self {
        Self { files, environment }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.environment.root
    }

    pub(crate) fn environment(&self) -> &ExecutionEnvironment {
        &self.environment
    }

    pub(crate) fn resolve(&self, path: &Path) -> Result<PathBuf, AgentError> {
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.environment.root.join(path)
        };
        let normalized = normalize(&joined)?;
        if !normalized.starts_with(&self.environment.root) {
            return Err(AgentError::InvalidCommand("path".to_owned()));
        }
        Ok(normalized)
    }

    pub(crate) fn resolve_writable(&self, path: &Path) -> Result<PathBuf, AgentError> {
        let normalized = self.resolve(path)?;
        if self.is_protected(&normalized) {
            return Err(AgentError::InvalidCommand("protected_path".to_owned()));
        }
        Ok(normalized)
    }

    fn is_protected(&self, path: &Path) -> bool {
        self.environment.protected_paths.iter().any(|protected| {
            let protected = if protected.is_absolute() {
                protected.clone()
            } else {
                self.environment.root.join(protected)
            };
            path.starts_with(&protected)
        })
    }

    pub(crate) fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        let resolved = self.resolve(&path);
        let files = self.files.clone();
        Box::pin(async move { files.read(resolved?).await })
    }

    pub(crate) fn write(
        &self,
        path: PathBuf,
        bytes: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), AgentError>> {
        let resolved = self.resolve_writable(&path);
        let files = self.files.clone();
        Box::pin(async move {
            let path = resolved?;
            files.write(path, bytes).await
        })
    }

    pub(crate) fn metadata(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
        let resolved = self.resolve(&path);
        let files = self.files.clone();
        Box::pin(async move { files.metadata(resolved?).await })
    }

    pub(crate) fn create_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        let resolved = self.resolve_writable(&path);
        let files = self.files.clone();
        Box::pin(async move { files.create_directory(resolved?).await })
    }

    pub(crate) fn remove_file(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        let resolved = self.resolve_writable(&path);
        let files = self.files.clone();
        Box::pin(async move { files.remove_file(resolved?).await })
    }

    pub(crate) fn remove_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        let resolved = self.resolve_writable(&path);
        let files = self.files.clone();
        Box::pin(async move { files.remove_directory(resolved?).await })
    }

    pub(crate) fn copy(&self, from: PathBuf, to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        let from = self.resolve(&from);
        let to = self.resolve_writable(&to);
        let files = self.files.clone();
        Box::pin(async move { files.copy(from?, to?).await })
    }

    pub(crate) fn list(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>> {
        let resolved = self.resolve(&path);
        let files = self.files.clone();
        Box::pin(async move { files.list(resolved?).await })
    }
}

pub(crate) fn normalize(path: &Path) -> Result<PathBuf, AgentError> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(Path::new("/")),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(AgentError::InvalidCommand("path".to_owned()));
                }
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    Ok(normalized)
}
