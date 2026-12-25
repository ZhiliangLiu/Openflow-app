use crate::common;

use app::{
    AppHandle, CanvasDocument, CanvasNode, CanvasNodeData, CreativeDefaults, GenerationKind,
    NewSemanticProject, NodeId, NodeLayout, Point, ProjectPatch, ProjectTransaction,
    SemanticCanvasEdit,
    SemanticCanvasMount, SemanticGenerationModel,
    SemanticGenerationNodeRequest, SemanticImageDrop, SemanticImagePlacement,
    SemanticInputBindingRequest, SemanticInputRemoval, SemanticMediaImport, SemanticMediaMount,
    SemanticNodeTarget, SemanticSnapshot, SymbolId, ViewPatch, WorkspacePath,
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

fn path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse(value).expect("node"),
    )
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
    path("canvases/main/canvas.json")
}

async fn write(handle: &AppHandle, text: &str, contents: &str) {
    handle
        .write_project_file(&path(text), contents, None)
        .await
        .expect("write project file");
}

async fn write_bytes(handle: &AppHandle, text: &str, contents: Vec<u8>) {
    let epoch = handle.project_epoch().expect("project epoch");
    let expected = handle
        .semantic_source_revision(&path(text))
        .expect("source revision");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path(text),
                contents,
                expected,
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

fn note_node(id: &str, text: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Note(app::NoteContent::new(text.to_owned())),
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
            node: note_node("c1", "keep", 20.0, 30.0),
        });
    let receipt = handle
        .apply_semantic_canvas_edit(edit, CancellationToken::new())
        .await
        .expect("canvas edit");
    assert_eq!(receipt.node_ids().len(), 1);
    let text = read(&handle, "canvases/main/canvas.json").await;
    assert!(text.contains("\"id\": \"c1\""));
    assert!(text.contains("\"text\": \"keep\""));

    let stale = SemanticCanvasEdit::new(canvas)
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::AddNode {
            index: 0,
            node: note_node("c2", "stale", 0.0, 0.0),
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
    let text = read(&handle, "canvases/main/canvas.json").await;
    assert!(!text.contains("\"id\": \"c1\""));
}

#[tokio::test]
async fn moving_several_cards_in_one_edit_is_one_undo_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let base = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_nodes(vec![
            note_node("first", "first", 0.0, 0.0),
            note_node("second", "second", 100.0, 0.0),
            note_node("third", "third", 200.0, 0.0),
        ])
        .expect("nodes");
    write_bytes(
        &handle,
        "canvases/main/canvas.json",
        base.to_bytes().expect("canvas bytes"),
    )
    .await;
    let before = read(&handle, "canvases/main/canvas.json").await;
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");

    let patches = ["first", "second", "third"]
        .into_iter()
        .zip([400.0, 800.0, 1200.0])
        .map(|(id, y)| ViewPatch::MoveNode {
            node: NodeId::parse(id).expect("node id"),
            position: Point::new(50.0, y).expect("point"),
        })
        .collect();
    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas)
                .expected_revision(view.revision().clone())
                .rebase_layout_only(true)
                .with_patches(patches),
            CancellationToken::new(),
        )
        .await
        .expect("moved cards");
    assert_ne!(read(&handle, "canvases/main/canvas.json").await, before);

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(read(&handle, "canvases/main/canvas.json").await, before);
}

#[tokio::test]
async fn layout_only_rebase_applies_on_latest_and_skips_deleted_nodes() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let keep = NodeId::parse("keep").expect("keep id");
    let moved = NodeId::parse("moved").expect("moved id");
    let deleted = NodeId::parse("deleted").expect("deleted id");
    let base = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_nodes(vec![
            note_node("keep", "original", 0.0, 0.0),
            note_node("deleted", "delete me", 100.0, 0.0),
            note_node("moved", "move me", 200.0, 0.0),
        ])
        .expect("nodes");
    write_bytes(
        &handle,
        "canvases/main/canvas.json",
        base.to_bytes().expect("canvas bytes"),
    )
    .await;
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");

    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas.clone())
                .expected_revision(view.revision().clone())
                .with_patches(vec![
                    ViewPatch::AddNode {
                        index: 3,
                        node: note_node("new", "assistant", 300.0, 0.0),
                    },
                    ViewPatch::RemoveNode {
                        node: deleted.clone(),
                    },
                    ViewPatch::SetData {
                        node: keep.clone(),
                        data: CanvasNodeData::Note(app::NoteContent::new(
                            "assistant text".to_owned(),
                        )),
                    },
                ]),
            CancellationToken::new(),
        )
        .await
        .expect("concurrent edit");

    let receipt = handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas.clone())
                .expected_revision(view.revision().clone())
                .rebase_layout_only(true)
                .with_patches(vec![
                    ViewPatch::MoveNode {
                        node: moved.clone(),
                        position: Point::new(500.0, 600.0).expect("point"),
                    },
                    ViewPatch::MoveNode {
                        node: deleted.clone(),
                        position: Point::new(700.0, 800.0).expect("point"),
                    },
                    ViewPatch::ResizeNode {
                        node: keep.clone(),
                        size: app::Size::new(320.0, 180.0).expect("size"),
                    },
                ]),
            CancellationToken::new(),
        )
        .await
        .expect("rebased layout edit");

    assert!(receipt.rebased());
    assert_eq!(
        receipt.applied_nodes(),
        [moved.clone(), keep.clone()].as_slice()
    );
    assert_eq!(receipt.skipped_nodes(), [deleted.clone()].as_slice());
    assert_ne!(receipt.revision(), view.revision());
    let latest_view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("latest canvas view");
    assert_eq!(receipt.revision(), latest_view.revision());
    assert!(
        receipt
            .latest_node_ids()
            .iter()
            .any(|id| id.as_str() == "new")
    );

    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert_eq!(
        document
            .node(&moved)
            .expect("moved node")
            .position(),
        Point::new(500.0, 600.0).expect("point")
    );
    let keep_node = document.node(&keep).expect("keep node");
    assert_eq!(keep_node.position(), Point::new(0.0, 0.0).expect("point"));
    assert_eq!(keep_node.size(), Some(app::Size::new(320.0, 180.0).expect("size")));
    assert!(matches!(
        keep_node.data(),
        CanvasNodeData::Note(note) if note.text() == "assistant text"
    ));
    let added = document.node(&NodeId::parse("new").expect("new id")).expect("new node");
    assert!(matches!(
        added.data(),
        CanvasNodeData::Note(note) if note.text() == "assistant"
    ));
    assert!(document.node(&deleted).is_none());

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert_eq!(
        document
            .node(&moved)
            .expect("moved node")
            .position(),
        Point::new(200.0, 0.0).expect("point")
    );
    let keep_node = document.node(&keep).expect("keep node");
    assert_eq!(keep_node.size(), None);
    assert!(matches!(
        keep_node.data(),
        CanvasNodeData::Note(note) if note.text() == "assistant text"
    ));
    assert!(
        document
            .node(&NodeId::parse("new").expect("new id"))
            .is_some()
    );
    assert!(document.node(&deleted).is_none());

    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert_eq!(
        document
            .node(&moved)
            .expect("moved node")
            .position(),
        Point::new(500.0, 600.0).expect("point")
    );
    assert_eq!(
        document.node(&keep).expect("keep node").size(),
        Some(app::Size::new(320.0, 180.0).expect("size"))
    );
}

#[tokio::test]
async fn mixed_canvas_edit_with_stale_revision_still_conflicts() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let base = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_nodes(vec![note_node("target", "move me", 20.0, 30.0)])
        .expect("nodes");
    write_bytes(
        &handle,
        "canvases/main/canvas.json",
        base.to_bytes().expect("canvas bytes"),
    )
    .await;
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas.clone())
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode {
                    index: 1,
                    node: note_node("assistant", "added", 300.0, 0.0),
                }),
            CancellationToken::new(),
        )
        .await
        .expect("concurrent edit");

    let error = match handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas)
                .expected_revision(view.revision().clone())
                .rebase_layout_only(true)
                .with_patches(vec![
                    ViewPatch::MoveNode {
                        node: NodeId::parse("target").expect("target id"),
                        position: Point::new(400.0, 500.0).expect("point"),
                    },
                    ViewPatch::AddNode {
                        index: 2,
                        node: note_node("mixed", "mixed", 0.0, 0.0),
                    },
                ]),
            CancellationToken::new(),
        )
        .await
    {
        Ok(_) => panic!("mixed stale edit accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert_eq!(
        document
            .node(&NodeId::parse("target").expect("target id"))
            .expect("target node")
            .position(),
        Point::new(20.0, 30.0).expect("point")
    );
    assert!(
        document
            .node(&NodeId::parse("assistant").expect("assistant id"))
            .is_some()
    );
    assert!(
        document
            .node(&NodeId::parse("mixed").expect("mixed id"))
            .is_none()
    );
}

#[tokio::test]
async fn layout_edit_without_rebase_opt_in_keeps_strict_conflict() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let base = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_nodes(vec![note_node("target", "keep", 20.0, 30.0)])
        .expect("nodes");
    write_bytes(
        &handle,
        "canvases/main/canvas.json",
        base.to_bytes().expect("canvas bytes"),
    )
    .await;
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas.clone())
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode {
                    index: 1,
                    node: note_node("assistant", "added", 300.0, 0.0),
                }),
            CancellationToken::new(),
        )
        .await
        .expect("concurrent edit");

    let error = match handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas)
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::MoveNode {
                    node: NodeId::parse("target").expect("target id"),
                    position: Point::new(400.0, 500.0).expect("point"),
                }),
            CancellationToken::new(),
        )
        .await
    {
        Ok(_) => panic!("stale edit without opt-in accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert_eq!(
        document
            .node(&NodeId::parse("target").expect("target id"))
            .expect("target node")
            .position(),
        Point::new(20.0, 30.0).expect("point")
    );
}

#[tokio::test]
async fn create_generation_node_on_canvas_writes_node_file_and_layout_in_one_transaction() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let epoch = handle.project_epoch().expect("epoch");
    let mount = SemanticCanvasMount::new(canvas.clone(), Point::new(120.0, 80.0).expect("point"));
    let created = handle
        .create_generation_node(
            SemanticGenerationNodeRequest::new(epoch, "Shot", GenerationKind::Image)
                .with_model(SemanticGenerationModel::explicit("studio", "image-preview")),
            SemanticNodeTarget::canvas(canvas.clone()),
            Some(mount),
            CancellationToken::new(),
        )
        .await
        .expect("create generation node");
    assert!(read(&handle, created.path().as_str()).await.contains("id=\"shot\""));
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    let card_id = app::NodeId::parse("shot").expect("card id");
    let layout = document.layout(&card_id).expect("layout entry");
    assert_eq!(layout.position(), Point::new(120.0, 80.0).expect("point"));
    assert_eq!(created.canvas().expect("canvas receipt").node_ids(), [card_id]);

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert!(handle.read_project_file(created.path()).await.is_err());
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert!(document.layout(&app::NodeId::parse("shot").expect("card id")).is_none());
}

#[tokio::test]
async fn saving_canvas_prunes_stale_layout_entries() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    write(
        &handle,
        "canvases/main/nodes/shot.xml",
        "<image-gen id=\"shot\" name=\"Shot\">\n  <params model=\"image-preview\" provider=\"studio\" />\n  <prompt>shot</prompt>\n</image-gen>\n",
    )
    .await;
    refresh(&handle).await;
    let shot = NodeId::parse("shot").expect("shot id");
    let ghost = NodeId::parse("ghost").expect("ghost id");
    let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_layout(vec![
            NodeLayout::new(shot.clone(), Point::new(0.0, 0.0).expect("point")),
            NodeLayout::new(ghost.clone(), Point::new(200.0, 0.0).expect("point")),
        ])
        .expect("layout")
        .with_nodes(vec![note_node("note-1", "note", 400.0, 0.0)])
        .expect("nodes");
    std::fs::write(
        temp.path().join("semantic-canvas/canvases/main/canvas.json"),
        document.to_bytes().expect("canvas bytes"),
    )
    .expect("canvas written");

    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    let edit = SemanticCanvasEdit::new(canvas.clone())
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::MoveNode {
            node: shot.clone(),
            position: Point::new(64.0, 32.0).expect("point"),
        });
    handle
        .apply_semantic_canvas_edit(edit, CancellationToken::new())
        .await
        .expect("canvas edit saved");

    let text = read(&handle, "canvases/main/canvas.json").await;
    let saved = CanvasDocument::parse(text.as_bytes()).expect("saved canvas parsed");
    assert_eq!(
        saved.layout(&shot).expect("shot layout").position(),
        Point::new(64.0, 32.0).expect("point")
    );
    assert!(saved.layout(&ghost).is_none());
    assert!(saved.node(&NodeId::parse("note-1").expect("note id")).is_some());
}

#[tokio::test]
async fn opening_canvas_with_ref_node_or_version_two_is_refused() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    let root = temp.path().join("semantic-canvas/canvases/main/canvas.json");
    let version_two = br#"{"openflowCanvas":true,"version":2,"id":"main","name":"Main","nodes":[]}"#;
    std::fs::write(&root, version_two).expect("version two written");
    let error = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect_err("version two must be refused");
    assert_eq!(error.code().as_str(), "canvas.invalid_document");

    let with_ref = br#"{"openflowCanvas":true,"version":3,"id":"main","name":"Main","layout":{},"nodes":[{"id":"c1","type":"ref","position":{"x":0,"y":0},"data":{"target":"linxiao"}}]}"#;
    std::fs::write(&root, with_ref).expect("ref canvas written");
    let error = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect_err("ref node must be refused");
    assert_eq!(error.code().as_str(), "canvas.invalid_document");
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
    write(&handle, "canvases/main/nodes/shot.xml", GENERATION_XML).await;
    refresh(&handle).await;
    let shot = node_key("shot");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "first-frame", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("first binding");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(text.contains("<inputs>"));
    assert!(text.contains("role=\"first-frame\" target=\"linxiao\""));

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "reference-image", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("second binding");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"linxiao\""));
    assert!(text.contains("role=\"reference-image\" target=\"linxiao\""));

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot.clone(), "first-frame", "linxiao/default"),
            CancellationToken::new(),
        )
        .await
        .expect("replacement binding");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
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
async fn video_frame_and_sequence_bindings_accept_pending_video_nodes() {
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
    write(
        &handle,
        "canvases/main/nodes/shot_a.xml",
        r#"<video-gen id="shot_a" name="First">
  <params model="video-preview" provider="studio" duration="5" />
  <prompt>First.</prompt>
</video-gen>
"#,
    )
    .await;
    write(
        &handle,
        "canvases/main/nodes/shot_b.xml",
        r#"<video-gen id="shot_b" name="Second">
  <params model="video-preview" provider="studio" duration="5" />
  <prompt>Second.</prompt>
</video-gen>
"#,
    )
    .await;
    refresh(&handle).await;
    let shot_b = node_key("shot_b");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot_b.clone(), "first-frame", "shot_a#last"),
            CancellationToken::new(),
        )
        .await
        .expect("pending frame binding");
    let text = read(&handle, "canvases/main/nodes/shot_b.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"shot_a#last\""));

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot_b.clone(), "first-frame", "shot_a#t=2.5s"),
            CancellationToken::new(),
        )
        .await
        .expect("specific frame binding");
    let text = read(&handle, "canvases/main/nodes/shot_b.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"shot_a#t=2.5s\""));
    assert!(!text.contains("target=\"shot_a#last\""));

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot_b.clone(), "sequence", "shot_a"),
            CancellationToken::new(),
        )
        .await
        .expect("sequence binding");
    let text = read(&handle, "canvases/main/nodes/shot_b.xml").await;
    assert!(text.contains("role=\"sequence\" target=\"shot_a\""));

    let wrong_target = handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot_b.clone(), "sequence", "linxiao"),
            CancellationToken::new(),
        )
        .await;
    assert!(wrong_target.is_err());

    let frame_video = handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(shot_b, "reference-video", "shot_a#last"),
            CancellationToken::new(),
        )
        .await;
    assert!(frame_video.is_err());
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
    write(&handle, "canvases/main/nodes/shot.xml", GENERATION_XML).await;
    refresh(&handle).await;
    let shot = node_key("shot");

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
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(!text.contains("role=\"first-frame\""));
    assert!(text.contains("role=\"reference-image\" target=\"linxiao\""));

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    let text = read(&handle, "canvases/main/nodes/shot.xml").await;
    assert!(text.contains("role=\"first-frame\" target=\"linxiao\""));
}

#[tokio::test]
async fn binding_a_role_replaces_a_self_closing_inputs_element() {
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
    write(
        &handle,
        "canvases/main/nodes/poster.xml",
        r#"<image-gen id="poster" name="海报">
  <params model="image-preview" provider="studio" />
  <inputs />
  <prompt>@{linxiao} 站在门口。</prompt>
</image-gen>
"#,
    )
    .await;
    refresh(&handle).await;
    let poster = node_key("poster");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(poster, "reference-image", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("input bound");

    let text = read(&handle, "canvases/main/nodes/poster.xml").await;
    assert!(!text.contains("<inputs />"));
    assert!(text.contains("<ref role=\"reference-image\" target=\"linxiao\" />"));
    assert_eq!(text.matches("<ref ").count(), 1);
}

#[tokio::test]
async fn binding_a_role_ignores_commented_out_inputs() {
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
    let comment =
        "<!-- example: <inputs><ref role=\"reference-image\" target=\"inn\" /></inputs> -->";
    write(
        &handle,
        "canvases/main/nodes/poster.xml",
        &format!(
            r#"<image-gen id="poster" name="海报">
  <params model="image-preview" provider="studio" />
  {comment}
  <prompt>@{{linxiao}} 站在门口。</prompt>
</image-gen>
"#
        ),
    )
    .await;
    refresh(&handle).await;
    let poster = node_key("poster");

    handle
        .bind_semantic_generation_input(
            SemanticInputBindingRequest::new(poster, "reference-image", "linxiao"),
            CancellationToken::new(),
        )
        .await
        .expect("input bound");

    let text = read(&handle, "canvases/main/nodes/poster.xml").await;
    assert!(text.contains(comment), "the comment must stay untouched");
    assert_eq!(text.matches("<ref ").count(), 2);
}

#[tokio::test]
async fn removing_one_selector_keeps_the_other_binding() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    create_project(&handle, &temp).await;
    write(
        &handle,
        "entities/hero.xml",
        r#"<entity id="hero" kind="character" name="Hero">
  <variant id="default" name="Young">
    <desc>Black hair.</desc>
  </variant>
  <variant id="armor" name="Armored">
    <desc>Steel plate.</desc>
  </variant>
</entity>
"#,
    )
    .await;
    write(
        &handle,
        "canvases/main/nodes/poster.xml",
        r#"<image-gen id="poster" name="Poster">
  <params model="image-preview" provider="studio" />
  <inputs>
    <ref role="reference-image" target="hero/default" />
    <ref role="reference-image" target="hero/armor" />
  </inputs>
  <prompt>poster</prompt>
</image-gen>
"#,
    )
    .await;
    refresh(&handle).await;
    let poster = node_key("poster");

    handle
        .remove_semantic_generation_inputs(
            vec![SemanticInputRemoval::new(
                poster,
                vec!["reference-image".to_owned()],
                "hero/armor",
            )],
            CancellationToken::new(),
        )
        .await
        .expect("input removed");

    let text = read(&handle, "canvases/main/nodes/poster.xml").await;
    assert!(!text.contains("target=\"hero/armor\""));
    assert!(text.contains("target=\"hero/default\""));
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
async fn image_drop_as_media_nodes_is_one_undo_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let before = read(&handle, "canvases/main/canvas.json").await;
    let first = temp.path().join("first.png");
    let second = temp.path().join("second.png");
    std::fs::write(&first, b"first-image").expect("first image");
    std::fs::write(&second, b"second-image").expect("second image");

    let request = SemanticImageDrop::new(
        canvas,
        Point::new(64.0, 72.0).expect("point"),
        vec![first, second],
        SemanticImagePlacement::MediaNode,
    );
    let dropped = handle
        .place_semantic_images_on_canvas(request, CancellationToken::new())
        .await
        .expect("drop media nodes");
    assert_eq!(dropped.canvas().node_ids().len(), 2);
    assert!(dropped.entities().is_empty());

    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert_eq!(document.nodes().len(), 2);
    let positions = document
        .nodes()
        .iter()
        .map(|node| (node.position().x(), node.position().y()))
        .collect::<Vec<_>>();
    assert_eq!(positions, vec![(64.0, 72.0), (64.0 + 288.0, 72.0)]);
    let imported = document
        .nodes()
        .iter()
        .filter_map(|node| match node.data() {
            CanvasNodeData::Media(media) => Some(media.src().to_owned()),
            CanvasNodeData::Note(_) => None,
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(imported.len(), 2);
    for media_path in &imported {
        handle
            .read_project_file(&path(media_path))
            .await
            .expect("imported media readable");
    }

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(read(&handle, "canvases/main/canvas.json").await, before);
    for media_path in imported {
        assert!(handle.read_project_file(&path(&media_path)).await.is_err());
    }
}

#[tokio::test]
async fn image_drop_as_entities_is_one_undo_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let before = read(&handle, "canvases/main/canvas.json").await;
    let first = temp.path().join("林霄.png");
    let second = temp.path().join("shadow.png");
    std::fs::write(&first, b"hero-image").expect("hero image");
    std::fs::write(&second, b"shadow-image").expect("shadow image");

    let request = SemanticImageDrop::new(
        canvas,
        Point::new(40.0, 60.0).expect("point"),
        vec![first, second],
        SemanticImagePlacement::Entity,
    )
    .with_category("character");
    let dropped = handle
        .place_semantic_images_on_canvas(request, CancellationToken::new())
        .await
        .expect("drop entities");
    assert!(dropped.canvas().node_ids().is_empty());
    assert_eq!(dropped.entities().len(), 2);
    for (entity, expected_name) in dropped.entities().iter().zip(["林霄", "shadow"]) {
        let text = read(&handle, entity.path().as_str()).await;
        assert!(text.contains("kind=\"character\""));
        assert!(text.contains(&format!("name=\"{expected_name}\"")));
        assert!(text.contains(&format!(
            "media/imports/{}-primary.png",
            entity.id().as_str()
        )));
        handle
            .read_project_file(&path(&format!(
                "media/imports/{}-primary.png",
                entity.id().as_str()
            )))
            .await
            .expect("entity media readable");
    }
    let text = read(&handle, "canvases/main/canvas.json").await;
    let document = CanvasDocument::parse(text.as_bytes()).expect("canvas parsed");
    assert!(document.nodes().is_empty());
    assert!(document.layouts().is_empty());

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(read(&handle, "canvases/main/canvas.json").await, before);
    for entity in dropped.entities() {
        assert!(handle.read_project_file(entity.path()).await.is_err());
        assert!(
            handle
                .read_project_file(&path(&format!(
                    "media/imports/{}-primary.png",
                    entity.id().as_str()
                )))
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn image_drop_refuses_unsupported_files_without_writing() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let before = read(&handle, "canvases/main/canvas.json").await;
    let valid = temp.path().join("valid.png");
    let source = temp.path().join("notes.txt");
    std::fs::write(&valid, b"image").expect("image file");
    std::fs::write(&source, b"not an image").expect("text file");

    let request = SemanticImageDrop::new(
        canvas.clone(),
        Point::new(10.0, 20.0).expect("point"),
        vec![valid.clone(), source],
        SemanticImagePlacement::MediaNode,
    );
    let error = match handle
        .place_semantic_images_on_canvas(request, CancellationToken::new())
        .await
    {
        Ok(_) => panic!("unsupported file accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "agent.attachment_invalid");
    assert_eq!(read(&handle, "canvases/main/canvas.json").await, before);
    let imports = temp
        .path()
        .join("semantic-canvas")
        .join("media")
        .join("imports");
    if let Ok(entries) = std::fs::read_dir(&imports) {
        assert_eq!(entries.count(), 0);
    }

    let missing = temp.path().join("missing.png");
    let request = SemanticImageDrop::new(
        canvas,
        Point::new(10.0, 20.0).expect("point"),
        vec![valid, missing],
        SemanticImagePlacement::Entity,
    );
    let error = match handle
        .place_semantic_images_on_canvas(request, CancellationToken::new())
        .await
    {
        Ok(_) => panic!("missing file accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), "agent.attachment_read_failed");
    assert_eq!(read(&handle, "canvases/main/canvas.json").await, before);
}

#[tokio::test]
async fn cancelled_image_drop_writes_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let canvas = create_project(&handle, &temp).await;
    refresh(&handle).await;
    let before = read(&handle, "canvases/main/canvas.json").await;
    let source = temp.path().join("cancel.png");
    std::fs::write(&source, b"cancelled-image").expect("image file");

    for placement in [
        SemanticImagePlacement::MediaNode,
        SemanticImagePlacement::Entity,
    ] {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let request = SemanticImageDrop::new(
            canvas.clone(),
            Point::new(10.0, 20.0).expect("point"),
            vec![source.clone()],
            placement,
        );
        let result = handle
            .place_semantic_images_on_canvas(request, cancel)
            .await;
        assert!(result.is_err(), "a cancelled drop must fail");
        assert_eq!(read(&handle, "canvases/main/canvas.json").await, before);
    }
    let imports = temp
        .path()
        .join("semantic-canvas")
        .join("media")
        .join("imports");
    if let Ok(entries) = std::fs::read_dir(&imports) {
        assert_eq!(entries.count(), 0);
    }
}

#[tokio::test]
async fn rename_entity_media_updates_only_name_and_undoes() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let _canvas = create_project(&handle, &temp).await;
    write(&handle, "entities/linxiao.xml", ENTITY_XML).await;
    refresh(&handle).await;
    let source_path = path("entities/linxiao.xml");
    let revision = handle
        .semantic_source_revision(&source_path)
        .expect("revision handle")
        .expect("source revision");
    let epoch = handle.project_epoch().expect("epoch");
    let entity = SymbolId::parse("linxiao").expect("entity");
    let variant = SymbolId::parse("default").expect("variant");
    let media = SymbolId::parse("primary").expect("media");

    let error = handle
        .rename_entity_media(
            epoch.clone(),
            entity.clone(),
            variant.clone(),
            media.clone(),
            "   ",
            revision.clone(),
        )
        .await
        .expect_err("blank media name rejected");
    assert_eq!(error.code().as_str(), "project_model.invalid_schema");
    assert_eq!(read(&handle, "entities/linxiao.xml").await, ENTITY_XML);

    handle
        .rename_entity_media(
            epoch.clone(),
            entity.clone(),
            variant.clone(),
            media.clone(),
            "  Hero & \"Two\"  ",
            revision.clone(),
        )
        .await
        .expect("rename entity media");
    let updated = read(&handle, "entities/linxiao.xml").await;
    assert!(updated.contains("name=\"Hero &amp; &quot;Two&quot;\""));
    assert!(updated.contains("id=\"primary\""));
    assert!(updated.contains("src=\"media/imports/portrait.png\""));
    assert!(updated.contains("<desc>黑发微乱。</desc>"));

    let error = handle
        .rename_entity_media(epoch, entity, variant, media, "Next", revision)
        .await
        .expect_err("stale revision refused");
    assert_eq!(error.code().as_str(), "project_model.revision_conflict");
    assert_eq!(read(&handle, "entities/linxiao.xml").await, updated);

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(read(&handle, "entities/linxiao.xml").await, ENTITY_XML);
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

#[tokio::test]
async fn delete_entity_media_moves_unreferenced_files_to_trash_and_undoes_both() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let _canvas = create_project(&handle, &temp).await;
    let entity_xml = r#"<entity id="linxiao" kind="character" name="Lin Xiao">
  <variant id="default" name="Default">
    <desc>Short hair</desc>
    <media id="primary" src="media/imports/portrait.png" name="Portrait" />
  </variant>
</entity>
"#;
    let media = b"portrait-bytes".to_vec();
    write_bytes(&handle, "media/imports/portrait.png", media.clone()).await;
    write(&handle, "entities/linxiao.xml", entity_xml).await;
    refresh(&handle).await;
    let source_path = path("entities/linxiao.xml");
    let media_path = path("media/imports/portrait.png");
    let revision = handle
        .semantic_source_revision(&source_path)
        .expect("revision handle")
        .expect("source revision");
    let epoch = handle.project_epoch().expect("epoch");
    let receipt = handle
        .delete_entity_media(
            epoch,
            SymbolId::parse("linxiao").expect("entity"),
            SymbolId::parse("default").expect("variant"),
            vec![SymbolId::parse("primary").expect("media")],
            revision,
        )
        .await
        .expect("delete entity media");
    assert_eq!(receipt.trashed_files(), std::slice::from_ref(&media_path));
    assert!(receipt.retained_files().is_empty());
    assert!(receipt.receipt().can_undo());
    let project_directory = temp.path().join("semantic-canvas");
    assert!(!project_directory.join("media/imports/portrait.png").exists());
    let updated = read(&handle, "entities/linxiao.xml").await;
    assert!(!updated.contains("<media"));
    assert!(updated.contains("<desc>Short hair</desc>"));
    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    assert_eq!(read(&handle, "entities/linxiao.xml").await, entity_xml);
    assert_eq!(
        std::fs::read(project_directory.join("media/imports/portrait.png"))
            .expect("restored media"),
        media
    );
}

#[tokio::test]
async fn delete_entity_media_retains_files_referenced_elsewhere() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let _canvas = create_project(&handle, &temp).await;
    let media = b"shared-bytes".to_vec();
    write_bytes(&handle, "media/imports/shared.png", media).await;
    write(
        &handle,
        "entities/linxiao.xml",
        r#"<entity id="linxiao" kind="character" name="Lin Xiao">
  <variant id="default" name="Default">
    <desc>Base</desc>
    <media id="primary" src="media/imports/shared.png" name="Shared" />
  </variant>
  <variant id="alt" name="Alt">
    <desc>Alt</desc>
    <media id="other" src="media/imports/shared.png" name="Shared alt" />
  </variant>
</entity>
"#,
    )
    .await;
    refresh(&handle).await;
    let source_path = path("entities/linxiao.xml");
    let media_path = path("media/imports/shared.png");
    let revision = handle
        .semantic_source_revision(&source_path)
        .expect("revision handle")
        .expect("source revision");
    let epoch = handle.project_epoch().expect("epoch");
    let receipt = handle
        .delete_entity_media(
            epoch,
            SymbolId::parse("linxiao").expect("entity"),
            SymbolId::parse("default").expect("variant"),
            vec![SymbolId::parse("primary").expect("media")],
            revision,
        )
        .await
        .expect("delete entity media");
    assert!(receipt.trashed_files().is_empty());
    assert_eq!(receipt.retained_files(), std::slice::from_ref(&media_path));
    assert!(
        temp.path()
            .join("semantic-canvas")
            .join("media/imports/shared.png")
            .is_file()
    );
    let updated = read(&handle, "entities/linxiao.xml").await;
    assert!(!updated.contains("id=\"primary\""));
    assert!(updated.contains("id=\"other\""));
}

#[tokio::test]
async fn delete_entity_media_removes_missing_file_binding_cleanly() {
    let temp = tempfile::tempdir().expect("temp");
    let (_app, handle) = common::start_app(&temp).await;
    let _canvas = create_project(&handle, &temp).await;
    write(
        &handle,
        "entities/linxiao.xml",
        r#"<entity id="linxiao" kind="character" name="Lin Xiao">
  <variant id="default" name="Default">
    <desc>Base</desc>
    <media id="missing" src="media/imports/missing.png" name="Missing" />
  </variant>
</entity>
"#,
    )
    .await;
    refresh(&handle).await;
    let source_path = path("entities/linxiao.xml");
    let revision = handle
        .semantic_source_revision(&source_path)
        .expect("revision handle")
        .expect("source revision");
    let epoch = handle.project_epoch().expect("epoch");
    let receipt = handle
        .delete_entity_media(
            epoch,
            SymbolId::parse("linxiao").expect("entity"),
            SymbolId::parse("default").expect("variant"),
            vec![SymbolId::parse("missing").expect("media")],
            revision,
        )
        .await
        .expect("delete missing media binding");
    assert!(receipt.trashed_files().is_empty());
    assert!(receipt.retained_files().is_empty());
    let updated = read(&handle, "entities/linxiao.xml").await;
    assert!(!updated.contains("<media"));
    assert!(updated.contains("<desc>Base</desc>"));
}
