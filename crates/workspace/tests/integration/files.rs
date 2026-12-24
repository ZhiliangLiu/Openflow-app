use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use types::CancellationToken;
use workspace::FileRevision;
use workspace::PrivateTemporaryRoot;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;
use workspace::WriteMode;
use workspace::WriteOptions;

const KILL_CHILD: &str = "WORKSPACE_KILL_CHILD";
const KILL_ROOT: &str = "WORKSPACE_KILL_ROOT";
const KILL_TARGET: &str = "WORKSPACE_KILL_TARGET";
const KILL_WRITE_BYTES: usize = 64 * 1024 * 1024;
const KILL_FILL: u8 = 0x5a;

async fn temporary_workspace() -> (tempfile::TempDir, Workspace) {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    (directory, Workspace::new(root))
}

fn report_case_sensitive_skip(test: &str) {
    writeln!(
        std::io::stderr(),
        "{test} skipped: filesystem is case-sensitive"
    )
    .expect("report skipped test");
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
async fn batch_read_keeps_request_order_and_reports_each_failure() {
    let (directory, workspace) = temporary_workspace().await;
    let mut paths = Vec::new();
    for folder in ["b", "a"] {
        std::fs::create_dir(directory.path().join(folder)).expect("folder");
        for index in 0..20 {
            let text = format!("{folder}/{index:02}.txt");
            std::fs::write(directory.path().join(&text), &text).expect("write");
            paths.push(WorkspacePath::parse(&text).expect("path"));
        }
    }
    std::os::unix::fs::symlink("00.txt", directory.path().join("a/link.txt")).expect("link");
    let readable = paths.len();
    for text in ["a/link.txt", "a/missing.txt", "absent/file.txt", "a", ""] {
        paths.push(WorkspacePath::parse(text).expect("path"));
    }
    let cancel = CancellationToken::new();
    let results = workspace.read_batch(&paths, 4, &cancel).await;
    assert_eq!(
        results.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        paths.iter().collect::<Vec<_>>()
    );
    for (index, (path, result)) in results.into_iter().enumerate() {
        let single = workspace.read(&path, &cancel).await;
        match (result, single) {
            (Ok(batch), Ok(single)) => {
                assert!(index < readable, "{path} must fail");
                assert_eq!(batch.path(), &path);
                assert_eq!(batch.entry_key(), single.entry_key());
                assert_eq!(batch.into_parts(), single.into_parts());
            }
            (Err(batch), Err(single)) => {
                assert!(index >= readable, "{path} must be readable");
                assert_eq!(batch.code(), single.code(), "{path}");
            }
            (Ok(_), Err(error)) | (Err(error), Ok(_)) => panic!("{path} differs: {error}"),
        }
    }
}

#[tokio::test]
async fn cancelled_batch_read_reports_every_path() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("file"), b"content").expect("write");
    let cancel = CancellationToken::new();
    cancel.cancel();
    let paths = [WorkspacePath::parse("file").expect("path")];
    let results = workspace.read_batch(&paths, 0, &cancel).await;
    assert!(matches!(
        results.as_slice(),
        [(_, Err(WorkspaceError::Cancelled))]
    ));
}

#[tokio::test]
async fn read_returns_every_byte_across_read_chunks() {
    let (directory, workspace) = temporary_workspace().await;
    let content = (0..700_001_u32)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(directory.path().join("large"), &content).expect("write");
    let path = WorkspacePath::parse("large").expect("path");
    let (bytes, revision) = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read")
        .into_parts();
    assert!(bytes == content);
    assert_eq!(revision, FileRevision::from_bytes(&content));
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
    if !directory.path().join("hello.txt").exists() {
        report_case_sensitive_skip("alias_key_survives_overwrite");
        return;
    }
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_replacement_never_reports_missing_file() {
    let (directory, workspace) = temporary_workspace().await;
    let parent = WorkspacePath::parse("entities").expect("directory path");
    workspace
        .create_directory(&parent)
        .await
        .expect("create directory");
    let path = WorkspacePath::parse("entities/linxiao.xml").expect("path");
    let alias = WorkspacePath::parse("entities/LINXIAO.xml").expect("alias path");
    let first = b"<entity name=\"first\"/>".as_slice();
    let second = b"<entity name=\"second\"/>".as_slice();
    workspace
        .write(&path, first, WriteMode::CreateNew)
        .await
        .expect("write initial content");
    let case_insensitive = directory.path().join("entities/LINXIAO.xml").exists();
    let cancel = CancellationToken::new();
    let initial = workspace.read(&path, &cancel).await.expect("initial read");
    assert_eq!(initial.path().as_str(), "entities/linxiao.xml");
    let entry_key = initial.entry_key().clone();
    let deadline = Instant::now() + Duration::from_secs(5);
    let writer = tokio::spawn({
        let workspace = workspace.clone();
        let path = path.clone();
        async move {
            let mut writes = 0_u64;
            while Instant::now() < deadline {
                let bytes = if writes.is_multiple_of(2) {
                    second
                } else {
                    first
                };
                workspace
                    .write(&path, bytes, WriteMode::Overwrite { expected: None })
                    .await
                    .expect("replace content");
                writes += 1;
            }
            writes
        }
    });
    let mut readers = Vec::new();
    for _ in 0..3 {
        readers.push(tokio::spawn({
            let workspace = workspace.clone();
            let path = path.clone();
            let alias = alias.clone();
            let entry_key = entry_key.clone();
            async move {
                let cancel = CancellationToken::new();
                let mut reads = 0_u64;
                while Instant::now() < deadline {
                    let requested = if case_insensitive && reads.is_multiple_of(2) {
                        &alias
                    } else {
                        &path
                    };
                    let content = workspace
                        .read(requested, &cancel)
                        .await
                        .expect("read during replacement");
                    assert_eq!(content.path().as_str(), "entities/linxiao.xml");
                    assert_eq!(content.entry_key(), &entry_key);
                    let bytes = content.into_parts().0;
                    assert!(
                        bytes == first || bytes == second,
                        "torn read: {}",
                        String::from_utf8_lossy(&bytes)
                    );
                    reads += 1;
                }
                reads
            }
        }));
    }
    assert!(writer.await.expect("writer task") > 0);
    let mut reads = 0_u64;
    for reader in readers {
        reads += reader.await.expect("reader task");
    }
    assert!(reads > 0);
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
        report_case_sensitive_skip("ambiguous_hard_link_alias_is_rejected");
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
async fn append_revisions_match_the_full_file_sha256() {
    let (directory, workspace) = temporary_workspace().await;
    let disk = directory.path().join("log");
    let path = WorkspacePath::parse("log").expect("path");
    let mut content = b"header\n".to_vec();
    let mut revision = workspace
        .write(&path, &content, WriteMode::CreateNew)
        .await
        .expect("create");
    std::fs::set_permissions(&disk, std::fs::Permissions::from_mode(0o644)).expect("mode");
    for line in ["first\n", "second line\n", "第三行\n"] {
        revision = workspace
            .append_with_options(
                &path,
                line.as_bytes(),
                &revision,
                WriteOptions::default().owner_only(),
            )
            .await
            .expect("append");
        content.extend_from_slice(line.as_bytes());
        let (bytes, read) = workspace
            .read(&path, &CancellationToken::new())
            .await
            .expect("read")
            .into_parts();
        assert_eq!(bytes, content);
        assert_eq!(read, revision);
        assert_eq!(FileRevision::from_bytes(&content), revision);
    }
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
async fn append_conflicts_after_external_changes_without_writing() {
    let (directory, workspace) = temporary_workspace().await;
    let disk = directory.path().join("log");
    let path = WorkspacePath::parse("log").expect("path");
    for external in [
        b"HEADER\nfirst\n".as_slice(),
        b"header\nfirst\nextra\n",
        b"header\n",
    ] {
        std::fs::write(&disk, b"header\n").expect("reset");
        let revision = workspace
            .append_with_options(
                &path,
                b"first\n",
                &FileRevision::from_bytes(b"header\n"),
                WriteOptions::default(),
            )
            .await
            .expect("append");
        tokio::time::sleep(Duration::from_millis(20)).await;
        std::fs::write(&disk, external).expect("external edit");
        assert!(matches!(
            workspace
                .append_with_options(&path, b"second\n", &revision, WriteOptions::default())
                .await,
            Err(WorkspaceError::Conflict)
        ));
        assert_eq!(std::fs::read(&disk).expect("read"), external);
    }
}

#[tokio::test]
async fn append_revisions_follow_full_rewrites_between_appends() {
    let (directory, workspace) = temporary_workspace().await;
    let path = WorkspacePath::parse("log").expect("path");
    let other_root = WorkspaceRoot::open(directory.path()).await.expect("root");
    for writer in [workspace.clone(), Workspace::new(other_root)] {
        std::fs::write(directory.path().join("log"), b"header\n").expect("reset");
        let stale = workspace
            .append_with_options(
                &path,
                b"first\n",
                &FileRevision::from_bytes(b"header\n"),
                WriteOptions::default(),
            )
            .await
            .expect("append");
        let rewritten = writer
            .write(
                &path,
                b"HEADER\nFIRST\n",
                WriteMode::Overwrite {
                    expected: Some(stale.clone()),
                },
            )
            .await
            .expect("rewrite");
        assert!(matches!(
            workspace
                .append_with_options(&path, b"second\n", &stale, WriteOptions::default())
                .await,
            Err(WorkspaceError::Conflict)
        ));
        let revision = workspace
            .append_with_options(&path, b"second\n", &rewritten, WriteOptions::default())
            .await
            .expect("append after rewrite");
        let stored = std::fs::read(directory.path().join("log")).expect("read");
        assert_eq!(stored, b"HEADER\nFIRST\nsecond\n");
        assert_eq!(revision, FileRevision::from_bytes(&stored));
    }
}

#[tokio::test]
async fn append_refuses_links_and_missing_files() {
    let (directory, workspace) = temporary_workspace().await;
    let source = directory.path().join("source");
    std::fs::write(&source, b"one\n").expect("write");
    std::os::unix::fs::symlink("source", directory.path().join("symlink")).expect("symlink");
    let expected = FileRevision::from_bytes(b"one\n");
    let append = |name: &'static str| {
        let workspace = workspace.clone();
        let expected = expected.clone();
        async move {
            let path = WorkspacePath::parse(name).expect("path");
            workspace
                .append_with_options(&path, b"two\n", &expected, WriteOptions::default())
                .await
        }
    };
    assert!(matches!(
        append("symlink").await,
        Err(WorkspaceError::Symlink)
    ));
    assert!(matches!(
        append("missing").await,
        Err(WorkspaceError::Conflict)
    ));
    assert!(!directory.path().join("missing").exists());
    std::fs::hard_link(&source, directory.path().join("linked")).expect("hard link");
    assert!(matches!(
        append("source").await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
    assert_eq!(std::fs::read(source).expect("read"), b"one\n");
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
        report_case_sensitive_skip("ambiguous_alias_is_not_not_found");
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
async fn entry_key_lookup_matches_reads_and_guards_checked_writes() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join("canvas"), b"old").expect("file");
    std::fs::write(directory.path().join("other"), b"old").expect("other file");
    let path = WorkspacePath::parse("canvas").expect("path");
    let other = WorkspacePath::parse("other").expect("other path");
    let key = workspace.entry_key(&path).await.expect("entry key");
    let snapshot = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    assert_eq!(snapshot.entry_key(), &key);
    let root = WorkspacePath::parse("").expect("root path");
    assert!(matches!(
        workspace.entry_key(&root).await,
        Err(WorkspaceError::UnsupportedEntry)
    ));

    let mode = WriteMode::Overwrite {
        expected: Some(FileRevision::from_bytes(b"old")),
    };
    let result = workspace
        .write_checked(&other, b"new", mode.clone(), &key)
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    assert_eq!(
        std::fs::read(directory.path().join("other")).expect("read"),
        b"old"
    );
    workspace
        .write_checked(&path, b"new", mode, &key)
        .await
        .expect("write");

    std::fs::remove_file(directory.path().join("canvas")).expect("remove");
    assert!(matches!(
        workspace.entry_key(&path).await,
        Err(WorkspaceError::NotFound)
    ));
    std::os::unix::fs::symlink(
        directory.path().join("other"),
        directory.path().join("canvas"),
    )
    .expect("symlink");
    assert!(matches!(
        workspace.entry_key(&path).await,
        Err(WorkspaceError::Symlink)
    ));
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

#[test]
fn killed_writer_child() {
    if std::env::var_os(KILL_CHILD).is_none() {
        return;
    }
    let root = std::env::var_os(KILL_ROOT).expect("root");
    let target = std::env::var_os(KILL_TARGET).expect("target");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let root = WorkspaceRoot::open(Path::new(&root)).await.expect("root");
        let workspace = Workspace::new(root);
        let target = target.to_str().expect("target name");
        let path = WorkspacePath::parse(target).expect("path");
        let bytes = vec![KILL_FILL; KILL_WRITE_BYTES];
        workspace
            .write(&path, &bytes, WriteMode::Overwrite { expected: None })
            .await
            .expect("write");
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
}

async fn wait_for_writer(
    child: &mut std::process::Child,
    directory: &Path,
    target: &Path,
) -> Option<PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if let Ok(entries) = std::fs::read_dir(directory) {
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if name.starts_with(".openflow-") && name.ends_with(".tmp") {
                    return Some(entry.path());
                }
            }
        }
        if std::fs::metadata(target).is_ok_and(|metadata| metadata.len() == KILL_WRITE_BYTES as u64)
        {
            return None;
        }
        if child.try_wait().expect("check child").is_some() {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("writer neither created a temporary file nor published the target");
}

#[tokio::test]
async fn killed_writer_leaves_target_intact() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    let workspace = Workspace::new(root);
    let target = directory.path().join("target");
    std::fs::write(&target, b"old").expect("old target");
    let cancel = CancellationToken::new();

    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "files::killed_writer_child", "--nocapture"])
        .env(KILL_CHILD, "1")
        .env(KILL_ROOT, directory.path())
        .env(KILL_TARGET, "target")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("child");
    let temporary = wait_for_writer(&mut child, directory.path(), &target).await;
    if child.try_wait().expect("check child").is_none() {
        child.kill().expect("kill");
    }
    child.wait().expect("wait");
    let temporary_name = temporary
        .as_ref()
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .map(str::to_owned);
    let temporary_existed = temporary.as_ref().is_some_and(|path| path.exists());

    let entries = workspace
        .list(&WorkspacePath::parse("").expect("root"))
        .await
        .expect("list");
    let names = entries
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert!(names.contains(&"target".to_owned()), "{names:?}");
    if let Some(temporary_name) = &temporary_name {
        assert!(!names.contains(temporary_name), "{names:?}");
    }
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with(".openflow-") && name.ends_with(".tmp")),
        "{names:?}"
    );

    let expected = vec![KILL_FILL; KILL_WRITE_BYTES];
    let bytes = workspace
        .read(&WorkspacePath::parse("target").expect("path"), &cancel)
        .await
        .expect("read target")
        .into_parts()
        .0;
    if bytes == expected {
        assert!(!temporary_existed);
    } else {
        assert_eq!(bytes, b"old");
        assert!(temporary_existed);
    }

    let removed = workspace
        .remove_stale_temporaries(Duration::ZERO, &cancel)
        .await
        .expect("cleanup");
    assert_eq!(removed, u64::from(temporary_existed));
    if let Some(temporary) = temporary {
        assert!(!temporary.exists());
    }
    assert_eq!(std::fs::read(&target).expect("target"), bytes);
}

#[tokio::test]
async fn digest_file_reports_blake3_with_stable_metadata() {
    let (_directory, workspace) = temporary_workspace().await;
    let media = WorkspacePath::parse("media").expect("directory");
    workspace
        .create_directory(&media)
        .await
        .expect("create directory");
    let path = WorkspacePath::parse("media/clip.mp4").expect("path");
    let bytes = b"openflow media bytes";
    workspace
        .write(&path, bytes, WriteMode::CreateNew)
        .await
        .expect("write");

    let digest = workspace
        .digest_file(&path, &CancellationToken::new())
        .await
        .expect("digest");

    assert_eq!(digest.path(), &path);
    assert_eq!(digest.blake3(), blake3::hash(bytes).to_hex().as_str());
    assert_eq!(digest.size(), bytes.len() as u64);
    assert_eq!(digest.metadata_before(), digest.metadata_after());
    assert_eq!(digest.metadata_after().size(), bytes.len() as u64);
    assert!(!digest.metadata_after().identity().as_str().is_empty());
}

#[tokio::test]
async fn digest_file_reports_missing_and_symlinked_entries() {
    let (directory, workspace) = temporary_workspace().await;
    let missing = WorkspacePath::parse("missing.mp4").expect("path");
    assert!(matches!(
        workspace
            .digest_file(&missing, &CancellationToken::new())
            .await,
        Err(WorkspaceError::NotFound)
    ));

    let target = directory.path().join("target.mp4");
    std::fs::write(&target, b"bytes").expect("target");
    std::os::unix::fs::symlink(&target, directory.path().join("link.mp4")).expect("symlink");
    let link = WorkspacePath::parse("link.mp4").expect("path");
    assert!(matches!(
        workspace
            .digest_file(&link, &CancellationToken::new())
            .await,
        Err(WorkspaceError::Symlink)
    ));
}

#[tokio::test]
async fn digest_file_honors_cancellation_before_reading() {
    let (_directory, workspace) = temporary_workspace().await;
    let path = WorkspacePath::parse("clip.wav").expect("path");
    workspace
        .write(&path, b"bytes", WriteMode::CreateNew)
        .await
        .expect("write");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        workspace.digest_file(&path, &cancel).await,
        Err(WorkspaceError::Cancelled)
    ));
}

#[tokio::test]
async fn revision_file_matches_the_checked_read_revision() {
    let (_directory, workspace) = temporary_workspace().await;
    let path = WorkspacePath::parse("clip.mp4").expect("path");
    let bytes = vec![4_u8; 2 * 1024 * 1024];
    workspace
        .write(&path, &bytes, WriteMode::CreateNew)
        .await
        .expect("write");
    let content = workspace
        .read(&path, &CancellationToken::new())
        .await
        .expect("read");
    let (_, revision) = content.into_parts();
    assert_eq!(
        workspace
            .revision_file(&path, &CancellationToken::new())
            .await
            .expect("revision"),
        revision
    );
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        workspace.revision_file(&path, &cancel).await,
        Err(WorkspaceError::Cancelled)
    ));
    let missing = WorkspacePath::parse("missing.mp4").expect("path");
    assert!(matches!(
        workspace
            .revision_file(&missing, &CancellationToken::new())
            .await,
        Err(WorkspaceError::NotFound)
    ));
}

#[tokio::test]
async fn checked_digest_streams_the_revision_and_refuses_a_stale_expectation() {
    let (_directory, workspace) = temporary_workspace().await;
    let path = WorkspacePath::parse("clip.mp4").expect("path");
    let bytes = vec![9_u8; 3 * 1024 * 1024];
    workspace
        .write(&path, &bytes, WriteMode::CreateNew)
        .await
        .expect("write");
    let expected = workspace::FileRevision::from_bytes(&bytes);
    let digest = workspace
        .digest_file_checked(&path, Some(&expected), &CancellationToken::new())
        .await
        .expect("checked digest");
    assert_eq!(digest.revision(), Some(&expected));
    assert_eq!(digest.blake3(), blake3::hash(&bytes).to_hex().as_str());
    assert_eq!(digest.size(), bytes.len() as u64);
    let stale = workspace::FileRevision::from_bytes(b"stale");
    assert!(matches!(
        workspace
            .digest_file_checked(&path, Some(&stale), &CancellationToken::new())
            .await,
        Err(WorkspaceError::Conflict)
    ));
    let unchecked = workspace
        .digest_file_checked(&path, None, &CancellationToken::new())
        .await
        .expect("unchecked digest");
    assert_eq!(unchecked.revision(), Some(&expected));
    let missing = WorkspacePath::parse("missing.mp4").expect("path");
    assert!(matches!(
        workspace
            .digest_file_checked(&missing, None, &CancellationToken::new())
            .await,
        Err(WorkspaceError::NotFound)
    ));
}

#[tokio::test]
async fn staged_input_copies_verified_bytes_into_the_private_directory() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    let workspace = Workspace::new(root.clone());
    let private = PrivateTemporaryRoot::open(&root)
        .await
        .expect("private root");
    let staging = private.create_directory("decoder").await.expect("staging");
    let media = WorkspacePath::parse("media").expect("directory");
    workspace
        .create_directory(&media)
        .await
        .expect("create directory");
    let path = WorkspacePath::parse("media/clip.mp4").expect("path");
    let bytes = b"checked media input";
    workspace
        .write(&path, bytes, WriteMode::CreateNew)
        .await
        .expect("write");

    let staged = workspace
        .stage_checked_input(&path, &staging, 1024, &CancellationToken::new())
        .await
        .expect("stage");

    assert!(staged.staged_path().starts_with(staging.path()));
    assert_eq!(
        staged
            .staged_path()
            .file_name()
            .and_then(|name| name.to_str()),
        Some(staged.file_name())
    );
    assert!(
        staged.file_name().ends_with(".mp4"),
        "{}",
        staged.file_name()
    );
    assert_eq!(
        std::fs::read(staged.staged_path()).expect("read staged"),
        bytes
    );
    assert_eq!(staged.digest().path(), &path);
    assert_eq!(
        staged.digest().blake3(),
        blake3::hash(bytes).to_hex().as_str()
    );
    assert_eq!(staged.digest().size(), bytes.len() as u64);
    assert_eq!(
        staged.digest().metadata_before(),
        staged.digest().metadata_after()
    );
}

#[tokio::test]
async fn staged_input_rejects_oversized_and_cancelled_sources_without_artifacts() {
    let directory = tempfile::tempdir().expect("tempdir");
    let root = WorkspaceRoot::open(directory.path()).await.expect("root");
    let workspace = Workspace::new(root.clone());
    let private = PrivateTemporaryRoot::open(&root)
        .await
        .expect("private root");
    let staging = private.create_directory("decoder").await.expect("staging");
    let path = WorkspacePath::parse("clip.wav").expect("path");
    let bytes = b"a longer media input";
    workspace
        .write(&path, bytes, WriteMode::CreateNew)
        .await
        .expect("write");

    assert!(matches!(
        workspace
            .stage_checked_input(&path, &staging, 4, &CancellationToken::new())
            .await,
        Err(WorkspaceError::FileTooLarge)
    ));
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        workspace
            .stage_checked_input(&path, &staging, 1024, &cancel)
            .await,
        Err(WorkspaceError::Cancelled)
    ));
    let missing = WorkspacePath::parse("missing.wav").expect("path");
    assert!(matches!(
        workspace
            .stage_checked_input(&missing, &staging, 1024, &CancellationToken::new())
            .await,
        Err(WorkspaceError::NotFound)
    ));

    let entries = std::fs::read_dir(staging.path())
        .expect("staging listing")
        .count();
    assert_eq!(entries, 1);
}
