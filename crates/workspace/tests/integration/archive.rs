use std::io::Cursor;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::fs::symlink;

use sha2::Digest;
use sha2::Sha256;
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

#[cfg(target_os = "macos")]
fn report_case_sensitive_skip(test: &str) {
    writeln!(
        std::io::stderr(),
        "{test} skipped: filesystem is case-sensitive"
    )
    .expect("report skipped test");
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

fn archive_with_directories(entries: &[(&str, &[u8])], directories: &[&str]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for directory in directories {
        writer
            .add_directory(*directory, options)
            .expect("directory");
    }
    for (name, bytes) in entries {
        writer.start_file(*name, options).expect("file");
        writer.write_all(bytes).expect("write");
    }
    writer.finish().expect("finish").into_inner()
}

fn mode_of(base: &std::path::Path, relative: &str) -> u32 {
    std::fs::metadata(base.join(relative))
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

fn digest_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn relative_entries(base: &std::path::Path) -> Vec<String> {
    let mut entries = Vec::new();
    let mut pending = vec![base.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("read directory") {
            let entry = entry.expect("directory entry");
            let path = entry.path();
            let relative = path
                .strip_prefix(base)
                .expect("relative path")
                .to_str()
                .expect("utf-8 path")
                .to_owned();
            if entry.file_type().expect("entry type").is_dir() {
                entries.push(format!("{relative}/"));
                pending.push(path);
            } else {
                entries.push(relative);
            }
        }
    }
    entries.sort();
    entries
}

async fn published_executable(
    workspace: &Workspace,
    directory: &std::path::Path,
    target: &WorkspacePath,
    bytes: &[u8],
    executable: &[WorkspacePath],
) {
    let staged = workspace
        .stage_executable_archive(
            bytes,
            target,
            ArchiveLimits::default(),
            executable,
            &CancellationToken::new(),
        )
        .await
        .expect("stage");
    staged
        .publish(&CancellationToken::new())
        .await
        .expect("publish");
    assert!(directory.join(target.as_str()).is_dir());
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
            include_bytes!("../fixtures/legacy-project.zip"),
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
async fn written_project_archive_unpacks_byte_for_byte() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("written");
    let staged = workspace
        .stage_project_archive(
            include_bytes!("../fixtures/legacy-project-written.zip"),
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
    let base = directory.path().join("written");
    for (relative, size, sha256) in [
        (
            "canvas.json",
            214,
            "d160cb9d20efddd72a7c61e8b432789d1ca6018886e3d0df7a87ff9a31caa901",
        ),
        (
            "剧集/第一幕-草稿.json",
            105,
            "0a152e292e2639dec56b0c179a79a14b2527fffcdf4ebbde83c7692b653327f6",
        ),
        (
            "assets/像素-草稿.bin",
            4,
            "054edec1d0211f624fed0cbca9d4f9400b0e491c43742af2c5b0abebf0c990d8",
        ),
        (
            "assets/大型素材.bin",
            22020103,
            "833a26aa469b8e909f6cab0f981cb582187b1759ca3b8a253e56f3cf586695af",
        ),
        (
            "notes.txt",
            14,
            "c6fb5e9d37270a4041c221e24006f36c1f3be962e60248ab79b87277aefd741a",
        ),
    ] {
        let bytes = std::fs::read(base.join(relative)).expect("read file");
        assert_eq!(bytes.len(), size, "{relative}");
        assert_eq!(digest_hex(&bytes), sha256, "{relative}");
    }
    assert!(base.join("assets/empty").is_dir());
    assert_eq!(
        relative_entries(&base),
        [
            "assets/",
            "assets/empty/",
            "assets/像素-草稿.bin",
            "assets/大型素材.bin",
            "canvas.json",
            "notes.txt",
            "剧集/",
            "剧集/第一幕-草稿.json",
        ]
    );
}

#[tokio::test]
async fn unpacked_files_are_owner_only() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("project");
    let staged = workspace
        .stage_project_archive(
            include_bytes!("../fixtures/legacy-project.zip"),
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
            include_bytes!("../fixtures/legacy-project.zip"),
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
        let directory = _directory.path();
        std::fs::write(directory.join("case-probe"), b"probe").expect("case probe");
        let alias = archive(&[("a.txt", b"one"), ("A.TXT", b"two")]);
        let staged = workspace
            .stage_project_archive(&alias, &target, ArchiveLimits::default(), &cancel)
            .await;
        if directory.join("CASE-PROBE").exists() {
            assert!(matches!(staged, Err(WorkspaceError::InvalidArchive)));
        } else {
            report_case_sensitive_skip("archive_rejects_traversal_links_and_alias_collisions");
            staged
                .expect("distinct names stage on case-sensitive filesystem")
                .discard()
                .await
                .expect("discard");
        }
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
async fn archive_rejects_journal_entries_and_openflow_targets() {
    let (_directory, workspace) = temporary_workspace().await;
    let cancel = CancellationToken::new();
    let bytes = archive(&[(
        ".openflow/journal/11111111-1111-4111-8111-111111111111/commit",
        b"commit",
    )]);
    let result = workspace
        .stage_project_archive(&bytes, &path("project"), ArchiveLimits::default(), &cancel)
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidArchive)));
    let bytes = archive(&[("canvas.json", b"{}")]);
    let result = workspace
        .stage_project_archive(
            &bytes,
            &path(".openflow"),
            ArchiveLimits::default(),
            &cancel,
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Protected)));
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
            include_bytes!("../fixtures/legacy-project.zip"),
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
            include_bytes!("../fixtures/legacy-project.zip"),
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
                include_bytes!("../fixtures/legacy-project.zip"),
                &path("cancelled"),
                ArchiveLimits::default(),
                &cancelled
            )
            .await,
        Err(WorkspaceError::Cancelled)
    ));
    assert!(!directory.path().join("cancelled").exists());
}

#[tokio::test]
async fn executable_archive_sets_expected_modes() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive_with_directories(
        &[
            ("bin/tool", b"tool"),
            ("lib/data.bin", b"data"),
            ("README.md", b"readme"),
        ],
        &["lib/"],
    );
    published_executable(
        &workspace,
        directory.path(),
        &target,
        &bytes,
        &[path("bin/tool")],
    )
    .await;
    for (relative, expected) in [
        ("package", 0o700),
        ("package/bin", 0o700),
        ("package/lib", 0o700),
        ("package/bin/tool", 0o700),
        ("package/lib/data.bin", 0o600),
        ("package/README.md", 0o600),
    ] {
        assert_eq!(mode_of(directory.path(), relative), expected, "{relative}");
    }
}

#[tokio::test]
async fn executable_entry_missing_from_archive_is_rejected() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let result = workspace
        .stage_executable_archive(
            &archive(&[("tool", b"tool")]),
            &target,
            ArchiveLimits::default(),
            &[path("missing")],
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidPath)));
    assert!(!directory.path().join("package").exists());
}

#[tokio::test]
async fn executable_entry_that_is_directory_is_rejected() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let result = workspace
        .stage_executable_archive(
            &archive_with_directories(&[], &["bin/"]),
            &target,
            ArchiveLimits::default(),
            &[path("bin")],
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::UnsupportedEntry)));
    assert!(!directory.path().join("package").exists());
}

#[tokio::test]
async fn executable_entry_that_is_symlink_is_rejected() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink(
            "tool",
            "../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .expect("symlink");
    let bytes = writer.finish().expect("finish").into_inner();
    let result = workspace
        .stage_executable_archive(
            &bytes,
            &target,
            ArchiveLimits::default(),
            &[path("tool")],
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::UnsupportedEntry)));
    assert!(!directory.path().join("package").exists());
}

#[tokio::test]
async fn case_duplicate_executable_entries_are_rejected() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let result = workspace
        .stage_executable_archive(
            &archive(&[("tool", b"tool")]),
            &target,
            ArchiveLimits::default(),
            &[path("tool"), path("TOOL")],
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidPath)));
    assert!(!directory.path().join("package").exists());

    let result = workspace
        .stage_executable_archive(
            &archive(&[("a.txt", b"one"), ("A.TXT", b"two")]),
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidArchive)));
    assert!(!directory.path().join("package").exists());
}

#[tokio::test]
async fn inspect_reports_sorted_digests_and_executable_bits() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive_with_directories(
        &[
            ("b.bin", b"bravo"),
            ("a.bin", b"alpha"),
            ("bin/tool", b"tool"),
        ],
        &[],
    );
    published_executable(
        &workspace,
        directory.path(),
        &target,
        &bytes,
        &[path("bin/tool")],
    )
    .await;
    let inspection = workspace
        .inspect_executable_archive(
            &target,
            ArchiveLimits::default(),
            &[path("bin/tool")],
            &CancellationToken::new(),
        )
        .await
        .expect("inspect");
    let entries = inspection.entries();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.path().as_str())
            .collect::<Vec<_>>(),
        ["a.bin", "b.bin", "bin/tool"]
    );
    for (entry, content, executable) in [
        (&entries[0], b"alpha".as_slice(), false),
        (&entries[1], b"bravo".as_slice(), false),
        (&entries[2], b"tool".as_slice(), true),
    ] {
        let expected: [u8; 32] = Sha256::digest(content).into();
        assert_eq!(entry.sha256(), &expected);
        assert_eq!(entry.executable(), executable);
    }
    assert!(!inspection.identity().as_str().is_empty());
}

#[tokio::test]
async fn executable_bit_comes_only_from_whitelist() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o755);
    writer.start_file("tool", options).expect("file");
    writer.write_all(b"tool").expect("write");
    let bytes = writer.finish().expect("finish").into_inner();
    published_executable(&workspace, directory.path(), &target, &bytes, &[]).await;
    assert_eq!(mode_of(directory.path(), "package/tool"), 0o600);
    let inspection = workspace
        .inspect_executable_archive(
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await
        .expect("inspect");
    assert_eq!(inspection.entries().len(), 1);
    assert!(!inspection.entries()[0].executable());
}

#[tokio::test]
async fn inspect_enforces_limits() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive(&[("tool", b"tool")]);
    published_executable(&workspace, directory.path(), &target, &bytes, &[]).await;
    for limits in [
        ArchiveLimits::new(1024 * 1024, 1, 100),
        ArchiveLimits::new(1024 * 1024, 1024, 0),
    ] {
        assert!(matches!(
            workspace
                .inspect_executable_archive(&target, limits, &[], &CancellationToken::new())
                .await,
            Err(WorkspaceError::ArchiveLimit)
        ));
    }
}

#[tokio::test]
async fn inspect_detects_replaced_file_content() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive(&[("tool", b"original")]);
    published_executable(&workspace, directory.path(), &target, &bytes, &[]).await;
    let first = workspace
        .inspect_executable_archive(
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await
        .expect("inspect");
    std::fs::write(directory.path().join("package/tool"), b"replaced").expect("write");
    let second = workspace
        .inspect_executable_archive(
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await
        .expect("inspect");
    assert_eq!(first.entries().len(), 1);
    assert_eq!(second.entries().len(), 1);
    assert_ne!(first.entries()[0].sha256(), second.entries()[0].sha256());
}

#[tokio::test]
async fn inspect_detects_changed_directory_identity() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive(&[("tool", b"tool")]);
    published_executable(&workspace, directory.path(), &target, &bytes, &[]).await;
    let first = workspace
        .inspect_executable_archive(
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await
        .expect("inspect");
    let replaced = directory.path().join("package");
    workspace
        .prepare_deletion_expecting(&target, true, first.identity())
        .await
        .expect("identity matches");
    let replacement = directory.path().join("replacement");
    std::fs::create_dir(&replacement).expect("replacement");
    std::fs::set_permissions(&replacement, std::fs::Permissions::from_mode(0o700))
        .expect("permissions");
    std::fs::remove_dir_all(&replaced).expect("remove");
    std::fs::rename(&replacement, &replaced).expect("rename");
    let second = workspace
        .inspect_executable_archive(
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await
        .expect("inspect");
    assert_ne!(first.identity(), second.identity());
    assert!(matches!(
        workspace
            .prepare_deletion_expecting(&target, true, first.identity())
            .await,
        Err(WorkspaceError::Conflict)
    ));
}

#[tokio::test]
async fn inspect_rejects_symlink_and_bad_mode() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive(&[("tool", b"tool")]);
    published_executable(&workspace, directory.path(), &target, &bytes, &[]).await;
    let installed = directory.path().join("package");
    symlink("tool", installed.join("link")).expect("symlink");
    assert!(matches!(
        workspace
            .inspect_executable_archive(
                &target,
                ArchiveLimits::default(),
                &[],
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::Symlink)
    ));
    std::fs::remove_file(installed.join("link")).expect("remove link");
    std::fs::set_permissions(
        installed.join("tool"),
        std::fs::Permissions::from_mode(0o644),
    )
    .expect("permissions");
    assert!(matches!(
        workspace
            .inspect_executable_archive(
                &target,
                ArchiveLimits::default(),
                &[],
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
    std::fs::set_permissions(
        installed.join("tool"),
        std::fs::Permissions::from_mode(0o600),
    )
    .expect("permissions");
    std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o755))
        .expect("permissions");
    assert!(matches!(
        workspace
            .inspect_executable_archive(
                &target,
                ArchiveLimits::default(),
                &[],
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
}

#[tokio::test]
async fn stage_cancel_leaves_no_target() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let result = workspace
        .stage_executable_archive(
            &archive(&[("tool", b"tool")]),
            &target,
            ArchiveLimits::default(),
            &[path("tool")],
            &cancelled,
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Cancelled)));
    assert!(!directory.path().join("package").exists());
}

#[tokio::test]
async fn inspect_verifies_exact_mode_against_executable_whitelist() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let bytes = archive(&[("bin/tool", b"tool"), ("data.bin", b"data")]);
    published_executable(
        &workspace,
        directory.path(),
        &target,
        &bytes,
        &[path("bin/tool")],
    )
    .await;
    let installed = directory.path().join("package");

    std::fs::set_permissions(
        installed.join("data.bin"),
        std::fs::Permissions::from_mode(0o700),
    )
    .expect("chmod non-whitelisted to 0700");
    assert!(matches!(
        workspace
            .inspect_executable_archive(
                &target,
                ArchiveLimits::default(),
                &[path("bin/tool")],
                &CancellationToken::new(),
            )
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));

    std::fs::set_permissions(
        installed.join("data.bin"),
        std::fs::Permissions::from_mode(0o600),
    )
    .expect("restore data.bin");
    std::fs::set_permissions(
        installed.join("bin/tool"),
        std::fs::Permissions::from_mode(0o600),
    )
    .expect("chmod whitelisted to 0600");
    assert!(matches!(
        workspace
            .inspect_executable_archive(
                &target,
                ArchiveLimits::default(),
                &[path("bin/tool")],
                &CancellationToken::new(),
            )
            .await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
}

#[tokio::test]
async fn case_collision_in_implicit_parent_directories_is_rejected() {
    let (directory, workspace) = temporary_workspace().await;
    let target = path("package");
    let result = workspace
        .stage_executable_archive(
            &archive(&[("Bin/a", b"one"), ("bin/b", b"two")]),
            &target,
            ArchiveLimits::default(),
            &[],
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidArchive)));
    assert!(!directory.path().join("package").exists());
}
