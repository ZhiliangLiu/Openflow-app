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

struct RealFiles;

impl WorkspaceFiles for RealFiles {
    fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move { std::fs::read(&path).map_err(|_| AgentError::SessionNotFound) })
    }

    fn write(&self, path: PathBuf, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(
            async move { std::fs::write(&path, bytes).map_err(|_| AgentError::SessionStoreIo) },
        )
    }

    fn metadata(&self, path: PathBuf) -> BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
        Box::pin(async move {
            let metadata =
                std::fs::symlink_metadata(&path).map_err(|_| AgentError::SessionNotFound)?;
            Ok(WorkspaceFileMetadata {
                is_directory: metadata.is_dir(),
                is_file: metadata.is_file(),
                is_symlink: metadata.file_type().is_symlink(),
                size: metadata.len(),
                modified_at_ms: 0,
            })
        })
    }

    fn create_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(
            async move { std::fs::create_dir_all(&path).map_err(|_| AgentError::SessionStoreIo) },
        )
    }

    fn remove_file(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move { std::fs::remove_file(&path).map_err(|_| AgentError::SessionStoreIo) })
    }

    fn remove_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(
            async move { std::fs::remove_dir_all(&path).map_err(|_| AgentError::SessionStoreIo) },
        )
    }

    fn copy(&self, from: PathBuf, to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            std::fs::copy(&from, &to)
                .map(|_| ())
                .map_err(|_| AgentError::SessionStoreIo)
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

#[tokio::test]
async fn patch_accepts_environment_id_and_end_of_file_marker() {
    let root = tempfile::tempdir().expect("tempdir");
    let files = Arc::new(MemoryFiles::default());
    let target = root.path().join("notes.txt");
    files
        .write(target.clone(), b"x\ny\nmid\nx\ny\n".to_vec())
        .await
        .expect("seed");
    let patch = format!(
        "*** Begin Patch\n*** Environment ID: env-openflow-1\n*** Update File: {}\n@@\n x\n-y\n+z\n*** End of File\n*** End Patch",
        target.display()
    );
    apply_patch(
        files.clone(),
        environment(root.path().to_path_buf()),
        &patch,
    )
    .await
    .expect("apply");
    let content = files.read(target).await.expect("read");
    assert_eq!(
        String::from_utf8(content).expect("utf8"),
        "x\ny\nmid\nx\nz\n"
    );
}

#[tokio::test]
async fn patch_uses_line_numbered_hunk_header_to_disambiguate_context() {
    let root = tempfile::tempdir().expect("tempdir");
    let files = Arc::new(MemoryFiles::default());
    let target = root.path().join("scene.txt");
    files
        .write(
            target.clone(),
            b"alpha\nbeta\nmiddle\nalpha\nbeta\n".to_vec(),
        )
        .await
        .expect("seed");
    let patch = format!(
        "*** Begin Patch\n*** Update File: {}\n@@ -4,2 +4,2 @@\n alpha\n-beta\n+gamma\n*** End Patch",
        target.display()
    );
    apply_patch(
        files.clone(),
        environment(root.path().to_path_buf()),
        &patch,
    )
    .await
    .expect("apply");
    let content = files.read(target).await.expect("read");
    assert_eq!(
        String::from_utf8(content).expect("utf8"),
        "alpha\nbeta\nmiddle\nalpha\ngamma\n"
    );
}

#[tokio::test]
async fn patch_matches_unicode_punctuation_fuzzily_while_preserving_original_context() {
    let root = tempfile::tempdir().expect("tempdir");
    let files = Arc::new(MemoryFiles::default());
    let target = root.path().join("dialogue.txt");
    let original = "\u{201C}Wait\u{2014}don\u{2019}t\u{00A0}go\u{201D}\nold line\n";
    files
        .write(target.clone(), original.as_bytes().to_vec())
        .await
        .expect("seed");
    let patch = format!(
        "*** Begin Patch\n*** Update File: {}\n@@\n \"Wait-don't go\"\n-old line\n+new line\n*** End Patch",
        target.display()
    );
    apply_patch(
        files.clone(),
        environment(root.path().to_path_buf()),
        &patch,
    )
    .await
    .expect("apply");
    let content = files.read(target).await.expect("read");
    assert_eq!(
        String::from_utf8(content).expect("utf8"),
        "\u{201C}Wait\u{2014}don\u{2019}t\u{00A0}go\u{201D}\nnew line\n"
    );
}

#[tokio::test]
async fn failed_patch_leaves_real_file_unchanged() {
    let root = tempfile::tempdir().expect("tempdir");
    let target = root.path().join("script.txt");
    let original = "line one\nline two\nline three\n";
    std::fs::write(&target, original).expect("seed");
    let files = Arc::new(RealFiles);
    let failing_patch = format!(
        "*** Begin Patch\n*** Update File: {}\n@@\n line one\n-line two\n+line two edited\n@@\n nonexistent context\n-missing\n+added\n*** End Patch",
        target.display()
    );
    let result = apply_patch(
        files,
        environment(root.path().to_path_buf()),
        &failing_patch,
    )
    .await;
    assert!(result.is_err());
    let after = std::fs::read_to_string(&target).expect("read");
    assert_eq!(after, original);
}
