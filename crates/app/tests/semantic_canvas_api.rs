mod common;

use app::{
    AppHandle, CanvasNode, CanvasNodeData, CreativeDefaults, NewSemanticProject, Point,
    ProjectPatch, ProjectTransaction, ReferenceView, SemanticCanvasEdit, SemanticCanvasMount,
    SemanticEntityRequest, SemanticInputBindingRequest, SemanticInputRemoval, SemanticMediaImport,
    SemanticMediaMount, SemanticSnapshot, SymbolId, ViewPatch, WorkspacePath,
};
use types::CancellationToken;

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="primary" src="media/imports/portrait.png" name="正面照" />
  </variant>
</entity>
"#;

const GENERATION_XML: &str = r#"<video-gen id="shot" name="街景">
  <params model="image-preview" provider="studio" />
  <prompt>@{linxiao} 站在门口。</prompt>
</video-gen>
"#;

const TEXT_GENERATION_XML: &str = r#"<text-gen id="talk" name="旁白">
  <params model="text-preview" provider="studio" />
  <prompt>@{linxiao} 推门。</prompt>
</text-gen>
"#;

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

async fn create_project(handle: &AppHandle, temp: &tempfile::TempDir) -> WorkspacePath {
    let directory = temp.path().join("semantic-canvas");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory, "Canvas API")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    path("canvases/main.json")
}

async fn write(handle: &AppHandle, text: &str, contents: &str) {
    handle
        .write_project_file(&path(text), contents, None)
        .await
        .expect("write project file");
}

async fn write_bytes(handle: &AppHandle, text: &str, contents: Vec<u8>) {
    let epoch = handle.project_epoch().expect("project epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path(text),
                contents,
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write project bytes");
}

async fn refresh(handle: &AppHandle) -> std::sync::Arc<SemanticSnapshot> {
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    handle.semantic_snapshot().expect("semantic snapshot")
}

async fn read(handle: &AppHandle, text: &str) -> String {
    let bytes = handle
        .read_project_file(&path(text))
        .await
        .expect("read project file");
    String::from_utf8(bytes).expect("utf-8 project file")
}

fn reference_node(id: &str, target: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Reference(ReferenceView::new(target.to_owned()).expect("reference target")),
        Point::new(x, y).expect("point"),
    )
}

#[tokio::test]
async fn open_returns_the_document_revision_and_snapshot_version() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    write(&handle, "entities/linxiao.xml", ENTITY_XML).await;
    let snapshot = refresh(&handle).await;

    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    assert_eq!(view.path(), &canvas);
    assert_eq!(view.document().id(), "main");
    assert_eq!(view.snapshot_version(), snapshot.version());
    assert_eq!(
        view.revision().as_str(),
        handle
            .semantic_source_revision(&canvas)
            .expect("revision")
            .expect("source revision")
            .as_str()
    );
}

#[tokio::test]
async fn checked_canvas_edits_commit_one_undo_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    write(&handle, "entities/linxiao.xml", ENTITY_XML).await;
    refresh(&handle).await;
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");

    let edit = SemanticCanvasEdit::new(canvas.clone())
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::AddNode {
            index: 0,
            node: reference_node("c1", "linxiao", 20.0, 30.0),
        });
    let receipt = handle
        .apply_semantic_canvas_edit(edit, CancellationToken::new())
        .await
        .expect("canvas edit");
    assert_eq!(receipt.node_ids().len(), 1);
    let text = read(&handle, "canvases/main.json").await;
    assert!(text.contains("\"id\": \"c1\""));
    assert!(text.contains("\"target\": \"linxiao\""));

    let stale = SemanticCanvasEdit::new(canvas)
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::AddNode {
            index: 0,
            node: reference_node("c2", "linxiao", 0.0, 0.0),
        });
    let error = match handle
        .apply_semantic_canvas_edit(stale, CancellationToken::new())
        .await
    {
        Ok(_) => panic!("stale edit accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    let text = read(&handle, "canvases/main.json").await;
    assert!(!text.contains("\"id\": \"c1\""));
}

#[tokio::test]
async fn create_entity_on_canvas_is_one_transaction_and_one_undo() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;

    let mount = SemanticCanvasMount::new(canvas.clone(), Point::new(120.0, 80.0).expect("point"));
    let mounted = handle
        .create_semantic_entity_on_canvas(
            SemanticEntityRequest::new("师父", "character"),
            mount,
            CancellationToken::new(),
        )
        .await
        .expect("create and mount");
    let entity_path = mounted.entity().path().as_str().to_owned();
    let node_id = mounted
        .canvas()
        .node_ids()
        .first()
        .expect("mounted node")
        .as_str()
        .to_owned();
    assert!(read(&handle, &entity_path).await.contains("师父"));
    let text = read(&handle, "canvases/main.json").await;
    assert!(text.contains(&format!("\"id\": \"{node_id}\"")));
    assert!(text.contains(&format!(
        "\"target\": \"{}\"",
        mounted.entity().id().as_str()
    )));

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(handle.read_project_file(&path(&entity_path)).await.is_err());
    let text = read(&handle, "canvases/main.json").await;
    assert!(!text.contains(&format!("\"id\": \"{node_id}\"")));
}

#[tokio::test]
async fn role_bindings_replace_single_value_roles() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "entities/linxiao.xml", ENTITY_XML).await;
    write_bytes(
        &handle,
        "media/imports/portrait.png",
        vec![0x89, b'P', b'N', b'G'],
    )
    .await;
    write(&handle, "nodes/shot.xml", GENERATION_XML).await;
    refresh(&handle).await;
    let shot = SymbolId::parse("shot").expect("node id");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "first-frame", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("first binding");
    let text = read(&handle, "nodes/shot.xml").await;
    assert!(text.contains("<inputs>"));
    assert!(text.contains("role=\"first-frame\" target=\"linxiao\""));

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "reference-image", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("second binding");
    let text = read(&handle, "nodes/shot.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"linxiao\""));
    assert!(text.contains("role=\"reference-image\" target=\"linxiao\""));

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "first-frame", "linxiao/default"),
            CancellationToken::new(),
        )
        .await
        .expect("replacement binding");
    let text = read(&handle, "nodes/shot.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"linxiao/default\""));
    assert!(!text.contains("role=\"first-frame\" target=\"linxiao\""));
    assert!(text.contains("role=\"reference-image\" target=\"linxiao\""));

    let error = handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot, "first-frame", "missing"),
            CancellationToken::new(),
        )
        .await
        .expect_err("missing target rejected");
    assert!(error.code().as_str().starts_with("project_model.ref."));
}

#[tokio::test]
async fn text_generation_accepts_an_attachment_binding() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "entities/linxiao.xml", ENTITY_XML).await;
    write_bytes(
        &handle,
        "media/imports/portrait.png",
        vec![0x89, b'P', b'N', b'G'],
    )
    .await;
    write(&handle, "nodes/talk.xml", TEXT_GENERATION_XML).await;
    refresh(&handle).await;
    let talk = SymbolId::parse("talk").expect("node id");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(talk, "attachment", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("attachment binding");
    let text = read(&handle, "nodes/talk.xml").await;
    assert!(text.contains("role=\"attachment\" target=\"linxiao\""));
}

#[tokio::test]
async fn removing_a_projection_line_deletes_the_matching_input() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(&handle, "entities/linxiao.xml", ENTITY_XML).await;
    write_bytes(
        &handle,
        "media/imports/portrait.png",
        vec![0x89, b'P', b'N', b'G'],
    )
    .await;
    write(&handle, "nodes/shot.xml", GENERATION_XML).await;
    refresh(&handle).await;
    let shot = SymbolId::parse("shot").expect("node id");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "first-frame", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("first binding");
    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "reference-image", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("second binding");

    handle
        .remove_semantic_generation_inputs(
            vec![SemanticInputRemoval::new(
                shot,
                vec!["first-frame".to_owned()],
                "linxiao",
            )],
            CancellationToken::new(),
        )
        .await
        .expect("input removed");
    let text = read(&handle, "nodes/shot.xml").await;
    assert!(!text.contains("role=\"first-frame\""));
    assert!(text.contains("role=\"reference-image\" target=\"linxiao\""));

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    let text = read(&handle, "nodes/shot.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"linxiao\""));
}

#[tokio::test]
async fn viewport_updates_do_not_enter_undo() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    let viewport = app::Viewport::new(12.0, 34.0, 1.5).expect("viewport");
    handle
        .set_semantic_canvas_viewport(canvas.clone(), viewport)
        .await
        .expect("viewport saved");
    let state = handle.local_project_state().expect("local state");
    assert_eq!(state.viewport(canvas.as_str()), Some(viewport));
    assert!(handle.undo_project().await.expect("undo").is_none());
}

#[tokio::test]
async fn imported_media_mounts_as_one_undo_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    let source = temp.path().join("portrait.png");
    std::fs::write(&source, b"png").expect("source media");
    let imported = handle
        .import_semantic_media(SemanticMediaImport::new(source), CancellationToken::new())
        .await
        .expect("import media");
    assert!(imported.path().as_str().starts_with("media/imports/"));
    assert!(
        temp.path()
            .join("semantic-canvas")
            .join(imported.path().as_str())
            .is_file()
    );
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("open canvas");
    let mounted = handle
        .mount_semantic_media(
            SemanticMediaMount::new(
                canvas.clone(),
                view.revision().clone(),
                imported.path().clone(),
                Point::new(40.0, 60.0).expect("point"),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("mount media");
    assert_eq!(mounted.node_ids().len(), 1);
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("reopen canvas");
    assert!(view.document().nodes().iter().any(|node| matches!(
        node.data(),
        CanvasNodeData::Media(media) if media.src() == imported.path().as_str()
    )));
    handle.undo_project().await.expect("undo");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas after undo");
    assert!(
        !view
            .document()
            .nodes()
            .iter()
            .any(|node| matches!(node.data(), CanvasNodeData::Media(_)))
    );
}
