use std::process::ExitCode;
use std::time::Instant;

use ui::bench_fixtures::build_dense_canvas_fixture;
use ui::canvas::projection::ReferenceIndex;
use ui::perf::{BudgetResult, FrameTimer};

fn main() -> ExitCode {
    let mut nodes = 1000usize;
    let mut edges = 3000usize;
    let mut frames = 60usize;
    let mut bench = false;
    let mut check = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--nodes" => {
                nodes = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(nodes)
            }
            "--edges" => {
                edges = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(edges)
            }
            "--frames" => {
                frames = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(frames)
            }
            "--bench" => bench = true,
            "--check-budget" => {
                bench = true;
                check = true;
            }
            _ => {}
        }
    }
    let document = build_dense_canvas_fixture(nodes, edges, 0.10);
    let mut timer = FrameTimer::new(frames);
    let index_started = Instant::now();
    let _index = ReferenceIndex::rebuild(&document);
    let index_ms = index_started.elapsed().as_secs_f64() * 1000.0;
    let mut projection_micros = Vec::new();
    for frame in 0..frames {
        let started = Instant::now();
        let zoom = 0.2 + (frame % 20) as f32 * 0.03;
        let mut visible = 0usize;
        for node in document.nodes() {
            let position = node
                .position()
                .map(|position| (position.x() as f32, position.y() as f32));
            if position.is_some_and(|(x, y)| {
                x * zoom > -4000.0 && x * zoom < 4000.0 && y * zoom > -4000.0 && y * zoom < 4000.0
            }) {
                visible += 1;
            }
        }
        let elapsed = started.elapsed();
        projection_micros.push(elapsed.as_micros() as u64);
        timer.record(elapsed.as_secs_f64() * 1000.0);
        std::hint::black_box(visible);
    }
    let percentiles = timer.percentiles();
    let budget = BudgetResult::check(percentiles, 16.7, 33.0);
    if bench {
        println!(
            "canvas nodes={} edges={} frames={} p50={:.3}ms p95={:.3}ms p99={:.3}ms max={:.3}ms projection_p50={}us index_ms={:.3}",
            nodes,
            edges,
            frames,
            percentiles.p50_ms,
            percentiles.p95_ms,
            percentiles.p99_ms,
            percentiles.max_ms,
            median(&projection_micros),
            index_ms
        );
    }
    if check && !budget.passed {
        eprintln!("canvas budget exceeded");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn median(values: &[u64]) -> u64 {
    let mut values = values.to_vec();
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or(0)
}
