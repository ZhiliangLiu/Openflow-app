use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::os::unix::fs::symlink;
use std::time::Duration;
use std::time::SystemTime;

use types::CancellationToken;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;
use workspace::WriteMode;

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

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

const TEMP_FILE: &str = ".openflow-01234567-89ab-cdef-0123-456789abcdef.tmp";
const TEMP_STAGE: &str = ".openflow-01234567-89ab-cdef-0123-456789abcdef.stage";
const OLD_TEMP: &str = ".write-01234567-89ab-cdef-0123-456789abcdef.tmp";

fn set_old(path: &std::path::Path) {
    let file = std::fs::File::open(path).expect("open for times");
    file.set_times(
        std::fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(86_400 * 2)),
    )
    .expect("set times");
}

#[tokio::test]
async fn list_hides_temporary_names() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::write(directory.path().join(TEMP_FILE), b"temp").expect("temp");
    std::fs::create_dir(directory.path().join(TEMP_STAGE)).expect("stage");
    std::fs::write(directory.path().join(OLD_TEMP), b"old").expect("old");
    std::fs::write(directory.path().join(".openflow-not-a-uuid.tmp"), b"bad").expect("bad");
    std::fs::write(directory.path().join("visible"), b"visible").expect("visible");

    let entries = workspace.list(&path("")).await.expect("list");
    let names = entries
        .iter()
        .map(|entry| entry.path().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(names, [".openflow-not-a-uuid.tmp", "visible"]);
}

#[tokio::test]
async fn copy_skips_temporary_names() {
    let (directory, workspace) = temporary_workspace().await;
    std::fs::create_dir(directory.path().join("source")).expect("source");
    std::fs::write(directory.path().join("source/visible"), b"visible").expect("visible");
    std::fs::write(directory.path().join("source").join(TEMP_FILE), b"temp").expect("temp");
    std::fs::create_dir(directory.path().join("source").join(TEMP_STAGE)).expect("stage");
    std::fs::write(
        directory.path().join("source/.openflow-not-a-uuid.tmp"),
        b"bad",
    )
    .expect("bad");

    workspace
        .copy(&path("source"), &path("target"))
        .await
        .expect("copy");
    let copied_visible = directory.path().join("target/visible");
    assert!(copied_visible.is_file());
    #[cfg(unix)]
    assert_eq!(
        std::fs::metadata(&copied_visible)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(
        directory
            .path()
            .join("target/.openflow-not-a-uuid.tmp")
            .is_file()
    );
    assert!(!directory.path().join("target").join(TEMP_FILE).exists());
    assert!(!directory.path().join("target").join(TEMP_STAGE).exists());
}

#[tokio::test]
async fn stale_temporaries_older_than_threshold_are_removed() {
    let (directory, workspace) = temporary_workspace().await;
    let temp = directory.path().join(TEMP_FILE);
    std::fs::write(&temp, b"temp").expect("temp");
    set_old(&temp);
    let stage = directory.path().join(TEMP_STAGE);
    std::fs::create_dir(&stage).expect("stage");
    let outside = tempfile::tempdir().expect("outside");
    symlink(outside.path(), stage.join("link")).expect("link");
    set_old(&stage);

    let removed = workspace
        .remove_stale_temporaries(Duration::from_secs(86_400), &CancellationToken::new())
        .await
        .expect("cleanup");
    assert_eq!(removed, 2);
    assert!(!temp.exists());
    assert!(!stage.exists());
    assert!(outside.path().is_dir());
}

#[tokio::test]
async fn stale_cleanup_does_not_follow_symlinks_inside_stage_directory() {
    let (directory, workspace) = temporary_workspace().await;
    let stage = directory.path().join(TEMP_STAGE);
    std::fs::create_dir(&stage).expect("stage");
    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("keep"), b"keep").expect("keep");
    symlink(outside.path(), stage.join("link")).expect("link");
    set_old(&stage);
    let removed = workspace
        .remove_stale_temporaries(Duration::ZERO, &CancellationToken::new())
        .await
        .expect("cleanup");
    assert_eq!(removed, 1);
    assert_eq!(
        std::fs::read(outside.path().join("keep")).expect("outside content"),
        b"keep"
    );
}

#[tokio::test]
async fn stale_temporaries_newer_than_threshold_are_kept() {
    let (directory, workspace) = temporary_workspace().await;
    let temp = directory.path().join(TEMP_FILE);
    std::fs::write(&temp, b"temp").expect("temp");
    let removed = workspace
        .remove_stale_temporaries(Duration::from_secs(86_400), &CancellationToken::new())
        .await
        .expect("cleanup");
    assert_eq!(removed, 0);
    assert!(temp.exists());
}

#[tokio::test]
async fn names_with_openflow_prefix_but_bad_uuid_are_kept() {
    let (directory, workspace) = temporary_workspace().await;
    let path = directory.path().join(".openflow-not-a-uuid.tmp");
    std::fs::write(&path, b"keep").expect("bad");
    let removed = workspace
        .remove_stale_temporaries(Duration::ZERO, &CancellationToken::new())
        .await
        .expect("cleanup");
    assert_eq!(removed, 0);
    assert!(path.exists());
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
        report_case_sensitive_skip("copy_rejects_destination_under_case_alias");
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
    let imported_disk = directory.path().join("assets/image.bin");
    assert_eq!(std::fs::read(&imported_disk).expect("read"), b"image");
    #[cfg(unix)]
    assert_eq!(
        std::fs::metadata(&imported_disk)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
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
async fn import_external_with_revision_hashes_the_copied_bytes() {
    let (_directory, workspace) = temporary_workspace().await;
    workspace
        .create_directory(&path("assets"))
        .await
        .expect("assets");
    let source_directory = tempfile::tempdir().expect("source");
    let source = source_directory.path().join("image.bin");
    std::fs::write(&source, b"image").expect("source");
    let imported = workspace
        .import_external_with_revision(
            &source,
            &path("assets/image.bin"),
            &CancellationToken::new(),
        )
        .await
        .expect("import");
    assert_eq!(imported.info().size(), 5);
    assert_eq!(
        imported.revision(),
        &workspace::FileRevision::from_bytes(b"image")
    );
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
async fn trusted_import_limit_accepts_larger_sources_and_caps_itself() {
    let (_directory, workspace) = temporary_workspace().await;
    workspace
        .create_directory(&path("assets"))
        .await
        .expect("assets");
    let source_directory = tempfile::tempdir().expect("source");
    let source = source_directory.path().join("large.bin");
    let file = std::fs::File::create(&source).expect("create");
    file.set_len(100 * 1024 * 1024 + 1).expect("size");
    drop(file);
    let imported = workspace
        .import_external_with_limit(
            &source,
            &path("assets/large.bin"),
            workspace::MAX_TRUSTED_IMPORT_BYTES,
            &CancellationToken::new(),
        )
        .await
        .expect("trusted import");
    assert_eq!(imported.info().size(), 100 * 1024 * 1024 + 1);
    assert!(matches!(
        workspace
            .import_external_with_limit(
                &source,
                &path("assets/over-cap.bin"),
                workspace::MAX_TRUSTED_IMPORT_BYTES + 1,
                &CancellationToken::new()
            )
            .await,
        Err(WorkspaceError::FileTooLarge)
    ));
    assert!(matches!(
        workspace
            .import_external_with_limit(
                &source,
                &path("assets/zero-cap.bin"),
                0,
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

#[cfg(unix)]
#[tokio::test]
async fn copy_import_and_overwrite_publish_owner_only_mode() {
    let (directory, workspace) = temporary_workspace().await;
    let source_disk = directory.path().join("source.txt");
    std::fs::write(&source_disk, b"source").expect("source");
    std::fs::set_permissions(&source_disk, std::fs::Permissions::from_mode(0o644))
        .expect("source mode");

    workspace
        .copy(&path("source.txt"), &path("copied.txt"))
        .await
        .expect("copy");
    assert_eq!(
        std::fs::metadata(directory.path().join("copied.txt"))
            .expect("copied metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    workspace
        .create_directory(&path("assets"))
        .await
        .expect("assets");
    let external_directory = tempfile::tempdir().expect("external");
    let external_source = external_directory.path().join("asset.bin");
    std::fs::write(&external_source, b"external").expect("external write");
    std::fs::set_permissions(&external_source, std::fs::Permissions::from_mode(0o644))
        .expect("external mode");
    workspace
        .import_external(
            &external_source,
            &path("assets/asset.bin"),
            &CancellationToken::new(),
        )
        .await
        .expect("import");
    assert_eq!(
        std::fs::metadata(directory.path().join("assets/asset.bin"))
            .expect("imported metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let overwrite_disk = directory.path().join("overwrite.txt");
    std::fs::write(&overwrite_disk, b"old").expect("old");
    std::fs::set_permissions(&overwrite_disk, std::fs::Permissions::from_mode(0o644))
        .expect("overwrite mode");
    workspace
        .write(
            &path("overwrite.txt"),
            b"new",
            WriteMode::Overwrite { expected: None },
        )
        .await
        .expect("overwrite");
    assert_eq!(
        std::fs::metadata(&overwrite_disk)
            .expect("overwritten metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}
