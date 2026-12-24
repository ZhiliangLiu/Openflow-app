use crate::common;

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use app::{
    AppHandle, CheckpointOrigin, CreativeDefaults, FileRevision, HistoryPage, HistoryQuery,
    ManifestEdit, ManifestField, ManifestValue, MediaTrashCandidate, MediaTrashRequest,
    NewSemanticProject, ProjectPatch, ProjectSummary, ProjectTransaction, RestoreMediaStatus,
    RestoreTarget, TrashQuery, TrashReason, WorkspacePath,
};
use types::CancellationToken;

const MANIFEST: &str = "openflow.toml";

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

async fn create_semantic_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, PathBuf) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    (summary, directory)
}

fn source_revision(directory: &Path, text: &str) -> FileRevision {
    FileRevision::from_bytes(&std::fs::read(directory.join(text)).expect("source file"))
}

async fn history(handle: &AppHandle) -> HistoryPage {
    handle
        .project_history(HistoryQuery::new(50))
        .expect("history handle")
        .result()
        .await
        .expect("history page")
}

async fn trash_page(handle: &AppHandle) -> app::TrashPage {
    handle
        .project_trash(TrashQuery::new())
        .expect("trash handle")
        .result()
        .await
        .expect("trash page")
}

async fn write_new(handle: &AppHandle, text: &str, bytes: Vec<u8>) {
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(path(text), bytes, None)),
            CancellationToken::new(),
        )
        .await
        .expect("write file");
}

async fn edit_manifest_cover(handle: &AppHandle, directory: &Path, cover: Option<&str>) {
    let revision = source_revision(directory, MANIFEST);
    let value = match cover {
        Some(cover) => ManifestValue::Text(cover.to_owned()),
        None => ManifestValue::Unset,
    };
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::manifest(
                revision,
                vec![ManifestEdit::new(ManifestField::Cover, value)],
            )),
            CancellationToken::new(),
        )
        .await
        .expect("edit manifest");
}

async fn checkpoint(handle: &AppHandle, title: &str) -> app::CommitSummary {
    handle
        .checkpoint_project(title.to_owned())
        .expect("checkpoint handle")
        .result()
        .await
        .expect("checkpoint")
        .expect("commit")
}

#[tokio::test]
async fn automatic_triggers_commit_only_a_dirty_worktree() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "triggers").await;
    let epoch = handle.project_epoch().expect("epoch");
    let initial = history(&handle).await;
    assert_eq!(initial.entries().len(), 1);
    assert_eq!(initial.entries()[0].origin(), CheckpointOrigin::Initialize);
    assert!(initial.entries()[0].is_head());
    assert!(
        handle
            .checkpoint_before_agent_edit(epoch.clone(), CancellationToken::new())
            .await
            .expect("clean agent trigger")
            .is_none()
    );
    assert!(
        handle
            .checkpoint_before_cascade(epoch.clone(), CancellationToken::new())
            .await
            .expect("clean cascade trigger")
            .is_none()
    );
    assert_eq!(history(&handle).await.entries().len(), 1);
    write_new(&handle, "docs/agent.md", b"first".to_vec()).await;
    let agent = handle
        .checkpoint_before_agent_edit(epoch.clone(), CancellationToken::new())
        .await
        .expect("agent trigger")
        .expect("agent commit");
    assert_eq!(agent.message(), "Auto: before assistant edit");
    assert!(
        handle
            .checkpoint_before_agent_edit(epoch.clone(), CancellationToken::new())
            .await
            .expect("clean again")
            .is_none()
    );
    write_new(&handle, "docs/cascade.md", b"second".to_vec()).await;
    let cascade = handle
        .checkpoint_before_cascade(epoch.clone(), CancellationToken::new())
        .await
        .expect("cascade trigger")
        .expect("cascade commit");
    assert_eq!(cascade.message(), "Auto: before cascade");
    assert!(
        handle
            .checkpoint_before_cascade(epoch, CancellationToken::new())
            .await
            .expect("cascade checks once")
            .is_none()
    );
    write_new(&handle, "docs/close.md", b"third".to_vec()).await;
    handle.close_project().await.expect("close project");
    handle
        .open_semantic_project(app::ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen project");
    let pages = history(&handle).await;
    assert_eq!(pages.entries()[0].commit().message(), "Auto: on close");
    assert_eq!(pages.entries()[0].origin(), CheckpointOrigin::Automatic);
    assert_eq!(pages.entries()[1].origin(), CheckpointOrigin::Automatic);
    write_new(&handle, "docs/manual.md", b"manual".to_vec()).await;
    let manual = checkpoint(&handle, "Milestone").await;
    assert_eq!(manual.message(), "Checkpoint: Milestone");
    let pages = history(&handle).await;
    assert_eq!(pages.entries()[0].origin(), CheckpointOrigin::Manual);
    assert_eq!(pages.entries()[0].commit().title(), "Checkpoint: Milestone");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn project_templates_are_checkpointed_and_restored() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "templates").await;
    assert!(!directory.join(".agent").exists());
    let template = ".agents/templates/lighting/neon-rain.md";
    write_new(&handle, template, b"neon rain".to_vec()).await;
    let saved = checkpoint(&handle, "template").await;
    std::fs::remove_file(directory.join(template)).expect("remove template");
    let plan = handle
        .preview_project_restore(RestoreTarget::project(saved.commit().clone()))
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    handle
        .restore_project(plan, CancellationToken::new())
        .await
        .expect("restore");
    assert_eq!(
        std::fs::read(directory.join(template)).expect("template"),
        b"neon rain"
    );
    app.shutdown().await.expect("shutdown");
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_agents_directory_does_not_block_checkpoints() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "symlink").await;
    let shared = temp.path().join("shared-agents");
    std::fs::create_dir(&shared).expect("shared directory");
    std::fs::remove_dir(directory.join(".agents")).expect("remove empty directory");
    std::os::unix::fs::symlink(&shared, directory.join(".agents")).expect("symlink");
    write_new(&handle, "docs/note.md", b"note".to_vec()).await;
    checkpoint(&handle, "note").await;
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn idle_checkpoint_waits_for_the_delay_and_checks_once() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "idle").await;
    write_new(&handle, "docs/idle.md", b"idle".to_vec()).await;
    assert!(
        handle
            .checkpoint_project_if_idle(Duration::from_secs(300))
            .await
            .expect("not idle yet")
            .is_none()
    );
    assert_eq!(history(&handle).await.entries().len(), 1);
    let idle = handle
        .checkpoint_project_if_idle(Duration::ZERO)
        .await
        .expect("idle checkpoint")
        .expect("idle commit");
    assert_eq!(idle.message(), "Auto: on idle");
    assert!(
        handle
            .checkpoint_project_if_idle(Duration::ZERO)
            .await
            .expect("checked once")
            .is_none()
    );
    assert_eq!(history(&handle).await.entries().len(), 2);
    write_new(&handle, "docs/idle-again.md", b"again".to_vec()).await;
    let again = handle
        .checkpoint_project_if_idle(Duration::ZERO)
        .await
        .expect("second idle checkpoint")
        .expect("second idle commit");
    assert_eq!(again.message(), "Auto: on idle");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cover_and_head_references_protect_media_from_the_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "protection").await;
    let media = b"cover image bytes".to_vec();
    let media_path = path("media/imports/cover.png");
    let epoch = handle.project_epoch().expect("epoch");
    let manifest_revision = source_revision(&directory, MANIFEST);
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(media_path.clone(), media.clone(), None))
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
        .expect("media cover");
    checkpoint(&handle, "cover").await;
    let expected = FileRevision::from_bytes(&media);
    let by_cover = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                expected.clone(),
                TrashReason::Replaced,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("cover check");
    assert!(by_cover.entries().is_empty());
    assert_eq!(by_cover.retained(), std::slice::from_ref(&media_path));
    assert!(directory.join("media/imports/cover.png").is_file());
    edit_manifest_cover(&handle, &directory, None).await;
    let by_head = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                expected.clone(),
                TrashReason::Replaced,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("head check");
    assert!(by_head.entries().is_empty());
    assert_eq!(by_head.retained(), std::slice::from_ref(&media_path));
    checkpoint(&handle, "drop cover").await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                expected,
                TrashReason::Replaced,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    assert!(moved.retained().is_empty());
    assert!(!directory.join("media/imports/cover.png").exists());
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].original_path(), &media_path);
    assert_eq!(page.entries()[0].reason(), TrashReason::Replaced);
    assert!(page.used_bytes() >= media.len() as u64);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn symbol_references_keep_media_out_of_the_trash_until_the_symbol_is_deleted() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "symbol-media").await;
    let media = b"hero portrait".to_vec();
    write_new(&handle, "media/imports/portrait.png", media.clone()).await;
    write_new(
        &handle,
        "entities/hero.xml",
        b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><media id=\"portrait\" src=\"media/imports/portrait.png\" /></variant></entity>".to_vec(),
    )
    .await;
    let media_path = path("media/imports/portrait.png");
    let expected = FileRevision::from_bytes(&media);
    let retained = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                expected.clone(),
                TrashReason::SourceDeleted,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("symbol check");
    assert_eq!(retained.retained(), std::slice::from_ref(&media_path));
    let entity_revision = source_revision(&directory, "entities/hero.xml");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::delete(
                path("entities/hero.xml"),
                entity_revision,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("delete entity");
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path,
                expected,
                TrashReason::SourceDeleted,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash after delete");
    assert_eq!(moved.entries().len(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_references_keep_decoded_media_paths_out_of_the_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "prompt-media").await;
    let video = b"referenced video".to_vec();
    let escaped = b"escaped image".to_vec();
    let video_path = path("media/imports/referenced.mp4");
    let escaped_path = path("media/imports/escaped}name.png");
    write_new(&handle, "media/imports/referenced.mp4", video.clone()).await;
    write_new(&handle, "media/imports/escaped}name.png", escaped.clone()).await;
    write_new(
        &handle,
        "canvases/main/nodes/prompted.xml",
        br#"<video-gen id="prompted" name="prompted">
  <params provider="studio" model="video-preview" />
  <prompt>Use @{media:imports/referenced.mp4#first} and @{media:imports/escaped%7Dname.png}</prompt>
</video-gen>
"#
        .to_vec(),
    )
    .await;
    let retained = handle
        .trash_media(
            MediaTrashRequest::new()
                .with_candidate(MediaTrashCandidate::new(
                    video_path.clone(),
                    FileRevision::from_bytes(&video),
                    TrashReason::SourceDeleted,
                ))
                .with_candidate(MediaTrashCandidate::new(
                    escaped_path.clone(),
                    FileRevision::from_bytes(&escaped),
                    TrashReason::SourceDeleted,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("prompt reference check");
    assert!(retained.entries().is_empty());
    assert_eq!(
        retained.retained(),
        [video_path.clone(), escaped_path.clone()].as_slice()
    );
    assert!(directory.join("media/imports/referenced.mp4").is_file());
    assert!(directory.join("media/imports/escaped}name.png").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_references_only_in_head_keep_media_out_of_the_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "head-prompt").await;
    let video = b"head video".to_vec();
    let video_path = path("media/imports/head.mp4");
    write_new(&handle, "media/imports/head.mp4", video.clone()).await;
    write_new(
        &handle,
        "docs/head-reference.md",
        br#"---
id: head-reference
kind: notes
name: Head reference
---
# Notes
Use @{media:imports/head.mp4#first}
"#
        .to_vec(),
    )
    .await;
    checkpoint(&handle, "head reference").await;
    let doc_revision = source_revision(&directory, "docs/head-reference.md");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::delete(
                path("docs/head-reference.md"),
                doc_revision,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("delete reference doc");
    let expected = FileRevision::from_bytes(&video);
    let retained = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                video_path.clone(),
                expected.clone(),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("head reference check");
    assert!(retained.entries().is_empty());
    assert_eq!(retained.retained(), std::slice::from_ref(&video_path));
    checkpoint(&handle, "drop head reference").await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                video_path,
                expected,
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash after head dropped");
    assert_eq!(moved.entries().len(), 1);
    assert!(!directory.join("media/imports/head.mp4").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn expired_entries_are_purged_on_open_and_manual_purge_removes_entries() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "expiry").await;
    let expired = b"expired media".to_vec();
    write_new(&handle, "media/imports/expired.png", expired.clone()).await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                path("media/imports/expired.png"),
                FileRevision::from_bytes(&expired),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash expired media");
    assert_eq!(moved.entries().len(), 1);
    let entry_path = directory
        .join(".openflow/trash/entries")
        .join(format!("{}.json", moved.entries()[0].id().as_str()));
    handle.close_project().await.expect("close");
    let mut record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&entry_path).expect("entry")).expect("record");
    record["removed_at"] = serde_json::Value::String("2020-01-01T00:00:00Z".to_owned());
    std::fs::write(&entry_path, serde_json::to_vec(&record).expect("encode")).expect("write");
    handle
        .open_semantic_project(app::ProjectLocation::new(directory.clone()))
        .await
        .expect("reopen");
    common::wait_for_open_cleanup(&handle, &entry_path).await;
    let page = trash_page(&handle).await;
    assert!(page.is_empty());
    assert!(!entry_path.exists());
    assert!(!directory.join("media/imports/expired.png").exists());

    let purged = b"manual purge".to_vec();
    write_new(&handle, "media/imports/purge.png", purged.clone()).await;
    handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                path("media/imports/purge.png"),
                FileRevision::from_bytes(&purged),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash for purge");
    let page = trash_page(&handle).await;
    assert_eq!(page.entries().len(), 1);
    let project_id = handle.project_epoch().expect("epoch").project().clone();
    let approval = app::TrashPurgeApproval::everything(project_id, &page);
    let report = handle
        .purge_project_trash(approval)
        .expect("purge handle")
        .result()
        .await
        .expect("purge");
    assert_eq!(report.purged().len(), 1);
    assert!(report.retained().is_empty());
    assert!(report.bytes() >= purged.len() as u64);
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restoring_a_version_returns_media_from_the_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "restore-media").await;
    let media = b"restored media bytes".to_vec();
    let media_path = path("media/imports/hero.png");
    let epoch = handle.project_epoch().expect("epoch");
    let manifest_revision = source_revision(&directory, MANIFEST);
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(media_path.clone(), media.clone(), None))
                .with_patch(ProjectPatch::manifest(
                    manifest_revision,
                    vec![ManifestEdit::new(
                        ManifestField::Cover,
                        ManifestValue::Text("media/imports/hero.png".to_owned()),
                    )],
                )),
            CancellationToken::new(),
        )
        .await
        .expect("target version");
    checkpoint(&handle, "with media").await;
    let target = history(&handle).await.entries()[0].commit().id().clone();
    edit_manifest_cover(&handle, &directory, None).await;
    checkpoint(&handle, "without media").await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Replaced,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    assert!(!directory.join("media/imports/hero.png").exists());
    let plan = handle
        .preview_project_restore(RestoreTarget::project(target.clone()))
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    let media_plan = plan
        .media()
        .iter()
        .find(|media| media.path() == &media_path)
        .expect("media plan");
    assert_eq!(media_plan.status(), RestoreMediaStatus::FromTrash);
    assert_eq!(
        media_plan.entry().map(|entry| entry.as_str()),
        Some(moved.entries()[0].id().as_str())
    );
    assert!(
        plan.changes()
            .iter()
            .any(|change| change.path().as_str() == MANIFEST)
    );
    let receipt = handle
        .restore_project(plan, CancellationToken::new())
        .await
        .expect("restore");
    assert!(receipt.paths().iter().any(|path| path == &media_path));
    assert_eq!(
        std::fs::read(directory.join("media/imports/hero.png")).expect("restored media"),
        media
    );
    let manifest = std::fs::read_to_string(directory.join(MANIFEST)).expect("manifest");
    assert!(manifest.contains("media/imports/hero.png"));
    assert!(trash_page(&handle).await.is_empty());
    let undone = handle.undo_project().await.expect("undo").expect("step");
    assert!(undone.paths().iter().any(|path| path == &media_path));
    assert!(!directory.join("media/imports/hero.png").exists());
    let trash = trash_page(&handle).await;
    assert_eq!(trash.entries().len(), 1);
    assert_eq!(trash.entries()[0].original_path(), &media_path);
    let redone = handle.redo_project().await.expect("redo").expect("step");
    assert!(redone.paths().iter().any(|path| path == &media_path));
    assert_eq!(
        std::fs::read(directory.join("media/imports/hero.png")).expect("redone media"),
        media
    );
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restoring_a_version_restores_media_referenced_by_decoded_prompts() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "restore-prompt").await;
    let media = b"restored prompt media".to_vec();
    let media_path = path("media/imports/restore}clip.mp4");
    write_new(&handle, "media/imports/restore}clip.mp4", media.clone()).await;
    write_new(
        &handle,
        "docs/restore-reference.md",
        br#"---
id: restore-reference
kind: notes
name: Restore reference
---
# Notes
Use @{media:imports/restore%7Dclip.mp4#first}
"#
        .to_vec(),
    )
    .await;
    checkpoint(&handle, "with prompt reference").await;
    let target = history(&handle).await.entries()[0].commit().id().clone();
    let doc_revision = source_revision(&directory, "docs/restore-reference.md");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::delete(
                path("docs/restore-reference.md"),
                doc_revision,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("delete reference doc");
    checkpoint(&handle, "without prompt reference").await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Replaced,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash prompt media");
    assert_eq!(moved.entries().len(), 1);
    assert!(!directory.join("media/imports/restore}clip.mp4").exists());
    let plan = handle
        .preview_project_restore(RestoreTarget::project(target))
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    let media_plan = plan
        .media()
        .iter()
        .find(|media| media.path() == &media_path)
        .expect("media plan");
    assert_eq!(media_plan.status(), RestoreMediaStatus::FromTrash);
    handle
        .restore_project(plan, CancellationToken::new())
        .await
        .expect("restore referenced media");
    assert_eq!(
        std::fs::read(directory.join("media/imports/restore}clip.mp4"))
            .expect("restored prompt media"),
        media
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn media_trash_moves_undo_without_storing_the_media_bytes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "trash-undo").await;
    let media = vec![7_u8; 33 * 1024 * 1024];
    let media_path = path("media/imports/large.bin");
    write_new(&handle, "media/imports/large.bin", media.clone()).await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Replaced,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    assert_eq!(
        moved.entries()[0].blake3(),
        blake3::hash(&media).to_hex().as_str()
    );
    assert!(!directory.join("media/imports/large.bin").exists());
    let undone = handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(
        undone
            .paths()
            .iter()
            .any(|path| path.as_str() == "media/imports/large.bin")
    );
    assert_eq!(
        std::fs::metadata(directory.join("media/imports/large.bin"))
            .expect("restored media")
            .len(),
        media.len() as u64
    );
    assert!(trash_page(&handle).await.is_empty());
    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    assert!(!directory.join("media/imports/large.bin").exists());
    assert_eq!(trash_page(&handle).await.entries().len(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn redo_refuses_to_move_media_replaced_after_undo() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "trash-redo-replaced").await;
    let media = b"original media bytes".to_vec();
    let replacement = b"externally replaced media".to_vec();
    let media_path = path("media/imports/replaced.bin");
    write_new(&handle, "media/imports/replaced.bin", media.clone()).await;
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(
        std::fs::read(directory.join("media/imports/replaced.bin")).expect("restored media"),
        media
    );
    std::fs::write(directory.join("media/imports/replaced.bin"), &replacement)
        .expect("external replacement");
    let error = handle
        .redo_project()
        .await
        .expect_err("replaced media must not be moved by redo");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert_eq!(
        std::fs::read(directory.join("media/imports/replaced.bin")).expect("replacement intact"),
        replacement
    );
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn media_trash_refuses_media_changed_after_listing() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "trash-conflict").await;
    let media = vec![5_u8; 2 * 1024 * 1024];
    let media_path = path("media/imports/changed.bin");
    write_new(&handle, "media/imports/changed.bin", media.clone()).await;
    let listed = handle
        .project_file_source(&media_path)
        .await
        .expect("listed media");
    let expected = listed.revision().expect("listed revision").clone();
    assert_eq!(expected, FileRevision::from_bytes(&media));
    std::fs::write(
        directory.join("media/imports/changed.bin"),
        vec![6_u8; media.len()],
    )
    .expect("external media change");
    let error = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                expected,
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect_err("changed media must not enter the trash");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert!(directory.join("media/imports/changed.bin").exists());
    assert!(trash_page(&handle).await.is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn trash_moves_without_undo_never_enter_the_undo_stack() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "trash-without-undo").await;
    let media = b"candidate".to_vec();
    let media_path = path("media/outputs/candidate.png");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(media_path.clone(), media.clone(), None))
                .without_undo(),
            CancellationToken::new(),
        )
        .await
        .expect("write media");
    let moved = handle
        .trash_media(
            MediaTrashRequest::new()
                .with_candidate(MediaTrashCandidate::new(
                    media_path,
                    FileRevision::from_bytes(&media),
                    TrashReason::CandidateNotAdopted,
                ))
                .without_undo(),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    assert!(handle.undo_project().await.expect("undo").is_none());
    assert_eq!(trash_page(&handle).await.entries().len(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn stale_purge_approval_is_rejected_and_purged_undo_reports_media_purged() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "trash-purge").await;
    let first = b"first".to_vec();
    write_new(&handle, "media/imports/first.png", first.clone()).await;
    handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                path("media/imports/first.png"),
                FileRevision::from_bytes(&first),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash first");
    let stale_page = trash_page(&handle).await;
    let project = handle.project_epoch().expect("epoch").project().clone();
    let stale = app::TrashPurgeApproval::everything(project.clone(), &stale_page);
    let second = b"second".to_vec();
    write_new(&handle, "media/imports/second.png", second.clone()).await;
    handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                path("media/imports/second.png"),
                FileRevision::from_bytes(&second),
                TrashReason::Manual,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("trash second");
    let error = handle
        .purge_project_trash(stale)
        .expect("stale purge handle")
        .result()
        .await
        .expect_err("stale approval");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    let fresh_page = trash_page(&handle).await;
    handle
        .purge_project_trash(app::TrashPurgeApproval::everything(project, &fresh_page))
        .expect("purge handle")
        .result()
        .await
        .expect("purge");
    assert!(trash_page(&handle).await.is_empty());
    let error = handle.undo_project().await.expect_err("purged undo");
    assert_eq!(error.code().as_str(), "project_model.media_purged");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn an_external_git_lock_surfaces_as_git_unavailable() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "git-lock").await;
    write_new(&handle, "docs/dirty.md", b"dirty".to_vec()).await;
    std::fs::write(directory.join(".git/index.lock"), b"lock").expect("git lock");
    let error = handle
        .checkpoint_project("Locked".to_owned())
        .expect("checkpoint handle")
        .result()
        .await
        .expect_err("locked checkpoint");
    assert_eq!(error.code().as_str(), "project_model.git_unavailable");
    std::fs::remove_file(directory.join(".git/index.lock")).expect("remove lock");
    let summary = checkpoint(&handle, "Unlocked").await;
    assert_eq!(summary.message(), "Checkpoint: Unlocked");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn switching_projects_checkpoints_the_project_that_closes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, first_directory) = create_semantic_project(&handle, &temp, "switch-first").await;
    write_new(&handle, "docs/first.md", b"first".to_vec()).await;
    create_semantic_project(&handle, &temp, "switch-second").await;
    handle
        .open_semantic_project(app::ProjectLocation::new(first_directory))
        .await
        .expect("reopen first project");
    let page = history(&handle).await;
    assert_eq!(page.entries()[0].commit().message(), "Auto: on close");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn unicode_media_paths_in_head_protect_the_file_from_the_trash() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "unicode-media").await;
    let media = b"cover image".to_vec();
    let media_path = path("media/imports/封面.png");
    write_new(&handle, "media/imports/封面.png", media.clone()).await;
    write_new(
        &handle,
        "entities/hero.xml",
        "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><media id=\"cover\" src=\"media/imports/封面.png\" /></variant></entity>".as_bytes().to_vec(),
    )
    .await;
    checkpoint(&handle, "unicode media").await;
    let epoch = handle.project_epoch().expect("epoch");
    let entity_revision = source_revision(&directory, "entities/hero.xml");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::delete(
                path("entities/hero.xml"),
                entity_revision,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("delete entity");
    let retained = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                FileRevision::from_bytes(&media),
                TrashReason::SourceDeleted,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("head protection");
    assert_eq!(retained.retained(), std::slice::from_ref(&media_path));
    assert!(directory.join("media/imports/封面.png").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn machine_edits_publish_without_entering_the_undo_stack() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "machine-edit").await;
    write_new(&handle, "docs/user.md", b"user".to_vec()).await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    path("docs/machine.md"),
                    b"machine".to_vec(),
                    None,
                ))
                .without_undo(),
            CancellationToken::new(),
        )
        .await
        .expect("machine edit");
    assert!(directory.join("docs/machine.md").is_file());
    handle.undo_project().await.expect("undo").expect("step");
    assert!(!directory.join("docs/user.md").exists());
    assert!(directory.join("docs/machine.md").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn restore_scope_limits_changes_to_the_selected_paths() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "restore-scope").await;
    let first = path("docs/first.md");
    let second = path("docs/second.md");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    first.clone(),
                    b"first one".to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    second.clone(),
                    b"second one".to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("first version");
    checkpoint(&handle, "first version").await;
    let target = history(&handle).await.entries()[0].commit().id().clone();
    let epoch = handle.project_epoch().expect("epoch");
    let first_revision = source_revision(&directory, "docs/first.md");
    let second_revision = source_revision(&directory, "docs/second.md");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    first.clone(),
                    b"first two".to_vec(),
                    Some(first_revision),
                ))
                .with_patch(ProjectPatch::write(
                    second.clone(),
                    b"second two".to_vec(),
                    Some(second_revision),
                )),
            CancellationToken::new(),
        )
        .await
        .expect("second version");
    checkpoint(&handle, "second version").await;
    let plan = handle
        .preview_project_restore(RestoreTarget::paths(target, vec![first.clone()]))
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    assert_eq!(plan.changes().len(), 1);
    assert_eq!(plan.changes()[0].path(), &first);
    handle
        .restore_project(plan, CancellationToken::new())
        .await
        .expect("restore selected");
    assert_eq!(
        std::fs::read(directory.join("docs/first.md")).expect("first"),
        b"first one"
    );
    assert_eq!(
        std::fs::read(directory.join("docs/second.md")).expect("second"),
        b"second two"
    );
    app.shutdown().await.expect("shutdown");
}
