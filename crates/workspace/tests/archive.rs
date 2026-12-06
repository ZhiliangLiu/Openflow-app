use std::io::Cursor;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

use types::CancellationToken;
use workspace::ArchiveLimits;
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

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        writer.start_file(*name, options).expect("file");
        writer.write_all(bytes).expect("write");
    }
    writer.finish().expect("finish").into_inner()
}

#[tokio::test]
async fn legacy_archive_is_published_as_a_complete_tree() {
    let (directory, workspace) = temporary_workspace().await;
    workspace
        .create_directory(&path("parent"))
        .await
        .expect("parent");
    let target = path("parent/project");
    let staged = workspace
        .stage_project_archive(
            include_bytes!("fixtures/legacy-project.zip"),
            &target,
            ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("stage");
    let entries = staged.workspace().list(&path("")).await.expect("list");
    assert_eq!(entries.len(), 3);
    staged
        .publish(&CancellationToken::new())
        .await
        .expect("publish");
    assert_eq!(
        std::fs::read(directory.path().join("parent/project/canvas.json")).expect("canvas"),
        br#"{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":1},"unknown":{"keep":1}}"#
    );
    assert_eq!(
        std::fs::read(directory.path().join("parent/project/assets/pixel.bin")).expect("asset"),
        [0, 1, 2, 3]
    );
}

#[tokio::test]
async fn unpacked_files_are_owner_only() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("project");
    let staged = workspace
        .stage_project_archive(
            include_bytes!("fixtures/legacy-project.zip"),
            &target,
            ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("stage");
    staged
        .publish(&CancellationToken::new())
        .await
        .expect("publish");
    assert_eq!(
        std::fs::metadata(directory.path().join("project/canvas.json"))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn publish_rejects_a_replaced_destination_parent() {
    let (directory, workspace) = temporary_workspace().await;
    let parent = path("parent");
    let renamed = path("renamed");
    workspace.create_directory(&parent).await.expect("parent");
    let cancel = CancellationToken::new();
    let staged = workspace
        .stage_project_archive(
            include_bytes!("fixtures/legacy-project.zip"),
            &path("parent/project"),
            ArchiveLimits::default(),
            &cancel,
        )
        .await
        .expect("stage");
    workspace.rename(&parent, &renamed).await.expect("rename");
    workspace
        .create_directory(&parent)
        .await
        .expect("replacement");

    assert!(matches!(
        staged.publish(&cancel).await,
        Err(WorkspaceError::Conflict)
    ));
    assert!(!directory.path().join("parent/project").exists());
    assert!(!directory.path().join("renamed/project").exists());
}

#[tokio::test]
async fn archive_rejects_traversal_links_and_alias_collisions() {
    let (_directory, workspace) = temporary_workspace().await;
    let target = path("project");
    let cancel = CancellationToken::new();
    for name in [
        "../escape",
        "/absolute",
        "a/../../escape",
        "a\\b",
        "CON",
        "a/",
    ] {
        let bytes = archive(&[(name, b"bad")]);
        assert!(
            workspace
                .stage_project_archive(&bytes, &target, ArchiveLimits::default(), &cancel)
                .await
                .is_err(),
            "accepted {name}"
        );
    }

    #[cfg(target_os = "macos")]
    {
        let alias = archive(&[("a.txt", b"one"), ("A.TXT", b"two")]);
        assert!(matches!(
            workspace
                .stage_project_archive(&alias, &target, ArchiveLimits::default(), &cancel)
                .await,
            Err(WorkspaceError::InvalidArchive)
        ));
    }

    let conflict = archive(&[("a/b.txt", b"child"), ("a", b"parent")]);
    assert!(matches!(
        workspace
            .stage_project_archive(&conflict, &target, ArchiveLimits::default(), &cancel)
            .await,
        Err(WorkspaceError::InvalidArchive)
    ));

    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink(
            "link",
            "../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .expect("symlink");
    let symlink = writer.finish().expect("finish").into_inner();
    assert!(matches!(
        workspace
            .stage_project_archive(&symlink, &target, ArchiveLimits::default(), &cancel)
            .await,
        Err(WorkspaceError::InvalidArchive)
    ));
}

#[tokio::test]
async fn archive_counts_actual_bytes() {
    let (_directory, workspace) = temporary_workspace().await;
    let target = path("project");
    let bytes = archive(&[("big.bin", &vec![0_u8; 4096])]);
    let result = workspace
        .stage_project_archive(
            &bytes,
            &target,
            ArchiveLimits::new(1024 * 1024, 1024, 100),
            &CancellationToken::new(),
        )
        .await;
    match result {
        Err(WorkspaceError::ArchiveLimit) => {}
        Err(error) => panic!("unexpected archive error: {error:?}"),
        Ok(_) => panic!("archive unexpectedly staged"),
    }
}

#[tokio::test]
async fn discard_cancel_and_conflict_keep_target_intact() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("project");
    let staged = workspace
        .stage_project_archive(
            include_bytes!("fixtures/legacy-project.zip"),
            &target,
            ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("stage");
    std::fs::create_dir(directory.path().join("project")).expect("target");
    std::fs::write(directory.path().join("project/keep"), b"keep").expect("write");
    assert!(matches!(
        staged.publish(&CancellationToken::new()).await,
        Err(WorkspaceError::AlreadyExists)
    ));
    assert_eq!(
        std::fs::read(directory.path().join("project/keep")).expect("read"),
        b"keep"
    );

    let other = path("other");
    let staged = workspace
        .stage_project_archive(
            include_bytes!("fixtures/legacy-project.zip"),
            &other,
            ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .await
        .expect("stage");
    staged.discard().await.expect("discard");
    assert!(!directory.path().join("other").exists());
    assert_eq!(
        std::fs::read(directory.path().join("project/keep")).expect("read"),
        b"keep"
    );

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        workspace
            .stage_project_archive(
                include_bytes!("fixtures/legacy-project.zip"),
                &path("cancelled"),
                ArchiveLimits::default(),
                &cancelled
            )
            .await,
        Err(WorkspaceError::Cancelled)
    ));
    assert!(!directory.path().join("cancelled").exists());
}
