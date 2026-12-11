mod common;

use app::{AssetPath, AssetQuery, AssetSort, AssetType, AssetTypeFilter};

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

    let canvas = common::path("canvases/main.json");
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
