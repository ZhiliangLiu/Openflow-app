use ui::bench_fixtures::{build_dense_canvas_fixture, build_million_char_session_fixture};
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

#[test]
fn dense_canvas_fixture_has_nodes_and_edges() {
    let document = build_dense_canvas_fixture(1000, 3000, 0.10);
    assert_eq!(document.nodes().len(), 1000);
    assert!(!document.edges().is_empty());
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
