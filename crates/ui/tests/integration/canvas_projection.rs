use std::path::Path;

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CanvasDocumentV2, CanvasNode, CanvasNodeData, CreativeDefaults, NewSemanticProject,
    NodeId, Point, ReferenceView, SemanticSnapshot, WorkspacePath,
};
use ui::canvas::nodes::semantic::{
    ProjectionPurpose, project_semantic_canvas, projection_edge_label,
};

const LOCATION_XML: &str = r#"<entity id="inn" kind="location" name="客栈">
  <summary>雨夜客栈</summary>
  <variant id="default" name="外观">
    <desc>木门与灯笼。</desc>
  </variant>
</entity>
"#;

const IMAGE_XML: &str = r#"<image-gen id="poster" name="客栈海报">
  <params model="poster-preview" provider="studio" />
  <inputs>
    <ref role="reference-image" target="inn" />
  </inputs>
  <prompt>雨夜里的客栈，暖黄灯光。</prompt>
</image-gen>
"#;

fn start_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
}

fn create_project(handle: &AppHandle, runtime: &tokio::runtime::Runtime, directory: &Path) {
    let request = NewSemanticProject::new(directory.to_path_buf(), "Projection")
        .with_creative_defaults(
            CreativeDefaults::new("16:9", "1080p", 24, "zh-CN").expect("creative defaults"),
        );
    runtime
        .block_on(handle.create_semantic_project(request))
        .expect("project created");
}

fn write(handle: &AppHandle, runtime: &tokio::runtime::Runtime, path: &str, text: &str) {
    let path = WorkspacePath::parse(path).expect("workspace path");
    runtime
        .block_on(handle.write_project_file(&path, text, None))
        .expect("file written");
}

fn mounted_canvas() -> CanvasDocumentV2 {
    let node = |id: &str, target: &str, x: f64, y: f64| {
        CanvasNode::new(
            NodeId::parse(id).expect("node id"),
            CanvasNodeData::Reference(ReferenceView::new(target.to_owned()).expect("reference")),
            Point::new(x, y).expect("point"),
        )
    };
    CanvasDocumentV2::new("main".to_owned(), "主画布".to_owned())
        .expect("canvas")
        .with_nodes(vec![
            node("mounted-location", "inn", 0.0, 0.0),
            node("mounted-poster", "poster", 400.0, 0.0),
        ])
        .expect("nodes")
}

#[test]
fn v2_projection_draws_sequence_edges_as_dashed_ordering_links() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/shot_a.xml",
        r#"<video-gen id="shot_a" name="First">
  <params model="video-preview" provider="studio" duration="5" />
  <prompt>First.</prompt>
</video-gen>
"#,
    );
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/shot_b.xml",
        r#"<video-gen id="shot_b" name="Second">
  <params model="video-preview" provider="studio" duration="5" />
  <inputs>
    <ref role="sequence" target="shot_a" />
  </inputs>
  <prompt>Second.</prompt>
</video-gen>
"#,
    );
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot: std::sync::Arc<SemanticSnapshot> =
        handle.semantic_snapshot().expect("semantic snapshot");
    let document = CanvasDocumentV2::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_nodes(vec![
            CanvasNode::new(
                NodeId::parse("mounted-a").expect("node id"),
                CanvasNodeData::Reference(
                    ReferenceView::new("shot_a".to_owned()).expect("reference"),
                ),
                Point::new(0.0, 0.0).expect("point"),
            ),
            CanvasNode::new(
                NodeId::parse("mounted-b").expect("node id"),
                CanvasNodeData::Reference(
                    ReferenceView::new("shot_b".to_owned()).expect("reference"),
                ),
                Point::new(400.0, 0.0).expect("point"),
            ),
        ])
        .expect("nodes");
    let projection = project_semantic_canvas(&document, &snapshot);
    let sequence = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Sequence)
        .collect::<Vec<_>>();
    assert_eq!(sequence.len(), 1);
    let line = sequence[0];
    assert!(line.roles().iter().any(|role| role == "sequence"));
    assert!(projection_edge_label(line).is_some());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn v2_projection_draws_a_structured_input_dependency() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(&handle, &runtime, "entities/inn.xml", LOCATION_XML);
    write(&handle, &runtime, "canvases/main/nodes/poster.xml", IMAGE_XML);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot: std::sync::Arc<SemanticSnapshot> =
        handle.semantic_snapshot().expect("semantic snapshot");

    let projection = project_semantic_canvas(&mounted_canvas(), &snapshot);

    assert_eq!(projection.cards().len(), 2);
    assert!(projection.unresolved().is_empty());
    let input_lines: Vec<_> = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Input)
        .collect();
    assert_eq!(input_lines.len(), 1);
    let line = input_lines.first().expect("input line");
    assert_eq!(line.source().as_str(), "mounted-location");
    assert_eq!(line.target().as_str(), "mounted-poster");
    assert_eq!(line.address(), "inn");
    assert!(line.roles().iter().any(|role| role == "reference-image"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}
