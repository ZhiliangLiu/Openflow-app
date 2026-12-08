mod common;

use app::{AssetPath, AssetQuery, AssetSort, AssetType, AssetTypeFilter};
use workspace::{Workspace, WorkspaceRoot, WriteMode};

#[tokio::test]
async fn asset_library_lists_imports_and_places_files() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, project) = common::create_project(&handle, &temp, "project").await;
    let root = WorkspaceRoot::open_or_create(&temp.path().join("data"))
        .await
        .expect("data root");
    let workspace = Workspace::new(root);
    workspace
        .create_directory(&common::path("assets"))
        .await
        .expect("assets");
    workspace
        .write(
            &common::path("assets/note.txt"),
            b"hello",
            WriteMode::CreateNew,
        )
        .await
        .expect("text");
    workspace
        .write(
            &common::path("assets/picture.png"),
            b"png",
            WriteMode::CreateNew,
        )
        .await
        .expect("image");

    let page = handle
        .list_assets(&AssetPath::root(), AssetQuery::default())
        .await
        .expect("list");
    assert!(
        page.entries()
            .iter()
            .any(|entry| entry.name() == "note.txt")
    );
    let mut query = AssetQuery::default();
    query.types = AssetTypeFilter::Only(AssetType::Image);
    query.sort = AssetSort::Name;
    let images = handle
        .list_assets(&AssetPath::root(), query)
        .await
        .expect("filtered");
    assert_eq!(images.entries().len(), 1);
    assert_eq!(images.entries()[0].name(), "picture.png");

    let source = handle
        .asset_file_source(&AssetPath::parse("note.txt").expect("path"))
        .await
        .expect("source");
    assert_eq!(source.size(), 5);
    assert_eq!(source.mime_type(), "text/plain");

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
    let imported_again = handle
        .import_assets(vec![external], AssetPath::root())
        .expect("import task")
        .result()
        .await
        .expect("import");
    assert_eq!(imported_again.imported().len(), 1);

    let canvas = handle
        .open_canvas(&common::path("画布1.json"))
        .await
        .expect("open canvas");
    let placed = handle
        .add_asset_to_canvas(
            canvas.id(),
            vec![AssetPath::parse("picture.png").expect("asset")],
            app::Point::new(10.0, 10.0).expect("point"),
        )
        .await
        .expect("place asset");
    assert_eq!(placed.nodes().len(), 1);
    assert!(placed.failed().is_empty());
    let view = handle.canvas_view(canvas.id()).expect("view");
    assert_eq!(view.document().nodes().len(), 1);
    assert!(project.join("assets").exists());
    app.shutdown().await.expect("shutdown");
}
