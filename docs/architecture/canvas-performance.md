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
3. Enumerate the `wgpu` adapters and prefer the one whose `info.name` matches `window.gpu_specs().device_name`, then a `DiscreteGpu`, then an `IntegratedGpu`; apply the adapter's texture resolution limits to the device request.
4. Accept **Tier 1 (`WgpuHardware`)** only when the chosen adapter is `DiscreteGpu` or `IntegratedGpu` and the adapter can fit the 4096-pixel offscreen canvas. Any `Cpu`, `VirtualGpu`, `Other`, or `None` adapter automatically routes to **Tier 2 (`SoftwareRaster`)**, which rasterizes the same `WgpuCanvasFrameInput` (dot grid, antialiased Bezier/polyline edges, rounded cards with strips and borders, and port circles) directly into a 1× logical-resolution BGRA8 `Arc<RenderImage>` on CPU—bypassing `tiny_skia_path`, `path_winding::bin`, and `llvmpipe` vector shaders—and shares the same frame cache and `window.drop_image` lifecycle. If an image cannot be produced (for example a 0×0 viewport), Tier 3 (`GpuiBatched` `PaintQuad`) acts as a zero-panic safety net.

### Tier 1 (`wgpu` → GPUI `RenderImage`) Lifecycle

* Renders into a BGRA8 offscreen texture matching GPUI's native `RenderImage` pixel layout (zero channel swizzle).
* Uses 1× logical pixel resolution while a pan/zoom gesture is active, upgrading to full `window.scale_factor()` resolution once the viewport settles.
* Caches the rendered `Arc<RenderImage>` keyed by the retained scene key (graph identity and version, node appearance and z order, selection, drag/resize preview, hover, connection preview, run state, theme colors and style tokens), the pixel size and render scale, the viewport bits, and the grid settings. Idle frames reuse the cached image with no GPU submission or readback. Node z-order changes bump the graph version, so a raise or a persisted reorder invalidates the image while a pan or zoom keeps it because only the camera uniforms change.
* Explicitly calls `window.drop_image(previous)` whenever the cached `Arc<RenderImage>` is replaced so GPUI's `WgpuAtlas` / Metal sprite atlas reaps previous textures on the next frame without VRAM growth.

## 5. WGSL 4-Pass Analytic SDF Pipeline (`library/node-graph/src/canvas_shaders.wgsl`)

1. **Procedural Grid Pass**: Renders a single fullscreen triangle (`vertex_index` 0..3). For each fragment, transforms screen coordinates to world coordinates, computes the distance to the nearest point of the world lattice at `uniforms.grid_spacing`, and antialiases with `fwidth`. The lattice step comes from `render::grid_spacing` on the CPU (§8.2), so cost is $O(1)$ geometry regardless of zoom or viewport size.
2. **Instanced Edge Pass**: Each polyline segment or cubic piece is submitted as a 56-byte `EdgeInstance` (`p0`, `p1`, `p2`, `p3`, `color`, `width`, `style`). `push_world_edge_instances` splits a cubic into 1 to 8 pieces, one per 160 world units of control polygon, when the instances are built. Every piece has its own small bounding box, so long curves are smooth and shade fewer empty pixels. The vertex shader expands an oriented bounding box around the control polygon (padded by stroke half-width + AA margin), culls instances outside the viewport, and the fragment shader evaluates analytic distance to line segments (for polylines) or a 12-segment piecewise cubic Bezier approximation with `fwidth` AA.
3. **Instanced Card Pass**: Each node is submitted as an 80-byte `CardInstance` (`bounds`, `fill_color`, `border_color`, `strip_color`, `radius`, `border_width`, `shadow`, `strip_height`). The vertex shader expands by shadow blur radius and culls instances outside the viewport; the fragment shader computes signed distance to a rounded box (`sd_rounded_box`), composites a soft analytic drop shadow, rounded card body, clipped top category strip, crisp inner border, and the selection/hover outline in a single pass.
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
./scripts/build.sh
cargo test -p node-graph
cargo test -p ui --lib canvas
cargo test -p node-graph --lib -- --ignored --nocapture phase3_pan_zoom_microbench
cargo build -p ui --example canvas_bench
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 50 --edges 150 --frames 15
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 15
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 15 --spread
xvfb-run -a -s "-screen 0 1280x800x24" ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 15 --spread --groups
OPENFLOW_CANVAS_BACKEND=software ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 30
OPENFLOW_CANVAS_BACKEND=gpui ./target/debug/examples/canvas_bench --bench --nodes 1000 --edges 3000 --frames 30
```

On hardware macOS / Windows / Linux GPUs, run with `--check-budget --nodes 1000 --edges 3000 --frames 60` to enforce `first <= 500ms`, `p95 <= 16.7ms`, and `p99 <= 33.0ms`. The benchmark runs a static viewport, so its steady-state numbers exercise the frame cache; use the application for pan/zoom gesture validation.

## 8. Pan and Zoom Rendering

### 8.1 Retained World-Space Scene

`GraphData::version` is a monotonic counter that changes only when node or edge geometry changes (`GraphData::replace`, `GraphData::set_node_measured_size`). `element.rs` combines it with the graph entity identity, node appearance (category color or far-zoom block color), selection, drag/resize preview, hover, connection preview, run state, theme tokens and edge styling into a scene key.

`EdgeInstance`, `CardInstance` and `CircleInstance` store world-space coordinates and logical sizes, so panning and zooming rewrite only the 80-byte `CanvasUniforms` (camera origin, zoom, grid spacing, colors, scale parameters). `WgpuCanvasRenderer` uploads the three instance buffers only when the scene key changes. `vs_edge`, `vs_card` and `vs_circle` transform world space to screen space, cull instances whose expanded bounds miss the viewport, and `vs_edge` emits an oriented bounding box around the control polygon instead of the axis-aligned hull, which removes the overdraw of diagonal edges on integrated GPUs.

`WgpuCanvasRenderer::try_new_hardware(preferred_device_name)` enumerates adapters, prefers the adapter whose name matches the GPU GPUI reports for the window, then a discrete and then an integrated adapter. It returns `None`, which routes the canvas to `SoftwareRaster`, when no `DiscreteGpu` or `IntegratedGpu` adapter can fit the 4096-pixel offscreen target.

When the backend is not `GpuiBatched`, `prepaint_canvas` skips work that only the GPUI path needs: `FrameBatches` and `PortPaint` collection, `EdgeGeometry` cloning, and the `on_visible_nodes` id sorting when the handler is absent or the zoom is below `FULL_DETAIL_MIN_ZOOM`.

### 8.2 Edge, Port, Grid and Card Shading Rules

* **Hidden edges.** `EdgePresentation::visible() == false` hides inactive edges only. Selected, hovered, highlighted, dragged and running edges, and their run dots, stay visible in every backend.
* **Edge strength.** `rebuild_static_scene` resolves the width and strength of each static edge once ([rules](modules/node-graph.md)), sorts the edges from weak to strong and stores the strength in `color.a`. `CanvasUniforms.edge_dim_params` carries the focus dimming in `x` and the far-zoom fade of weak edges in `y`, so selection, hover and zoom change no static buffer. `vs_edge` and `draw_software_edge` mix the edge color into `background_color` by the resulting strength and draw it opaque, and skip a static edge below `MIN_EDGE_STRENGTH`. An instance without joined ends that covers less than one pixel is skipped too. `GpuiBatched` applies the same functions from `render.rs` and paints one path for each width and strength step of 1/8, weakest first.
* **Dashes.** A dashed edge has the same instances as a solid one. `edge_dash_style` packs the arc length at the start of the piece, modulo the 14-unit period and in steps of 1/256 unit, into `style` above the flags. `fs_edge` measures the arc length to the nearest point of the 12-segment curve and leaves out the 6-unit gaps, and `draw_software_edge` draws only the dashes of each flattened segment (`segment_dashes`). `GpuiBatched` builds its dashes on the CPU in `append_dashed_edge`.
* **Lit card.** Lighting the edges of a hovered or focused card changes only the dynamic overlay: the static instances of those edges are hidden through patches and the active edges are pushed to the dynamic buffer.
* **Joined edge pieces.** `style` carries the flags `EDGE_JOINS_START` and `EDGE_JOINS_END` for ends of cubic pieces that continue in another instance. At such an end `fs_edge` cuts the round cap along the line perpendicular to the shared tangent, and exactly one of the two pieces owns each pixel, so translucent edges show no darker dots. The points, color and stroke are flat-interpolated, so both pieces compare a pixel with identical join coordinates. `draw_software_edge` carries the last two pixel stamps into the next segment or piece and blends only the coverage that they do not already have. The software raster flattens each piece to a 0.25-pixel tolerance with at most 32 segments.
* **Run dots.** `render::arc_sample` samples the edge by arc length, so a dot crosses a curved edge at constant speed.
* **Arrowheads.** The last instance of every edge carries the flag `EDGE_ARROW`. `vs_edge` enlarges the quad of that instance and `fs_edge` joins a triangle at `point3` to the stroke, so an arrowhead costs no extra instance or draw call. `CanvasUniforms.edge_dim_params.z` holds its length, 10 logical pixels or 0 below `FAR_ZOOM_SHADOW_THRESHOLD`. `draw_software_arrowhead` rasterizes the same triangle, and `render::build_arrowheads` adds it to the `GpuiBatched` paths.
* **Grid spacing.** `render::grid_spacing(grid_size, zoom)` selects the lattice step from the logical zoom on the CPU and `CanvasUniforms.grid_spacing` carries it in world units. `fs_grid` and `draw_software_grid` then place dots at the same world lattice at every render scale, so a 1x gesture frame and a 2x settled frame show the same dot density and the same alignment.
* **Port size.** Idle ports carry a negative radius sentinel in `CircleInstance`, and `vs_circle` and `draw_software_circle` resolve it to `render::port_diameter(zoom)` from the uniforms. The port diameter follows the zoom without rebuilding the instance buffer. The far-zoom block path uses a second sentinel that both rasterizers cull below `FAR_ZOOM_PORT_THRESHOLD`.
* **Border compositing.** `fs_card` and `fs_circle` composite the category strip and the border over the fill with premultiplied alpha. A transparent interior with a translucent border stays transparent instead of being tinted by the border color.
* **Zoom-quantized layout.** `prepaint_canvas` lays out node content at `effective_zoom`, which quantizes the zoom to 1/20 while a gesture or viewport change is active, and divides the measured size by the same value. Taffy therefore keeps its layout while the zoom changes between the quantized steps.
* **Software cards.** `draw_software_card` fills the opaque interior with a scanline copy and shades corners, category strips, borders and subpixel edges from the rounded-box signed distance; `composite_over_bgra` applies the border and strip in the same order as the shader.
* **Hidden parts.** `render_software_region` drops an edge instance outside the drawn region before it decodes the style (`edge_misses`), and a level part of a cubic is one instance instead of up to eight. `GpuiBatched` leaves out the parts of a line outside the canvas, hands whole cubics to the path builder and paints active edges in groups of at most 16 per width. Active edges follow their route at every zoom. Only when the selected cards and the selected, highlighted and running edges bring more than `FAST_EDGE_COUNT_THRESHOLD` active edges below `FAR_ZOOM_SHADOW_THRESHOLD` are they drawn with the same simplified elbows as resting ones; `active_edges_are_elbows` decides that for the drawing, the run glow, the run dot and hit testing together. Elbow parts that lie on the same line and overlap are merged before the path is built (`merge_elbow_parts`), because GPUI shades every pixel against all outline pieces of its cell. An edge with invalid coordinates is skipped and does not affect its group.

### 8.3 Incremental Software Raster

`SoftwareCanvasRenderer` keeps its BGRA framebuffer between frames. When the camera moves by whole pixels and neither the scene key nor any other uniform changes, it shifts the framebuffer in place and rasterizes only the two exposed strips. A camera delta that is not a whole pixel within 1e-3 px forces a full redraw, which bounds accumulated subpixel drift. `software_scroll_blit_matches_full_redraw_byte_for_byte` and `software_scroll_blit_matches_full_redraw_at_fractional_zoom` assert that the shifted frame is byte-identical to a full redraw.

### 8.4 Measured Software Raster Cost

`phase3_pan_zoom_microbench` renders 1,000 nodes, 3,000 edges and 2,000 ports into 1280×800 and alternates a full redraw with a whole-pixel pan.

| Host | Build | Full redraw p50 | Full redraw p95 | Scroll-blit p50 | Scroll-blit p95 |
| :--- | :--- | ---: | ---: | ---: | ---: |
| Linux `llvmpipe` | debug | 98.12 ms | not recorded | 3.77 ms | not recorded |
| macOS 15.8.3, Intel Core i5-8259U | debug (`opt-level = 0`) | 97.92 ms | 99.40 ms | 5.06 ms | 6.45 ms |

Re-measure with `cargo test -p node-graph --lib -- --ignored --nocapture phase3_pan_zoom_microbench`.

### 8.5 Tier 1 Presentation Cost

Tier 1 presents through a GPU-to-CPU hop: `WgpuCanvasRenderer::render` copies the offscreen texture into a staging buffer, waits for the device, and wraps the pixels in `Arc<RenderImage>`, which GPUI uploads into its sprite atlas. That hop sets the per-frame floor for the backend and is why Tier 1 renders gestures at 1x and restores `window.scale_factor()` resolution once the viewport settles.

### 8.6 Overlapping Card Paint Order

Cards are hosted GPUI elements, so their text and media cannot be rasterized into the offscreen card layer. A single batched frame pass followed by one content pass would paint every card's content above every card's frame, letting a lower card's text show through a higher card. The canvas therefore composites only the cards that take part in an overlap, in ascending z order, after the batched content:

1. Background, inactive and active edges, run glows, connection preview and alignment guides.
2. Batched card frames and ports, or the Tier 1/2 offscreen image that already contains every frame and port.
3. Content of every card that does not overlap another painted card.
4. Each overlapping card in ascending z order: its frame (batched frame style, including selection and hover borders and the category strip), then its content element, then its ports in `GpuiBatched`.
5. Resize handles, focus glow and marquee.

`GraphData` maintains the overlap membership incrementally: same-layer cards are marked when their world rectangles have a positive intersection area, while a group only marks against a higher card when the group's `content_size` rectangle (its title/header band, falling back to a 32-world-unit top band when unset) intersects that card, so a group's background frame and its members do not start an occlusion. The marks are refreshed only for the inserted, moved, resized or removed node, a changed `content_size` or layer, and their previous and current neighbours. Rendering reads membership in O(1) per painted card, so no spatial query is added to a frame. Cards outside any overlap keep the batched frame and content passes in all three tiers, and the Tier 1/2 retained image is unchanged. Preview moves and resizes raise the affected card and any card intersecting the resize preview for the duration of the gesture, and the marks are not part of the retained scene key. A raised card enters the per-card pass only when its preview frame intersects another painted card's frame, so a multi-selection drag of non-overlapping cards stays batched.

Ordering is `(layer, session raise, selection, document order)`, with groups at `layer = -1` so they stay below member cards. `GraphData::raise_nodes` advances a session-only counter on click, marquee selection and drag release; a completed drag also writes `ViewPatch::BringNodesToFront` in the same canvas transaction as its move so the node order in the canvas file records the new stacking for the next session. The reorder moves a raised node after its last sibling's subtree under the same parent, and moves a raised group with its whole subtree in parent-first order, so the document keeps parents before children. A click that does not move a card changes only the session counter and writes no file. Hit testing uses the same key, so the top-most card is painted last and found first by hit testing.
