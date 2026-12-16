use app::test_support::TestAppHarness;
use app::{
    CanvasDocumentV2, CanvasNode, CanvasNodeData, CreativeDefaults, NewSemanticProject, NodeId,
    Point, ReferenceView, SemanticCanvasEdit, ViewPatch, WorkspacePath,
};

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
  </variant>
</entity>
"#;

#[test]
fn real_app_starts_and_lists_projects() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let harness = runtime.block_on(TestAppHarness::start()).expect("harness");
    let handle = harness.handle();
    let projects = runtime
        .block_on(handle.list_projects())
        .expect("list projects");
    assert!(projects.is_empty());
    runtime.block_on(harness.shutdown()).expect("shutdown");
}

#[test]
fn real_app_semantic_canvas_edits_persist_through_ui_surface() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let harness = runtime.block_on(TestAppHarness::start()).expect("harness");
    let handle = harness.handle();
    let directory = harness
        .data_directory()
        .join("project")
        .with_file_name("ui-first-round-project");
    std::fs::create_dir_all(&directory).expect("project directory");
    runtime
        .block_on(handle.create_semantic_project(
            NewSemanticProject::new(directory.clone(), "UI Round").with_creative_defaults(
                CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
            ),
        ))
        .expect("create project");
    let entity_path = WorkspacePath::parse("entities/linxiao.xml").expect("entity path");
    runtime
        .block_on(handle.write_project_file(&entity_path, ENTITY_XML, None))
        .expect("entity written");
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let view = runtime
        .block_on(handle.open_semantic_canvas(&canvas_path))
        .expect("canvas");
    let node = CanvasNode::new(
        NodeId::parse("mounted-linxiao").expect("node id"),
        CanvasNodeData::Reference(
            ReferenceView::new("linxiao".to_owned()).expect("reference view"),
        ),
        Point::new(120.0, 80.0).expect("point"),
    );
    let edit = SemanticCanvasEdit::new(canvas_path.clone())
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::AddNode { index: 0, node });
    runtime
        .block_on(handle.apply_semantic_canvas_edit(edit, Default::default()))
        .expect("canvas edit");
    let bytes = runtime
        .block_on(handle.read_project_file(&canvas_path))
        .expect("canvas file");
    let document = CanvasDocumentV2::parse(&bytes).expect("canvas document");
    assert_eq!(document.nodes().len(), 1);
    assert_eq!(
        document.nodes().first().map(|node| node.id().as_str()),
        Some("mounted-linxiao")
    );
    runtime.block_on(harness.shutdown()).expect("shutdown");
}
