use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use node_graph::{
    EdgePresentation, GraphConfig, GraphController, GraphData, GraphEvent, GraphTarget, GraphTool,
    MiniMap, NodeGraph, Rect, Selection, Viewport,
};
use rust_i18n::t;
use theme::TypographyRole;

use crate::canvas::node_card::{
    NodeCardAction, NodeCardRenderer, NodePlayback, NodePlaybackPlayer,
};
use crate::canvas::nodes::{NodeKind, is_generation_node};
use crate::canvas::projection::{
    COLOR_BLOCK_MAX_ZOOM, CanvasProjection, NodeMedia, ReferenceIndex, RunEdgeStarts,
};
use crate::design::icons::{Concept, concept, node_kind};
use crate::design::media::audio::AudioPlayer;
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::frame::MediaFit;
use crate::design::media::generation::GenerationStatus;
use crate::design::media::playback::{
    PlaybackOrigin, PlaybackSource, open_external_source, resolve_source_path, reveal_source,
};
use crate::design::media::video::VideoPlayer;
use crate::design::{
    AppMenu, AppMenuItem, ArtTone, Celebration, CelebrationGate, EmptyState, EmptyStateVariant,
    FIRST_PROJECT, FloatingToolbar, GenerativeArt, IconButton, Row, SearchField, Surface,
    SurfaceVariant, ToolbarSeparator, action_button, celebrate_first_generation, input_style,
    typography,
};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const MEDIA_CACHE_BUDGET: usize = 256 << 20;
const VIEWPORT_COMMIT_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);
const NUDGE_STEP: f32 = 1.0;
const NUDGE_FAST: f32 = 10.0;

actions!(
    openflow_canvas,
    [
        CanvasAddNode,
        CanvasDuplicate,
        CanvasDelete,
        CanvasUndo,
        CanvasRedo
    ]
);

pub struct CanvasPanel {
    canvas_id: app::CanvasId,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,

    graph: Entity<GraphData>,
    controller: GraphController,
    projection: Rc<RefCell<CanvasProjection>>,
    selection: Selection,
    viewport: Viewport,

    node_card: NodeCardRenderer,
    thumbnails: Entity<ThumbnailCache>,
    media_signature: Rc<RefCell<Option<u64>>>,
    run_edges: RunEdgeStarts,
    focus_handle: FocusHandle,
    has_canvas: bool,
    viewport_moving: bool,
    viewport_task: Option<Task<()>>,
    surface_size: Rc<Cell<Option<(f32, f32)>>>,
    surface_origin: Rc<Cell<Option<(f32, f32)>>>,
    zoom: Entity<ZoomPercent>,
    add_node_menu: Entity<AddNodeMenu>,
    composer: Option<Entity<InputState>>,
    add_node_at: Option<app::Point>,
    add_node_open: bool,
    snap_to_grid: bool,
    celebrated: bool,
    tool: GraphTool,
    context_menu: Option<CanvasContextMenu>,
    _context_menu_subscription: Option<Subscription>,
    highlight_cache: HighlightCache,
    hovered: Option<app::NodeId>,
    selected_edge: Option<app::EdgeId>,
    space_blur: Option<Subscription>,
    playback_generation: u64,
    playback_task: Option<Task<()>>,
    playback_target: Option<app::NodeId>,
    _thumbnails_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl CanvasPanel {
    pub fn new(
        canvas_id: app::CanvasId,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        counters: std::sync::Arc<crate::perf::WorkloadCounters>,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = app_state.read(cx).handle().canvas_view(&canvas_id).ok();
        let has_canvas = view.is_some();
        let doc = view.as_ref().map(|view| view.shared_document());
        let graph = cx.new(|_| GraphData::new(Vec::new(), Vec::new()));
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|_| ThumbnailCache::new(handle.clone(), MEDIA_CACHE_BUDGET));
        let focus_handle = cx.focus_handle().tab_stop(true);
        let panel_handle = cx.weak_entity();
        let actions_handle = panel_handle.clone();
        let node_card = NodeCardRenderer::new(thumbnails.clone(), handle, focus_handle.clone(), cx)
            .with_actions(Rc::new(move |action, node_id, window, cx| {
                if let Some(panel) = actions_handle.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.handle_node_action(action, node_id, window, cx);
                    });
                }
            }))
            .with_scrub_notify(Rc::new({
                let panel_handle = panel_handle.clone();
                move |_, cx| {
                    if let Some(panel) = panel_handle.upgrade() {
                        panel.update(cx, |_, cx| cx.notify());
                    }
                }
            }))
            .with_playback_action(Rc::new({
                let panel_handle = panel_handle.clone();
                move |node, window, cx| {
                    if let Some(panel) = panel_handle.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.toggle_node_playback(node.clone(), window, cx);
                        });
                    }
                }
            }));
        let theme = cx.global::<theme::AppTheme>();
        let node_padding = f32::from(theme.style.space.node_padding);
        let small = theme.style.size_metrics(gpui_kit::component::Size::XSmall);
        let caption = theme
            .style
            .typography(TypographyRole::Caption, theme.style.default_size)
            .line_height;
        let port_inset = node_padding
            + f32::from(small.button_height) * 1.5
            + f32::from(theme.style.space.control_gap) * 2.0
            + f32::from(caption);
        let mut projection = CanvasProjection::with_port_inset(counters.clone(), port_inset);
        if let Some(doc) = doc.as_deref() {
            projection.sync_full(doc, &graph, cx);
        }
        let viewport = doc
            .as_ref()
            .map(|doc| {
                let viewport = doc.viewport();
                let mut converted = Viewport::default();
                converted.offset = node_graph::Point::new(viewport.x() as f32, viewport.y() as f32);
                converted.zoom = viewport.zoom() as f32;
                converted
            })
            .unwrap_or_default();
        let zoom = cx.new(|_| ZoomPercent::new(percent_of(viewport.zoom)));
        let add_node_menu = cx.new(|_| AddNodeMenu::new());
        cx.bind_keys([
            KeyBinding::new("tab", CanvasAddNode, Some("Canvas")),
            KeyBinding::new("delete", CanvasDelete, Some("Canvas")),
            KeyBinding::new("backspace", CanvasDelete, Some("Canvas")),
        ]);
        let canvas_context = Rc::new(KeyBindingContextPredicate::Identifier("Canvas".into()));
        for (keystrokes, action) in [
            ("secondary-d", Box::new(CanvasDuplicate) as Box<dyn Action>),
            ("secondary-z", Box::new(CanvasUndo) as Box<dyn Action>),
            ("secondary-shift-z", Box::new(CanvasRedo) as Box<dyn Action>),
        ] {
            match KeyBinding::load(
                keystrokes,
                action,
                Some(canvas_context.clone()),
                false,
                None,
                cx,
            ) {
                Ok(binding) => cx.bind_keys([binding]),
                Err(error) => {
                    logging::warn!(keystrokes, reason = ?error, "canvas key binding rejected");
                }
            }
        }
        let panel = Self {
            canvas_id,
            app_state: app_state.clone(),
            prefs,
            graph,
            controller: GraphController::new(),
            projection: Rc::new(RefCell::new(projection)),
            selection: Selection::default(),
            viewport,
            node_card,
            thumbnails,
            media_signature: Rc::new(RefCell::new(None)),
            run_edges: RunEdgeStarts::new(),
            focus_handle,
            has_canvas,
            viewport_moving: false,
            viewport_task: None,
            surface_size: Rc::new(Cell::new(None)),
            surface_origin: Rc::new(Cell::new(None)),
            zoom,
            add_node_menu: add_node_menu.clone(),
            composer: None,
            add_node_at: None,
            add_node_open: false,
            snap_to_grid: false,
            celebrated: false,
            tool: GraphTool::Select,
            context_menu: None,
            _context_menu_subscription: None,
            highlight_cache: HighlightCache::default(),
            hovered: None,
            selected_edge: None,
            space_blur: None,
            playback_generation: 0,
            playback_task: None,
            playback_target: None,
            _thumbnails_subscription: None,
            _subscriptions: Vec::new(),
        };
        let mut panel = panel;
        panel.seed_run_edges(cx);
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            this.handle_state_event(event, cx);
        });
        panel._subscriptions.push(subscription);
        panel._thumbnails_subscription =
            Some(cx.observe(&panel.thumbnails, |_, _, cx| cx.notify()));
        let subscription = cx.observe(panel.node_card.extractor(), |_, _, cx| cx.notify());
        panel._subscriptions.push(subscription);
        let subscription = cx.subscribe(&add_node_menu, |this, _, event: &AddNodePicked, cx| {
            this.add_node(event.node_type, event.label.clone(), cx);
        });
        panel._subscriptions.push(subscription);
        let subscription = cx.subscribe(&add_node_menu, |this, _, _: &AddNodeCancelled, cx| {
            this.close_add_node_menu(cx);
        });
        panel._subscriptions.push(subscription);
        panel
    }

    fn handle_state_event(&mut self, event: &AppStateEvent, cx: &mut Context<Self>) {
        match event {
            AppStateEvent::CanvasChanged { canvas, change } if *canvas == self.canvas_id => {
                if let Ok(view) = self
                    .app_state
                    .read(cx)
                    .handle()
                    .canvas_view(&self.canvas_id)
                {
                    self.projection.borrow_mut().apply_change(
                        view.document(),
                        change,
                        &self.graph,
                        cx,
                    );
                    self.has_canvas = true;
                    self.refresh_run_edges(cx);
                    cx.notify();
                }
            }
            AppStateEvent::NodeRunBatchUpdated { canvas, nodes } if *canvas == self.canvas_id => {
                let previous = nodes
                    .iter()
                    .filter_map(|node| {
                        let projection = self.projection.borrow();
                        let view = projection.view_model(node)?;
                        Some((node.clone(), view.generation))
                    })
                    .collect::<Vec<_>>();
                if let Ok(states) = self
                    .app_state
                    .read(cx)
                    .handle()
                    .node_run_states(&self.canvas_id)
                {
                    let updates = states
                        .into_iter()
                        .filter(|(node, _)| nodes.contains(node))
                        .collect::<Vec<_>>();
                    if self.projection.borrow_mut().apply_run_states(&updates) {
                        self.refresh_run_edges(cx);
                        self.celebrate_completed_generation(&previous, nodes, cx);
                        cx.notify();
                    }
                }
            }
            AppStateEvent::SnapshotReplaced | AppStateEvent::ProjectChanged => {
                if let Ok(view) = self
                    .app_state
                    .read(cx)
                    .handle()
                    .canvas_view(&self.canvas_id)
                {
                    self.projection
                        .borrow_mut()
                        .sync_full(view.document(), &self.graph, cx);
                    self.has_canvas = true;
                    self.seed_run_edges(cx);
                    self.reset_media_cache(cx);
                    cx.notify();
                } else {
                    self.has_canvas = false;
                    self.reset_media_cache(cx);
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn seed_run_edges(&mut self, cx: &mut Context<Self>) {
        let running = self.projection.borrow().running_nodes();
        let now = cx.background_executor().now();
        let expired_after = app_theme(cx).style.motion.emphasis;
        let projection = self.projection.borrow();
        self.run_edges
            .seed(running, projection.references(), now, expired_after);
    }

    fn refresh_run_edges(&mut self, cx: &mut Context<Self>) {
        let running = self.projection.borrow().running_nodes();
        let now = cx.background_executor().now();
        let projection = self.projection.borrow();
        self.run_edges.update(running, projection.references(), now);
    }

    fn reset_media_cache(&mut self, cx: &mut Context<Self>) {
        self.stop_node_playback(cx);
        *self.media_signature.borrow_mut() = None;
        self.thumbnails.update(cx, |cache, cx| cache.clear(cx));
        cx.notify();
    }

    pub fn focus_node(
        &mut self,
        node_id: &app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let node = node_graph::NodeId::new(node_id.as_str());
        let panel = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let result = panel.update(cx, |panel, cx| {
                let nodes = vec![node.clone()];
                panel.controller.select_nodes(nodes.clone(), window, cx);
                panel
                    .controller
                    .fit_with_max_zoom(Some(&nodes), 0.4, 1.4, window);
            });
            if let Err(error) = result {
                logging::warn!(reason = ?error, "canvas node focus target closed");
            }
        });
    }

    pub fn canvas_id(&self) -> app::CanvasId {
        self.canvas_id
    }

    pub fn node_count(&self) -> usize {
        self.projection.borrow().node_count()
    }

    pub fn edge_count(&self) -> usize {
        self.projection.borrow().edge_count()
    }

    pub fn zoom_percent(&self) -> u32 {
        percent_of(self.viewport.zoom)
    }

    pub fn zoom_entity(&self) -> Entity<ZoomPercent> {
        self.zoom.clone()
    }

    fn viewport_center(&self) -> Option<app::Point> {
        let (width, height) = self.surface_size.get()?;
        screen_to_world_point(self.viewport, width / 2.0, height / 2.0)
    }

    fn open_add_node_menu(
        &mut self,
        at: Option<app::Point>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_node_at = at;
        self.add_node_menu.update(cx, |menu, cx| {
            menu.ensure_input(window, cx);
            menu.reset(window, cx);
        });
        self.add_node_open = true;
        self.context_menu = None;
        cx.notify();
    }

    fn close_add_node_menu(&mut self, cx: &mut Context<Self>) {
        self.add_node_open = false;
        self.add_node_at = None;
        cx.notify();
    }

    fn celebrate_first_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.celebrated
            || self.prefs.read(cx).first_project_celebrated()
            || self.projection.borrow().node_count() != 0
        {
            return;
        }
        if self.app_state.read(cx).projects().len() != 1 {
            return;
        }
        if CelebrationGate::trigger(FIRST_PROJECT, window, cx) {
            self.celebrated = true;
            self.prefs
                .update(cx, |prefs, cx| prefs.set_first_project_celebrated(true, cx));
            cx.notify();
        }
    }

    fn celebrate_completed_generation(
        &self,
        previous: &[(app::NodeId, Option<GenerationStatus>)],
        nodes: &[app::NodeId],
        cx: &mut Context<Self>,
    ) {
        let completed_glows = nodes
            .iter()
            .filter_map(|node| {
                let projection = self.projection.borrow();
                let view = projection.view_model(node)?;
                if view.generation != Some(GenerationStatus::Succeeded)
                    || !is_generation_node(&view.node_type)
                {
                    return None;
                }
                let before = previous
                    .iter()
                    .find(|(id, _)| id == node)
                    .and_then(|(_, status)| *status);
                (before != Some(GenerationStatus::Succeeded))
                    .then(|| crate::canvas::nodes::generation::glow_id(view))
            })
            .collect::<Vec<_>>();
        if completed_glows.is_empty() {
            return;
        }
        let Some(window) = cx.active_window() else {
            return;
        };
        let prefs = self.prefs.clone();
        let result = window.update(cx, |_, window, cx| {
            if !window.is_window_active() {
                return;
            }
            let now = cx.background_executor().now();
            if !cx.has_global::<CelebrationGate>() {
                cx.set_global(CelebrationGate::new());
            }
            let celebrated = prefs.read(cx).first_generation_celebrated();
            if !celebrated
                && celebrate_first_generation(celebrated, cx.global_mut::<CelebrationGate>(), now)
            {
                prefs.update(cx, |prefs, cx| {
                    prefs.set_first_generation_celebrated(true, cx)
                });
            }
            for glow in completed_glows.into_iter().flatten() {
                if !CelebrationGate::trigger(glow, window, cx) {
                    logging::debug!("generation glow celebration skipped by gate");
                }
            }
        });
        if let Err(error) = result {
            logging::warn!(reason = ?error, "generation celebration window unavailable");
        }
    }

    fn ensure_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = &self.composer {
            input.read(cx).focus_handle(cx).focus(window, cx);
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("canvas.empty.prompt").into_owned())
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    this.submit_composer(value, window, cx);
                }
            },
        );
        self._subscriptions.push(subscription);
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.composer = Some(input);
        cx.notify();
    }

    fn submit_composer(&mut self, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_add_node_menu(None, window, cx);
        let query = value.trim().to_owned();
        if query.is_empty() {
            return;
        }
        self.add_node_menu.update(cx, |menu, cx| {
            menu.set_query(&query, window, cx);
        });
    }

    fn set_tool(&mut self, tool: GraphTool, cx: &mut Context<Self>) {
        if self.tool != tool {
            self.tool = tool;
            cx.notify();
        }
    }

    fn zoom_by(&mut self, factor: f32, window: &mut Window) {
        let target = (self.viewport.zoom * factor).clamp(0.2, 8.0);
        if (target - self.viewport.zoom).abs() < f32::EPSILON {
            return;
        }
        let Some(center) = self.viewport_center() else {
            return;
        };
        let point = node_graph::Point::new(center.x() as f32, center.y() as f32);
        self.controller.center_on(point, Some(target), window);
    }

    fn handle_event(&mut self, event: GraphEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.celebrate_first_project(window, cx);
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        match event {
            GraphEvent::NodesMoved(moves) => {
                let moves = moves
                    .into_iter()
                    .filter_map(|(id, position)| {
                        let id = app::NodeId::parse(id.as_str()).ok()?;
                        let position =
                            app::Point::new(position.x as f64, position.y as f64).ok()?;
                        Some((id, position))
                    })
                    .collect::<Vec<_>>();
                if moves.is_empty() {
                    return;
                }
                cx.spawn(async move |_this, _cx| {
                    if let Err(error) = handle
                        .apply_canvas(&canvas, app::CanvasCommand::MoveNodes { moves })
                        .await
                    {
                        logging::warn!(reason = ?error, "canvas move failed");
                    }
                })
                .detach();
            }
            GraphEvent::NodeResized(id, size) => {
                if let Ok(id) = app::NodeId::parse(id.as_str()) {
                    let size = app::Size::new(size.width as f64, size.height as f64).ok();
                    if let Some(size) = size {
                        cx.spawn(async move |_this, _cx| {
                            if let Err(error) = handle
                                .apply_canvas(
                                    &canvas,
                                    app::CanvasCommand::ResizeNodes {
                                        sizes: vec![(id, size)],
                                    },
                                )
                                .await
                            {
                                logging::warn!(reason = ?error, "canvas resize failed");
                            }
                        })
                        .detach();
                    }
                }
            }
            GraphEvent::Connected { from, to } => {
                let Some(source) = app::NodeId::parse(from.node.as_str()).ok() else {
                    return;
                };
                let Some(target) = app::NodeId::parse(to.node.as_str()).ok() else {
                    return;
                };
                let Ok(connection) = app::NewConnection::new(
                    source,
                    from.port.as_str().to_owned(),
                    target,
                    to.port.as_str().to_owned(),
                ) else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = handle
                        .apply_canvas(
                            &canvas,
                            app::CanvasCommand::Connect {
                                connections: vec![connection],
                            },
                        )
                        .await;
                    if let Some(this) = this.upgrade()
                        && let Err(error) = result
                    {
                        this.update(cx, |_panel, cx| {
                            ErrorCenter::report("canvas.connect", error, cx);
                        });
                    }
                })
                .detach();
            }
            GraphEvent::EdgeRemoveRequested(ids) => {
                let ids = ids
                    .into_iter()
                    .filter_map(|id| app::EdgeId::parse(id.as_str()).ok())
                    .collect::<Vec<_>>();
                if ids.is_empty() {
                    return;
                }
                self.delete_edges(ids, cx);
            }
            GraphEvent::SelectionChanged(selection) => {
                self.selection = selection;
                let selected = self.selection_nodes();
                if self
                    .playback_target
                    .as_ref()
                    .is_some_and(|node| !selected.contains(node))
                {
                    self.stop_node_playback(cx);
                }
                cx.notify();
            }
            GraphEvent::ViewportChanged(viewport) => {
                self.viewport = viewport;
                self.viewport_moving = true;
                self.viewport_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(VIEWPORT_COMMIT_DEBOUNCE)
                        .await;
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            panel.viewport_moving = false;
                            panel.commit_viewport(cx);
                            cx.notify();
                        });
                    }
                }));
                let percent = self.zoom_percent();
                self.zoom.update(cx, |zoom, cx| zoom.set(percent, cx));
                cx.notify();
            }
            GraphEvent::NodeMeasured(id, size) => {
                if let Ok(id) = app::NodeId::parse(id.as_str())
                    && self
                        .projection
                        .borrow_mut()
                        .apply_node_measured(&id, size, &self.graph, cx)
                {
                    cx.notify();
                }
            }
            GraphEvent::NodeHovered(node) => {
                let hovered = node.and_then(|node| app::NodeId::parse(node.as_str()).ok());
                if self.hovered != hovered {
                    self.hovered = hovered;
                    cx.notify();
                }
            }
            GraphEvent::EdgeActivated(edge) => {
                self.selected_edge = app::EdgeId::parse(edge.as_str()).ok();
                cx.notify();
            }
            GraphEvent::CanvasDoubleClicked { position } => {
                let point = app::Point::new(position.x as f64, position.y as f64).ok();
                self.open_add_node_menu(point, window, cx);
            }
            GraphEvent::ConnectionDropped { position, .. } => {
                let point = app::Point::new(position.x as f64, position.y as f64).ok();
                self.open_add_node_menu(point, window, cx);
            }
            GraphEvent::ContextMenu { target, position } => {
                window.prevent_default();
                self.open_context_menu(target, position, window, cx);
            }
            GraphEvent::Drop { position, payload } => {
                let point = app::Point::new(position.x as f64, position.y as f64).ok();
                let files = match payload {
                    node_graph::DropPayload::Files(files) => files,
                    _ => Vec::new(),
                };
                if let (Some(position), false) = (point, files.is_empty()) {
                    cx.spawn(async move |this, cx| {
                        let result = handle
                            .import_files_to_canvas(&canvas, files, position)
                            .await;
                        if let Some(this) = this.upgrade()
                            && let Err(error) = result
                        {
                            this.update(cx, |_panel, cx| {
                                ErrorCenter::report("canvas.drop", error, cx);
                            });
                        }
                    })
                    .detach();
                }
            }
            GraphEvent::NodeActivated(_)
            | GraphEvent::MiniMapNodeClicked(_)
            | GraphEvent::MiniMapNodeActivated(_)
            | GraphEvent::MiniMapNodeHovered(_) => {}
            _ => {}
        }
    }

    fn commit_viewport(&self, cx: &mut Context<Self>) {
        let Ok(viewport) = app::Viewport::new(
            f64::from(self.viewport.offset.x),
            f64::from(self.viewport.offset.y),
            f64::from(self.viewport.zoom),
        ) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |_this, _cx| {
            if let Err(error) = handle
                .apply_canvas(&canvas, app::CanvasCommand::SetViewport { viewport })
                .await
            {
                logging::warn!(
                    error.code = %error.code(),
                    error.id = %error.id(),
                    "canvas viewport commit rejected"
                );
            }
        })
        .detach();
    }

    fn add_node(&mut self, node_type: &str, label: String, cx: &mut Context<Self>) {
        let position = self.add_node_at.take().or_else(|| self.viewport_center());
        self.add_node_open = false;
        let Some(position) = position else {
            return;
        };
        let node_type = node_type.to_owned();
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |this, cx| {
            let data = serde_json::json!({"label": label});
            let result = handle
                .apply_canvas(
                    &canvas,
                    app::CanvasCommand::AddNode {
                        id: None,
                        node_type,
                        position,
                        data,
                        parent: None,
                    },
                )
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |_panel, cx| {
                    ErrorCenter::report("canvas.add_node", error, cx);
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn handle_node_action(
        &mut self,
        action: NodeCardAction,
        node: &app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            NodeCardAction::Refresh => self.run_node(node, cx),
            NodeCardAction::Remove => self.remove_node(node, window, cx),
            NodeCardAction::More => self.open_node_context_menu(node, window, cx),
        }
    }

    fn remove_node(&mut self, node: &app::NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        let Ok(view) = handle.canvas_view(&canvas) else {
            return;
        };
        let expected_revision = view.content_revision() + 1;
        let title = self
            .projection
            .borrow()
            .view_model(node)
            .map(crate::canvas::node_card::display_title)
            .unwrap_or_default();
        let ids = vec![node.clone()];
        let name = title.as_ref();
        let message = t!("node.action.deleted", name = name).into_owned();
        let undo_label = t!("node.action.undo").into_owned();
        let changed_label = t!("node.action.undo_changed").into_owned();
        cx.spawn_in(window, async move |panel, cx| {
            let result = handle
                .apply_canvas(&canvas, app::CanvasCommand::DeleteNodes { ids })
                .await;
            if let Err(error) = result {
                if let Err(report) = panel.update_in(cx, |_panel, _window, cx| {
                    ErrorCenter::report("canvas.delete", error, cx);
                }) {
                    logging::debug!(reason = ?report, "canvas delete report dropped");
                }
                return;
            }
            let undo_handle = handle.clone();
            let undo_canvas = canvas;
            let undo_panel = panel.clone();
            if let Err(error) = panel.update_in(cx, move |_panel, window, cx| {
                crate::design::toast::Toast::success(message)
                    .action(undo_label, move |window, cx| {
                        let revision = undo_panel
                            .read_with(cx, |panel, cx| {
                                panel
                                    .app_state
                                    .read(cx)
                                    .handle()
                                    .canvas_view(&undo_canvas)
                                    .ok()
                                    .map(|view| view.content_revision())
                            })
                            .ok()
                            .flatten();
                        if revision != Some(expected_revision) {
                            crate::design::toast::Toast::error(changed_label.clone())
                                .push(window, cx);
                            return;
                        }
                        let handle = undo_handle.clone();
                        let canvas = undo_canvas;
                        cx.spawn(async move |_cx| {
                            if let Err(error) = handle.undo(&canvas).await {
                                logging::warn!(reason = ?error, "canvas undo failed");
                            }
                        })
                        .detach();
                    })
                    .push(window, cx);
                cx.notify();
            }) {
                logging::debug!(reason = ?error, "canvas toast dropped");
            }
        })
        .detach();
    }

    fn run_node(&mut self, node: &app::NodeId, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        match handle.run_canvas(&self.canvas_id, app::RunScope::Node(node.clone())) {
            Ok(task) => {
                logging::info!(task_id = %task.id(), "canvas node run started");
            }
            Err(error) => ErrorCenter::report("canvas.run", error, cx),
        }
        cx.notify();
    }

    fn open_node_context_menu(
        &mut self,
        node: &app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = self
            .app_state
            .read(cx)
            .handle()
            .canvas_view(&self.canvas_id)
            .ok()
            .and_then(|view| view.document().node(node).and_then(|node| node.position()))
            .map(|point| node_graph::Point::new(point.x() as f32, point.y() as f32))
            .unwrap_or_else(|| node_graph::Point::new(0.0, 0.0));
        self.open_context_menu(
            GraphTarget::Node(node_graph::NodeId::new(node.as_str())),
            position,
            window,
            cx,
        );
    }

    fn delete_edges(&mut self, ids: Vec<app::EdgeId>, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_canvas(&canvas, app::CanvasCommand::DeleteEdges { ids })
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |_panel, cx| {
                    ErrorCenter::report("canvas.edge_delete", error, cx);
                });
            }
        })
        .detach();
    }

    fn delete_nodes(&mut self, ids: Vec<app::NodeId>, cx: &mut Context<Self>) {
        if self
            .playback_target
            .as_ref()
            .is_some_and(|node| ids.contains(node))
        {
            self.stop_node_playback(cx);
        }
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_canvas(&canvas, app::CanvasCommand::DeleteNodes { ids })
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |_panel, cx| {
                    ErrorCenter::report("canvas.delete", error, cx);
                });
            }
        })
        .detach();
    }

    fn duplicate_nodes(&mut self, ids: Vec<app::NodeId>, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        let Ok(view) = handle.canvas_view(&canvas) else {
            return;
        };
        let expected_content_revision = view.content_revision();
        let copy_ids = ids
            .iter()
            .map(|id| (id.clone(), app::NodeId::new()))
            .collect::<HashMap<_, _>>();
        cx.spawn(async move |this, cx| {
            let result = handle
                .apply_canvas(
                    &canvas,
                    app::CanvasCommand::DuplicateNodes {
                        ids,
                        copy_ids,
                        data_patches: HashMap::new(),
                        measured: Vec::new(),
                        copy_incoming_edges: false,
                        label_suffix: format!(" - {}", t!("canvas.duplicate.suffix")),
                        fallback_label: t!("canvas.node.label_fallback").into_owned(),
                        expected_content_revision,
                    },
                )
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |_panel, cx| {
                    ErrorCenter::report("canvas.duplicate", error, cx);
                });
            }
        })
        .detach();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let scope = if self.selection.nodes().is_empty() {
            app::ArrangeScope::All
        } else {
            let nodes = self
                .selection
                .nodes()
                .iter()
                .filter_map(|id| app::NodeId::parse(id.as_str()).ok())
                .collect::<Vec<_>>();
            app::ArrangeScope::Grid(nodes)
        };
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |this, cx| {
            let result = handle
                .arrange_canvas(&canvas, scope, Vec::new(), None)
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = result
            {
                this.update(cx, |_panel, cx| {
                    ErrorCenter::report("canvas.arrange", error, cx);
                });
            }
        })
        .detach();
    }

    fn selection_nodes(&self) -> Vec<app::NodeId> {
        self.selection
            .nodes()
            .iter()
            .filter_map(|id| app::NodeId::parse(id.as_str()).ok())
            .collect()
    }

    fn context_menu_nodes(&self, target: &GraphTarget) -> Vec<app::NodeId> {
        let selected = self.selection_nodes();
        let target_node = match target {
            GraphTarget::Node(node) => app::NodeId::parse(node.as_str()).ok(),
            GraphTarget::Canvas | GraphTarget::Edge(_) => None,
            _ => None,
        };
        match target_node {
            Some(node) if !selected.contains(&node) => vec![node],
            _ => selected,
        }
    }

    fn highlighted_edges(&mut self) -> Arc<HashSet<node_graph::EdgeId>> {
        let key = HighlightKey {
            nodes: self.selection_nodes(),
            hovered: self.hovered.clone(),
            fingerprint: self.projection.borrow().references().fingerprint(),
        };
        let references = self.projection.borrow();
        self.highlight_cache.edges(key, references.references())
    }

    fn edge_presentation(&mut self, cx: &mut Context<Self>) -> EdgePresentation {
        let theme = app_theme(cx);
        let highlighted = self.highlighted_edges();
        let active_color = match self.prefs.read(cx).edge_color_mode() {
            "none" => Some(theme.colors.canvas.edge),
            "custom" => parse_color(self.prefs.read(cx).edge_color()),
            _ => Some(theme.colors.canvas.edge_active),
        };
        let animated = self.prefs.read(cx).edge_animation_enabled() && !self.viewport_moving;
        EdgePresentation::new()
            .with_visible(true)
            .with_active_color(active_color)
            .with_highlighted_edges(highlighted)
            .with_running_edges(self.run_edges.running())
            .with_run_starts(self.run_edges.starts())
            .with_animated(animated)
            .with_reduced_motion(cx.reduce_motion())
    }

    fn graph_element(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let projection = Rc::clone(&self.projection);
        let color_projection = Rc::clone(&self.projection);
        let category_projection = Rc::clone(&self.projection);
        let request_projection = Rc::clone(&self.projection);
        let media_signature = Rc::clone(&self.media_signature);
        let thumbnails = self.thumbnails.clone();
        let panel_weak = cx.weak_entity();
        let node_card = self.node_card.clone();
        let playback_card = self.node_card.clone();
        let extraction_projection = Rc::clone(&self.projection);
        let extractor = self.node_card.extractor().clone();
        let mut config = GraphConfig::default();
        config.min_zoom = 0.2;
        config.max_zoom = 8.0;
        config.snap = self.snap_to_grid.then_some(8.0);
        config.tool = self.tool;
        let presentation = self.edge_presentation(cx);
        let this = cx.weak_entity();
        let surface_size = Rc::clone(&self.surface_size);
        let surface_origin = Rc::clone(&self.surface_origin);
        let graph = NodeGraph::new(
            ("canvas-graph", self.canvas_id.as_u64()),
            self.graph.clone(),
        )
        .selection(&self.selection)
        .viewport(self.viewport)
        .config(config)
        .controller(&self.controller)
        .detail_level(CanvasProjection::detail_level)
        .measure_full_detail_only(true)
        .edge_presentation(presentation)
        .far_zoom_blocks(COLOR_BLOCK_MAX_ZOOM, move |id, cx| {
            let category = app::NodeId::parse(id.as_str())
                .ok()
                .and_then(|id| color_projection.borrow().category(&id))
                .unwrap_or(theme::Category::Tool);
            app_theme(cx).category(category)
        })
        .node_category(move |id, _cx| {
            app::NodeId::parse(id.as_str())
                .ok()
                .and_then(|id| category_projection.borrow().category(&id))
        })
        .on_visible_nodes(move |visible, overscan, zoom, window, cx| {
            if let Some(playback) = playback_card.playback()
                && !visible
                    .iter()
                    .any(|id| id.as_str() == playback.node().as_str())
            {
                let playback_card = playback_card.clone();
                let target_node = playback.node().clone();
                let panel = panel_weak.clone();
                window.defer(cx, move |_window, cx| {
                    if let Some(current) = playback_card.playback()
                        && current.node() == &target_node
                    {
                        playback_card.set_playback(None);
                        current.close(cx);
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |_, cx| cx.notify());
                        }
                    }
                });
            }
            let extraction_items = extraction_items_from(&extraction_projection, visible, overscan);
            let active_ids: Vec<ElementId> = extraction_items
                .iter()
                .map(|item| item.id().clone())
                .collect();
            let extraction = extractor.clone();
            window.defer(cx, move |_window, cx| {
                extraction.update(cx, |extractor, cx| {
                    extractor.set_active(active_ids, cx);
                    extractor.request_items(&extraction_items, cx);
                });
            });
            let padding = f32::from(app_theme(cx).style.space.node_padding);
            let cache_read = thumbnails.read(cx);
            let (visible_requests, overscan_requests) = media_requests_from(
                &request_projection,
                visible,
                overscan,
                zoom,
                padding,
                cache_read,
                window,
            );
            let signature = media_signature_of(&visible_requests, &overscan_requests, zoom, window);
            if *media_signature.borrow() == Some(signature) {
                return;
            }
            *media_signature.borrow_mut() = Some(signature);
            let cache = thumbnails.clone();
            let cache_id = cache.entity_id();
            let panel = panel_weak.clone();
            window.defer(cx, move |window, cx| {
                let expected = Some(signature);
                let still_current = panel
                    .read_with(cx, |panel, _| {
                        panel.thumbnails.entity_id() == cache_id
                            && *panel.media_signature.borrow() == expected
                    })
                    .unwrap_or(false);
                if !still_current {
                    return;
                }
                cache.update(cx, |cache, cx| {
                    cache.replace_interest(visible_requests, overscan_requests, window, cx);
                });
            });
        })
        .node_renderer(move |id, _detail, zoom, hovered, selected, window, cx| {
            let Ok(app_id) = app::NodeId::parse(id.as_str()) else {
                return div().into_any_element();
            };
            let view = projection.borrow().view_model(&app_id).cloned();
            let Some(view) = view else {
                return div().into_any_element();
            };
            let tier = CanvasProjection::zoom_tier(zoom);
            let state = crate::canvas::node_card::NodeCardState::new(hovered, selected);
            node_card.render_card(&view, tier, zoom, state, window, cx)
        })
        .on_event(move |event, window, cx| {
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| panel.handle_event(event, window, cx));
            }
        });
        div()
            .size_full()
            .relative()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    surface_size.set(Some((
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    )));
                    surface_origin.set(Some((
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                    )));
                }
            })
            .id("canvas-focus")
            .key_context("Canvas")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &CanvasAddNode, window, cx| {
                this.open_add_node_menu(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CanvasDuplicate, _, cx| {
                let nodes = this.selection_nodes();
                if !nodes.is_empty() {
                    this.duplicate_nodes(nodes, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CanvasDelete, _, cx| {
                let nodes = this.selection_nodes();
                if !nodes.is_empty() {
                    this.delete_nodes(nodes, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CanvasUndo, _, cx| this.undo_recent(cx)))
            .on_action(cx.listener(|this, _: &CanvasRedo, _, cx| this.redo_recent(cx)))
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, window, cx| {
                if event.keystroke.key == "space" {
                    this.controller.set_space_pan(false, window);
                    cx.notify();
                }
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    this.controller
                        .update_drag_modifiers(event.modifiers.alt, window, cx);
                }),
            )
            .child(graph)
            .into_any_element()
    }

    fn playback_node_for_space(&self) -> Option<app::NodeId> {
        let nodes = self.selection_nodes();
        let node = nodes.first()?;
        if nodes.len() != 1 {
            return None;
        }
        let view = self.projection.borrow().view_model(node).cloned()?;
        let media = view.media?;
        (media.has_result
            && matches!(
                media.item.asset_type(),
                app::AssetType::Video | app::AssetType::Audio
            ))
        .then(|| node.clone())
    }

    fn stop_node_playback(&mut self, cx: &mut Context<Self>) {
        self.playback_generation = self.playback_generation.wrapping_add(1);
        self.playback_task = None;
        self.playback_target = None;
        let Some(playback) = self.node_card.playback() else {
            return;
        };
        self.node_card.set_playback(None);
        playback.close(cx);
        cx.notify();
    }

    fn toggle_node_playback(
        &mut self,
        node: app::NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(playback) = self
            .node_card
            .playback()
            .filter(|playback| playback.node() == &node)
        {
            playback.toggle_transport(cx);
            cx.notify();
            return;
        }
        self.stop_node_playback(cx);
        let Some(view) = self.projection.borrow().view_model(&node).cloned() else {
            return;
        };
        let Some(media) = view.media.clone() else {
            return;
        };
        self.playback_target = Some(node.clone());
        let asset_type = media.item.asset_type();
        let source = media.item.source().clone();
        let app = self.node_card.app().clone();
        let generation = self.playback_generation;
        self.playback_task = Some(cx.spawn_in(window, async move |this, cx| {
            let Some(path) = resolve_source_path(Some(&app), &source).await else {
                logging::warn!(
                    node = %node.as_str(),
                    "canvas playback source path unavailable"
                );
                if let Err(error) = this.update_in(cx, |panel, _window, _cx| {
                    if panel.playback_generation == generation {
                        panel.playback_task = None;
                    }
                }) {
                    logging::debug!(reason = ?error, "canvas playback cleanup skipped");
                }
                return;
            };
            let result = this.update_in(cx, |panel, window, cx| {
                if panel.playback_generation != generation {
                    return;
                }
                panel.playback_task = None;
                let external_app = app.clone();
                let external_source = source.clone();
                let open_external = move |_: &mut Window, cx: &mut App| {
                    let app = external_app.clone();
                    let source = external_source.clone();
                    cx.spawn(async move |_| {
                        if let Err(error) = open_external_source(&app, &source).await {
                            logging::warn!(
                                error.code = %error.code(),
                                "canvas media external open failed"
                            );
                        }
                    })
                    .detach();
                };
                let reveal_app = app.clone();
                let reveal_target = source.clone();
                let reveal = move |_: &mut Window, cx: &mut App| {
                    let app = reveal_app.clone();
                    let source = reveal_target.clone();
                    cx.spawn(async move |_| {
                        if let Err(error) = reveal_source(&app, &source).await {
                            logging::warn!(
                                error.code = %error.code(),
                                "canvas media reveal failed"
                            );
                        }
                    })
                    .detach();
                };
                let player_id = ElementId::Name(format!("node-playback-{}", node.as_str()).into());
                let player_source = PlaybackSource::new(path).origin(PlaybackOrigin::Canvas);
                let player = match asset_type {
                    app::AssetType::Video => NodePlaybackPlayer::Video(cx.new(|cx| {
                        VideoPlayer::new(player_id, player_source, window, cx)
                            .play_on_ready()
                            .on_open_external(open_external)
                            .on_reveal(reveal)
                    })),
                    app::AssetType::Audio => NodePlaybackPlayer::Audio(cx.new(|cx| {
                        AudioPlayer::new(player_id, player_source, window, cx)
                            .play_on_ready()
                            .on_open_external(open_external)
                            .on_reveal(reveal)
                    })),
                    _ => return,
                };
                panel
                    .node_card
                    .set_playback(Some(NodePlayback::new(node.clone(), player)));
                cx.notify();
            });
            if let Err(error) = result {
                logging::warn!(reason = ?error, "canvas playback install failed");
            }
        }));
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        match keystroke.key.as_str() {
            "escape" => {
                self.controller.cancel_gesture(window);
                self.add_node_open = false;
                self.add_node_at = None;
                self.context_menu = None;
                self.selected_edge = None;
                cx.notify();
            }
            "space" => {
                if !self.focus_handle.is_focused(window) {
                    return;
                }
                if !keystroke.modifiers.modified() && !event.is_held {
                    if let Some(node) = self.playback_node_for_space() {
                        self.toggle_node_playback(node, window, cx);
                        return;
                    }
                    if self.space_blur.is_none() {
                        self.space_blur =
                            Some(cx.on_blur(&self.focus_handle, window, |this, window, _| {
                                this.controller.set_space_pan(false, window);
                            }));
                    }
                    self.controller.set_space_pan(true, window);
                }
            }
            "left" | "right" | "up" | "down" => {
                let modifiers = keystroke.modifiers;
                if !self.focus_handle.is_focused(window)
                    || modifiers.control
                    || modifiers.alt
                    || modifiers.platform
                    || event.is_held
                {
                    return;
                }
                let step = if modifiers.shift {
                    crate::canvas::panel::NUDGE_FAST
                } else {
                    crate::canvas::panel::NUDGE_STEP
                };
                let delta = match keystroke.key.as_str() {
                    "left" => node_graph::Point::new(-step, 0.0),
                    "right" => node_graph::Point::new(step, 0.0),
                    "up" => node_graph::Point::new(0.0, -step),
                    _ => node_graph::Point::new(0.0, step),
                };
                if self.controller.nudge_selection(delta, window, cx) {
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn toggle_snap(&mut self, cx: &mut Context<Self>) {
        self.snap_to_grid = !self.snap_to_grid;
        cx.notify();
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let input_focus = self.add_node_menu.read(cx).focus_handle(cx);
        let add_menu_view = self.add_node_menu.clone();
        let panel = cx.weak_entity();
        let open = self.add_node_open;
        let add_node_label = t!("canvas.toolbar.add_node").into_owned();
        let add_button = IconButton::new(
            "canvas-add-node",
            Icon::new(concept(Concept::Add)),
            add_node_label.clone(),
        );
        let popover = Popover::new("canvas-add-node-popover")
            .appearance(false)
            .open(open)
            .overlay_closable(true)
            .trigger(add_button)
            .when_some(input_focus, |popover, focus| popover.track_focus(&focus))
            .on_open_change(move |open, _window, cx| {
                let panel = panel.clone();
                let open = *open;
                if let Err(error) = panel.update(cx, |panel, cx| {
                    panel.add_node_open = open;
                    if !open {
                        panel.add_node_at = None;
                    }
                    cx.notify();
                }) {
                    logging::warn!(reason = ?error, "canvas add-node menu state failed");
                }
            })
            .content(move |_, _, _| add_menu_view.clone());
        let selected_tool = self.tool;
        let snap = self.snap_to_grid;
        div()
            .absolute()
            .top(px(12.0))
            .left(px(12.0))
            .child(
                FloatingToolbar::new("canvas-toolbar")
                    .child(popover)
                    .child(ToolbarSeparator::new())
                    .child(
                        IconButton::new(
                            "canvas-tool-select",
                            Icon::new(IconName::MousePointer2),
                            t!("canvas.toolbar.select"),
                        )
                        .selected(selected_tool == GraphTool::Select)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_tool(GraphTool::Select, cx);
                        })),
                    )
                    .child(
                        IconButton::new(
                            "canvas-tool-pan",
                            Icon::new(IconName::Hand),
                            t!("canvas.toolbar.pan"),
                        )
                        .selected(selected_tool == GraphTool::Pan)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_tool(GraphTool::Pan, cx);
                        })),
                    )
                    .child(
                        IconButton::new(
                            "canvas-search-nodes",
                            Icon::new(concept(Concept::Search)),
                            t!("canvas.toolbar.search"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_add_node_menu(None, window, cx);
                        })),
                    )
                    .child(ToolbarSeparator::new())
                    .child(
                        IconButton::new(
                            "canvas-tool-arrange",
                            Icon::new(concept(Concept::AutoArrange)),
                            t!("canvas.toolbar.arrange"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.arrange(cx))),
                    )
                    .child(
                        IconButton::new(
                            "canvas-tool-snap",
                            Icon::new(concept(Concept::SnapToGrid)),
                            t!("canvas.toolbar.snap"),
                        )
                        .selected(snap)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_snap(cx))),
                    ),
            )
            .into_any_element()
    }

    fn zoom_controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .bottom(px(12.0))
            .left(px(12.0))
            .child(
                FloatingToolbar::new("canvas-zoom-bar")
                    .child(
                        IconButton::new(
                            "canvas-zoom-out",
                            Icon::new(IconName::Minus),
                            t!("canvas.zoom.out"),
                        )
                        .on_click(
                            cx.listener(|this, _, window, _cx| this.zoom_by(1.0 / 1.25, window)),
                        ),
                    )
                    .child(
                        div()
                            .min_w(px(48.0))
                            .flex()
                            .justify_center()
                            .child(self.zoom.clone()),
                    )
                    .child(
                        IconButton::new(
                            "canvas-zoom-in",
                            Icon::new(concept(Concept::Add)),
                            t!("canvas.zoom.in"),
                        )
                        .on_click(cx.listener(|this, _, window, _cx| this.zoom_by(1.25, window))),
                    )
                    .child(ToolbarSeparator::new())
                    .child(
                        IconButton::new(
                            "canvas-zoom-fit",
                            Icon::new(IconName::Maximize),
                            t!("canvas.zoom.fit"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.controller.fit(None, 0.4, window);
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    fn minimap(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.projection.borrow().node_count() == 0 {
            return None;
        }
        if self.graph_fits(cx) {
            return None;
        }
        let theme = app_theme(cx);
        Some(
            div()
                .absolute()
                .bottom(px(12.0))
                .right(px(12.0))
                .w(px(168.0))
                .h(px(104.0))
                .child(
                    Surface::new()
                        .variant(SurfaceVariant::Floating)
                        .padding(theme.style.space.panel_padding)
                        .size_full()
                        .child(MiniMap::new(
                            ("canvas-minimap", self.canvas_id.as_u64()),
                            self.graph.clone(),
                            &self.controller,
                        )),
                )
                .into_any_element(),
        )
    }

    fn graph_fits(&self, cx: &App) -> bool {
        let Some(surface) = self.surface_size.get() else {
            return false;
        };
        let graph = self.graph.read(cx);
        if !graph.fully_measured() {
            return false;
        }
        let Some(bounds) = graph.content_bounds(None) else {
            return false;
        };
        content_fits(self.viewport, surface, bounds)
    }

    fn empty_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = app_theme(cx);
        let size = theme.style.default_size;
        let seed = self.canvas_id.as_u64();
        let templates = h_flex()
            .flex_wrap()
            .justify_center()
            .gap(theme.style.space.control_gap)
            .children(ADD_NODE_ITEMS.iter().take(3).map(|item| {
                action_button(
                    ElementId::Name(format!("canvas-empty-template-{}", item.node_type).into()),
                    true,
                    cx,
                )
                .outline()
                .icon(Icon::new(node_kind(item.kind).0))
                .label(t!(item.label_key))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.add_node(item.node_type, t!(item.label_key).into_owned(), cx);
                }))
            }));
        EmptyState::new(
            "canvas-empty",
            Icon::new(concept(Concept::Canvas)),
            t!("canvas.empty.title"),
        )
        .variant(EmptyStateVariant::Page)
        .description(t!("canvas.empty.description"))
        .art(Some(GenerativeArt::new(seed).tone(ArtTone::Vivid)))
        .action(
            v_flex()
                .w_full()
                .items_center()
                .gap(theme.style.space.section_gap)
                .child(match self.composer.clone() {
                    Some(input) => {
                        let focused = input.read(cx).focus_handle(cx).is_focused(window);
                        input_style(
                            Input::new(&input).w_full().min_w_0(),
                            size,
                            true,
                            focused,
                            false,
                            cx,
                        )
                        .into_any_element()
                    }
                    None => action_button("canvas-empty-prompt", true, cx)
                        .outline()
                        .icon(Icon::new(concept(Concept::Generate)))
                        .label(t!("canvas.empty.prompt"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.ensure_composer(window, cx);
                        }))
                        .into_any_element(),
                })
                .child(templates),
        )
        .into_any_element()
    }

    fn open_context_menu(
        &mut self,
        target: GraphTarget,
        position: node_graph::Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = match target {
            GraphTarget::Canvas => CanvasMenuTarget::Canvas { world: position },
            GraphTarget::Node(_) => {
                let nodes = self.context_menu_nodes(&target);
                if nodes.is_empty() {
                    return;
                }
                CanvasMenuTarget::Nodes(nodes)
            }
            GraphTarget::Edge(edge) => {
                let Ok(edge) = app::EdgeId::parse(edge.as_str()) else {
                    return;
                };
                CanvasMenuTarget::Edge(edge)
            }
            _ => return,
        };
        let panel = cx.weak_entity();
        let focus = self.focus_handle.clone();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            context_menu(target.clone(), panel.clone(), &focus)
                .build_in(menu, window, cx)
                .min_w(px(220.0))
        });
        let subscription = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.context_menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.context_menu = Some(CanvasContextMenu { position, menu });
        self._context_menu_subscription = Some(subscription);
        cx.notify();
    }

    fn context_menu_element(&self, _cx: &Context<Self>) -> Option<AnyElement> {
        let menu = self.context_menu.as_ref()?;
        let (screen_x, screen_y) = world_to_screen_point(self.viewport, menu.position);
        let (origin_x, origin_y) = self.surface_origin.get().unwrap_or((0.0, 0.0));
        let position = point(
            px(origin_x + screen_x.max(0.0)),
            px(origin_y + screen_y.max(0.0)),
        );
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(position)
                    .snap_to_window_with_margin(px(8.0))
                    .child(menu.menu.clone()),
            )
            .into_any_element(),
        )
    }

    fn undo_recent(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |_this, _cx| {
            if let Err(error) = handle.undo(&canvas).await {
                logging::warn!(reason = ?error, "canvas undo failed");
            }
        })
        .detach();
    }

    fn redo_recent(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |_this, _cx| {
            if let Err(error) = handle.redo(&canvas).await {
                logging::warn!(reason = ?error, "canvas redo failed");
            }
        })
        .detach();
    }
}

impl Render for CanvasPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.has_canvas {
            return v_flex()
                .size_full()
                .child(
                    EmptyState::new(
                        "canvas-no-canvas",
                        Icon::new(concept(Concept::Canvas)),
                        t!("canvas.empty.no_canvas"),
                    )
                    .variant(EmptyStateVariant::Page),
                )
                .into_any_element();
        }
        let empty = self.projection.borrow().node_count() == 0;
        let toolbar = self.toolbar(cx);
        let zoom_controls = self.zoom_controls(cx);
        let context_menu = self.context_menu_element(cx);
        let minimap = self.minimap(cx);
        let disconnect = self.selected_edge.clone().map(|edge| {
            action_button("canvas-disconnect", true, cx)
                .danger()
                .label(t!("canvas.edge.disconnect"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_edge = None;
                    this.delete_edges(vec![edge.clone()], cx);
                }))
        });
        v_flex()
            .size_full()
            .relative()
            .child(self.graph_element(cx))
            .when(empty, |view| {
                view.child(
                    v_flex()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .child(
                            Celebration::burst(FIRST_PROJECT, point(px(120.0), px(80.0)))
                                .child(self.empty_canvas(window, cx)),
                        ),
                )
            })
            .child(toolbar)
            .child(zoom_controls)
            .when_some(minimap, |view, minimap| view.child(minimap))
            .when_some(disconnect, |view, button| {
                view.child(
                    h_flex()
                        .absolute()
                        .bottom(px(72.0))
                        .left(px(12.0))
                        .child(button),
                )
            })
            .when_some(context_menu, |view, menu| view.child(menu))
            .into_any_element()
    }
}

pub struct ZoomPercent {
    percent: u32,
}

impl ZoomPercent {
    fn new(percent: u32) -> Self {
        Self { percent }
    }

    fn set(&mut self, percent: u32, cx: &mut Context<Self>) {
        if self.percent != percent {
            self.percent = percent;
            cx.notify();
        }
    }
}

impl Render for ZoomPercent {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = app_theme(cx).style.default_size;
        typography(
            Label::new(format!("{}%", self.percent)),
            TypographyRole::Metadata,
            size,
            cx,
        )
        .text_color(app_theme(cx).colors.text.secondary)
    }
}

#[derive(Clone, Copy)]
struct AddNodeItem {
    group: &'static str,
    label_key: &'static str,
    node_type: &'static str,
    kind: NodeKind,
}

const ADD_NODE_ITEMS: [AddNodeItem; 5] = [
    AddNodeItem {
        group: "canvas.add_node.group.basic",
        label_key: "canvas.node.text",
        node_type: "remote-textNode",
        kind: NodeKind::Text,
    },
    AddNodeItem {
        group: "canvas.add_node.group.basic",
        label_key: "canvas.node.image",
        node_type: "remote-imageNode",
        kind: NodeKind::Image,
    },
    AddNodeItem {
        group: "canvas.add_node.group.generate",
        label_key: "canvas.node.image_generation",
        node_type: "remote-imageGenerationNode",
        kind: NodeKind::Image,
    },
    AddNodeItem {
        group: "canvas.add_node.group.generate",
        label_key: "canvas.node.video_generation",
        node_type: "remote-videoGenerationNode",
        kind: NodeKind::Video,
    },
    AddNodeItem {
        group: "canvas.add_node.group.generate",
        label_key: "canvas.node.audio_generation",
        node_type: "remote-audioGenerationNode",
        kind: NodeKind::Audio,
    },
];

#[derive(Clone)]
pub struct AddNodePicked {
    pub node_type: &'static str,
    pub label: String,
}

#[derive(Clone, Copy)]
struct AddNodeCancelled;

struct AddNodeMenu {
    input: Option<Entity<InputState>>,
    selected: usize,
    _subscriptions: Vec<Subscription>,
}

impl AddNodeMenu {
    fn new() -> Self {
        Self {
            input: None,
            selected: 0,
            _subscriptions: Vec::new(),
        }
    }

    fn ensure_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("canvas.add_node.placeholder").into_owned())
        });
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.selected = 0;
                cx.notify();
            }
        });
        self._subscriptions.push(subscription);
        self.input = Some(input);
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.input
            .as_ref()
            .map(|input| input.read(cx).focus_handle(cx))
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0;
        if let Some(input) = &self.input {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0;
        if let Some(input) = &self.input {
            input.update(cx, |input, cx| input.set_value(query, window, cx));
        }
        cx.notify();
    }

    fn query(&self, cx: &App) -> String {
        self.input
            .as_ref()
            .map(|input| input.read(cx).value().to_lowercase())
            .unwrap_or_default()
    }

    fn filtered(&self, cx: &App) -> Vec<AddNodeItem> {
        let query = self.query(cx);
        ADD_NODE_ITEMS
            .iter()
            .copied()
            .filter(|item| {
                query.is_empty()
                    || t!(item.label_key).to_lowercase().contains(&query)
                    || item.node_type.to_lowercase().contains(&query)
            })
            .collect()
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.filtered(cx).len();
        if len == 0 {
            return;
        }
        let current = self.selected.min(len - 1) as isize;
        self.selected = (current + delta).rem_euclid(len as isize) as usize;
        cx.notify();
    }

    fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        let items = self.filtered(cx);
        let Some(item) = items.get(index).copied() else {
            return;
        };
        cx.emit(AddNodePicked {
            node_type: item.node_type,
            label: t!(item.label_key).into_owned(),
        });
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let len = self.filtered(cx).len();
        if len == 0 {
            return;
        }
        self.selected = self.selected.min(len - 1);
        let index = self.selected;
        self.pick(index, cx);
    }
}

impl EventEmitter<AddNodePicked> for AddNodeMenu {}
impl EventEmitter<AddNodeCancelled> for AddNodeMenu {}

impl Render for AddNodeMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = app_theme(cx);
        let size = theme.style.default_size;
        let items = self.filtered(cx);
        let selected = self.selected.min(items.len().saturating_sub(1));
        let mut list = v_flex().w_full().gap_0p5();
        let mut group = "";
        for (index, item) in items.iter().enumerate() {
            let (icon, category) = node_kind(item.kind);
            if item.group != group {
                group = item.group;
                list = list.child(
                    typography(
                        div().px_2().pt_2().pb_1(),
                        TypographyRole::Eyebrow,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(t!(group)),
                );
            }
            list = list.child(
                Row::new(ElementId::Name(
                    format!("canvas-add-node-{}", item.node_type).into(),
                ))
                .selected(index == selected)
                .on_click(cx.listener(move |this, _, _, cx| this.pick(index, cx)))
                .child(
                    typography(div().flex_1().min_w_0(), TypographyRole::Control, size, cx)
                        .child(t!(item.label_key)),
                )
                .trailing(
                    Icon::new(icon)
                        .xsmall()
                        .text_color(theme.category(category)),
                ),
            );
        }
        div()
            .w(px(420.0))
            .max_w((window.viewport_size().width - px(48.0)).max(px(280.0)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.move_selection(-1, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.move_selection(1, cx);
                        cx.stop_propagation();
                    }
                    "enter" => {
                        this.confirm(cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        cx.emit(AddNodeCancelled);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                Surface::new()
                    .variant(SurfaceVariant::Floating)
                    .padding(Pixels::ZERO)
                    .child(
                        v_flex()
                            .w_full()
                            .child(
                                v_flex().p_1p5().gap_2().when_some(
                                    self.input.clone(),
                                    |menu, input| {
                                        menu.child(SearchField::new(&input).with_size(size))
                                    },
                                ),
                            )
                            .child(
                                v_flex()
                                    .px_1p5()
                                    .pb_1p5()
                                    .gap_0p5()
                                    .when(items.is_empty(), |menu| {
                                        menu.child(
                                            typography(
                                                div().px_2().py_2(),
                                                TypographyRole::Caption,
                                                size,
                                                cx,
                                            )
                                            .text_color(theme.colors.text.muted)
                                            .child(t!("canvas.add_node.no_compatible")),
                                        )
                                    })
                                    .children((!items.is_empty()).then_some(list)),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .border_t(theme.style.border.width)
                                    .border_color(theme.colors.border.subtle)
                                    .bg(theme.colors.surface.sunken)
                                    .child(
                                        typography(div(), TypographyRole::Caption, size, cx)
                                            .text_color(theme.colors.text.muted)
                                            .child(t!("command.footer.hints")),
                                    ),
                            ),
                    ),
            )
    }
}

struct CanvasContextMenu {
    position: node_graph::Point,
    menu: Entity<PopupMenu>,
}

#[derive(Clone)]
enum CanvasMenuTarget {
    Canvas { world: node_graph::Point },
    Nodes(Vec<app::NodeId>),
    Edge(app::EdgeId),
}

fn context_menu(
    target: CanvasMenuTarget,
    panel: WeakEntity<CanvasPanel>,
    focus: &FocusHandle,
) -> AppMenu {
    match target {
        CanvasMenuTarget::Canvas { world } => AppMenu::new()
            .item({
                let panel = panel.clone();
                AppMenuItem::new(t!("canvas.menu.add_node"))
                    .concept(Concept::Add)
                    .action(Box::new(CanvasAddNode))
                    .shortcut_from(focus.clone())
                    .on_select(move |_, window, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.context_menu = None;
                                let point = app::Point::new(world.x as f64, world.y as f64).ok();
                                panel.open_add_node_menu(point, window, cx);
                            });
                        }
                    })
            })
            .separator()
            .item({
                let panel = panel.clone();
                AppMenuItem::new(t!("canvas.menu.undo"))
                    .concept(Concept::Undo)
                    .action(Box::new(CanvasUndo))
                    .shortcut_from(focus.clone())
                    .on_select(move |_, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| panel.undo_recent(cx));
                        }
                    })
            })
            .item(
                AppMenuItem::new(t!("canvas.menu.redo"))
                    .concept(Concept::Redo)
                    .action(Box::new(CanvasRedo))
                    .shortcut_from(focus.clone())
                    .on_select(move |_, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| panel.redo_recent(cx));
                        }
                    }),
            ),
        CanvasMenuTarget::Nodes(nodes) => {
            let duplicate = match nodes.len() {
                1 => t!("canvas.selection.duplicate").into_owned(),
                count => t!("canvas.menu.duplicate_count", count = count).into_owned(),
            };
            let delete = match nodes.len() {
                1 => t!("canvas.menu.delete").into_owned(),
                count => t!("canvas.menu.delete_count", count = count).into_owned(),
            };
            AppMenu::new()
                .item(
                    AppMenuItem::new(duplicate)
                        .concept(Concept::Copy)
                        .action(Box::new(CanvasDuplicate))
                        .shortcut_from(focus.clone())
                        .on_select({
                            let panel = panel.clone();
                            let nodes = nodes.clone();
                            move |_, _, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |panel, cx| {
                                        panel.context_menu = None;
                                        panel.duplicate_nodes(nodes.clone(), cx);
                                    });
                                }
                            }
                        }),
                )
                .separator()
                .item(
                    AppMenuItem::new(delete)
                        .concept(Concept::Delete)
                        .danger()
                        .action(Box::new(CanvasDelete))
                        .shortcut_from(focus.clone())
                        .on_select(move |_, _, cx| {
                            if let Some(panel) = panel.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.context_menu = None;
                                    panel.delete_nodes(nodes.clone(), cx);
                                });
                            }
                        }),
                )
        }
        CanvasMenuTarget::Edge(edge) => AppMenu::new().item(
            AppMenuItem::new(t!("canvas.edge.disconnect"))
                .concept(Concept::Disconnect)
                .danger()
                .on_select(move |_, _, cx| {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            panel.context_menu = None;
                            panel.delete_edges(vec![edge.clone()], cx);
                        });
                    }
                }),
        ),
    }
}

#[derive(Clone, PartialEq, Eq)]
struct HighlightKey {
    nodes: Vec<app::NodeId>,
    hovered: Option<app::NodeId>,
    fingerprint: u64,
}

#[derive(Default)]
struct HighlightCache {
    key: Option<HighlightKey>,
    edges: Arc<HashSet<node_graph::EdgeId>>,
}

impl HighlightCache {
    fn edges(
        &mut self,
        key: HighlightKey,
        references: &ReferenceIndex,
    ) -> Arc<HashSet<node_graph::EdgeId>> {
        if self.key.as_ref() == Some(&key) {
            return Arc::clone(&self.edges);
        }
        let mut edges = HashSet::new();
        for node in key.nodes.iter().chain(key.hovered.iter()) {
            for edge in references.related_edges(node) {
                edges.insert(node_graph::EdgeId::new(edge.as_str()));
            }
        }
        self.key = Some(key);
        self.edges = Arc::new(edges);
        Arc::clone(&self.edges)
    }
}

fn extraction_items_from(
    projection: &Rc<RefCell<CanvasProjection>>,
    visible: &[node_graph::NodeId],
    overscan: &[node_graph::NodeId],
) -> Vec<crate::design::media::frame::MediaItem> {
    let projection = projection.borrow();
    visible
        .iter()
        .chain(overscan.iter())
        .filter_map(|id| {
            let id = app::NodeId::parse(id.as_str()).ok()?;
            let media = projection.media(&id)?;
            matches!(
                media.item.asset_type(),
                app::AssetType::Video | app::AssetType::Audio
            )
            .then(|| media.item.clone())
        })
        .collect()
}

fn media_requests_from(
    projection: &Rc<RefCell<CanvasProjection>>,
    visible: &[node_graph::NodeId],
    overscan: &[node_graph::NodeId],
    zoom: f32,
    padding: f32,
    cache: &ThumbnailCache,
    window: &Window,
) -> (Vec<ThumbnailRequest>, Vec<ThumbnailRequest>) {
    let scale = window.scale_factor();
    let projection = projection.borrow();
    let requests = |ids: &[node_graph::NodeId]| {
        ids.iter()
            .filter_map(|id| {
                let id = app::NodeId::parse(id.as_str()).ok()?;
                let media: NodeMedia = projection.media(&id).cloned()?;
                if !matches!(media.item.asset_type(), app::AssetType::Image) {
                    return None;
                }
                let width_world = crate::canvas::node_card::media_world_width(&media, padding);
                let aspect = crate::canvas::node_card::cached_image_aspect(
                    cache, &media, zoom, padding, scale,
                );
                let (width, height) =
                    crate::canvas::node_card::image_frame_size_for(aspect, zoom, width_world);
                Some(ThumbnailRequest::new(
                    media.item.clone(),
                    size(px(width), px(height)),
                    scale,
                    MediaFit::Contain,
                    DecodeTier::Thumbnail,
                ))
            })
            .collect::<Vec<_>>()
    };
    (requests(visible), requests(overscan))
}

fn media_signature_of(
    visible: &[ThumbnailRequest],
    overscan: &[ThumbnailRequest],
    zoom: f32,
    window: &Window,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    zoom.to_bits().hash(&mut hasher);
    window.scale_factor().to_bits().hash(&mut hasher);
    for request in visible.iter().chain(overscan.iter()) {
        request.item.id().hash(&mut hasher);
        request.item.revision_tag().hash(&mut hasher);
        request.frame.width.as_f32().to_bits().hash(&mut hasher);
        request.frame.height.as_f32().to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

fn percent_of(zoom: f32) -> u32 {
    (zoom * 100.0).round().clamp(20.0, 800.0) as u32
}

fn screen_to_world_point(viewport: Viewport, screen_x: f32, screen_y: f32) -> Option<app::Point> {
    let zoom = viewport.zoom;
    if !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    app::Point::new(
        f64::from((screen_x - viewport.offset.x) / zoom),
        f64::from((screen_y - viewport.offset.y) / zoom),
    )
    .ok()
}

fn world_to_screen_point(viewport: Viewport, world: node_graph::Point) -> (f32, f32) {
    (
        world.x * viewport.zoom + viewport.offset.x,
        world.y * viewport.zoom + viewport.offset.y,
    )
}

fn content_fits(viewport: Viewport, surface: (f32, f32), bounds: Rect) -> bool {
    let Some(top_left) = screen_to_world_point(viewport, 0.0, 0.0) else {
        return false;
    };
    let Some(bottom_right) = screen_to_world_point(viewport, surface.0, surface.1) else {
        return false;
    };
    f64::from(bounds.origin.x) >= top_left.x()
        && f64::from(bounds.origin.y) >= top_left.y()
        && f64::from(bounds.right()) <= bottom_right.x()
        && f64::from(bounds.bottom()) <= bottom_right.y()
}

fn app_theme(cx: &App) -> &theme::AppTheme {
    static FALLBACK: OnceLock<theme::AppTheme> = OnceLock::new();
    cx.try_global::<theme::AppTheme>().unwrap_or_else(|| {
        FALLBACK.get_or_init(|| {
            theme::ThemeRegistry::with_builtins().resolve(&theme::ThemePreference::default(), None)
        })
    })
}

fn parse_color(value: &str) -> Option<Hsla> {
    let value = value.trim().strip_prefix('#')?;
    if value.len() != 6 {
        return None;
    }
    let number = u32::from_str_radix(value, 16).ok()?;
    Some(
        gpui_kit::Rgba {
            r: ((number >> 16) & 0xff) as f32 / 255.0,
            g: ((number >> 8) & 0xff) as f32 / 255.0,
            b: (number & 0xff) as f32 / 255.0,
            a: 1.0,
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::{HighlightCache, HighlightKey, content_fits, screen_to_world_point};
    use crate::canvas::projection::ReferenceIndex;
    use node_graph::{Point, Rect, Size, Viewport};

    fn document() -> app::CanvasDocument {
        app::CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a","type":"testNode","position":{"x":0,"y":0},"data":{"label":"a"}},{"id":"b","type":"testNode","position":{"x":100,"y":0},"data":{"label":"b"}}],"edges":[{"id":"e","source":"a","target":"b"}],"viewport":{"x":0,"y":0,"zoom":1}}"#,
        )
        .expect("canvas document")
    }

    #[test]
    fn screen_center_maps_through_pan_and_zoom_to_world() {
        let mut viewport = Viewport::default();
        viewport.offset = Point::new(100.0, 50.0);
        viewport.zoom = 2.0;
        let center = screen_to_world_point(viewport, 400.0, 300.0).expect("world point");
        assert_eq!(center.x(), 150.0);
        assert_eq!(center.y(), 125.0);
        let mut zero_zoom = Viewport::default();
        zero_zoom.zoom = 0.0;
        assert!(screen_to_world_point(zero_zoom, 0.0, 0.0).is_none());
    }

    #[test]
    fn content_fits_reports_when_the_whole_graph_is_visible() {
        let viewport = Viewport::default();
        let bounds = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 100.0));
        assert!(content_fits(viewport, (400.0, 300.0), bounds));
        assert!(!content_fits(viewport, (50.0, 300.0), bounds));
        let mut panned = viewport;
        panned.offset = Point::new(50.0, 50.0);
        assert!(content_fits(panned, (400.0, 300.0), bounds));
    }

    #[test]
    fn highlighted_edges_reuse_the_cached_set_until_the_selection_changes() {
        let document = document();
        let references = ReferenceIndex::rebuild(&document);
        let node = |text: &str| app::NodeId::parse(text).expect("node id");
        let mut cache = HighlightCache::default();
        let selection = HighlightKey {
            nodes: vec![node("a")],
            hovered: None,
            fingerprint: references.fingerprint(),
        };
        let first = cache.edges(selection.clone(), &references);
        assert_eq!(first.len(), 1);
        let second = cache.edges(selection, &references);
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        let changed = HighlightKey {
            nodes: vec![node("b")],
            hovered: None,
            fingerprint: references.fingerprint(),
        };
        let third = cache.edges(changed, &references);
        assert!(!std::sync::Arc::ptr_eq(&first, &third));
    }
}
