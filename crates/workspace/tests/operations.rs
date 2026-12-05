use std::os::unix::fs::symlink;

use types::CancellationToken;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;

async fn temporary_workspace() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    (directory, Workspace::new(root))
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

#[tokio::test]
async fn copy_rejects_descendant_and_retains_published_files() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir(directory.path().join("source")).expect("source");
    std::fs::write(directory.path().join("source/a.txt"), b"a").expect("a");
    symlink("a.txt", directory.path().join("source/zzz")).expect("link");

    let result = workspace.copy(&path("source"), &path("target")).await;
    assert!(matches!(result, Err(WorkspaceError::CopyIncomplete { .. })));
    assert_eq!(
        std::fs::read(directory.path().join("target/a.txt")).expect("published"),
        b"a"
    );

    assert!(matches!(
        workspace.copy(&path("source"), &path("source/child")).await,
        Err(WorkspaceError::Protected)
    ));
    assert!(matches!(
        workspace.copy(&path("source"), &path("target")).await,
        Err(WorkspaceError::AlreadyExists)
    ));
}

#[tokio::test]
async fn copy_rejects_destination_under_case_alias() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir_all(directory.path().join("Source/nested")).expect("source tree");
    if !directory.path().join("source").is_dir() {
        return;
    }

    assert!(matches!(
        workspace
            .copy(&path("Source"), &path("source/nested/copy"))
            .await,
        Err(WorkspaceError::Protected)
    ));
    assert!(!directory.path().join("Source/nested/copy").exists());
}

#[tokio::test]
async fn rename_does_not_overwrite_target() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("a.txt"), b"a").expect("a");
    std::fs::write(directory.path().join("b.txt"), b"b").expect("b");
    assert!(matches!(
        workspace.rename(&path("a.txt"), &path("b.txt")).await,
        Err(WorkspaceError::AlreadyExists)
    ));
    assert_eq!(
        std::fs::read(directory.path().join("b.txt")).expect("b"),
        b"b"
    );

    std::fs::write(directory.path().join("Hello.txt"), b"case").expect("case");
    workspace
        .rename(&path("Hello.txt"), &path("hello.txt"))
        .await
        .expect("case rename");
    assert_eq!(
        std::fs::read(directory.path().join("hello.txt")).expect("case"),
        b"case"
    );
    assert!(
        std::fs::read_dir(directory.path())
            .expect("list directory")
            .any(|entry| entry.expect("entry").file_name() == "hello.txt")
    );

    std::fs::write(directory.path().join("first"), b"first").expect("first");
    std::fs::hard_link(
        directory.path().join("first"),
        directory.path().join("second"),
    )
    .expect("hard link");
    assert!(matches!(
        workspace.rename(&path("first"), &path("second")).await,
        Err(WorkspaceError::AlreadyExists)
    ));

    std::fs::create_dir(directory.path().join("other")).expect("other directory");
    std::fs::hard_link(
        directory.path().join("first"),
        directory.path().join("other/first"),
    )
    .expect("same name hard link");
    assert!(matches!(
        workspace.rename(&path("first"), &path("other/first")).await,
        Err(WorkspaceError::AlreadyExists)
    ));
}

#[tokio::test]
async fn deletion_approval_rejects_other_root_and_replaced_entry() {
    let (directory, workspace) = temporary_workspace().await;
    let (other_directory, other_workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("target"), b"one").expect("target");
    std::fs::write(other_directory.path().join("target"), b"other").expect("target");

    let approval = workspace
        .prepare_deletion(&path("target"), false)
        .await
        .expect("prepare")
        .confirmed_by_user();
    assert!(matches!(
        other_workspace.remove(approval).await,
        Err(WorkspaceError::Protected)
    ));

    let approval = workspace
        .prepare_deletion(&path("target"), false)
        .await
        .expect("prepare")
        .confirmed_by_user();
    std::fs::remove_file(directory.path().join("target")).expect("remove");
    std::fs::write(directory.path().join("target"), b"two").expect("replace");
    assert!(matches!(
        workspace.remove(approval).await,
        Err(WorkspaceError::Protected)
    ));
    assert_eq!(
        std::fs::read(directory.path().join("target")).expect("target"),
        b"two"
    );

    assert!(matches!(
        workspace.prepare_deletion(&path(""), true).await,
        Err(WorkspaceError::Protected)
    ));

    std::fs::create_dir_all(directory.path().join("tree/nested")).expect("tree");
    std::fs::write(directory.path().join("tree/nested/file"), b"file").expect("file");
    let approval = workspace
        .prepare_deletion(&path("tree"), true)
        .await
        .expect("prepare")
        .confirmed_by_user();
    workspace.remove(approval).await.expect("remove tree");
    assert!(!directory.path().join("tree").exists());

    std::fs::create_dir(directory.path().join("full")).expect("full");
    std::fs::write(directory.path().join("full/file"), b"file").expect("file");
    let approval = workspace
        .prepare_deletion(&path("full"), false)
        .await
        .expect("prepare")
        .confirmed_by_user();
    assert!(workspace.remove(approval).await.is_err());
    assert!(directory.path().join("full/file").exists());
}

#[tokio::test]
async fn recursive_deletion_validates_the_entire_tree_before_removing_entries() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir_all(directory.path().join("tree/nested")).expect("tree");
    std::fs::write(directory.path().join("tree/file"), b"file").expect("file");
    symlink("../file", directory.path().join("tree/nested/link")).expect("link");

    let approval = workspace
        .prepare_deletion(&path("tree"), true)
        .await
        .expect("prepare")
        .confirmed_by_user();
    assert!(matches!(
        workspace.remove(approval).await,
        Err(WorkspaceError::Symlink)
    ));
    assert!(directory.path().join("tree/file").is_file());
}

#[tokio::test]
async fn import_is_exclusive_and_cancel_leaves_destination() {
    let (directory, workspace) = temporary_workspace().await;
    workspace
        .create_directory(&path("assets"))
        .await
        .expect("assets");
    let source_directory = tempfile::tempdir().expect("source");
    let source = source_directory.path().join("image.bin");
    std::fs::write(&source, b"image").expect("source");
    let target = path("assets/image.bin");

    let info = workspace
        .import_external(&source, &target, &CancellationToken::new())
        .await
        .expect("import");
    assert_eq!(info.size(), 5);
    assert_eq!(
        std::fs::read(directory.path().join("assets/image.bin")).expect("read"),
        b"image"
    );
    assert!(matches!(
        workspace
            .import_external(&source, &target, &CancellationToken::new())
            .await,
        Err(WorkspaceError::AlreadyExists)
    ));

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cancelled_target = path("assets/cancelled.bin");
    assert!(matches!(
        workspace
            .import_external(&source, &cancelled_target, &cancelled)
            .await,
        Err(WorkspaceError::Cancelled)
    ));
    assert!(!directory.path().join("assets/cancelled.bin").exists());

    let link_source = source_directory.path().join("link");
    symlink(&source, &link_source).expect("link");
    assert!(matches!(
        workspace
            .import_external(
                &link_source,
                &path("assets/link.bin"),
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::Symlink)
    ));
    assert!(matches!(
        workspace
            .import_external(
                source_directory.path(),
                &path("assets/directory"),
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
}

#[tokio::test]
async fn import_rejects_oversize_source() {
    let (_directory, workspace) = temporary_workspace().await;
    let source_directory = tempfile::tempdir().expect("source");
    let source = source_directory.path().join("too-large.bin");
    let file = std::fs::File::create(&source).expect("create");
    file.set_len(100 * 1024 * 1024 + 1).expect("size");
    drop(file);
    assert!(matches!(
        workspace
            .import_external(
                &source,
                &path("assets/too-large.bin"),
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::FileTooLarge)
    ));
}

#[tokio::test]
async fn create_directory_creates_missing_parents() {
    let (directory, workspace) = temporary_workspace().await;
    workspace
        .create_directory(&path("assets/imported/images"))
        .await
        .expect("create");
    assert!(directory.path().join("assets/imported/images").is_dir());
    workspace
        .create_directory(&path("assets/imported/images"))
        .await
        .expect("idempotent");
    std::fs::write(directory.path().join("file"), b"file").expect("file");
    assert!(matches!(
        workspace.create_directory(&path("file/child")).await,
        Err(WorkspaceError::AlreadyExists | WorkspaceError::UnsupportedEntry)
    ));
}
