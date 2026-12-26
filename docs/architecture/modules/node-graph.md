# `node-graph`

> Priority: P1 (track A)　Owning agent: unassigned　Type: library (custom control)　Location: `library/node-graph/`

## Responsibilities

A GPUI infinite canvas **control**: viewport (pan, zoom), layout hosting for nodes and edges, marquee selection, hit testing, edge drawing and drag-to-connect, minimap, virtualization. It contains no node business logic and does not know the Openflow data format.

- **Viewport**: world-to-screen coordinate conversion, panning, zoom around the cursor, fit to content, range limits.
- **Node hosting**: nodes are GPUI elements provided by the caller; the control handles positioning, size measurement callbacks, dragging, resize handles and layering.
- **Edges**: port (handle) positions, Bezier and polyline paths, drag-to-create edges, edge hit testing, selection and highlighting; connection validity is decided by the caller's validation callback.
- **Selection**: click select, marquee select, additive select, dragging the whole multi-selection; selection state can be controlled by the caller.
- **Virtualization**: nodes and edges outside the viewport create no elements and are not drawn; frame time on large canvases (5k nodes) is the primary metric.
- **Minimap and background grid**.

Used by: `ui` (`app` does not depend on it).

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`. The old version uses Vue Flow.

| Path | Content | Keep | Drop |
|---|---|---|---|
| `patches/vueFlowCore.patch` | `createHandleIndex` indexes only handles with valid size and position; `getClosestHandle` queries nearby handles | Port direction, connection validity and stable order at equal distance. Hit queries scale with the number of nearby candidates | The Vue Flow implementation |
| `patches/vueFlowMinimap.patch` | Minimap: nodes rendered by slot or default rectangle, with `color`, `stroke-color`, `border-radius`, click and double-click, hover events | Minimap interaction (clicking and double-clicking nodes, hovering) | Vue rendering |
| `apps/web/src/pages/workspace/panels/canvas/canvasHost.vue` | Canvas host: opened canvases are kept until the workspace is exited (background node tasks are not unmounted); with many canvases, they can be reclaimed by task reference; renaming and moving a canvas includes undo history and conservatively merges case, and moves are rejected while node resources are still held by the runtime | The principle of decoupling view state (viewport) from node lifecycle (belongs to `ui` and `app`; this package only guarantees that "hidden is not destroyed" is feasible) | Vue lifecycle |
| `panOnDrag`, `persistentNodes`, `pastePosition` in `apps/web/src/pages/workspace/panels/canvas/index.vue`; `arrangeSelection` in `apps/web/src/pages/workspace/panels/canvas/arrangeSelection.ts` | Panning, marquee selection, drag and drop, layout, clipboard positioning | Zoom range `0.2–8`, 16×16 snapping when enabled, partial intersection selects, move/hand/select modes and their modifiers | Vue Flow state and DOM; layout and clipboard are handled jointly by `canvas`, `ui` and `app` |
| `apps/web/src/pages/workspace/panels/canvas/components/canvasControls.vue`, `apps/web/src/pages/workspace/panels/canvas/components/selectionToolbar.vue` | Viewport and selection tools | Viewport controls, floating toolbar positioning and behavior | Vue views |

## Boundaries (what this does not do)

- **Does not know node types, port semantics or the canvas file format**: node content is provided by the caller as GPUI elements; data lives in `canvas`, assembly in `ui`.
- **Does not modify data**: all changes (move, connect, delete) are reported as **events**, the caller converts them to `CanvasCommand`, and the control redraws after receiving new state; the control holds only transient interaction state internally (dragging, marquee rectangle, connection preview).
- **Does not do undo** (`canvas`) and does not do automatic layout (`canvas`).
- Does not depend on `crates/` or `types` (rule 6); does not depend on `logging` and uses `tracing`.

## Allowed dependencies

Internal: [theme](theme.md), which provides tokens for the canvas grid, edges, ports and node surfaces. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| UI | Use the GPUI Kit GPUI source shared with [ui](ui.md) | The control and `ui` exchange GPUI types from the same source |
| Geometry | Built-in lightweight `Point`, `Rect` (`f32`) | No extra library |
| Logging | `tracing` | Logs only creation and degradation; high-frequency events use `trace` |

## Design

### Implementation reference

This package is custom-built and does not depend on a third-party graph control. Reference open source implementations and license rules are in [migration plan §3.3](../../migration/MIGRATION_PLAN.md#33-reference-projects-for-in-house-controls); behavior follows the master reference and contract in this file.

### Coordinates and viewport

World coordinates are `f32`; the viewport holds an offset and a zoom value. The Openflow adapter sets the legacy zoom range `0.2–8` and a 16 logical-unit grid when snapping is enabled. The world position under the cursor anchor stays fixed across zooming. Node positions use world coordinates; sizes come from measurement.

### Controlled mode

The caller holds the confirmed persistent graph projection and submits node, port or edge updates as the canvas changes. The viewport, selection and edge presentation (`EdgePresentation`) are passed in separately each frame. Panning, zooming, marquee selection and edge presentation updates reuse that projection, the world coordinate index and unchanged edge geometry, and never trigger `GraphData::replace` or an index rebuild. Dragging previews with a local offset and emits one final position event on release; a rejection resets it. Double-clicking empty canvas (`CanvasDoubleClicked`) and node hover changes (`NodeHovered`) are likewise reported as events and the caller decides the response. The caller submits events as `CanvasCommand` through `app`, and [canvas](canvas.md) manages business data and undo.

### Virtualization and hit testing

- Nodes and edges go into a world coordinate spatial index; panning and zooming query only items intersecting the viewport and do not trigger graph projection, index or edge geometry rebuilds. After graph geometry changes, only the affected index items are updated.
- Port hit testing uses a separate port grid (corresponding to `createHandleIndex` in the legacy patch); while dragging an edge it queries only ports within the radius, with a stable order at equal distance. The connection snap radius is converted to world coordinates as `connection_radius / zoom`, so the on-screen snap distance does not change with zoom; grid queries clamp the world radius to 1024 units, so an abnormal configuration cannot traverse a huge number of cells.
- Edge hit testing queries the edge index for bounding boxes near the pointer and then applies a distance threshold to the sampled path.
- Caching: path geometry is recomputed only when endpoints change.

### Rendering

Node elements are built by the caller; the control draws the background grid, edges and selection box with one custom GPUI element (drawing paths directly in the `paint` phase), and positions node elements by the world-to-screen transform. Drag and resize previews apply to node frames, port dots and edge endpoints at the same time. When zoomed far out (below a threshold) the caller can switch to "simplified nodes" (a `LevelOfDetail` callback).

Edge geometry is world-space data on `GraphData`. It is computed when the graph changes; a drag or resize preview computes only the edges of the previewed nodes. `Bezier` and `Dashed` edges share one curve family (`edge_path.rs`):

- **Curve**: a cubic S curve leaves and enters its cards at right angles to their sides. The handle length is half the distance along that direction, between 24 and 240 units, so the shape changes continuously while a card moves.
- **Attachment**: an edge from a `Right` port to a `Left` port attaches to the sides that face each other. When the cards overlap horizontally by at least half the narrower card and one is above the other, the edge joins the centers of the facing top and bottom sides. When the target lies entirely left of the source, the edge leaves the source's left side and enters the target's right side at port height. In every other case it attaches at the ports. Port positions, port hit testing and drag-to-connect do not depend on the attachment, and `EdgeGeometry::from_side` and `to_side` hold the attached sides.
- **Bends**: the curve bends only when it passes through another card with `layer >= 0` or comes closer than 6 units to it (`LINE_CLEARANCE`). A card that covers an end of the edge is ignored. A bent edge has a level run beside each blocking card or group of cards, 12 units clear of the cards, and joins the runs with the same S curve. For each run the router considers at most five levels: the gap ends nearest to the wanted level and the wanted level itself when it is free. It chooses the levels of all runs together: fewest cards crossed or touched, then the least climb, where a steep climb costs more. A run is added only when a card still blocks the edge, so an edge has as few runs as possible. Levels are searched within 160 units of the direct curve first and then within 480 units (`ROUTE_REACH`), and the work per edge is bounded (`MAX_SPAN_VISITS`); without a usable gap the edge keeps the direct curve.
- **Lanes**: a run lies up to three steps of 6 units farther from the card, depending on the ID of the source card, so edges from different sources that use the same gap rarely cover each other. In a narrow gap the steps shrink, and runs always stay inside the gap.
- **Drag preview**: a preview routes the edges of the moved cards by the same rules around all other cards; cards that move with the selection or are being resized count at their preview position. Endpoint offsets and the edges of other cards update on release.
- **Endpoint spread**: edges that attach at the same point of a card side are ordered by the direction in which they leave and placed 4 units apart, at most 24 units in total and always on the card. Ends that run backward, from right to left or upward, form a group of their own 16 units beside the forward ends (`DIRECTION_GAP`). On a card without room for both groups the gap shrinks.

A graph change recomputes the edges of the changed nodes, the edges whose endpoint offset changes, and the edges whose examined area (`EdgeGeometry::obstacle_area`, the part of the canvas that decided the route) touches a changed card. The last group comes from the edge index, not from a scan of all edges. One pass sorts the cards by x once and shares that list between its edges.

The edge presentation is controlled frame by frame by the caller through `EdgePresentation`:

- **Resting stroke**: `render::resting_edge_stroke` gives every inactive edge a width and a strength from the canvas style tokens. An edge with `GraphEdge::quiet` uses `edge_quiet_width` and `edge_quiet_strength`; every other edge uses `edge_width` at full strength. `GraphEdge::dimming` (0 to 1) and the distance between the ends of the edge (900 to 2700 world units) each lower the strength gradually towards `edge_dimmed_strength`; the larger of the two applies. The distance counts in full for a quiet edge, and for any other edge in proportion to its `dimming` up to 0.25, so an edge that is neither quiet nor dimmed keeps full strength at every length. A strength mixes `canvas.edge` into `surface.canvas` and the result is drawn opaque, so overlapping edges do not add up. Stronger edges are drawn above weaker ones.
- **Active edge determination**: an edge is active when it is selected, hovered, running or in `highlighted_edges`, or when one of its endpoint nodes is selected, in a drag/resize preview, or lit. `EdgeActivity` holds this rule for every backend.
- **Lit node**: `EdgePresentation::focused_node`, or else the hovered node, is lit when it has edges and `visible` is `true`. Lighting and unlighting wait for `motion.fast`; moving from one node to another within that time switches directly, so a gap between two cards does not flicker. There is no transition, so reduced motion needs no separate rule. A gesture or a moving viewport unlights the node at once; when the viewport comes to rest over the same node, one timer relights it.
- **Active width**: an edge that is active on its own is `edge_active_width` wide. An edge that is active only through a node gets that width while the active nodes have at most 8 edges, and approaches its resting width as the number grows.
- **Visibility and focus de-emphasis**: when `visible` is `false`, drawing and hit testing of inactive edges are skipped, and active edges always stay visible and hittable. When the selection is non-empty, a node drag/resize preview is active, a node is lit, or `highlighted_edges` is non-empty and `visible` is `true`, the strength of inactive edges is halved to emphasize the visual focus, and active edges are drawn above inactive edges.
- **Far zoom**: weak inactive edges fade between zoom 0.45 and 0.2, edges below a strength of 0.08 and edges shorter than one pixel are skipped, and edges at full strength keep their color.
- **Direction**: an arrowhead at the target end points at the card. Its size on screen does not depend on the zoom, and it is hidden below zoom 0.45.
- **Active edge color**: when `active_color` is `Some(color)` it overrides the stroke color of active edges; when `None`, `AppTheme::colors.canvas.edge_active` is used.
- **Dashed flow animation and the zero-idle-repaint invariant**: advance the flow phase of visible active edges only, in steps of screen pixels. Animation frame requests (`request_animation_frame`) are emitted strictly only when `animated && !reduced_motion && !is_viewport_moving && has_visible_active_edges` all hold; during pan, zoom, drag, marquee or connection gestures and within a short settle window after viewport changes the animation pauses and falls back to solid drawing, keeping pan and zoom within the 16.7 ms budget for a 1000-node/3000-edge scene; when `reduced_motion` is enabled or idle with no visible active edges, zero frames are requested.

### Performance budget

For a canvas with 5k nodes and 20k edges: record pan and zoom frame time and port query time, and compare with the legacy baseline on the same machine (targets in [migration plan §1.2](../../migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets)). Verify that hit testing, layout and view building scale with the visible range and nearby candidates.

## Contracts

### Provided

```rust
#[non_exhaustive]
pub struct NodeGraph { }

impl NodeGraph {
    pub fn new(id: impl Into<ElementId>, graph: Entity<GraphData>) -> Self;
    pub fn selection(self, selection: &Selection) -> Self;
    pub fn viewport(self, viewport: Viewport) -> Self;
    pub fn config(self, config: GraphConfig) -> Self;
    pub fn edge_presentation(self, presentation: EdgePresentation) -> Self;
    pub fn on_event(self, handler: impl Fn(GraphEvent, &mut Window, &mut App) + 'static) -> Self;
    pub fn validate_connection(self, validator: impl Fn(&PortRef, &PortRef) -> bool + 'static) -> Self;
    pub fn detail_level(self, resolver: impl Fn(f32) -> DetailLevel + 'static) -> Self;
    pub fn node_renderer(self, renderer: impl Fn(&NodeId, DetailLevel, &mut Window, &mut App) -> AnyElement + 'static) -> Self;
    pub fn perf_sink(self, sink: Rc<dyn GraphPerfSink>) -> Self;
}

#[non_exhaustive]
pub struct EdgePresentation { }
impl Default for EdgePresentation { }
impl EdgePresentation {
    pub fn new() -> Self;
    pub fn with_visible(self, visible: bool) -> Self;
    pub fn with_active_color(self, color: Option<Hsla>) -> Self;
    pub fn with_highlighted_edges(self, edges: Arc<HashSet<EdgeId>>) -> Self;
    pub fn with_focused_node(self, node: Option<NodeId>) -> Self;
    pub fn with_animated(self, animated: bool) -> Self;
    pub fn with_reduced_motion(self, reduced_motion: bool) -> Self;
    pub fn visible(&self) -> bool;
    pub fn active_color(&self) -> Option<Hsla>;
    pub fn highlighted_edges(&self) -> &Arc<HashSet<EdgeId>>;
    pub fn focused_node(&self) -> Option<&NodeId>;
    pub fn animated(&self) -> bool;
    pub fn reduced_motion(&self) -> bool;
}

pub struct GraphData { }
impl GraphData {
    pub fn new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> Self;
    pub fn replace(&mut self, nodes: Vec<GraphNode>, edges: Vec<GraphEdge>);
    pub fn node_count(&self) -> usize;
    pub fn edge_count(&self) -> usize;
    pub fn raise_nodes(&mut self, nodes: &[NodeId]) -> bool;
    pub fn clear_raises(&mut self);
}

pub struct GraphNode { pub id: NodeId, pub position: Point, pub size: Option<Size>, pub content_size: Option<Size>, pub layer: i32, pub ports: Vec<GraphPort>, pub resizable: bool, pub draggable: bool }
pub struct GraphPort { pub id: PortId, pub side: PortSide, pub direction: PortDirection, pub offset: f32, pub offset_from_end: bool }
pub struct GraphEdge { pub id: EdgeId, pub from: PortRef, pub to: PortRef, pub style: EdgeStyle, pub label: Option<String>, pub quiet: bool, pub dimming: f32 }
pub struct PortRef { pub node: NodeId, pub port: PortId }
pub struct Viewport { pub offset: Point, pub zoom: f32 }
pub struct Selection { }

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
    NodeClicked(NodeId),
    NodeActivated(NodeId),
    EdgeActivated(EdgeId),
    NodeHovered(Option<NodeId>),
    CanvasDoubleClicked { position: Point },
    ContextMenu { target: GraphTarget, position: Point },
    Drop { position: Point, payload: DropPayload },
    MiniMapNodeClicked(NodeId),
    MiniMapNodeActivated(NodeId),
    MiniMapNodeHovered(Option<NodeId>),
}

pub struct GraphController { }
impl GraphController {
    pub fn new() -> Self;
    pub fn fit(&self, nodes: Option<&[NodeId]>, padding: f32, window: &mut Window);
    pub fn fit_with_max_zoom(&self, nodes: Option<&[NodeId]>, padding: f32, max_zoom: f32, window: &mut Window);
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
    pub fn perf_sink(self, sink: Rc<dyn GraphPerfSink>) -> Self;
}
pub struct GraphConfig { pub min_zoom: f32, pub max_zoom: f32, pub snap: Option<f32>, pub grid: GridStyle, pub connection_radius: f32, pub tool: GraphTool }
```

- `NodeId`, `PortId` and `EdgeId` are this package's own string newtypes; `ui` converts between them and the IDs used by `ui` and `canvas`.
- `GraphData::new` builds the projection for each opened graph, and `replace` commits only when confirmed graph data changes, reusing the index and geometry of unchanged items. Painting and hit testing share one order: node `layer`, then `raise_nodes` order, then selection, then document order. `raise_nodes` advances a session-only counter for the listed nodes and returns whether the order changed; `clear_raises` returns every node to document order. The raise order is not persisted; the caller persists it by reordering nodes in its own document. `GraphData` also tracks which nodes take part in an occlusion overlap, refreshed incrementally on insert, move, measure, content change and removal, so a renderer can select the overlapping cards without querying the spatial index per frame. Nodes on the same or higher layer overlap when their frames have a positive-area intersection. A node with a negative `layer` participates only through its `content_size` rectangle at its top-left corner; when `content_size` is absent it uses a 32-world-unit band at the top of its frame, so its background frame does not mark the cards it sits behind.
- When the caller passes duplicate IDs, or references to ports or edges that do not exist, the control ignores the item and logs it at `warn` (once per reason per session) without panicking.
- All event handlers are called on the foreground thread.
- `GraphPort.direction` is `Input` or `Output`; the validity of `Connect` is decided by the validation callback, and when the callback does not judge direction the control allows any direction.
- `GraphConfig.tool` is `Select`, `Pan` or `Marquee`, defaulting to `Select`. The caller passes the current tool each frame; `Space`, modifier keys and tool switch keys are handled by `ui`, and `Shift`/`Cmd` additive selection is handled by the control from event modifier keys.
- When the selection contains edges, pressing `Delete` or `Backspace` emits one `EdgeRemoveRequested`; other delete, copy and undo shortcuts are handled by `ui`.
- `GraphController::new` creates a copyable handle that is attached to the canvas through `NodeGraph::controller`; `screen_to_world` and `world_to_screen` use window coordinates. The `padding` of `fit` follows the legacy ratio semantics and clamps the computed zoom to `[config.min_zoom, config.max_zoom]`; `fit_with_max_zoom` clamps zoom to `[config.min_zoom, max_zoom.min(config.max_zoom)]` (falling back to `config.max_zoom` when `max_zoom` is non-finite or `<= 0`, and clamping to `config.min_zoom` when it is below it), and `fit` delegates to it with `config.max_zoom`. When no controller is attached, conversions use the origin and the default viewport, and `fit`, `fit_with_max_zoom` and `center_on` emit no events.
- All `EdgePresentation` fields are private, it derives `Clone, Debug, PartialEq`, and the defaults are `visible = true`, `active_color = None`, an empty `highlighted_edges` set, `focused_node = None`, `animated = false` and `reduced_motion = false`. The caller passes it each frame through `NodeGraph::edge_presentation`, which does not trigger `GraphData::replace` or a spatial index rebuild.
- `GraphEvent::NodeClicked(NodeId)` is emitted after `SelectionChanged` on a left-button release within `DRAG_THRESHOLD_PX` of the press on a node. A drag, marquee, double-click activation or click on a port or resize handle does not emit it.
- `GraphEvent::NodeHovered(Option<NodeId>)` is emitted once only when the hovered node ID actually changes and never repeats with pointer movement inside the same node; the pointer leaving the canvas hit area or the window, the start of a drag/pan/marquee/connection/resize gesture, or the hovered node being removed from `GraphData` clears it and emits `None`.
- `GraphEvent::CanvasDoubleClicked { position }` is emitted on a left-button double-click on empty canvas, and `position` is in world coordinates.
- `MiniMap::new` receives the canvas entity and the controller. A single click centers, dragging pans and the wheel zooms; clicking a node also emits `MiniMapNodeClicked`, double-clicking emits `MiniMapNodeActivated`, and hover enter and leave emit `MiniMapNodeHovered`. The minimap does not call the node rendering callback.

### Performance samples

The control has no dependency on `logging`. Callers that want performance coverage attach a sink; the control only measures and forwards plain samples.

```rust
#[non_exhaustive]
pub enum GraphGesture { Pan, DragNodes, Marquee, Resize, Connect, ZoomWheel, ZoomPinch }

pub struct FrameSample { }
impl FrameSample {
    pub fn new(layout_us: u64, prepaint_us: u64, paint_us: u64, nodes: usize, edges: usize, visible_nodes: usize, visible_edges: usize, measures: u32, hit_tests: u32, hit_us: u64, zoom: f32, gesture: Option<GraphGesture>) -> Self;
    pub fn layout_us(&self) -> u64;
    pub fn prepaint_us(&self) -> u64;
    pub fn paint_us(&self) -> u64;
    pub fn nodes(&self) -> usize;
    pub fn edges(&self) -> usize;
    pub fn visible_nodes(&self) -> usize;
    pub fn visible_edges(&self) -> usize;
    pub fn measures(&self) -> u32;
    pub fn hit_tests(&self) -> u32;
    pub fn hit_us(&self) -> u64;
    pub fn zoom(&self) -> f32;
    pub fn gesture(&self) -> Option<GraphGesture>;
}

pub struct MinimapSample { }
impl MinimapSample {
    pub fn new(prepaint_us: u64, paint_us: u64, nodes: usize) -> Self;
    pub fn prepaint_us(&self) -> u64;
    pub fn paint_us(&self) -> u64;
    pub fn nodes(&self) -> usize;
}

pub trait GraphPerfSink {
    fn frame(&self, sample: FrameSample);
    fn detailed(&self) -> bool;
    fn gesture_started(&self, gesture: GraphGesture, zoom: f32, nodes: usize);
    fn gesture_ended(&self, gesture: GraphGesture, duration_ms: f64, zoom_start: f32, zoom_end: f32, nodes: usize);
    fn minimap(&self, sample: MinimapSample);
    fn pointer_pressed(&self);
    fn zoom_input(&self, gesture: GraphGesture);
}
```

`NodeGraph::perf_sink(Rc<dyn GraphPerfSink>)` and `MiniMap::perf_sink(Rc<dyn GraphPerfSink>)` attach a sink. `frame` runs once per painted graph frame and carries the node layout/measure time, total prepaint and paint time, graph and visible counts, measure and hit-test counts, zoom and the active gesture. `detailed` returns false by default; when it returns true the control also times per-node layout and hit tests, which are only needed for per-frame and per-gesture detail records. `gesture_started` and `gesture_ended` bracket drag, marquee, resize, connect and pointer pan gestures with the authoritative duration and zoom range. `minimap` runs once per painted minimap. `pointer_pressed` marks a press for click latency, and `zoom_input` distinguishes wheel from pinch zoom before the viewport event is emitted. Without a sink the control takes no timestamps.

### Required ports

None (callbacks are the extension points). Tests replace `ui` with a scripted event receiver.

### Events and errors

No error type: the control does not return `Result`; invalid input is ignored and logged. Interaction events are as above. No long-running tasks.

### Data formats

No persistence format; saving the viewport and selection is decided by the caller (the legacy canvas keeps its fields when saving the viewport).

### Concurrency and threading

Used on the foreground thread only; the spatial index is updated incrementally when data changes and never fully rebuilt during rendering. The one exception is a graph change that recomputes at least 256 edges: it routes them on up to eight scoped threads (`MAX_ROUTE_WORKERS`, at least 128 edges each) and joins them before it returns. The result does not depend on the number of threads.

### Stability

`GraphEvent`, `GraphConfig`, `EdgePresentation` and `NodeGraph` are `#[non_exhaustive]`, so new events and configuration items are backward compatible.

## Requirements for other modules

- `ui` converts `GraphEvent` into `CanvasCommand` and maintains `GraphData` from confirmed `CanvasDocument` changes. Heavy node content degrades by zoom in the detail-level callback.
- Logging (`tracing`): control creation, degradation (index rebuild taking longer than the threshold) and invalid input; high-frequency events such as dragging, zooming and hit testing are `trace` only.
- i18n: the control has no text; accessibility labels are provided by the caller through node elements.

## Acceptance and tests

The acceptance items follow. Run the control tests with `cargo test -p node-graph`; host interaction acceptance runs the same behavior set in `ui`. GPUI tests use `TestAppContext` or `VisualTestContext`, and timing uses the GPUI executor.

- **Coordinates**: screen and world round trips, zoom anchored at the cursor without drift, range clamping.
- **Hit testing**: the port index and a brute-force scan produce identical results on random data (including stable order at equal distance); edge hit testing; marquee intersection and containment rules.
- **Edge geometry**: attachment sides for column, backward and forward edges; a blocked curve stays clear of cards when a gap exists and adds a second run only when one is not enough; a small move of a card does not make the line jump; ends of opposite direction keep apart; edges on one port have distinct endpoints in the order of their other ends; incremental rerouting on random graphs equals a full rebuild; the number of drawn pieces per cubic stays bounded.
- **Interaction**: a left click that moves less than `DRAG_THRESHOLD_PX` emits `SelectionChanged` when the selection differs and then `NodeClicked`; a drag does not emit `NodeClicked` or a click-style selection change; dragging a node emits `NodesMoved` once only on release; dragging a multi-selection as a whole; dragging an edge through and rejected by validation; clicking empty space clears the selection; right-click and node/edge/empty-canvas double-click events (including `CanvasDoubleClicked` in world coordinates); node hover emits `NodeHovered` only when the hovered ID changes and clears to `None` on leave or when a drag starts.
- **Edge presentation and controller**: `EdgePresentation` keeps active edges visible while hiding inactive ones and skips hit testing of hidden edges, lowers inactive edges when focus is active, and overrides the active edge color; a hovered or keyboard-focused node lights its edges only while the viewport rests; stacked dimmed edges look like one; edges lit through a node with many edges stay close to their resting width; updating `EdgePresentation` produces zero projections, zero index rebuilds and zero path recomputation; the dashed flow animation requests animation frames only when `animated && !reduced_motion && !is_viewport_moving && has_visible_active_edges` holds, pauses during pan/zoom/drag and when `reduced_motion` is enabled, and requests zero frames when idle; `GraphController::fit_with_max_zoom` clamps zoom to `[config.min_zoom, max_zoom.min(config.max_zoom)]` and keeps `fit` semantics compatible.
- **Controlled**: when the caller does not apply an event, the control returns to its original position; invalid data passed in is ignored with a `warn`.
- **Virtualization**: in a 5k-node scene assert that only elements inside the viewport or overscan are created. Count pure viewport updates and assert zero full-graph projections, zero index rebuilds and zero recomputation of unchanged paths; after moving one node, verify that the index entries for related nodes, ports and edges update correctly.
- **Performance and dependencies**: measure pan, zoom and port queries in 2k and 5k node scenes on the same machine and compare with the legacy baseline. Check input and rendering with real macOS, Windows and Linux windows, and use `cargo metadata --locked` to rule out resolving two copies of GPUI at once.
- **Legacy comparison**: use a small canvas with a fixed set of coordinates to compare snap radius and selection rules with the legacy version (baseline values recorded in phase 0).

## Open questions

- **Edge drawing approach**: the curve accuracy and performance of GPUI `paint_path`; very large edge counts may require merged paths or a custom shader (verified in phase 0).
- **Timing of node element measurement callbacks**: avoid layout loops; the recommendation is "use the hint size on the first frame and update on the next frame after measurement".
- **Automatic edge panning**: the legacy Vue Flow automatically pans the viewport when dragging nodes or edges near the edge; this is not implemented currently and whether to add it depends on performance measurement results.
- **Incremental projection of complex graph data**: `replace` currently compares item by item; whether the diff algorithm is sufficient for very large graphs depends on 5k-node timing results.
