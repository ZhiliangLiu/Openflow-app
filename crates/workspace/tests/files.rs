use std::os::unix::fs::PermissionsExt;

use types::CancellationToken;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;
use workspace::WriteMode;
use workspace::WriteOptions;

async fn temporary_workspace() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    (directory, Workspace::new(root))
}

#[tokio::test]
async fn written_file_mode_is_owner_only() {
    let (directory, workspace) = temporary_workspace().await;
    let path = WorkspacePath::parse("file").expect("path");
    workspace
        .write(&path, b"content", WriteMode::CreateNew)
        .await
        .expect("write");
    assert_eq!(
        std::fs::metadata(directory.path().join("file"))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn overwrite_resets_mode_to_owner_only() {
    let (directory, workspace) = temporary_workspace().await;
    let disk = directory.path().join("file");
    std::fs::write(&disk, b"old").expect("old");
    std::fs::set_permissions(&disk, std::fs::Permissions::from_mode(0o644)).expect("mode");
    workspace
        .write(
            &WorkspacePath::parse("file").expect("path"),
            b"new",
            WriteMode::Overwrite { expected: None },
        )
        .await
        .expect("write");
    assert_eq!(
        std::fs::metadata(disk)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn write_with_options_cancel_before_publish_leaves_old_content() {
    let (directory, workspace) = temporary_workspace().await;
    let disk = directory.path().join("file");
    std::fs::write(&disk, b"old").expect("old");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        workspace
            .write_with_options(
                &WorkspacePath::parse("file").expect("path"),
                b"new",
                WriteMode::Overwrite { expected: None },
                WriteOptions::default().with_cancel(cancel),
            )
            .await,
        Err(WorkspaceError::Cancelled)
    ));
    assert_eq!(std::fs::read(disk).expect("content"), b"old");
}

#[tokio::test]
async fn snapshot_uses_master_sha256() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("hello.txt"), b"hello").expect("write");
    let path = WorkspacePath::parse("hello.txt").expect("path");
    let content = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    let (bytes, revision) = content.into_parts();
    assert_eq!(bytes, b"hello");
    assert_eq!(
        revision.as_str(),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
}

#[tokio::test]
async fn range_stops_at_eof() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("data"), b"abcdef").expect("write");
    let path = WorkspacePath::parse("data").expect("path");
    let cancel = CancellationToken::new();
    assert_eq!(
        workspace
            .read_range(&path, 2..4, &cancel)
            .await
            .expect("range"),
        b"cd"
    );
    assert_eq!(
        workspace
            .read_range(&path, 4..100, &cancel)
            .await
            .expect("range"),
        b"ef"
    );
    let reversed = std::ops::Range { start: 8, end: 2 };
    assert!(
        workspace
            .read_range(&path, reversed, &cancel)
            .await
            .is_err()
    );
    assert_eq!(
        workspace
            .read_range(&path, 8..8, &cancel)
            .await
            .expect("empty"),
        b""
    );
    assert_eq!(
        workspace
            .read_range(&path, 100..200, &cancel)
            .await
            .expect("eof"),
        b""
    );
    assert!(matches!(
        workspace
            .read_range(&WorkspacePath::parse("").expect("root"), 0..0, &cancel)
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
}

#[tokio::test]
async fn alias_key_survives_overwrite() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("Hello.txt"), b"one").expect("write");
    let alias = WorkspacePath::parse("hello.txt").expect("path");
    let cancel = CancellationToken::new();
    let content = workspace.read(&alias, &cancel).await.expect("read");
    assert_eq!(content.path().as_str(), "Hello.txt");
    let key = content.entry_key().clone();
    let revision = content.into_parts().1;
    workspace
        .write_checked(
            &alias,
            b"two",
            WriteMode::Overwrite {
                expected: Some(revision),
            },
            &key,
        )
        .await
        .expect("write");
    let content = workspace.read(&alias, &cancel).await.expect("read");
    assert_eq!(content.entry_key(), &key);
    assert_eq!(content.into_parts().0, b"two");
    let names = std::fs::read_dir(directory.path())
        .expect("list")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(names.contains(&"Hello.txt".to_owned()), "{names:?}");
    assert!(!names.contains(&"hello.txt".to_owned()), "{names:?}");
}

#[tokio::test]
async fn external_edit_or_move_conflicts() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("data"), b"one").expect("write");
    let path = WorkspacePath::parse("data").expect("path");
    let content = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    let revision = content.into_parts().1;
    std::fs::write(directory.path().join("data"), b"two").expect("external");
    let result = workspace
        .write(
            &path,
            b"three",
            WriteMode::Overwrite {
                expected: Some(revision),
            },
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    std::fs::remove_file(directory.path().join("data")).expect("remove");
    let result = workspace.write(&path, b"three", WriteMode::CreateNew).await;
    assert!(result.is_ok());
    assert_eq!(
        workspace
            .read(&path, &CancellationToken::new())
            .await
            .expect("read")
            .into_parts()
            .0,
        b"three"
    );
}

#[tokio::test]
async fn conditional_write_conflicts_when_parent_is_gone() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir(directory.path().join("dir")).expect("dir");
    std::fs::write(directory.path().join("dir/data"), b"one").expect("write");
    let path = WorkspacePath::parse("dir/data").expect("path");
    let content = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    let revision = content.into_parts().1;
    std::fs::remove_dir_all(directory.path().join("dir")).expect("remove dir");
    assert!(matches!(
        workspace
            .write(
                &path,
                b"two",
                WriteMode::Overwrite {
                    expected: Some(revision)
                }
            )
            .await,
        Err(WorkspaceError::Conflict)
    ));
}

#[tokio::test]
async fn exclusive_publish_has_one_winner() {
    let (directory, workspace) = temporary_workspace().await;
    let path = WorkspacePath::parse("winner").expect("path");
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let workspace = workspace.clone();
        let path = path.clone();
        tasks.push(tokio::spawn(async move {
            workspace.write(&path, b"value", WriteMode::CreateNew).await
        }));
    }
    let mut winners = 0;
    for task in tasks {
        if task.await.expect("task").is_ok() {
            winners += 1;
        }
    }
    assert_eq!(winners, 1);
    assert_eq!(
        std::fs::read(directory.path().join("winner")).expect("read"),
        b"value"
    );
}

#[tokio::test]
async fn ambiguous_hard_link_alias_is_rejected() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("First"), b"one").expect("write");
    std::fs::hard_link(
        directory.path().join("First"),
        directory.path().join("Second"),
    )
    .expect("hard link");
    if !directory.path().join("FIRST").exists() {
        return;
    }
    let alias = WorkspacePath::parse("FIRST").expect("path");
    assert!(matches!(
        workspace.read(&alias, &CancellationToken::new()).await,
        Err(WorkspaceError::AmbiguousAlias)
    ));
}

#[tokio::test]
async fn hard_link_exact_spelling_reads_and_writes() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("First"), b"one").expect("write");
    std::fs::hard_link(
        directory.path().join("First"),
        directory.path().join("Second"),
    )
    .expect("hard link");
    let exact = WorkspacePath::parse("First").expect("path");
    let content = workspace
        .read(&exact, &CancellationToken::new())
        .await
        .expect("read exact");
    assert_eq!(content.into_parts().0, b"one");
    workspace
        .write(&exact, b"two", WriteMode::Overwrite { expected: None })
        .await
        .expect("write exact");
    let content = workspace
        .read(&exact, &CancellationToken::new())
        .await
        .expect("read written exact");
    assert_eq!(content.into_parts().0, b"two");
}

#[tokio::test]
async fn ambiguous_alias_is_not_not_found() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("First"), b"one").expect("write");
    std::fs::hard_link(
        directory.path().join("First"),
        directory.path().join("Second"),
    )
    .expect("hard link");
    if !directory.path().join("FIRST").exists() {
        return;
    }
    let alias = WorkspacePath::parse("FIRST").expect("path");
    let error = match workspace.read(&alias, &CancellationToken::new()).await {
        Ok(_) => panic!("ambiguous alias was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "workspace.ambiguous_alias");
}

#[tokio::test]
async fn write_rejects_directory_targets() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir(directory.path().join("folder")).expect("folder");
    let path = WorkspacePath::parse("folder").expect("path");
    assert!(matches!(
        workspace.write(&path, b"value", WriteMode::CreateNew).await,
        Err(WorkspaceError::AlreadyExists)
    ));
    assert!(matches!(
        workspace
            .write(&path, b"value", WriteMode::Overwrite { expected: None })
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
}

#[tokio::test]
async fn listing_skips_unrepresentable_entries() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("ok.txt"), b"ok").expect("write");
    std::os::unix::fs::symlink("ok.txt", directory.path().join("link")).expect("link");
    let entries = workspace
        .list(&WorkspacePath::parse("").expect("root"))
        .await
        .expect("list");
    let names = entries
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["ok.txt".to_owned()]);
}

#[tokio::test]
async fn checked_write_rejects_same_bytes_in_replaced_parent() {
    let (directory, workspace) = temporary_workspace().await;
    let original = directory.path().join("original");
    let moved = directory.path().join("moved");
    std::fs::create_dir(&original).expect("parent");
    std::fs::write(original.join("canvas"), b"old").expect("file");
    let path = WorkspacePath::parse("original/canvas").expect("path");
    let snapshot = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    let key = snapshot.entry_key().clone();
    let (_, revision) = snapshot.into_parts();
    std::fs::rename(&original, &moved).expect("move parent");
    std::fs::create_dir(&original).expect("replacement parent");
    std::fs::write(original.join("canvas"), b"old").expect("replacement file");
    let result = workspace
        .write_checked(
            &path,
            b"new",
            WriteMode::Overwrite {
                expected: Some(revision),
            },
            &key,
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    assert_eq!(
        std::fs::read(original.join("canvas")).expect("read"),
        b"old"
    );
    assert_eq!(std::fs::read(moved.join("canvas")).expect("read"), b"old");
}

#[tokio::test]
async fn checked_write_reports_replaced_entry_type_as_conflict() {
    let (directory, workspace) = temporary_workspace().await;
    let disk_path = directory.path().join("canvas");
    std::fs::write(&disk_path, b"old").expect("file");
    let path = WorkspacePath::parse("canvas").expect("path");
    let snapshot = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    let key = snapshot.entry_key().clone();
    let (_, revision) = snapshot.into_parts();
    std::fs::remove_file(&disk_path).expect("remove");
    std::fs::create_dir(&disk_path).expect("directory");
    let result = workspace
        .write_checked(
            &path,
            b"new",
            WriteMode::Overwrite {
                expected: Some(revision),
            },
            &key,
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    std::fs::remove_dir(&disk_path).expect("remove directory");
    std::os::unix::fs::symlink(directory.path().join("target"), &disk_path).expect("symlink");
    let result = workspace
        .write_checked(&path, b"new", WriteMode::CreateNew, &key)
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
}

#[tokio::test]
async fn checked_create_rebuilds_missing_entry_but_preserves_existing_target() {
    let (directory, workspace) = temporary_workspace().await;
    let disk_path = directory.path().join("canvas");
    std::fs::write(&disk_path, b"old").expect("file");
    let path = WorkspacePath::parse("canvas").expect("path");
    let snapshot = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    std::fs::remove_file(&disk_path).expect("remove");
    workspace
        .write_checked(&path, b"new", WriteMode::CreateNew, snapshot.entry_key())
        .await
        .expect("rebuild");
    let result = workspace
        .write_checked(&path, b"other", WriteMode::CreateNew, snapshot.entry_key())
        .await;
    assert!(matches!(result, Err(WorkspaceError::AlreadyExists)));
    assert_eq!(std::fs::read(disk_path).expect("read"), b"new");
}
