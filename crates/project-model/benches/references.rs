use std::error::Error;
use std::hint::black_box;
use std::io::{Write, stdout};
use std::slice::from_ref;
use std::time::{Duration, Instant};

use project_model::syntax::{
    MAX_REFERENCES_PER_SOURCE, parse_address, parse_reference, scan_references,
};

const MEBIBYTE: usize = 1024 * 1024;
const SINGLE_REFERENCE: &str = "@{linxiao/default/clip#last}";
const FILLER_SENTENCE: &str =
    "The camera holds steady while the room stays quiet and the light moves across the floor. ";
const SPARSE_REFERENCE: &str = " @{linxiao/default} ";
const FRAME_SENTENCE: &str = "Cut to the reaction shot @{shot01#t=1:02.5} and hold while the camera drifts past the doorway and the light falls across the floor, then settle on the quiet room as the rain continues outside the window and the assistant waits for the next beat of the scene. The lantern flickers. ";

fn main() -> Result<(), Box<dyn Error>> {
    let mut output = stdout().lock();

    let single_iterations = 200_000;
    let single = measure(single_iterations, || {
        usize::from(parse_reference(black_box(SINGLE_REFERENCE)).is_some())
    });
    write_row(
        &mut output,
        "parse_reference, one reference",
        SINGLE_REFERENCE.len(),
        single_iterations,
        single,
    )?;

    let scan_iterations = 200_000;
    let scanned = measure(scan_iterations, || {
        black_box(scan(black_box(SINGLE_REFERENCE)))
    });
    write_row(
        &mut output,
        "scan_references, one reference",
        SINGLE_REFERENCE.len(),
        scan_iterations,
        scanned,
    )?;

    let address_iterations = 200_000;
    let address = measure(address_iterations, || {
        black_box(
            parse_address(black_box("linxiao/default/clip#last"))
                .canonical()
                .len(),
        )
    });
    write_row(
        &mut output,
        "parse_address, one address",
        "linxiao/default/clip#last".len(),
        address_iterations,
        address,
    )?;

    let sparse_prompt = build_sparse_prompt(MEBIBYTE);
    let sparse_references = scan(&sparse_prompt);
    let sparse_iterations = 50;
    let sparse = measure(sparse_iterations, || {
        scan(black_box(sparse_prompt.as_str()))
    });
    write_scan_row(
        &mut output,
        "sparse 1 MiB prompt",
        sparse_prompt.len(),
        sparse_references,
        sparse_iterations,
        sparse,
    )?;
    write_budget(
        &mut output,
        "sparse 1 MiB scan budget 0.8 ms",
        sparse,
        Duration::from_micros(800),
    )?;

    let frame_prompt = build_prompt(MEBIBYTE, FRAME_SENTENCE);
    let frame_references = scan(&frame_prompt);
    let frame_iterations = 50;
    let frame = measure(frame_iterations, || scan(black_box(frame_prompt.as_str())));
    write_scan_row(
        &mut output,
        "1 MiB prompt, time selectors",
        frame_prompt.len(),
        frame_references,
        frame_iterations,
        frame,
    )?;

    let dense = "@{".repeat(MEBIBYTE / 2);
    let dense_references = scan(&dense);
    let dense_iterations = 200;
    let dense_time = measure(dense_iterations, || scan(black_box(dense.as_str())));
    write_scan_row(
        &mut output,
        "dense 1 MiB of @{ (limit)",
        dense.len(),
        dense_references,
        dense_iterations,
        dense_time,
    )?;
    writeln!(
        output,
        "dense scan stops at the per-source limit of {MAX_REFERENCES_PER_SOURCE} references"
    )?;

    let half = build_sparse_prompt(MEBIBYTE / 2);
    let half_iterations = 100;
    let half_time = measure(half_iterations, || scan(black_box(half.as_str())));
    let full_iterations = 100;
    let full_time = measure(full_iterations, || scan(black_box(sparse_prompt.as_str())));
    let half_average = half_time;
    let full_average = full_time;
    writeln!(
        output,
        "linearity: 0.5 MiB {:.3} ms, 1 MiB {:.3} ms, ratio {:.2}",
        milliseconds(half_average),
        milliseconds(full_average),
        full_average.as_secs_f64() / half_average.as_secs_f64()
    )?;

    let malformed = "@{x#foo} @{x/young\n".repeat(MEBIBYTE / 18);
    let malformed_references = scan(&malformed);
    let malformed_iterations = 100;
    let malformed_time = measure(malformed_iterations, || scan(black_box(malformed.as_str())));
    write_scan_row(
        &mut output,
        "1 MiB malformed references",
        malformed.len(),
        malformed_references,
        malformed_iterations,
        malformed_time,
    )?;

    Ok(())
}

fn scan(source: &str) -> usize {
    let range = 0..source.len();
    scan_references(source, from_ref(&range)).count()
}

fn measure(iterations: usize, mut action: impl FnMut() -> usize) -> Duration {
    let started = Instant::now();
    for _ in 0..iterations {
        black_box(action());
    }
    started.elapsed() / u32::try_from(iterations).unwrap_or(1)
}

fn write_row(
    output: &mut impl Write,
    scenario: &str,
    bytes: usize,
    iterations: usize,
    average: Duration,
) -> Result<(), Box<dyn Error>> {
    writeln!(
        output,
        "{scenario:<36} {bytes:>9} bytes {iterations:>8} runs {:.3} us/run",
        microseconds(average)
    )?;
    Ok(())
}

fn write_scan_row(
    output: &mut impl Write,
    scenario: &str,
    bytes: usize,
    references: usize,
    iterations: usize,
    average: Duration,
) -> Result<(), Box<dyn Error>> {
    let per_reference = if references == 0 {
        Duration::ZERO
    } else {
        average / u32::try_from(references).unwrap_or(1)
    };
    writeln!(
        output,
        "{scenario:<36} {bytes:>9} bytes {references:>6} refs {iterations:>4} runs {:.3} ms/run {:.3} us/ref",
        milliseconds(average),
        microseconds(per_reference)
    )?;
    Ok(())
}

fn write_budget(
    output: &mut impl Write,
    label: &str,
    measured: Duration,
    budget: Duration,
) -> Result<(), Box<dyn Error>> {
    let status = if measured <= budget { "pass" } else { "fail" };
    writeln!(
        output,
        "{label:<36} measured {:.3} ms, budget {:.3} ms: {status}",
        milliseconds(measured),
        milliseconds(budget)
    )?;
    Ok(())
}

fn build_sparse_prompt(target: usize) -> String {
    let mut prompt = String::with_capacity(target);
    while prompt.len() + SPARSE_REFERENCE.len() < target {
        let chunk_start = prompt.len();
        while prompt.len() - chunk_start + FILLER_SENTENCE.len() + SPARSE_REFERENCE.len() <= 1024 {
            prompt.push_str(FILLER_SENTENCE);
        }
        prompt.push_str(SPARSE_REFERENCE);
    }
    while prompt.len() < target {
        prompt.push(' ');
    }
    prompt
}

fn build_prompt(target: usize, sentence: &str) -> String {
    let mut prompt = String::with_capacity(target);
    while prompt.len() + sentence.len() <= target {
        prompt.push_str(sentence);
    }
    while prompt.len() < target {
        prompt.push(' ');
    }
    prompt
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn microseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000_000.0
}
