use std::time::Duration;

use workspace::Workspace;
use workspace::WorkspaceChange;
use workspace::WorkspaceRoot;

async fn temporary_workspace() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    (directory, Workspace::new(root))
}

#[tokio::test]
async fn temporary_names_do_not_emit_events() {
    let (directory, workspace) = temporary_workspace().await;
    let mut watcher = workspace.watch().await.expect("watcher");
    std::fs::write(
        directory
            .path()
            .join(".openflow-01234567-89ab-cdef-0123-456789abcdef.tmp"),
        b"temp",
    )
    .expect("temp");
    std::fs::write(directory.path().join("visible"), b"visible").expect("visible");
    let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
        .await
        .expect("event")
        .expect("change");
    match change {
        WorkspaceChange::PathChanged(path) => assert_eq!(path.as_str(), "visible"),
        other => panic!("unexpected change: {other:?}"),
    }
}

#[tokio::test]
async fn outside_write_and_rename_are_hints() {
    let (directory, workspace) = temporary_workspace().await;
    let mut watcher = workspace.watch().await.expect("watcher");
    std::fs::write(directory.path().join("hint.txt"), b"value").expect("write");
    let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
        .await
        .expect("event")
        .expect("change");
    assert!(matches!(change, WorkspaceChange::PathChanged(_)));
    std::fs::rename(
        directory.path().join("hint.txt"),
        directory.path().join("moved.txt"),
    )
    .expect("rename");
    let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
        .await
        .expect("event")
        .expect("change");
    assert!(matches!(change, WorkspaceChange::PathChanged(_)));
}

#[tokio::test]
async fn replaced_root_closes_watcher() {
    let (directory, workspace) = temporary_workspace().await;
    let mut watcher = workspace.watch().await.expect("watcher");
    let moved = directory.path().with_extension("moved");
    std::fs::rename(directory.path(), &moved).expect("move root");
    std::fs::create_dir(directory.path()).expect("replacement root");
    let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
        .await
        .expect("watcher ended");
    assert!(change.is_none());
    std::fs::remove_dir(directory.path()).expect("remove replacement");
    std::fs::rename(&moved, directory.path()).expect("restore");
}
