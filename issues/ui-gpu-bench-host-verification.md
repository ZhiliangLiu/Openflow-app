# The canvas and chat frame-budget benchmarks cannot be verified on the headless build host

Module: ui

## Background

The UI specification sets p95 ≤ 16.7 ms for a 1000-node / 3000-edge canvas and for a 1,000,000-character stream, p99 ≤ 33 ms for the canvas, a 500 ms canvas first-frame budget and a 300 ms budget for opening a session ([Performance design](../docs/architecture/modules/ui.md#performance-design)). `crates/ui/examples/canvas_bench.rs` and `crates/ui/examples/chat_bench.rs` drive the real `SemanticCanvasPanel` and `TranscriptModel` inside a GPUI window; both measure intervals in `window.on_next_frame` with `FrameTimer` and decide pass or fail with `BudgetResult::check` under `--check-budget`, which applies the p95 and p99 limits to both benches. `chat_bench --scenario expand` seeds 50 turns, 20 KiB of thinking and 60 KiB of tool output in `seed_expand_scenario`, then records the frame that follows each `expansion_step` change and requires every sample to stay within the p95 budget.

The old Vue/Electrobun UI in `master:apps/web/src/pages/workspace/panels/canvas/index.vue` had no native Rust window benchmark, so the current benches are the acceptance tool. [ui-real-window-performance.md](ui-real-window-performance.md) records the Intel Mac stream and canvas numbers and the remaining dynamic-path gaps. It does not cover the expand scenario or the cost of the canvas performance logs; this file records the environment-bound verification path that the shared build host cannot run. The shared build host is a Linux/WSL environment with no display server or hardware-backed window: `open_window` produces no frames, no `on_next_frame` callback arrives, and the process never reaches the `chat-real-window` or `canvas-real-window` result or exits; an external timeout kills it. `canvas_bench` would also report `skipped-software` through `BudgetVerdict::SkippedSoftware` when `window.gpu_specs()` says the renderer is software-emulated, so a headless or llvmpipe run cannot close the budget check.

Canvas performance logging is measured in the same window. `ui::canvas::perf::set_detailed` controls the **Detailed canvas performance logs** switch (`settings.logging.canvas_perf_detailed`, off by default). Every record uses the `canvas::perf` target; gesture summaries, open, save, history, paste, import and interaction timings, `canvas.perf_slow_frame` and `canvas.perf_slow_operation` are always on, while `canvas.perf_frame`, `canvas.perf_frame_content`, `canvas.perf_projection`, `canvas.perf_graph`, `canvas.perf_hit_test`, `canvas.perf_thumbnail` and `canvas.perf_minimap` are added only in detailed mode at `debug` or `trace`. `canvas_bench --perf-logs` enables that mode. `LogConfig::new` defaults the release filter to `info`, so a release bench with the default harness filter drops the detailed `debug` or `trace` records whether the switch is on or off; the on/off comparison must run with a filter that admits `canvas::perf`.

## Current gap

- No hardware-rendered run can be made on the shared build host, so the stream, expand and canvas scenarios produce no frame samples and no `pass` or `fail` verdict.
- The `chat_bench` expand scenario (`Scenario::Expand`, `EXPAND_TURNS`, `expand_samples`) has no recorded run at all; the existing macOS runs cover only the stream scenario.
- There is no measurement of the canvas performance-log overhead with `settings.logging.canvas_perf_detailed` off and on, and no run that raises the release log filter so the detailed records are actually emitted.
- A software renderer is explicitly recorded as `skipped-software` by `canvas_bench`, so it cannot substitute for a hardware renderer.
- `library/node-graph/examples/large_graph.rs --bench` has the same real-window requirement; its baseline gap is recorded separately in [node-graph-performance-baseline.md](node-graph-performance-baseline.md).

## Impact

The UI performance acceptance remains open for the expand path and for the detailed canvas logs. A regression in expand layout and caret work or in the canvas frame path can ship with only host-target unit tests, and enabling detailed canvas logs in production may cost frames without evidence. There is no data loss or security risk; the effect is visible latency and a budget that cannot be claimed as met.

## Suggested next steps

1. Run the stream and expand chat scenarios on the macOS reference machine (Apple Silicon, hardware renderer), and record the printed lines, renderer and exit code: `cargo run -p ui --release --example chat_bench -- --chars 1000000 --rate 6000 --bench --check-budget` and `cargo run -p ui --release --example chat_bench -- --scenario expand --bench --check-budget`.
2. Run the canvas scenario on the same machine: `cargo run -p ui --release --example canvas_bench -- --nodes 1000 --edges 3000 --bench --check-budget`. Confirm from the output that the renderer is not software before accepting the verdict.
3. Run the canvas scenario twice with a log filter that admits `debug` or `trace` for `canvas::perf`, once with `--check-budget --perf-logs` and once with `--check-budget` alone. Compare p50, p95 and p99 frame times and record the number of emitted `canvas::perf_*` records; the current bench starts `TestAppHarness::start()`, whose release filter is `info`, so add a filter argument in `crates/ui/examples/canvas_bench.rs` or a `TestAppHarness` start path that accepts a filter.
4. If a scenario misses a budget, optimize it in `ui` or `node-graph` and rerun; record the final numbers in [ui-real-window-performance.md](ui-real-window-performance.md) or in this file.
5. Closing condition: on macOS with a hardware renderer, `chat_bench` reports `pass` for both the stream and expand scenarios with p95 ≤ 16.7 ms, p99 ≤ 33 ms and the 300 ms first-frame budget, and `canvas_bench --check-budget` reports `pass` with the 500 ms first-frame budget. The detailed-log on and off runs stay within the same budget and record the measured overhead; all runs exit with code 0.

## Related

- [UI module specification › Performance design](../docs/architecture/modules/ui.md#performance-design)
- [UI work order › final acceptance](../docs/migration/tasks/ui.md#7-final-acceptance)
- [UI real-window performance issue](ui-real-window-performance.md)
- [node-graph performance baseline issue](node-graph-performance-baseline.md)
- `crates/ui/examples/chat_bench.rs`, `crates/ui/examples/canvas_bench.rs`, `crates/ui/src/perf.rs`
- `crates/ui/src/canvas/perf.rs`, `crates/logging/src/contracts.rs` (`LogConfig::new`), `settings.logging.canvas_perf_detailed`, target `canvas::perf`
