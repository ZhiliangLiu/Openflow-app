use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent::contracts::{
    AgentError, ExecutionEnvironment, WorkspaceDirectoryEntry, WorkspaceFileMetadata,
    WorkspaceFiles,
};
use agent::test_support::apply_patch;
use futures::future::BoxFuture;

#[derive(Default)]
struct MemoryFiles {
    files: Mutex<HashMap<PathBuf, Vec<u8>>>,
}

impl WorkspaceFiles for MemoryFiles {
    fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move {
            self.files
                .lock()
                .map_err(|_| AgentError::SessionStoreIo)?
                .get(&path)
                .cloned()
                .ok_or(AgentError::SessionNotFound)
        })
    }

    fn write(&self, path: PathBuf, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            self.files
                .lock()
                .map_err(|_| AgentError::SessionStoreIo)?
                .insert(path, bytes);
            Ok(())
        })
    }

    fn metadata(&self, path: PathBuf) -> BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
        Box::pin(async move {
            let size = self
                .files
                .lock()
                .map_err(|_| AgentError::SessionStoreIo)?
                .get(&path)
                .map(|bytes| bytes.len() as u64)
                .ok_or(AgentError::SessionNotFound)?;
            Ok(WorkspaceFileMetadata {
                is_directory: false,
                is_file: true,
                is_symlink: false,
                size,
                modified_at_ms: 0,
            })
        })
    }

    fn create_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }

    fn remove_file(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            self.files
                .lock()
                .map_err(|_| AgentError::SessionStoreIo)?
                .remove(&path);
            Ok(())
        })
    }

    fn remove_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }

    fn copy(&self, from: PathBuf, to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let mut files = self.files.lock().map_err(|_| AgentError::SessionStoreIo)?;
            let bytes = files
                .get(&from)
                .cloned()
                .ok_or(AgentError::SessionNotFound)?;
            files.insert(to, bytes);
            Ok(())
        })
    }

    fn list(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn environment(root: PathBuf) -> ExecutionEnvironment {
    ExecutionEnvironment::new(root.clone(), vec![root.join(".agent")], root.join("tmp"))
}

#[tokio::test]
async fn patch_add_update_delete_and_move() {
    let root = tempfile::tempdir().expect("tempdir");
    let files = Arc::new(MemoryFiles::default());
    let add = format!(
        "*** Begin Patch\n*** Add File: {}\n+one\n+two\n*** End Patch",
        root.path().join("a.txt").display()
    );
    apply_patch(files.clone(), environment(root.path().to_path_buf()), &add)
        .await
        .expect("add");
    let update = format!(
        "*** Begin Patch\n*** Update File: {}\n@@\n one\n-two\n+three\n*** End Patch",
        root.path().join("a.txt").display()
    );
    apply_patch(
        files.clone(),
        environment(root.path().to_path_buf()),
        &update,
    )
    .await
    .expect("update");
    let content = files.read(root.path().join("a.txt")).await.expect("read");
    assert_eq!(String::from_utf8(content).expect("utf8"), "one\nthree\n");
    let moved = format!(
        "*** Begin Patch\n*** Update File: {}\n*** Move to: {}\n@@\n one\n three\n*** End Patch",
        root.path().join("a.txt").display(),
        root.path().join("b.txt").display()
    );
    apply_patch(
        files.clone(),
        environment(root.path().to_path_buf()),
        &moved,
    )
    .await
    .expect("move");
    assert!(files.read(root.path().join("a.txt")).await.is_err());
    assert!(files.read(root.path().join("b.txt")).await.is_ok());
    let delete = format!(
        "*** Begin Patch\n*** Delete File: {}\n*** End Patch",
        root.path().join("b.txt").display()
    );
    apply_patch(
        files.clone(),
        environment(root.path().to_path_buf()),
        &delete,
    )
    .await
    .expect("delete");
    assert!(files.read(root.path().join("b.txt")).await.is_err());
}

#[tokio::test]
async fn patch_rejects_outside_and_protected_paths() {
    let root = tempfile::tempdir().expect("tempdir");
    let files = Arc::new(MemoryFiles::default());
    let outside = "*** Begin Patch\n*** Add File: /tmp/openflow-outside.txt\n+x\n*** End Patch";
    assert!(
        apply_patch(
            files.clone(),
            environment(root.path().to_path_buf()),
            outside
        )
        .await
        .is_err()
    );
    let protected = format!(
        "*** Begin Patch\n*** Add File: {}\n+x\n*** End Patch",
        root.path().join(".agent/session.jsonl").display()
    );
    assert!(
        apply_patch(files, environment(root.path().to_path_buf()), &protected)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn incomplete_patch_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let files = Arc::new(MemoryFiles::default());
    assert!(
        apply_patch(
            files,
            environment(root.path().to_path_buf()),
            "*** Begin Patch\n*** End Patch"
        )
        .await
        .is_err()
    );
}
