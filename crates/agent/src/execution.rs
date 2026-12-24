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
        let root = normalize(&self.environment.root)?;
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let normalized = normalize(&joined)?;
        if !normalized.starts_with(&root) {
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
        let root =
            normalize(&self.environment.root).unwrap_or_else(|_| self.environment.root.clone());
        self.environment.protected_paths.iter().any(|protected| {
            let joined = if protected.is_absolute() {
                protected.clone()
            } else {
                root.join(protected)
            };
            let normalized = normalize(&joined).unwrap_or(joined);
            path.starts_with(&normalized)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::WorkspaceFileMetadata;

    struct NoopFiles;

    impl WorkspaceFiles for NoopFiles {
        fn read(&self, _path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn write(&self, _path: PathBuf, _bytes: Vec<u8>) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn metadata(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
            Box::pin(async {
                Ok(WorkspaceFileMetadata {
                    is_directory: false,
                    is_file: false,
                    is_symlink: false,
                    size: 0,
                    modified_at_ms: 0,
                })
            })
        }

        fn create_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn remove_file(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn remove_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn copy(&self, _from: PathBuf, _to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn list(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    #[test]
    fn resolve_writable_blocks_unnormalized_protected_paths() {
        let environment = ExecutionEnvironment::new(
            PathBuf::from("/workspace/./root"),
            vec![PathBuf::from("./.agent"), PathBuf::from("sub/../.secrets")],
            PathBuf::from("/tmp"),
        );
        let sandbox = SandboxedFiles::new(Arc::new(NoopFiles), environment);
        assert!(matches!(
            sandbox.resolve_writable(Path::new(".agent/config.toml")),
            Err(AgentError::InvalidCommand(reason)) if reason == "protected_path"
        ));
        assert!(matches!(
            sandbox.resolve_writable(Path::new(".secrets/key.pem")),
            Err(AgentError::InvalidCommand(reason)) if reason == "protected_path"
        ));
        assert!(sandbox.resolve_writable(Path::new("src/main.rs")).is_ok());
    }
}
