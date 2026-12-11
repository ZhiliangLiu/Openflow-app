mod common;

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
    assert!(!directory.join("media/imports/large.bin").exists());
    app.shutdown().await.expect("shutdown");
}
