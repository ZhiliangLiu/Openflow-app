# UI still lacks real-window performance data

Module: ui

## Background

The old canvas handles viewport interaction in `master:apps/web/src/pages/workspace/panels/canvas/index.vue`, and the frame budget for the desktop UI is defined by the module specification. Deterministic work counts can be verified in CI, but frame time and cold-start data require a real window and GPU.

The two desktop benchmarks originally used synthetic views instead of real panels: `canvas_bench` placed squares by hand as nodes, and `chat_bench` just put a string into a `TextView`, neither going through `CanvasPanel`'s projection and node rendering nor through `TranscriptModel`'s 8 KB segmentation and per-frame coalesced refresh, so the measured numbers could not represent the interface the user sees. Both now build real views and measure whole frames.

## Data obtained

Reference machine: MacBook Pro 15,2 (Intel Core i5-8259U 2.3 GHz, 4 cores 8 threads, Intel Iris Plus Graphics 655, 16 GB), macOS 15.8.3, display DELL U2720Q 3840×2160, 1920×1080 @ 60 Hz after UI scaling. GPUI 0.3.15 / gpui-kit 0.12.0, release build. Measured on 2026-12-08. The machine was also running other builds, and the system load average fluctuated between 3 and 25; the numbers are only for judging magnitude and are not a clean baseline.

Timing method: read `Instant` in the callback before `Window::on_next_frame` and subtract it from the previous callback to get the frame interval; every callback dirties the window, so the number is the whole-frame time including layout and painting, not element construction time. After discarding the first frame and 5 warm-up frames, 60 / 197 frames are used (`FrameTimer::percentiles`, where p99 is the nth sample in ascending order and equals the maximum when there are few samples). The budget follows the module specification: p95 ≤ 16.7 ms, p99 ≤ 33 ms.

- `cargo run --release -p ui --example canvas_bench -- --nodes 1000 --edges 3000 --bench --check-budget`
  - 1000 nodes and 2966 edges (the fixture's 3000 edges filtered for self-loops), 10% image nodes, laid out in a 40-column grid at 0.2 zoom so the whole graph fits in a 1280×800 window.
  - Across runs, the first frame was between 252 and 629 ms, frame-interval p50 was 41.3–59.4 ms with a typical value around 55 ms; p95 was 50.1–347 ms (most runs 60–107 ms), and p99 started at 45 ms with a maximum recorded at 162 s.
  - Budget failure: p95 exceeded the budget by at least 3× (16.7 → over 50 ms).
- `cargo run --release -p ui --example chat_bench -- --chars 1000000 --rate 6000 --bench --check-budget`
  - 1,000,000 characters fed through `TranscriptModel::push_stream_event` at 6000 characters per frame, for 197 frames and 285 lines (including `AssistantChunk` produced by 8 KB segmentation).
  - Across runs, the first frame was between 176 and 593 ms, frame-interval p50 was 16.67 ms (equal to the 60 Hz refresh period), p95 was 16.7–38.5 ms, p99 was 20–68 ms, and the maximum was 32–104 ms.
  - Budget failure: in the ideal case p95 misses by only 0.5 ms (17.2 ms vs 16.7 ms), but most runs are pushed above 20 ms by system scheduling.

Both exit with code 1 under `--check-budget`; without that flag they exit normally with 0.

Additional observations:

- The canvas p99 shows outliers of tens of seconds while p50 in the same frame set remains normal, indicating a stall caused by process preemption rather than a pathological branch in the rendering code. Getting a trustworthy p99 requires an idle machine.
- In most chat benchmark runs p50 is exactly 16.67 ms and p95 is within 0.5 ms of p50, indicating that the streaming path itself has no extra stutter and the upper bound is set by vsync; a few runs drop the whole set to 33.3 ms (30 Hz), also from system scheduling.
- Running with node counts from 0 to 1000, two rounds each (other parameters unchanged): with 0 nodes, p50 was 27.3–28.0 ms and p95 28.8–49.2 ms; with 1000 nodes, p50 was 41.3–42.0 ms and p95 43.3–45.0 ms. An empty canvas already cannot sustain 60 Hz, and node rendering raises p50 by about another 14 ms.

### After grid dots were changed to a single path

Sampling a 1000-node run with `sample`: about 72% of the main thread's whole-frame `Window::draw` time falls in `paint_background`, almost all of it in GPUI's `BoundsTree::insert`. GPUI looks up overlapping primitives in a bounding-box tree for each primitive to decide draw order; when the tree fills up it only pairs new leaves with the nearest leaf and never rebalances, so thousands of same-color, non-overlapping small primitives make each insertion nearly linear and the whole frame nearly quadratic. At 1280×800 and 0.2 zoom there are about 6000 dots, each a rounded rectangle. Changing only the insertion order (bit-reversal scrambling) reduced samples in that function only from 2772 to 1890.

`paint_background` was changed to draw all grid dots as one fill path (an octagon per dot, indistinguishable from a round dot at 2 px), so the whole layer inserts one primitive; when path construction fails it falls back to drawing dot by dot and warns once. After the change, on the same machine at a load around 20:

- Empty-canvas frame-interval p50 dropped from 21–28 ms to 16.67 ms (equal to the 60 Hz refresh period).
- 1000 nodes gave p50 around 38–41 ms (50–55 ms at the same load before the change); `paint_background` samples dropped from 2246 to 239.

After batching the grid, the main remaining cost comes from nodes. At the time each node still had 4–5 primitives — shadow, background, border, color block and ports — and 1000 nodes also hit the bounding-box tree bottleneck above.

Node batching takes effect only below the color-block threshold (25% zoom). Ordinary nodes merge rectangles by state color and ports merge into one path, while selected and previewing nodes are still drawn individually. When the old version first opened a canvas, measured sizes were only written into the projection cache, and edges began drawing only after an edit triggered graph rebuild. Now unmeasured nodes use temporary bounds to generate first-frame edges, the first layout still measures by content, and node bounds, ports and connected edges are updated immediately when measurement completes. All zoom levels merge ordinary edges into one stroke path, while active edges are still drawn individually.

Retested on the same machine at 0.2 zoom on December 9. Three rounds with 1000 nodes and 2966 edges at a 1-minute load of 18.08–21.01 gave frame-interval p50 of 67.36–67.39 ms, p95 of 87.71–88.52 ms and p99 of 88.26–93.50 ms. The version that has first-frame edges but still draws them individually measured p50 95–108 ms at the same load in comparison. With 1000 nodes and no edges, p50 / p95 / p99 were 16.74 / 19.84 / 65.23 ms (load 18.39). The scenario with edges still exceeds the frame budget.

## Current gap

- Both benchmarks run only short windows of 60 / 197 frames, and dynamic frame paths for audio, video and 3D preview are still uncovered; scrolling, zooming, dragging, fit-to-view and select-all are not timed separately either, so only static whole-frame numbers exist.
- The canvas benchmark runs at 0.2 zoom (`DetailLevel::Simplified`); full node cards and image thumbnails at 1.0 zoom are unmeasured; the chat benchmark streams plain text only and does not include thinking blocks or tool cards.
- Measurements exist only on macOS with Intel integrated graphics; there is no data for Windows, Linux or Apple Silicon.

## Impact

Users may observe latency when interacting with a large canvas, opening a long conversation, scrolling or streaming input. Per the data above, a 1000-node canvas has a p50 of 41–59 ms (about 17–24 fps) on a 60 Hz display, already below the module specification's requirement of p95 ≤ 16.7 ms; conversation streaming is limited by vsync and misses p95 by only 0.5 ms, so the real problem is the canvas. Long playback and scene adjustment may also show atlas usage growth or drag lag. Headless counts can verify old-frame eviction and work amount, but frame time and video memory on the real backend still need measurement.

## Suggested next steps

1. The far-zoom level with edges has been sampled: bounding-box tree insertion almost disappears, about 45% of the whole frame is in merged edge paths (tiny-skia stroking cubic curves and GPUI's CPU-side `path_winding` binning), `prepaint_canvas` clones all edge geometry every frame (visible `memmove`), and Metal drawing is about 30%. Options: degrade edges to polylines at far zoom, share edge geometry by reference instead of cloning every frame, reuse the path built in the previous frame when viewport and graph are unchanged. Also measure the node-card level at 25% and above.
2. Add interaction dimensions to the canvas benchmark: one run each for pan, zoom, drag, fit-to-view and select-all, corresponding to those separate budget rows in the module specification, instead of reporting only static whole frames.
3. Add thinking blocks and tool cards to the chat benchmark, and compare the 176 ms first frame with the specification's "opening a session to the last screen visible ≤ 300 ms", confirming how much projection and layout time the first frame includes.
4. Use the same fixed assets for UI-22 and UI-25a. Play a 1080p 30 fps video continuously for 10 minutes and seek repeatedly; adjust parameters and toggle each of the three 3D previews repeatedly. Record GPU backend, peak memory, frame time, and resources and idle wakeups after closing. Record separately the reusable atlas idle capacity and the capacity still held by dynamic frames.
5. Closing condition: static budgets are met, the resident count and memory of dynamic frames reach a stable upper bound, no atlas entries remain held by dynamic frames after closing, and there is no continued decoding or repainting. All three platforms keep real-window records.

## Related

- [UI module specification](../docs/architecture/modules/ui.md#acceptance-and-tests)
- [UI work order](../docs/migration/tasks/ui.md#7-final-acceptance)
- [Frame composition specification](../docs/architecture/modules/ui.md#frame-composition-for-video-and-offscreen-previews)
