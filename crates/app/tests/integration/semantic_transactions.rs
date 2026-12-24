use crate::common;

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use app::{
    AppEvent, AppEventDelivery, AppHandle, CreativeDefaults, FileRevision, ManifestEdit,
    ManifestField, ManifestValue, NewSemanticProject, ProjectPatch, ProjectSummary,
    ProjectTransaction, ViewPatch, WorkspacePath,
};
use types::CancellationToken;
use workspace::JournalFault;
use workspace::ProjectChange;
use workspace::ProjectWriteBatch;
use workspace::Workspace;
use workspace::WorkspaceRoot;

const MANIFEST: &str = "openflow.toml";

async fn create_semantic_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, PathBuf) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    let directory = std::fs::canonicalize(&directory).expect("canonical project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    (summary, directory)
}

fn source_revision(handle: &AppHandle, text: &str) -> FileRevision {
    let path = WorkspacePath::parse(text).expect("path");
    handle
        .semantic_source_revision(&path)
        .expect("revision")
        .expect("tracked source")
}

fn copy_project_directory(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("copy target");
    for entry in std::fs::read_dir(from).expect("read source") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_project_directory(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

#[tokio::test]
async fn creation_writes_canonical_manifest_directories_and_initial_canvas() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (summary, directory) = create_semantic_project(&handle, &temp, "canonical").await;
    let project_id = summary.project_id().expect("project id").to_owned();
    assert_eq!(
        project_model::ProjectId::parse(&project_id)
            .expect("uuid v7")
            .as_str(),
        project_id
    );
    for directory_name in [
        "entities",
        "docs",
        "canvases",
        "canvases/main",
        "canvases/main/nodes",
        "canvases/main/results",
        "scenes",
        "media/imports",
        "media/outputs",
        ".agents",
        ".openflow/cache",
        ".openflow/tasks",
        ".openflow/sessions",
        ".openflow/scratch",
        ".openflow/attachments",
    ] {
        assert!(
            directory.join(directory_name).is_dir(),
            "missing {directory_name}"
        );
    }
    assert!(directory.join(".git").is_dir());
    assert!(directory.join("canvases/main/canvas.json").is_file());
    let manifest = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    let parsed = project_model::parse_manifest(&manifest, "fixture");
    let manifest = parsed.value().expect("valid manifest");
    assert_eq!(manifest.id().as_str(), project_id);
    assert_eq!(manifest.name(), "canonical");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert_eq!(
        handle.project_epoch().expect("epoch").project().as_str(),
        project_id
    );
    assert_eq!(snapshot.core().version(), snapshot.version());
    assert_eq!(snapshot.manifest().id().as_str(), project_id);
    assert!(snapshot.text("canvases/main/canvas.json").is_some());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn copy_rewrites_identity_while_the_original_keeps_its_registration() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (original, directory) = create_semantic_project(&handle, &temp, "original").await;
    let original_id = original.project_id().expect("project id").to_owned();
    handle.close_project().await.expect("close project");
    copy_project_directory(&directory, &temp.path().join("copy"));
    let copy_directory = temp.path().join("copy");
    let copied = handle
        .open_semantic_project_as_copy(app::ProjectLocation::new(copy_directory.clone()))
        .await
        .expect("open copy");
    let copied_id = copied.project_id().expect("copy id").to_owned();
    assert_ne!(copied_id, original_id);
    let copy_manifest =
        std::fs::read_to_string(copy_directory.join(MANIFEST)).expect("copy manifest");
    assert!(copy_manifest.contains(&copied_id));
    assert!(!copy_manifest.contains(&original_id));
    let original_summary = handle
        .open_project(app::ProjectLocation::new(directory.clone()))
        .await
        .expect("open original");
    assert_eq!(original_summary.project_id(), Some(original_id.as_str()));
    let original_manifest =
        std::fs::read_to_string(directory.join(MANIFEST)).expect("original manifest");
    assert!(original_manifest.contains(&original_id));
    let projects = handle.list_projects().await.expect("projects");
    assert_eq!(projects.len(), 2);
    handle.close_project().await.expect("close project");
    let restored = handle
        .open_project_by_id(&original_id)
        .await
        .expect("restore by id");
    assert_eq!(restored.project_id(), Some(original_id.as_str()));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_second_application_cannot_take_the_project_edit_lease() {
    let temp = tempfile::tempdir().expect("temp");
    let lock_directory = temp.path().join("shared-locks");
    let (mut app, handle) = common::start_app_with_lock_directory(&temp, &lock_directory).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "leased").await;
    let second_temp = tempfile::tempdir().expect("second temp");
    let (mut second_app, second) =
        common::start_app_with_lock_directory(&second_temp, &lock_directory).await;
    let error = second
        .open_semantic_project(app::ProjectLocation::new(directory))
        .await
        .expect_err("second application is rejected");
    assert_eq!(error.code().as_str(), "workspace.project_in_use");
    second_app.shutdown().await.expect("second shutdown");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn manifest_field_revisions_reject_stale_edits_and_undo_restores_the_file() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "editable").await;
    let epoch = handle.project_epoch().expect("epoch");
    let revision = source_revision(&handle, MANIFEST);
    let receipt = handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::manifest(
                revision.clone(),
                vec![ManifestEdit::new(
                    ManifestField::Name,
                    ManifestValue::Text("edited".to_owned()),
                )],
            )),
            CancellationToken::new(),
        )
        .await
        .expect("edit manifest");
    assert_eq!(receipt.version(), 1);
    assert!(receipt.snapshot_version() >= 2);
    assert_eq!(receipt.paths().len(), 1);
    let after = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    assert!(after.contains("edited"));
    let canonical_directory = std::fs::canonicalize(&directory).expect("canonical directory");
    let current = handle
        .list_projects()
        .await
        .expect("projects")
        .into_iter()
        .find(|summary| summary.directory() == canonical_directory.as_path())
        .expect("registered");
    assert_eq!(current.name(), "edited");
    let conflict = handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::manifest(
                revision,
                vec![ManifestEdit::new(
                    ManifestField::Name,
                    ManifestValue::Text("stale".to_owned()),
                )],
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("stale revision conflicts");
    assert_eq!(conflict.code().as_str(), "project_model.revision_conflict");
    let unchanged = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    assert!(unchanged.contains("edited"));
    let undone = handle.undo_project().await.expect("undo").expect("step");
    assert!(undone.paths().iter().any(|path| path.as_str() == MANIFEST));
    let undone_text = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    assert!(!undone_text.contains("edited"));
    assert!(
        handle
            .redo_project()
            .await
            .expect("redo")
            .expect("step")
            .can_undo()
    );
    let redone = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    assert!(redone.contains("edited"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn snapshot_refreshes_xml_markdown_and_external_edits_for_changed_files_only() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "resolve").await;
    let epoch = handle.project_epoch().expect("epoch");
    let entity_path = WorkspacePath::parse("entities/hero.xml").expect("path");
    let markdown_path = WorkspacePath::parse("docs/script.md").expect("path");
    let entity = b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>".to_vec();
    let markdown =
        b"---\nid: script\nkind: script\nname: Script\n---\n\n## Opening {#s01}\n\n@{hero}\n"
            .to_vec();
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone())
                .with_patch(ProjectPatch::write(entity_path.clone(), entity, None))
                .with_patch(ProjectPatch::write(markdown_path.clone(), markdown, None)),
            CancellationToken::new(),
        )
        .await
        .expect("create sources");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    let version = snapshot.version();
    assert_eq!(snapshot.row("hero").expect("entity").display_name(), "Hero");
    assert_eq!(
        snapshot.row("script").expect("document").display_name(),
        "Script"
    );
    assert!(snapshot.row("script/s01").is_some());
    let changed_entity = b"<entity id=\"hero\" kind=\"character\" name=\"Hero Two\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>".to_vec();
    let entity_revision = source_revision(&handle, "entities/hero.xml");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                entity_path,
                changed_entity,
                Some(entity_revision.clone()),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("edit xml");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(snapshot.version() > version);
    assert_eq!(
        snapshot.row("hero").expect("entity").display_name(),
        "Hero Two"
    );
    let document_revision = snapshot
        .row("script")
        .expect("document")
        .revision()
        .to_owned();
    let entity_revision = snapshot.row("hero").expect("entity").revision().to_owned();
    let markdown_revision = source_revision(&handle, "docs/script.md");
    let current = snapshot
        .text("docs/script.md")
        .expect("markdown text")
        .to_owned();
    let start = current.find("@{hero}").expect("reference");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::text(
                markdown_path,
                markdown_revision,
                start..start + "@{hero}".len(),
                "@{hero}",
                "@{hero/default}",
            )),
            CancellationToken::new(),
        )
        .await
        .expect("edit markdown");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(
        snapshot
            .text("docs/script.md")
            .expect("markdown")
            .contains("@{hero/default}")
    );
    assert_eq!(
        snapshot.row("hero").expect("entity").revision(),
        entity_revision
    );
    let updated_document_revision = snapshot
        .row("script")
        .expect("document")
        .revision()
        .to_owned();
    assert_ne!(updated_document_revision, document_revision);
    std::fs::write(
        directory.join("docs/external.md"),
        "---\nid: external\nkind: notes\nname: External\n---\n",
    )
    .expect("external write");
    let before = snapshot.version();
    let refreshed = handle.refresh_semantic_snapshot().await.expect("refresh");
    assert!(refreshed > before);
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(snapshot.row("external").is_some());
    assert_eq!(
        snapshot.row("hero").expect("entity").revision(),
        entity_revision
    );
    assert_eq!(
        snapshot.row("script").expect("document").revision(),
        updated_document_revision
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn external_edits_refresh_the_snapshot_and_stale_transactions_conflict() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "external").await;
    let manifest_revision = source_revision(&handle, MANIFEST);
    let before = handle.semantic_snapshot().expect("snapshot");
    let before_version = before.version();
    let external_path = directory.join("docs/external.md");
    std::fs::write(
        &external_path,
        "---\nid: external\nkind: notes\nname: External\n---\n",
    )
    .expect("external write");
    let changed = handle.refresh_semantic_snapshot().await.expect("refresh");
    assert!(changed > before_version);
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(snapshot.row("external").is_some());
    let manifest_path = directory.join(MANIFEST);
    let original = std::fs::read_to_string(&manifest_path).expect("manifest");
    std::fs::write(
        &manifest_path,
        original.replace("name = \"external\"", "name = \"outside\""),
    )
    .expect("external manifest write");
    handle.refresh_semantic_snapshot().await.expect("refresh");
    let epoch = handle.project_epoch().expect("epoch");
    let error = handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::manifest(
                manifest_revision,
                vec![ManifestEdit::new(
                    ManifestField::Name,
                    ManifestValue::Text("mine".to_owned()),
                )],
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("stale transaction conflicts");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    let text = std::fs::read_to_string(&manifest_path).expect("manifest");
    assert!(text.contains("outside"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn multi_file_edits_publish_events_and_undo_across_formats() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "events").await;
    let (_, mut events) = handle.subscribe();
    let epoch = handle.project_epoch().expect("epoch");
    let entity_path = WorkspacePath::parse("entities/hero.xml").expect("path");
    let markdown_path = WorkspacePath::parse("docs/script.md").expect("path");
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("path");
    let canvas_revision = source_revision(&handle, "canvases/main/canvas.json");
    let entity = b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>".to_vec();
    let markdown = b"---\nid: script\nkind: script\nname: Script\n---\n\n@{hero}\n".to_vec();
    let transaction = ProjectTransaction::new(epoch)
        .with_patch(ProjectPatch::write(
            entity_path.clone(),
            entity.clone(),
            None,
        ))
        .with_patch(ProjectPatch::write(
            markdown_path.clone(),
            markdown.clone(),
            None,
        ))
        .with_patch(ProjectPatch::canvas(
            canvas_path.clone(),
            canvas_revision,
            vec![ViewPatch::AddNode {
                index: 0,
                node: app::CanvasNode::new(
                    app::NodeId::parse("c01").expect("node id"),
                    app::CanvasNodeData::Note(app::NoteContent::new("hello".to_owned())),
                    app::Point::new(10.0, 20.0).expect("point"),
                ),
            }],
        ));
    let receipt = handle
        .commit_project_edit(transaction, CancellationToken::new())
        .await
        .expect("commit");
    assert_eq!(receipt.paths().len(), 3);
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("entity"),
        entity
    );
    assert_eq!(
        std::fs::read(directory.join("docs/script.md")).expect("markdown"),
        markdown
    );
    let canvas = std::fs::read_to_string(directory.join("canvases/main/canvas.json")).expect("canvas");
    assert!(canvas.contains("hello"));
    let mut sequences = Vec::new();
    let mut snapshot_versions = Vec::new();
    let mut history_versions = Vec::new();
    let mut changed_symbols = Vec::new();
    while let Ok(Some(delivery)) =
        tokio::time::timeout(Duration::from_millis(200), events.next()).await
    {
        match delivery {
            AppEventDelivery::Event { sequence, event } => {
                sequences.push(sequence);
                match event {
                    AppEvent::SemanticSnapshotChanged {
                        version, symbols, ..
                    } => {
                        snapshot_versions.push(version);
                        changed_symbols.extend(symbols);
                    }
                    AppEvent::ProjectHistoryChanged { version, .. } => {
                        history_versions.push(version);
                    }
                    AppEvent::ProjectChanged(_) | AppEvent::ProjectsChanged => {}
                    _ => {}
                }
            }
            AppEventDelivery::ResyncRequired => break,
            _ => break,
        }
    }
    assert!(sequences.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(snapshot_versions.iter().any(|version| *version >= 2));
    assert!(history_versions.contains(&1));
    let hero = app::SymbolId::parse("hero").expect("hero");
    let script = app::SymbolId::parse("script").expect("script");
    assert!(changed_symbols.contains(&hero));
    assert!(changed_symbols.contains(&script));
    let suppressed = handle.refresh_semantic_snapshot().await.expect("refresh");
    assert_eq!(
        suppressed,
        handle.semantic_snapshot().expect("snapshot").version()
    );
    let undone = handle.undo_project().await.expect("undo").expect("step");
    assert_eq!(undone.paths().len(), 3);
    assert!(!directory.join("entities/hero.xml").exists());
    assert!(!directory.join("docs/script.md").exists());
    let canvas = std::fs::read_to_string(directory.join("canvases/main/canvas.json")).expect("canvas");
    assert!(!canvas.contains("hello"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn local_state_round_trips_and_cover_falls_back_to_the_project_id() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (summary, directory) = create_semantic_project(&handle, &temp, "state").await;
    let project_id = summary.project_id().expect("project id").to_owned();
    let overview = handle
        .semantic_project_overview(&directory)
        .await
        .expect("overview");
    assert!(overview.cover().is_none());
    assert_eq!(overview.cover_seed(), project_id);
    let epoch = handle.project_epoch().expect("epoch");
    let manifest_revision = source_revision(&handle, MANIFEST);
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    WorkspacePath::parse("media/imports/cover.png").expect("path"),
                    b"cover".to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::manifest(
                    manifest_revision,
                    vec![ManifestEdit::new(
                        ManifestField::Cover,
                        ManifestValue::Text("media/imports/cover.png".to_owned()),
                    )],
                )),
            CancellationToken::new(),
        )
        .await
        .expect("write cover");
    let overview = handle
        .semantic_project_overview(&directory)
        .await
        .expect("overview");
    assert_eq!(
        overview.cover().map(WorkspacePath::as_str),
        Some("media/imports/cover.png")
    );
    handle
        .update_local_project_state(|state| {
            state.set_last_canvas(Some("main"));
            state.set_viewport(
                "main",
                app::Viewport::new(12.0, 24.0, 1.5).expect("viewport"),
            );
            state.set_panel_width("library", 280);
            state.set_panel_tab("inspector", "properties");
            state.set_document_source_mode("docs/script.md", true);
            Ok(())
        })
        .await
        .expect("save state");
    handle.close_project().await.expect("close");
    handle
        .open_semantic_project(app::ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen");
    let state = handle.local_project_state().expect("state");
    assert_eq!(state.last_canvas(), Some("main"));
    let viewport = state.viewport("main").expect("viewport");
    assert_eq!(viewport.x(), 12.0);
    assert_eq!(viewport.zoom(), 1.5);
    assert_eq!(state.panel_width("library"), Some(280));
    assert_eq!(state.panel_tab("inspector"), Some("properties"));
    assert!(state.document_source_mode("docs/script.md"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn an_incomplete_multi_file_journal_replays_when_the_project_reopens() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "journal").await;
    handle.close_project().await.expect("close");
    let root = WorkspaceRoot::open(&directory).await.expect("root");
    let workspace = Workspace::new(root).with_journal_fault(JournalFault::Apply { change: 1 });
    let first = WorkspacePath::parse("docs/replay-a.md").expect("path");
    let second = WorkspacePath::parse("docs/replay-b.md").expect("path");
    let batch = ProjectWriteBatch::new()
        .with(ProjectChange::create(first.clone(), b"first".to_vec()))
        .with(ProjectChange::create(second.clone(), b"second".to_vec()));
    let error = workspace
        .publish_batch(batch, &CancellationToken::new())
        .await
        .expect_err("injected crash");
    assert_eq!(error.code().as_str(), "workspace.recovery_required");
    handle
        .open_semantic_project(app::ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen recovered project");
    assert_eq!(
        std::fs::read(directory.join("docs/replay-a.md")).expect("first"),
        b"first"
    );
    assert_eq!(
        std::fs::read(directory.join("docs/replay-b.md")).expect("second"),
        b"second"
    );
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(snapshot.text("docs/replay-b.md").is_some());
    let records = std::fs::read_dir(directory.join(".openflow/journal"))
        .map(|entries| entries.count())
        .unwrap_or_default();
    assert_eq!(records, 0);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn edits_after_a_partial_journal_apply_wait_for_recovery() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "blocked-edits").await;
    let root = WorkspaceRoot::open(&directory).await.expect("root");
    let failing = Workspace::new(root).with_journal_fault(JournalFault::Apply { change: 1 });
    let first = WorkspacePath::parse("docs/partial-a.md").expect("path");
    let second = WorkspacePath::parse("docs/partial-b.md").expect("path");
    let batch = ProjectWriteBatch::new()
        .with(ProjectChange::create(first, b"first".to_vec()))
        .with(ProjectChange::create(second, b"second".to_vec()));
    let error = failing
        .publish_batch(batch, &CancellationToken::new())
        .await
        .expect_err("injected crash");
    assert_eq!(error.code().as_str(), "workspace.recovery_required");

    let blocked = WorkspacePath::parse("docs/after-crash.md").expect("path");
    let error = handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(blocked.clone(), b"after".to_vec(), None),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("editing is blocked until recovery");
    assert_eq!(error.code().as_str(), "project_model.recovery_required");
    assert!(!directory.join("docs/after-crash.md").exists());

    handle.close_project().await.expect("close");
    handle
        .open_semantic_project(app::ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen recovered project");
    assert_eq!(
        std::fs::read(directory.join("docs/partial-b.md")).expect("second"),
        b"second"
    );
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(snapshot.text("docs/partial-b.md").is_some());
    let records = std::fs::read_dir(directory.join(".openflow/journal"))
        .map(|entries| entries.count())
        .unwrap_or_default();
    assert_eq!(records, 0);

    let receipt = handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch"))
                .with_patch(ProjectPatch::write(blocked, b"after".to_vec(), None)),
            CancellationToken::new(),
        )
        .await
        .expect("writes resume");
    assert_eq!(receipt.paths().len(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn unsupported_legacy_directory_is_refused_by_the_semantic_entry_point() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let legacy = temp.path().join("legacy");
    std::fs::create_dir_all(&legacy).expect("legacy");
    std::fs::write(legacy.join("画布1.json"), b"{}").expect("canvas");
    let error = handle
        .open_semantic_project(app::ProjectLocation::new(legacy))
        .await
        .expect_err("legacy refused");
    assert_eq!(error.code().as_str(), "project_model.unsupported_project");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn manifest_identity_conflicts_report_the_other_location() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (summary, directory) = create_semantic_project(&handle, &temp, "conflict").await;
    let project_id = summary.project_id().expect("project id").to_owned();
    handle.close_project().await.expect("close");
    let copy_directory_path = temp.path().join("conflict-copy");
    copy_project_directory(&directory, &copy_directory_path);
    let conflicts = handle
        .project_identity_conflicts(&copy_directory_path)
        .await
        .expect("conflicts");
    assert_eq!(
        conflicts,
        vec![std::fs::canonicalize(&directory).expect("canonical directory")]
    );
    let error = handle
        .open_semantic_project(app::ProjectLocation::new(copy_directory_path.clone()))
        .await
        .expect_err("identity conflict");
    assert_eq!(error.code().as_str(), "app.project_identity_conflict");
    let relocated = handle
        .relocate_semantic_project(&directory, app::ProjectLocation::new(copy_directory_path))
        .await
        .expect("relocate");
    assert_eq!(relocated.project_id(), Some(project_id.as_str()));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn opening_a_project_without_its_repository_is_refused() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "no-repository").await;
    handle.close_project().await.expect("close");
    std::fs::remove_dir_all(directory.join(".git")).expect("remove repository");
    let error = handle
        .open_semantic_project(app::ProjectLocation::new(directory))
        .await
        .expect_err("repository required");
    assert_eq!(error.code().as_str(), "project_model.git_unavailable");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn transactions_cannot_change_the_project_identity() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (summary, directory) = create_semantic_project(&handle, &temp, "identity").await;
    let project_id = summary.project_id().expect("project id").to_owned();
    let epoch = handle.project_epoch().expect("epoch");
    let manifest_revision = source_revision(&handle, MANIFEST);
    let manifest_path = WorkspacePath::parse(MANIFEST).expect("path");
    let original = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    let replacement = project_model::ProjectId::new();
    let tampered = original.replacen(
        &format!("id = \"{project_id}\""),
        &format!("id = \"{}\"", replacement.as_str()),
        1,
    );
    assert_ne!(tampered, original);
    let error = handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                manifest_path,
                tampered.into_bytes(),
                Some(manifest_revision),
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("identity is application owned");
    assert_eq!(
        error.code().as_str(),
        "project_model.manifest.identity_changed"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest"),
        original
    );
    let parsed = project_model::parse_manifest(&original, "fixture");
    let manifest = parsed.value().expect("manifest");
    let forged = original.replacen(
        &format!("created_at = \"{}\"", manifest.created_at()),
        "created_at = \"2020-01-01T00:00:00Z\"",
        1,
    );
    assert_ne!(forged, original);
    let revision = source_revision(&handle, MANIFEST);
    let error = handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(
                    WorkspacePath::parse(MANIFEST).expect("path"),
                    forged.into_bytes(),
                    Some(revision),
                ),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("creation origin is application owned");
    assert_eq!(
        error.code().as_str(),
        "project_model.manifest.read_only_field"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest"),
        original
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn external_identity_change_blocks_writes_until_the_id_is_restored() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (summary, directory) = create_semantic_project(&handle, &temp, "tampered").await;
    let project_id = summary.project_id().expect("project id").to_owned();
    let epoch = handle.project_epoch().expect("epoch");
    let entity_path = WorkspacePath::parse("entities/hero.xml").expect("path");
    let entity = b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>".to_vec();
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                entity_path.clone(),
                entity.clone(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("create entity");
    let entity_revision = source_revision(&handle, "entities/hero.xml");
    let manifest_path = directory.join(MANIFEST);
    let original = std::fs::read_to_string(&manifest_path).expect("manifest");
    let replacement = project_model::ProjectId::new();
    let tampered = original.replacen(
        &format!("id = \"{project_id}\""),
        &format!("id = \"{}\"", replacement.as_str()),
        1,
    );
    std::fs::write(&manifest_path, &tampered).expect("external identity change");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh tampered manifest");
    let changed = b"<entity id=\"hero\" kind=\"character\" name=\"Other\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>".to_vec();
    let error = handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                entity_path.clone(),
                changed.clone(),
                Some(entity_revision),
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("writes stop under a changed identity");
    assert_eq!(
        error.code().as_str(),
        "project_model.manifest.identity_changed"
    );
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("entity"),
        entity
    );
    std::fs::write(&manifest_path, &original).expect("restore identity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh restored manifest");
    let entity_revision = source_revision(&handle, "entities/hero.xml");
    let receipt = handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                entity_path,
                changed.clone(),
                Some(entity_revision),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("writes resume");
    assert_eq!(receipt.paths().len(), 1);
    assert_eq!(
        std::fs::read(directory.join("entities/hero.xml")).expect("entity"),
        changed
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn opening_a_copy_with_an_unfinished_journal_is_refused() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "journal-copy").await;
    handle.close_project().await.expect("close");
    let root = WorkspaceRoot::open(&directory).await.expect("root");
    let workspace = Workspace::new(root).with_journal_fault(JournalFault::Apply { change: 1 });
    let first = WorkspacePath::parse("docs/pending-a.md").expect("path");
    let second = WorkspacePath::parse("docs/pending-b.md").expect("path");
    let batch = ProjectWriteBatch::new()
        .with(ProjectChange::create(first, b"first".to_vec()))
        .with(ProjectChange::create(second, b"second".to_vec()));
    workspace
        .publish_batch(batch, &CancellationToken::new())
        .await
        .expect_err("injected crash");
    let copy_directory = temp.path().join("journal-copy-target");
    copy_project_directory(&directory, &copy_directory);
    let error = handle
        .open_semantic_project_as_copy(app::ProjectLocation::new(copy_directory))
        .await
        .expect_err("copy with unfinished journal");
    assert_eq!(error.code().as_str(), "project_model.recovery_required");
    app.shutdown().await.expect("shutdown");
}
