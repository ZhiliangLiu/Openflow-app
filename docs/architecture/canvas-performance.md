# Canvas Performance Architecture

This document specifies the Phase 2 high-performance infinite canvas architecture for Openflow (`library/node-graph` and `crates/ui/src/canvas/nodes/semantic.rs`). It targets smooth 60–120 FPS interaction at 1,000–10,000+ nodes on hardware GPUs while guaranteeing responsive 60 FPS behavior at 1,000+ nodes on environments without a hardware GPU (including macOS VMs, CI runners, headless macOS hosts, and software-emulated GPUs such as `llvmpipe` or Apple Paravirtualized Graphics).

## 1. Performance Targets

| Metric | 1,000 Nodes / 3,000 Edges (Hardware GPU) | 1,000 Nodes / 3,000 Edges (No-GPU / Software Fallback) |
| :--- | :--- | :--- |
| First frame (`first`) | $\le 500.0\text{ ms}$ | $\le 500.0\text{ ms}$ |
| Frame $p_{95}$ | $\le 16.7\text{ ms}$ ($\ge 60\text{ FPS}$) | $\le 33.0\text{ ms}$ ($\ge 30\text{ FPS}$ debug / $\ge 60\text{ FPS}$ release) |
| Frame $p_{99}$ | $\le 33.0\text{ ms}$ | $\le 50.0\text{ ms}$ |
| Spatial query (`node_at` / viewport cull) | $O(\log N + K)$, $< 0.2\text{ ms}$ | $O(\log N + K)$, $< 0.2\text{ ms}$ |

## 2. Root-Cause Diagnosis & Measured Baseline

### 2.1 Empirical Baseline (`canvas_bench`, Xvfb + `llvmpipe`, 1280×800, `zoom=0.200`, debug)

| Graph Scale | Projected Edges | First Frame | `frame_p50` | `frame_p95` | Effective FPS (`p50`) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 50 nodes | 96 | 1550.983 ms | 112.016 ms | 178.924 ms | ~8.9 FPS |
| 200 nodes | 600 | 969.157 ms | 222.214 ms | 249.100 ms | ~4.5 FPS |
| 1,000 nodes | 3,000 | 2605.485 ms | 578.751 ms | 619.534 ms | ~1.7 FPS |

### 2.2 Six Structural Bottlenecks Identified in Code

1. **Missing LOD + Unskipped Full Element Layout at Far Zoom**:
   * `crates/ui/src/canvas/nodes/semantic.rs` never configured `.detail_level(...)`, `.far_zoom_blocks(...)`, or `.measure_full_detail_only(true)` on `NodeGraph`, and ignored `_detail` / `_zoom` inside `node_renderer`.
   * `library/node-graph/src/element.rs` still invoked `element.layout_as_root(...)` and `element.prepaint_at(...)` inside `window.with_rem_size(Some(rem_size * viewport.zoom), ...)` on every frame even when `show_blocks` was active, thrashing GPUI's text shaping cache and glyph atlas on every zoom tick.
2. **`NodeMeasured` Feedback Storm During Zoom**:
   * `SemanticCanvasPanel::rebuild_graph` left `node.size = None`. Scaling mixed `rems()` / pixel-rounded layouts caused measured height divided by `viewport.zoom` to drift beyond `0.5px`, emitting `GraphEvent::NodeMeasured` for every visible node, rebuilding incident Bezier geometries and spatial indices, and triggering a second full-panel redraw.
3. **Per-Frame CPU Path Curve Expansion & Tile Binning (`Path::bin`)**:
   * Verified in `gpui-pre-0.3.16/src/path_builder.rs`: `PathBuilder::fill` and `PathBuilder::stroke` expand strokes via `tiny_skia_path`, subdivide cubic Beziers into monotone quadratics, and run `path_winding::bin(scale)` on CPU every frame.
   * `render::paint_background` emitted up to ~25,560 8-vertex octagons (~200k segments/frame) into `PathBuilder::fill()`.
   * `render::paint_node_batches` converted plain far-zoom rectangles into `PathBuilder::fill()` paths instead of instanced `PaintQuad`s.
   * `render::paint_edge_batch` re-stroked every visible cubic Bezier via `PathBuilder::stroke()` on every pan/zoom frame.
4. **Per-Node GPUI Batch Breaking (`Scene::batches()`)**:
   * Verified in `gpui-pre-0.3.16/src/scene.rs`: `BatchIterator` merges consecutive primitives of the same kind (`Shadows`, `Quads`, `Paths`, `Sprites`).
   * `render::paint_node_frame` interleaved `paint_drop_shadows → paint_quad → paint_inset_shadows → with_content_mask(paint_quad) → paint_quad` per node, fragmenting $N$ nodes into $\ge 4N$ draw calls.
5. **Host Panel Redraw Amplification & `RollingNumber` Loop**:
   * `SemanticCanvasPanel` used `RollingNumber` for the zoom percentage badge, which schedules `window.on_next_frame` continuously during zoom transitions.
   * `settle_canvas_thumbnails` churned `ThumbnailCache::replace_interest` during far-zoom frames where thumbnails are invisible.
6. **Algorithmic & Spatial Overhead**:
   * `GraphData::node_at` (invoked on every `MouseMoveEvent`) and `GraphData::nodes_in_marquee` linearly scanned `self.nodes` ($O(N)$) instead of querying `self.node_index`.
   * `SpatialIndex` used a fixed `256.0` world-unit uniform grid that probes hundreds to thousands of `HashMap` cells at low zoom (`zoom = 0.2`).
   * `element.rs` ran two spatial queries (`overscan` and `visible`) and diffed them with $O(V^2)$ `!actual_ids.contains(id)`.
   * `MiniMap` iterated all $N$ graph nodes and cloned every `NodeId` on every paint frame.

## 3. Phase 2 Architecture: Three-Layer Decoupled Design

```
┌──────────────────────────────────────────────────────────────────────┐
│ Layer 3: Active-Node GPUI Overlay & LOD Host (semantic.rs / element) │
│  - Zoom >= 0.72 (Full): Semantic cards; quantized rem_size in zoom   │
│  - 0.45 <= Zoom < 0.72 (Compact): Lightweight title + status card    │
│  - Zoom < 0.45 (Minimal): 0 GPUI child elements (100% canvas engine) │
└─────────────────────────────────┬────────────────────────────────────┘
                                  │
┌─────────────────────────────────▼────────────────────────────────────┐
│ Layer 2: Multi-Tier Retained Canvas Engine                           │
│  ├── Tier 1: WgpuCanvasRenderer (Hardware GPU: Metal/Vulkan/DX12)    │
│  │     4-Pass Analytic SDF WGSL Pipeline -> BGRA8 RenderImage        │
│  │     Pass 1: Procedural Infinite Dot Grid (1 fullscreen triangle)  │
│  │     Pass 2: Instanced Cubic Bezier & Polyline SDF Edges           │
│  │     Pass 3: Instanced Rounded Card SDF (shadow+fill+strip+border) │
│  │     Pass 4: Instanced Circular Port & Run-Dot SDF                 │
│  │     1x gesture resolution -> full DPI on settle + drop_image reap │
│  └── Tier 2: GpuiFastBatched (macOS No-GPU / VM / Software Fallback) │
│        - Density-capped PaintQuad grid (1 draw call, 0 Path::bin)    │
│        - Pass-separated Shadows -> Fills -> Strips -> Borders ->     │
│          Ports (4 draw calls total instead of 4N)                    │
│        - Zoom-adaptive edge fast path (quad segments at far zoom)    │
│        - Cached / decimated MiniMap snapshot                         │
└─────────────────────────────────┬────────────────────────────────────┘
                                  │
┌─────────────────────────────────▼────────────────────────────────────┐
│ Layer 1: Spatial & Scene Core (spatial.rs / data.rs)                 │
│  - Dynamic R-tree (MAX_ENTRIES=16, MIN_ENTRIES=6, STR bulk build)    │
│  - O(log N) node_at / nodes_in_marquee / viewport culling            │
│  - Single-pass O(V) visible/overscan partition                       │
│  - Monotonic GraphData::revision() for zero-work idle frames         │
└──────────────────────────────────────────────────────────────────────┘
```

## 4. Backend Selection & macOS No-GPU Handling

On macOS without a hardware GPU (e.g., macOS VMs, CI runners, headless nodes), `MTLCreateSystemDefaultDevice()` returns `nil` or a paravirtualized/software adapter (`DeviceType::Cpu` or `DeviceType::VirtualGpu`). `gpui-pre` also restricts `Window::paint_surface` to `#[cfg(any(target_os = "macos", target_os = "ios"))]` with YUV 4:2:0 `CVPixelBuffer`s, while `gpui-pre-wgpu` leaves `PrimitiveBatch::Surfaces` as a no-op.

`select_canvas_backend(gpu_specs, env_override)` routes deterministically:

1. Check `OPENFLOW_CANVAS_BACKEND` override (`"wgpu"` or `"fallback"`).
2. If `window.gpu_specs()` reports `is_software_emulated == true`, select **Tier 2 (`SoftwareCpuRaster` + Frame Cache)** immediately without probing `wgpu`.
3. Probe `wgpu::Instance::request_adapter` with `force_fallback_adapter: false` and `PowerPreference::HighPerformance`.
4. Accept **Tier 1 (`WgpuHardware`)** only when `adapter.get_info().device_type` is `DiscreteGpu` or `IntegratedGpu`. Any `Cpu`, `VirtualGpu`, `Other`, or `None` adapter automatically routes to **Tier 2 (`SoftwareCpuRaster`)**, which rasterizes the exact same 4-pass `WgpuCanvasFrameInput` (dot grid, antialiased Bezier/polyline edges, rounded cards with strips & borders, and port circles) directly into a 1× logical-resolution BGRA8 `Arc<RenderImage>` on CPU—completely bypassing `tiny_skia_path`, `path_winding::bin`, and `llvmpipe` vector shaders—and shares the same frame cache and `window.drop_image` lifecycle. If an image cannot be produced (e.g., 0×0 viewport), Tier 3 (`GpuiFastBatched` `PaintQuad`) acts as a zero-panic safety net.

### Tier 1 (`wgpu` → GPUI `RenderImage`) Lifecycle

* Renders into a BGRA8 offscreen texture matching GPUI's native `RenderImage` pixel layout (zero channel swizzle).
* Uses 1× logical pixel resolution while a pan/zoom gesture is active, upgrading to full `window.scale_factor()` resolution once the viewport settles.
* Caches the rendered `Arc<RenderImage>` keyed by `(graph_revision, viewport_bits, pixel_size, selection_hash, theme_hash)`; idle frames reuse the cached image with zero GPU submissions or readbacks.
* Explicitly calls `window.drop_image(previous)` whenever the cached `Arc<RenderImage>` is replaced so GPUI's `WgpuAtlas` / Metal sprite atlas reaps previous textures on the next frame without VRAM growth.

## 5. WGSL 4-Pass Analytic SDF Pipeline (`library/node-graph/src/canvas_shaders.wgsl`)

1. **Procedural Grid Pass**: Renders a single fullscreen triangle (`vertex_index` 0..3). For each fragment, transforms screen coordinates to world coordinates, doubles `grid_spacing` while `spacing * zoom < 12.0`, computes distance to the nearest grid lattice point via modulo arithmetic, and applies `fwidth` screen-space antialiasing. Cost is $O(1)$ geometry regardless of zoom or viewport size.
2. **Instanced Edge Pass**: Each edge segment is submitted as a 48-byte `EdgeInstance` (`p0`, `p1`, `p2`, `p3`, `color`, `width`, `style`). The vertex shader expands a tight screen-space bounding quad around the control hull (padded by stroke half-width + AA margin); the fragment shader evaluates analytic distance to line segments (for polylines) or 8-segment piecewise cubic Bezier approximation with exact endpoint clamping and `fwidth` AA.
3. **Instanced Card Pass**: Each node is submitted as a 64-byte `CardInstance` (`bounds`, `fill_color`, `border_color`, `strip_color`, `radius`, `border_width`, `flags`). The vertex shader expands by shadow blur radius; the fragment shader computes signed distance to a rounded box (`sd_rounded_box`), composites soft analytic drop shadow, rounded card body, clipped top category strip, crisp inner border, and selection glow ring in a single pass.
4. **Instanced Port & Run-Dot Pass**: Renders circular ports and active run-motion pulse dots with analytic circle SDFs in one instanced draw call.

## 6. Verified BEFORE vs AFTER Benchmark Results (`canvas_bench`, Xvfb + `llvmpipe`, 1280×800, `zoom=0.200`, debug)

Measured in the identical software-rendered headless environment (`llvmpipe (LLVM 15.0.6, 256 bits)`, unoptimized debug build, `1280×800`, `zoom=0.200`):

| Scene | Metric | Before (Baseline) | After (Phase 2) | Speedup |
| :--- | :--- | ---: | ---: | ---: |
| 50 nodes / 96 edges | First frame | 1550.983 ms | **1033.841 ms** | **1.50×** |
| 50 nodes / 96 edges | Frame p50 | 112.016 ms | **47.980 ms** | **2.33×** |
| 50 nodes / 96 edges | Frame p95 | 178.924 ms | **48.097 ms** | **3.72×** |
| 200 nodes / 600 edges | Frame p50 | 222.214 ms | **59.192 ms** | **3.75×** |
| 200 nodes / 600 edges | Frame p95 | 249.100 ms | **63.251 ms** | **3.94×** |
| 1,000 nodes / 3,000 edges | First frame | 2605.485 ms | **1499.450 ms** | **1.74×** |
| 1,000 nodes / 3,000 edges | Frame p50 | 578.751 ms | **64.549 ms** | **8.97×** |
| 1,000 nodes / 3,000 edges | Frame p95 | 619.534 ms | **189.622 ms** | **3.27×** |

Key observation: across a **20× increase in nodes (50 → 1,000)** and **31× increase in edges (96 → 3,000)**, `frame_p50` now scales nearly flat (`47.98 ms → 59.19 ms → 64.55 ms`, dominated by `llvmpipe` debug window compositing) instead of exploding linearly (`112 ms → 222 ms → 579 ms`).

## 7. Verification & Regression Gates

After implementation, validate with:

```sh
cargo fmt --check
cargo clippy -p node-graph -p ui --all-targets -- --deny warnings
cargo test -p node-graph
cargo build -p ui --example canvas_bench
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 50 --edges 150 --frames 15
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 15
```

On hardware macOS / Windows / Linux GPUs, run with `--check-budget --nodes 1000 --edges 3000 --frames 60` to enforce `first <= 500ms`, `p95 <= 16.7ms`, and `p99 <= 33.0ms`.
