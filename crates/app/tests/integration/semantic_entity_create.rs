use crate::common;

use std::path::PathBuf;

use app::{
    AppHandle, CreativeDefaults, FileRevision, NewSemanticProject, ProjectSummary,
    SemanticEntityRequest, SemanticRelinkRequest, SemanticRelinkScope, WorkspacePath,
};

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

fn write_entity(directory: &std::path::Path, file: &str, id: &str, name: &str) {
    let text = format!(
        "<entity id=\"{id}\" kind=\"character\" name=\"{name}\"><variant id=\"default\" name=\"{name}\"><desc /></variant></entity>\n"
    );
    std::fs::write(directory.join(file), text).expect("entity source");
}

#[tokio::test]
async fn chinese_names_create_a_pinyin_id_and_undo_removes_the_entity() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "entity-create").await;
    let suggested = handle
        .suggest_semantic_id("林霄", "character")
        .expect("suggestion");
    assert_eq!(suggested.as_str(), "linxiao");
    let receipt = handle
        .create_semantic_entity(
            SemanticEntityRequest::new("林霄", "character"),
            Default::default(),
        )
        .await
        .expect("create entity");
    assert_eq!(receipt.id().as_str(), "linxiao");
    assert_eq!(receipt.path().as_str(), "entities/linxiao.xml");
    let bytes = handle
        .read_project_file(receipt.path())
        .await
        .expect("entity file");
    assert_eq!(
        FileRevision::from_bytes(&bytes).as_str(),
        receipt.revision().as_str()
    );
    let text = String::from_utf8(bytes).expect("utf8");
    assert!(text.contains("kind=\"character\""));
    assert!(text.contains("name=\"林霄\""));
    handle.undo_project().await.expect("undo");
    assert!(handle.read_project_file(receipt.path()).await.is_err());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn occupied_root_ids_ambiguous_definitions_and_reserved_defaults_are_skipped() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "entity-collisions").await;
    write_entity(&directory, "entities/linxiao.xml", "linxiao", "林霄");
    write_entity(
        &directory,
        "entities/linxiao-copy.xml",
        "linxiao",
        "林霄副本",
    );
    handle.refresh_semantic_snapshot().await.expect("refresh");
    let ambiguous = handle
        .suggest_semantic_id("林霄", "character")
        .expect("ambiguous suggestion");
    assert_eq!(ambiguous.as_str(), "linxiao-2");
    let reserved = handle
        .suggest_semantic_id("default", "character")
        .expect("reserved suggestion");
    assert_ne!(reserved.as_str(), "default");
    let file_stem = handle
        .suggest_semantic_id("con", "character")
        .expect("file stem suggestion");
    assert_ne!(file_stem.as_str(), "con");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn creating_with_an_image_writes_media_and_source_in_one_transaction() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "entity-image").await;
    let source = temp.path().join("portrait.png");
    std::fs::write(&source, b"image bytes").expect("image fixture");
    let receipt = handle
        .create_semantic_entity(
            SemanticEntityRequest::new("Portrait", "prop").with_image(source),
            Default::default(),
        )
        .await
        .expect("create entity");
    let media_path =
        WorkspacePath::parse("media/imports/portrait-primary.png").expect("media path");
    assert_eq!(
        handle.read_project_file(&media_path).await.expect("media"),
        b"image bytes"
    );
    let text = String::from_utf8(
        handle
            .read_project_file(receipt.path())
            .await
            .expect("entity"),
    )
    .expect("utf8");
    assert!(text.contains("media/imports/portrait-primary.png"));
    handle.undo_project().await.expect("undo");
    assert!(handle.read_project_file(&media_path).await.is_err());
    assert!(handle.read_project_file(receipt.path()).await.is_err());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn relinking_repairs_one_card_or_every_reference() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "entity-relink").await;
    write_entity(&directory, "entities/linxiao.xml", "linxiao", "Lin");
    std::fs::write(
        directory.join("entities/inn.xml"),
        "<entity id=\"inn\" kind=\"location\" name=\"Inn\"><variant id=\"default\" name=\"Night\"><desc>@{missing}</desc></variant></entity>\n",
    )
    .expect("inn");
    std::fs::write(
        directory.join("entities/other.xml"),
        "<entity id=\"other\" kind=\"prop\" name=\"Other\"><variant id=\"default\" name=\"Base\"><desc>@{missing}</desc></variant></entity>\n",
    )
    .expect("other");
    handle.refresh_semantic_snapshot().await.expect("refresh");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    let inn_path = WorkspacePath::parse("entities/inn.xml").expect("inn path");
    let inn = snapshot.text(inn_path.as_str()).expect("inn text");
    let inn_range = inn.find("@{missing}").expect("inn reference")
        ..inn.find("@{missing}").expect("inn reference") + "@{missing}".len();
    let to = app::SymbolId::parse("linxiao").expect("target");
    handle
        .relink_semantic_reference(
            SemanticRelinkRequest::new(
                inn_path,
                FileRevision::from_bytes(inn.as_bytes()),
                inn_range,
                "@{missing}",
                to.clone(),
            ),
            Default::default(),
        )
        .await
        .expect("relink card");
    assert!(
        handle
            .semantic_snapshot()
            .expect("snapshot")
            .text("entities/inn.xml")
            .is_some_and(|text| text.contains("@{linxiao}"))
    );
    assert!(
        handle
            .semantic_snapshot()
            .expect("snapshot")
            .text("entities/other.xml")
            .is_some_and(|text| text.contains("@{missing}"))
    );
    let other_path = WorkspacePath::parse("entities/other.xml").expect("other path");
    let other = handle
        .semantic_snapshot()
        .expect("snapshot")
        .text(other_path.as_str())
        .expect("other text")
        .to_owned();
    let other_start = other.find("@{missing}").expect("other reference");
    handle
        .relink_semantic_reference(
            SemanticRelinkRequest::new(
                other_path,
                FileRevision::from_bytes(other.as_bytes()),
                other_start..other_start + "@{missing}".len(),
                "@{missing}",
                to,
            )
            .with_scope(SemanticRelinkScope::AllReferences),
            Default::default(),
        )
        .await
        .expect("relink all");
    assert!(
        handle
            .semantic_snapshot()
            .expect("snapshot")
            .text("entities/other.xml")
            .is_some_and(|text| text.contains("@{linxiao}"))
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn invalid_categories_and_missing_images_write_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "entity-errors").await;
    let invalid = handle
        .create_semantic_entity(
            SemanticEntityRequest::new("Invalid", "bogus"),
            Default::default(),
        )
        .await;
    assert!(invalid.is_err());
    let missing = handle
        .create_semantic_entity(
            SemanticEntityRequest::new("Missing", "character")
                .with_image(temp.path().join("absent.png")),
            Default::default(),
        )
        .await;
    assert!(missing.is_err());
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert!(
        snapshot
            .symbols()
            .all(|row| row.display_name() != "Invalid")
    );
    assert!(
        snapshot
            .symbols()
            .all(|row| row.display_name() != "Missing")
    );
    app.shutdown().await.expect("shutdown");
}
