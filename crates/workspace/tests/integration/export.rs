use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use types::CancellationToken;
use workspace::ArchiveProgress;
use workspace::ArchiveProgressSink;
use workspace::ExportOptions;
use workspace::ExportSummary;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;

const FILE_NAME: &str = "export.zip";

struct Fixture {
    directory: tempfile::TempDir,
    project: PathBuf,
    workspace: Workspace,
    destination: WorkspaceRoot,
}

async fn fixture() -> Fixture {
    let directory = tempfile::tempdir().expect("tempdir");
    let project = directory.path().join("project");
    std::fs::create_dir(&project).expect("project");
    let destination = WorkspaceRoot::open(directory.path())
        .await
        .expect("destination");
    let root = WorkspaceRoot::open(&project).await.expect("project root");
    Fixture {
        directory,
        project,
        workspace: Workspace::new(root),
        destination,
    }
}

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("path")
}

async fn export(
    fixture: &Fixture,
    options: ExportOptions,
) -> Result<ExportSummary, WorkspaceError> {
    fixture
        .workspace
        .export_project_archive(
            &fixture.destination,
            &path(FILE_NAME),
            options,
            &CancellationToken::new(),
        )
        .await
}

fn leftover_temporaries(fixture: &Fixture) -> Vec<String> {
    std::fs::read_dir(fixture.directory.path())
        .expect("list")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".openflow-"))
        .collect()
}

#[tokio::test]
async fn exported_archive_round_trips_project_bytes() {
    let fixture = fixture().await;
    let canvas = br#"{"openflowCanvas":true,"nodes":[],"edges":[]}"#;
    std::fs::write(fixture.project.join("canvas.json"), canvas).expect("canvas");
    std::fs::create_dir(fixture.project.join("assets")).expect("assets");
    std::fs::write(fixture.project.join("assets/pixel.bin"), [0_u8, 1, 2, 3]).expect("pixel");
    std::fs::write(fixture.project.join("画布.json"), b"unicode").expect("unicode");
    std::fs::create_dir(fixture.project.join("empty")).expect("empty");

    let summary = export(&fixture, ExportOptions::new())
        .await
        .expect("export");
    let target = fixture.directory.path().join(FILE_NAME);
    assert_eq!(summary.entries(), 5);
    assert_eq!(summary.bytes(), (canvas.len() + 4 + 7) as u64);
    assert_eq!(
        summary.archive_bytes(),
        std::fs::metadata(&target).expect("metadata").len()
    );

    let mut archive =
        zip::ZipArchive::new(std::fs::File::open(&target).expect("open")).expect("archive");
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).expect("entry");
        names.push(entry.name().expect("name").into_owned());
    }
    names.sort();
    assert_eq!(
        names,
        vec![
            "assets/".to_owned(),
            "assets/pixel.bin".to_owned(),
            "canvas.json".to_owned(),
            "empty/".to_owned(),
            "画布.json".to_owned(),
        ]
    );
    let mut pixel = Vec::new();
    archive
        .by_name("assets/pixel.bin")
        .expect("pixel entry")
        .read_to_end(&mut pixel)
        .expect("read pixel");
    assert_eq!(pixel, [0, 1, 2, 3]);
    let mut read_canvas = Vec::new();
    archive
        .by_name("canvas.json")
        .expect("canvas entry")
        .read_to_end(&mut read_canvas)
        .expect("read canvas");
    assert_eq!(read_canvas, canvas);
}

#[tokio::test]
async fn exported_archive_uses_default_new_file_mode() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("file"), b"data").expect("file");
    std::fs::write(fixture.directory.path().join("reference"), b"reference").expect("reference");
    export(&fixture, ExportOptions::new())
        .await
        .expect("export");
    let target_mode = std::fs::metadata(fixture.directory.path().join(FILE_NAME))
        .expect("target metadata")
        .permissions()
        .mode()
        & 0o777;
    let reference_mode = std::fs::metadata(fixture.directory.path().join("reference"))
        .expect("reference metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(target_mode, reference_mode);
}

#[tokio::test]
async fn export_rejects_entry_count_over_limit() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("a"), b"a").expect("a");
    std::fs::write(fixture.project.join("b"), b"b").expect("b");
    let result = export(&fixture, ExportOptions::new().with_limits(1024 * 1024, 1)).await;
    assert!(matches!(result, Err(WorkspaceError::ArchiveLimit)));
    assert!(!fixture.directory.path().join(FILE_NAME).exists());
}

#[tokio::test]
async fn export_rejects_byte_total_over_limit() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("big"), vec![0_u8; 4096]).expect("big");
    let result = export(&fixture, ExportOptions::new().with_limits(1024, 100)).await;
    assert!(matches!(result, Err(WorkspaceError::ArchiveLimit)));
    assert!(!fixture.directory.path().join(FILE_NAME).exists());
    assert!(leftover_temporaries(&fixture).is_empty());
}

#[tokio::test]
async fn export_rejects_backslash_and_colon_names() {
    for name in ["back\\slash", "co:lon"] {
        let fixture = fixture().await;
        std::fs::write(fixture.project.join(name), b"bad").expect("file");
        let result = export(&fixture, ExportOptions::new()).await;
        assert!(
            matches!(result, Err(WorkspaceError::InvalidPath)),
            "accepted {name}"
        );
        assert!(!fixture.directory.path().join(FILE_NAME).exists());
    }
}

#[tokio::test]
async fn export_rejects_symlink_and_special_files() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("target"), b"value").expect("target");
    std::os::unix::fs::symlink("target", fixture.project.join("link")).expect("symlink");
    assert!(matches!(
        export(&fixture, ExportOptions::new()).await,
        Err(WorkspaceError::Symlink)
    ));
    std::fs::remove_file(fixture.project.join("link")).expect("remove link");

    let listener =
        std::os::unix::net::UnixListener::bind(fixture.project.join("socket")).expect("socket");
    drop(listener);
    assert!(matches!(
        export(&fixture, ExportOptions::new()).await,
        Err(WorkspaceError::UnsupportedEntry)
    ));
    assert!(!fixture.directory.path().join(FILE_NAME).exists());
}

#[tokio::test]
async fn export_rejects_file_replaced_after_enumeration() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("a.txt"), b"a").expect("a");
    std::fs::write(fixture.project.join("b.txt"), b"b").expect("b");
    let replacement_a = fixture.directory.path().join("a.replacement");
    let replacement_b = fixture.directory.path().join("b.replacement");
    std::fs::write(&replacement_a, b"replaced a").expect("replacement a");
    std::fs::write(&replacement_b, b"replaced b").expect("replacement b");
    let project = fixture.project.clone();
    let replaced = Arc::new(AtomicBool::new(false));
    let flag = replaced.clone();
    let sink: ArchiveProgressSink = Arc::new(move |progress| {
        if progress.entries() >= 1 && !flag.swap(true, Ordering::SeqCst) {
            std::fs::rename(&replacement_a, project.join("a.txt")).expect("replace a");
            std::fs::rename(&replacement_b, project.join("b.txt")).expect("replace b");
        }
    });
    let result = fixture
        .workspace
        .export_project_archive(
            &fixture.destination,
            &path(FILE_NAME),
            ExportOptions::new().with_progress(sink),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Conflict)));
    assert!(!fixture.directory.path().join(FILE_NAME).exists());
    assert!(leftover_temporaries(&fixture).is_empty());
}

#[tokio::test]
async fn export_rejects_destination_inside_project() {
    let fixture = fixture().await;
    std::fs::create_dir(fixture.project.join("out")).expect("out");
    let inside_path = fixture.project.join("out");
    let inside = WorkspaceRoot::open(&inside_path).await.expect("inside");
    let result = fixture
        .workspace
        .export_project_archive(
            &inside,
            &path(FILE_NAME),
            ExportOptions::new(),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidPath)));

    let equal = WorkspaceRoot::open(&fixture.project).await.expect("equal");
    let result = fixture
        .workspace
        .export_project_archive(
            &equal,
            &path(FILE_NAME),
            ExportOptions::new(),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::InvalidPath)));
}

#[tokio::test]
async fn export_cancel_leaves_no_target() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("a"), b"a").expect("a");
    std::fs::write(fixture.project.join("b"), b"b").expect("b");
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let sink: ArchiveProgressSink = Arc::new(move |progress| {
        if progress.entries() >= 1 {
            token.cancel();
        }
    });
    let result = fixture
        .workspace
        .export_project_archive(
            &fixture.destination,
            &path(FILE_NAME),
            ExportOptions::new().with_progress(sink),
            &cancel,
        )
        .await;
    assert!(matches!(result, Err(WorkspaceError::Cancelled)));
    assert!(!fixture.directory.path().join(FILE_NAME).exists());
    assert!(leftover_temporaries(&fixture).is_empty());
}

#[tokio::test]
async fn export_existing_target_requires_overwrite() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("a"), b"a").expect("a");
    let target = fixture.directory.path().join(FILE_NAME);
    std::fs::write(&target, b"keep").expect("existing target");
    assert!(matches!(
        export(&fixture, ExportOptions::new()).await,
        Err(WorkspaceError::AlreadyExists)
    ));
    assert_eq!(std::fs::read(&target).expect("read target"), b"keep");
    assert!(leftover_temporaries(&fixture).is_empty());

    export(&fixture, ExportOptions::new().with_overwrite(true))
        .await
        .expect("overwrite");
    let archive =
        zip::ZipArchive::new(std::fs::File::open(&target).expect("open")).expect("archive");
    assert_eq!(archive.len(), 1);
}

#[tokio::test]
async fn export_skips_temporary_names() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("visible.txt"), b"visible").expect("visible");
    std::fs::write(
        fixture
            .project
            .join(".openflow-00000000-0000-0000-0000-000000000000.tmp"),
        b"temporary",
    )
    .expect("temporary");
    let staging = fixture
        .project
        .join(".openflow-11111111-1111-1111-1111-111111111111.stage");
    std::fs::create_dir(&staging).expect("staging");
    std::fs::write(staging.join("hidden"), b"hidden").expect("hidden");
    std::fs::write(
        fixture
            .project
            .join(".write-22222222-2222-2222-2222-222222222222.tmp"),
        b"temporary",
    )
    .expect("legacy temporary");

    let summary = export(&fixture, ExportOptions::new())
        .await
        .expect("export");
    assert_eq!(summary.entries(), 1);
    let mut archive = zip::ZipArchive::new(
        std::fs::File::open(fixture.directory.path().join(FILE_NAME)).expect("open"),
    )
    .expect("archive");
    assert_eq!(archive.len(), 1);
    let entry = archive.by_index(0).expect("entry");
    assert_eq!(entry.name().expect("name").as_ref(), "visible.txt");
}

#[tokio::test]
async fn export_reports_progress() {
    let fixture = fixture().await;
    std::fs::write(fixture.project.join("a"), b"aaa").expect("a");
    std::fs::write(fixture.project.join("b"), b"bbbb").expect("b");
    let records = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let records = records.clone();
        Arc::new(move |progress: ArchiveProgress| {
            records
                .lock()
                .expect("progress lock")
                .push((progress.entries(), progress.bytes()));
        })
    };
    let summary = fixture
        .workspace
        .export_project_archive(
            &fixture.destination,
            &path(FILE_NAME),
            ExportOptions::new().with_progress(sink),
            &CancellationToken::new(),
        )
        .await
        .expect("export");
    let records = records.lock().expect("progress lock").clone();
    assert!(records.len() >= 2);
    assert_eq!(records.last(), Some(&(summary.entries(), summary.bytes())));
    assert!(
        records
            .windows(2)
            .all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 <= pair[1].1)
    );
}
