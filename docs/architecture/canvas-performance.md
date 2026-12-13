# Canvas Performance Architecture

This document specifies the Phase 2 high-performance infinite canvas architecture for Openflow (`library/node-graph` and `crates/ui/src/canvas/nodes/semantic.rs`). It targets smooth 60–120 FPS interaction at 1,000–10,000+ nodes on hardware GPUs while keeping interaction responsive at 1,000+ nodes on environments without a hardware GPU (including macOS VMs, CI runners, headless macOS hosts, and software-emulated GPUs such as `llvmpipe` or Apple Paravirtualized Graphics).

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
│  - On-screen card size alone picks the tier (Full/Compact/Minimal/   │
│    Glyph); the semantic detail level follows the same 0.72 threshold │
│  - Zoom >= 0.72 (Full detail): full card content is measured         │
│  - 0.45 <= Zoom < 0.72 (Simplified): tier rows without full measure  │
│  - Zoom < 0.45: 0 GPUI child elements (100% canvas engine)           │
│  - Geometry-hash frame cache for zero-work idle frames               │
└─────────────────────────────────┬────────────────────────────────────┘
                                  │
┌─────────────────────────────────▼────────────────────────────────────┐
│ Layer 2: Multi-Tier Retained Canvas Engine                           │
│  ├── Tier 1: WgpuCanvasRenderer (Hardware GPU: Metal/Vulkan/DX12)    │
│  │     Four analytic SDF passes -> BGRA8 RenderImage                │
│  │     Pass 1: Procedural Infinite Dot Grid (1 fullscreen triangle)  │
│  │     Pass 2: Instanced Cubic Bezier & Polyline SDF Edges           │
│  │     Pass 3: Instanced Rounded Card SDF (shadow+fill+strip+border) │
│  │     Pass 4: Instanced Circular Port & Run-Dot SDF                 │
│  │     1x gesture resolution -> full DPI on settle + drop_image reap │
│  ├── Tier 2: SoftwareRaster (macOS No-GPU / VM / llvmpipe)           │
│  │     CPU scanline + SDF rasterizer over the same frame input      │
│  │     -> 1x logical BGRA8 RenderImage                               │
│  └── Tier 3: GpuiBatched (explicit escape hatch and safe fallback)    │
│        - Single-path dot grid (1 primitive, no BoundsTree churn)     │
│        - Path-batched blocks and zoom-adaptive far-zoom edges        │
│        - Pass-separated Shadows -> Fills -> Strips -> Borders ->     │
│          Ports for visible node cards                                │
│        - Cached / decimated MiniMap snapshot                         │
└─────────────────────────────────┬────────────────────────────────────┘
                                  │
┌─────────────────────────────────▼────────────────────────────────────┐
│ Layer 1: Spatial & Scene Core (spatial.rs / data.rs)                 │
│  - Dynamic R-tree (MAX_ENTRIES=16, longest-axis center split)        │
│  - O(log N) node_at / nodes_in_marquee / viewport culling            │
│  - Single-pass O(V) visible/overscan partition                       │
└──────────────────────────────────────────────────────────────────────┘
```

## 4. Backend Selection & macOS No-GPU Handling

On macOS without a hardware GPU (e.g., macOS VMs, CI runners, headless nodes), `MTLCreateSystemDefaultDevice()` returns `nil` or a paravirtualized/software adapter (`DeviceType::Cpu` or `DeviceType::VirtualGpu`). `gpui-pre` also restricts `Window::paint_surface` to `#[cfg(any(target_os = "macos", target_os = "ios"))]` with YUV 4:2:0 `CVPixelBuffer`s, while `gpui-pre-wgpu` leaves `PrimitiveBatch::Surfaces` as a no-op.

`select_canvas_backend(gpu_specs, env_override)` routes deterministically:

1. Check `OPENFLOW_CANVAS_BACKEND` override (`"wgpu"`/`"hardware"`, `"software"`/`"cpu"`, or `"gpui"`/`"fallback"`).
2. If `window.gpu_specs()` reports `is_software_emulated == true`, select **Tier 2 (`SoftwareRaster` + frame cache)** immediately without probing `wgpu`.
3. Probe `wgpu::Instance::request_adapter` with `force_fallback_adapter: false` and `PowerPreference::HighPerformance`, and apply the adapter's texture resolution limits to the device request.
4. Accept **Tier 1 (`WgpuHardware`)** only when `adapter.get_info().device_type` is `DiscreteGpu` or `IntegratedGpu` and the adapter can fit the 4096-pixel offscreen canvas. Any `Cpu`, `VirtualGpu`, `Other`, or `None` adapter automatically routes to **Tier 2 (`SoftwareRaster`)**, which rasterizes the same `WgpuCanvasFrameInput` (dot grid, antialiased Bezier/polyline edges, rounded cards with strips and borders, and port circles) directly into a 1× logical-resolution BGRA8 `Arc<RenderImage>` on CPU—bypassing `tiny_skia_path`, `path_winding::bin`, and `llvmpipe` vector shaders—and shares the same frame cache and `window.drop_image` lifecycle. If an image cannot be produced (for example a 0×0 viewport), Tier 3 (`GpuiBatched` `PaintQuad`) acts as a zero-panic safety net.

### Tier 1 (`wgpu` → GPUI `RenderImage`) Lifecycle

* Renders into a BGRA8 offscreen texture matching GPUI's native `RenderImage` pixel layout (zero channel swizzle).
* Uses 1× logical pixel resolution while a pan/zoom gesture is active, upgrading to full `window.scale_factor()` resolution once the viewport settles.
* Caches the rendered `Arc<RenderImage>` keyed by pixel size, render scale, bounds origin, viewport bits, grid visibility, theme colors and style tokens, edge geometry/state/progress, node frames/categories/selection/hover, and every port's geometry, color, and emphasis; idle frames reuse the cached image with zero GPU submissions or readbacks.
* Explicitly calls `window.drop_image(previous)` whenever the cached `Arc<RenderImage>` is replaced so GPUI's `WgpuAtlas` / Metal sprite atlas reaps previous textures on the next frame without VRAM growth.

## 5. WGSL 4-Pass Analytic SDF Pipeline (`library/node-graph/src/canvas_shaders.wgsl`)

1. **Procedural Grid Pass**: Renders a single fullscreen triangle (`vertex_index` 0..3). For each fragment, transforms screen coordinates to world coordinates, doubles `grid_spacing` while `spacing * zoom < 12.0`, computes distance to the nearest grid lattice point via modulo arithmetic, and applies `fwidth` screen-space antialiasing. Cost is $O(1)$ geometry regardless of zoom or viewport size.
2. **Instanced Edge Pass**: Each edge segment is submitted as a 56-byte `EdgeInstance` (`p0`, `p1`, `p2`, `p3`, `color`, `width`, `style`). The vertex shader expands a tight screen-space bounding quad around the control hull (padded by stroke half-width + AA margin); the fragment shader evaluates analytic distance to line segments (for polylines) or a 12-segment piecewise cubic Bezier approximation with `fwidth` AA.
3. **Instanced Card Pass**: Each node is submitted as an 80-byte `CardInstance` (`bounds`, `fill_color`, `border_color`, `strip_color`, `radius`, `border_width`, `shadow`, `strip_height`). The vertex shader expands by shadow blur radius; the fragment shader computes signed distance to a rounded box (`sd_rounded_box`), composites a soft analytic drop shadow, rounded card body, clipped top category strip, crisp inner border, and the selection/hover outline in a single pass.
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
| 1,000 nodes / 3,000 edges | First frame | 2605.485 ms | **1433.445 ms** | **1.82×** |
| 1,000 nodes / 3,000 edges | Frame p50 | 578.751 ms | **64.009 ms** | **9.04×** |
| 1,000 nodes / 3,000 edges | Frame p95 | 619.534 ms | **185.151 ms** | **3.35×** |

Key observation: across a **20× increase in nodes (50 → 1,000)** and **31× increase in edges (96 → 3,000)**, `frame_p50` now scales nearly flat (`47.98 ms → 59.19 ms → 64.01 ms`, dominated by `llvmpipe` debug window compositing) instead of exploding linearly (`112 ms → 222 ms → 579 ms`).

### 6.1 Local real-hardware validation (macOS, Metal, Intel Iris Plus 655)

Release build, MacBook Pro 15,2 (Intel Core i5-8259U, Intel Iris Plus Graphics 655, Metal 3), macOS 15.8.3, external 3840×2160 display at 1920×1080 logical scaling, 1280×800 benchmark window, 30 recorded frames after 5 warm-up frames. The window opened by `canvas_bench` does not expose `gpu_specs`, but the adapter probe selected the integrated Metal GPU; `software` and `gpui` runs used `OPENFLOW_CANVAS_BACKEND`.

| Scene | Backend | First frame | Frame p50 | Frame p95 |
| :--- | :--- | ---: | ---: | ---: |
| 50 nodes / 96 edges | Hardware (`WgpuHardware`) | 234.815 ms | 16.700 ms | 24.582 ms |
| 50 nodes / 96 edges | Software (`SoftwareRaster`) | 213.688 ms | 16.667 ms | 26.509 ms |
| 50 nodes / 96 edges | GPUI (`GpuiBatched`) | 194.007 ms | 16.692 ms | 25.714 ms |
| 200 nodes / 600 edges | Hardware (`WgpuHardware`) | 266.118 ms | 16.679 ms | 27.213 ms |
| 200 nodes / 600 edges | Software (`SoftwareRaster`) | 228.909 ms | 16.703 ms | 26.800 ms |
| 200 nodes / 600 edges | GPUI (`GpuiBatched`) | 226.480 ms | 18.737 ms | 52.455 ms |
| 1,000 nodes / 3,000 edges | Hardware (`WgpuHardware`) | 1313.994 ms | 16.671 ms | 17.609 ms |
| 1,000 nodes / 3,000 edges | Software (`SoftwareRaster`) | 457.361 ms | 16.788 ms | 17.252 ms |
| 1,000 nodes / 3,000 edges | GPUI (`GpuiBatched`) | 296.302 ms | 42.095 ms | 56.205 ms |

The static benchmark is vsync-limited: p50 sits at the 60 Hz interval whenever the backend keeps up. On this Intel integrated GPU, `WgpuHardware` paid one-time Metal device/pipeline creation on the first frame (1.31 s at 1,000 nodes) but held p50 at 16.7 ms and p95 at 17.6 ms. `SoftwareRaster` opened faster at 1,000 nodes (457 ms) with a similar steady state, while `GpuiBatched` opened fastest (296 ms) but settled at 42 ms / 56 ms p50 / p95. `GpuiBatched` stayed at vsync at 50 nodes and was usable at 200 nodes, as expected for the escape hatch. A separate 60-frame hardware run at 200 nodes measured p50 33.347 ms / p95 44.331 ms under build load, so tail numbers should be read as load-sensitive. The benchmark does not animate the viewport; gesture-time readback and upload cost still needs a real interaction run.

## 7. Verification & Regression Gates

After implementation, validate with:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- --deny warnings
cargo test -p node-graph
cargo test -p ui --lib canvas
cargo build -p ui --example canvas_bench
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 50 --edges 150 --frames 15
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 15
OPENFLOW_CANVAS_BACKEND=software ./target/release/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 30
OPENFLOW_CANVAS_BACKEND=gpui ./target/release/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 30
```

On hardware macOS / Windows / Linux GPUs, run with `--check-budget --nodes 1000 --edges 3000 --frames 60` to enforce `first <= 500ms`, `p95 <= 16.7ms`, and `p99 <= 33.0ms`. The benchmark runs a static viewport, so its steady-state numbers exercise the frame cache; use the application for pan/zoom gesture validation.

## 8. Phase 2 Audit Fixes & Phase 3 Pan/Zoom Optimizations

### 8.1 Phase 2 Correctness Fixes

1. **Hidden-edge active/running visibility parity (`element.rs`)**: `edge_visible == false` now gates only inactive edges; selected, hovered, highlighted, dragged, and running edges (plus run-motion dots) remain visible in both `WgpuHardware` and `SoftwareRaster`, matching `GpuiBatched`.
2. **Arc-length run-dot sampling (`element.rs`)**: Replaced index-based interpolation (`sample_edge_progress`) with `render::arc_sample(&geometry.samples, progress)` so pulse dots travel at constant speed along curved Bezier edges.
3. **Retina 1×/2× grid spacing consistency (`canvas_shaders.wgsl`, `wgpu_canvas.rs`, `element.rs`)**: Precompute `render::grid_spacing(grid_size, viewport.zoom)` in logical pixels on CPU and pass it via `CanvasUniforms.grid_spacing`, removing the physical-pixel doubling loop from WGSL and software raster so the dot grid no longer snaps to 2× density when transitioning between 1× gesture frames and 2× Retina settled frames.
4. **Premultiplied Porter-Duff border compositing (`canvas_shaders.wgsl`)**: Replaced `max(surface.a, border.a)` in `fs_card` and `fs_circle` with proper premultiplied `border over fill` compositing so `PortEmphasis::Incompatible` (transparent interior with translucent border) preserves a transparent interior instead of tinting it black.
5. **Software card subpixel AA & dead branch cleanup (`wgpu_canvas.rs`)**: Removed dead `radius <= 0.5` branch in `draw_software_grid` and preserved full subpixel AA on left/right edges when taking the opaque interior scanline fast path in `draw_software_card`.
6. **Zoom layout quantization consistency (`element.rs`)**: `layout_as_root` `available` space and `measured` back-projection now use `effective_zoom` (matching `scaled_rem_size`), preventing Taffy relayout jitter on every zoom tick during gestures.

### 8.2 Phase 3 Pan/Zoom Architecture

* **Retained World-Space GPU Scene (`element.rs`, `wgpu_canvas.rs`, `canvas_shaders.wgsl`)**:
  * `GraphData` maintains a monotonic `generation: u64` bumped only on actual node/edge mutations (`replace`, `set_node_measured_size`).
  * `compute_retained_scene_key` hashes world-space scene state in $O(1 + |\text{selection}| + |\text{preview}| + |\text{running}|)$ time, eliminating per-frame $O(N+E)$ coordinate hashing.
  * `EdgeInstance`, `CardInstance`, and `CircleInstance` store world-space coordinates and logical sizes; `WgpuCanvasRenderer` skips all vertex-buffer uploads when `scene_key` is unchanged, writing only the 80-byte `CanvasUniforms` during pan and zoom.
  * `vs_edge`, `vs_card`, and `vs_circle` perform world-to-screen transforms and frustum culling in the vertex stage, and `vs_edge` emits tight Oriented Bounding Box (OBB) quads for diagonal polylines and cubic Beziers to cut fragment overdraw on integrated GPUs (e.g., Intel Iris Plus 655).
  * `WgpuCanvasRenderer::try_new_hardware(preferred_device_name)` matches GPUI's active GPU via `enumerate_adapters` to avoid waking a mismatched GPU on dual-GPU systems.
* **Zero GPUI-Only Cloning on Offscreen Path (`element.rs`)**:
  * When `backend_kind != GpuiBatched`, `prepaint_canvas` skips building GPUI-only `FrameBatches`/`PortPaint` vectors, skips cloning 3,000 `EdgeGeometry` values per frame, and skips `actual_ids`/`overscan_ids` sorting when `on_visible_nodes` is inactive or below `FULL_DETAIL_MIN_ZOOM`.
* **Incremental Software Rasterizer (`wgpu_canvas.rs`)**:
  * `SoftwareCanvasRenderer` retains its BGRA framebuffer across frames. On pure integer-pixel pans with unchanged `scene_key`, it shifts the framebuffer in-place (`copy_within`) and rasterizes only the exposed L-shaped dirty strips (verified byte-for-byte identical to full redraw).
  * `draw_software_card` applies the fast opaque interior scanline fill to all opaque cards (including bordered and category-striped nodes) while keeping exact SDF shading on corners, borders, strips, and subpixel AA edges.

### 8.3 Phase 3 Verified Measurements (Linux `llvmpipe`, Debug `opt-level=0`)

* **Micro-benchmark (`phase3_pan_zoom_microbench`, 1,000 nodes / 3,000 edges / 2,000 ports, 1280×800, debug)**:
  * Software full redraw p50: `98.12 ms`
  * Software scroll-blit + L-shaped dirty-strip pan p50: **`3.77 ms`** (**26.0× speedup**, byte-for-byte identical)
* **Real-window `canvas_bench` (`llvmpipe`, debug, 1280×800, 1,000 nodes / 3,000 edges)**:
  * Before offscreen `prepaint_canvas` clone elimination: `frame_p50 = 112.191 ms`, `frame_p95 = 396.774 ms`
  * After offscreen `prepaint_canvas` clone elimination: `frame_p50 = 96.861 ms`, `frame_p95 = 297.101 ms` (remaining ~83–97 ms is `llvmpipe` software X11 window compositing; 50 nodes measures `82.982 ms` on the same host).
* **Note**: Hardware macOS Metal (MacBook Pro 2018 / Intel Iris Plus 655) pan/zoom FPS must be validated directly on macOS hardware.

### 8.4 Phase 3B Follow-Up Roadmap (macOS Native Zero-Copy Presentation)

Currently, Tier 1 (`WgpuHardware`) copies the BGRA8 offscreen texture to a CPU staging buffer and wraps it in `Arc<RenderImage>` (which GPUI re-uploads to its Metal sprite atlas). On macOS, GPUI exposes `Window::paint_surface(bounds, CFRetained<CVPixelBuffer>)`. A macOS-native follow-up (Phase 3B) can eliminate the GPU→CPU→GPU round-trip by backing the offscreen `wgpu` Metal texture with an `IOSurface`-backed `CVPixelBuffer` (using `wgpu::hal::api::Metal` on `#[cfg(target_os = "macos")]`) and presenting it directly via `window.paint_surface`. This is intentionally deferred to a macOS-compiled follow-up so zero unverified `unsafe` Objective-C/Metal FFI is shipped from Linux.
