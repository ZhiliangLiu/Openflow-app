use ui::bench_fixtures::{build_dense_semantic_fixture, build_million_char_session_fixture};
use ui::perf::{BudgetResult, FrameTimer, WorkloadCounters};

#[test]
fn dense_semantic_fixture_has_cards_and_projected_lines() {
    let fixture = build_dense_semantic_fixture(1000, 3000).expect("fixture");
    assert_eq!(fixture.canvas.nodes().len(), 1000);
    assert!(fixture.generation_nodes > 0);
    assert!(fixture.lines >= 3000);
    assert_eq!(fixture.files.len(), 1000);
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
