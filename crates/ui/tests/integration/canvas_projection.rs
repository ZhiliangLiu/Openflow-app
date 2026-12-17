use std::path::Path;

use app::test_support::TestAppHarness;
use app::{
    AppHandle, CanvasDocument, CreativeDefaults, NewSemanticProject, NodeId, NodeLayout, Point,
    SemanticSnapshot, WorkspacePath,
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

fn layout_canvas(placements: &[(&str, f64, f64)]) -> CanvasDocument {
    let layouts = placements
        .iter()
        .map(|(id, x, y)| {
            NodeLayout::new(
                NodeId::parse(id).expect("node id"),
                Point::new(*x, *y).expect("point"),
            )
        })
        .collect::<Vec<_>>();
    CanvasDocument::new("main".to_owned(), "主画布".to_owned())
        .expect("canvas")
        .with_layout(layouts)
        .expect("layout")
}

#[test]
fn projection_draws_sequence_edges_as_dashed_ordering_links() {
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
    let document = layout_canvas(&[("shot_a", 0.0, 0.0), ("shot_b", 400.0, 0.0)]);
    let projection = project_semantic_canvas(&document, &snapshot);
    let sequence = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Sequence)
        .collect::<Vec<_>>();
    assert_eq!(sequence.len(), 1);
    let line = sequence[0];
    assert!(line.roles().iter().any(|role| role == "sequence"));
    assert_eq!(line.source().as_str(), "shot_a");
    assert_eq!(line.target().as_str(), "shot_b");
    assert!(projection_edge_label(line).is_some());
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn projection_draws_a_structured_input_dependency_from_the_rail() {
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

    let projection = project_semantic_canvas(&layout_canvas(&[("poster", 400.0, 0.0)]), &snapshot);

    assert_eq!(projection.cards().len(), 2);
    assert!(projection.unresolved().is_empty());
    let input_lines: Vec<_> = projection
        .lines()
        .iter()
        .filter(|line| line.purpose() == ProjectionPurpose::Input)
        .collect();
    assert_eq!(input_lines.len(), 1);
    let line = input_lines.first().expect("input line");
    assert_eq!(line.source().as_str(), "rail:inn");
    assert_eq!(line.target().as_str(), "poster");
    assert_eq!(line.address(), "inn");
    assert!(line.roles().iter().any(|role| role == "reference-image"));
    runtime.block_on(harness.shutdown()).expect("test shutdown");
}

#[test]
fn projection_creates_a_deterministic_card_for_every_node_file_without_layout() {
    let runtime = start_runtime();
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    let directory = tempfile::tempdir().expect("project directory");
    create_project(&handle, &runtime, directory.path());
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/alpha.xml",
        "<image-gen id=\"alpha\" name=\"Alpha\"><params model=\"poster-preview\" provider=\"studio\" /><prompt>A</prompt></image-gen>",
    );
    write(
        &handle,
        &runtime,
        "canvases/main/nodes/beta.xml",
        "<image-gen id=\"beta\" name=\"Beta\"><params model=\"poster-preview\" provider=\"studio\" /><prompt>B</prompt></image-gen>",
    );
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot: std::sync::Arc<SemanticSnapshot> =
        handle.semantic_snapshot().expect("semantic snapshot");
    let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .expect("canvas")
        .with_layout(vec![NodeLayout::new(
            NodeId::parse("stale-ghost").expect("id"),
            Point::new(0.0, 0.0).expect("point"),
        )])
        .expect("layout");
    let first = project_semantic_canvas(&document, &snapshot);
    let second = project_semantic_canvas(&document, &snapshot);
    let stored: Vec<_> = first
        .cards()
        .iter()
        .filter(|card| !card.derived())
        .collect();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].id().as_str(), "alpha");
    assert_eq!(stored[1].id().as_str(), "beta");
    let positions: Vec<Point> = stored.iter().map(|card| card.position()).collect();
    assert_ne!(positions[0], positions[1]);
    assert!(first
        .cards()
        .iter()
        .all(|card| card.id().as_str() != "stale-ghost"));
    assert_eq!(
        positions,
        second
            .cards()
            .iter()
            .filter(|card| !card.derived())
            .map(|card| card.position())
            .collect::<Vec<_>>()
    );
}
