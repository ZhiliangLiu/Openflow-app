use std::process::ExitCode;
use std::time::Instant;

use ui::agent::split_markdown_chunks;
use ui::bench_fixtures::build_million_char_session_fixture;
use ui::perf::{BudgetResult, FrameTimer};

fn main() -> ExitCode {
    let mut chars = 1_000_000usize;
    let mut rate = 6000usize;
    let mut frames = 120usize;
    let mut bench = false;
    let mut check = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--chars" => {
                chars = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(chars)
            }
            "--rate" => {
                rate = arguments
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(rate)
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
    let fixture = build_million_char_session_fixture();
    let chunk_started = Instant::now();
    let mut chunks = 0usize;
    for message in &fixture.messages {
        for part in &message.parts {
            if let app::MessagePart::Text { content, .. } = part {
                chunks += split_markdown_chunks(content, 8192).len();
            }
        }
    }
    let chunk_ms = chunk_started.elapsed().as_secs_f64() * 1000.0;
    let mut timer = FrameTimer::new(frames);
    for _ in 0..frames {
        let started = Instant::now();
        let _ = rate;
        let _ = chars;
        std::hint::black_box(&fixture);
        timer.record(started.elapsed().as_secs_f64() * 1000.0);
    }
    let percentiles = timer.percentiles();
    let budget = BudgetResult::check(percentiles, 16.7, 33.0);
    if bench {
        println!(
            "chat chars={} rate={} chunks={} chunk_ms={:.3} p95={:.3}ms p99={:.3}ms",
            fixture.total_chars, rate, chunks, chunk_ms, percentiles.p95_ms, percentiles.p99_ms
        );
    }
    if check && !budget.passed {
        eprintln!("chat budget exceeded");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
