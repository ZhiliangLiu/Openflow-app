# node-graph work order

## 1. Overview

`node-graph` is Openflow's own GPUI infinite-canvas control, responsible for the viewport (pan, zoom), hosting nodes, drawing and dragging edges, selection, hit testing, virtualization and the minimap. It does not know node business or the canvas file format: node content is supplied by the caller as GPUI elements, all changes are reported as `GraphEvent`s, and the control holds only transient interaction state such as drag previews, marquee rectangles and connection previews. Contracts, boundaries and acceptance follow the [node-graph module spec](../../architecture/modules/node-graph.md), and tokens follow the [theme module spec](../../architecture/modules/theme.md).

## 2. Implementer rules

1. Implement in a separate git worktree based on the `rust` branch. Each implementer modifies only the paths listed in this task's "Files" column and does not modify other modules' code, documentation or the root `Cargo.toml`.
2. No source file contains comments (`//`, `/* */`, `///` and `//!` are all banned). Code sketches are likewise comment-free.
3. Production code contains no `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `unsafe`, and no `let _ =` discarding fallible results; test code may use `unwrap`.
4. Use only the dependencies T1 writes into `library/node-graph/Cargo.toml`: `gpui-kit`, `theme`, `tracing`, with `gpui-kit` with the `test-support` feature as a dev dependency. Add no dependencies; when a new dependency is needed, stop and hand it to the module owner. Do not depend directly on `gpui`, `gpui-pre` or `gpui-component`, and do not depend on any crate under `crates/` or on `types`.
5. Always obtain GPUI through `gpui_kit`. Never write `use gpui_kit::*;` in any file of this crate: GPUI's `Point` and `Size` conflict with same-named types in this package, and the glob under `test-support` also brings GPUI's `test` macro into scope, shadowing Rust's `#[test]`. Import by name and distinguish with aliases, for example `use gpui_kit::{Point as PixelPoint, Size as PixelSize}`.
6. Log directly with `tracing`, not `logging`; do not override the default target; high-frequency events (per frame, per drag, per hit) are at most `trace`. The control produces no interface text and therefore has no i18n keys; accessibility labels are provided by the caller in node elements.
7. Use `git show master:<path>` to read the old behavior listed for the task, migrate behavior only through words and tests, and do not move TypeScript into Rust.
8. Run the commands in the task's "Completion criteria" at the end of each task. T1's first build omits `--locked` to write `Cargo.lock`, and all other commands always include `--locked`.
9. Intermediate warnings: T1's stubs and the in-crate functions of T2–T6 have no callers until the consumer tasks merge, producing `dead_code` warnings (for example `fit_viewport`, `center_viewport` and `content_bounds` are not called until T8). These are the only allowed intermediate warnings, and they must not be suppressed with `#[allow]`, `#[expect]`, underscore-prefixed fields or `pub` visibility; unused parameters of T1's stub functions may temporarily take a `_` prefix, removed by the task implementing that function. The check command is `cargo clippy -p node-graph --all-targets --locked 2>&1 | grep -E '^(warning|error)' | grep -v -E 'never (used|read|constructed)|generated [0-9]+ warnings?'`, expected to have no output. After T8 merges, switch to `--deny warnings`, and no warnings may remain then.

## 3. Dependency graph and parallelism

### 3.1 Cross-module prerequisites

- **Task 1 (scaffolding) in the theme work order**: provides `gpui-kit = { version = "=0.12.0", default-features = false, features = ["gpui-pre", "component", "x11"] }`, `theme = { path = "library/theme" }`, `node-graph = { path = "library/node-graph" }` and `tracing` in the root `[workspace.dependencies]`, creates a buildable `library/theme` package, and defines contract types such as `AppTheme`, `Elevation` and `impl gpui_kit::Global for AppTheme`. This work order's T1 depends on it.
- **The task in the theme work order that provides canvas tokens**: theme's T3 style tokens (`style.canvas.grid_size`, `style.canvas.grid_dot`, `style.canvas.edge_width`, `style.canvas.edge_active_width`, `style.space.node_padding`, `style.border.width`, `style.radius.md`), T4 built-in palettes (`colors.surface.{canvas,node}`, `colors.border.default`, `colors.state.selected`, `colors.canvas.{grid,edge,edge_active,port}`) and T7 theme composition (`AppTheme::resolve`, `AppTheme::shadow`). This work order's T5 depends on them.
- **The task in the theme work order that provides `ThemeRegistry::with_builtins` and `ThemeRegistry::resolve`**: theme's T8 registry. T5's default theme fallback, the test host from T5 onward and the T9 example depend on it.

Theme style token types are `Pixels`, and this package converts them with `f32::from(pixels)` when using them as world units.

### 3.2 Dependency graph of this module

- T2 needs T1.
- T3 needs T1.
- T4 needs T1 and T3.
- T5 needs T2 and T4, plus theme's T3, T7 and T8.
- T6 needs T5.
- T7 needs T4, T5 and T6.
- T8 needs T6.
- T9 needs T6.
- T10 needs T7 and T8.

### 3.3 Parallel groups

| Wave | Concurrent | Start condition | Handoff |
|---|---|---|---|
| 1 | T1 scaffolding and contracts | theme task 1 has merged | crate root, all module stubs, public types, test entry point |
| 2 | T2 viewport math, T3 spatial index and edge geometry | T1 has merged | pure functions and unit tests |
| 3 | T4 `GraphData` controlled projection | T3 has merged | projection, incremental index, invalid input handling |
| 4 | T5 elements and drawing | T2, T4 and theme T3, T7, T8 have merged | `NodeGraph` element, drawing, test host |
| 5 | T6 interaction and events | T5 has merged | interaction state machine and events |
| 6 | T7 virtualization and counting tests, T8 `GraphController` and minimap, T9 example | T6 has merged | proof of virtualization and zero recomputation; controller, minimap; 2k/5k example and manual timing |
| 7 | T10 host interaction and edge presentation extensions | T7 and T8 have merged | blank double-click, node hover, `EdgePresentation` and dashed flow animation, `fit_with_max_zoom` |
| 8 | Final acceptance (module owner) | T1–T10 have merged | all command results and manual records in §7 |

### 3.4 File ownership and merging

| Task | Exclusive paths |
|---|---|
| T1 | `library/node-graph/Cargo.toml`, `Cargo.lock`, `library/node-graph/src/node_graph.rs`, `library/node-graph/src/contracts.rs`, `library/node-graph/tests/integration/main.rs`; creates all empty files and stubs |
| T2 | `library/node-graph/src/viewport.rs` |
| T3 | `library/node-graph/src/spatial.rs`, `library/node-graph/src/edge_path.rs` |
| T4 | `library/node-graph/src/data.rs`, `library/node-graph/tests/integration/support.rs`, `library/node-graph/tests/integration/data.rs` |
| T5 | `library/node-graph/src/element.rs`, `library/node-graph/src/render.rs`, `library/node-graph/tests/integration/support_host.rs`, `library/node-graph/tests/integration/render.rs` |
| T6 | `library/node-graph/src/interaction.rs`, `library/node-graph/tests/integration/interaction.rs` |
| T7 | `library/node-graph/tests/integration/virtualization.rs` |
| T8 | `library/node-graph/src/controller.rs`, `library/node-graph/src/minimap.rs`, `library/node-graph/tests/integration/controller.rs`; modifies `library/node-graph/src/element.rs` in two places in wave 6 (see T8) |
| T9 | `library/node-graph/examples/large_graph.rs` |
| T10 | modifies `library/node-graph/src/{contracts,viewport,data,controller,render,interaction,element}.rs` and `library/node-graph/tests/integration/{support_host,interaction,render,virtualization,controller}.rs` in wave 7 |

- When T8 modifies `element.rs` in wave 6, T5 has already merged and no other task in the same wave edits it; T10 runs independently in wave 7, when T1–T8 have all merged, so it does not concurrently modify the same files as other tasks.
- `Cargo.lock` is modified only by T1. T1 serializes with the tasks that update the lock file in the theme and rich-text work orders: the later merger first syncs the already merged `Cargo.lock` to its own branch, then runs `cargo build -p node-graph` to resolve this package's dependencies, and finally commits.
- Each implementer modifies only their own task's files. The module owner merges by wave and runs the final acceptance in wave 8.

## 4. Final file tree

| File | Responsibility |
|---|---|
| `Cargo.lock` | pins the dependency resolution introduced by T1 |
| `library/node-graph/Cargo.toml` | package manifest, `[lib] path`, dependencies and dev dependencies |
| `library/node-graph/src/node_graph.rs` | private module declarations, `pub use contracts::*;` |
| `library/node-graph/src/contracts.rs` | all public data types, and re-exports `NodeGraph`, `GraphData`, `GraphController`, `MiniMap` |
| `library/node-graph/src/viewport.rs` | screen and world coordinate conversion, anchored zoom, clamping, snapping, fitting, config sanitization |
| `library/node-graph/src/edge_path.rs` | port anchors, Bezier and polyline control points, sampling, bounding boxes, point-to-path distance |
| `library/node-graph/src/spatial.rs` | world-space index, port grid, marquee rules |
| `library/node-graph/src/data.rs` | `GraphData` controlled projection, incremental updates, invalid input filtering and warnings |
| `library/node-graph/src/element.rs` | `NodeGraph` builder, `IntoElement`, the custom element `GraphCanvas`, virtualization, node layout and measurement |
| `library/node-graph/src/render.rs` | drawing of background, grid, edges (solid, focus dimming and dashed flow), node frames, ports, previews and marquee |
| `library/node-graph/src/interaction.rs` | the interaction state machine for pointer, wheel, pinch and drag-and-drop, and event production |
| `library/node-graph/src/controller.rs` | `GraphController` |
| `library/node-graph/src/minimap.rs` | `MiniMap` |
| `library/node-graph/tests/integration/main.rs` | the single integration test entry point, containing only `mod` lines |
| `library/node-graph/tests/integration/support.rs` | the counting `tracing` subscriber and graph fixtures |
| `library/node-graph/tests/integration/support_host.rs` | the GPUI test host view and window helpers |
| `library/node-graph/tests/integration/data.rs` | integration tests for projection, incremental updates and warnings |
| `library/node-graph/tests/integration/render.rs` | positioning, zoom, measurement, theme fallback |
| `library/node-graph/tests/integration/interaction.rs` | dragging, selection, connecting, viewport, right click, double click, drag and drop |
| `library/node-graph/tests/integration/virtualization.rs` | 5k node virtualization and zero recomputation for pure viewport updates |
| `library/node-graph/tests/integration/controller.rs` | controller and minimap |
| `library/node-graph/examples/large_graph.rs` | the 2k/5k node window example and timing mode |

Integration tests live in the `tests/integration/` directory with a single test binary, for two reasons: the test modules share `support.rs` and `support_host.rs`; split into multiple `tests/*.rs` files, each binary uses only part of the helper functions, producing `dead_code` warnings that violate `--deny warnings`. Filtering tests by module is `cargo test -p node-graph --test integration data::`.

## 5. Architecture sketch

```text
ui view
  ├─ Entity<GraphData> ── GraphData::new / replace (confirmed graph)
  ├─ Viewport, Selection, GraphConfig, EdgePresentation (passed in each frame)
  └─ NodeGraph::new(id, graph)…on_event(handler)
        │ IntoElement
        ▼
  div(id) ── on_drop::<ExternalPaths>
    └─ GraphCanvas (custom Element)
         request_layout: fill the parent container
         prepaint: sanitize config → compute the visible world rectangle (including overscan)
                   → GraphData queries visible nodes and edges → call node_renderer to build only visible nodes
                   → lay out and position nodes in scaled rem → collect measurements (reported via window.defer)
                   → insert hitbox, register interaction listeners (interaction)
         paint: background → grid → edges → node frames and content → ports → connection preview → marquee
        │
        ▼
  interaction state machine ── hit testing with GraphData's index ── emits GraphEvent
        │ (after releasing the RefCell borrow)
        ▼
  handler(GraphEvent, window, cx) → ui → app → CanvasCommand → canvas → new GraphData
```

- Pan, zoom, marquee and edge presentation updates only change the passed-in `Viewport`, `Selection`, `EdgePresentation` or transient previews and do not trigger `GraphData` projection, index or edge geometry recomputation.
- Coordinate conventions: world coordinates are `f32`; `Viewport { offset, zoom }` means `screen coordinate inside the element = world coordinate × zoom + offset`, with `offset` measured from the element's top-left corner in logical pixels, corresponding one to one with the old Vue Flow viewport's `{x, y, zoom}`. Every `Point` in `GraphEvent`s is a world coordinate.

## 6. Tasks

### T1 Scaffolding and public contracts

- **Purpose**: Write the crate root, all module stubs, public types and the test entry point in one pass so that T2–T9 can run in parallel and no task needs to edit shared files again.
- **Prerequisites**: task 1 (scaffolding) of the theme work order has merged, and the root manifest has workspace dependencies on `gpui-kit`, `theme` and `tracing`.
- **Files**:
  | Path | Action | Purpose |
  |---|---|---|
  | `library/node-graph/Cargo.toml` | Modify | add dependencies; full content in the code sketch |
  | `Cargo.lock` | Modify | generated by `cargo build` |
  | `library/node-graph/src/node_graph.rs` | Modify | replace the whole file with module declarations and re-exports |
  | `library/node-graph/src/contracts.rs` | Modify | write all public types |
  | `library/node-graph/src/viewport.rs`, `edge_path.rs`, `spatial.rs`, `render.rs` | Create | empty files |
  | `library/node-graph/src/data.rs` | Create | `GraphData` stub |
  | `library/node-graph/src/element.rs` | Create | `NodeGraph` builder and callback type aliases |
  | `library/node-graph/src/interaction.rs` | Create | interaction interface stub |
  | `library/node-graph/src/controller.rs`, `minimap.rs` | Create | empty public structs |
  | `library/node-graph/tests/integration/main.rs` | Create | 7 `mod` declarations |
  | `library/node-graph/tests/integration/{support,support_host,data,render,interaction,virtualization,controller}.rs` | Create | empty files |
- **Interfaces**:
  - ID newtypes `NodeId`, `PortId`, `EdgeId`: internally `Arc<str>`, deriving `Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord`; providing `new(id: impl Into<Arc<str>>) -> Self`, `as_str(&self) -> &str`, `From<&str>`, `From<String>`, `Display`. `ui` is responsible for converting to and from `canvas` IDs.
  - Geometry value types `Point { x, y }`, `Size { width, height }`, `Rect { origin, size }`: `f32` public fields, deriving `Clone, Copy, Debug, Default, PartialEq`, providing `const fn new`. `Rect` additionally provides `from_corners(a, b)` (any two corners, non-negative width and height), `right()`, `bottom()`, `center()`, `contains(Point)` (closed interval), `intersects(&Rect)` (closed interval), `intersection_area(&Rect)` (0 when there is no overlap), `contains_rect(&Rect)`, `inflate(f32)`, `union(&Rect)`. These three types are value types that will not gain fields and do not get `#[non_exhaustive]`.
  - Graph data types with public fields `GraphNode`, `GraphPort`, `GraphEdge`, `PortRef`, `Viewport`, `GraphConfig` get `#[non_exhaustive]` per the rules in `crates/AGENTS.md` and implement `Default`; callers write `let mut node = GraphNode::default();` and then assign fields. Defaults: `GraphNode`'s `draggable` is `true`, `resizable` is `false`, `layer` is 0 and `size` is `None`; `GraphPort`'s `direction` is `Output`; `Viewport` is `offset (0, 0)` and `zoom 1.0`; `GraphConfig` is `min_zoom 0.2`, `max_zoom 8.0`, `snap None`, `grid GridStyle::Dots`, `connection_radius 20.0` and `tool GraphTool::Select` (the old zoom range and Vue Flow 1.48.2's default snap radius).
  - `GraphPort.offset`: the world distance of the port center along its side from that side's start (top-left corner). `Left` and `Right` measure from the top edge downward, and `Top` and `Bottom` measure from the left edge rightward. `direction` is `Input` or `Output`; when the validation callback does not judge direction, the control allows any direction.
  - `Selection`: private fields, deriving `Clone, Debug, Default, PartialEq, Eq`; internally stores insertion-order-deduplicated `Vec<NodeId>` and `Vec<EdgeId>` plus corresponding `HashSet`s, so that testing 5k nodes for selection one by one is not quadratic. Methods `new(nodes: impl IntoIterator<Item = NodeId>, edges: impl IntoIterator<Item = EdgeId>) -> Self`, `nodes(&self) -> &[NodeId]`, `edges(&self) -> &[EdgeId]`, `contains_node(&self, &NodeId) -> bool`, `contains_edge(&self, &EdgeId) -> bool`, `is_empty(&self) -> bool`.
  - Enums `PortSide { Top, Right, Bottom, #[default] Left }`, `PortDirection { #[default] Output, Input }`, `EdgeStyle { #[default] Bezier, Polyline }`, `GridStyle { #[default] Dots, Hidden }`, `DetailLevel { #[default] Full, Simplified }`, `GraphTool { #[default] Select, Pan, Marquee }` derive `Clone, Copy, Debug, Default, PartialEq, Eq, Hash`; `GraphTarget { Canvas, Node(NodeId), Edge(EdgeId) }` and `DropPayload { Files(Vec<PathBuf>) }` derive `Clone, Debug, PartialEq, Eq`. All except `PortSide` are `#[non_exhaustive]`. `PortRef` additionally derives `Eq, Hash`. These shapes and fields are pinned by the module spec's contracts.
  - `GraphEvent` matches the spec verbatim, adds `#[non_exhaustive]`, and derives `Clone, Debug, PartialEq`.
  - `element.rs`: all `NodeGraph` fields are private, the builder method signatures match the spec, and later calls override earlier ones; `impl IntoElement for NodeGraph` (`type Element = Stateful<Div>`), with the T1 version returning only `div().id(self.id)`, replaced by the full implementation in T5. The four callbacks are stored as `Rc<dyn Fn…>` with `pub(crate)` type aliases.
  - `data.rs`: the `GraphData` stub has private placeholder fields, `new` returns an empty graph and `replace` does nothing; parameter names take underscore prefixes to avoid unused warnings, removed by T4.
  - `interaction.rs`: see the code sketch, with empty bodies or default return values, and underscore-prefixed parameter names; `preview` returns `&self.preview`. T6 may add fields.
  - `controller.rs`, `minimap.rs`: `#[non_exhaustive] pub struct GraphController {}`, `#[non_exhaustive] pub struct MiniMap {}` with no methods; methods are added by T8 per the module spec's contracts.
- **Steps**:
  1. Replace `library/node-graph/Cargo.toml` with the content in the code sketch, keeping the existing `[package]` and `[lib] path = "src/node_graph.rs"`.
  2. Replace `src/node_graph.rs` entirely with private module declarations: `mod contracts; mod controller; mod data; mod edge_path; mod element; mod interaction; mod minimap; mod render; mod spatial; mod viewport;`, plus `pub use contracts::*;`. Delete the previous `pub mod contracts;` so the public surface is exposed only through re-exports.
  3. Write all the types listed under "Interfaces" above into `src/contracts.rs`, adding `pub use crate::{controller::GraphController, data::GraphData, element::NodeGraph, minimap::MiniMap};` at the end.
  4. Create the stubs for `element.rs`, `data.rs`, `interaction.rs`, `controller.rs` and `minimap.rs` per "Interfaces" and the code sketch; create the remaining empty files.
  5. Create `tests/integration/main.rs` containing only `mod controller; mod data; mod interaction; mod render; mod support; mod support_host; mod virtualization;`, and create the 7 empty module files.
  6. Run `cargo build -p node-graph` (without `--locked`) to write `Cargo.lock`, then run the `--locked` commands per the completion criteria.
- **Code sketches**:

```toml
[package]
name = "node-graph"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true

[lib]
path = "src/node_graph.rs"

[dependencies]
gpui-kit.workspace = true
theme.workspace = true
tracing.workspace = true

[dev-dependencies]
gpui-kit = { workspace = true, features = ["test-support"] }
```

```rust
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphNode {
    pub id: NodeId,
    pub position: Point,
    pub size: Option<Size>,
    pub layer: i32,
    pub ports: Vec<GraphPort>,
    pub resizable: bool,
    pub draggable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Viewport {
    pub offset: Point,
    pub zoom: f32,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GraphConfig {
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub snap: Option<f32>,
    pub grid: GridStyle,
    pub connection_radius: f32,
    pub tool: GraphTool,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum GraphEvent {
    NodesMoved(Vec<(NodeId, Point)>),
    NodeResized(NodeId, Size),
    NodeMeasured(NodeId, Size),
    Connected { from: PortRef, to: PortRef },
    ConnectionDropped { from: PortRef, position: Point },
    EdgeRemoveRequested(Vec<EdgeId>),
    SelectionChanged(Selection),
    ViewportChanged(Viewport),
    NodeActivated(NodeId),
    EdgeActivated(EdgeId),
    ContextMenu { target: GraphTarget, position: Point },
    Drop { position: Point, payload: DropPayload },
    MiniMapNodeClicked(NodeId),
    MiniMapNodeActivated(NodeId),
    MiniMapNodeHovered(Option<NodeId>),
}
```

```rust
pub(crate) type EventHandler = Rc<dyn Fn(GraphEvent, &mut Window, &mut App)>;
pub(crate) type ConnectionValidator = Rc<dyn Fn(&PortRef, &PortRef) -> bool>;
pub(crate) type DetailResolver = Rc<dyn Fn(f32) -> DetailLevel>;
pub(crate) type NodeRenderer = Rc<dyn Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement>;

#[non_exhaustive]
pub struct NodeGraph {
    id: ElementId,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    on_event: Option<EventHandler>,
    validator: Option<ConnectionValidator>,
    detail_level: Option<DetailResolver>,
    node_renderer: Option<NodeRenderer>,
}
```

```rust
#[derive(Default)]
pub(crate) struct Interaction {
    preview: Preview,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Preview {
    pub(crate) moved: HashMap<NodeId, Point>,
    pub(crate) resized: Option<(NodeId, Size)>,
    pub(crate) connection: Option<ConnectionPreview>,
    pub(crate) marquee: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConnectionPreview {
    pub(crate) from: PortRef,
    pub(crate) end: Point,
    pub(crate) target: Option<PortRef>,
    pub(crate) valid: bool,
}

pub(crate) struct FrameInputs {
    pub(crate) graph: Entity<GraphData>,
    pub(crate) selection: Selection,
    pub(crate) viewport: Viewport,
    pub(crate) config: GraphConfig,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) on_event: Option<EventHandler>,
    pub(crate) validator: Option<ConnectionValidator>,
}

impl Interaction {
    pub(crate) fn preview(&self) -> &Preview;
}

pub(crate) fn register_listeners(
    interaction: Rc<RefCell<Interaction>>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    window: &mut Window,
);
```

- **Caveats and pitfalls**:
  - `#[non_exhaustive]` structs cannot be constructed with struct literals outside the crate, not even with `..Default::default()`; tests and the example call `default()` first and then assign fields.
  - `Arc<str>`'s `Default` is the empty string; `NodeId::default()` exists only to satisfy the `Default` derive, and `GraphData` treats an empty ID as an ordinary ID.
  - `NodeGraph` does not implement `Element`, only `IntoElement`; GPUI has a blanket `impl<T: Element> IntoElement for T`, so a local type that does not implement `Element` can implement `IntoElement` separately. Do not use `#[derive(IntoElement)]`, avoiding macro expansion that depends on a path named `gpui`.
  - `dead_code` warnings during the stub phase are expected: unread `NodeGraph` fields, unused `interaction` items, placeholder fields in `data.rs`. Handle them per implementer rule 9 and do not suppress them; once T5 and T6 merge these stubs are called and the warnings disappear.
- **Logging and i18n**: no logging, this task only has types and stubs. No i18n, the control has no text.
- **Tests**: no new tests. `tests/integration/main.rs` and the empty modules must compile.
- **Completion criteria**:
  - `cargo build -p node-graph` succeeds and updates `Cargo.lock`; then `cargo build -p node-graph --locked` succeeds.
  - `cargo test -p node-graph --locked` reports 0 tests and succeeds.
  - The intermediate warning check command in implementer rule 9 has no output.
  - `cargo fmt --check` has no output.

### T2 Viewport math

- **Purpose**: Write coordinate conversion, anchored zoom, clamping, snapping and fitting as pure functions independent of GPUI, so that interaction, the controller and tests all call the same implementation, avoiding zoom drift and rounding differences.
- **Prerequisites**: T1's `Point`, `Size`, `Rect`, `Viewport`, `GraphConfig`.
- **Files**: modify `library/node-graph/src/viewport.rs` (the empty file created by T1), writing the functions below and a `#[cfg(test)] mod tests` at the end of the file.
- **Interfaces** (all `pub(crate)`, callers T5, T6, T8):

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomRange {
    min: f32,
    max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigIssue {
    ZoomRange,
    Snap,
    ConnectionRadius,
    Viewport,
}

pub(crate) fn sanitize_config(config: &GraphConfig) -> (GraphConfig, Vec<ConfigIssue>);
pub(crate) fn sanitize_viewport(viewport: Viewport, range: ZoomRange) -> (Viewport, Option<ConfigIssue>);
impl ZoomRange {
    pub(crate) fn from_config(config: &GraphConfig) -> ZoomRange;
    pub(crate) fn clamp(self, zoom: f32) -> f32;
}
pub(crate) fn world_to_screen(viewport: Viewport, world: Point) -> Point;
pub(crate) fn screen_to_world(viewport: Viewport, screen: Point) -> Point;
pub(crate) fn pan_by(viewport: Viewport, delta: Point) -> Viewport;
pub(crate) fn zoom_at(viewport: Viewport, anchor: Point, factor: f32, range: ZoomRange) -> Viewport;
pub(crate) fn visible_world_rect(viewport: Viewport, view: Size, overscan: f32) -> Rect;
pub(crate) fn snap_point(point: Point, grid: Option<f32>) -> Point;
pub(crate) fn wheel_zoom_factor(pixel_delta_y: Option<f32>, line_delta_y: Option<f32>) -> f32;
pub(crate) fn pinch_zoom_factor(delta: f32) -> Option<f32>;
pub(crate) fn fit_viewport(bounds: Rect, view: Size, padding: f32, range: ZoomRange) -> Viewport;
pub(crate) fn center_viewport(center: Point, zoom: f32, view: Size, range: ZoomRange) -> Viewport;
```

- **Steps**:
  1. Read `git show master:apps/web/src/pages/workspace/panels/canvas/index.vue` lines 26–29 (`snap-grid="[16, 16]"`, `min-zoom="0.2"`, `max-zoom="8"`) and the function `zoomCanvas`.
  2. Implement `sanitize_config` in `viewport.rs`: when either `min_zoom` or `max_zoom` is not finite, or `min_zoom <= 0`, or `min_zoom > max_zoom`, replace both with 0.2 and 8.0 and record `ZoomRange`; when `snap` is `Some(g)` and `g` is not finite or `<= 0`, replace it with `None` and record `Snap`; when `connection_radius` is not finite or `< 0`, replace it with 0 and record `ConnectionRadius`.
  3. Implement `sanitize_viewport`: when `zoom` is not finite or `<= 0`, take 1.0 first, then clamp to the range; when either `offset` component is not finite, take 0; return `Some(ConfigIssue::Viewport)` if anything was replaced.
  4. Implement coordinate conversion: `screen = world × zoom + offset`, `world = (screen − offset) / zoom`.
  5. Implement `zoom_at`: `new_zoom = range.clamp(zoom × factor)`, `offset' = anchor − (anchor − offset) × (new_zoom / zoom)`. Return unchanged when `factor` is not finite or `<= 0`. This keeps the world coordinate under the anchor unchanged before and after zooming.
  6. Implement `visible_world_rect`: convert the element rectangle `(0, 0, view)` to world coordinates, then expand on all sides by `overscan / zoom`.
  7. Implement `snap_point`: each component takes `g × floor(v / g + 0.5)`, matching JavaScript's `Math.round` (Vue Flow `snapPosition`).
  8. Implement `wheel_zoom_factor`: the pixel increment is `2^(dy × 0.002)` and the line increment is `2^(dy × 0.05)`, with 1.0 when both are absent. The factors come from the two branches of `zoomCanvas` where `deltaMode` is 0 and 1. GPUI's wheel `dy` is positive when content moves down, the opposite sign from the browser's `deltaY`, so do not negate it here.
  9. Implement `pinch_zoom_factor`: return `1.0 + delta`; return `None` when the result is not finite or `<= 0`.
  10. Implement `fit_viewport` with the formulas from `getTransformForBounds` and `parsePadding` in `@vue-flow/core` 1.48.2, which master depends on (numeric parameters are treated as ratios): padding on each side is `pad_x = floor((w − w / (1 + padding)) × 0.5)` and `pad_y` likewise; `zoom = clamp(min((w − 2·pad_x) / bounds_width, (h − 2·pad_y) / bounds_height))`, where an axis takes positive infinity when `bounds_width` or `bounds_height` is 0; `offset = (w/2 − center_x·zoom, h/2 − center_y·zoom)`, with `(center_x, center_y)` the center of `bounds`. Treat `padding` as 0 when it is not finite or `< 0`.
  11. Implement `center_viewport`: clamp `zoom` first, then `offset = view/2 − center × zoom`.
- **Caveats and pitfalls**:
  - Do not use `f32::round`: it gives `-1` for `-0.5`, while `Math.round(-0.5)` gives `-0`.
  - When zooming continuously, compute each step from the current `Viewport` rather than accumulating factors and converting once; tests verify drift with 1000 round trips.
  - The functions do not depend on GPUI, read global state or log; logging is done uniformly by the caller (T5) after it receives a `ConfigIssue`.
- **Logging and i18n**: no logging, pure functions, issues are returned as `ConfigIssue` for T5 to log. No i18n.
- **Tests**: add the following to the `#[cfg(test)] mod tests` at the end of `viewport.rs`:
  - `screen_world_round_trip`: for zoom 0.2, 1 and 8 and positive and negative offsets, 100 points round-trip with an error of at most `1e-3 × max(1, |coordinate|)`.
  - `zoom_at_keeps_anchor_world_point`: zooming in and out alternately 1000 times at the same anchor drifts the world coordinate under the anchor by at most `1e-2`.
  - `zoom_is_clamped_to_range`: after factors 1000 and 0.0001 the zoom is 8 and 0.2 respectively, and the anchor's world coordinate is unchanged.
  - `invalid_config_falls_back`: with `min_zoom = 0`, `max_zoom = NaN`, `snap = Some(-1)` and `connection_radius = NaN`, the defaults are returned with three `ConfigIssue`s; `sanitize_viewport` handles `zoom = 0` and `offset.x = NaN`.
  - `snap_matches_master_rounding`: with grid 16, `7.9 → 0`, `8 → 16`, `-8 → 0`, `-8.1 → -16`.
  - `fit_matches_master_padding_formula`: `bounds (0, 0, 1000, 500)`, view `800 × 600`, `padding 0.1` gives `zoom 0.728` and `offset (36, 118)`; zero-width `bounds` gives the maximum zoom.
  - `wheel_and_pinch_factors_match_master`: pixel `dy = 100` gives `2^0.2`, line `dy = 1` gives `2^0.05`, pinch `0.1` gives 1.1, and pinch `-1` gives `None`.
  - `center_viewport_clamps_zoom`: the given center lands at the view center, and zoom 20 is clamped to 8.
- **Completion criteria**: `cargo test -p node-graph --lib --locked viewport::` reports 8 passed; `cargo build -p node-graph --locked` succeeds; the intermediate warning check in implementer rule 9 has no output.

### T3 Spatial index, port grid and edge geometry

- **Purpose**: Provide neighbor-expanded queries for virtualization, hit testing, marquee selection and port snapping, and prove the results match a brute-force scan; edge path geometry is defined once here and shared by drawing and hit testing.
- **Prerequisites**: T1's `Point`, `Rect`, `NodeId`, `EdgeId`, `PortRef`, `PortSide`, `EdgeStyle`.
- **Files**: modify `library/node-graph/src/edge_path.rs` and `library/node-graph/src/spatial.rs` (the empty files created by T1), each with a `#[cfg(test)] mod tests` at the end.
- **Interfaces** (all `pub(crate)`, callers T4):

```rust
pub(crate) fn port_anchor(node_position: Point, node_size: Size, side: PortSide, offset: f32) -> Point;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EdgeGeometry {
    pub(crate) style: EdgeStyle,
    pub(crate) from: Point,
    pub(crate) from_side: PortSide,
    pub(crate) to: Point,
    pub(crate) to_side: PortSide,
    pub(crate) points: Vec<Point>,
    pub(crate) samples: Vec<Point>,
    pub(crate) bounds: Rect,
}

impl EdgeGeometry {
    pub(crate) fn compute(style: EdgeStyle, from: Point, from_side: PortSide, to: Point, to_side: PortSide) -> EdgeGeometry;
    pub(crate) fn distance_to(&self, point: Point) -> f32;
}

pub(crate) struct SpatialIndex<K> { }
impl<K: Clone + Eq + Hash> SpatialIndex<K> {
    pub(crate) fn new() -> Self;
    pub(crate) fn insert(&mut self, key: K, rect: Rect, order: u32);
    pub(crate) fn update(&mut self, key: &K, rect: Rect, order: u32);
    pub(crate) fn remove(&mut self, key: &K);
    pub(crate) fn query(&self, area: Rect) -> Vec<K>;
    pub(crate) fn rect(&self, key: &K) -> Option<Rect>;
    pub(crate) fn len(&self) -> usize;
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PortHit {
    pub(crate) port: PortRef,
    pub(crate) position: Point,
    pub(crate) side: PortSide,
}

pub(crate) struct PortGrid { }
impl PortGrid {
    pub(crate) fn new() -> Self;
    pub(crate) fn set_node_ports(&mut self, node: &NodeId, ports: Vec<(PortRef, Point, PortSide, (u32, u32))>);
    pub(crate) fn remove_node(&mut self, node: &NodeId);
    pub(crate) fn nearest(&self, point: Point, radius: f32, exclude: Option<&PortRef>) -> Option<PortHit>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarqueeRule {
    Partial,
    Contain,
}

pub(crate) fn marquee_selects(node: Rect, marquee: Rect, rule: MarqueeRule) -> bool;
```

- **Steps**:
  1. Read the added `createHandleIndex` and `getClosestHandle` in `git show master:patches/vueFlowCore.patch`, and `defaultEdgeOptions` at the end of `git show master:apps/web/src/pages/workspace/panels/canvas/index.vue` (`type: "simplebezier"`, `interactionWidth: 40`).
  2. Implement `port_anchor` in `edge_path.rs`: `Left (x, y + offset)`, `Right (x + w, y + offset)`, `Top (x + offset, y)`, `Bottom (x + offset, y + h)`.
  3. Implement `EdgeStyle::Bezier` in `edge_path.rs`, the same as Vue Flow's `getSimpleBezierPath`: the source control point is `((sx + tx) / 2, sy)` when the source side is `Left`/`Right` and `(sx, (sy + ty) / 2)` when it is `Top`/`Bottom`; the target control point is computed by the same rule with source and target swapped, using the target side. `points` holds `[from, source control point, target control point, to]` in order. `samples` is the 25 points of the cubic Bezier at `t = 0, 1/24, …, 1`.
  4. Implement `EdgeStyle::Polyline` in `edge_path.rs`: when the source side is `Left`/`Right`, `points = [from, (mx, from.y), (mx, to.y), to]` with `mx = (from.x + to.x) / 2`; when it is `Top`/`Bottom`, `points = [from, (from.x, my), (to.x, my), to]`. `samples = points`.
  5. `bounds` is the bounding box of `samples`; `distance_to` is the minimum distance from the point to the segment between adjacent samples.
  6. Implement `SpatialIndex` in `spatial.rs`: a uniform grid with cell edge length constant `INDEX_CELL_SIZE = 256.0` and cell keys `(i32, i32)`; an item covering more than 64 cells is placed in an "oversized items" list instead, checked on every query. `query` returns items intersecting the query rectangle's closed interval (including zero-area rectangles flush against an edge), deduplicated and sorted ascending by `order`, with insertion order for equal `order`.
  7. Implement `PortGrid` in `spatial.rs`: cell edge length constant `PORT_CELL_SIZE = 32.0`; `nearest` walks all cells covering `[point − radius, point + radius]`, skips `exclude`, accepts candidates whose squared distance is `<= radius²`, picks the smallest squared distance, and on ties picks the lexicographically smaller `(node sequence, port sequence)`. Before querying, clamp `radius` to `PORT_QUERY_MAX_RADIUS = 1024.0` world units (about 65×65 cells), so a huge finite radius will not walk a massive number of cells. When `radius` is not finite or `< 0`, return `None`.
  8. Implement `marquee_selects` in `spatial.rs`: `Partial` requires `intersection_area > 0`, and `Contain` requires `marquee.contains_rect(node)`. Zero-size nodes are never selected under `Partial` and are selected under `Contain` when inside the marquee.
- **Caveats and pitfalls**:
  - The old patch sized cells by the snap radius and queried only the 3×3 neighborhood; here the cell width is fixed and cells are covered by radius, giving the same query results, but the port grid need not be rebuilt when `GraphConfig.connection_radius` changes. The old patch's `reach = radius + 250` node bounding-box filter has no effect on ports on edges and is discarded.
  - The old version preferred "the port opposite in type to the start" on distance ties; this package's ports have `direction` and legality is decided by the validation callback, so ties use only stable order.
  - The old `getNodesInside` counted every unmeasured node as inside the marquee; this deliberately changes so that zero-size nodes are not selected by partial intersection, because the old behavior selected unmeasured nodes outside the marquee.
  - Convert coordinates to cells with `floor` then to `i32`, clamping the value to the `i32` representable range before conversion to avoid overflow at extreme coordinates.
  - Deduplicate without a per-call `HashSet`: collect the query results, then sort and deduplicate.
- **Logging and i18n**: no logging, pure data structures; count logging is emitted by T4 at the call site. No i18n.
- **Tests**: use a roughly 20-line xorshift generator with a fixed seed inside the tests, adding no random number dependency.
  - `edge_path.rs`: `simple_bezier_controls_match_master` (source `(0, 0) Right`, target `(100, 50) Left` give control points `(50, 0)` and `(50, 50)`), `polyline_points_follow_source_side`, `port_anchor_per_side`, `distance_to_path_respects_samples`.
  - `spatial.rs`:
    - `spatial_query_matches_brute_force`: 2000 random rectangles, including 50 oversized items covering more than 64 cells, and 500 random queries whose results match a brute-force scan item by item (including order).
    - `spatial_update_and_remove_keep_results_consistent`: compare after 500 random moves and deletions.
    - `port_grid_matches_brute_force`: 2000 nodes with 0–4 ports each, coordinates quantized to multiples of 4 to create ties; radii 0, 8, 20 and 50; 5000 queries whose results (port and position) match a brute-force scan item by item.
    - `port_tie_prefers_lower_order`: when two ports overlap, the smaller sequence number is returned.
    - `excluded_port_is_skipped`.
    - `invalid_radius_returns_none`: radii `NaN` and `-1`.
    - `huge_radius_is_bounded`: radius `f32::MAX` returns within 1 second and hits a port.
    - `marquee_partial_and_contain_rules`: zero-area flakes against an edge are not selected, 1-unit overlap is selected, `Contain` requires full containment, and both rules for zero-size nodes.
    - `port_query_timing_report`: marked `#[ignore]`, with 5000 nodes of 4 ports each and 10000 queries, writing average and p95 latency (microseconds) to `std::io::stderr()` with `writeln!`, failing the test on write failure; for T9's manual timing.
- **Completion criteria**: `cargo test -p node-graph --lib --locked edge_path::` reports 4 passed; `cargo test -p node-graph --lib --locked spatial::` reports 8 passed and 1 ignored; `cargo build -p node-graph --locked` succeeds; the intermediate warning check in implementer rule 9 has no output.

### T4 `GraphData` controlled projection

- **Purpose**: Implement the resident graph projection held by the caller, where `replace` updates only the index and geometry of changed items, so pan, zoom and marquee can reuse it; invalid input is ignored without panicking.
- **Prerequisites**: T1's public types and the `GraphData` stub; T3's `SpatialIndex`, `PortGrid`, `EdgeGeometry`, `port_anchor`, `marquee_selects`.
- **Files**:
  | Path | Action | Purpose |
  |---|---|---|
  | `library/node-graph/src/data.rs` | Modify (replace the stub entirely) | `GraphData` implementation and `#[cfg(test)] mod tests` |
  | `library/node-graph/tests/integration/support.rs` | Modify (T1's empty file) | `EventLog` counting subscriber and graph fixtures |
  | `library/node-graph/tests/integration/data.rs` | Modify (T1's empty file) | integration tests |
- **Interfaces**: public signatures match the spec: `GraphData::new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> Self`, `GraphData::replace(&mut self, nodes: Vec<GraphNode>, edges: Vec<GraphEdge>)`. In-crate interfaces (callers T5, T6, T8):

```rust
pub(crate) fn node(&self, id: &NodeId) -> Option<&GraphNode>;
pub(crate) fn node_rect(&self, id: &NodeId) -> Option<Rect>;
pub(crate) fn node_sequence(&self, id: &NodeId) -> Option<u32>;
pub(crate) fn nodes_in(&self, area: Rect) -> Vec<NodeId>;
pub(crate) fn node_at(&self, point: Point, selection: &Selection) -> Option<NodeId>;
pub(crate) fn nodes_in_marquee(&self, marquee: Rect) -> Vec<NodeId>;
pub(crate) fn edge(&self, id: &EdgeId) -> Option<&GraphEdge>;
pub(crate) fn edge_geometry(&self, id: &EdgeId) -> Option<&EdgeGeometry>;
pub(crate) fn edges_in(&self, area: Rect) -> Vec<EdgeId>;
pub(crate) fn edges_of_node(&self, id: &NodeId) -> &[EdgeId];
pub(crate) fn edge_at(&self, point: Point, tolerance: f32) -> Option<EdgeId>;
pub(crate) fn port(&self, port: &PortRef) -> Option<PortHit>;
pub(crate) fn nearest_port(&self, point: Point, radius: f32, exclude: Option<&PortRef>) -> Option<PortHit>;
pub(crate) fn content_bounds(&self, nodes: Option<&[NodeId]>) -> Option<Rect>;
pub(crate) fn draw_order(&self, nodes: &mut [NodeId], selection: &Selection);
pub(crate) fn node_count(&self) -> usize;
pub(crate) fn edge_count(&self) -> usize;
```

  - Node rectangle: `(position, size)` when `size` is `Some`, a zero-size rectangle at `position` when it is `None`.
  - The draw order key is `(layer, selected, input sequence)` ascending; `node_at` returns the node containing the point with the largest key.
  - `edge_at` picks the nearest candidate among `edges_in(point ± tolerance)` with `distance_to <= tolerance`, with the smaller input sequence on distance ties.
  - `nodes_in_marquee` uses `MarqueeRule::Partial` and orders results by input sequence.
  - `content_bounds(None)` is the union of all node rectangles, `Some(ids)` unions only existing nodes, and it is `None` when there are no nodes.
  - Unmeasured nodes (`size` is `None`) register no ports, their edges have no geometry, and they are neither drawn nor hit-tested, matching the old patch indexing only sized nodes.
- **Steps**:
  1. Read `createGraphNodes` (duplicate IDs keep the first) and `createHandleIndex` (indexes only sized nodes) in `git show master:patches/vueFlowCore.patch`, and `git show master:apps/web/src/pages/workspace/panels/canvas/canvasHost.vue`: the canvas is not destroyed when hidden; this package's corresponding guarantee is that `GraphData` is an entity held by the caller, independent of whether the `NodeGraph` element is mounted.
  2. Define private records in `data.rs`: node record (`GraphNode`, input sequence, rectangle), edge record (`GraphEdge`, input sequence, `Option<EdgeGeometry>`), `HashMap<NodeId, usize>`, `HashMap<EdgeId, usize>`, the reverse lookup from nodes to edges, the node index `SpatialIndex<NodeId>`, the edge index `SpatialIndex<EdgeId>`, the `PortGrid`, the set of reasons already warned about, and whether the slow-update warning has been emitted.
  3. Write a filtering function that accepts nodes and edges in input order: duplicate node IDs keep the first (reason `duplicate_node`); duplicate port IDs within a node keep the first (`duplicate_port`); nodes with non-finite position, size or port offset, or with a negative size, are dropped entirely (`invalid_geometry`); duplicate edge IDs keep the first (`duplicate_edge`); edges whose endpoint node does not exist (`missing_node`) or whose port does not exist (`missing_port`) are dropped.
  4. Implement `new`: after filtering, build all records, indexes and geometry at once, logging the `trace` events `graph projection built` and `spatial index rebuilt`, and one `edge geometry computed` per computed geometry.
  5. Implement `replace`: after filtering the new input, compare item by item with the existing records. When both `GraphNode` and the input sequence are equal, reuse fully; when only the sequence changed, update only the index `order`; when position, size or ports changed, update the node index item and the port grid and mark its edges for recomputation. Remove nodes and edges that disappeared. When the edge itself is equal and neither endpoint node is marked, reuse the geometry, otherwise recompute. At the end log one `graph projection updated` with the changed and removed node and edge counts.
  6. Time `replace` with `std::time::Instant`; when it exceeds the constant `REPLACE_BUDGET = 16 ms`, log `warn` the first time for this instance and `debug` afterwards.
  7. Write unit tests in the `#[cfg(test)] mod tests` of `data.rs`; write the counting subscriber and fixtures in `support.rs`; write integration tests in `tests/integration/data.rs`.
- **Code sketch** (public helpers in `support.rs`):

```rust
pub struct RecordedEvent {
    pub level: tracing::Level,
    pub message: String,
    pub fields: Vec<(String, String)>,
}

pub fn capture<R>(run: impl FnOnce() -> R) -> (R, Vec<RecordedEvent>);
pub fn count(events: &[RecordedEvent], message: &str) -> usize;
pub fn grid_graph(columns: usize, rows: usize, spacing: f32, size: Option<Size>) -> (Vec<GraphNode>, Vec<GraphEdge>);
```

`grid_graph` generates `columns × rows` nodes with IDs `n-<row>-<column>` and positions `(column × spacing, row × spacing)`; each node has a `Left` port `in` and a `Right` port `out`, offset by half the size's height (0 when `size` is `None`); each node's `out` connects to the `in` of its right neighbor in the same row, with edge IDs `e-<row>-<column>`, for `(columns − 1) × rows` edges in total.

- **Caveats and pitfalls**:
  - "Once per reason per session" in this work order means once per `GraphData` instance (per open graph); when the same reason occurs multiple times within one `replace`, it is still logged only once.
  - `replace` never rebuilds the whole index; even if every node changed, it updates item by item, just with many items. T7 depends on the counts proving "pure viewport updates do not rebuild", so `spatial index rebuilt` may appear only in `new`.
  - When a node is deleted, edges referencing it are already dropped as `missing_node` during the same `replace`'s filtering; do not handle them again in the deletion phase.
  - Do not log node or edge IDs at `info` or above; `warn` carries only the reason and counts.
  - `GraphData` holds no GPUI types, reads no theme and emits no `GraphEvent`.
  - `support.rs`'s counting subscriber implements `tracing::Subscriber` itself (`enabled` returns `true`, `max_level_hint` returns `TRACE`, `event` reads `message` and other fields with `Visit`, `new_span` returns an increasing ID, and the other methods are empty), installed on the current thread with `tracing::subscriber::with_default`, adding no `tracing-subscriber`. GPUI tests run on the same thread, so they capture events from elements.
- **Logging and i18n**:

  | Level | Message | Fields | Timing |
  |---|---|---|---|
  | `debug` | `graph data created` | `nodes`, `edges`, `duration_us` | end of `new` |
  | `trace` | `graph projection built` | `nodes`, `edges` | inside `new` |
  | `trace` | `spatial index rebuilt` | `items` | inside `new` |
  | `trace` | `graph projection updated` | `changed_nodes`, `removed_nodes`, `changed_edges`, `removed_edges` | every `replace` |
  | `trace` | `edge geometry computed` | none | per computed geometry |
  | `warn` | `ignored invalid graph input` | `reason`, `ignored` | once per reason per instance |
  | `warn`, then `debug` | `graph projection update exceeded budget` | `duration_ms`, `nodes`, `edges` | `replace` over 16 ms |

  No i18n: no user-visible text.
- **Tests**:
  - `data.rs` unit tests: `duplicate_ids_keep_first`, `dangling_edges_are_ignored`, `moved_node_updates_node_port_and_edge_index` (after a move, `node_at`, `nearest_port` and `edge_at` hit at the new position and miss at the old one), `reordered_nodes_update_draw_order`, `unsized_node_has_no_ports_or_edge_geometry`.
  - `tests/integration/data.rs`:
    - `new_builds_projection_once`: `grid_graph(100, 1, 200.0, Some(…))` gives 100 nodes and 99 edges, with `graph projection built` and `spatial index rebuilt` once each and `edge geometry computed` 99 times.
    - `identical_replace_does_no_work`: `replace` with the same data computes geometry 0 times, `spatial index rebuilt` 0 times, and all `graph projection updated` change counts are 0.
    - `moving_one_node_recomputes_only_its_edges`: moving only a middle node with 2 edges computes geometry exactly 2 times.
    - `invalid_input_warns_once_per_reason`: two `replace`s both containing a duplicate node and a dangling edge produce 2 `ignored invalid graph input` records in total, with `reason` `duplicate_node` and `missing_node` respectively, without panicking.
- **Completion criteria**: `cargo test -p node-graph --lib --locked data::` reports 5 passed; `cargo test -p node-graph --test integration --locked data::` reports 4 passed; `cargo build -p node-graph --locked` succeeds; the intermediate warning check in implementer rule 9 has no output.

### T5 GPUI elements and drawing

- **Purpose**: Draw the projection on screen: call the render callback only for visible nodes, position and scale node content per the viewport transform, draw the grid, edges, ports and previews, and return measurements; interaction listeners are registered here and implemented by T6.
- **Prerequisites**: all T2 functions; T4's in-crate interfaces; T1's `interaction` interface stub; the task in the theme work order that provides canvas tokens and the task that provides `ThemeRegistry::resolve`.
- **Files**:
  | Path | Action | Purpose |
  |---|---|---|
  | `library/node-graph/src/element.rs` | Modify | the complete `IntoElement`, `GraphCanvas`, element state |
  | `library/node-graph/src/render.rs` | Modify (T1's empty file) | drawing functions and `#[cfg(test)] mod tests` |
  | `library/node-graph/tests/integration/support_host.rs` | Modify (T1's empty file) | test host |
  | `library/node-graph/tests/integration/render.rs` | Modify (T1's empty file) | integration tests |
- **Interfaces**:
  - Public: all `NodeGraph` builder methods take effect; when `node_renderer` is unset, nodes draw only their frames; when `detail_level` is unset, always `DetailLevel::Full`.
  - In-crate:

```rust
pub(crate) struct GraphCanvas { }
impl Element for GraphCanvas {
    type RequestLayoutState = ();
    type PrepaintState = CanvasFrame;
}

pub(crate) struct CanvasFrame { }

pub(crate) const OVERSCAN_PX: f32 = 200.0;
pub(crate) const PORT_DIAMETER_PX: f32 = 8.0;
pub(crate) const MIN_GRID_SPACING_PX: f32 = 12.0;

pub(crate) fn grid_spacing(grid_size: f32, zoom: f32) -> f32;
pub(crate) fn grid_dots(view: Size, viewport: Viewport, spacing_world: f32) -> Vec<Point>;
pub(crate) fn paint_background(bounds: Bounds<Pixels>, viewport: Viewport, grid: GridStyle, theme: &AppTheme, window: &mut Window);
pub(crate) fn paint_edge(geometry: &EdgeGeometry, viewport: Viewport, origin: PixelPoint, width: Pixels, color: Hsla, window: &mut Window) -> bool;
pub(crate) fn paint_node_frame(bounds: Bounds<Pixels>, zoom: f32, selected: bool, theme: &AppTheme, window: &mut Window);
pub(crate) fn paint_ports(ports: &[PixelPoint], theme: &AppTheme, window: &mut Window);
pub(crate) fn paint_connection_preview(from: &PortHit, preview: &ConnectionPreview, target: Option<&PortHit>, viewport: Viewport, origin: PixelPoint, theme: &AppTheme, window: &mut Window) -> bool;
pub(crate) fn paint_marquee(marquee: Rect, viewport: Viewport, origin: PixelPoint, theme: &AppTheme, window: &mut Window);
```

  - `paint_connection_preview` additionally receives the `PortHit`s of the source and target ports: the source endpoint has no position in `ConnectionPreview`, and the target side must also be resolved from the projection, both obtained by `element.rs` from `GraphData` before drawing. Only a valid target is passed as `Some`; otherwise the endpoint is `preview.end` and the target side is the side opposite the source side.

  - Element state `CanvasState` (stored via `window.with_element_state` by `GraphCanvas`'s global ID): `Rc<RefCell<Interaction>>`, reported measurements `HashMap<NodeId, Size>`, the set of reasons already warned about, the default theme cache `Option<Rc<AppTheme>>`, and whether the creation log has been written.
- **Steps**:
  1. In `element.rs`, change `into_element` to return `div().id(id).size_full().relative().overflow_hidden().on_drop::<ExternalPaths>(…).child(GraphCanvas { … })`. The drop callback subtracts the element origin from `window.mouse_position()` and converts to world coordinates; the origin is passed to the callback through an `Rc<Cell<PixelPoint>>` from `GraphCanvas`'s `prepaint`, and the callback emits `GraphEvent::Drop { position, payload: DropPayload::Files(paths) }`.
  2. `GraphCanvas::id` returns `Some(ElementId::Name("node-graph-canvas".into()))`; `request_layout` requests a `size_full` layout.
  3. `prepaint`: read `graph.read(cx)`; sanitize input with `sanitize_config` and `sanitize_viewport`, logging a `warn` once per reason for new issues; query visible nodes and edges with `visible_world_rect(viewport, element size, OVERSCAN_PX)`; sort with `draw_order`; call `window.insert_hitbox(bounds, HitboxBehavior::Normal)` first, then process nodes, so that node content hitboxes sit above the canvas.
  4. For each visible node: call the resolver `detail_level(zoom)` and the `node_renderer(&id, level, window, cx)`; inside `window.with_rem_size(Some(base rem × zoom), …)` call `layout_as_root`, with the available space as the definite value `(size − 2 × node_padding) × zoom` when there is a size and `MinContent` otherwise; then `prepaint_at(content origin)` under the same rem. Nodes in a drag preview use the position from `Preview.moved`, nodes in a resize preview use the size from `Preview.resized`, and port dots are computed from the same preview position and size.
  5. Measurement: content layout size divided by `zoom` plus `2 × node_padding` gives the frame's world size. When it differs from `GraphNode.size` by more than 0.5 in either dimension and differs from the last reported value, record it in state and emit `NodeMeasured` via `window.defer(cx, …)`.
  6. At the end of `prepaint`, build the `Rc<FrameInputs>` (sanitized config, viewport, selection, graph entity, element bounds and the two callbacks) and put it, together with the hitbox, the laid-out node elements and the visible edge list, into the returned `CanvasFrame`.
  7. `paint`: first call `interaction::register_listeners(state.interaction, hitbox, frame.inputs, window)` to register listeners (`Window::on_mouse_event` can only be called in the paint phase); then, inside `window.with_content_mask(Some(ContentMask { bounds }), …)`, draw in order: background and grid, visible edges, nodes (frame → content `paint` under the same rem → ports), a 10 px square handle at the bottom-right of selected resizable nodes, the connection preview and the marquee rectangle.
  8. Theme: `cx.try_global::<AppTheme>()`; when missing, generate one with `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)` and cache it in element state, logging `warn` the first time. Read the global every frame and do not cache a copy of the global theme across frames (required by the theme spec).
  9. Implement drawing in `render.rs`:
     - Background: fill with `surface.canvas`. Grid (`GridStyle::Dots`): the world spacing is `style.canvas.grid_size`, and `grid_spacing` multiplies the world spacing by 2 repeatedly while the screen spacing is below `MIN_GRID_SPACING_PX`; dots are circles of diameter `style.canvas.grid_dot` drawn with `paint_quad`, colored `canvas.grid`, located at integer multiples of the world spacing. `GridStyle::Hidden` draws only the background.
     - Edges: normally `style.canvas.edge_width` wide in `canvas.edge`; when the edge is selected, or either endpoint node is selected or being dragged, `style.canvas.edge_active_width` wide in `canvas.edge_active` (corresponding to the old `edgeNodeActive`). Use `PathBuilder::stroke(px(width))`, with `cubic_bezier_to` after `move_to` for Bezier and `line_to` for polyline; when `build()` fails, skip that edge and return `false`. Edges connected to a node being dragged temporarily compute geometry from the preview position and do not write back to `GraphData`.
     - Node frame: first `paint_drop_shadows(theme.shadow(Elevation::Node))`, then paint the `surface.node` fill; after filling call `window.paint_inset_shadows(bounds, corners, &shadows)` to draw Tactile's top inset highlight (`paint_drop_shadows` skips inset items); then draw a `border.default` border of `style.border.width` (when selected, the border switches to `canvas.edge_active` with a `state.selected` fill layered on top), with corner radius `style.radius.md × zoom`.
     - Ports: `canvas.port` dots of diameter `PORT_DIAMETER_PX`.
     - Connection preview: starts at the source port and ends at the preview's `end`; with a valid target it uses the target port's side, otherwise the side opposite the source side; color and width match active edges.
     - Marquee: `state.selected` fill with a 1 px `canvas.edge_active` border.
  10. Write the test host in `support_host.rs`: the `Host` view holds `Entity<GraphData>`, `Selection`, `Viewport`, `GraphConfig`, an event record `Rc<RefCell<Vec<GraphEvent>>>`, a render record `Rc<RefCell<Vec<NodeId>>>`, whether to apply events `apply_events`, the validator return value `accept_connections`, and the detail threshold; `render` returns `div().size_full().child(NodeGraph…)`. The render callback returns `div().size_full().debug_selector(…"node-{id}"…)` and records the ID. The event callback records events through a `WeakEntity<Host>`; when `apply_events` is true it applies `NodesMoved`, `NodeResized`, `NodeMeasured` (rewriting `GraphData`), `ViewportChanged` and `SelectionChanged` in a controlled way. Provide `open_host(cx: &mut TestAppContext, nodes, edges) -> (Entity<Host>, &mut VisualTestContext)`: `cx.set_global` the default theme first, then `add_window_view`, `simulate_resize` to `1000 × 800`, and `run_until_parked`.
- **Code sketch**:

```rust
impl IntoElement for NodeGraph {
    type Element = Stateful<Div>;
    fn into_element(self) -> Stateful<Div>;
}
```

- **Caveats and pitfalls**:
  - `PathBuilder::cubic_bezier_to(to, control_a, control_b)`'s first parameter is the endpoint, not a control point.
  - `Window::with_rem_size` can only be called in the prepaint or paint phase; read the base `window.rem_size()` in the outer scope first, since nested calls read the overridden value. The node content's layout, prepaint and paint phases must all be wrapped in the same rem, otherwise text sizes differ at paint time. Callers must write node content in rem units for it to scale (see Q7).
  - Release the read borrow of `graph` and the borrow of the state `RefCell` before calling user callbacks; user callbacks may update `GraphData` or call the controller, and holding a borrow panics. Do not call event callbacks directly in prepaint; use `window.defer` uniformly.
  - `insert_hitbox` can only be called in the prepaint phase and must precede the node `prepaint_at`; `on_mouse_event` and all `paint_*` can only be called in the paint phase.
  - Do not call the render callback for invisible nodes or create `AnyElement`s for them; T7 checks this with the render record.
  - `layer` and selection affect only draw order and do not change `GraphData`.
  - Measurement reporting follows "use the hinted size on the first frame, update on the frame after measurement": the first frame lays out per `GraphNode.size` (or the content's own size), the event is emitted after the frame, and the caller's data update takes effect on the next frame (one of the spec's open questions, see Q8).
- **Logging and i18n**:

  | Level | Message | Fields | Timing |
  |---|---|---|---|
  | `debug` | `node graph created` | `nodes`, `edges` | first creation of the element state |
  | `warn` | `invalid graph config` | `reason` (`zoom_range`, `snap`, `connection_radius`, `viewport`) | once per reason per element state |
  | `warn` | `theme global missing` | none | once per element state |
  | `warn` | `edge path skipped` | `count` | once per element state, the first time a `PathBuilder::build` failure occurs |
  | `trace` | `node graph frame` | `visible_nodes`, `visible_edges`, `zoom` | every frame |

  No i18n: the canvas draws no text, and node accessibility labels are provided by the caller in node elements.
- **Tests**:
  - `render.rs` unit tests: `grid_spacing_doubles_below_minimum` (16 becomes 64 at zoom 0.2), `grid_dots_align_to_world_multiples`.
  - `tests/integration/render.rs` (`#[gpui_kit::test]`, `cx: &mut TestAppContext`):
    - `node_elements_follow_viewport_transform`: `cx.debug_bounds("node-a")`'s origin equals `world position × zoom + offset + node_padding × zoom`, and its size equals `(size − 2 × padding) × zoom`.
    - `node_content_scales_with_zoom`: put a `w(rems(4.))` child in the render callback; its width at zoom 2 is twice that at zoom 1.
    - `detail_level_resolver_receives_zoom`: the resolver returns `Simplified` below zoom 0.5, and the level the render callback receives changes accordingly.
    - `unmeasured_node_reports_measured_size_once`: a node with `size` `None` produces one `NodeMeasured`, and after the host applies it, another render produces none.
    - `missing_theme_warns_once_and_renders`: with no global theme set, rendering two frames produces exactly 1 `theme global missing` and nodes are still rendered.
- **Completion criteria**: `cargo test -p node-graph --lib --locked render::` reports 2 passed; `cargo test -p node-graph --test integration --locked render::` reports 5 passed; the intermediate warning check in implementer rule 9 has no output, and `element.rs` and `render.rs` have no warnings at all; `cargo fmt --check` has no output.

### T6 Interaction and events

- **Purpose**: Convert pointer, wheel, pinch and drag-and-drop input into `GraphEvent`s, and in controlled mode represent dragging only with a local preview; report the final result only on release, so that nodes naturally return to their original position when the caller does not apply the event.
- **Prerequisites**: T5's element and `FrameInputs` population and listener registration; T4's hit-testing interfaces; T2's viewport functions.
- **Files**: modify `library/node-graph/src/interaction.rs` (replacing T1's stub bodies, keeping all stub signatures); modify `library/node-graph/tests/integration/interaction.rs` (T1's empty file) to write tests.
- **Interfaces**: keep T1's `Interaction`, `Preview`, `ConnectionPreview`, `FrameInputs` and `register_listeners` signatures unchanged. Add in-crate constants:

```rust
pub(crate) const DRAG_THRESHOLD_PX: f32 = 1.0;
pub(crate) const PORT_HIT_RADIUS_PX: f32 = 8.0;
pub(crate) const EDGE_HIT_TOLERANCE_PX: f32 = 20.0;
pub(crate) const RESIZE_HANDLE_PX: f32 = 10.0;
pub(crate) const MIN_NODE_SIZE: f32 = 10.0;
```

- **Behavior table** (`GraphConfig.tool` decides left-drag behavior; keys such as `Space` that switch the passed-in `Pan` are handled by `ui`; `Shift`/Cmd additive selection is handled by the control):

  | Input | Hit order and conditions | Result |
  |---|---|---|
  | Left button down | port (within `PORT_HIT_RADIUS_PX / zoom`) > bottom-right handle of a selected resizable node > topmost node > edge (within `EDGE_HIT_TOLERANCE_PX / zoom`) > blank | enter the corresponding "pressed" state, no event yet |
  | Left drag past `DRAG_THRESHOLD_PX` | pressed on a node | when the node is selected, drag all selected `draggable` nodes; otherwise drag only that node (`selectNodesOnDrag = false`); nodes with `draggable = false` do not move; the preview position is `snap_point(start + pointer delta / zoom)`, snapped per node |
  | Left button release | node drag in progress | emit one `NodesMoved` with the final positions of all dragged nodes; clear the preview |
  | Left drag and release | pressed on a port | the preview follows the pointer; `nearest_port(pointer world coordinate, connection_radius / viewport.zoom, Some(start))` hitting a port and the validator returning `true` (no validator is treated as `true`) marks a valid target. On release, if valid emit `Connected { from, to }`; if invalid with no node under the pointer emit `ConnectionDropped { from, position }`; if invalid with a node under the pointer emit no event |
  | Left drag and release | pressed on the resize handle | the preview size is the starting size plus delta / zoom, each dimension at least `MIN_NODE_SIZE`; emit one `NodeResized` on release |
  | Left drag | pressed on blank, `tool == Marquee` | marquee: the preview rectangle is the world rectangle from the start point to the current point, and emit `SelectionChanged` whenever the `nodes_in_marquee` result changes (the old version updated selection live during marquee) |
  | Left drag | `tool == Pan` | pan: the viewport is the starting viewport plus the total delta, and emit `ViewportChanged` on every move |
  | Left click (threshold not exceeded) | node / edge / blank | selection becomes only that node / only that edge / empty; with `Shift` or `Cmd`, add or remove instead; emit no event when the selection is unchanged |
  | Delete / Backspace | the selection contains edges | emit one `EdgeRemoveRequested` carrying all selected edges |
  | Left double-click (`click_count == 2`) | node / edge / blank | `NodeActivated` / `EdgeActivated` / `CanvasDoubleClicked` (blank double-click is wired by T10) |
  | Middle drag | anywhere | pan: the viewport is the starting viewport plus the total delta, and emit `ViewportChanged` on every move |
  | Right button down | node > edge > blank | `ContextMenu { target, position }`, with `target` as `Node`, `Edge` or `Canvas` |
  | Wheel, no `control` modifier | pointer inside the canvas hitbox | pan by `delta.pixel_delta(window.line_height())`, emitting `ViewportChanged` |
  | Wheel with `control` held | as above | zoom anchored at the pointer by `wheel_zoom_factor`, emitting `ViewportChanged` |
  | Pinch | as above | zoom anchored at the pinch center by `pinch_zoom_factor` |
  | File drop | canvas area | `Drop { position, payload: DropPayload::Files }` (wired in T5) |
  | `pressed_button` is `None` in a move event while interaction is still in progress | any | cancel: clear the preview and emit no event |

- **Steps**:
  1. Read master: the template attributes of `apps/web/src/pages/workspace/panels/canvas/index.vue` (`panOnDrag`, `selectionKeyCode`, `:selectionMode="SelectionMode.Partial"`, `:selectNodesOnDrag="false"`, `:zoom-on-double-click="false"`, `:panOnScroll`, `connection-mode` as `Strict`) and the functions `zoomCanvas`, `updateCanvasSelection`, `dragFilesOver`, `dropFiles`; `defaultCanvasShortcuts` in `apps/web/src/lib/canvasShortcuts.ts` (`zoom: "Ctrl"`, `pan: "Space"`, `selection: "None"`, `multiSelection: ""`); `flow.onConnectEnd` in `apps/web/src/pages/workspace/panels/canvas/components/nodeMenu.vue` (opens the menu only when no connection was made and the release happened on blank canvas). Vue Flow 1.48.2's defaults `nodeDragThreshold: 1` and `connectionRadius: 20` are already in the constants and `GraphConfig::default`.
  2. Define the private state enum in `interaction.rs`: idle, pressed (target, button, start screen coordinate, starting viewport), dragging nodes (the dragged nodes and their starting positions), resizing a node, connecting, marquee (start world coordinate, last emitted selection), panning (start, starting viewport).
  3. Implement `register_listeners`: use `window.on_mouse_event` to register listeners for `MouseDownEvent`, `MouseMoveEvent`, `MouseUpEvent`, `ScrollEvent` and `PinchEvent`, handling only `DispatchPhase::Bubble`. Press, wheel and pinch require `hitbox.is_hovered(window)`; move and release do not check hover while interaction is in progress, so the pointer can leave the canvas and still finish.
  4. Each listener only updates state inside `interaction.borrow_mut()` and collects events to emit into a `Vec<GraphEvent>`, then calls `inputs.on_event` for each after the borrow ends; after state changes call `window.refresh()` to redraw the preview.
  5. Convert pointer coordinates by subtracting `inputs.bounds.origin` first to get the in-element screen coordinates, then `screen_to_world`.
  6. Compute both pan and zoom relative to the viewport at gesture start: middle-button pan uses `pan_by(starting viewport, total delta)`; wheel and pinch use `inputs.viewport` as the base. This way a caller applying the viewport one frame late does not accumulate error.
  7. Write the following tests in `tests/integration/interaction.rs`, using T5's `open_host` and `VisualTestContext`'s `simulate_mouse_down`, `simulate_mouse_move`, `simulate_mouse_up`, `simulate_event` (double-click with `MouseDownEvent { click_count: 2, .. }`, wheel with `ScrollEvent { position, delta, modifiers, ..Default::default() }`, pinch with `PinchEvent`, drag-and-drop with `FileDropEvent::Entered` followed by `FileDropEvent::Submit`).
- **Caveats and pitfalls**:
  - When a file drop is submitted, GPUI synthesizes a left `MouseUpEvent`; releases in the idle state are always ignored.
  - Do not modify `GraphData` or emit `NodesMoved` during a drag; emit once on release. When the host does not apply the event, the next frame draws nodes at their original positions in `GraphData`, which is the "reset after rejection" behavior.
  - The connection validator is called only when the candidate port changes, and the result for the current candidate is cached; on release it is called once more for the final candidate to use the latest business rules (the old patch's `finish` likewise revalidated on release).
  - Handle no keyboard input other than Delete and Backspace: shortcuts such as copy and undo are handled by `ui`, and the old version likewise set `delete-key-code` to `null`. Delete and Backspace are observed through `App::observe_keystrokes`, emitting `EdgeRemoveRequested` once only when the selection contains edges and the last pointer position is inside the canvas hitbox; the control has no `FocusHandle`, so the pointer position scopes it, and all other keys stay unhandled.
  - When node content handles wheel events itself and calls `cx.stop_propagation()`, the canvas does not receive that wheel event; this is expected.
  - Do not implement edge auto-pan (a spec open question).
- **Logging and i18n**: log every emitted event at `trace` with message `graph event emitted`, fields `event` (the variant's snake_case name, such as `nodes_moved`) and `count` (the number of nodes or edges involved); log cancellation at `trace` with message `graph interaction cancelled`. Never log content other than IDs at any level. No i18n.
- **Tests** (`tests/integration/interaction.rs`, all `#[gpui_kit::test]`):
  - `drag_emits_single_nodes_moved_on_release`: no `NodesMoved` during an 8-step move, exactly 1 after release, with the position as start plus delta / zoom.
  - `rejected_move_restores_position`: with `apply_events = false`, `debug_bounds` follows the pointer during the drag and returns to the original position after release.
  - `multi_selection_drag_moves_selected_draggable_nodes`: select a, b and d (d is not draggable), drag a; the event contains a and b but not c or d.
  - `drag_snaps_each_node_to_grid`: with `snap = Some(16.0)`, the final positions are all multiples of 16.
  - `click_node_selects_it`, `click_blank_clears_selection`, `click_edge_selects_it`.
  - `marquee_selects_partially_overlapping_nodes`: a marquee covering only a corner of a node selects it; selection events change with the marquee during the drag.
  - `connection_accepted_by_validator_emits_connected`.
  - `connection_snap_radius_is_screen_constant_at_min_zoom`, `connection_snap_radius_is_screen_constant_at_max_zoom`: at zoom 0.2 and 8, releasing 10 px from the target port connects and 30 px does not, so the snap distance is measured in screen pixels.
  - `huge_connection_radius_is_bounded`: with `connection_radius = 1e30`, dragging a connection can complete and connect without walking a massive number of port grid cells.
  - `connection_rejected_or_released_on_blank_emits_dropped`: when the validator returns `false` and the release is on blank, `ConnectionDropped` is emitted; when the release is on a node, no event is emitted.
  - `right_click_reports_context_target`: the three targets node, edge and blank.
  - `double_click_activates_node_and_edge`.
  - `wheel_pans_and_ctrl_wheel_zooms_at_cursor`: the world coordinate under the pointer is unchanged after zooming.
  - `pinch_zooms_at_cursor`.
  - `middle_drag_pans`.
  - `pan_tool_drag_pans_canvas`: with `GraphConfig.tool = Pan`, left-dragging on blank pans per `ViewportChanged`.
  - `resize_emits_single_node_resized`: the size is at least 10.
  - `file_drop_reports_world_position`.
  - `delete_emits_edge_remove_requested`: with edges selected, Delete and Backspace each emit once, carrying all selected edges.
  - `lost_button_cancels_drag`: after a move event with `pressed_button` `None` and a release, there is no `NodesMoved` and the preview is cleared.
- **Completion criteria**: `cargo test -p node-graph --test integration --locked interaction::` reports 23 passed; the intermediate warning check in implementer rule 9 has no output, and any remaining warnings may come only from `fit_viewport`, `center_viewport` and `content_bounds`, which are called by T8; `cargo fmt --check` has no output.

### T7 Virtualization and counting tests

- **Purpose**: Use reproducible counts to prove that a large graph builds only visible elements, that pure viewport updates trigger no projection, index or unchanged-path recomputation, and that the index updates in step after a node moves.
- **Prerequisites**: T4 (`support.rs`'s `capture`, `count`, `grid_graph`), T5 (the host's `open_host` and render record, `OVERSCAN_PX`), T6 (click selection, for `moved_node_is_hit_at_new_position`).
- **Files**: modify `library/node-graph/tests/integration/virtualization.rs` (T1's empty file). Do not modify any `src/` files; when a test fails, hand the problem back to the T4 or T5 owner to fix.
- **Interfaces**: no additions; use only the public API plus `support.rs` and `support_host.rs`.
- **Steps**:
  1. Use `grid_graph(100, 50, 200.0, Some(Size::new(160.0, 80.0)))` to generate 5000 nodes (each with one port on each side) and 4950 edges.
  2. Render one frame at a `1000 × 800` window, `zoom 1` and `offset (0, 0)`. Compute the expectation by hand with the public geometry in the test: the visible world rectangle is the element rectangle converted to world coordinates and expanded by `200 / zoom` on all sides (the same value as `OVERSCAN_PX`, written as a test constant), and a node is expected to render when its rectangle intersects it on a closed interval; obtain the set with a brute-force scan and compare it with the host's render record.
  3. Inside `capture`, change the viewport in order to pan by 500 px, zoom 0.5 and zoom 4, each time `cx.notify` then `run_until_parked`, and then count events.
  4. Inside `capture`, move one node and `replace`, count geometry computations, and then click its new position.
- **Caveats and pitfalls**:
  - Count only `trace` events and add no public API or feature flags for tests.
  - Clear the render record before each frame; assertions compare sets, not order.
  - Debug builds with 5000 nodes are slow; do not loop render hundreds of frames in a test.
- **Logging and i18n**: no new logging; tests read T4's and T5's events. No i18n.
- **Tests**:
  - `five_thousand_nodes_render_only_visible_and_overscan`: under every viewport the render record equals the brute-force expected set and has fewer than 200 items.
  - `viewport_only_updates_do_no_graph_work`: across the three viewport changes, `graph projection built`, `graph projection updated`, `spatial index rebuilt` and `edge geometry computed` are all 0.
  - `moved_node_is_hit_at_new_position`: after moving a node with 2 edges, geometry is computed exactly 2 times; clicking the new position gives a `SelectionChanged` containing only that node, and clicking the old position clears the selection.
- **Completion criteria**: `cargo test -p node-graph --test integration --locked virtualization::` reports 3 passed.

### T8 `GraphController` and minimap

- **Purpose**: Give callers content fitting, centering and coordinate conversion, plus the minimap the old version already had; both rely on the existing projection and index.
- **Prerequisites**: T6 has merged; the module spec's contracts already contain `GraphController`, `MiniMap` and minimap events. The interfaces below copy the spec; when the spec changes, update this task in the same change.
- **Files**:
  | Path | Action | Purpose |
  |---|---|---|
  | `library/node-graph/src/controller.rs` | Modify | `GraphController` |
  | `library/node-graph/src/minimap.rs` | Modify | `MiniMap` |
  | `library/node-graph/src/element.rs` | Modify two places | add a `controller: Option<GraphController>` field to the `NodeGraph` struct and a `controller` builder method at the end of the `impl` block; at the end of `GraphCanvas::prepaint`, after building `FrameInputs`, write this frame's element bounds, sanitized viewport and config, event callback and graph entity into the controller state |
  | `library/node-graph/tests/integration/controller.rs` | Modify (T1's empty file) | integration tests |
- **Interfaces** (suggested shapes; copy the spec once it is final):

```rust
#[derive(Clone, Default)]
pub struct GraphController { }

impl GraphController {
    pub fn new() -> Self;
    pub fn fit(&self, nodes: Option<&[NodeId]>, padding: f32, window: &mut Window);
    pub fn center_on(&self, point: Point, zoom: Option<f32>, window: &mut Window);
    pub fn screen_to_world(&self, point: Point) -> Point;
    pub fn world_to_screen(&self, point: Point) -> Point;
}

impl NodeGraph {
    pub fn controller(self, controller: &GraphController) -> Self;
}

pub struct MiniMap { }

impl MiniMap {
    pub fn new(id: impl Into<ElementId>, graph: Entity<GraphData>, controller: &GraphController) -> Self;
}
```

  - `GraphController` is internally `Rc<RefCell<…>>`, holding the most recent frame's element bounds (window coordinates), viewport, config, event callback and graph entity. Derive `Default` (clippy's `new_without_default`), and have `new` return `Self::default()`.
  - `screen_to_world` and `world_to_screen`'s "screen" means window coordinates: subtract or add the element origin first, then use T2's conversion. When the controller is not yet attached to any drawn `NodeGraph`, convert with origin `(0, 0)` and the default viewport.
  - `fit` computes the new viewport with `content_bounds(nodes)` and T2's `fit_viewport`, with `padding` using the old ratio semantics; `center_on` uses `center_viewport`, keeping the current zoom when `zoom` is `None`. Both emit `ViewportChanged` through the event callback in `window.on_next_frame` and do not change the viewport directly (the viewport is controlled). Emit no event when there is no content or no attachment.
  - `MiniMap` implements `IntoElement` and its size is decided by the parent container. It maps the union of `content_bounds(None)` and the current visible world rectangle proportionally into its own bounds, drawing nodes as rectangles filled with `surface.node` and stroked with `border.default`, and the current viewport as a rectangle stroked with `canvas.edge_active`. A left click moves the view center to the corresponding world point keeping the zoom (the old `setCenter(x, y, { zoom: viewport.zoom })`) and emits `MiniMapNodeClicked`; double-click emits `MiniMapNodeActivated`; pointer enter or leave on a node emits `MiniMapNodeHovered(Some/None)`; left drag pans and the wheel zooms (the old `pannable`, `zoomable`).
- **Steps**:
  1. Read the `<mini-map>` attributes and `@click`, `fitView` and `zoomTo` in `git show master:apps/web/src/pages/workspace/panels/canvas/components/canvasControls.vue`; `git show master:patches/vueFlowMinimap.patch` (node click, double-click and hover callbacks); the `selectionBounds` and `--selectionTop` computation in `git show master:apps/web/src/pages/workspace/panels/canvas/components/selectionToolbar.vue`, confirming that `ui` needs only `world_to_screen` to position the floating toolbar.
  2. Implement the controller state and the four methods in `controller.rs`.
  3. Insert the controller attachment in the two places in `element.rs` without changing other code.
  4. Implement the minimap element in `minimap.rs`: it is a separate custom element outside `GraphCanvas`, reads node rectangles from `graph.read(cx)`, and gets the viewport and emits events through the controller.
  5. Write the integration tests.
- **Caveats and pitfalls**:
  - The old `fitView` and minimap clicks had 250 ms animations; the viewport is controlled, animation is decided by `ui`, and this package only emits the target viewport.
  - Controller methods may be called inside event callbacks, when the controller state must not be borrowed; all methods make only short borrows.
  - Minimap node events are emitted through the event callback like other `GraphEvent`s; 5k nodes draw only rectangles and do not call the node render callback.
- **Logging and i18n**: when `fit` and `center_on` emit events, log `trace` with message `graph event emitted` (`event = "viewport_changed"`); calling while not attached logs `debug` with message `graph controller not attached`. No i18n.
- **Tests** (`tests/integration/controller.rs`):
  - `screen_world_conversion_uses_element_origin`: place the `NodeGraph` in a container offset `(100, 50)` from the window's top-left; conversion results include that offset.
  - `fit_emits_viewport_matching_master_formula`: use the same data as T2's `fit_matches_master_padding_formula`.
  - `center_on_keeps_zoom_when_none`.
  - `minimap_click_centers_view`, `minimap_drag_pans`, `minimap_wheel_zooms`.
  - `minimap_node_events_report_click_double_click_and_hover`.
- **Completion criteria**: `cargo test -p node-graph --test integration --locked controller::` reports 7 passed; `cargo clippy -p node-graph --all-targets --locked -- --deny warnings` passes; the module spec's contracts match the code.

### T9 Large graph example and manual acceptance

- **Purpose**: Manually verify input and rendering in a real window, and record 2k and 5k node pan, zoom and port query durations under the same machine conditions, comparing against the phase 0 old-version baseline.
- **Prerequisites**: T6 has merged; the task in the theme work order that provides `ThemeRegistry::resolve` has merged. Does not depend on T8 or on `ui`.
- **Files**: create `library/node-graph/examples/large_graph.rs`. Cargo discovers examples automatically, so `Cargo.toml` is not modified.
- **Interfaces**: command line arguments `--nodes <n>` (default 2000), `--edges <m>` (default `4 × n`) and `--bench`. No new library interfaces.
- **Steps**:
  1. In `main`, `gpui_kit::application().run(|cx| { … })`: `gpui_kit::init(cx)`; set the global theme with `ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None)`; open the `Demo` view with `gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| cx.new(…))`, calling `cx.quit()` when it returns `Err`. Use defaults when argument parsing fails.
  2. `Demo` generates a deterministic grid graph: `ceil(sqrt(n))` nodes per row, spacing 240 × 160, size 160 × 80, two ports on each side; edges connect adjacent and skip-one nodes up to `m` edges, alternating Bezier and polyline styles. Node content is a numbered `div`, and the `Simplified` level draws only a solid color block; the detail resolver returns `Simplified` below zoom 0.4.
  3. `Demo` applies `NodesMoved`, `NodeResized`, `NodeMeasured`, `Connected` (appending an edge), `ViewportChanged` and `SelectionChanged` in a controlled way, then `GraphData::replace` and `cx.notify()`.
  4. `--bench` mode: pan for 240 frames first (each frame `offset += (6, 3)`), then zoom for 240 frames anchored at the view center (factor 1.01, zooming in for the first 120 frames and out for the last 120), advancing each frame with `window.request_animation_frame()` and recording the interval between adjacent frames with `Instant`; at the end write the p50, p95 and maximum (milliseconds) of both segments plus the node and edge counts to `std::io::stdout().lock()` with `writeln!`, ending if the write fails; then `cx.quit()`.
- **Caveats and pitfalls**:
  - Committed code does not use `println!`, `eprintln!` or `dbg!`; example output goes through `std::io::Write`.
  - Time with release builds, which is allowed performance measurement; verify functionality with debug builds.
  - Frame intervals are limited by vertical sync; a reading equal to the refresh period is recorded as "at most one refresh period", and the refresh rate is recorded too.
  - The example uses only the public API and does not access crate-internal functions.
- **Logging and i18n**: the example emits no logs, and library logs are not output when there is no subscriber. The numbered text in the example is demo content and needs no i18n.
- **Tests**: `cargo build -p node-graph --examples --locked` succeeds (`cargo test` also compiles examples). The manual steps follow, and results are recorded in [§7.3](#73-manual-acceptance-records):
  1. Run `cargo run -p node-graph --example large_graph --locked -- --nodes 2000` on macOS, Windows and Linux (X11; with Wayland environments, test once more there) and check each item: dragging single and multiple nodes, marquee selection, single and double click, right click, middle-button pan, wheel pan, `Ctrl` + wheel zoom, trackpad pinch, edge drag snapping, resizing nodes, dragging files into the window, and dot grid and edge sharpness after moving the window between 1× and 2× scaled displays.
  2. On the same machine run `cargo run -p node-graph --example large_graph --release --locked -- --nodes 2000 --bench` and `--nodes 5000 --edges 20000 --bench`, recording each 3 times.
  3. Run `cargo test -p node-graph --lib --release --locked spatial::tests::port_query_timing_report -- --ignored --nocapture` and record the port query durations.
  4. On the same machine, measure the old version's 2k/5k canvas drag and zoom frame durations per [migration plan §1.2](../MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets) and the phase 0 method, and compare them with the values above. When no old-version baseline exists, state that it is missing in the record.
- **Completion criteria**: `cargo build -p node-graph --examples --locked` succeeds; the §7.3 table is filled for all three platforms, or the unverified platforms and reasons are noted.

### T10 Host interaction and edge presentation extensions

- **Purpose**: Complete the canvas control's generic host interaction and controlled edge presentation capabilities — blank canvas double-click, node hover change events, a per-frame `EdgePresentation` with zero `GraphData::replace` (visibility, active color override, external highlight set, focus dimming, and a dashed flow animation that obeys zero idle repaint and pauses during pan and zoom), plus `GraphController::fit_with_max_zoom` with a maximum zoom cap — while keeping `library/node-graph` 100% generic with no host product concepts or settings keys.
- **Prerequisites**: T7 and T8 have merged; `library/node-graph/src/{contracts,viewport,data,controller,render,interaction,element}.rs` and `library/node-graph/tests/integration/{support_host,interaction,render,virtualization,controller}.rs` exist and all tests pass; the [node-graph module spec](../../architecture/modules/node-graph.md#provided) already contains all of this task's public signatures.
- **Files**:
  | Path | Action | Purpose |
  |---|---|---|
  | `library/node-graph/src/contracts.rs` | Modify (after `Selection` and inside `GraphEvent`) | add the `EdgePresentation` struct (private fields, `Default`, `new`, `with_*` builders and readers), and add `NodeHovered(Option<NodeId>)` and `CanvasDoubleClicked { position: Point }` to `GraphEvent` (automatically re-exported by `pub use contracts::*;` in `src/node_graph.rs`) |
  | `library/node-graph/src/viewport.rs` | Modify (inside `impl ZoomRange` and the `tests` at the end) | add `ZoomRange::with_max_zoom(self, max_zoom: f32) -> ZoomRange` and 2 unit tests |
  | `library/node-graph/src/data.rs` | Modify (at `edge_at`) | extract `edge_at_if` so hidden inactive edges can be filtered from hit testing, and make `edge_at` delegate to it |
  | `library/node-graph/src/controller.rs` | Modify (at `fit` in `impl GraphController`) | add `fit_with_max_zoom(&self, nodes: Option<&[NodeId]>, padding: f32, max_zoom: f32, window: &mut Window)`, and make `fit` call it |
  | `library/node-graph/src/render.rs` | Modify (after `paint_edge` and the `tests` at the end) | add edge dimming and dashed flow constants, `dash_segments`, `paint_edge_dashed` and 2 unit tests |
  | `library/node-graph/src/interaction.rs` | Modify (`Interaction`, `FrameInputs`, `register_listeners`, `handle_mouse_down`, `handle_mouse_move`, `handle_scroll`, `handle_pinch`, `begin_gesture`, `hit_target`, `event_name`, `event_count`) | blank double-click emits `CanvasDoubleClicked`, node hover changes emit `NodeHovered` and are cleared when leaving the area or window or starting a gesture, hidden inactive edges are skipped in hit testing, and add `is_gesture_active` and `clear_hovered_if_missing` |
  | `library/node-graph/src/element.rs` | Modify (`NodeGraph`, `GraphCanvas`, `CanvasFrame`, `CanvasState`, `prepaint_canvas`, `paint` and the `tests` at the end) | add `NodeGraph::edge_presentation`, edge visibility / dimming / active color / layered drawing, viewport movement settle detection and zero-idle-repaint dashed animation scheduling, cleanup of deleted hovered nodes, and 2 unit tests |
  | `library/node-graph/tests/integration/support_host.rs` | Modify (the `Host` struct, `Host::new`, `Host::render`) | add a `pub edge_presentation: EdgePresentation` field to `Host` and pass it to `NodeGraph::edge_presentation` |
  | `library/node-graph/tests/integration/interaction.rs` | Modify (end of file) | add 4 integration tests for blank double-click, node hover, hidden edge hit filtering and deleting a hovered node |
  | `library/node-graph/tests/integration/render.rs` | Modify (end of file) | add 3 integration tests for edge visibility and highlight, dashed animation frame request conditions, and pause and resume during pan, zoom and drag |
  | `library/node-graph/tests/integration/virtualization.rs` | Modify (end of file) | add 1 integration test for updating `EdgePresentation` with zero graph projection / index / path recomputation |
  | `library/node-graph/tests/integration/controller.rs` | Modify (end of file) | add 2 integration tests for `fit_with_max_zoom` upper and lower clamping and invalid `max_zoom` fallback |
- **Interfaces**:
  - Public interfaces (verbatim from the [node-graph module spec](../../architecture/modules/node-graph.md#provided)):

```rust
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EdgePresentation {
    visible: bool,
    active_color: Option<Hsla>,
    highlighted_edges: Arc<HashSet<EdgeId>>,
    animated: bool,
    reduced_motion: bool,
}

impl Default for EdgePresentation {
    fn default() -> Self {
        Self {
            visible: true,
            active_color: None,
            highlighted_edges: Arc::new(HashSet::new()),
            animated: false,
            reduced_motion: false,
        }
    }
}

impl EdgePresentation {
    pub fn new() -> Self;
    pub fn with_visible(self, visible: bool) -> Self;
    pub fn with_active_color(self, color: Option<Hsla>) -> Self;
    pub fn with_highlighted_edges(self, edges: Arc<HashSet<EdgeId>>) -> Self;
    pub fn with_animated(self, animated: bool) -> Self;
    pub fn with_reduced_motion(self, reduced_motion: bool) -> Self;
    pub fn visible(&self) -> bool;
    pub fn active_color(&self) -> Option<Hsla>;
    pub fn highlighted_edges(&self) -> &Arc<HashSet<EdgeId>>;
    pub fn animated(&self) -> bool;
    pub fn reduced_motion(&self) -> bool;
}

impl NodeGraph {
    pub fn edge_presentation(self, presentation: EdgePresentation) -> Self;
}

impl GraphController {
    pub fn fit_with_max_zoom(
        &self,
        nodes: Option<&[NodeId]>,
        padding: f32,
        max_zoom: f32,
        window: &mut Window,
    );
}
```

  - `GraphEvent` gains two variants:
    - `NodeHovered(Option<NodeId>)`: emitted when the hovered node ID changes; `None` is emitted when leaving the canvas hitbox, leaving the window, starting any drag / pan / marquee / connect / resize gesture, or when the hovered node is removed from `GraphData`.
    - `CanvasDoubleClicked { position: Point }`: emitted when the left button double-clicks (`click_count >= 2`) on blank canvas, with `position` as world coordinates.
  - Crate-internal interfaces:

```rust
impl ZoomRange {
    pub(crate) fn with_max_zoom(self, max_zoom: f32) -> ZoomRange;
}

impl GraphData {
    pub(crate) fn edge_at_if(
        &self,
        point: Point,
        tolerance: f32,
        predicate: impl Fn(&GraphEdge) -> bool,
    ) -> Option<EdgeId>;
}

impl Interaction {
    pub(crate) fn is_gesture_active(&self) -> bool;
    pub(crate) fn clear_hovered_if_missing(&mut self, exists: impl Fn(&NodeId) -> bool) -> bool;
}

pub(crate) const DIMMED_EDGE_OPACITY: f32 = 0.35;
pub(crate) const EDGE_FLOW_DASH_PX: f32 = 8.0;
pub(crate) const EDGE_FLOW_GAP_PX: f32 = 6.0;
pub(crate) const EDGE_FLOW_PERIOD_PX: f32 = EDGE_FLOW_DASH_PX + EDGE_FLOW_GAP_PX;
pub(crate) const EDGE_FLOW_SPEED_PX_PER_SEC: f32 = 28.0;
pub(crate) const VIEWPORT_SETTLE_DURATION: Duration = Duration::from_millis(120);

pub(crate) fn dash_segments(
    samples: &[Point],
    viewport: Viewport,
    dash_px: f32,
    gap_px: f32,
    phase_px: f32,
) -> Vec<Vec<Point>>;

pub(crate) fn paint_edge_dashed(
    geometry: &EdgeGeometry,
    viewport: Viewport,
    origin: PixelPoint,
    width: Pixels,
    color: Hsla,
    phase_px: f32,
    window: &mut Window,
) -> bool;

pub(crate) fn should_animate_edges(
    presentation: &EdgePresentation,
    is_viewport_moving: bool,
    has_visible_active_edges: bool,
) -> bool;

pub(crate) fn resolve_edge_colors(
    presentation: &EdgePresentation,
    focus_active: bool,
    theme: &AppTheme,
) -> (Hsla, Hsla);
```

- **Steps**:
  1. In `library/node-graph/src/contracts.rs`, import `gpui_kit::Hsla`, add `EdgePresentation` after `Selection` (private fields, `Default`, `new` delegating to `Self::default()`, five `with_*` builders and five readers), and add `NodeHovered(Option<NodeId>)` and `CanvasDoubleClicked { position: Point }` to `GraphEvent`.
  2. In `library/node-graph/src/viewport.rs`, implement `with_max_zoom` inside `impl ZoomRange`: return `self` when `!max_zoom.is_finite() || max_zoom <= 0.0`, otherwise return `ZoomRange { min: self.min, max: max_zoom.min(self.max).max(self.min) }`, ensuring `min <= max` and never triggering a panic in `clamp`.
  3. In `library/node-graph/src/controller.rs`, implement `GraphController::fit_with_max_zoom`: read `self.inputs()`, and when not attached log `debug!("graph controller not attached")` and return; inside `window.on_next_frame`, call `fit_viewport` through `ZoomRange::from_config(&inputs.config).with_max_zoom(max_zoom)` and emit `GraphEvent::ViewportChanged`. Change the existing `fit` to read `inputs.config.max_zoom` (also logging `debug` once and returning when not attached) and then delegate directly to `self.fit_with_max_zoom(nodes, padding, max_zoom, window)`.
  4. In `library/node-graph/src/data.rs`, split `edge_at` into `edge_at_if(point, tolerance, predicate)`, filtering by `predicate(&record.edge)` before computing distance, keeping the existing nearest-distance and input-sequence stable ordering; change `edge_at` to call `self.edge_at_if(point, tolerance, |_| true)`.
  5. In `library/node-graph/src/render.rs`, add the constants `DIMMED_EDGE_OPACITY`, `EDGE_FLOW_DASH_PX`, `EDGE_FLOW_GAP_PX`, `EDGE_FLOW_PERIOD_PX`, `EDGE_FLOW_SPEED_PX_PER_SEC` plus `dash_segments` and `paint_edge_dashed`: `dash_segments` maps `EdgeGeometry.samples` to a screen polyline with `world_to_screen`, carves dashed sub-polylines advancing from source to target by screen pixel arc length and `phase_px.rem_euclid(period)`, joining continuously when a shared sample vertex falls inside the same solid segment; `paint_edge_dashed` builds all sub-polylines at once with multiple `move_to`/`line_to` calls and a `PathBuilder::stroke(width)` and draws them, falling back to `paint_edge` when the dash list is empty, and returning `false` when `build()` fails.
  6. In `library/node-graph/src/interaction.rs`, update `Interaction`, `FrameInputs` and the interaction logic:
     - Add `hovered_node: Option<NodeId>` to `Interaction`, and implement `is_gesture_active(&self) -> bool` (`!matches!(self.state, GestureState::Idle | GestureState::Pressed(_))`) and `clear_hovered_if_missing(&mut self, exists: impl Fn(&NodeId) -> bool) -> bool` (clear to `None` and return `true` when the currently hovered node no longer exists).
     - Add `pub(crate) edge_presentation: EdgePresentation` to `FrameInputs`.
     - In `register_listeners`, pass `move_hitbox = hitbox.clone()` to the `MouseMoveEvent` listener, and add a `MouseExitEvent` listener (modeled on `minimap.rs` lines 351–365): on `phase.bubble()`, if `hovered_node.take().is_some()`, emit `GraphEvent::NodeHovered(None)` after releasing the borrow.
     - In `handle_mouse_down`'s `MouseButton::Left` branch where `event.click_count >= 2` (formerly `PressTarget::Canvas => None` at line 273), produce `Some(GraphEvent::CanvasDoubleClicked { position: world })` instead; when `MouseButton::Middle` enters `Panning` and `hovered_node.take().is_some()`, emit `GraphEvent::NodeHovered(None)` after releasing the borrow.
     - In `handle_mouse_move`, accept `inside: bool` (`move_hitbox.is_hovered(window)`); when `event.pressed_button.is_none()`, after the existing cancellation checks compute `next = if inside { inputs.graph.read(cx).node_at(world, &inputs.selection) } else { None }`, and only when `state.hovered_node != next` update the field, release the borrow and emit `GraphEvent::NodeHovered(next)`, avoiding duplicate events within the same node or pointless refreshes.
     - In `begin_gesture`, clear `hovered_node` before each entry into a non-idle gesture (`DraggingNodes`, `ResizingNode`, `Connecting`, `Marquee`, `Panning`), and if it was `Some`, emit `GraphEvent::NodeHovered(None)` after releasing the borrow.
     - In `register_listeners`, also pass the interaction state to `handle_scroll` and `handle_pinch`. When wheel pan, Ctrl + wheel zoom or pinch actually changes the viewport, clear the hovered node first and, after releasing the borrow, emit `NodeHovered(None)` only when the previous value was `Some`, then emit `ViewportChanged`.
     - In `hit_target`, keep calling `graph.edge_at` when `inputs.edge_presentation.visible()` is `true`; when it is `false`, call `graph.edge_at_if` and allow only edges that are selected, have a selected endpoint node, or are in `inputs.edge_presentation.highlighted_edges()`.
     - In `event_name` and `event_count`, add exhaustive match arms for `NodeHovered` (`"node_hovered"`, `usize::from(node.is_some())`) and `CanvasDoubleClicked` (`"canvas_double_clicked"`, `0`).
  7. In `library/node-graph/src/element.rs`, wire in `EdgePresentation`, focus dimming and animation scheduling:
     - Add an `edge_presentation: EdgePresentation` field to `NodeGraph` and `GraphCanvas` (`NodeGraph::new` sets `EdgePresentation::default()`), and add `pub fn edge_presentation(mut self, presentation: EdgePresentation) -> Self` to `impl NodeGraph`.
     - Add `last_viewport: Option<Viewport>`, `last_viewport_change: Option<Instant>`, `viewport_settle_task: Option<gpui_kit::Task<()>>`, `edge_flow_phase_px: f32` and `last_flow_tick: Option<Instant>` to `CanvasState`.
     - Implement the pure functions `should_animate_edges` (returning `presentation.animated() && !presentation.reduced_motion() && !is_viewport_moving && has_visible_active_edges`) and `resolve_edge_colors` (returning `(inactive_color, active_color)`, where `active_color = presentation.active_color().unwrap_or(theme.colors.canvas.edge_active)` and `inactive_color` multiplies `theme.colors.canvas.edge.a` by `render::DIMMED_EDGE_OPACITY` when `focus_active` is true).
     - In `prepaint_canvas`: while holding `data = self.graph.read(cx)`, first call `state.interaction.borrow_mut().clear_hovered_if_missing(|id| data.node(id).is_some())`, and if it returns `true`, emit `GraphEvent::NodeHovered(None)` via `window.defer` after releasing the borrow and log a `trace` event; when building the visible edge list, include `self.edge_presentation.highlighted_edges().contains(&edge.id)` in the `active` decision, and skip entirely when `!self.edge_presentation.visible() && !active`, avoiding cloning hidden edges' `EdgeGeometry`.
     - Compute `has_visible_active_edges = edges.iter().any(|edge| edge.active)`. In `prepaint_canvas`, detect `viewport_changed = state.last_viewport.is_some_and(|previous| previous != viewport)` and update `state.last_viewport = Some(viewport)`. When the viewport changes, record `last_viewport_change` with `cx.background_executor().now()` and compute the remaining time of `VIEWPORT_SETTLE_DURATION` from that moment. Schedule a resume frame only when animation is enabled, `reduced_motion` is off, visible active edges exist, no gesture is in progress and the remaining time is greater than zero. Replace the timer task when the viewport changes again, reuse the existing task for other repaints, and discard the task when the resume conditions are lost. After it expires, refresh once with `cx.update_window(window_handle, |_, window, _| window.refresh())`; when the window is closed, only log `trace`.
     - `is_viewport_moving` is true when the viewport changed this frame, settle time remains, or a gesture is in progress. Compute `animate_edges = should_animate_edges(&self.edge_presentation, is_viewport_moving, has_visible_active_edges)`. When `animate_edges` is true, advance `state.edge_flow_phase_px` with `elapsed.min(0.1)` computed from `state.last_flow_tick`, record `state.last_flow_tick = Some(Instant::now())`, and log `trace!(phase_px = state.edge_flow_phase_px, active_edges = visible_active_edges, "edge flow frame requested")`; when false, set `state.last_flow_tick = None` and request no animation frame.
     - Write `edge_presentation: self.edge_presentation.clone()` into `FrameInputs`; call `resolve_edge_colors(&self.edge_presentation, focus_active, &theme)` to obtain `(inactive_color, active_color)` and write it, together with `edge_visible`, `animate_edges` and `edge_flow_phase_px`, into `CanvasFrame`.
     - In `GraphCanvas::paint`, draw edges in two passes: the first pass draws all `!edge.active` edges only when `frame.edge_visible` is true (using `inactive_color` and `edge_width`); the second pass draws all `edge.active` edges (calling `render::paint_edge_dashed` when `frame.animate_edges` is true and `render::paint_edge` otherwise, using `active_color` and `active_width`), so active edges always sit above inactive ones. After drawing, call `window.request_animation_frame()` only when `frame.animate_edges` is true.
  8. Update `library/node-graph/tests/integration/support_host.rs` (add `pub edge_presentation: EdgePresentation` to `Host` and pass it to `NodeGraph::edge_presentation`), and add all the unit and integration tests below in `viewport.rs`, `render.rs`, `element.rs` and `tests/integration/{interaction,render,virtualization,controller}.rs`.
- **Caveats and pitfalls**:
  - `GraphController::fit_with_max_zoom` must take `window: &mut Window` (consistent with the existing `fit` and `center_on`) because `window.on_next_frame` needs `&mut Window`.
  - `ZoomRange::with_max_zoom` must clamp the upper bound back to `self.min` when `max_zoom < self.min`, otherwise a later `f32::clamp(self.min, self.max)` panics because `min > max`; fall back to `self.max` for `NaN`, `<= 0.0` or positive infinity.
  - Never call `GraphData::replace`, modify `SpatialIndex` or recompute `EdgeGeometry` when `EdgePresentation` changes; all presentation state is read per frame only in `prepaint_canvas`, `paint` and `hit_target`.
  - `window.request_animation_frame()` is called only when `animate_edges == true`; when `animated == false`, `reduced_motion == true`, `is_viewport_moving == true` or `has_visible_active_edges == false`, zero frames must be requested, and `last_flow_tick` must be set to `None` while paused to prevent a large phase jump after resuming.
  - The settle timer task must use `cx.background_executor().timer(remaining)`, not `std::thread::sleep` or `smol::Timer`, so that `VisualTestContext` can advance deterministically with `cx.background_executor().advance_clock(VIEWPORT_SETTLE_DURATION)`; handle the window refresh `Result` with `if cx.update_window(...).is_err()` and log `trace`, never swallowing errors with `let _ =`.
  - When verifying multi-frame flow animation in `VisualTestContext`, first confirm `run_until_parked()` returns normally, then advance a single frame with `window.simulate_next_frame(cx)` + `window.render_frame(cx)` as in `tests/integration/controller.rs`.
  - Release the borrows of `state.interaction` (a `RefCell`) and `inputs.graph` (an `Entity`) before calling `inputs.on_event`, preventing a host callback that receives `NodeHovered` or `CanvasDoubleClicked` from re-entering graph data updates or reading the controller and panicking on a borrow.
  - `library/node-graph` must stay 100% independent of any specific host product: code, tests and logs must contain no product names, business node types or settings key names.
  - All source files and code sketches must contain no comments; `match` expressions such as `event_name` and `event_count` stay exhaustive with no `_` arms.
- **Logging**:

  | Level | Message | Fields | Timing |
  |---|---|---|---|
  | `trace` | `graph event emitted` | `event` (adds `"node_hovered"`, `"canvas_double_clicked"`), `count` (`0` or `1` for hover, `0` for blank double-click) | when emitting the corresponding `GraphEvent` |
  | `trace` | `edge flow frame requested` | `phase_px`, `active_edges` | only when `animate_edges == true` and about to request the next animation frame |
  | `trace` | `edge flow settle refresh skipped` | none | the viewport settle timer expires while the window is closed |
  | `debug` | `graph controller not attached` | none | `fit` or `fit_with_max_zoom` is called while not attached (reusing the existing message) |

  Do not log high-frequency hover, double-click or per-frame animation events at `info` or above.
- **i18n**: no i18n. `node-graph` is a generic graphics control and produces no user-visible text.
- **Tests**:
  - Unit tests (6 new):
    - `library/node-graph/src/viewport.rs`:
      - `zoom_range_with_max_zoom_clamps_to_bounds`: verify a normal cap, `max_zoom > config.max_zoom`, `max_zoom < config.min_zoom`, and fallback for `NaN`, `0.0`, `-1.0` and `f32::INFINITY` without panicking.
      - `fit_viewport_respects_capped_max_zoom`: a small bounding box with `padding = 0.4` and `with_max_zoom(1.4)` gives exactly zoom `1.4` with centered content.
    - `library/node-graph/src/render.rs`:
      - `dash_segments_split_polyline_and_advance_with_phase`: verify solid and gap screen lengths, phase period wraparound and continuous joining across corners.
      - `dash_segments_handle_degenerate_and_invalid_inputs`: verify that an empty point list, a single point, a zero-length segment and a non-positive period return empty without panicking.
    - `library/node-graph/src/element.rs`:
      - `should_animate_edges_obeys_pause_and_idle_invariants`: enumerate all boolean combinations of `animated`, `reduced_motion`, `is_viewport_moving` and `has_visible_active_edges`, verifying only `animated && !reduced_motion && !is_viewport_moving && has_visible_active_edges` is `true`.
      - `edge_stroke_colors_apply_active_override_and_focus_dimming`: verify active color selection with `active_color` `None` and `Some`, and that inactive edge opacity is multiplied by `DIMMED_EDGE_OPACITY` when focus is active and keeps its color when not.
  - Integration tests (10 new, all `#[gpui_kit::test]`):
    - `library/node-graph/tests/integration/interaction.rs`:
      - `double_click_blank_emits_canvas_double_clicked_in_world_coords`: double-clicking blank under a non-default viewport offset and zoom emits `CanvasDoubleClicked` with world coordinates, while double-clicking a node or edge still emits `NodeActivated` or `EdgeActivated`.
      - `node_hover_emits_only_on_change_and_clears_on_leave_or_drag`: moving several times within the same node emits only 1 `NodeHovered(Some(a))`; moving to another node emits `Some(b)`; moving to blank or triggering `MouseExitEvent` emits `None`; starting a drag on the hovered node, wheel pan, Ctrl + wheel zoom or pinch zoom each clears it once and emits `None`; continuous viewport movement does not repeat `None`.
      - `hidden_inactive_edges_are_not_hit_while_highlighted_edges_remain_hittable`: under `EdgePresentation::new().with_visible(false)`, double-clicking a hidden edge's position emits `CanvasDoubleClicked` instead of `EdgeActivated`; after adding it to `highlighted_edges`, that edge can be selected by click and activated by double-click.
      - `removing_hovered_node_clears_hover_to_none`: after hovering a node, delete it via `GraphData::replace` and the next frame receives `NodeHovered(None)`.
    - `library/node-graph/tests/integration/render.rs`:
      - `edge_presentation_controls_visibility_and_keeps_highlighted_edges`: use `capture` to check the `visible_edges` field of `node graph frame`: `visible = true` draws all visible edges, `visible = false` without focus gives `0`, and setting `highlighted_edges` or selecting an endpoint node keeps only active edges without triggering `edge path skipped`.
      - `edge_flow_animation_requests_frames_only_when_active_and_idle`: use `capture` to count `edge flow frame requested`: `animated = false` gives `0`; `animated = true` with no active edges gives `0`; after setting `highlighted_edges` it is `>= 1`; after switching `reduced_motion = true` or clearing `highlighted_edges` it drops to `0` on the next frame. After switching any condition during viewport settle, advance time and assert the window was not woken by the resume timer; changing the viewport with no visible active edges schedules no resume frame either.
      - `edge_flow_animation_pauses_during_pan_zoom_and_drag_and_resumes_after_settle`: after enabling animation and highlighting an edge, `edge flow frame requested` is `0` during viewport pan / zoom and node dragging; after ending the drag or after `advance_clock(Duration::from_millis(120))` + `run_until_parked()`, rendering resumes at `>= 1`.
    - `library/node-graph/tests/integration/virtualization.rs`:
      - `edge_presentation_updates_do_no_graph_work`: on a 5000-node graph, switch `visible`, `active_color`, `highlighted_edges`, `animated` and `reduced_motion` several times, asserting that `graph projection built`, `graph projection updated`, `spatial index rebuilt` and `edge geometry computed` counts are all `0`.
    - `library/node-graph/tests/integration/controller.rs`:
      - `fit_with_max_zoom_clamps_small_selection_to_cap`: calling `fit_with_max_zoom(Some(&[id]), 0.4, 1.4, window)` on a single small node asserts `zoom` is `1.4` and the node is centered; verify `max_zoom > config.max_zoom` clamps to `config.max_zoom` and `max_zoom < config.min_zoom` clamps to `config.min_zoom`, with the existing `fit` behavior unchanged.
      - `fit_with_max_zoom_ignores_invalid_max_zoom`: passing `f32::NAN` and `-1.0` falls back to `config.max_zoom` without panicking.
- **Completion criteria**:
  - `cargo test -p node-graph --lib --locked` reports 35 passed and 1 ignored.
  - `cargo test -p node-graph --test integration --locked` reports 52 passed.
  - `cargo clippy -p node-graph --all-targets --locked -- --deny warnings` passes.
  - `cargo fmt --check` has no output.
  - `git diff --check` has no output.

## 7. Final acceptance

### 7.1 Commands

The module owner runs the following in wave 8, after all tasks have merged:

| Command | Expectation |
|---|---|
| `cargo build -p node-graph --locked` | succeeds with no warnings |
| `cargo test -p node-graph --locked` | 35 unit tests passed and 1 ignored; 52 integration tests passed; examples compile |
| `cargo clippy -p node-graph --all-targets --locked -- --deny warnings` | passes |
| `cargo fmt --check` | no output |
| `cargo metadata --locked --format-version 1 \| jq -r '.packages[] \| select(.name == "node-graph") \| .dependencies[] \| "\(.name) \(.kind // "normal") \(.path // "registry")"'` | exactly four lines: `gpui-kit normal registry`, `theme normal <repository>/library/theme`, `tracing normal registry`, `gpui-kit dev registry`; no path contains `/crates/`, and there is no `types` or `logging` |
| `cargo tree -p node-graph --locked -e normal,dev -i gpui-pre` | only one root, `gpui-pre v0.3.15` |
| `cargo tree -p node-graph --locked -e normal,dev -d \| grep -E '^(gpui\|gpui-pre\|gpui-base\|gpui-component\|gpui-fast) '` | no output |
| `cargo tree -p node-graph --locked -e normal,dev -i gpui-fast` | no matching output (`cargo tree` prints `warning: nothing to print`, exit code 0): `gpui-fast` does not exist in the dependency graph |
| `cargo tree -p node-graph --locked -e normal,dev -i gpui` | errors: the package spec matches no package (GPUI appears only under the `gpui-pre` package name) |

The counts are the targets at writing time; implementers confirm against the actual implementation and update this work order when the counts differ.

### 7.2 Spec acceptance item mapping

| Spec acceptance item | Proof |
|---|---|
| Coordinates: screen and world round trip | `viewport::tests::screen_world_round_trip`; `controller::screen_world_conversion_uses_element_origin` |
| Coordinates: zoom anchored at the cursor does not drift | `viewport::tests::zoom_at_keeps_anchor_world_point`; `interaction::wheel_pans_and_ctrl_wheel_zooms_at_cursor`; `interaction::pinch_zooms_at_cursor` |
| Coordinates: range clamping | `viewport::tests::zoom_is_clamped_to_range`, `invalid_config_falls_back`, `center_viewport_clamps_zoom` |
| Hit testing: the port index matches brute force (including stable ordering on ties) | `spatial::tests::port_grid_matches_brute_force`, `port_tie_prefers_lower_order`, `excluded_port_is_skipped`, `invalid_radius_returns_none` |
| Hit testing: edge hits | `edge_path::tests::distance_to_path_respects_samples`; `interaction::click_edge_selects_it`; `interaction::double_click_activates_node_and_edge` |
| Hit testing: marquee intersection and containment rules | `spatial::tests::marquee_partial_and_contain_rules`; `interaction::marquee_selects_partially_overlapping_nodes` |
| Interaction: dragging emits `NodesMoved` only once on release | `interaction::drag_emits_single_nodes_moved_on_release`, `lost_button_cancels_drag` |
| Interaction: dragging a multi-selection as a whole | `interaction::multi_selection_drag_moves_selected_draggable_nodes`, `drag_snaps_each_node_to_grid` |
| Interaction: dragging connections and validator pass and rejection | `interaction::connection_accepted_by_validator_emits_connected`, `connection_rejected_or_released_on_blank_emits_dropped` |
| Interaction: clicking blank clears the selection | `interaction::click_blank_clears_selection` |
| Interaction: right-click and double-click events | `interaction::right_click_reports_context_target`, `double_click_activates_node_and_edge`, `double_click_blank_emits_canvas_double_clicked_in_world_coords` |
| Interaction: node hover is reported only on change and cleared on leave or drag | `interaction::node_hover_emits_only_on_change_and_clears_on_leave_or_drag`, `removing_hovered_node_clears_hover_to_none` |
| Edge presentation: visibility, hidden hit filtering, active color override and focus dimming | `element::tests::edge_stroke_colors_apply_active_override_and_focus_dimming`; `render::edge_presentation_controls_visibility_and_keeps_highlighted_edges`; `interaction::hidden_inactive_edges_are_not_hit_while_highlighted_edges_remain_hittable` |
| Edge presentation: updates cause zero graph recomputation | `virtualization::edge_presentation_updates_do_no_graph_work` |
| Edge presentation: dashed flow animation, zero idle repaint, pause during pan, zoom and drag | `render::tests::dash_segments_split_polyline_and_advance_with_phase`, `dash_segments_handle_degenerate_and_invalid_inputs`; `element::tests::should_animate_edges_obeys_pause_and_idle_invariants`; `render::edge_flow_animation_requests_frames_only_when_active_and_idle`, `edge_flow_animation_pauses_during_pan_zoom_and_drag_and_resumes_after_settle` |
| Controlled: return to the original position when the caller does not apply the event | `interaction::rejected_move_restores_position` |
| Controlled: invalid data is ignored with a `warn` | `data::tests::duplicate_ids_keep_first`, `dangling_edges_are_ignored`; integration `data::invalid_input_warns_once_per_reason`; `viewport::tests::invalid_config_falls_back` |
| Virtualization: 5k nodes create elements only inside the viewport or overscan | `virtualization::five_thousand_nodes_render_only_visible_and_overscan` |
| Virtualization: pure viewport updates cause zero projection, zero index rebuild, zero unchanged-path recomputation | `virtualization::viewport_only_updates_do_no_graph_work`; `data::identical_replace_does_no_work` |
| Virtualization: the index updates correctly after moving one node | `data::tests::moved_node_updates_node_port_and_edge_index`; `data::moving_one_node_recomputes_only_its_edges`; `virtualization::moved_node_is_hit_at_new_position` |
| Performance: 2k and 5k pan, zoom and port queries, compared with the old baseline | T9 manual steps 2–4, results in §7.3 |
| Performance and dependencies: real-window input and rendering checks on three platforms | T9 manual step 1, results in §7.3 |
| Dependencies: exclude resolving two copies of GPUI | the `cargo metadata` and three `cargo tree` commands in §7.1 |
| Old-version comparison: snap radius and selection rules | `GraphConfig::default`'s `connection_radius 20` and `viewport::tests::snap_matches_master_rounding`; `spatial::tests::port_grid_matches_brute_force` (the old patch's candidate and tie rules); `spatial::tests::marquee_partial_and_contain_rules` (`SelectionMode.Partial`); fill §7.3 after comparing item by item with the phase 0 recorded baselines |
| Rendering: the `LevelOfDetail` callback and nodes positioned by transform | `render::node_elements_follow_viewport_transform`, `node_content_scales_with_zoom`, `detail_level_resolver_receives_zoom` |
| Measurement reporting | `render::unmeasured_node_reports_measured_size_once` |
| Minimap and controller (including `fit_with_max_zoom`) | `viewport::tests::zoom_range_with_max_zoom_clamps_to_bounds`, `fit_viewport_respects_capped_max_zoom`; the 9 `controller::*` tests |

### 7.3 Manual acceptance records

| Platform | Machine and display (model, refresh rate, scaling) | Build | Nodes / edges | Pan p50 / p95 / max (ms) | Zoom p50 / p95 / max (ms) | Port query average / p95 (µs) | Old version, same scenario (ms) | Input and rendering checks | Reason not verified |
|---|---|---|---|---|---|---|---|---|---|
| macOS | | release | 2000 / 8000 | | | | | | |
| macOS | | release | 5000 / 20000 | | | | | | |
| Windows | | release | 2000 / 8000 | | | | | | |
| Windows | | release | 5000 / 20000 | | | | | | |
| Linux | | release | 2000 / 8000 | | | | | | |
| Linux | | release | 5000 / 20000 | | | | | | |

### 7.4 Independent delivery completion criteria

| [Migration rules completion condition](../AGENTS.md#completion-conditions-delivered-in-isolation) | Proof |
|---|---|
| 1. Contracts match the code | compare T1's and T10's types with the spec item by item; `contracts.rs`, `controller.rs`, `element.rs` and `minimap.rs` match the spec |
| 2. fmt, clippy and tests pass | the first four commands in §7.1 |
| 3. Module acceptance items pass (this package reads and writes no user data, so there is no old-data round trip) | all entries in §7.2 |
| 4. Dependency edges follow the rules | the `cargo metadata` and `cargo tree` commands in §7.1 |
| 5. Cancellation and failure paths | `interaction::lost_button_cancels_drag`, `connection_rejected_or_released_on_blank_emits_dropped`, `data::invalid_input_warns_once_per_reason`, `render::missing_theme_warns_once_and_renders`, `viewport::tests::invalid_config_falls_back`; this package has no long tasks or progress |
| 6. Open questions are listed faithfully and skipped tests are explained | §8; the only skipped test, `port_query_timing_report`, is for manual timing, see T3 |
| 7. Scope check | this package is a GPUI control inside the desktop application and introduces no services, tenants or external services |

## 8. Open questions

- **Q7 Node content scaling with zoom**: GPUI elements have no arbitrary scale transform, so T5 makes rem-unit content scale by "scaling rem"; pixel-unit borders, images and text rasterization need verification in the phase 0 prototype, and other approaches are needed if they fall short.
- **Q8 Drawing cost and measurement timing (already listed in the spec)**: the curve precision of `paint_path` and performance with 20k edges, the quad count of the dot grid at low zoom (T5 already limits it by doubling the spacing), and the measurement timing of "use the hinted size on the first frame, update on the frame after measurement" are finalized based on T9's measurements.
- **Edge auto-pan**: the old Vue Flow automatically panned the viewport when dragging a node or connection near the edge; this is not implemented, and whether to add it is decided by the performance measurements.
