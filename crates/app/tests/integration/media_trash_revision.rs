use crate::common;

use app::{
    FileRevision, MediaTrashCandidate, MediaTrashRequest, ProjectPatch, ProjectTransaction,
    TrashReason, WorkspacePath,
};
use types::CancellationToken;

const MEDIA_BYTES: usize = 32 * 1024 * 1024;

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

#[cfg(target_os = "linux")]
fn read_characters() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/io").ok()?;
    status.lines().find_map(|line| {
        line.strip_prefix("rchar: ")
            .and_then(|value| value.trim().parse::<u64>().ok())
    })
}

#[cfg(not(target_os = "linux"))]
fn read_characters() -> Option<u64> {
    None
}

#[tokio::test]
async fn trash_preparation_reuses_the_recorded_revision_without_reading_media() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "trash-reads").await;
    let media = vec![3_u8; MEDIA_BYTES];
    let media_path = path("media/imports/large.bin");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                media_path.clone(),
                media.clone(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write media");
    let listed = handle
        .project_file_source(&media_path)
        .await
        .expect("listed media");
    assert_eq!(listed.revision(), Some(&FileRevision::from_bytes(&media)));
    let before = read_characters();
    let listed_again = handle
        .project_file_source(&media_path)
        .await
        .expect("listed media again");
    let revision = handle
        .project_file_revision(&media_path)
        .await
        .expect("media revision")
        .expect("media file");
    let after = read_characters();
    assert_eq!(
        listed_again.revision(),
        Some(&FileRevision::from_bytes(&media))
    );
    assert_eq!(revision, FileRevision::from_bytes(&media));
    if let (Some(before), Some(after)) = (before, after) {
        let read = after.saturating_sub(before);
        assert!(
            read < (MEDIA_BYTES as u64) / 4,
            "trash preparation read {read} bytes of media"
        );
    }
    let moved = handle
        .trash_media(
            MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
                media_path.clone(),
                revision,
                TrashReason::Manual,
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
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn project_file_revision_replaces_a_stale_cached_revision_after_an_external_edit() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "trash-external").await;
    let media_path = path("media/imports/external.bin");
    let original = vec![4_u8; 1024 * 1024];
    let changed = vec![6_u8; 2 * 1024 * 1024];
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                media_path.clone(),
                original.clone(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write media");
    assert_eq!(
        handle
            .project_file_revision(&media_path)
            .await
            .expect("revision"),
        Some(FileRevision::from_bytes(&original))
    );
    std::fs::write(directory.join("media/imports/external.bin"), &changed)
        .expect("external change");
    assert_eq!(
        handle
            .project_file_source(&media_path)
            .await
            .expect("source")
            .revision(),
        None
    );
    assert_eq!(
        handle
            .project_file_revision(&media_path)
            .await
            .expect("refreshed revision"),
        Some(FileRevision::from_bytes(&changed))
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn inspect_media_file_reuses_the_cached_revision_without_reading_media() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "inspect-media").await;
    let media = vec![3_u8; MEDIA_BYTES];
    let media_path = path("media/imports/large.bin");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                media_path.clone(),
                media.clone(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write media");
    let before = read_characters();
    let info = handle
        .inspect_media_file(&media_path, None, CancellationToken::new())
        .await
        .expect("media details")
        .expect("changed media");
    let after = read_characters();
    assert_eq!(info.revision(), Some(&FileRevision::from_bytes(&media)));
    assert_eq!(info.size_bytes(), Some(MEDIA_BYTES as u64));
    if let (Some(before), Some(after)) = (before, after) {
        let read = after.saturating_sub(before);
        assert!(
            read < (MEDIA_BYTES as u64) / 4,
            "media inspection read {read} bytes of media"
        );
    }
    assert!(
        handle
            .inspect_media_file(
                &media_path,
                info.revision().cloned(),
                CancellationToken::new()
            )
            .await
            .expect("unchanged media")
            .is_none()
    );
    let changed = vec![5_u8; MEDIA_BYTES / 2];
    std::fs::write(directory.join("media/imports/large.bin"), &changed).expect("external change");
    let changed_info = handle
        .inspect_media_file(
            &media_path,
            info.revision().cloned(),
            CancellationToken::new(),
        )
        .await
        .expect("changed media details")
        .expect("external change");
    assert_eq!(
        changed_info.revision(),
        Some(&FileRevision::from_bytes(&changed))
    );
    assert_eq!(changed_info.size_bytes(), Some(changed.len() as u64));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn trash_accepts_a_listed_file_whose_revision_was_never_cached() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "trash-listing").await;
    let media = vec![8_u8; 2 * 1024 * 1024];
    let media_path = path("media/imports/listed.bin");
    std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    std::fs::write(directory.join("media/imports/listed.bin"), &media).expect("media");
    let listed = handle
        .project_file_source(&media_path)
        .await
        .expect("listed media");
    assert_eq!(listed.revision(), None);
    let info = listed.info().clone();
    let moved = handle
        .trash_media(
            MediaTrashRequest::new()
                .with_candidate(MediaTrashCandidate::from_listing(info, TrashReason::Manual)),
            CancellationToken::new(),
        )
        .await
        .expect("trash media");
    assert_eq!(moved.entries().len(), 1);
    assert_eq!(
        moved.entries()[0].blake3(),
        blake3::hash(&media).to_hex().as_str()
    );
    assert!(!directory.join("media/imports/listed.bin").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn trash_refuses_a_file_changed_after_an_uncached_listing() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) =
        common::create_semantic_project(&handle, &temp, "trash-listing-change").await;
    let media_path = path("media/imports/changed.bin");
    std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    std::fs::write(
        directory.join("media/imports/changed.bin"),
        vec![1_u8; 4096],
    )
    .expect("media");
    let listed = handle
        .project_file_source(&media_path)
        .await
        .expect("listed media");
    assert_eq!(listed.revision(), None);
    let info = listed.info().clone();
    std::fs::write(
        directory.join("media/imports/changed.bin"),
        vec![2_u8; 8192],
    )
    .expect("external change");
    let error = handle
        .trash_media(
            MediaTrashRequest::new()
                .with_candidate(MediaTrashCandidate::from_listing(info, TrashReason::Manual)),
            CancellationToken::new(),
        )
        .await
        .expect_err("changed media must not enter the trash");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert!(directory.join("media/imports/changed.bin").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn trash_rejects_a_request_bound_to_a_previous_project_epoch() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "trash-epoch").await;
    let media_path = path("media/imports/source.bin");
    std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    std::fs::write(directory.join("media/imports/source.bin"), b"source").expect("media");
    let listed = handle
        .project_file_source(&media_path)
        .await
        .expect("listed media");
    let info = listed.info().clone();
    let epoch = handle.project_epoch().expect("epoch");
    common::create_semantic_project(&handle, &temp, "trash-epoch-target").await;
    let error = handle
        .trash_media(
            MediaTrashRequest::new()
                .with_candidate(MediaTrashCandidate::from_listing(info, TrashReason::Manual))
                .with_epoch(epoch),
            CancellationToken::new(),
        )
        .await
        .expect_err("a request from another project must not run");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert!(directory.join("media/imports/source.bin").exists());
    app.shutdown().await.expect("shutdown");
}
