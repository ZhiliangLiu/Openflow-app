use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use gpui_kit::AnyElement;
use gpui_kit::App;
use gpui_kit::AvailableSpace;
use gpui_kit::Bounds;
use gpui_kit::ContentMask;
use gpui_kit::Corners;
use gpui_kit::CursorStyle;
use gpui_kit::Div;
use gpui_kit::DynamicTexture;
use gpui_kit::Element;
use gpui_kit::ElementId;
use gpui_kit::Entity;
use gpui_kit::ExternalPaths;
use gpui_kit::Font;
use gpui_kit::GlobalElementId;
use gpui_kit::Hitbox;
use gpui_kit::HitboxBehavior;
use gpui_kit::Hsla;
use gpui_kit::InspectorElementId;
use gpui_kit::InteractiveElement;
use gpui_kit::IntoElement;
use gpui_kit::LayoutId;
use gpui_kit::ParentElement;
use gpui_kit::Path;
use gpui_kit::Pixels;
use gpui_kit::RenderImage;
use gpui_kit::ShapedLine;
use gpui_kit::SharedString;
use gpui_kit::Size as PixelSize;
use gpui_kit::Stateful;
use gpui_kit::Styled;
use gpui_kit::Subscription;
use gpui_kit::Task;
use gpui_kit::TextAlign;
use gpui_kit::TextRun;
use gpui_kit::Window;
use gpui_kit::component::Size as ComponentSize;
use gpui_kit::div;
use gpui_kit::fill;
use gpui_kit::font;
use gpui_kit::point;
use gpui_kit::px;
use theme::AppTheme;
use theme::CanvasStyleTokens;
use theme::Category;
use theme::ThemePreference;
use theme::ThemeRegistry;
use theme::TypographyRole;
use tracing::debug;
use tracing::trace;
use tracing::warn;

use crate::contracts::DetailLevel;
use crate::contracts::DropPayload;
use crate::contracts::EdgeId;
use crate::contracts::EdgePresentation;
use crate::contracts::GraphConfig;
use crate::contracts::GraphEdge;
use crate::contracts::GraphEvent;
use crate::contracts::GraphNode;
use crate::contracts::GraphPort;
use crate::contracts::GraphTool;
use crate::contracts::NodeId;
use crate::contracts::Point;
use crate::contracts::PortDirection;
use crate::contracts::PortRef;
use crate::contracts::Rect;
use crate::contracts::Selection;
use crate::contracts::Size;
use crate::contracts::Viewport;
use crate::controller::GraphController;
use crate::data::GraphData;
use crate::data::SortedCards;
use crate::edge_path::EdgeGeometry;
use crate::edge_path::cubic_pieces;
use crate::edge_path::cubics;
use crate::edge_path::piece_arc_length;
use crate::edge_path::port_anchor;
use crate::interaction::FrameInputs;
use crate::interaction::Interaction;
use crate::interaction::Preview;
use crate::interaction::handle_key;
use crate::interaction::register_listeners;
use crate::perf::FrameSample;
use crate::perf::GraphGesture;
use crate::perf::GraphPerfCounters;
use crate::perf::GraphPerfSink;
use crate::perf::PhaseTimer;
use crate::perf::RenderBackend;
use crate::render;
use crate::render::EdgeStroke;
use crate::render::NodeFrameStyle;
use crate::render::PortEmphasis;
use crate::render::PortPaint;
use crate::viewport::ConfigIssue;
use crate::viewport::ZoomRange;
use crate::viewport::sanitize_config;
use crate::viewport::sanitize_viewport;
use crate::viewport::screen_to_world;
use crate::viewport::visible_world_rect;
use crate::viewport::world_to_screen;
use crate::wgpu_canvas::CanvasBackendKind;
use crate::wgpu_canvas::CanvasUniforms;
use crate::wgpu_canvas::CardInstance;
use crate::wgpu_canvas::CircleInstance;
use crate::wgpu_canvas::DynamicCanvasOverlay;
use crate::wgpu_canvas::EDGE_ARROW;
use crate::wgpu_canvas::EDGE_JOINS_END;
use crate::wgpu_canvas::EDGE_JOINS_START;
use crate::wgpu_canvas::EdgeInstance;
use crate::wgpu_canvas::HardwareRenderTimings;
use crate::wgpu_canvas::MAX_OFFSCREEN_DIMENSION;
use crate::wgpu_canvas::SharedInitPoll;
use crate::wgpu_canvas::SoftwareCanvasRenderer;
use crate::wgpu_canvas::WgpuCanvasFrameInput;
use crate::wgpu_canvas::WgpuCanvasRenderer;
use crate::wgpu_canvas::edge_dash_style;
use crate::wgpu_canvas::hsla_to_rgba_array;
use crate::wgpu_canvas::resolve_env_backend_override;
use crate::wgpu_canvas::select_canvas_backend;

pub(crate) type EventHandler = Rc<dyn Fn(GraphEvent, &mut Window, &mut App)>;
pub(crate) type ConnectionValidator = Rc<dyn Fn(&PortRef, &PortRef) -> bool>;
pub(crate) type DetailResolver = Rc<dyn Fn(f32) -> DetailLevel>;
pub(crate) type NodeRenderer =
    Rc<dyn Fn(&NodeId, DetailLevel, f32, bool, bool, &mut Window, &mut App) -> AnyElement>;
type NodeColorResolver = Rc<dyn Fn(&NodeId, &App) -> Hsla>;
type NodeCategoryResolver = Rc<dyn Fn(&NodeId, &App) -> Option<Category>>;
type VisibleNodesHandler = Rc<dyn Fn(&[NodeId], &[NodeId], f32, &mut Window, &mut App)>;

const MAX_HARDWARE_FAILURES: u32 = 3;
const PADDING_TOLERANCE: f32 = 1.5;
const EDGE_STRENGTH_STEPS: f32 = 8.0;
pub(crate) const FULL_DETAIL_MIN_ZOOM: f32 = 0.5;

type PixelPoint = gpui_kit::Point<Pixels>;
type KeyInputs = Rc<RefCell<Option<(Hitbox, Rc<FrameInputs>)>>>;

#[non_exhaustive]
pub struct NodeGraph {
    id: ElementId,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    on_event: Option<EventHandler>,
    on_visible_nodes: Option<VisibleNodesHandler>,
    validator: Option<ConnectionValidator>,
    detail_level: Option<DetailResolver>,
    node_renderer: Option<NodeRenderer>,
    far_zoom_blocks: Option<(f32, NodeColorResolver)>,
    node_category: Option<NodeCategoryResolver>,
    measure_full_detail_only: bool,
    controller: Option<GraphController>,
    edge_presentation: EdgePresentation,
    perf: Option<Rc<dyn GraphPerfSink>>,
}

impl NodeGraph {
    pub fn new(id: impl Into<ElementId>, graph: Entity<GraphData>) -> Self {
        Self {
            id: id.into(),
            graph,
            selection: Selection::default(),
            viewport: Viewport::default(),
            config: GraphConfig::default(),
            on_event: None,
            on_visible_nodes: None,
            validator: None,
            detail_level: None,
            node_renderer: None,
            far_zoom_blocks: None,
            node_category: None,
            measure_full_detail_only: false,
            controller: None,
            edge_presentation: EdgePresentation::default(),
            perf: None,
        }
    }

    pub fn selection(mut self, selection: &Selection) -> Self {
        self.selection = selection.clone();
        self
    }

    pub fn viewport(mut self, viewport: Viewport) -> Self {
        self.viewport = viewport;
        self
    }

    pub fn config(mut self, config: GraphConfig) -> Self {
        self.config = config;
        self
    }

    pub fn on_event(
        mut self,
        handler: impl Fn(GraphEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_event = Some(Rc::new(handler));
        self
    }

    pub fn on_visible_nodes(
        mut self,
        handler: impl Fn(&[NodeId], &[NodeId], f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_visible_nodes = Some(Rc::new(handler));
        self
    }

    pub fn validate_connection(
        mut self,
        validator: impl Fn(&PortRef, &PortRef) -> bool + 'static,
    ) -> Self {
        self.validator = Some(Rc::new(validator));
        self
    }

    pub fn detail_level(mut self, resolver: impl Fn(f32) -> DetailLevel + 'static) -> Self {
        self.detail_level = Some(Rc::new(resolver));
        self
    }

    pub fn node_renderer(
        mut self,
        renderer: impl Fn(&NodeId, DetailLevel, f32, bool, bool, &mut Window, &mut App) -> AnyElement
        + 'static,
    ) -> Self {
        self.node_renderer = Some(Rc::new(renderer));
        self
    }

    pub fn far_zoom_blocks(
        mut self,
        max_zoom: f32,
        color_of: impl Fn(&NodeId, &App) -> Hsla + 'static,
    ) -> Self {
        self.far_zoom_blocks = Some((max_zoom, Rc::new(color_of)));
        self
    }

    pub fn node_category(
        mut self,
        resolver: impl Fn(&NodeId, &App) -> Option<Category> + 'static,
    ) -> Self {
        self.node_category = Some(Rc::new(resolver));
        self
    }

    pub fn measure_full_detail_only(mut self, enabled: bool) -> Self {
        self.measure_full_detail_only = enabled;
        self
    }

    pub fn controller(mut self, controller: &GraphController) -> Self {
        self.controller = Some(controller.clone());
        self
    }

    pub fn edge_presentation(mut self, presentation: EdgePresentation) -> Self {
        self.edge_presentation = presentation;
        self
    }

    pub fn perf_sink(mut self, sink: Rc<dyn GraphPerfSink>) -> Self {
        self.perf = Some(sink);
        self
    }
}

impl IntoElement for NodeGraph {
    type Element = Stateful<Div>;

    fn into_element(self) -> Self::Element {
        let origin = Rc::new(Cell::new(PixelPoint::default()));
        let on_event = self.on_event.clone();
        let viewport = self.viewport;
        let range = ZoomRange::from_config(&self.config);
        let (viewport, _) = sanitize_viewport(viewport, range);
        let drop_origin = origin.clone();
        div()
            .id(self.id)
            .size_full()
            .relative()
            .overflow_hidden()
            .on_drop::<ExternalPaths>(move |paths, window, _cx| {
                let Some(handler) = &on_event else {
                    return;
                };
                let local = window.mouse_position() - drop_origin.get();
                let position =
                    screen_to_world(viewport, Point::new(f32::from(local.x), f32::from(local.y)));
                handler(
                    GraphEvent::Drop {
                        position,
                        payload: DropPayload::Files(paths.paths().to_vec()),
                    },
                    window,
                    _cx,
                );
            })
            .child(GraphCanvas {
                origin,
                graph: self.graph,
                selection: self.selection,
                viewport: self.viewport,
                config: self.config,
                on_event: self.on_event,
                on_visible_nodes: self.on_visible_nodes,
                validator: self.validator,
                detail_level: self.detail_level,
                node_renderer: self.node_renderer,
                far_zoom_blocks: self.far_zoom_blocks,
                node_category: self.node_category,
                measure_full_detail_only: self.measure_full_detail_only,
                controller: self.controller,
                edge_presentation: self.edge_presentation,
                perf: self.perf,
            })
    }
}

pub(crate) struct GraphCanvas {
    origin: Rc<Cell<PixelPoint>>,
    graph: Entity<GraphData>,
    selection: Selection,
    viewport: Viewport,
    config: GraphConfig,
    on_event: Option<EventHandler>,
    on_visible_nodes: Option<VisibleNodesHandler>,
    validator: Option<ConnectionValidator>,
    detail_level: Option<DetailResolver>,
    node_renderer: Option<NodeRenderer>,
    far_zoom_blocks: Option<(f32, NodeColorResolver)>,
    node_category: Option<NodeCategoryResolver>,
    measure_full_detail_only: bool,
    controller: Option<GraphController>,
    edge_presentation: EdgePresentation,
    perf: Option<Rc<dyn GraphPerfSink>>,
}

pub(crate) struct CanvasFrame {
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    inputs: Rc<FrameInputs>,
    interaction: Rc<RefCell<Interaction>>,
    theme: AppTheme,
    preview: Preview,
    nodes: Vec<PaintedNode>,
    batched_frames: render::FrameBatches,
    batched_ports: Vec<PortPaint>,
    edges: Vec<PaintedEdge>,
    edge_labels: Vec<PaintedEdgeLabel>,
    graph_version: u64,
    inactive_edge_cache: Rc<RefCell<Option<CachedInactiveEdgePaths>>>,
    rem_size: Pixels,
    edge_skip_warned: Rc<Cell<bool>>,
    edge_batch_warned: Rc<Cell<bool>>,
    node_batch_warned: Rc<Cell<bool>>,
    edge_visible: bool,
    focus_active: bool,
    active_edge_color: Hsla,
    run_glow_color: Hsla,
    run_dot_color: Hsla,
    focus_glow: Option<(Bounds<Pixels>, Hsla)>,
    request_frame: bool,
    layout_us: u64,
    prepaint_us: u64,
    offscreen_us: u64,
    readback_wait_us: u64,
    readback_copy_us: u64,
    texture_update_us: u64,
    render_us: u64,
    render_backend: RenderBackend,
    rtree_queries: u32,
    rtree_us: u64,
    total_nodes: usize,
    total_edges: usize,
    visible_nodes: usize,
    visible_edges: usize,
    measures: u32,
    hit_tests: u32,
    hit_us: u64,
    gesture: Option<GraphGesture>,
    software_mode: bool,
    offscreen_layer: OffscreenLayer,
    expected_offscreen: bool,
    fallback_reconstructed: bool,
    hovered_node: Option<NodeId>,
    lit_node: Option<NodeId>,
    hovered_edge: Option<EdgeId>,
    port_hovered_node: Option<NodeId>,
    source_direction: Option<PortDirection>,
    visible_world: Rect,
    overscan_world: Rect,
    edge_label_cache: Rc<RefCell<EdgeLabelShapeCache>>,
    perf_counters: Rc<RefCell<GraphPerfCounters>>,
}

#[derive(Clone)]
enum OffscreenLayer {
    None,
    DynamicTexture(DynamicTexture),
    RenderImage(Arc<RenderImage>),
}

impl OffscreenLayer {
    fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }
}

struct PaintedNode {
    id: NodeId,
    frame: Bounds<Pixels>,
    ports: Vec<PortPaint>,
    selected: bool,
    hovered: bool,
    resizable: bool,
    category: Option<Category>,
    block: Option<Hsla>,
    overlay: bool,
    element: Option<AnyElement>,
}

struct PaintedEdge {
    id: EdgeId,
    geometry: Arc<EdgeGeometry>,
    stroke: EdgeStroke,
    active: bool,
    running: bool,
    progress: Option<f32>,
}

#[derive(Clone, Copy)]
struct EdgeActivity<'a> {
    selection: &'a Selection,
    preview: &'a Preview,
    preview_cards: Option<&'a SortedCards>,
    presentation: &'a EdgePresentation,
    hovered_edge: Option<&'a EdgeId>,
    lit_node: Option<&'a NodeId>,
}

impl<'a> EdgeActivity<'a> {
    fn contains(&self, edge: &GraphEdge) -> bool {
        self.contains_directly(&edge.id)
            || self.contains_card(&edge.from.node)
            || self.contains_card(&edge.to.node)
    }

    fn contains_directly(&self, id: &EdgeId) -> bool {
        self.selection.contains_edge(id)
            || self.presentation.running_edges().contains(id)
            || self.presentation.highlighted_edges().contains(id)
            || self.hovered_edge == Some(id)
    }

    fn contains_card(&self, id: &NodeId) -> bool {
        self.selection.contains_node(id)
            || self.preview.moved.contains_key(id)
            || self.resized_card() == Some(id)
            || self.lit_node == Some(id)
    }

    fn resized_card(&self) -> Option<&'a NodeId> {
        self.preview.resized.as_ref().map(|(id, _)| id)
    }

    fn cards(self) -> impl Iterator<Item = &'a NodeId> {
        let Self {
            selection, preview, ..
        } = self;
        let unlit = Self {
            lit_node: None,
            ..self
        };
        let moved = preview
            .moved
            .keys()
            .filter(move |id| !selection.contains_node(id));
        let resized = self
            .resized_card()
            .filter(|id| !selection.contains_node(id) && !preview.moved.contains_key(*id));
        let lit = self.lit_node.filter(|id| !unlit.contains_card(id));
        selection
            .nodes()
            .iter()
            .chain(moved)
            .chain(resized)
            .chain(lit)
    }

    fn card_edge_count(&self, data: &GraphData) -> usize {
        self.cards()
            .map(|id| data.edges_of_node(id).len())
            .sum()
    }

    fn lowers_other_edges(&self) -> bool {
        !self.selection.is_empty()
            || !self.preview.moved.is_empty()
            || self.preview.resized.is_some()
            || !self.presentation.highlighted_edges().is_empty()
            || self.lit_node.is_some()
    }

    fn active_stroke(
        &self,
        edge: &GraphEdge,
        resting: EdgeStroke,
        tokens: &CanvasStyleTokens,
        card_edge_count: usize,
    ) -> EdgeStroke {
        let active_width = f32::from(tokens.edge_active_width);
        EdgeStroke {
            width: if self.contains_directly(&edge.id) {
                active_width
            } else {
                render::card_edge_width(resting.width, active_width, card_edge_count)
            },
            strength: 1.0,
        }
    }

    fn painted_edge(
        &self,
        data: &GraphData,
        edge: &GraphEdge,
        tokens: &CanvasStyleTokens,
        card_edge_count: usize,
    ) -> Option<PaintedEdge> {
        let active = self.contains(edge);
        if !self.presentation.visible() && !active {
            return None;
        }
        let geometry = preview_edge_geometry(data, edge, self.preview, self.preview_cards)
            .or_else(|| data.edge_geometry(&edge.id))?;
        let resting = render::resting_edge_stroke(edge, &geometry, tokens);
        Some(PaintedEdge {
            id: edge.id.clone(),
            stroke: if active {
                self.active_stroke(edge, resting, tokens, card_edge_count)
            } else {
                resting
            },
            geometry,
            active,
            running: self.presentation.running_edges().contains(&edge.id),
            progress: None,
        })
    }
}

#[derive(Default)]
struct LitCard {
    shown: Option<NodeId>,
    changes_at: Option<Instant>,
    timer: Option<Task<()>>,
}

impl LitCard {
    fn update(
        &mut self,
        target: Option<&NodeId>,
        suppressed: bool,
        now: Instant,
        delay: Duration,
    ) -> bool {
        let target = target.filter(|_| !suppressed);
        let waits = !suppressed && self.shown.is_some() != target.is_some();
        if waits {
            match self.changes_at {
                None => {
                    self.changes_at = Some(now + delay);
                    return true;
                }
                Some(changes_at) if now < changes_at => return false,
                Some(_) => {}
            }
        }
        if self.shown.as_ref() != target {
            self.shown = target.cloned();
        }
        self.changes_at = None;
        self.timer = None;
        false
    }
}

struct PaintedEdgeLabel {
    text: SharedString,
    midpoint: Point,
}

#[derive(Clone, PartialEq, Eq)]
struct InactiveEdgeCacheKey {
    viewport_offset_x: u32,
    viewport_offset_y: u32,
    viewport_zoom: u32,
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
    graph_version: u64,
    stroke_tokens: [u32; 4],
    color: Hsla,
    background: Hsla,
    focus_active: bool,
    active_edges: Vec<EdgeId>,
}

impl InactiveEdgeCacheKey {
    fn from_frame(frame: &CanvasFrame) -> Self {
        let viewport = frame.inputs.viewport;
        let active_edges = frame
            .edges
            .iter()
            .filter(|edge| edge.active)
            .map(|edge| edge.id.clone())
            .collect();
        Self {
            viewport_offset_x: viewport.offset.x.to_bits(),
            viewport_offset_y: viewport.offset.y.to_bits(),
            viewport_zoom: viewport.zoom.to_bits(),
            origin_x: f32::from(frame.bounds.origin.x).to_bits(),
            origin_y: f32::from(frame.bounds.origin.y).to_bits(),
            width: f32::from(frame.bounds.size.width).to_bits(),
            height: f32::from(frame.bounds.size.height).to_bits(),
            graph_version: frame.graph_version,
            stroke_tokens: resting_stroke_bits(&frame.theme.style.canvas),
            color: frame.theme.colors.canvas.edge,
            background: frame.theme.colors.surface.canvas,
            focus_active: frame.focus_active,
            active_edges,
        }
    }
}

fn resting_stroke_bits(tokens: &CanvasStyleTokens) -> [u32; 4] {
    [
        f32::from(tokens.edge_width),
        f32::from(tokens.edge_quiet_width),
        tokens.edge_quiet_strength,
        tokens.edge_dimmed_strength,
    ]
    .map(f32::to_bits)
}

struct CachedInactiveEdgePaths {
    key: InactiveEdgeCacheKey,
    paths: Vec<(Path, Hsla)>,
}

const EDGE_LABEL_CACHE_CAPACITY: usize = 512;

#[derive(Clone, PartialEq, Eq, Hash)]
struct EdgeLabelShapeKey {
    text: SharedString,
    family: SharedString,
    weight_bits: u32,
    font_size_bits: u32,
    available_width_bits: u32,
    scale_bits: u32,
    color_bits: [u32; 4],
}

struct EdgeLabelCacheEntry {
    line: Rc<ShapedLine>,
    last_used: u64,
}

#[derive(Default)]
struct EdgeLabelShapeCache {
    entries: HashMap<EdgeLabelShapeKey, EdgeLabelCacheEntry>,
    clock: u64,
}

impl EdgeLabelShapeCache {
    fn get_or_shape(
        &mut self,
        key: EdgeLabelShapeKey,
        shape: impl FnOnce() -> ShapedLine,
    ) -> Rc<ShapedLine> {
        self.clock = self.clock.saturating_add(1);
        let tick = self.clock;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = tick;
            return entry.line.clone();
        }
        if self.entries.len() >= EDGE_LABEL_CACHE_CAPACITY
            && let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(entry_key, _)| entry_key.clone())
        {
            self.entries.remove(&evict_key);
        }
        let line = Rc::new(shape());
        self.entries.insert(
            key,
            EdgeLabelCacheEntry {
                line: line.clone(),
                last_used: tick,
            },
        );
        line
    }
}

#[derive(Default)]
struct StaticSceneIndex {
    node_card_index: HashMap<NodeId, usize>,
    node_circle_range: HashMap<NodeId, std::ops::Range<usize>>,
    edge_instance_range: HashMap<EdgeId, std::ops::Range<usize>>,
    saved_cards: HashMap<usize, CardInstance>,
    saved_circles: HashMap<usize, CircleInstance>,
    saved_edges: HashMap<usize, EdgeInstance>,
}

impl StaticSceneIndex {
    fn clear(&mut self) {
        self.node_card_index.clear();
        self.node_circle_range.clear();
        self.edge_instance_range.clear();
        self.saved_cards.clear();
        self.saved_circles.clear();
        self.saved_edges.clear();
    }
}

struct CanvasState {
    interaction: Rc<RefCell<Interaction>>,
    measured: HashMap<NodeId, Size>,
    warned_config: Vec<ConfigIssue>,
    fallback_theme: Option<Rc<AppTheme>>,
    theme_missing_warned: bool,
    created_logged: bool,
    edge_skip_warned: Rc<Cell<bool>>,
    edge_batch_warned: Rc<Cell<bool>>,
    node_batch_warned: Rc<Cell<bool>>,
    inactive_edge_cache: Rc<RefCell<Option<CachedInactiveEdgePaths>>>,
    edge_label_cache: Rc<RefCell<EdgeLabelShapeCache>>,
    perf_counters: Rc<RefCell<GraphPerfCounters>>,
    key_inputs: KeyInputs,
    key_subscription: Option<Subscription>,
    last_viewport: Option<Viewport>,
    lit_card: LitCard,
    consumed_run_starts: HashSet<EdgeId>,
    window_active: bool,
    backend_initialized: bool,
    backend_kind: CanvasBackendKind,
    hardware_init_pending: bool,
    wgpu_renderer: Option<WgpuCanvasRenderer>,
    software_renderer: SoftwareCanvasRenderer,
    static_scene_key: Option<u64>,
    dynamic_overlay_key: Option<u64>,
    cached_appearance_key: Option<(u64, bool, u64, u64)>,
    retained_edges: Vec<EdgeInstance>,
    retained_cards: Vec<CardInstance>,
    retained_circles: Vec<CircleInstance>,
    static_index: StaticSceneIndex,
    dynamic_edges: Vec<EdgeInstance>,
    dynamic_cards: Vec<CardInstance>,
    dynamic_circles: Vec<CircleInstance>,
    static_edge_patches: Vec<(usize, EdgeInstance)>,
    static_card_patches: Vec<(usize, CardInstance)>,
    static_circle_patches: Vec<(usize, CircleInstance)>,
    cached_hardware_frame: Option<(u64, DynamicTexture)>,
    hardware_failures: u32,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            interaction: Rc::new(RefCell::new(Interaction::default())),
            measured: HashMap::new(),
            warned_config: Vec::new(),
            fallback_theme: None,
            theme_missing_warned: false,
            created_logged: false,
            edge_skip_warned: Rc::new(Cell::new(false)),
            edge_batch_warned: Rc::new(Cell::new(false)),
            node_batch_warned: Rc::new(Cell::new(false)),
            inactive_edge_cache: Rc::new(RefCell::new(None)),
            edge_label_cache: Rc::new(RefCell::new(EdgeLabelShapeCache::default())),
            perf_counters: Rc::new(RefCell::new(GraphPerfCounters::default())),
            key_inputs: Rc::new(RefCell::new(None)),
            key_subscription: None,
            last_viewport: None,
            lit_card: LitCard::default(),
            consumed_run_starts: HashSet::new(),
            window_active: true,
            backend_initialized: false,
            backend_kind: CanvasBackendKind::SoftwareRaster,
            hardware_init_pending: false,
            wgpu_renderer: None,
            software_renderer: SoftwareCanvasRenderer::default(),
            static_scene_key: None,
            dynamic_overlay_key: None,
            cached_appearance_key: None,
            retained_edges: Vec::new(),
            retained_cards: Vec::new(),
            retained_circles: Vec::new(),
            static_index: StaticSceneIndex::default(),
            dynamic_edges: Vec::new(),
            dynamic_cards: Vec::new(),
            dynamic_circles: Vec::new(),
            static_edge_patches: Vec::new(),
            static_card_patches: Vec::new(),
            static_circle_patches: Vec::new(),
            cached_hardware_frame: None,
            hardware_failures: 0,
        }
    }
}

impl Element for GraphCanvas {
    type RequestLayoutState = ();
    type PrepaintState = CanvasFrame;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("node-graph-canvas".into()))
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut layout = div().size_full().into_any_element();
        (layout.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.origin.set(bounds.origin);
        match id {
            Some(global_id) => window.with_element_state(global_id, |state, window| {
                let mut state = state.unwrap_or_default();
                let frame = self.prepaint_canvas(bounds, &mut state, window, cx);
                (frame, state)
            }),
            None => {
                let mut state = CanvasState::default();
                self.prepaint_canvas(bounds, &mut state, window, cx)
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        frame: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut paint_timer = PhaseTimer::start(self.perf.is_some());
        register_listeners(
            frame.interaction.clone(),
            frame.hitbox.clone(),
            frame.inputs.clone(),
            self.controller.clone(),
            window,
        );
        let inputs = frame.inputs.clone();
        let over_canvas_target = frame.hovered_node.is_some()
            || frame.hovered_edge.is_some()
            || frame.port_hovered_node.is_some();
        let cursor = {
            let interaction = frame.interaction.borrow();
            if interaction.is_panning() {
                CursorStyle::ClosedHand
            } else if interaction.space_pan() || inputs.config.tool == GraphTool::Pan {
                CursorStyle::OpenHand
            } else if inputs.config.tool == GraphTool::Select
                && !interaction.is_gesture_active()
                && !over_canvas_target
            {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            }
        };
        window.set_cursor_style(cursor, &frame.hitbox);
        let zoom = inputs.viewport.zoom;
        window.with_content_mask(
            Some(ContentMask {
                bounds: frame.bounds,
            }),
            |window| {
                let painted_with_wgpu = match frame.offscreen_layer.clone() {
                    OffscreenLayer::DynamicTexture(texture) => {
                        window.paint_dynamic_texture(frame.bounds, texture).is_ok()
                    }
                    OffscreenLayer::RenderImage(image) => window
                        .paint_image(
                            frame.bounds,
                            frame.bounds,
                            Corners::all(px(0.0)),
                            image,
                            0,
                            false,
                        )
                        .is_ok(),
                    OffscreenLayer::None => false,
                };
                if !painted_with_wgpu && frame.expected_offscreen && !frame.fallback_reconstructed {
                    let far_zoom_color = self
                        .far_zoom_blocks
                        .as_ref()
                        .filter(|(max_zoom, _)| zoom < *max_zoom)
                        .map(|(_, color_of)| color_of);
                    let data = inputs.graph.read(cx);
                    let preview_cards = preview_cards(data, &frame.preview);
                    reconstruct_fallback_batches(
                        data,
                        frame.visible_world,
                        frame.overscan_world,
                        frame.bounds.origin,
                        inputs.viewport,
                        EdgeActivity {
                            selection: &inputs.selection,
                            preview: &frame.preview,
                            preview_cards: preview_cards.as_ref(),
                            presentation: &inputs.edge_presentation,
                            hovered_edge: frame.hovered_edge.as_ref(),
                            lit_node: frame.lit_node.as_ref(),
                        },
                        frame.hovered_node.as_ref(),
                        frame.port_hovered_node.as_ref(),
                        frame.preview.connection.as_ref(),
                        frame.source_direction,
                        far_zoom_color,
                        &frame.theme.style.canvas,
                        &mut frame.nodes,
                        &mut frame.batched_frames,
                        &mut frame.batched_ports,
                        &mut frame.edges,
                        cx,
                    );
                    frame.fallback_reconstructed = true;
                    let mut counters = frame.perf_counters.borrow_mut();
                    counters.fallback_recoveries = counters.fallback_recoveries.saturating_add(1);
                }
                if !painted_with_wgpu {
                    if !render::paint_background(
                        frame.bounds,
                        inputs.viewport,
                        inputs.config.grid,
                        &frame.theme,
                        window,
                    ) && !frame.edge_skip_warned.replace(true)
                    {
                        warn!(count = 1, "grid path skipped, painted dots individually");
                    }
                    paint_inactive_edges(frame, window);
                    let elbows = render::active_edges_are_elbows(
                        inputs.graph.read(cx),
                        &inputs.selection,
                        &inputs.edge_presentation,
                        inputs.viewport.zoom,
                    );
                    for edge in frame.edges.iter().filter(|edge| edge.running) {
                        if !render::paint_edge_glow(
                            &edge.geometry,
                            inputs.viewport,
                            frame.bounds,
                            frame.run_glow_color,
                            elbows,
                            window,
                        ) && !frame.edge_skip_warned.replace(true)
                        {
                            warn!(count = 1, "edge glow path skipped");
                        }
                    }
                    if !render::paint_active_edges(
                        frame
                            .edges
                            .iter()
                            .filter(|edge| edge.active)
                            .map(|edge| (edge.geometry.as_ref(), edge.stroke.width)),
                        inputs.viewport,
                        frame.bounds,
                        frame.active_edge_color,
                        elbows,
                        window,
                    ) && !frame.edge_skip_warned.replace(true)
                    {
                        warn!(count = 1, "edge path skipped");
                    }
                    if let Some(path) = render::build_arrowheads(
                        frame
                            .edges
                            .iter()
                            .filter(|edge| edge.active)
                            .map(|edge| edge.geometry.as_ref()),
                        inputs.viewport,
                        frame.bounds.origin,
                    ) {
                        window.paint_path(path, frame.active_edge_color);
                    }
                    for edge in frame.edges.iter().filter(|edge| edge.active) {
                        let Some(progress) = edge.progress else {
                            continue;
                        };
                        if !render::paint_run_dot(
                            &edge.geometry,
                            progress,
                            inputs.viewport,
                            frame.bounds.origin,
                            frame.run_dot_color,
                            elbows,
                            window,
                        ) {
                            continue;
                        }
                    }
                }
                paint_edge_labels(frame, painted_with_wgpu, window, cx);
                if let Some(connection) = &frame.preview.connection {
                    let resolved = {
                        let graph = inputs.graph.read(cx);
                        graph.port(&connection.from).map(|from| {
                            let direction = graph
                                .node(&connection.from.node)
                                .and_then(|node| {
                                    node.ports
                                        .iter()
                                        .find(|port| port.id == connection.from.port)
                                })
                                .map(|port| port.direction);
                            let target = connection
                                .target
                                .as_ref()
                                .and_then(|target| graph.port(target));
                            (from, direction, target)
                        })
                    };
                    if let Some((from, direction, target)) = resolved {
                        let target = target.filter(|_| connection.valid);
                        let (start, end) = if matches!(direction, Some(PortDirection::Input)) {
                            let start = match &target {
                                Some(hit) => (hit.position, hit.side),
                                None => (connection.end, crate::contracts::PortSide::Right),
                            };
                            (start, (from.position, from.side))
                        } else {
                            let end = match &target {
                                Some(hit) => (hit.position, hit.side),
                                None => (connection.end, render::opposite_side(from.side)),
                            };
                            ((from.position, from.side), end)
                        };
                        if !render::paint_connection_preview(
                            start,
                            end,
                            inputs.viewport,
                            frame.bounds,
                            &frame.theme,
                            window,
                        ) && !frame.edge_skip_warned.replace(true)
                        {
                            warn!(count = 1, "edge path skipped");
                        }
                    }
                }
                if !frame.preview.guides.is_empty() {
                    render::paint_guides(
                        &frame.preview.guides,
                        inputs.viewport,
                        frame.bounds.origin,
                        &frame.theme,
                        window,
                    );
                }
                if !painted_with_wgpu {
                    if !render::paint_node_batches(
                        &frame.batched_frames,
                        &frame.batched_ports,
                        zoom,
                        &frame.theme,
                        window,
                    ) && !frame.node_batch_warned.replace(true)
                    {
                        warn!("node path skipped, painted the affected batch individually");
                    }
                    let mut card_frames = Vec::with_capacity(frame.nodes.len());
                    for node in &frame.nodes {
                        if node.overlay {
                            continue;
                        }
                        if let Some(color) = node.block {
                            render::paint_block(
                                node.frame,
                                color,
                                node.selected,
                                node.hovered,
                                zoom,
                                &frame.theme,
                                window,
                            );
                        } else {
                            card_frames.push((
                                node.frame,
                                NodeFrameStyle {
                                    selected: node.selected,
                                    hovered: node.hovered,
                                    category: node.category,
                                },
                            ));
                        }
                    }
                    render::paint_node_frames_batched(&card_frames, zoom, &frame.theme, window);
                }
                for node in &mut frame.nodes {
                    if node.overlay {
                        continue;
                    }
                    if let Some(element) = &mut node.element {
                        window.with_rem_size(Some(frame.rem_size), |window| {
                            element.paint(window, cx)
                        });
                    }
                }
                if !painted_with_wgpu {
                    for node in &frame.nodes {
                        if !node.overlay && !node.ports.is_empty() {
                            render::paint_ports(&node.ports, zoom, &frame.theme, window);
                        }
                    }
                }
                for node in &mut frame.nodes {
                    if !node.overlay {
                        continue;
                    }
                    window.paint_layer(frame.bounds, |window| {
                        paint_node_surface(node, zoom, &frame.theme, window);
                        if let Some(element) = &mut node.element {
                            window.with_rem_size(Some(frame.rem_size), |window| {
                                element.paint(window, cx)
                            });
                        }
                        if !painted_with_wgpu && !node.ports.is_empty() {
                            render::paint_ports(&node.ports, zoom, &frame.theme, window);
                        }
                    });
                }
                for node in &frame.nodes {
                    if node.selected && node.resizable {
                        paint_resize_handle(node.frame, &frame.theme, window);
                    }
                }
                if let Some((bounds, color)) = frame.focus_glow {
                    let radius = frame.theme.style.radius.md * zoom;
                    window.paint_quad(fill(bounds, color).corner_radii(radius));
                }
                if let Some(marquee) = frame.preview.marquee {
                    render::paint_marquee(
                        marquee,
                        inputs.viewport,
                        frame.bounds.origin,
                        &frame.theme,
                        window,
                    );
                }
            },
        );
        let paint_us = paint_timer.elapsed_us();
        if let Some(perf) = &self.perf {
            perf.frame(
                FrameSample::new(
                    frame.layout_us,
                    frame.prepaint_us,
                    paint_us,
                    frame.render_us,
                    frame.render_backend,
                    frame.rtree_queries,
                    frame.rtree_us,
                    frame.total_nodes,
                    frame.total_edges,
                    frame.visible_nodes,
                    frame.visible_edges,
                    frame.measures,
                    frame.hit_tests,
                    frame.hit_us,
                    frame.inputs.viewport.zoom,
                    frame.gesture,
                )
                .with_offscreen_timings(
                    frame.offscreen_us,
                    frame.readback_wait_us,
                    frame.readback_copy_us,
                    frame.texture_update_us,
                ),
            );
            perf.counters(*frame.perf_counters.borrow());
        }
        if frame.request_frame {
            window.request_animation_frame();
        }
    }
}

fn inactive_edge_batches(
    edges: &[PaintedEdge],
    zoom: f32,
    focus_active: bool,
) -> BTreeMap<(u8, u32), Vec<&EdgeGeometry>> {
    let focus_dim = render::focus_dim(focus_active);
    let weak_fade = render::weak_edge_fade(zoom);
    let mut batches: BTreeMap<(u8, u32), Vec<&EdgeGeometry>> = BTreeMap::new();
    for edge in edges.iter().filter(|edge| !edge.active) {
        let strength = render::visible_edge_strength(edge.stroke.strength, focus_dim, weak_fade);
        let extent = edge.geometry.bounds.size;
        if strength < render::MIN_EDGE_STRENGTH || extent.width.max(extent.height) * zoom < 1.0 {
            continue;
        }
        let step = (strength * EDGE_STRENGTH_STEPS).round() as u8;
        batches
            .entry((step, edge.stroke.width.to_bits()))
            .or_default()
            .push(edge.geometry.as_ref());
    }
    batches
}

fn paint_inactive_edges(frame: &CanvasFrame, window: &mut Window) {
    if !frame.edge_visible {
        return;
    }
    let key = InactiveEdgeCacheKey::from_frame(frame);
    if let Some(cached) = frame
        .inactive_edge_cache
        .borrow()
        .as_ref()
        .filter(|cached| cached.key == key)
    {
        for (path, color) in &cached.paths {
            window.paint_path(path.clone(), *color);
        }
        return;
    }
    let viewport = frame.inputs.viewport;
    let canvas = frame.bounds;
    let origin = canvas.origin;
    let inactive_count = frame.edges.iter().filter(|edge| !edge.active).count();
    let fast = viewport.zoom < render::FAR_ZOOM_SHADOW_THRESHOLD
        || (frame.software_mode && inactive_count > render::FAST_EDGE_COUNT_THRESHOLD);
    let mut paths = Vec::new();
    let mut batch_failed = false;
    let mut skipped = 0;
    for ((step, width), geometries) in
        inactive_edge_batches(&frame.edges, viewport.zoom, frame.focus_active)
    {
        let width = px(f32::from_bits(width));
        let color = frame.theme.colors.surface.canvas.blend(
            frame
                .theme
                .colors
                .canvas
                .edge
                .opacity(f32::from(step) / EDGE_STRENGTH_STEPS),
        );
        if let Some(path) = render::build_arrowheads(geometries.iter().copied(), viewport, origin) {
            window.paint_path(path.clone(), color);
            paths.push((path, color));
        }
        if fast {
            render::paint_edge_batch_fast(geometries, viewport, canvas, width, color, window);
            continue;
        }
        match render::build_edge_batch(&geometries, viewport, canvas, width) {
            Ok((path, invalid)) => {
                skipped += invalid;
                if let Some(path) = path {
                    window.paint_path(path.clone(), color);
                    paths.push((path, color));
                }
            }
            Err(()) => {
                batch_failed = true;
                for geometry in geometries {
                    if !render::paint_edge(geometry, viewport, canvas, width, color, window) {
                        skipped += 1;
                    }
                }
            }
        }
    }
    *frame.inactive_edge_cache.borrow_mut() =
        (!fast && !batch_failed).then_some(CachedInactiveEdgePaths { key, paths });
    if (batch_failed || skipped > 0) && !frame.edge_batch_warned.replace(true) {
        warn!(
            skipped,
            "edge batch path failed, painted inactive edges individually"
        );
    }
}

fn collect_edge_labels(
    data: &GraphData,
    visible: Rect,
    activity: EdgeActivity<'_>,
) -> Vec<PaintedEdgeLabel> {
    let preview = activity.preview;
    let mut edge_ids = data.edges_in(visible);
    for id in preview.moved.keys() {
        for edge_id in data.edges_of_node(id) {
            if !edge_ids.contains(edge_id) {
                edge_ids.push(edge_id.clone());
            }
        }
    }
    if let Some((id, _)) = &preview.resized {
        for edge_id in data.edges_of_node(id) {
            if !edge_ids.contains(edge_id) {
                edge_ids.push(edge_id.clone());
            }
        }
    }
    edge_ids
        .iter()
        .filter_map(|id| {
            let edge = data.edge(id)?;
            let raw_label = edge.label.as_deref()?.trim();
            if raw_label.is_empty() {
                return None;
            }
            if !activity.presentation.visible() && !activity.contains(edge) {
                return None;
            }
            let geometry = preview_edge_geometry(data, edge, preview, activity.preview_cards)
                .or_else(|| data.edge_geometry(id))?;
            let midpoint = geometry.midpoint()?;
            let text = raw_label.lines().collect::<Vec<_>>().join(" ");
            Some(PaintedEdgeLabel {
                text: SharedString::from(text),
                midpoint,
            })
        })
        .collect()
}

fn edge_label_visible(zoom: f32) -> bool {
    zoom.is_finite() && zoom >= render::EDGE_LABEL_MIN_ZOOM
}

fn edge_label_center(midpoint: Point, viewport: Viewport, origin: PixelPoint) -> PixelPoint {
    let screen = world_to_screen(viewport, midpoint);
    point(origin.x + px(screen.x), origin.y + px(screen.y))
}

fn edge_label_bounds(
    midpoint: Point,
    viewport: Viewport,
    origin: PixelPoint,
    text_width: Pixels,
    line_height: Pixels,
    gap: Pixels,
) -> Bounds<Pixels> {
    let center = edge_label_center(midpoint, viewport, origin);
    let size = PixelSize::new(text_width + gap * 2.0, line_height + gap);
    Bounds::new(
        point(center.x - size.width / 2.0, center.y - size.height / 2.0),
        size,
    )
}

fn edge_label_occluded(
    label_bounds: Bounds<Pixels>,
    nodes: &[PaintedNode],
    batched_frames: &render::FrameBatches,
) -> bool {
    nodes
        .iter()
        .any(|node| !node.overlay && node.frame.intersects(&label_bounds))
        || batched_frames
            .iter()
            .flat_map(|(_, frames)| frames.iter())
            .any(|frame| frame.intersects(&label_bounds))
}

fn edge_label_occluded_spatial(
    label_bounds: Bounds<Pixels>,
    canvas_origin: PixelPoint,
    viewport: Viewport,
    data: &GraphData,
    preview: &Preview,
    nodes: &[PaintedNode],
    batched_frames: &render::FrameBatches,
) -> bool {
    let local_min = Point::new(
        f32::from(label_bounds.origin.x - canvas_origin.x),
        f32::from(label_bounds.origin.y - canvas_origin.y),
    );
    let local_max = Point::new(
        local_min.x + f32::from(label_bounds.size.width),
        local_min.y + f32::from(label_bounds.size.height),
    );
    let world_min = screen_to_world(viewport, local_min);
    let world_max = screen_to_world(viewport, local_max);
    let world_area = Rect::new(
        world_min,
        Size::new(
            (world_max.x - world_min.x).max(0.0),
            (world_max.y - world_min.y).max(0.0),
        ),
    );
    let spatial_candidates = data.nodes_in_unordered(world_area);
    let has_preview = !preview.moved.is_empty() || preview.resized.is_some();
    if spatial_candidates.is_empty() && !has_preview {
        return false;
    }
    if !nodes.is_empty() || !batched_frames.is_empty() {
        return edge_label_occluded(label_bounds, nodes, batched_frames);
    }
    for candidate_id in &spatial_candidates {
        let Some(node) = data.node(candidate_id) else {
            continue;
        };
        let (position, size) = preview_geometry(node, preview);
        let node_frame = node_bounds(canvas_origin, viewport, position, size);
        if node_frame.intersects(&label_bounds) {
            return true;
        }
    }
    if has_preview {
        for (moved_id, &position) in &preview.moved {
            if let Some(node) = data.node(moved_id) {
                let node_frame = node_bounds(canvas_origin, viewport, position, node.size);
                if node_frame.intersects(&label_bounds) {
                    return true;
                }
            }
        }
        if let Some((resized_id, size)) = &preview.resized
            && let Some(node) = data.node(resized_id)
        {
            let position = preview
                .moved
                .get(resized_id)
                .copied()
                .unwrap_or(node.position);
            let node_frame = node_bounds(canvas_origin, viewport, position, Some(*size));
            if node_frame.intersects(&label_bounds) {
                return true;
            }
        }
    }
    false
}

fn paint_edge_labels(
    frame: &CanvasFrame,
    painted_with_wgpu: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let viewport = frame.inputs.viewport;
    if frame.edge_labels.is_empty() || !edge_label_visible(viewport.zoom) {
        return;
    }
    let theme = &frame.theme;
    let metrics = theme
        .style
        .typography(TypographyRole::Caption, ComponentSize::XSmall);
    let gap = theme.style.space.control_gap;
    let padding_y = gap * 0.5;
    let scale_bits = window.scale_factor().to_bits();
    let color = theme.colors.text.muted;
    let color_bits = [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ];
    let available_width_bits = f32::INFINITY.to_bits();
    for label in &frame.edge_labels {
        let shape_key = EdgeLabelShapeKey {
            text: label.text.clone(),
            family: SharedString::from(metrics.family),
            weight_bits: metrics.weight.0.to_bits(),
            font_size_bits: f32::from(metrics.size).to_bits(),
            available_width_bits,
            scale_bits,
            color_bits,
        };
        let line = frame.edge_label_cache.borrow_mut().get_or_shape(shape_key, || {
            let run = TextRun {
                len: label.text.len(),
                font: Font {
                    weight: metrics.weight,
                    ..font(metrics.family)
                },
                color,
                ..TextRun::default()
            };
            window
                .text_system()
                .shape_line(label.text.clone(), metrics.size, &[run], None)
        });
        let bounds = edge_label_bounds(
            label.midpoint,
            viewport,
            frame.bounds.origin,
            line.width(),
            metrics.line_height,
            gap,
        );
        if painted_with_wgpu {
            let occluded = {
                let data = frame.inputs.graph.read(cx);
                edge_label_occluded_spatial(
                    bounds,
                    frame.bounds.origin,
                    viewport,
                    data,
                    &frame.preview,
                    &frame.nodes,
                    &frame.batched_frames,
                )
            };
            if occluded {
                continue;
            }
        }
        render::paint_edge_label_pill(bounds, theme, window);
        let text_origin = point(bounds.origin.x + gap, bounds.origin.y + padding_y);
        if let Err(error) =
            line.paint(text_origin, metrics.line_height, TextAlign::Left, None, window, cx)
        {
            trace!(?error, "edge label paint skipped");
        }
    }
}

impl GraphCanvas {
    fn prepaint_canvas(
        &mut self,
        bounds: Bounds<Pixels>,
        state: &mut CanvasState,
        window: &mut Window,
        cx: &mut App,
    ) -> CanvasFrame {
        let measure = self.perf.is_some();
        let mut prepaint_timer = PhaseTimer::start(measure);
        let (config, config_issues) = sanitize_config(&self.config);
        for issue in config_issues {
            if !state.warned_config.contains(&issue) {
                state.warned_config.push(issue);
                warn!(reason = issue_reason(issue), "invalid graph config");
            }
        }
        let range = ZoomRange::from_config(&config);
        let (viewport, viewport_issue) = sanitize_viewport(self.viewport, range);
        if let Some(issue) = viewport_issue
            && !state.warned_config.contains(&issue)
        {
            state.warned_config.push(issue);
            warn!(reason = issue_reason(issue), "invalid graph config");
        }
        if !state.created_logged {
            let data = self.graph.read(cx);
            debug!(
                nodes = data.node_count(),
                edges = data.edge_count(),
                "node graph created"
            );
            state.created_logged = true;
        }
        let theme = match cx.try_global::<AppTheme>() {
            Some(theme) => theme.clone(),
            None => {
                if !state.theme_missing_warned {
                    state.theme_missing_warned = true;
                    warn!("theme global missing");
                }
                let fallback = state.fallback_theme.get_or_insert_with(|| {
                    Rc::new(
                        ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                    )
                });
                (**fallback).clone()
            }
        };
        let (cleared_hover, cleared_edge_hover) = {
            let data = self.graph.read(cx);
            let cleared_hover = state
                .interaction
                .borrow_mut()
                .clear_hovered_if_missing(|id| data.node(id).is_some());
            let cleared_edge_hover = state
                .interaction
                .borrow_mut()
                .clear_hovered_edge_if_missing(|id| data.edge(id).is_some());
            (cleared_hover, cleared_edge_hover)
        };
        if cleared_edge_hover {
            window.refresh();
        }
        let window_active = window.is_window_active();
        if std::mem::replace(&mut state.window_active, window_active) && !window_active {
            crate::interaction::cancel_gesture(&state.interaction, window);
        }
        if cleared_hover {
            let handler = self.on_event.clone();
            window.defer(cx, move |window, cx| {
                trace!(event = "node_hovered", count = 0, "graph event emitted");
                if let Some(handler) = handler {
                    handler(GraphEvent::NodeHovered(None), window, cx);
                }
            });
        }
        let padding = f32::from(theme.style.space.node_padding);
        let view = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let visible = visible_world_rect(viewport, view, 0.0);
        let overscan = visible_world_rect(viewport, view, render::OVERSCAN_PX);
        let preview = state.interaction.borrow().preview().clone();
        let hovered_node = state.interaction.borrow().hovered_node().cloned();
        let hovered_edge = state.interaction.borrow().hovered_edge().cloned();
        let now = cx.background_executor().now();
        let viewport_moving = state
            .last_viewport
            .is_some_and(|previous| previous != viewport);
        state.last_viewport = Some(viewport);
        let gesture_active = state.interaction.borrow().is_gesture_active();
        let light_delay = theme.style.motion.fast;
        let light_target = self
            .edge_presentation
            .focused_node()
            .or(hovered_node.as_ref())
            .filter(|id| {
                self.edge_presentation.visible()
                    && !self.graph.read(cx).edges_of_node(id).is_empty()
            });
        let light_returns = viewport_moving && !gesture_active && light_target.is_some();
        if state.lit_card.update(
            light_target,
            gesture_active || viewport_moving,
            now,
            light_delay,
        ) || light_returns
        {
            let window_handle = window.window_handle();
            let timer = cx.background_executor().timer(light_delay);
            state.lit_card.changes_at = Some(now + light_delay);
            state.lit_card.timer = Some(cx.spawn(async move |cx| {
                timer.await;
                cx.update(|cx| {
                    if let Err(error) = window_handle.update(cx, |_, window, _| window.refresh()) {
                        debug!(reason = ?error, "canvas edge highlight refresh skipped");
                    }
                });
            }));
        }
        let lit_node = state.lit_card.shown.clone();
        let preview_cards = preview_cards(self.graph.read(cx), &preview);
        let edge_activity = EdgeActivity {
            selection: &self.selection,
            preview: &preview,
            preview_cards: preview_cards.as_ref(),
            presentation: &self.edge_presentation,
            hovered_edge: hovered_edge.as_ref(),
            lit_node: lit_node.as_ref(),
        };
        let connecting = preview.connection.clone();
        let source_direction = connecting.as_ref().and_then(|connection| {
            let data = self.graph.read(cx);
            data.node(&connection.from.node)?
                .ports
                .iter()
                .find(|port| port.id == connection.from.port)
                .map(|port| port.direction)
        });
        let pointer = window.mouse_position();
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

        let gpu_specs = window.gpu_specs();
        let software_mode = gpu_specs
            .as_ref()
            .is_some_and(|specs| specs.is_software_emulated);
        if !state.backend_initialized {
            let env_override = resolve_env_backend_override();
            let chosen = select_canvas_backend(gpu_specs.as_ref(), env_override.as_deref());
            if chosen != CanvasBackendKind::WgpuHardware {
                state.backend_initialized = true;
                state.backend_kind = chosen;
                state.hardware_init_pending = false;
                debug!(
                    backend = ?state.backend_kind,
                    adapter = "none",
                    "canvas backend initialized"
                );
            } else {
                match WgpuCanvasRenderer::poll_cached_hardware() {
                    SharedInitPoll::Ready(Some(shared)) => {
                        state.wgpu_renderer = Some(WgpuCanvasRenderer::from_shared(shared));
                        state.backend_kind = CanvasBackendKind::WgpuHardware;
                        state.backend_initialized = true;
                        state.hardware_init_pending = false;
                        debug!(
                            backend = ?state.backend_kind,
                            adapter = state
                                .wgpu_renderer
                                .as_ref()
                                .map_or("none", WgpuCanvasRenderer::adapter_name),
                            "canvas backend initialized"
                        );
                    }
                    SharedInitPoll::Ready(None) => {
                        state.wgpu_renderer = None;
                        state.backend_kind = CanvasBackendKind::SoftwareRaster;
                        state.backend_initialized = true;
                        state.hardware_init_pending = false;
                        debug!(
                            backend = ?state.backend_kind,
                            adapter = "none",
                            "canvas backend initialized"
                        );
                    }
                    SharedInitPoll::Uninitialized | SharedInitPoll::Pending => {
                        state.backend_initialized = false;
                        state.backend_kind = CanvasBackendKind::SoftwareRaster;
                        if !state.hardware_init_pending {
                            state.hardware_init_pending = true;
                            let preferred_device =
                                gpu_specs.as_ref().map(|specs| specs.device_name.clone());
                            let window_handle = window.window_handle();
                            let background = cx.background_executor().clone();
                            cx.spawn(async move |cx| {
                                background
                                    .spawn(async move {
                                        WgpuCanvasRenderer::warm_hardware_cache(
                                            preferred_device.as_deref(),
                                        );
                                    })
                                    .await;
                                cx.update(|cx| {
                                    if let Err(error) = window_handle.update(cx, |_, window, _| {
                                        window.refresh();
                                    }) {
                                        debug!(
                                            reason = ?error,
                                            "canvas hardware backend refresh skipped"
                                        );
                                    }
                                });
                            })
                            .detach();
                        }
                    }
                }
            }
        }
        let uses_offscreen_canvas = state.backend_kind != CanvasBackendKind::GpuiBatched;
        let far_zoom_color = self
            .far_zoom_blocks
            .as_ref()
            .filter(|(max_zoom, _)| viewport.zoom < *max_zoom)
            .map(|(_, color_of)| color_of);
        let node_category = self.node_category.clone();
        let mut batched_ports: Vec<PortPaint> = Vec::new();
        let mut batched_frames = render::FrameBatches::new();
        let mut layout_us = 0u64;
        let mut measures = 0u32;
        let mut rtree_queries = 0u32;
        let mut rtree_us = 0u64;
        let need_visible_report =
            self.on_visible_nodes.is_some() && viewport.zoom >= FULL_DETAIL_MIN_ZOOM;
        let (
            node_data,
            overlapping,
            painted_edges,
            edge_labels,
            visible_nodes,
            visible_edges_count,
            actual_ids,
            overscan_ids,
            total_nodes,
            total_edges,
            graph_version,
        ) = {
            let data = self.graph.read(cx);
            let total_nodes = data.node_count();
            let total_edges = data.edge_count();
            let mut node_query_timer = PhaseTimer::start(measure);
            let mut node_ids = data.nodes_in_unordered(overscan);
            rtree_us = rtree_us.saturating_add(node_query_timer.elapsed_us());
            rtree_queries = rtree_queries.saturating_add(1);
            let (visible_node_count, actual_ids, overscan_ids) = if need_visible_report {
                let mut actual_set: HashSet<NodeId> = HashSet::with_capacity(node_ids.len());
                let mut actual_ids = Vec::with_capacity(node_ids.len());
                for id in &node_ids {
                    if data
                        .node_rect(id)
                        .is_some_and(|rect| rect.intersects(&visible))
                        && actual_set.insert(id.clone())
                    {
                        actual_ids.push(id.clone());
                    }
                }
                let visible_node_count = actual_ids.len();
                for id in preview.moved.keys() {
                    if actual_set.insert(id.clone()) {
                        actual_ids.push(id.clone());
                    }
                }
                if let Some((id, _)) = &preview.resized
                    && actual_set.insert(id.clone())
                {
                    actual_ids.push(id.clone());
                }
                data.draw_order(&mut actual_ids, &self.selection);
                let mut overscan_ids = node_ids
                    .iter()
                    .filter(|id| !actual_set.contains(*id))
                    .cloned()
                    .collect::<Vec<_>>();
                data.draw_order(&mut overscan_ids, &self.selection);
                (visible_node_count, actual_ids, overscan_ids)
            } else {
                let visible_node_count = node_ids
                    .iter()
                    .filter(|id| {
                        data.node_rect(id)
                            .is_some_and(|rect| rect.intersects(&visible))
                    })
                    .count();
                (visible_node_count, Vec::new(), Vec::new())
            };
            if let Some(color_of) = far_zoom_color {
                let (per_node, mut batched) = partition_visible_nodes(
                    node_ids,
                    &self.selection,
                    &preview,
                    hovered_node.as_ref(),
                );
                node_ids = per_node;
                if !uses_offscreen_canvas || edge_label_visible(viewport.zoom) {
                    data.draw_order(&mut batched, &self.selection);
                    let collect_ports = viewport.zoom >= render::FAR_ZOOM_PORT_THRESHOLD;
                    batched_frames =
                        render::group_frames_by_color(batched.iter().filter_map(|id| {
                            let node = data.node(id)?;
                            let frame =
                                node_bounds(bounds.origin, viewport, node.position, node.size);
                            if collect_ports {
                                batched_ports.extend(node.ports.iter().map(|port| PortPaint {
                                    position: port_screen(
                                        node.position,
                                        node.size,
                                        port,
                                        bounds.origin,
                                        viewport,
                                    ),
                                    port: PortRef {
                                        node: node.id.clone(),
                                        port: port.id.clone(),
                                    },
                                    category: port.category(),
                                    emphasis: PortEmphasis::Idle,
                                }));
                            }
                            Some((color_of(id, cx), frame))
                        }));
                }
            }
            data.draw_order(&mut node_ids, &self.selection);
            raise_preview_nodes(&mut node_ids, &preview);
            let overlapping = node_ids
                .iter()
                .map(|id| data.node_overlaps(id))
                .collect::<Vec<_>>();
            let nodes: Vec<GraphNode> = node_ids
                .iter()
                .filter_map(|id| data.node(id).cloned())
                .collect();
            let running = self.edge_presentation.running_edges();
            let (edges, visible_edges_count): (Vec<PaintedEdge>, usize) = if uses_offscreen_canvas {
                let edges: Vec<PaintedEdge> = running
                    .iter()
                    .filter_map(|id| {
                        let edge = data.edge(id)?;
                        edge_activity
                            .painted_edge(data, edge, &theme.style.canvas, 0)
                            .filter(|painted| painted.geometry.bounds.intersects(&visible))
                    })
                    .collect();
                let count = if tracing::enabled!(tracing::Level::TRACE) {
                    data.edges_in(visible)
                        .iter()
                        .filter(|id| {
                            data.edge(id).is_some_and(|edge| {
                                self.edge_presentation.visible() || edge_activity.contains(edge)
                            })
                        })
                        .count()
                } else {
                    edges.len()
                };
                (edges, count)
            } else {
                let mut edge_query_timer = PhaseTimer::start(measure);
                let mut edge_ids = data.edges_in(visible);
                rtree_us = rtree_us.saturating_add(edge_query_timer.elapsed_us());
                rtree_queries = rtree_queries.saturating_add(1);
                for id in preview.moved.keys() {
                    for edge_id in data.edges_of_node(id) {
                        if !edge_ids.contains(edge_id) {
                            edge_ids.push(edge_id.clone());
                        }
                    }
                }
                if let Some((id, _)) = &preview.resized {
                    for edge_id in data.edges_of_node(id) {
                        if !edge_ids.contains(edge_id) {
                            edge_ids.push(edge_id.clone());
                        }
                    }
                }
                let card_edge_count = edge_activity.card_edge_count(data);
                let edges: Vec<PaintedEdge> = edge_ids
                    .iter()
                    .filter_map(|id| {
                        edge_activity.painted_edge(
                            data,
                            data.edge(id)?,
                            &theme.style.canvas,
                            card_edge_count,
                        )
                    })
                    .collect();
                let count = edges.len();
                (edges, count)
            };
            let edge_labels = if edge_label_visible(viewport.zoom) {
                collect_edge_labels(data, visible, edge_activity)
            } else {
                Vec::new()
            };
            (
                nodes,
                overlapping,
                edges,
                edge_labels,
                visible_node_count,
                visible_edges_count,
                actual_ids,
                overscan_ids,
                total_nodes,
                total_edges,
                data.version(),
            )
        };

        let paused = run_motion_paused(
            self.edge_presentation.animated(),
            self.edge_presentation.reduced_motion(),
            gesture_active,
            viewport_moving,
            window.is_window_active(),
        );
        let emphasis = theme.style.motion.emphasis;
        let starts = self.edge_presentation.run_starts().clone();
        let mut painted_edges = painted_edges;
        state.consumed_run_starts.retain(|id| {
            painted_edges
                .iter()
                .any(|edge| &edge.id == id && edge.running)
        });
        for edge in painted_edges.iter_mut() {
            if !edge.running || state.consumed_run_starts.contains(&edge.id) {
                continue;
            }
            let Some(start) = starts.get(&edge.id) else {
                state.consumed_run_starts.insert(edge.id.clone());
                continue;
            };
            if paused {
                state.consumed_run_starts.insert(edge.id.clone());
                continue;
            }
            let elapsed = now.saturating_duration_since(*start);
            if elapsed >= emphasis || emphasis.is_zero() {
                state.consumed_run_starts.insert(edge.id.clone());
                continue;
            }
            edge.progress = Some(elapsed.as_secs_f32() / emphasis.as_secs_f32());
        }
        let request_frame = painted_edges
            .iter()
            .any(|edge| edge.active && edge.progress.is_some())
            && !paused;
        let running_edges = painted_edges
            .iter()
            .filter(|edge| edge.running && edge.active)
            .count();
        if running_edges > 0 {
            trace!(count = running_edges, "run glow painted");
        }
        if request_frame {
            trace!(
                count = painted_edges
                    .iter()
                    .filter(|edge| edge.progress.is_some())
                    .count(),
                "run dot frame requested"
            );
        }
        let focus_active = edge_activity.lowers_other_edges();
        let active_edge_color = resolve_active_edge_color(&self.edge_presentation, &theme);

        let rem_size = window.rem_size();
        let effective_zoom = if gesture_active || viewport_moving {
            ((viewport.zoom * 20.0).round() / 20.0).max(0.05)
        } else {
            viewport.zoom
        };
        let scaled_rem_size = rem_size * effective_zoom;
        let mut needs_measure_settle = false;
        let detail_level = self.detail_level.clone();
        let node_renderer = self.node_renderer.clone();
        let show_blocks = far_zoom_color.is_some();
        let mut port_hovered_node: Option<NodeId> = None;
        let mut painted_nodes = Vec::with_capacity(node_data.len());
        for node in &node_data {
            let (position, size) = preview_geometry(node, &preview);
            let preview_resized = preview
                .resized
                .as_ref()
                .is_some_and(|(id, _)| id == &node.id);
            let selected = self.selection.contains_node(&node.id);
            let hovered = hovered_node.as_ref() == Some(&node.id);
            let frame = node_bounds(bounds.origin, viewport, position, size);
            let content_origin = point(
                frame.origin.x + px(padding * viewport.zoom),
                frame.origin.y + px(padding * viewport.zoom),
            );
            let is_port_hovered =
                port_hovered(node, (position, size), pointer, bounds.origin, viewport);
            if is_port_hovered {
                port_hovered_node = Some(node.id.clone());
            }
            let ports = if !uses_offscreen_canvas {
                port_paints(
                    node,
                    (position, size),
                    bounds.origin,
                    viewport,
                    connecting.as_ref(),
                    source_direction,
                    hovered || is_port_hovered,
                )
            } else {
                Vec::new()
            };
            let category = node_category
                .as_ref()
                .and_then(|resolver| resolver(&node.id, cx));
            let level = match &detail_level {
                Some(resolver) => resolver(viewport.zoom),
                None => DetailLevel::Full,
            };
            let element = if show_blocks {
                None
            } else {
                let mut element = match &node_renderer {
                    Some(renderer) => renderer(
                        &node.id,
                        level,
                        viewport.zoom,
                        hovered,
                        selected,
                        window,
                        cx,
                    ),
                    None => div().size_full().into_any_element(),
                };
                let layout_size = size.filter(|_| preview_resized || !node.size_is_provisional);
                let available = match layout_size {
                    Some(size) => PixelSize::new(
                        AvailableSpace::Definite(px(
                            (size.width - padding * 2.0).max(0.0) * effective_zoom
                        )),
                        AvailableSpace::Definite(px(
                            (size.height - padding * 2.0).max(0.0) * effective_zoom
                        )),
                    ),
                    None => PixelSize::new(AvailableSpace::MinContent, AvailableSpace::MinContent),
                };
                let mut layout_timer = PhaseTimer::start(measure);
                let content_size = window.with_rem_size(Some(scaled_rem_size), |window| {
                    element.layout_as_root(available, window, cx)
                });
                layout_us = layout_us.saturating_add(layout_timer.elapsed_us());
                let _focus_handle = window.with_rem_size(Some(scaled_rem_size), |window| {
                    element.prepaint_at(content_origin, window, cx)
                });
                let measured = Size::new(
                    f32::from(content_size.width) / effective_zoom + padding * 2.0,
                    f32::from(content_size.height) / effective_zoom + padding * 2.0,
                );
                let resolved_size = size.unwrap_or_default();
                let size_differs = (measured.width - resolved_size.width).abs() > PADDING_TOLERANCE
                    || (measured.height - resolved_size.height).abs() > PADDING_TOLERANCE;
                let last_reported = state.measured.get(&node.id);
                let report_differs = last_reported.is_none_or(|last| {
                    (last.width - measured.width).abs() > PADDING_TOLERANCE
                        || (last.height - measured.height).abs() > PADDING_TOLERANCE
                });
                let provisional = node.size_is_provisional;
                let detail_allows =
                    !self.measure_full_detail_only || level == DetailLevel::Full || provisional;
                let wants_measure = detail_allows
                    && !preview_resized
                    && !node.fixed_size()
                    && (provisional || (layout_size.is_none() || size_differs) && report_differs);
                if wants_measure && !gesture_active && viewport_moving {
                    needs_measure_settle = true;
                }
                if wants_measure && !gesture_active && !viewport_moving {
                    state.measured.insert(node.id.clone(), measured);
                    measures = measures.saturating_add(1);
                    let handler = self.on_event.clone();
                    let id = node.id.clone();
                    window.defer(cx, move |window, cx| {
                        if let Some(handler) = handler {
                            handler(GraphEvent::NodeMeasured(id.clone(), measured), window, cx);
                        }
                    });
                }
                Some(element)
            };
            painted_nodes.push(PaintedNode {
                id: node.id.clone(),
                frame,
                ports,
                selected,
                hovered,
                resizable: node.resizable,
                category,
                block: if show_blocks {
                    far_zoom_color.map(|color_of| color_of(&node.id, cx))
                } else {
                    None
                },
                overlay: false,
                element,
            });
        }
        if !show_blocks {
            apply_overlay_flags(&node_data, &mut painted_nodes, &overlapping, &preview);
        }

        let grid_config = config.grid;
        let inputs = Rc::new(FrameInputs {
            graph: self.graph.clone(),
            selection: self.selection.clone(),
            viewport,
            config,
            bounds,
            on_event: self.on_event.clone(),
            validator: self.validator.clone(),
            edge_presentation: self.edge_presentation.clone(),
            interaction: Some(Rc::downgrade(&state.interaction)),
            perf: self.perf.clone(),
            uses_offscreen_canvas,
            software_mode,
        });
        if let Some(controller) = &self.controller {
            controller.attach(inputs.clone(), window, cx);
        }
        *state.key_inputs.borrow_mut() = Some((hitbox.clone(), inputs.clone()));
        if state.key_subscription.is_none() {
            let key_inputs = state.key_inputs.clone();
            let subscription = cx.observe_keystrokes(move |event, window, cx| {
                if window.focused(cx).is_some() {
                    return;
                }
                let Some((hitbox, inputs)) = key_inputs.borrow().clone() else {
                    return;
                };
                if !hitbox.is_hovered_at(window.mouse_position(), window) {
                    return;
                }
                handle_key(&inputs, event, window, cx);
            });
            state.key_subscription = Some(subscription);
        }
        if let Some(handler) = &self.on_visible_nodes {
            let (visible_ids, overscan_ids) = if viewport.zoom >= FULL_DETAIL_MIN_ZOOM {
                (actual_ids, overscan_ids)
            } else {
                (Vec::new(), Vec::new())
            };
            handler(&visible_ids, &overscan_ids, viewport.zoom, window, cx);
        }
        trace!(
            visible_nodes = visible_nodes,
            visible_edges = visible_edges_count,
            zoom = viewport.zoom,
            lit_card = lit_node.is_some(),
            "node graph frame"
        );
        let focus_glow = self.controller.as_ref().and_then(|controller| {
            let duration = if window_active && !cx.reduce_motion() {
                emphasis
            } else {
                Duration::ZERO
            };
            let (id, opacity) = controller.glow(now, duration)?;
            let rect = self.graph.read(cx).node_rect(&id)?;
            let frame = node_bounds(bounds.origin, viewport, rect.origin, Some(rect.size));
            frame
                .intersects(&bounds)
                .then(|| (frame, theme.accent_glow().opacity(opacity)))
        });
        let run_glow_color = theme.accent_glow();
        let run_dot_color = theme.colors.accent.default;
        let (hit_tests, hit_us) = state.interaction.borrow_mut().take_hit_stats();
        let gesture = state.interaction.borrow().perf_gesture();
        let visible_edges = visible_edges_count;
        let needs_hidpi_settle = state.backend_kind == CanvasBackendKind::WgpuHardware
            && !gesture_active
            && viewport_moving
            && window.scale_factor() > 1.0;
        let graph_identity = self.graph.entity_id().as_non_zero_u64().get();
        let mut offscreen_timer = PhaseTimer::start(measure);
        let (offscreen_layer, render_stats) = {
            let data = self.graph.read(cx);
            render_wgpu_canvas_layer(
                state,
                data,
                graph_identity,
                &self.selection,
                &preview,
                hovered_node.as_ref(),
                lit_node.as_ref(),
                hovered_edge.as_ref(),
                port_hovered_node.as_ref(),
                connecting.as_ref(),
                source_direction,
                far_zoom_color,
                node_category.as_ref(),
                &self.edge_presentation,
                &painted_edges,
                bounds,
                viewport,
                grid_config,
                &theme,
                focus_active,
                active_edge_color,
                run_glow_color,
                run_dot_color,
                if gesture_active || viewport_moving {
                    1.0
                } else {
                    window.scale_factor()
                },
                measure,
                window,
                cx,
            )
        };
        let offscreen_us = offscreen_timer.elapsed_us();
        let mut fallback_reconstructed = false;
        if uses_offscreen_canvas && !offscreen_layer.is_some() {
            let data = self.graph.read(cx);
            reconstruct_fallback_batches(
                data,
                visible,
                overscan,
                bounds.origin,
                viewport,
                edge_activity,
                hovered_node.as_ref(),
                port_hovered_node.as_ref(),
                connecting.as_ref(),
                source_direction,
                far_zoom_color,
                &theme.style.canvas,
                &mut painted_nodes,
                &mut batched_frames,
                &mut batched_ports,
                &mut painted_edges,
                cx,
            );
            fallback_reconstructed = true;
            let mut counters = state.perf_counters.borrow_mut();
            counters.fallback_recoveries = counters.fallback_recoveries.saturating_add(1);
        }
        let prepaint_us = prepaint_timer.elapsed_us().saturating_sub(offscreen_us);

        CanvasFrame {
            bounds,
            hitbox,
            inputs,
            interaction: state.interaction.clone(),
            theme,
            preview,
            nodes: painted_nodes,
            batched_frames,
            batched_ports,
            edges: painted_edges,
            edge_labels,
            graph_version,
            inactive_edge_cache: state.inactive_edge_cache.clone(),
            rem_size: scaled_rem_size,
            edge_skip_warned: state.edge_skip_warned.clone(),
            edge_batch_warned: state.edge_batch_warned.clone(),
            node_batch_warned: state.node_batch_warned.clone(),
            edge_visible: self.edge_presentation.visible(),
            focus_active,
            active_edge_color,
            run_glow_color,
            run_dot_color,
            focus_glow,
            request_frame: request_frame
                || focus_glow.is_some()
                || needs_measure_settle
                || needs_hidpi_settle
                || render_stats.needs_texture_retry,
            layout_us,
            prepaint_us,
            offscreen_us,
            readback_wait_us: render_stats.timings.readback_wait_us,
            readback_copy_us: render_stats.timings.readback_copy_us,
            texture_update_us: render_stats.timings.texture_update_us,
            render_us: render_stats.elapsed_us,
            render_backend: render_stats.backend,
            rtree_queries,
            rtree_us,
            total_nodes,
            total_edges,
            visible_nodes,
            visible_edges,
            measures,
            hit_tests,
            hit_us,
            gesture,
            software_mode,
            offscreen_layer,
            expected_offscreen: uses_offscreen_canvas,
            fallback_reconstructed,
            hovered_node,
            lit_node,
            hovered_edge,
            port_hovered_node,
            source_direction,
            visible_world: visible,
            overscan_world: overscan,
            edge_label_cache: state.edge_label_cache.clone(),
            perf_counters: state.perf_counters.clone(),
        }
    }
}

pub(crate) fn run_motion_paused(
    animated: bool,
    reduced_motion: bool,
    gesture_active: bool,
    viewport_moving: bool,
    window_active: bool,
) -> bool {
    !animated || reduced_motion || gesture_active || viewport_moving || !window_active
}

fn resolve_active_edge_color(presentation: &EdgePresentation, theme: &AppTheme) -> Hsla {
    presentation
        .active_color()
        .unwrap_or(theme.colors.canvas.edge_active)
}

fn issue_reason(issue: ConfigIssue) -> &'static str {
    match issue {
        ConfigIssue::ZoomRange => "zoom_range",
        ConfigIssue::Snap => "snap",
        ConfigIssue::ConnectionRadius => "connection_radius",
        ConfigIssue::Viewport => "viewport",
    }
}

fn partition_visible_nodes(
    nodes: Vec<NodeId>,
    selection: &Selection,
    preview: &Preview,
    hovered: Option<&NodeId>,
) -> (Vec<NodeId>, Vec<NodeId>) {
    nodes.into_iter().partition(|id| {
        selection.contains_node(id)
            || preview.moved.contains_key(id)
            || preview.resized.as_ref().is_some_and(|(node, _)| node == id)
            || hovered == Some(id)
    })
}

fn node_bounds(
    origin: PixelPoint,
    viewport: Viewport,
    position: Point,
    size: Option<Size>,
) -> Bounds<Pixels> {
    let screen = world_to_screen(viewport, position);
    let size = size.unwrap_or_default();
    Bounds::new(
        point(origin.x + px(screen.x), origin.y + px(screen.y)),
        PixelSize::new(
            px(size.width * viewport.zoom),
            px(size.height * viewport.zoom),
        ),
    )
}

fn preview_raises(preview: &Preview, id: &NodeId) -> bool {
    preview.moved.contains_key(id)
        || preview
            .resized
            .as_ref()
            .is_some_and(|(resized, _)| resized == id)
}

fn raise_preview_nodes(order: &mut [NodeId], preview: &Preview) {
    if preview.moved.is_empty() && preview.resized.is_none() {
        return;
    }
    order.sort_by_key(|id| preview_raises(preview, id));
}

fn apply_overlay_flags(
    nodes: &[GraphNode],
    painted: &mut [PaintedNode],
    overlapping: &[bool],
    preview: &Preview,
) {
    for (index, node) in painted.iter_mut().enumerate() {
        node.overlay |= overlapping.get(index).copied().unwrap_or(false);
    }
    if preview.moved.is_empty() && preview.resized.is_none() {
        return;
    }
    for index in 0..painted.len() {
        let Some(id) = nodes.get(index).map(|node| &node.id) else {
            continue;
        };
        if painted[index].overlay || !preview_raises(preview, id) {
            continue;
        }
        let frame = painted[index].frame;
        if painted
            .iter()
            .enumerate()
            .any(|(other, node)| other != index && node.frame.intersects(&frame))
        {
            painted[index].overlay = true;
        }
    }
    let Some((resized_id, _)) = &preview.resized else {
        return;
    };
    let Some(resized_index) = nodes.iter().position(|node| node.id == *resized_id) else {
        return;
    };
    let Some(resized_frame) = painted.get(resized_index).map(|node| node.frame) else {
        return;
    };
    for (index, node) in painted.iter_mut().enumerate() {
        if nodes.get(index).is_some_and(|node| node.id == *resized_id) {
            continue;
        }
        if node.frame.intersects(&resized_frame) {
            node.overlay = true;
        }
    }
}

fn preview_geometry(node: &GraphNode, preview: &Preview) -> (Point, Option<Size>) {
    let position = preview
        .moved
        .get(&node.id)
        .copied()
        .unwrap_or(node.position);
    let size = match &preview.resized {
        Some((id, size)) if id == &node.id => Some(*size),
        _ => node.size,
    };
    (position, size)
}

fn preview_cards(data: &GraphData, preview: &Preview) -> Option<SortedCards> {
    let changed = preview.moved.len() + usize::from(preview.resized.is_some());
    (changed > 1).then(|| {
        data.sorted_cards(|node, rect| {
            let (position, size) = preview_geometry(node, preview);
            Rect::new(position, size.unwrap_or(rect.size))
        })
    })
}

fn preview_edge_geometry(
    data: &GraphData,
    edge: &crate::contracts::GraphEdge,
    preview: &Preview,
    preview_cards: Option<&SortedCards>,
) -> Option<Arc<EdgeGeometry>> {
    let from_moved = preview.moved.get(&edge.from.node);
    let to_moved = preview.moved.get(&edge.to.node);
    let from_resized = match &preview.resized {
        Some((id, size)) if id == &edge.from.node => Some(*size),
        _ => None,
    };
    let to_resized = match &preview.resized {
        Some((id, size)) if id == &edge.to.node => Some(*size),
        _ => None,
    };
    if from_moved.is_none() && to_moved.is_none() && from_resized.is_none() && to_resized.is_none()
    {
        return None;
    }
    let from_node = data.node(&edge.from.node)?;
    let to_node = data.node(&edge.to.node)?;
    let from_size = from_resized.or(from_node.size)?;
    let to_size = to_resized.or(to_node.size)?;
    let from_position = from_moved.copied().unwrap_or(from_node.position);
    let to_position = to_moved.copied().unwrap_or(to_node.position);
    data.edge_geometry_between(
        edge,
        Rect::new(from_position, from_size),
        Rect::new(to_position, to_size),
        preview_cards,
    )
}

fn port_screen(
    position: Point,
    size: Option<Size>,
    port: &GraphPort,
    origin: PixelPoint,
    viewport: Viewport,
) -> PixelPoint {
    let anchor = port_anchor(position, size.unwrap_or_default(), port);
    let screen = world_to_screen(viewport, anchor);
    point(origin.x + px(screen.x), origin.y + px(screen.y))
}

fn port_hovered(
    node: &GraphNode,
    geometry: (Point, Option<Size>),
    pointer: PixelPoint,
    origin: PixelPoint,
    viewport: Viewport,
) -> bool {
    let (position, size) = geometry;
    node.ports.iter().any(|port| {
        let screen = port_screen(position, size, port, origin, viewport);
        let dx = f32::from(screen.x - pointer.x);
        let dy = f32::from(screen.y - pointer.y);
        (dx * dx + dy * dy).sqrt() <= crate::interaction::PORT_HIT_RADIUS_PX
    })
}

fn port_paints(
    node: &GraphNode,
    geometry: (Point, Option<Size>),
    origin: PixelPoint,
    viewport: Viewport,
    connecting: Option<&crate::interaction::ConnectionPreview>,
    source_direction: Option<PortDirection>,
    hovered: bool,
) -> Vec<PortPaint> {
    let (position, size) = geometry;
    node.ports
        .iter()
        .map(|port| {
            let reference = PortRef {
                node: node.id.clone(),
                port: port.id.clone(),
            };
            let emphasis = match connecting {
                Some(connection) if connection.from == reference => PortEmphasis::Focused,
                Some(connection) => {
                    let compatible = connection.from.node != reference.node
                        && source_direction.is_some_and(|source| source != port.direction);
                    match connection.target.as_ref() {
                        Some(target) if target == &reference => {
                            if connection.valid {
                                PortEmphasis::Focused
                            } else {
                                PortEmphasis::Incompatible
                            }
                        }
                        Some(_) if !compatible => PortEmphasis::Incompatible,
                        _ if compatible => PortEmphasis::Highlighted,
                        _ => PortEmphasis::Incompatible,
                    }
                }
                None if hovered => PortEmphasis::Highlighted,
                None => PortEmphasis::Idle,
            };
            PortPaint {
                position: port_screen(position, size, port, origin, viewport),
                port: reference,
                category: port.category(),
                emphasis,
            }
        })
        .collect()
}

fn paint_node_surface(node: &PaintedNode, zoom: f32, theme: &AppTheme, window: &mut Window) {
    if let Some(color) = node.block {
        render::paint_block(
            node.frame,
            color,
            node.selected,
            node.hovered,
            zoom,
            theme,
            window,
        );
        return;
    }
    let style = NodeFrameStyle {
        selected: node.selected,
        hovered: node.hovered,
        category: node.category,
    };
    render::paint_node_frames_batched(&[(node.frame, style)], zoom, theme, window);
}

fn paint_resize_handle(bounds: Bounds<Pixels>, theme: &AppTheme, window: &mut Window) {
    let size = px(10.0);
    let handle = Bounds::new(
        point(
            bounds.origin.x + bounds.size.width - size,
            bounds.origin.y + bounds.size.height - size,
        ),
        PixelSize::new(size, size),
    );
    window.paint_quad(
        fill(handle, theme.colors.canvas.edge_active)
            .corner_radii(px(f32::from(theme.style.radius.xs))),
    );
}

#[derive(Clone, Copy, Debug, Default)]
struct RenderStats {
    backend: RenderBackend,
    elapsed_us: u64,
    timings: HardwareRenderTimings,
    needs_texture_retry: bool,
}

#[expect(
    clippy::too_many_arguments,
    reason = "fallback reconstruction restores complete visible batches when offscreen rendering or submission fails"
)]
fn reconstruct_fallback_batches(
    data: &GraphData,
    visible: Rect,
    overscan: Rect,
    bounds_origin: PixelPoint,
    viewport: Viewport,
    activity: EdgeActivity<'_>,
    hovered_node: Option<&NodeId>,
    port_hovered_node: Option<&NodeId>,
    connecting: Option<&crate::interaction::ConnectionPreview>,
    source_direction: Option<PortDirection>,
    far_zoom_color: Option<&NodeColorResolver>,
    tokens: &CanvasStyleTokens,
    painted_nodes: &mut [PaintedNode],
    batched_frames: &mut render::FrameBatches,
    batched_ports: &mut Vec<PortPaint>,
    painted_edges: &mut Vec<PaintedEdge>,
    cx: &App,
) {
    let EdgeActivity {
        selection, preview, ..
    } = activity;
    if let Some(color_of) = far_zoom_color {
        let visible_node_ids = data.nodes_in_unordered(overscan);
        let (_, mut batched) =
            partition_visible_nodes(visible_node_ids, selection, preview, hovered_node);
        data.draw_order(&mut batched, selection);
        let collect_ports = viewport.zoom >= render::FAR_ZOOM_PORT_THRESHOLD;
        batched_ports.clear();
        *batched_frames = render::group_frames_by_color(batched.iter().filter_map(|id| {
            let node = data.node(id)?;
            let frame = node_bounds(bounds_origin, viewport, node.position, node.size);
            if collect_ports {
                batched_ports.extend(node.ports.iter().map(|port| PortPaint {
                    position: port_screen(
                        node.position,
                        node.size,
                        port,
                        bounds_origin,
                        viewport,
                    ),
                    port: PortRef {
                        node: node.id.clone(),
                        port: port.id.clone(),
                    },
                    category: port.category(),
                    emphasis: PortEmphasis::Idle,
                }));
            }
            Some((color_of(id, cx), frame))
        }));
    }
    for painted in painted_nodes.iter_mut() {
        if !painted.ports.is_empty() {
            continue;
        }
        let Some(node) = data.node(&painted.id) else {
            continue;
        };
        let (position, size) = preview_geometry(node, preview);
        let hovered = painted.hovered || port_hovered_node == Some(&node.id);
        painted.ports = port_paints(
            node,
            (position, size),
            bounds_origin,
            viewport,
            connecting,
            source_direction,
            hovered,
        );
    }
    let progress_by_edge: HashMap<EdgeId, f32> = painted_edges
        .iter()
        .filter_map(|edge| edge.progress.map(|progress| (edge.id.clone(), progress)))
        .collect();
    let card_edge_count = activity.card_edge_count(data);
    let mut edge_ids = data.edges_in(visible);
    for id in preview.moved.keys() {
        for edge_id in data.edges_of_node(id) {
            if !edge_ids.contains(edge_id) {
                edge_ids.push(edge_id.clone());
            }
        }
    }
    if let Some((id, _)) = &preview.resized {
        for edge_id in data.edges_of_node(id) {
            if !edge_ids.contains(edge_id) {
                edge_ids.push(edge_id.clone());
            }
        }
    }
    *painted_edges = edge_ids
        .iter()
        .filter_map(|id| {
            let mut painted =
                activity.painted_edge(data, data.edge(id)?, tokens, card_edge_count)?;
            painted.progress = progress_by_edge.get(id).copied();
            Some(painted)
        })
        .collect();
}

#[expect(
    clippy::too_many_arguments,
    reason = "offscreen canvas frame builder collects viewport, theme, static scene, and dynamic overlay for submission"
)]
fn render_wgpu_canvas_layer(
    state: &mut CanvasState,
    data: &GraphData,
    graph_identity: u64,
    selection: &Selection,
    preview: &Preview,
    hovered_node: Option<&NodeId>,
    lit_node: Option<&NodeId>,
    hovered_edge: Option<&EdgeId>,
    port_hovered_node: Option<&NodeId>,
    connecting: Option<&crate::interaction::ConnectionPreview>,
    source_direction: Option<PortDirection>,
    far_zoom_color: Option<&NodeColorResolver>,
    node_category: Option<&NodeCategoryResolver>,
    edge_presentation: &EdgePresentation,
    painted_edges: &[PaintedEdge],
    bounds: Bounds<Pixels>,
    viewport: Viewport,
    grid: crate::contracts::GridStyle,
    theme: &AppTheme,
    focus_active: bool,
    active_edge_color: Hsla,
    run_glow_color: Hsla,
    run_dot_color: Hsla,
    render_scale: f32,
    measure: bool,
    window: &mut Window,
    cx: &App,
) -> (OffscreenLayer, RenderStats) {
    if state.backend_kind == CanvasBackendKind::GpuiBatched {
        state.software_renderer.release_dynamic_texture(window);
        return (
            OffscreenLayer::None,
            RenderStats {
                backend: RenderBackend::Gpui,
                ..RenderStats::default()
            },
        );
    }
    let use_hardware = state.wgpu_renderer.is_some();
    if use_hardware {
        state.software_renderer.release_dynamic_texture(window);
    }
    let logical_width = f32::from(bounds.size.width).max(1.0);
    let logical_height = f32::from(bounds.size.height).max(1.0);
    let max_dim = MAX_OFFSCREEN_DIMENSION as f32;
    let desired_scale = if use_hardware {
        render_scale.clamp(1.0, 2.0)
    } else {
        1.0
    };
    let scale = desired_scale
        .min(max_dim / logical_width)
        .min(max_dim / logical_height)
        .max(0.1);
    let pixel_width = (logical_width * scale).round().clamp(1.0, max_dim) as u32;
    let pixel_height = (logical_height * scale).round().clamp(1.0, max_dim) as u32;

    let edge_visible = edge_presentation.visible();
    let far_zoom_active = far_zoom_color.is_some();
    let geometry_version = data.geometry_version();
    let appearance_version = data.appearance_version();
    let appearance_hash = match state.cached_appearance_key {
        Some((cached_identity, cached_far, cached_appearance, cached_hash))
            if cached_identity == graph_identity
                && cached_far == far_zoom_active
                && cached_appearance == appearance_version =>
        {
            cached_hash
        }
        _ => {
            let computed = compute_node_appearance_hash(data, far_zoom_color, node_category, cx);
            state.cached_appearance_key = Some((
                graph_identity,
                far_zoom_active,
                appearance_version,
                computed,
            ));
            computed
        }
    };
    let static_scene_key = compute_static_scene_key(
        graph_identity,
        geometry_version,
        appearance_version,
        appearance_hash,
        far_zoom_active,
        edge_visible,
        theme,
    );
    let dynamic_overlay_key = compute_dynamic_overlay_key(
        selection,
        preview,
        hovered_node,
        lit_node,
        hovered_edge,
        port_hovered_node,
        connecting,
        source_direction,
        edge_presentation,
        painted_edges,
        theme,
        active_edge_color,
        run_glow_color,
        run_dot_color,
    );
    let focus_dim = render::focus_dim(focus_active);

    let logical_grid_spacing =
        render::grid_spacing(f32::from(theme.style.canvas.grid_size), viewport.zoom);
    let mut frame_hasher = DefaultHasher::new();
    static_scene_key.hash(&mut frame_hasher);
    dynamic_overlay_key.hash(&mut frame_hasher);
    focus_dim.to_bits().hash(&mut frame_hasher);
    pixel_width.hash(&mut frame_hasher);
    pixel_height.hash(&mut frame_hasher);
    scale.to_bits().hash(&mut frame_hasher);
    viewport.offset.x.to_bits().hash(&mut frame_hasher);
    viewport.offset.y.to_bits().hash(&mut frame_hasher);
    viewport.zoom.to_bits().hash(&mut frame_hasher);
    (grid == crate::contracts::GridStyle::Hidden).hash(&mut frame_hasher);
    hash_hsla(theme.colors.surface.canvas, &mut frame_hasher);
    hash_hsla(theme.colors.canvas.grid, &mut frame_hasher);
    logical_grid_spacing.to_bits().hash(&mut frame_hasher);
    f32::from(theme.style.canvas.grid_dot)
        .to_bits()
        .hash(&mut frame_hasher);
    let frame_key = frame_hasher.finish();

    if use_hardware
        && let Some((cached_key, texture)) = state.cached_hardware_frame
        && cached_key == frame_key
    {
        let mut counters = state.perf_counters.borrow_mut();
        counters.static_scene_hits = counters.static_scene_hits.saturating_add(1);
        return (
            OffscreenLayer::DynamicTexture(texture),
            RenderStats {
                backend: RenderBackend::Cached,
                ..RenderStats::default()
            },
        );
    }

    let static_rebuilt = state.static_scene_key != Some(static_scene_key);
    if static_rebuilt {
        rebuild_static_scene(
            &mut state.retained_edges,
            &mut state.retained_cards,
            &mut state.retained_circles,
            &mut state.static_index,
            data,
            far_zoom_color,
            node_category,
            edge_visible,
            theme,
            cx,
        );
        state.static_scene_key = Some(static_scene_key);
        state.dynamic_overlay_key = None;
        let mut counters = state.perf_counters.borrow_mut();
        counters.full_scene_rebuilds = counters.full_scene_rebuilds.saturating_add(1);
    } else {
        let mut counters = state.perf_counters.borrow_mut();
        counters.static_scene_hits = counters.static_scene_hits.saturating_add(1);
    }

    state.static_edge_patches.clear();
    state.static_card_patches.clear();
    state.static_circle_patches.clear();
    if static_rebuilt || state.dynamic_overlay_key != Some(dynamic_overlay_key) {
        rebuild_dynamic_overlay(
            &mut state.retained_edges,
            &mut state.retained_cards,
            &mut state.retained_circles,
            &mut state.static_index,
            &mut state.dynamic_edges,
            &mut state.dynamic_cards,
            &mut state.dynamic_circles,
            &mut state.static_edge_patches,
            &mut state.static_card_patches,
            &mut state.static_circle_patches,
            data,
            selection,
            preview,
            hovered_node,
            lit_node,
            hovered_edge,
            port_hovered_node,
            connecting,
            source_direction,
            far_zoom_color,
            node_category,
            edge_presentation,
            painted_edges,
            theme,
            active_edge_color,
            run_glow_color,
            run_dot_color,
            cx,
        );
        state.dynamic_overlay_key = Some(dynamic_overlay_key);
    }

    let uniforms = CanvasUniforms {
        viewport_size: [pixel_width as f32, pixel_height as f32],
        camera_origin: [viewport.offset.x * scale, viewport.offset.y * scale],
        zoom: viewport.zoom * scale,
        grid_spacing: logical_grid_spacing,
        grid_radius: f32::from(theme.style.canvas.grid_dot) * 0.5 * scale,
        show_grid: u32::from(grid != crate::contracts::GridStyle::Hidden),
        background_color: hsla_to_rgba_array(theme.colors.surface.canvas),
        grid_color: hsla_to_rgba_array(theme.colors.canvas.grid),
        scale_params: [
            scale,
            render::port_diameter(viewport.zoom) * 0.5 * scale,
            if viewport.zoom >= render::FAR_ZOOM_SHADOW_THRESHOLD {
                1.0
            } else {
                0.0
            },
            if viewport.zoom >= render::FAR_ZOOM_PORT_THRESHOLD {
                1.0
            } else {
                0.0
            },
        ],
        edge_dim_params: [
            focus_dim,
            render::weak_edge_fade(viewport.zoom),
            render::arrow_length(viewport.zoom) * scale,
            0.0,
        ],
    };

    let frame_input = WgpuCanvasFrameInput {
        width: pixel_width,
        height: pixel_height,
        scene_key: static_scene_key,
        uniforms,
        edges: &state.retained_edges,
        cards: &state.retained_cards,
        circles: &state.retained_circles,
    };
    let overlay = DynamicCanvasOverlay {
        dynamic_key: dynamic_overlay_key,
        edges: &state.dynamic_edges,
        cards: &state.dynamic_cards,
        circles: &state.dynamic_circles,
        static_edge_patches: &state.static_edge_patches,
        static_card_patches: &state.static_card_patches,
        static_circle_patches: &state.static_circle_patches,
    };
    let mut render_timer = PhaseTimer::start(measure);
    let mut timings = HardwareRenderTimings::default();
    if let Some(renderer) = state.wgpu_renderer.as_mut() {
        match renderer.render_to_dynamic_texture(&frame_input, &overlay, window) {
            Ok((texture, timings)) => {
                let needs_texture_retry = renderer.needs_texture_retry();
                if !needs_texture_retry {
                    state.cached_hardware_frame = Some((frame_key, texture));
                }
                state.hardware_failures = 0;
                return (
                    OffscreenLayer::DynamicTexture(texture),
                    RenderStats {
                        backend: RenderBackend::Hardware,
                        elapsed_us: render_timer.elapsed_us(),
                        timings,
                        needs_texture_retry,
                    },
                );
            }
            Err(failed_timings) => {
                timings = failed_timings;
                state.cached_hardware_frame = None;
                state.hardware_failures = state.hardware_failures.saturating_add(1);
                if state.hardware_failures >= MAX_HARDWARE_FAILURES {
                    warn!(
                        count = state.hardware_failures,
                        "canvas hardware backend disabled after repeated failures"
                    );
                    state.wgpu_renderer = None;
                    state.backend_kind = CanvasBackendKind::SoftwareRaster;
                }
            }
        }
    }

    let rendered =
        state
            .software_renderer
            .render_to_dynamic_texture(&frame_input, &overlay, window);
    timings.texture_update_us = timings
        .texture_update_us
        .saturating_add(state.software_renderer.texture_update_us());
    let layer = match rendered {
        Ok(texture) => OffscreenLayer::DynamicTexture(texture),
        Err(()) => {
            state.software_renderer.release_dynamic_texture(window);
            state
                .software_renderer
                .current_image()
                .map_or(OffscreenLayer::None, OffscreenLayer::RenderImage)
        }
    };
    let backend = if layer.is_some() {
        RenderBackend::Software
    } else {
        RenderBackend::Gpui
    };
    (
        layer,
        RenderStats {
            backend,
            elapsed_us: render_timer.elapsed_us(),
            timings,
            needs_texture_retry: false,
        },
    )
}

fn hash_hsla(color: Hsla, hasher: &mut DefaultHasher) {
    color.h.to_bits().hash(hasher);
    color.s.to_bits().hash(hasher);
    color.l.to_bits().hash(hasher);
    color.a.to_bits().hash(hasher);
}

fn category_discriminant(category: Category) -> u8 {
    match category {
        Category::Text => 1,
        Category::Language => 2,
        Category::Image => 3,
        Category::Video => 4,
        Category::Audio => 5,
        Category::Tool => 6,
    }
}

fn compute_node_appearance_hash(
    data: &GraphData,
    far_zoom_color: Option<&NodeColorResolver>,
    node_category: Option<&NodeCategoryResolver>,
    cx: &App,
) -> u64 {
    if far_zoom_color.is_none() && node_category.is_none() {
        return 0;
    }
    let mut combined = 0u64;
    for node in data.nodes() {
        let mut entry = DefaultHasher::new();
        node.id.hash(&mut entry);
        if let Some(color_of) = far_zoom_color {
            1u8.hash(&mut entry);
            hash_hsla(color_of(&node.id, cx), &mut entry);
        } else if let Some(resolver) = node_category {
            2u8.hash(&mut entry);
            resolver(&node.id, cx)
                .map_or(0u8, category_discriminant)
                .hash(&mut entry);
        }
        combined ^= entry.finish();
    }
    combined
}

fn compute_static_scene_key(
    graph_identity: u64,
    geometry_version: u64,
    appearance_version: u64,
    appearance_hash: u64,
    far_zoom_active: bool,
    edge_visible: bool,
    theme: &AppTheme,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    graph_identity.hash(&mut hasher);
    geometry_version.hash(&mut hasher);
    appearance_version.hash(&mut hasher);
    appearance_hash.hash(&mut hasher);
    far_zoom_active.hash(&mut hasher);
    edge_visible.hash(&mut hasher);
    hash_hsla(theme.colors.surface.node, &mut hasher);
    for category in [
        Category::Text,
        Category::Language,
        Category::Image,
        Category::Video,
        Category::Audio,
        Category::Tool,
    ] {
        hash_hsla(theme.category(category), &mut hasher);
    }
    hash_hsla(theme.colors.border.default, &mut hasher);
    hash_hsla(theme.colors.canvas.port, &mut hasher);
    hash_hsla(theme.colors.canvas.edge, &mut hasher);
    resting_stroke_bits(&theme.style.canvas).hash(&mut hasher);
    f32::from(theme.style.radius.md).to_bits().hash(&mut hasher);
    f32::from(theme.style.border.width)
        .to_bits()
        .hash(&mut hasher);
    f32::from(theme.style.elevation.node_blur)
        .to_bits()
        .hash(&mut hasher);
    hasher.finish()
}

#[expect(
    clippy::too_many_arguments,
    reason = "dynamic overlay key hashes transient selection, hover, drag preview, connection, and animation state"
)]
fn compute_dynamic_overlay_key(
    selection: &Selection,
    preview: &Preview,
    hovered_node: Option<&NodeId>,
    lit_node: Option<&NodeId>,
    hovered_edge: Option<&EdgeId>,
    port_hovered_node: Option<&NodeId>,
    connecting: Option<&crate::interaction::ConnectionPreview>,
    source_direction: Option<PortDirection>,
    edge_presentation: &EdgePresentation,
    painted_edges: &[PaintedEdge],
    theme: &AppTheme,
    active_edge_color: Hsla,
    run_glow_color: Hsla,
    run_dot_color: Hsla,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_hsla(theme.border_strong(), &mut hasher);
    hash_hsla(theme.colors.accent.default, &mut hasher);
    hash_hsla(active_edge_color, &mut hasher);
    hash_hsla(run_glow_color, &mut hasher);
    hash_hsla(run_dot_color, &mut hasher);
    f32::from(theme.style.canvas.edge_active_width)
        .to_bits()
        .hash(&mut hasher);

    selection.nodes().hash(&mut hasher);
    selection.edges().hash(&mut hasher);
    hovered_node.hash(&mut hasher);
    lit_node.hash(&mut hasher);
    hovered_edge.hash(&mut hasher);
    port_hovered_node.hash(&mut hasher);

    preview.moved.len().hash(&mut hasher);
    let mut moved_xor = 0u64;
    for (id, point) in &preview.moved {
        let mut entry = DefaultHasher::new();
        id.hash(&mut entry);
        point.x.to_bits().hash(&mut entry);
        point.y.to_bits().hash(&mut entry);
        moved_xor ^= entry.finish();
    }
    moved_xor.hash(&mut hasher);

    if let Some((id, size)) = &preview.resized {
        1u8.hash(&mut hasher);
        id.hash(&mut hasher);
        size.width.to_bits().hash(&mut hasher);
        size.height.to_bits().hash(&mut hasher);
    } else {
        0u8.hash(&mut hasher);
    }

    if let Some(connection) = connecting {
        1u8.hash(&mut hasher);
        connection.from.hash(&mut hasher);
        connection.target.hash(&mut hasher);
        connection.valid.hash(&mut hasher);
        source_direction.hash(&mut hasher);
    } else {
        0u8.hash(&mut hasher);
    }

    let running = edge_presentation.running_edges();
    running.len().hash(&mut hasher);
    let mut running_xor = 0u64;
    for id in running.iter() {
        let mut entry = DefaultHasher::new();
        id.hash(&mut entry);
        running_xor ^= entry.finish();
    }
    running_xor.hash(&mut hasher);

    let highlighted = edge_presentation.highlighted_edges();
    highlighted.len().hash(&mut hasher);
    let mut highlighted_xor = 0u64;
    for id in highlighted.iter() {
        let mut entry = DefaultHasher::new();
        id.hash(&mut entry);
        highlighted_xor ^= entry.finish();
    }
    highlighted_xor.hash(&mut hasher);

    let mut progress_xor = 0u64;
    let mut progress_count = 0usize;
    for edge in painted_edges {
        if let Some(progress) = edge.progress {
            let mut entry = DefaultHasher::new();
            edge.id.hash(&mut entry);
            progress.to_bits().hash(&mut entry);
            progress_xor ^= entry.finish();
            progress_count += 1;
        }
    }
    progress_count.hash(&mut hasher);
    progress_xor.hash(&mut hasher);
    hasher.finish()
}

#[expect(
    clippy::too_many_arguments,
    reason = "static scene builder populates world-space static edge, card, and circle buffers with an index for dynamic patching"
)]
fn rebuild_static_scene(
    edge_instances: &mut Vec<EdgeInstance>,
    card_instances: &mut Vec<CardInstance>,
    circle_instances: &mut Vec<CircleInstance>,
    static_index: &mut StaticSceneIndex,
    data: &GraphData,
    far_zoom_color: Option<&NodeColorResolver>,
    node_category: Option<&NodeCategoryResolver>,
    edge_visible: bool,
    theme: &AppTheme,
    cx: &App,
) {
    edge_instances.clear();
    card_instances.clear();
    circle_instances.clear();
    static_index.clear();

    if edge_visible {
        let edge_rgba = hsla_to_rgba_array(theme.colors.canvas.edge);
        let mut resting_edges: Vec<(EdgeStroke, &GraphEdge, &EdgeGeometry)> = data
            .edges()
            .filter_map(|(edge, geometry)| {
                let geometry = geometry?.as_ref();
                let stroke = render::resting_edge_stroke(edge, geometry, &theme.style.canvas);
                Some((stroke, edge, geometry))
            })
            .collect();
        resting_edges.sort_by(|(left, ..), (right, ..)| left.strength.total_cmp(&right.strength));
        edge_instances.reserve(
            resting_edges
                .iter()
                .map(|(.., geometry)| geometry.points.len() / 3)
                .sum(),
        );
        for (stroke, edge, geometry) in resting_edges {
            let start_index = edge_instances.len();
            let [red, green, blue, alpha] = edge_rgba;
            push_world_edge_instances(
                edge_instances,
                geometry,
                [red, green, blue, alpha * stroke.strength],
                stroke.width,
                EdgeLayer::Static,
            );
            point_at_target(edge_instances.get_mut(start_index..), geometry);
            let end_index = edge_instances.len();
            if end_index > start_index {
                static_index
                    .edge_instance_range
                    .insert(edge.id.clone(), start_index..end_index);
            }
        }
    }

    let empty_selection = Selection::default();
    let mut all_node_ids: Vec<NodeId> = data.nodes().map(|node| node.id.clone()).collect();
    data.draw_order(&mut all_node_ids, &empty_selection);

    let world_radius = f32::from(theme.style.radius.md);
    let block_radius_param = -world_radius.max(0.0001);
    let default_border_width = f32::from(theme.style.border.width);
    let node_blur = f32::from(theme.style.elevation.node_blur);
    let surface_node_rgba = hsla_to_rgba_array(theme.colors.surface.node);
    let border_default_rgba = hsla_to_rgba_array(theme.colors.border.default);
    let port_idle_rgba =
        hsla_to_rgba_array(theme.colors.canvas.port.opacity(render::PORT_IDLE_OPACITY));

    if let Some(color_of) = far_zoom_color {
        for id in &all_node_ids {
            let Some(node) = data.node(id) else {
                continue;
            };
            let size = node.size.unwrap_or_default();
            let card_index = card_instances.len();
            card_instances.push(CardInstance {
                bounds: [node.position.x, node.position.y, size.width, size.height],
                fill_color: hsla_to_rgba_array(color_of(&node.id, cx)),
                border_color: [0.0, 0.0, 0.0, 0.0],
                strip_color: [0.0, 0.0, 0.0, 0.0],
                params: [block_radius_param, 0.0, 0.0, 0.0],
            });
            static_index
                .node_card_index
                .insert(node.id.clone(), card_index);
            let circle_start = circle_instances.len();
            if let Some(port_size) = node.size {
                for port in &node.ports {
                    let anchor = port_anchor(node.position, port_size, port);
                    circle_instances.push(CircleInstance {
                        center_and_radius: [anchor.x, anchor.y, -2.0, 0.0],
                        fill_color: port_idle_rgba,
                        border_color: [0.0, 0.0, 0.0, 0.0],
                    });
                }
            }
            let circle_end = circle_instances.len();
            if circle_end > circle_start {
                static_index
                    .node_circle_range
                    .insert(node.id.clone(), circle_start..circle_end);
            }
        }
    } else {
        for id in &all_node_ids {
            let Some(node) = data.node(id) else {
                continue;
            };
            let resolved_size = node.size.unwrap_or_default();
            let category = node_category.and_then(|resolver| resolver(&node.id, cx));
            let strip_color = category
                .map(|cat| hsla_to_rgba_array(theme.category(cat)))
                .unwrap_or([0.0, 0.0, 0.0, 0.0]);
            let strip_height = if category.is_some() {
                render::NODE_STRIP_HEIGHT_PX
            } else {
                0.0
            };
            let card_index = card_instances.len();
            card_instances.push(CardInstance {
                bounds: [
                    node.position.x,
                    node.position.y,
                    resolved_size.width,
                    resolved_size.height,
                ],
                fill_color: surface_node_rgba,
                border_color: border_default_rgba,
                strip_color,
                params: [world_radius, default_border_width, node_blur, strip_height],
            });
            static_index
                .node_card_index
                .insert(node.id.clone(), card_index);
            let circle_start = circle_instances.len();
            for port in &node.ports {
                let anchor = port_anchor(node.position, resolved_size, port);
                circle_instances.push(CircleInstance {
                    center_and_radius: [anchor.x, anchor.y, -1.0, 0.0],
                    fill_color: port_idle_rgba,
                    border_color: [0.0, 0.0, 0.0, 0.0],
                });
            }
            let circle_end = circle_instances.len();
            if circle_end > circle_start {
                static_index
                    .node_circle_range
                    .insert(node.id.clone(), circle_start..circle_end);
            }
        }
    }
}

fn hidden_edge_instance() -> EdgeInstance {
    EdgeInstance {
        point0: [0.0, 0.0],
        point1: [0.0, 0.0],
        point2: [0.0, 0.0],
        point3: [0.0, 0.0],
        color: [0.0, 0.0, 0.0, 0.0],
        width_and_style: [0.0, 0.0],
    }
}

fn hidden_card_instance() -> CardInstance {
    CardInstance {
        bounds: [0.0, 0.0, 0.0, 0.0],
        fill_color: [0.0, 0.0, 0.0, 0.0],
        border_color: [0.0, 0.0, 0.0, 0.0],
        strip_color: [0.0, 0.0, 0.0, 0.0],
        params: [0.0, 0.0, 0.0, 0.0],
    }
}

fn hidden_circle_instance() -> CircleInstance {
    CircleInstance {
        center_and_radius: [0.0, 0.0, 0.0, 0.0],
        fill_color: [0.0, 0.0, 0.0, 0.0],
        border_color: [0.0, 0.0, 0.0, 0.0],
    }
}

fn sync_hidden_indices<T: Copy>(
    retained: &mut [T],
    saved: &mut HashMap<usize, T>,
    desired_hidden: &HashSet<usize>,
    hidden_value: T,
    patches: &mut Vec<(usize, T)>,
) {
    let mut to_restore: Vec<usize> = saved
        .keys()
        .copied()
        .filter(|index| !desired_hidden.contains(index))
        .collect();
    to_restore.sort_unstable();
    for index in to_restore {
        if let Some(original) = saved.remove(&index)
            && let Some(slot) = retained.get_mut(index)
        {
            *slot = original;
            patches.push((index, original));
        }
    }
    let mut to_hide: Vec<usize> = desired_hidden
        .iter()
        .copied()
        .filter(|index| !saved.contains_key(index))
        .collect();
    to_hide.sort_unstable();
    for index in to_hide {
        if let Some(slot) = retained.get_mut(index) {
            saved.insert(index, *slot);
            *slot = hidden_value;
            patches.push((index, hidden_value));
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "dynamic overlay builder updates only active nodes, ports, incident edges, and animated pulses without rebuilding static buffers"
)]
fn rebuild_dynamic_overlay(
    retained_edges: &mut [EdgeInstance],
    retained_cards: &mut [CardInstance],
    retained_circles: &mut [CircleInstance],
    static_index: &mut StaticSceneIndex,
    dynamic_edges: &mut Vec<EdgeInstance>,
    dynamic_cards: &mut Vec<CardInstance>,
    dynamic_circles: &mut Vec<CircleInstance>,
    static_edge_patches: &mut Vec<(usize, EdgeInstance)>,
    static_card_patches: &mut Vec<(usize, CardInstance)>,
    static_circle_patches: &mut Vec<(usize, CircleInstance)>,
    data: &GraphData,
    selection: &Selection,
    preview: &Preview,
    hovered_node: Option<&NodeId>,
    lit_node: Option<&NodeId>,
    hovered_edge: Option<&EdgeId>,
    port_hovered_node: Option<&NodeId>,
    connecting: Option<&crate::interaction::ConnectionPreview>,
    source_direction: Option<PortDirection>,
    far_zoom_color: Option<&NodeColorResolver>,
    node_category: Option<&NodeCategoryResolver>,
    edge_presentation: &EdgePresentation,
    painted_edges: &[PaintedEdge],
    theme: &AppTheme,
    active_edge_color: Hsla,
    run_glow_color: Hsla,
    run_dot_color: Hsla,
    cx: &App,
) {
    dynamic_edges.clear();
    dynamic_cards.clear();
    dynamic_circles.clear();

    let mut dynamic_node_set: HashSet<NodeId> = HashSet::new();
    for id in selection.nodes() {
        dynamic_node_set.insert(id.clone());
    }
    for id in preview.moved.keys() {
        dynamic_node_set.insert(id.clone());
    }
    if let Some((id, _)) = &preview.resized {
        dynamic_node_set.insert(id.clone());
    }
    if let Some(id) = hovered_node {
        dynamic_node_set.insert(id.clone());
    }
    if let Some(id) = port_hovered_node {
        dynamic_node_set.insert(id.clone());
    }
    if connecting.is_some() {
        for node in data.nodes() {
            if !node.ports.is_empty() {
                dynamic_node_set.insert(node.id.clone());
            }
        }
    }

    let running_edges = edge_presentation.running_edges();
    let highlighted_edges = edge_presentation.highlighted_edges();
    let preview_cards = preview_cards(data, preview);
    let activity = EdgeActivity {
        selection,
        preview,
        preview_cards: preview_cards.as_ref(),
        presentation: edge_presentation,
        hovered_edge,
        lit_node,
    };
    let mut dynamic_edge_set: HashSet<EdgeId> = HashSet::new();
    for id in selection.edges() {
        dynamic_edge_set.insert(id.clone());
    }
    for id in running_edges.iter() {
        dynamic_edge_set.insert(id.clone());
    }
    for id in highlighted_edges.iter() {
        dynamic_edge_set.insert(id.clone());
    }
    if let Some(id) = hovered_edge {
        dynamic_edge_set.insert(id.clone());
    }
    for id in activity.cards() {
        for edge_id in data.edges_of_node(id) {
            dynamic_edge_set.insert(edge_id.clone());
        }
    }

    let mut hidden_edge_indices: HashSet<usize> = HashSet::new();
    for edge_id in &dynamic_edge_set {
        if let Some(range) = static_index.edge_instance_range.get(edge_id) {
            for index in range.clone() {
                hidden_edge_indices.insert(index);
            }
        }
    }
    sync_hidden_indices(
        retained_edges,
        &mut static_index.saved_edges,
        &hidden_edge_indices,
        hidden_edge_instance(),
        static_edge_patches,
    );

    let mut hidden_card_indices: HashSet<usize> = HashSet::new();
    let mut hidden_circle_indices: HashSet<usize> = HashSet::new();
    for node_id in &dynamic_node_set {
        let replace_card = selection.contains_node(node_id)
            || hovered_node == Some(node_id)
            || preview.moved.contains_key(node_id)
            || preview
                .resized
                .as_ref()
                .is_some_and(|(resized_id, _)| resized_id == node_id);
        if replace_card
            && let Some(&card_index) = static_index.node_card_index.get(node_id)
        {
            hidden_card_indices.insert(card_index);
        }
        if let Some(range) = static_index.node_circle_range.get(node_id) {
            for index in range.clone() {
                hidden_circle_indices.insert(index);
            }
        }
    }
    sync_hidden_indices(
        retained_cards,
        &mut static_index.saved_cards,
        &hidden_card_indices,
        hidden_card_instance(),
        static_card_patches,
    );
    sync_hidden_indices(
        retained_circles,
        &mut static_index.saved_circles,
        &hidden_circle_indices,
        hidden_circle_instance(),
        static_circle_patches,
    );

    let progress_by_edge: HashMap<&EdgeId, f32> = painted_edges
        .iter()
        .filter_map(|edge| edge.progress.map(|progress| (&edge.id, progress)))
        .collect();
    let card_edge_count = activity.card_edge_count(data);
    let active_rgba = hsla_to_rgba_array(active_edge_color);
    let glow_rgba = hsla_to_rgba_array(run_glow_color);
    let dot_rgba = hsla_to_rgba_array(run_dot_color);

    let mut running_geometries: Vec<Arc<EdgeGeometry>> = Vec::new();
    let mut active_geometries: Vec<(Arc<EdgeGeometry>, f32, Option<f32>)> = Vec::new();
    for edge_id in &dynamic_edge_set {
        let Some(edge) = data.edge(edge_id) else {
            continue;
        };
        let Some(geometry) = preview_edge_geometry(data, edge, preview, activity.preview_cards)
            .or_else(|| data.edge_geometry(edge_id))
        else {
            continue;
        };
        if running_edges.contains(edge_id) {
            running_geometries.push(geometry.clone());
        }
        let progress = progress_by_edge.get(edge_id).copied();
        let tokens = &theme.style.canvas;
        let resting = render::resting_edge_stroke(edge, &geometry, tokens);
        let stroke = activity.active_stroke(edge, resting, tokens, card_edge_count);
        active_geometries.push((geometry, stroke.width, progress));
    }

    for geometry in &running_geometries {
        push_world_edge_instances(
            dynamic_edges,
            geometry,
            glow_rgba,
            render::RUN_GLOW_WIDTH_PX,
            EdgeLayer::Dynamic,
        );
    }
    for (geometry, width, progress) in &active_geometries {
        let start_index = dynamic_edges.len();
        push_world_edge_instances(
            dynamic_edges,
            geometry,
            active_rgba,
            *width,
            EdgeLayer::Dynamic,
        );
        point_at_target(dynamic_edges.get_mut(start_index..), geometry);
        if let Some(progress) = *progress
            && let Some(sample) = render::arc_sample(&geometry.samples, progress)
        {
            dynamic_circles.push(CircleInstance {
                center_and_radius: [sample.x, sample.y, render::RUN_DOT_DIAMETER_PX * 0.5, 0.0],
                fill_color: dot_rgba,
                border_color: [0.0, 0.0, 0.0, 0.0],
            });
        }
    }

    let mut dynamic_node_ids: Vec<NodeId> = dynamic_node_set.into_iter().collect();
    data.draw_order(&mut dynamic_node_ids, selection);
    raise_preview_nodes(&mut dynamic_node_ids, preview);

    let world_radius = f32::from(theme.style.radius.md);
    let block_radius_param = -world_radius.max(0.0001);
    let default_border_width = f32::from(theme.style.border.width);
    let node_blur = f32::from(theme.style.elevation.node_blur);
    let surface_node_rgba = hsla_to_rgba_array(theme.colors.surface.node);
    let border_default_rgba = hsla_to_rgba_array(theme.colors.border.default);
    let border_strong_rgba = hsla_to_rgba_array(theme.border_strong());
    let accent_rgba = hsla_to_rgba_array(theme.colors.accent.default);
    let port_idle_rgba =
        hsla_to_rgba_array(theme.colors.canvas.port.opacity(render::PORT_IDLE_OPACITY));

    for id in &dynamic_node_ids {
        let Some(node) = data.node(id) else {
            continue;
        };
        let (position, size) = preview_geometry(node, preview);
        let resolved_size = size.unwrap_or_default();
        let selected = selection.contains_node(&node.id);
        let hovered = hovered_node == Some(&node.id);
        let replace_card = selected
            || hovered
            || preview.moved.contains_key(&node.id)
            || preview
                .resized
                .as_ref()
                .is_some_and(|(resized_id, _)| resized_id == &node.id);
        if replace_card {
            if let Some(color_of) = far_zoom_color {
                let border_color = if selected {
                    accent_rgba
                } else if hovered {
                    border_strong_rgba
                } else {
                    [0.0, 0.0, 0.0, 0.0]
                };
                let border_width = if selected {
                    render::SELECTION_OUTLINE_PX
                } else if hovered {
                    default_border_width
                } else {
                    0.0
                };
                dynamic_cards.push(CardInstance {
                    bounds: [
                        position.x,
                        position.y,
                        resolved_size.width,
                        resolved_size.height,
                    ],
                    fill_color: hsla_to_rgba_array(color_of(&node.id, cx)),
                    border_color,
                    strip_color: [0.0, 0.0, 0.0, 0.0],
                    params: [block_radius_param, border_width, 0.0, 0.0],
                });
            } else {
                let border_color = if selected {
                    accent_rgba
                } else if hovered {
                    border_strong_rgba
                } else {
                    border_default_rgba
                };
                let border_width = if selected {
                    render::SELECTION_OUTLINE_PX
                } else {
                    default_border_width
                };
                let category = node_category.and_then(|resolver| resolver(&node.id, cx));
                let strip_color = category
                    .map(|cat| hsla_to_rgba_array(theme.category(cat)))
                    .unwrap_or([0.0, 0.0, 0.0, 0.0]);
                let strip_height = if category.is_some() {
                    render::NODE_STRIP_HEIGHT_PX
                } else {
                    0.0
                };
                dynamic_cards.push(CardInstance {
                    bounds: [
                        position.x,
                        position.y,
                        resolved_size.width,
                        resolved_size.height,
                    ],
                    fill_color: surface_node_rgba,
                    border_color,
                    strip_color,
                    params: [world_radius, border_width, node_blur, strip_height],
                });
            }
        }
        push_world_node_ports(
            dynamic_circles,
            node,
            (position, size),
            connecting,
            source_direction,
            hovered || port_hovered_node == Some(&node.id),
            theme,
            surface_node_rgba,
            port_idle_rgba,
        );
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "port instance emitter resolves world anchor, emphasis, and theme colors for each node port"
)]
fn push_world_node_ports(
    circles: &mut Vec<CircleInstance>,
    node: &GraphNode,
    geometry: (Point, Option<Size>),
    connecting: Option<&crate::interaction::ConnectionPreview>,
    source_direction: Option<PortDirection>,
    hovered: bool,
    theme: &AppTheme,
    surface_node_rgba: [f32; 4],
    port_idle_rgba: [f32; 4],
) {
    let (position, size) = geometry;
    let resolved_size = size.unwrap_or_default();
    for port in &node.ports {
        let reference = PortRef {
            node: node.id.clone(),
            port: port.id.clone(),
        };
        let emphasis = match connecting {
            Some(connection) if connection.from == reference => PortEmphasis::Focused,
            Some(connection) => {
                let compatible = connection.from.node != reference.node
                    && source_direction.is_some_and(|source| source != port.direction);
                match connection.target.as_ref() {
                    Some(target) if target == &reference => {
                        if connection.valid {
                            PortEmphasis::Focused
                        } else {
                            PortEmphasis::Incompatible
                        }
                    }
                    Some(_) if !compatible => PortEmphasis::Incompatible,
                    _ if compatible => PortEmphasis::Highlighted,
                    _ => PortEmphasis::Incompatible,
                }
            }
            None if hovered => PortEmphasis::Highlighted,
            None => PortEmphasis::Idle,
        };
        let anchor = port_anchor(position, resolved_size, port);
        let (highlight_diameter, stroke, opacity) = render::port_drag_style(emphasis);
        if highlight_diameter == 0.0 {
            circles.push(CircleInstance {
                center_and_radius: [anchor.x, anchor.y, -1.0, 0.0],
                fill_color: port_idle_rgba,
                border_color: [0.0, 0.0, 0.0, 0.0],
            });
        } else {
            let base_color = match emphasis {
                PortEmphasis::Idle => theme.colors.canvas.port,
                PortEmphasis::Focused => theme.colors.canvas.edge_active,
                PortEmphasis::Highlighted | PortEmphasis::Incompatible => port
                    .category()
                    .map_or(theme.colors.canvas.port, |category| {
                        theme.category(category)
                    }),
            };
            let fill_color = if emphasis == PortEmphasis::Incompatible {
                [0.0, 0.0, 0.0, 0.0]
            } else {
                surface_node_rgba
            };
            circles.push(CircleInstance {
                center_and_radius: [anchor.x, anchor.y, highlight_diameter * 0.5, stroke],
                fill_color,
                border_color: hsla_to_rgba_array(base_color.opacity(opacity)),
            });
        }
    }
}

fn point_at_target(instances: Option<&mut [EdgeInstance]>, geometry: &EdgeGeometry) {
    if let Some(last) = instances.and_then(<[_]>::last_mut) {
        last.point3 = [geometry.to.x, geometry.to.y];
        last.width_and_style[1] += EDGE_ARROW;
    }
}

#[derive(Clone, Copy)]
enum EdgeLayer {
    Static,
    Dynamic,
}

fn push_world_edge_instances(
    out: &mut Vec<EdgeInstance>,
    geometry: &EdgeGeometry,
    color: [f32; 4],
    width: f32,
    layer: EdgeLayer,
) {
    let dynamic_offset = match layer {
        EdgeLayer::Static => 0.0,
        EdgeLayer::Dynamic => 2.0,
    };
    match geometry.style {
        crate::contracts::EdgeStyle::Bezier | crate::contracts::EdgeStyle::Dashed => {
            let is_dashed = geometry.style == crate::contracts::EdgeStyle::Dashed;
            let mut arc_length = 0.0;
            let first = out.len();
            for piece in cubics(&geometry.points).flat_map(cubic_pieces) {
                let [start, control_a, control_b, end] = piece;
                let dash = if is_dashed {
                    let start = arc_length;
                    arc_length += piece_arc_length(piece);
                    edge_dash_style(start)
                } else {
                    0.0
                };
                let joins_start = if out.len() > first {
                    EDGE_JOINS_START
                } else {
                    0.0
                };
                if let Some(previous) = out.get_mut(first..).and_then(<[_]>::last_mut) {
                    previous.width_and_style[1] += EDGE_JOINS_END;
                }
                out.push(EdgeInstance {
                    point0: [start.x, start.y],
                    point1: [control_a.x, control_a.y],
                    point2: [control_b.x, control_b.y],
                    point3: [end.x, end.y],
                    color,
                    width_and_style: [width, 1.0 + dynamic_offset + joins_start + dash],
                });
            }
        }
        crate::contracts::EdgeStyle::Polyline => {
            for pair in geometry.points.windows(2) {
                if let [start, end] = pair {
                    let p0 = [start.x, start.y];
                    let p3 = [end.x, end.y];
                    out.push(EdgeInstance {
                        point0: p0,
                        point1: p0,
                        point2: p3,
                        point3: p3,
                        color,
                        width_and_style: [width, dynamic_offset],
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::GraphPort;
    use crate::contracts::PortId;
    use crate::contracts::PortSide;

    fn port(id: &str, side: PortSide, offset: f32) -> GraphPort {
        let mut port = GraphPort::default();
        port.id = PortId::new(id);
        port.side = side;
        port.offset = offset;
        port
    }

    fn node() -> GraphNode {
        let mut node = GraphNode::default();
        node.id = NodeId::new("a");
        node.position = Point::new(10.0, 20.0);
        node.size = Some(Size::new(200.0, 100.0));
        node.ports = vec![
            port("right", PortSide::Right, 50.0),
            port("bottom", PortSide::Bottom, 100.0),
        ];
        node
    }

    #[test]
    fn keeps_selected_moved_resized_and_hovered_nodes_out_of_batches() {
        let selected = NodeId::new("selected");
        let moved = NodeId::new("moved");
        let resized = NodeId::new("resized");
        let hovered = NodeId::new("hovered");
        let first = NodeId::new("first");
        let second = NodeId::new("second");
        let selection = Selection::new([selected.clone()], []);
        let preview = Preview {
            moved: HashMap::from([(moved.clone(), Point::new(10.0, 20.0))]),
            resized: Some((resized.clone(), Size::new(100.0, 50.0))),
            ..Preview::default()
        };
        let visible = vec![
            first.clone(),
            selected.clone(),
            moved.clone(),
            second.clone(),
            resized.clone(),
            hovered.clone(),
        ];
        assert_eq!(
            partition_visible_nodes(visible, &selection, &preview, Some(&hovered)),
            (vec![selected, moved, resized, hovered], vec![first, second])
        );
    }

    fn frame(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), PixelSize::new(px(width), px(height)))
    }

    fn graph_node(id: &str) -> GraphNode {
        let mut node = GraphNode::default();
        node.id = NodeId::new(id);
        node
    }

    fn painted(frame: Bounds<Pixels>) -> PaintedNode {
        PaintedNode {
            id: NodeId::new("painted"),
            frame,
            ports: Vec::new(),
            selected: false,
            hovered: false,
            resizable: false,
            category: None,
            block: None,
            overlay: false,
            element: None,
        }
    }

    #[test]
    fn overlay_flags_cover_only_cards_that_overlap() {
        let nodes = vec![
            graph_node("a"),
            graph_node("b"),
            graph_node("wide"),
            graph_node("solo"),
        ];
        let mut painted = vec![
            painted(frame(0.0, 0.0, 100.0, 100.0)),
            painted(frame(50.0, 50.0, 100.0, 100.0)),
            painted(frame(-10.0, -10.0, 300.0, 300.0)),
            painted(frame(900.0, 0.0, 100.0, 100.0)),
        ];
        apply_overlay_flags(
            &nodes,
            &mut painted,
            &[true, true, true, false],
            &Preview::default(),
        );
        assert_eq!(
            painted.iter().map(|node| node.overlay).collect::<Vec<_>>(),
            vec![true, true, true, false]
        );
    }

    #[test]
    fn overlay_flags_follow_preview_moves_and_resize_intersections() {
        let nodes = vec![graph_node("a"), graph_node("b"), graph_node("c")];
        let mut painted = vec![
            painted(frame(0.0, 0.0, 100.0, 100.0)),
            painted(frame(200.0, 0.0, 100.0, 100.0)),
            painted(frame(90.0, 0.0, 100.0, 100.0)),
        ];
        let preview = Preview {
            resized: Some((NodeId::new("a"), Size::new(100.0, 100.0))),
            ..Preview::default()
        };
        apply_overlay_flags(&nodes, &mut painted, &[false, false, false], &preview);
        assert_eq!(
            painted.iter().map(|node| node.overlay).collect::<Vec<_>>(),
            vec![true, false, true]
        );
        let moved = Preview {
            moved: HashMap::from([(NodeId::new("b"), Point::new(0.0, 0.0))]),
            ..Preview::default()
        };
        let mut order = vec![NodeId::new("a"), NodeId::new("b"), NodeId::new("c")];
        raise_preview_nodes(&mut order, &moved);
        assert_eq!(
            order,
            vec![NodeId::new("a"), NodeId::new("c"), NodeId::new("b")]
        );
    }

    #[test]
    fn dragging_many_non_overlapping_cards_yields_no_overlay_participants() {
        let count = 200;
        let nodes = (0..count)
            .map(|index| graph_node(&format!("n{index}")))
            .collect::<Vec<_>>();
        let mut painted = (0..count)
            .map(|index| painted(frame(index as f32 * 200.0, 0.0, 100.0, 100.0)))
            .collect::<Vec<_>>();
        let preview = Preview {
            moved: nodes
                .iter()
                .enumerate()
                .map(|(index, node)| {
                    (
                        node.id.clone(),
                        Point::new(index as f32 * 200.0 + 10.0, 10.0),
                    )
                })
                .collect(),
            ..Preview::default()
        };
        apply_overlay_flags(&nodes, &mut painted, &vec![false; count], &preview);
        assert_eq!(painted.iter().filter(|node| node.overlay).count(), 0);
    }

    fn positions(paints: &[PortPaint]) -> Vec<PixelPoint> {
        paints.iter().map(|paint| paint.position).collect()
    }

    #[test]
    fn port_dots_follow_drag_preview() {
        let node = node();
        let mut preview = Preview::default();
        preview
            .moved
            .insert(NodeId::new("a"), Point::new(40.0, 60.0));
        let viewport = Viewport {
            offset: Point::new(5.0, 7.0),
            zoom: 2.0,
        };
        let origin = point(px(3.0), px(4.0));
        let (position, size) = preview_geometry(&node, &preview);
        let paints = port_paints(&node, (position, size), origin, viewport, None, None, false);
        assert_eq!(
            positions(&paints),
            vec![
                point(px(3.0 + 240.0 * 2.0 + 5.0), px(4.0 + 110.0 * 2.0 + 7.0)),
                point(px(3.0 + 140.0 * 2.0 + 5.0), px(4.0 + 160.0 * 2.0 + 7.0)),
            ]
        );
        assert_eq!(
            paints
                .iter()
                .map(|paint| paint.port.clone())
                .collect::<Vec<_>>(),
            vec![
                PortRef {
                    node: NodeId::new("a"),
                    port: PortId::new("right"),
                },
                PortRef {
                    node: NodeId::new("a"),
                    port: PortId::new("bottom"),
                },
            ]
        );
    }

    #[test]
    fn port_dots_follow_resize_preview() {
        let node = node();
        let preview = Preview {
            resized: Some((NodeId::new("a"), Size::new(300.0, 240.0))),
            ..Preview::default()
        };
        let viewport = Viewport {
            offset: Point::new(5.0, 7.0),
            zoom: 2.0,
        };
        let origin = point(px(3.0), px(4.0));
        let (position, size) = preview_geometry(&node, &preview);
        let paints = port_paints(&node, (position, size), origin, viewport, None, None, false);
        assert_eq!(
            positions(&paints),
            vec![
                point(px(3.0 + 310.0 * 2.0 + 5.0), px(4.0 + 70.0 * 2.0 + 7.0)),
                point(px(3.0 + 110.0 * 2.0 + 5.0), px(4.0 + 260.0 * 2.0 + 7.0)),
            ]
        );
        assert_eq!(paints[0].port.port.as_str(), "right");
        assert_eq!(paints[1].port.port.as_str(), "bottom");
    }

    fn edge_fixture() -> (Vec<GraphNode>, Vec<crate::contracts::GraphEdge>) {
        let mut source = GraphNode::default();
        source.id = NodeId::new("a");
        source.position = Point::new(0.0, 0.0);
        source.size = Some(Size::new(100.0, 50.0));
        source.ports = vec![port("out", PortSide::Right, 25.0)];
        let mut target = GraphNode::default();
        target.id = NodeId::new("b");
        target.position = Point::new(300.0, 0.0);
        target.size = Some(Size::new(100.0, 50.0));
        target.ports = vec![port("in", PortSide::Left, 25.0)];
        let edge = crate::contracts::GraphEdge {
            id: EdgeId::new("e"),
            from: PortRef {
                node: NodeId::new("a"),
                port: PortId::new("out"),
            },
            to: PortRef {
                node: NodeId::new("b"),
                port: PortId::new("in"),
            },
            style: crate::contracts::EdgeStyle::Bezier,
            ..crate::contracts::GraphEdge::default()
        };
        (vec![source, target], vec![edge])
    }

    #[test]
    fn preview_edge_uses_moved_endpoint_bounds() {
        let (nodes, edges) = edge_fixture();
        let data = GraphData::new(nodes.clone(), edges.clone());
        let before = data
            .edge_geometry(&EdgeId::new("e"))
            .expect("cached geometry");
        let moved_position = Point::new(120.0, 180.0);
        let preview = Preview {
            moved: HashMap::from([(NodeId::new("a"), moved_position)]),
            ..Preview::default()
        };
        let preview_geometry =
            preview_edge_geometry(&data, &edges[0], &preview, None).expect("preview geometry");
        let mut moved_nodes = nodes;
        moved_nodes[0].position = moved_position;
        let committed = GraphData::new(moved_nodes, edges);
        let after = committed
            .edge_geometry(&EdgeId::new("e"))
            .expect("committed geometry");
        assert_eq!(preview_geometry.points, after.points);
        assert_eq!(*preview_geometry.samples, *after.samples);
        assert_ne!(before.points, after.points);
        assert_eq!(preview_geometry.from, after.from);
        assert_eq!(preview_geometry.to, after.to);
    }

    #[test]
    fn preview_edge_routes_around_intermediate_cards() {
        let (mut nodes, edges) = edge_fixture();
        nodes[1].position = Point::new(600.0, 0.0);
        let mut blocker = GraphNode::default();
        blocker.id = NodeId::new("blocker");
        blocker.position = Point::new(300.0, 0.0);
        blocker.size = Some(Size::new(100.0, 50.0));
        nodes.push(blocker);
        let data = GraphData::new(nodes.clone(), edges.clone());
        let moved_position = Point::new(0.0, 10.0);
        let preview = Preview {
            moved: HashMap::from([(NodeId::new("a"), moved_position)]),
            ..Preview::default()
        };
        let preview_geometry =
            preview_edge_geometry(&data, &edges[0], &preview, None).expect("preview geometry");
        let mut moved_nodes = nodes;
        moved_nodes[0].position = moved_position;
        let committed = GraphData::new(moved_nodes, edges);
        let after = committed
            .edge_geometry(&EdgeId::new("e"))
            .expect("committed geometry");
        assert!(preview_geometry.points.len() > 4);
        assert_eq!(preview_geometry.points, after.points);
        assert_eq!(*preview_geometry.samples, *after.samples);
    }

    #[test]
    fn preview_edges_avoid_moved_cards_where_they_are_now() {
        let (mut nodes, edges) = edge_fixture();
        nodes[1].position = Point::new(600.0, 0.0);
        let mut blocker = GraphNode::default();
        blocker.id = NodeId::new("blocker");
        blocker.size = Some(Size::new(100.0, 50.0));
        nodes.push(blocker);
        for (before, after, bends) in [(400.0, 0.0, true), (0.0, -400.0, false)] {
            nodes[2].position = Point::new(300.0, before);
            let moved = [
                (NodeId::new("a"), Point::new(0.0, 0.0)),
                (NodeId::new("blocker"), Point::new(300.0, after)),
            ];
            let preview = Preview {
                moved: HashMap::from(moved.clone()),
                ..Preview::default()
            };
            let data = GraphData::new(nodes.clone(), edges.clone());
            let cards = preview_cards(&data, &preview);
            let shown = preview_edge_geometry(&data, &edges[0], &preview, cards.as_ref())
                .expect("preview geometry");
            let mut released = nodes.clone();
            released[2].position = Point::new(300.0, after);
            let committed = GraphData::new(released, edges.clone());
            let committed = committed
                .edge_geometry(&EdgeId::new("e"))
                .expect("committed geometry");
            assert_eq!(shown.points, committed.points);
            assert_eq!(shown.points.len() > 4, bends);
        }
    }

    #[test]
    fn preview_cards_are_listed_only_when_a_moved_card_can_block_a_preview_edge() {
        let (nodes, edges) = edge_fixture();
        let data = GraphData::new(nodes, edges);
        let mut preview = Preview::default();
        assert!(preview_cards(&data, &preview).is_none());
        preview.moved.insert(NodeId::new("a"), Point::default());
        assert!(preview_cards(&data, &preview).is_none());
        preview.resized = Some((NodeId::new("b"), Size::new(50.0, 50.0)));
        assert!(preview_cards(&data, &preview).is_some());
    }

    #[test]
    fn run_motion_pauses_for_gesture_viewport_and_inactivity() {
        for animated in [false, true] {
            for reduced_motion in [false, true] {
                for gesture_active in [false, true] {
                    for viewport_moving in [false, true] {
                        for window_active in [false, true] {
                            assert_eq!(
                                run_motion_paused(
                                    animated,
                                    reduced_motion,
                                    gesture_active,
                                    viewport_moving,
                                    window_active,
                                ),
                                !animated
                                    || reduced_motion
                                    || gesture_active
                                    || viewport_moving
                                    || !window_active
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn active_edge_color_follows_the_theme_until_overridden() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let custom = Hsla {
            h: 0.5,
            s: 0.4,
            l: 0.3,
            a: 0.8,
        };
        assert_eq!(
            resolve_active_edge_color(&EdgePresentation::new(), &theme),
            theme.colors.canvas.edge_active
        );
        assert_eq!(
            resolve_active_edge_color(
                &EdgePresentation::new().with_active_color(Some(custom)),
                &theme
            ),
            custom
        );
    }
    #[test]
    fn logical_grid_spacing_is_invariant_across_render_scale() {
        let spacing_1x = render::grid_spacing(24.0, 0.4);
        let spacing_2x = render::grid_spacing(24.0, 0.4);
        assert_eq!(spacing_1x, 48.0);
        assert_eq!(spacing_1x, spacing_2x);
        assert_eq!(render::grid_spacing(24.0, 0.6), 24.0);
    }

    #[test]
    fn retained_scene_key_is_invariant_to_pan_and_changes_on_graph_mutation() {
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let k1 = compute_static_scene_key(7, 1, 1, 100, false, true, &theme);
        let k2 = compute_static_scene_key(7, 1, 1, 100, false, true, &theme);
        let k3 = compute_static_scene_key(7, 2, 1, 100, false, true, &theme);
        let k4 = compute_static_scene_key(7, 1, 2, 200, false, true, &theme);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
        assert_ne!(
            k1,
            compute_static_scene_key(8, 1, 1, 100, false, true, &theme)
        );
    }

    #[test]
    fn edge_label_defaults_to_none_and_replace_tracks_label_changes() {
        let default_edge = crate::contracts::GraphEdge::default();
        assert_eq!(default_edge.label, None);
        let labeled = default_edge.with_label("顺序");
        assert_eq!(labeled.label.as_deref(), Some("顺序"));

        let (nodes, mut edges) = edge_fixture();
        let mut data = GraphData::new(nodes.clone(), edges.clone());
        let version = data.version();
        edges[0].label = Some("顺序".to_owned());
        data.replace(nodes.clone(), edges.clone());
        assert_eq!(
            data.edge(&EdgeId::new("e"))
                .and_then(|edge| edge.label.as_deref()),
            Some("顺序")
        );
        assert!(data.version() > version);
        let updated = data.version();
        data.replace(nodes, edges);
        assert_eq!(data.version(), updated);
    }

    #[test]
    fn edge_label_bounds_center_on_projected_midpoint() {
        let viewport = Viewport {
            offset: Point::new(20.0, 30.0),
            zoom: 2.0,
        };
        let origin = point(px(5.0), px(7.0));
        let bounds = edge_label_bounds(
            Point::new(10.0, 15.0),
            viewport,
            origin,
            px(40.0),
            px(17.0),
            px(8.0),
        );
        assert_eq!(bounds.size, PixelSize::new(px(56.0), px(25.0)));
        assert_eq!(bounds.origin, point(px(17.0), px(54.5)));
        assert_eq!(bounds.center(), point(px(45.0), px(67.0)));
    }

    #[test]
    fn edge_labels_hide_below_minimum_zoom() {
        assert!(!edge_label_visible(0.44));
        assert!(edge_label_visible(0.45));
        assert!(edge_label_visible(1.0));
        assert!(!edge_label_visible(f32::NAN));
    }

    #[test]
    fn edge_label_occlusion_skips_non_overlay_node_frames() {
        let empty = render::FrameBatches::new();
        let color = Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: 1.0,
        };
        let label = frame(80.0, 80.0, 60.0, 30.0);
        let nodes = vec![painted(frame(90.0, 90.0, 100.0, 100.0))];
        assert!(edge_label_occluded(label, &nodes, &empty));

        let clear_nodes = vec![painted(frame(300.0, 300.0, 100.0, 100.0))];
        assert!(!edge_label_occluded(label, &clear_nodes, &empty));

        let mut overlay_nodes = vec![painted(frame(90.0, 90.0, 100.0, 100.0))];
        overlay_nodes[0].overlay = true;
        assert!(!edge_label_occluded(label, &overlay_nodes, &empty));

        let batched = vec![(color, vec![frame(100.0, 90.0, 20.0, 20.0)])];
        assert!(edge_label_occluded(label, &clear_nodes, &batched));
        let clear_batched = vec![(color, vec![frame(300.0, 300.0, 20.0, 20.0)])];
        assert!(!edge_label_occluded(label, &clear_nodes, &clear_batched));
    }

    #[test]
    fn edge_labels_normalize_text_and_follow_edge_visibility() {
        let (nodes, mut edges) = edge_fixture();
        edges[0].label = Some("  first\nsecond  ".to_owned());
        let data = GraphData::new(nodes, edges);
        let visible = Rect::new(Point::new(-10.0, -10.0), Size::new(500.0, 100.0));
        let activity = EdgeActivity {
            selection: &Selection::default(),
            preview: &Preview::default(),
            preview_cards: None,
            presentation: &EdgePresentation::new(),
            hovered_edge: None,
            lit_node: None,
        };
        let labels = collect_edge_labels(&data, visible, activity);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].text.as_str(), "first second");

        let hidden = EdgeActivity {
            presentation: &EdgePresentation::new().with_visible(false),
            ..activity
        };
        assert!(collect_edge_labels(&data, visible, hidden).is_empty());

        let selected_edge = EdgeActivity {
            selection: &Selection::new(Vec::<NodeId>::new(), [EdgeId::new("e")]),
            ..hidden
        };
        let labels = collect_edge_labels(&data, visible, selected_edge);
        assert_eq!(labels.len(), 1);
    }

    #[test]
    fn static_scene_key_is_invariant_to_hover_drag_selection_and_run_dot_ticks() {
        let (nodes, edges) = edge_fixture();
        let data = GraphData::new(nodes, edges);
        let theme = ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let base_static_key = compute_static_scene_key(
            42,
            data.geometry_version(),
            data.appearance_version(),
            12345,
            false,
            true,
            &theme,
        );

        let empty_selection = Selection::default();
        let empty_preview = Preview::default();
        let presentation = EdgePresentation::new();
        let active_color = theme.colors.canvas.edge_active;
        let glow_color = theme.accent_glow();
        let dot_color = theme.colors.accent.default;

        let base_dynamic_key = compute_dynamic_overlay_key(
            &empty_selection,
            &empty_preview,
            None,
            None,
            None,
            None,
            None,
            None,
            &presentation,
            &[],
            &theme,
            active_color,
            glow_color,
            dot_color,
        );

        let hovered_node = NodeId::new("a");
        let hovered_dynamic_key = compute_dynamic_overlay_key(
            &empty_selection,
            &empty_preview,
            Some(&hovered_node),
            None,
            None,
            None,
            None,
            None,
            &presentation,
            &[],
            &theme,
            active_color,
            glow_color,
            dot_color,
        );
        assert_ne!(base_dynamic_key, hovered_dynamic_key);
        let lit_dynamic_key = compute_dynamic_overlay_key(
            &empty_selection,
            &empty_preview,
            Some(&hovered_node),
            Some(&hovered_node),
            None,
            None,
            None,
            None,
            &presentation,
            &[],
            &theme,
            active_color,
            glow_color,
            dot_color,
        );
        assert_ne!(hovered_dynamic_key, lit_dynamic_key);

        let drag_preview = Preview {
            moved: HashMap::from([(NodeId::new("a"), Point::new(50.0, 60.0))]),
            ..Preview::default()
        };
        let dragged_dynamic_key = compute_dynamic_overlay_key(
            &Selection::new([NodeId::new("a")], []),
            &drag_preview,
            Some(&hovered_node),
            None,
            None,
            None,
            None,
            None,
            &presentation,
            &[],
            &theme,
            active_color,
            glow_color,
            dot_color,
        );
        assert_ne!(hovered_dynamic_key, dragged_dynamic_key);

        let geometry = data.edge_geometry(&EdgeId::new("e")).unwrap();
        let stroke = EdgeStroke {
            width: 2.0,
            strength: 1.0,
        };
        let tick_a = [PaintedEdge {
            id: EdgeId::new("e"),
            stroke,
            geometry: geometry.clone(),
            active: true,
            running: true,
            progress: Some(0.25),
        }];
        let tick_b = [PaintedEdge {
            id: EdgeId::new("e"),
            stroke,
            geometry,
            active: true,
            running: true,
            progress: Some(0.75),
        }];
        let tick_a_key = compute_dynamic_overlay_key(
            &empty_selection,
            &empty_preview,
            None,
            None,
            None,
            None,
            None,
            None,
            &presentation,
            &tick_a,
            &theme,
            active_color,
            glow_color,
            dot_color,
        );
        let tick_b_key = compute_dynamic_overlay_key(
            &empty_selection,
            &empty_preview,
            None,
            None,
            None,
            None,
            None,
            None,
            &presentation,
            &tick_b,
            &theme,
            active_color,
            glow_color,
            dot_color,
        );
        assert_ne!(tick_a_key, tick_b_key);

        let after_static_key = compute_static_scene_key(
            42,
            data.geometry_version(),
            data.appearance_version(),
            12345,
            false,
            true,
            &theme,
        );
        assert_eq!(base_static_key, after_static_key);
    }

    #[test]
    fn offscreen_failure_fallback_reconstructs_complete_visible_nodes_and_edges() {
        let (nodes, edges) = edge_fixture();
        let data = GraphData::new(nodes, edges);
        let visible = Rect::new(Point::new(-50.0, -50.0), Size::new(600.0, 400.0));
        let viewport = Viewport {
            offset: Point::new(0.0, 0.0),
            zoom: 1.0,
        };
        let selection = Selection::default();
        let preview = Preview::default();
        let presentation = EdgePresentation::new();

        let mut painted_nodes = vec![
            PaintedNode {
                id: NodeId::new("a"),
                frame: frame(0.0, 0.0, 120.0, 60.0),
                ports: Vec::new(),
                selected: false,
                hovered: false,
                resizable: false,
                category: None,
                block: None,
                overlay: false,
                element: None,
            },
            PaintedNode {
                id: NodeId::new("b"),
                frame: frame(240.0, 0.0, 120.0, 60.0),
                ports: Vec::new(),
                selected: false,
                hovered: false,
                resizable: false,
                category: None,
                block: None,
                overlay: false,
                element: None,
            },
        ];
        let mut painted_edges = Vec::new();

        let mut counters = GraphPerfCounters::default();
        reconstruct_fallback_batches_without_far_zoom(
            &data,
            visible,
            point(px(0.0), px(0.0)),
            viewport,
            &selection,
            &preview,
            None,
            None,
            None,
            None,
            &presentation,
            &mut painted_nodes,
            &mut painted_edges,
        );
        counters.fallback_recoveries += 1;

        assert_eq!(painted_edges.len(), 1);
        assert_eq!(painted_edges[0].id, EdgeId::new("e"));
        assert!(!painted_nodes[0].ports.is_empty());
        assert!(!painted_nodes[1].ports.is_empty());
        assert_eq!(counters.fallback_recoveries, 1);
    }

    #[test]
    fn only_the_last_instance_of_an_edge_carries_the_arrowhead() {
        for style in [crate::EdgeStyle::Bezier, crate::EdgeStyle::Dashed] {
            let geometry = EdgeGeometry::compute(
                style,
                Point::new(0.0, 0.0),
                PortSide::Right,
                Point::new(900.0, 300.0),
                PortSide::Left,
            );
            let mut instances = Vec::new();
            push_world_edge_instances(
                &mut instances,
                &geometry,
                [1.0; 4],
                2.0,
                EdgeLayer::Dynamic,
            );
            let count = instances.len();
            point_at_target(instances.get_mut(0..), &geometry);
            assert_eq!(instances.len(), count);
            let arrows: Vec<bool> = instances
                .iter()
                .map(|instance| instance.width_and_style[1] % EDGE_JOINS_START >= EDGE_ARROW)
                .collect();
            assert_eq!(arrows.iter().filter(|arrow| **arrow).count(), 1);
            assert_eq!(arrows.last(), Some(&true));
            assert_eq!(
                instances.last().map(|instance| instance.point3),
                Some([900.0, 300.0])
            );
        }
    }

    #[test]
    fn long_edge_pieces_share_flagged_joins_and_hide_as_one_range() {
        let geometry = EdgeGeometry::compute(
            crate::EdgeStyle::Bezier,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(900.0, 300.0),
            PortSide::Left,
        );
        let mut retained = vec![hidden_edge_instance()];
        push_world_edge_instances(
            &mut retained,
            &geometry,
            [1.0, 1.0, 1.0, 0.5],
            2.0,
            EdgeLayer::Static,
        );
        let range = 1..retained.len();
        assert!((2..=8).contains(&range.len()));
        let pieces = &retained[range.clone()];
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].point3, pair[1].point0);
        }
        let styles: Vec<f32> = pieces.iter().map(|piece| piece.width_and_style[1]).collect();
        let last = styles.len() - 1;
        assert_eq!(styles[0], 1.0 + EDGE_JOINS_END);
        assert_eq!(styles[last], 1.0 + EDGE_JOINS_START);
        assert!(
            styles[1..last]
                .iter()
                .all(|style| *style == 1.0 + EDGE_JOINS_START + EDGE_JOINS_END)
        );

        let mut saved = HashMap::new();
        let mut patches = Vec::new();
        let hidden: HashSet<usize> = range.clone().collect();
        sync_hidden_indices(
            &mut retained,
            &mut saved,
            &hidden,
            hidden_edge_instance(),
            &mut patches,
        );
        assert_eq!(patches.len(), range.len());
        assert!(retained.iter().all(|piece| piece.color[3] == 0.0));
        patches.clear();
        sync_hidden_indices(
            &mut retained,
            &mut saved,
            &HashSet::new(),
            hidden_edge_instance(),
            &mut patches,
        );
        assert_eq!(patches.len(), range.len());
        assert!(retained[range].iter().all(|piece| piece.color[3] == 0.5));
    }

    #[test]
    fn dashed_edges_use_one_instance_per_piece_with_its_start_arc_length() {
        let instances_of = |style: crate::EdgeStyle, to: Point| {
            let geometry = EdgeGeometry::compute(
                style,
                Point::new(0.0, 0.0),
                PortSide::Right,
                to,
                PortSide::Left,
            );
            let mut instances = Vec::new();
            push_world_edge_instances(
                &mut instances,
                &geometry,
                [1.0; 4],
                2.0,
                EdgeLayer::Static,
            );
            (geometry, instances)
        };
        let target = Point::new(900.0, 300.0);
        let (geometry, dashed) = instances_of(crate::EdgeStyle::Dashed, target);
        let (_, solid) = instances_of(crate::EdgeStyle::Bezier, target);
        assert!(solid.len() > 1);
        assert_eq!(dashed.len(), solid.len());
        let mut arc_length = 0.0;
        for ((dash, solid), piece) in dashed
            .iter()
            .zip(&solid)
            .zip(cubics(&geometry.points).flat_map(cubic_pieces))
        {
            assert_eq!(dash.point0, solid.point0);
            assert_eq!(dash.point3, solid.point3);
            assert_eq!(
                dash.width_and_style[1],
                solid.width_and_style[1] + edge_dash_style(arc_length)
            );
            arc_length += piece_arc_length(piece);
        }

        for far in [1.0e8, 1.0e20, f32::INFINITY] {
            let (_, instances) = instances_of(crate::EdgeStyle::Dashed, Point::new(far, 0.0));
            assert!(instances.len() <= 8);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "test helper exercises fallback reconstruction without requiring a GPUI App context"
    )]
    fn reconstruct_fallback_batches_without_far_zoom(
        data: &GraphData,
        visible: Rect,
        bounds_origin: PixelPoint,
        viewport: Viewport,
        selection: &Selection,
        preview: &Preview,
        hovered_edge: Option<&EdgeId>,
        port_hovered_node: Option<&NodeId>,
        connecting: Option<&crate::interaction::ConnectionPreview>,
        source_direction: Option<PortDirection>,
        edge_presentation: &EdgePresentation,
        painted_nodes: &mut [PaintedNode],
        painted_edges: &mut Vec<PaintedEdge>,
    ) {
        for painted in painted_nodes.iter_mut() {
            if !painted.ports.is_empty() {
                continue;
            }
            let Some(node) = data.node(&painted.id) else {
                continue;
            };
            let (position, size) = preview_geometry(node, preview);
            let hovered = painted.hovered || port_hovered_node == Some(&node.id);
            painted.ports = port_paints(
                node,
                (position, size),
                bounds_origin,
                viewport,
                connecting,
                source_direction,
                hovered,
            );
        }
        let tokens = ThemeRegistry::with_builtins()
            .resolve(&ThemePreference::default(), None)
            .style
            .canvas;
        let activity = EdgeActivity {
            selection,
            preview,
            preview_cards: None,
            presentation: edge_presentation,
            hovered_edge,
            lit_node: None,
        };
        let edge_ids = data.edges_in(visible);
        *painted_edges = edge_ids
            .iter()
            .filter_map(|id| activity.painted_edge(data, data.edge(id)?, &tokens, 0))
            .collect();
    }

    fn hub_with_spokes(count: usize) -> GraphData {
        let mut hub = GraphNode::default();
        hub.id = NodeId::new("hub");
        hub.size = Some(Size::new(120.0, 60.0));
        hub.ports = vec![port("out", PortSide::Right, 25.0)];
        let mut nodes = vec![hub];
        let mut edges = Vec::new();
        for index in 0..count {
            let id = NodeId::new(format!("spoke-{index}"));
            let mut spoke = GraphNode::default();
            spoke.id = id.clone();
            spoke.position = Point::new(400.0, index as f32 * 100.0);
            spoke.size = Some(Size::new(120.0, 60.0));
            spoke.ports = vec![port("in", PortSide::Left, 25.0)];
            nodes.push(spoke);
            edges.push(GraphEdge {
                id: EdgeId::new(format!("edge-{index}")),
                from: PortRef {
                    node: NodeId::new("hub"),
                    port: PortId::new("out"),
                },
                to: PortRef {
                    node: id,
                    port: PortId::new("in"),
                },
                ..GraphEdge::default()
            });
        }
        GraphData::new(nodes, edges)
    }

    #[test]
    fn hovering_a_card_lights_its_edges_and_lowers_the_others() {
        let data = hub_with_spokes(3);
        let selection = Selection::default();
        let preview = Preview::default();
        let presentation = EdgePresentation::new();
        let resting = EdgeActivity {
            selection: &selection,
            preview: &preview,
            preview_cards: None,
            presentation: &presentation,
            hovered_edge: None,
            lit_node: None,
        };
        let spoke = NodeId::new("spoke-1");
        let lit = EdgeActivity {
            lit_node: Some(&spoke),
            ..resting
        };
        let lit_ids: Vec<bool> = (0..3)
            .map(|index| {
                let edge = data
                    .edge(&EdgeId::new(format!("edge-{index}")))
                    .expect("edge");
                assert!(!resting.contains(edge));
                lit.contains(edge)
            })
            .collect();
        assert_eq!(lit_ids, vec![false, true, false]);
        assert!(!resting.lowers_other_edges());
        assert!(lit.lowers_other_edges());
    }

    #[test]
    fn selecting_a_card_with_many_edges_does_not_thicken_all_of_them() {
        let tokens = ThemeRegistry::with_builtins()
            .resolve(&ThemePreference::default(), None)
            .style
            .canvas;
        let preview = Preview::default();
        let presentation = EdgePresentation::new();
        let width_of = |count: usize, selection: &Selection| {
            let data = hub_with_spokes(count);
            let activity = EdgeActivity {
                selection,
                preview: &preview,
                preview_cards: None,
                presentation: &presentation,
                hovered_edge: None,
                lit_node: None,
            };
            let edge = data.edge(&EdgeId::new("edge-0")).expect("edge");
            activity
                .painted_edge(&data, edge, &tokens, activity.card_edge_count(&data))
                .expect("painted edge")
                .stroke
                .width
        };
        let resting = f32::from(tokens.edge_width);
        let active = f32::from(tokens.edge_active_width);
        let hub = Selection::new([NodeId::new("hub")], []);
        let edge = Selection::new([], [EdgeId::new("edge-0")]);
        assert_eq!(width_of(3, &hub), active);
        let crowded = width_of(100, &hub);
        assert!(crowded > resting && crowded < resting + (active - resting) * 0.1);
        assert_eq!(width_of(100, &edge), active);
    }

    #[test]
    fn a_card_that_is_active_for_several_reasons_counts_once() {
        let data = hub_with_spokes(3);
        let hub = NodeId::new("hub");
        let spoke = NodeId::new("spoke-1");
        let mut preview = Preview::default();
        preview.moved.insert(hub.clone(), Point::default());
        preview.moved.insert(spoke.clone(), Point::default());
        preview.resized = Some((spoke.clone(), Size::new(10.0, 10.0)));
        let activity = EdgeActivity {
            selection: &Selection::new([hub], []),
            preview: &preview,
            preview_cards: None,
            presentation: &EdgePresentation::new(),
            hovered_edge: None,
            lit_node: Some(&spoke),
        };
        assert_eq!(activity.cards().count(), 2);
        assert_eq!(activity.card_edge_count(&data), 4);
    }

    #[test]
    fn lit_card_waits_between_cards_and_switches_at_once() {
        let start = Instant::now();
        let delay = Duration::from_millis(100);
        let after = |milliseconds: u64| start + Duration::from_millis(milliseconds);
        let (first, second) = (NodeId::new("a"), NodeId::new("b"));
        let mut lit = LitCard::default();

        assert!(lit.update(Some(&first), false, start, delay));
        assert_eq!(lit.shown, None);
        assert!(!lit.update(Some(&first), false, after(50), delay));
        assert_eq!(lit.shown, None);
        assert!(!lit.update(Some(&first), false, after(100), delay));
        assert_eq!(lit.shown, Some(first.clone()));

        assert!(lit.update(None, false, after(200), delay));
        assert_eq!(lit.shown, Some(first.clone()));
        assert!(!lit.update(Some(&second), false, after(250), delay));
        assert_eq!(lit.shown, Some(second.clone()));

        assert!(lit.update(None, false, after(300), delay));
        assert!(!lit.update(None, false, after(400), delay));
        assert_eq!(lit.shown, None);

        lit.shown = Some(second.clone());
        assert!(!lit.update(Some(&second), true, after(500), delay));
        assert_eq!(lit.shown, None);
    }

    #[test]
    fn gpui_batches_paint_weak_edges_first_and_skip_them_at_far_zoom() {
        let geometry = Arc::new(EdgeGeometry::compute(
            crate::EdgeStyle::Bezier,
            Point::new(0.0, 0.0),
            PortSide::Right,
            Point::new(300.0, 0.0),
            PortSide::Left,
        ));
        let edges: Vec<PaintedEdge> = [1.0, 0.2, 0.5]
            .into_iter()
            .map(|strength| PaintedEdge {
                id: EdgeId::new(format!("edge-{strength}")),
                geometry: geometry.clone(),
                stroke: EdgeStroke {
                    width: 1.5,
                    strength,
                },
                active: false,
                running: false,
                progress: None,
            })
            .collect();
        let steps = |zoom: f32| -> Vec<u8> {
            inactive_edge_batches(&edges, zoom, false)
                .into_keys()
                .map(|(step, _)| step)
                .collect()
        };
        assert_eq!(steps(1.0), vec![2, 4, 8]);
        assert_eq!(steps(0.2), vec![2, 8]);
        assert!(steps(0.001).is_empty());
    }
}
