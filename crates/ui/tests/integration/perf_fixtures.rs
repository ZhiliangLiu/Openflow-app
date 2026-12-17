use std::path::Path;

use app::test_support::TestAppHarness;
use app::{AppHandle, CanvasDocument, CreativeDefaults, NewSemanticProject, WorkspacePath};
use tokio::runtime::Runtime;
use ui::bench_fixtures::{build_dense_semantic_fixture, build_million_char_session_fixture};
use ui::canvas::nodes::semantic::{SemanticProjection, project_semantic_canvas};
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

fn start_runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
}

fn write_project_file(handle: &AppHandle, runtime: &Runtime, path: &str, text: &str) {
    let path = WorkspacePath::parse(path).expect("workspace path");
    let revision = handle
        .semantic_source_revision(&path)
        .expect("source revision");
    runtime
        .block_on(handle.write_project_file(&path, text, revision))
        .expect("file written");
}

fn project_fixture(
    runtime: &Runtime,
    directory: &Path,
    canvas: &CanvasDocument,
    files: &[(String, String)],
) -> SemanticProjection {
    let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
    let handle = harness.handle();
    runtime
        .block_on(
            handle.create_semantic_project(
                NewSemanticProject::new(directory.to_path_buf(), "Dense")
                    .with_creative_defaults(CreativeDefaults::default()),
            ),
        )
        .expect("project created");
    for (path, text) in files {
        write_project_file(&handle, runtime, path, text);
    }
    let canvas_bytes = canvas.to_bytes().expect("canvas bytes");
    let canvas_text = String::from_utf8(canvas_bytes).expect("canvas text");
    write_project_file(&handle, runtime, "canvases/main/canvas.json", &canvas_text);
    runtime
        .block_on(handle.refresh_semantic_snapshot())
        .expect("snapshot refreshed");
    let snapshot = handle.semantic_snapshot().expect("semantic snapshot");
    let projection = project_semantic_canvas(canvas, &snapshot);
    runtime.block_on(harness.shutdown()).expect("test shutdown");
    projection
}

#[test]
fn dense_semantic_fixture_builds_the_requested_cards_and_lines() {
    let fixture = build_dense_semantic_fixture(1000, 3000).expect("fixture");
    assert!(fixture.canvas.nodes().is_empty());
    assert_eq!(fixture.canvas.layouts().len(), fixture.generation_nodes);
    assert_eq!(fixture.files.len(), 1000);
    assert_eq!(fixture.generation_nodes, 50);
    assert_eq!(fixture.lines, 3000);
}

#[test]
fn dense_semantic_fixture_projects_every_requested_line() {
    let fixture = build_dense_semantic_fixture(1000, 3000).expect("fixture");
    let runtime = start_runtime();
    let directory = tempfile::tempdir().expect("project directory");
    let projection = project_fixture(&runtime, directory.path(), &fixture.canvas, &fixture.files);
    assert_eq!(projection.cards().len(), 1000);
    assert!(
        projection.unresolved().is_empty(),
        "unresolved mounts: {:?}",
        projection.unresolved()
    );
    assert_eq!(projection.lines().len(), fixture.lines);
}

#[test]
fn million_char_fixture_is_large() {
    let fixture = build_million_char_session_fixture();
    assert!(fixture.total_chars >= 1_000_000);
}

#[test]
fn counters_and_frame_timer() {
    let counters = WorkloadCounters::new();
    let base = counters.snapshot();
    counters.projection_run();
    counters.node_view_model_rebuilt();
    let diff = counters.diff(base);
    assert_eq!(diff.projection_runs, 1);
    assert_eq!(diff.node_view_models_rebuilt, 1);
    let mut timer = FrameTimer::new(10);
    for value in 20..=29 {
        timer.record(f64::from(value));
    }
    let percentiles = timer.percentiles();
    assert_eq!(percentiles.max_ms, 29.0);
    assert!(!BudgetResult::check(percentiles, 16.7, 33.0).passed);
}
