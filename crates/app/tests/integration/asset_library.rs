use crate::common;

use app::{
    AssetPath, AssetQuery, AssetSort, AssetType, AssetTypeFilter, Point, SemanticMediaMount,
};
use types::CancellationToken;

fn media_path(text: &str) -> app::WorkspacePath {
    app::WorkspacePath::parse(text).expect("workspace path")
}

#[tokio::test]
async fn asset_library_lists_media_and_mounts_files() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "project").await;

    let root = handle
        .list_assets(&AssetPath::root(), AssetQuery::default())
        .await
        .expect("list root");
    assert!(root.entries().iter().any(|entry| entry.name() == "imports"));
    assert!(root.entries().iter().any(|entry| entry.name() == "outputs"));

    let external = temp.path().join("upload.md");
    std::fs::write(&external, b"upload").expect("upload");
    let imported = handle
        .import_assets(vec![external.clone()], AssetPath::root())
        .expect("import task")
        .result()
        .await
        .expect("import");
    assert_eq!(imported.imported().len(), 1);
    assert!(imported.failed().is_empty());
    let imported_path = imported.imported()[0].clone();
    assert!(imported_path.as_str().starts_with("imports/"));
    assert!(project.join("media").join(imported_path.as_str()).is_file());
    let imported_again = handle
        .import_assets(vec![external], AssetPath::root())
        .expect("import task")
        .result()
        .await
        .expect("import");
    assert_eq!(imported_again.imported().len(), 1);
    assert_ne!(imported_again.imported()[0], imported_path);

    let mut query = AssetQuery::default();
    query.types = AssetTypeFilter::Only(AssetType::Document);
    query.sort = AssetSort::Name;
    let imports = handle
        .list_assets(&AssetPath::parse("imports").expect("imports path"), query)
        .await
        .expect("list imports");
    assert_eq!(imports.entries().len(), 2);
    let source = handle
        .asset_file_source(&imported_path)
        .await
        .expect("source");
    assert_eq!(source.size(), 6);
    assert_eq!(source.mime_type(), "text/markdown");

    handle
        .create_asset_directory(&AssetPath::parse("imports/folder").expect("folder"))
        .await
        .expect("create directory");
    let renamed = AssetPath::parse("imports/folder/upload.md").expect("renamed");
    handle
        .rename_asset(&imported_path, &renamed)
        .await
        .expect("rename asset");
    assert!(!project.join("media").join(imported_path.as_str()).exists());
    assert!(project.join("media").join(renamed.as_str()).is_file());

    let canvas = common::path("canvases/main/canvas.json");
    let mounted = handle
        .add_asset_to_canvas(
            &canvas,
            vec![renamed.clone()],
            app::Point::new(10.0, 10.0).expect("point"),
        )
        .await
        .expect("mount asset");
    assert_eq!(mounted.nodes().len(), 1);
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    assert_eq!(view.document().nodes().len(), 1);
    handle.undo_project().await.expect("undo mount");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("reopen canvas");
    assert_eq!(view.document().nodes().len(), 0);

    handle
        .delete_asset(&renamed, false)
        .await
        .expect("delete asset");
    assert!(!project.join("media").join(renamed.as_str()).exists());
    let trash = project.join(".openflow/trash");
    assert!(trash.exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn batch_mount_undoes_in_a_single_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "batch-mount").await;
    std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    std::fs::write(directory.join("media/imports/one.png"), b"one").expect("one");
    std::fs::write(directory.join("media/imports/two.png"), b"two").expect("two");
    let canvas = common::path("canvases/main/canvas.json");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    let revision = view.revision().clone();
    handle
        .mount_semantic_media_batch(
            vec![
                SemanticMediaMount::new(
                    canvas.clone(),
                    revision.clone(),
                    media_path("media/imports/one.png"),
                    Point::new(0.0, 0.0).expect("point"),
                ),
                SemanticMediaMount::new(
                    canvas.clone(),
                    revision,
                    media_path("media/imports/two.png"),
                    Point::new(40.0, 40.0).expect("point"),
                ),
            ],
            CancellationToken::new(),
        )
        .await
        .expect("mount batch");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    assert_eq!(view.document().nodes().len(), 2);
    handle
        .undo_project()
        .await
        .expect("undo mount")
        .expect("step");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("reopen canvas");
    assert!(view.document().nodes().is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn undo_transaction_rejects_a_mount_after_a_later_edit() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "undo-mount").await;
    std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    let first = media_path("media/imports/first.png");
    let second = media_path("media/imports/second.png");
    std::fs::write(directory.join("media/imports/first.png"), b"first").expect("first");
    std::fs::write(directory.join("media/imports/second.png"), b"second").expect("second");
    let canvas = common::path("canvases/main/canvas.json");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    let epoch = handle.project_epoch().expect("epoch");
    let receipt = handle
        .mount_semantic_media_batch(
            vec![SemanticMediaMount::new(
                canvas.clone(),
                view.revision().clone(),
                first,
                Point::new(0.0, 0.0).expect("point"),
            )],
            CancellationToken::new(),
        )
        .await
        .expect("mount batch");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    handle
        .mount_semantic_media(
            SemanticMediaMount::new(
                canvas.clone(),
                view.revision().clone(),
                second,
                Point::new(40.0, 40.0).expect("point"),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("later mount");
    let error = handle
        .undo_project_transaction(epoch, receipt.transaction().clone())
        .await
        .expect_err("the older mount is not the history head");
    assert_eq!(error.code().as_str(), "project_model.undo_stale");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("reopen canvas");
    assert_eq!(view.document().nodes().len(), 2);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn undo_transaction_rejects_a_request_from_another_project_epoch() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = common::create_semantic_project(&handle, &temp, "undo-source").await;
    std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    let media = media_path("media/imports/source.png");
    std::fs::write(directory.join("media/imports/source.png"), b"source").expect("media");
    let canvas = common::path("canvases/main/canvas.json");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    let epoch = handle.project_epoch().expect("epoch");
    let receipt = handle
        .mount_semantic_media_batch(
            vec![SemanticMediaMount::new(
                canvas,
                view.revision().clone(),
                media,
                Point::new(0.0, 0.0).expect("point"),
            )],
            CancellationToken::new(),
        )
        .await
        .expect("mount batch");
    common::create_semantic_project(&handle, &temp, "undo-target").await;
    let error = handle
        .undo_project_transaction(epoch, receipt.transaction().clone())
        .await
        .expect_err("the project epoch changed");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    let target_canvas = common::path("canvases/main/canvas.json");
    let target = handle
        .open_semantic_canvas(&target_canvas)
        .await
        .expect("open target canvas");
    assert!(target.document().nodes().is_empty());
    app.shutdown().await.expect("shutdown");
}
