use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use node_graph::{
    EdgePresentation, GraphConfig, GraphController, GraphData, GraphEvent, GraphTarget, GraphTool,
    NodeGraph, Selection, Viewport,
};
use rust_i18n::t;
use theme::{Elevation, TypographyRole};

use crate::canvas::node_card::{NodeCardAction, NodeCardRenderer, ThumbnailCache, run_state_color};
use crate::canvas::projection::{COLOR_BLOCK_MAX_ZOOM, CanvasProjection, ReferenceIndex};
use crate::design::{action_button, clickable, icon_button, input_style, typography};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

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
    focus_handle: FocusHandle,
    has_canvas: bool,
    viewport_moving: bool,
    viewport_task: Option<Task<()>>,
    surface_size: Rc<Cell<Option<(f32, f32)>>>,
    surface_origin: Rc<Cell<Option<(f32, f32)>>>,
    zoom: Entity<ZoomPercent>,
    add_node_menu: Entity<AddNodeMenu>,
    add_node_at: Option<app::Point>,
    add_node_open: bool,
    tool: GraphTool,
    context_menu: Option<CanvasContextMenu>,
    _context_menu_subscription: Option<Subscription>,
    highlight_cache: HighlightCache,
    hovered: Option<app::NodeId>,
    selected_edge: Option<app::EdgeId>,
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
        let thumbnails = cx.new(|_| ThumbnailCache::new(256 * 1024 * 1024));
        let project_root = app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let panel_handle = cx.weak_entity();
        let mut node_card = NodeCardRenderer::new(thumbnails.clone()).with_actions(Rc::new(
            move |action, node_id, window, cx| {
                if let Some(panel) = panel_handle.upgrade() {
                    panel.update(cx, |panel, cx| {
                        panel.handle_node_action(action, node_id, window, cx);
                    });
                }
            },
        ));
        if let Some(project_root) = project_root {
            node_card = node_card.with_project_root(project_root);
        }
        let node_padding = f32::from(cx.global::<theme::AppTheme>().style.space.node_padding);
        let mut projection = CanvasProjection::new(counters.clone(), node_padding);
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
        let focus_handle = cx.focus_handle().tab_stop(true);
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
            focus_handle,
            has_canvas,
            viewport_moving: false,
            viewport_task: None,
            surface_size: Rc::new(Cell::new(None)),
            surface_origin: Rc::new(Cell::new(None)),
            zoom,
            add_node_menu: add_node_menu.clone(),
            add_node_at: None,
            add_node_open: false,
            tool: GraphTool::Select,
            context_menu: None,
            _context_menu_subscription: None,
            highlight_cache: HighlightCache::default(),
            hovered: None,
            selected_edge: None,
            _subscriptions: Vec::new(),
        };
        let mut panel = panel;
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            this.handle_state_event(event, cx);
        });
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
                    cx.notify();
                }
            }
            AppStateEvent::NodeRunBatchUpdated { canvas, nodes } if *canvas == self.canvas_id => {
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
                        cx.notify();
                    }
                }
            }
            AppStateEvent::SnapshotReplaced | AppStateEvent::ProjectChanged => {
                let project_root = self
                    .app_state
                    .read(cx)
                    .project()
                    .map(|project| project.directory().to_path_buf());
                self.node_card.set_project_root(project_root);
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
                    cx.notify();
                } else {
                    self.has_canvas = false;
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    pub fn focus_node(
        &mut self,
        node_id: &app::NodeId,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let nodes = [node_graph::NodeId::new(node_id.as_str())];
        self.controller
            .fit_with_max_zoom(Some(&nodes), 0.4, 1.4, window);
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
                cx.notify();
            }
            GraphEvent::ViewportChanged(viewport) => {
                self.viewport = viewport;
                self.viewport_moving = true;
                self.viewport_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(300))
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
            NodeCardAction::Remove => self.delete_nodes(vec![node.clone()], cx),
            NodeCardAction::More => self.open_node_context_menu(node, window, cx),
        }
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
            .with_animated(animated)
            .with_reduced_motion(cx.reduce_motion())
    }

    fn graph_element(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let projection = Rc::clone(&self.projection);
        let color_projection = Rc::clone(&self.projection);
        let zoom = self.viewport.zoom;
        let node_card = self.node_card.clone();
        let mut config = GraphConfig::default();
        config.min_zoom = 0.2;
        config.max_zoom = 8.0;
        config.snap = Some(16.0);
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
        .edge_presentation(presentation)
        .far_zoom_blocks(COLOR_BLOCK_MAX_ZOOM, move |id, cx| {
            let projection = color_projection.borrow();
            let run_state = app::NodeId::parse(id.as_str())
                .ok()
                .and_then(|id| projection.view_model(&id))
                .and_then(|view| view.run_state.as_ref());
            run_state_color(cx.global::<theme::AppTheme>(), run_state)
        })
        .node_renderer(move |id, _detail, window, cx| {
            let Ok(app_id) = app::NodeId::parse(id.as_str()) else {
                return div().into_any_element();
            };
            let view = projection.borrow().view_model(&app_id).cloned();
            let Some(view) = view else {
                return div().into_any_element();
            };
            let tier = CanvasProjection::zoom_tier(zoom);
            node_card.render_card(&view, tier, window, cx)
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
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event, _window, cx| {
                this.handle_key(event, cx);
            }))
            .child(graph)
            .into_any_element()
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if let Some(shortcut) = CanvasShortcut::from_event(event, cx) {
            self.run_shortcut(shortcut, None, cx);
        } else if event.keystroke.key == "escape" {
            self.add_node_open = false;
            self.add_node_at = None;
            self.context_menu = None;
            self.selected_edge = None;
            cx.notify();
        }
    }

    fn run_shortcut(
        &mut self,
        shortcut: CanvasShortcut,
        target_nodes: Option<Vec<app::NodeId>>,
        cx: &mut Context<Self>,
    ) {
        match shortcut {
            CanvasShortcut::Delete => {
                let nodes = target_nodes.unwrap_or_else(|| self.selection_nodes());
                if !nodes.is_empty() {
                    self.delete_nodes(nodes, cx);
                }
            }
            CanvasShortcut::Undo => self.undo_recent(cx),
            CanvasShortcut::Redo => self.redo_recent(cx),
        }
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = app_theme(cx);
        let panel_color = theme.colors.surface.raised;
        let border_color = theme.colors.border.default;
        let radius = theme.style.radius.md;
        let shadow = theme.shadow(Elevation::Panel);
        let input_focus = self.add_node_menu.read(cx).focus_handle(cx);
        let add_menu_view = self.add_node_menu.clone();
        let panel = cx.weak_entity();
        let open = self.add_node_open;
        let add_node_label = t!("canvas.toolbar.add_node").into_owned();
        let add_button = action_button("canvas-add-node", true, cx)
            .ghost()
            .icon(Icon::new(IconName::Plus))
            .label(t!("canvas.node.label_fallback"))
            .tooltip(add_node_label.clone())
            .accessibility_label(add_node_label);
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
        let search_button = tool_button(
            cx,
            "canvas-search-nodes",
            IconName::Search,
            t!("canvas.toolbar.search").into_owned(),
            false,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.open_add_node_menu(None, window, cx);
        }));
        h_flex()
            .absolute()
            .top(px(12.0))
            .left(px(12.0))
            .items_center()
            .gap_0p5()
            .p_1()
            .bg(panel_color)
            .border_1()
            .border_color(border_color)
            .rounded(radius)
            .shadow(shadow)
            .child(popover)
            .child(
                tool_button(
                    cx,
                    "canvas-tool-select",
                    IconName::MousePointer2,
                    t!("canvas.toolbar.select").into_owned(),
                    selected_tool == GraphTool::Select,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_tool(GraphTool::Select, cx);
                })),
            )
            .child(
                tool_button(
                    cx,
                    "canvas-tool-pan",
                    IconName::Hand,
                    t!("canvas.toolbar.pan").into_owned(),
                    selected_tool == GraphTool::Pan,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_tool(GraphTool::Pan, cx);
                })),
            )
            .child(search_button)
            .child(
                tool_button(
                    cx,
                    "canvas-tool-arrange",
                    IconName::LayoutGrid,
                    t!("canvas.toolbar.arrange").into_owned(),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.arrange(cx))),
            )
            .into_any_element()
    }

    fn zoom_controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = app_theme(cx);
        let panel_color = theme.colors.surface.raised;
        let border_color = theme.colors.border.default;
        let radius = theme.style.radius.md;
        let shadow = theme.shadow(Elevation::Panel);
        h_flex()
            .absolute()
            .bottom(px(12.0))
            .left(px(12.0))
            .min_h(px(34.0))
            .min_w(px(166.0))
            .items_center()
            .justify_between()
            .gap_0p5()
            .p_1()
            .bg(panel_color)
            .border_1()
            .border_color(border_color)
            .rounded(radius)
            .shadow(shadow)
            .child(
                tool_button(
                    cx,
                    "canvas-zoom-out",
                    IconName::Minus,
                    t!("canvas.zoom.out").into_owned(),
                    false,
                )
                .on_click(cx.listener(|this, _, window, _cx| this.zoom_by(1.0 / 1.25, window))),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .child(self.zoom.clone()),
            )
            .child(
                tool_button(
                    cx,
                    "canvas-zoom-in",
                    IconName::Plus,
                    t!("canvas.zoom.in").into_owned(),
                    false,
                )
                .on_click(cx.listener(|this, _, window, _cx| this.zoom_by(1.25, window))),
            )
            .child(
                action_button("canvas-zoom-fit", true, cx)
                    .ghost()
                    .label(t!("canvas.zoom.fit"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.controller.fit(None, 0.4, window);
                        cx.notify();
                    })),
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
        let panel = cx.weak_entity();
        let target_nodes =
            matches!(target, GraphTarget::Node(_)).then(|| self.context_menu_nodes(&target));
        let items = Self::context_menu_items(
            &target,
            target_nodes.as_deref().unwrap_or_default(),
            position,
            panel,
            cx,
        );
        let focus = self.focus_handle.clone();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            items
                .into_iter()
                .fold(menu, |menu, item| menu.item(item))
                .min_w(px(220.0))
                .action_context(focus)
        });
        let subscription = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.context_menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.context_menu = Some(CanvasContextMenu {
            position,
            menu,
            target_nodes,
        });
        self._context_menu_subscription = Some(subscription);
        cx.notify();
    }

    fn context_menu_items(
        target: &GraphTarget,
        nodes: &[app::NodeId],
        world: node_graph::Point,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> Vec<PopupMenuItem> {
        match target {
            GraphTarget::Canvas => {
                let add_panel = panel.clone();
                let undo_panel = panel.clone();
                let redo_panel = panel;
                vec![
                    canvas_menu_item(
                        IconName::Plus,
                        t!("canvas.menu.add_node").into(),
                        None,
                        false,
                        true,
                        cx,
                        move |_, window, cx| {
                            if let Some(panel) = add_panel.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.context_menu = None;
                                    let point =
                                        app::Point::new(world.x as f64, world.y as f64).ok();
                                    panel.open_add_node_menu(point, window, cx);
                                });
                            }
                        },
                    ),
                    PopupMenuItem::separator(),
                    canvas_menu_item(
                        IconName::Undo2,
                        t!("canvas.menu.undo").into(),
                        Some(canvas_shortcut("z", false)),
                        false,
                        true,
                        cx,
                        move |_, _, cx| {
                            if let Some(panel) = undo_panel.upgrade() {
                                panel.update(cx, |panel, cx| panel.undo_recent(cx));
                            }
                        },
                    ),
                    canvas_menu_item(
                        IconName::Redo2,
                        t!("canvas.menu.redo").into(),
                        Some(canvas_shortcut("z", true)),
                        false,
                        true,
                        cx,
                        move |_, _, cx| {
                            if let Some(panel) = redo_panel.upgrade() {
                                panel.update(cx, |panel, cx| panel.redo_recent(cx));
                            }
                        },
                    ),
                ]
            }
            GraphTarget::Node(_) => {
                if nodes.is_empty() {
                    return Vec::new();
                }
                let duplicate_panel = panel.clone();
                let delete_panel = panel;
                let duplicate_ids = nodes.to_vec();
                let delete_ids = nodes.to_vec();
                vec![
                    canvas_menu_item(
                        IconName::Copy,
                        t!("canvas.selection.duplicate").into(),
                        None,
                        false,
                        true,
                        cx,
                        move |_, _, cx| {
                            if let Some(panel) = duplicate_panel.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.context_menu = None;
                                    panel.duplicate_nodes(duplicate_ids.clone(), cx);
                                });
                            }
                        },
                    ),
                    PopupMenuItem::separator(),
                    canvas_menu_item(
                        IconName::Trash,
                        t!("canvas.menu.delete").into(),
                        Some(canvas_shortcut("delete", false)),
                        true,
                        true,
                        cx,
                        move |_, _, cx| {
                            if let Some(panel) = delete_panel.upgrade() {
                                panel.update(cx, |panel, cx| {
                                    panel.context_menu = None;
                                    panel.delete_nodes(delete_ids.clone(), cx);
                                });
                            }
                        },
                    ),
                ]
            }
            GraphTarget::Edge(edge) => {
                let Some(edge) = app::EdgeId::parse(edge.as_str()).ok() else {
                    return Vec::new();
                };
                vec![canvas_menu_item(
                    IconName::Unplug,
                    t!("canvas.edge.disconnect").into(),
                    None,
                    true,
                    true,
                    cx,
                    move |_, _, cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| {
                                panel.context_menu = None;
                                panel.delete_edges(vec![edge.clone()], cx);
                            });
                        }
                    },
                )]
            }
            _ => Vec::new(),
        }
    }

    fn context_menu_element(&self, cx: &Context<Self>) -> Option<AnyElement> {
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
                    .child(
                        div()
                            .on_key_down(cx.listener(|this, event, window, cx| {
                                let Some(shortcut) = CanvasShortcut::from_event(event, cx) else {
                                    return;
                                };
                                let Some(menu) = this.context_menu.as_ref() else {
                                    return;
                                };
                                if matches!(shortcut, CanvasShortcut::Delete)
                                    && menu.target_nodes.is_none()
                                {
                                    return;
                                }
                                let target_nodes = menu.target_nodes.clone();
                                this.context_menu = None;
                                cx.stop_propagation();
                                this.focus_handle.focus(window, cx);
                                this.run_shortcut(shortcut, target_nodes, cx);
                                cx.notify();
                            }))
                            .child(menu.menu.clone()),
                    ),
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.has_canvas {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(Label::new(t!("canvas.empty.no_canvas")).text_sm())
                .into_any_element();
        }
        let empty = self.projection.borrow().node_count() == 0;
        let toolbar = self.toolbar(cx);
        let zoom_controls = self.zoom_controls(cx);
        let context_menu = self.context_menu_element(cx);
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
                        .child(Label::new(t!("canvas.empty.no_nodes")).text_sm()),
                )
            })
            .child(toolbar)
            .child(zoom_controls)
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
    type_key: &'static str,
    node_type: &'static str,
    icon: IconName,
}

const ADD_NODE_ITEMS: [AddNodeItem; 5] = [
    AddNodeItem {
        group: "canvas.add_node.group.basic",
        label_key: "canvas.node.text",
        type_key: "canvas.add_node.type.text",
        node_type: "remote-textNode",
        icon: IconName::FileText,
    },
    AddNodeItem {
        group: "canvas.add_node.group.basic",
        label_key: "canvas.node.image",
        type_key: "canvas.add_node.type.image",
        node_type: "remote-imageNode",
        icon: IconName::Image,
    },
    AddNodeItem {
        group: "canvas.add_node.group.generate",
        label_key: "canvas.node.image_generation",
        type_key: "canvas.add_node.type.image",
        node_type: "remote-imageGenerationNode",
        icon: IconName::Image,
    },
    AddNodeItem {
        group: "canvas.add_node.group.generate",
        label_key: "canvas.node.video_generation",
        type_key: "canvas.add_node.type.video",
        node_type: "remote-videoGenerationNode",
        icon: IconName::Play,
    },
    AddNodeItem {
        group: "canvas.add_node.group.generate",
        label_key: "canvas.node.audio_generation",
        type_key: "canvas.add_node.type.audio",
        node_type: "remote-audioGenerationNode",
        icon: IconName::Mic,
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
        let colors = &theme.colors;
        let size = theme.style.default_size;
        let metrics = theme.style.size_metrics(size);
        let items = self.filtered(cx);
        let selected = self.selected.min(items.len().saturating_sub(1));
        let focused = self
            .focus_handle(cx)
            .is_some_and(|handle| handle.is_focused(window));
        let mut list = v_flex().w_full().gap_0p5();
        let mut group = "";
        for (index, item) in items.iter().enumerate() {
            if item.group != group {
                group = item.group;
                list = list.child(
                    typography(
                        div().px_2().pt_2().pb_1(),
                        TypographyRole::Eyebrow,
                        size,
                        cx,
                    )
                    .text_color(colors.text.muted)
                    .child(t!(group)),
                );
            }
            let active = index == selected;
            list = list.child(
                clickable(
                    h_flex()
                        .id(ElementId::Name(
                            format!("canvas-add-node-{}", item.node_type).into(),
                        ))
                        .w_full()
                        .min_w_0()
                        .min_h(scaled_length(metrics.list_row_height, cx))
                        .items_center()
                        .gap_2()
                        .px_2()
                        .rounded(theme.style.radius.sm),
                    true,
                )
                .when(active, |row| row.bg(colors.state.selected))
                .when(!active, |row| {
                    row.hover(|style| style.bg(colors.state.hover))
                })
                .active(|row| row.bg(colors.state.pressed))
                .role(Role::Button)
                .aria_label(t!(item.label_key).into_owned())
                .on_click(cx.listener(move |this, _, _, cx| this.pick(index, cx)))
                .child(Icon::new(item.icon).small().text_color(if active {
                    colors.accent.text
                } else {
                    colors.text.primary
                }))
                .child(
                    typography(div().flex_1().min_w_0(), TypographyRole::Control, size, cx)
                        .text_color(if active {
                            colors.accent.text
                        } else {
                            colors.text.primary
                        })
                        .child(t!(item.label_key)),
                )
                .child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(colors.text.muted)
                        .flex_shrink_0()
                        .child(t!(item.type_key)),
                ),
            );
        }
        v_flex()
            .w(px(420.0))
            .max_w((window.viewport_size().width - px(48.0)).max(px(280.0)))
            .bg(colors.surface.raised)
            .border_1()
            .border_color(colors.border.default)
            .rounded(theme.style.radius.md)
            .shadow(theme.shadow(Elevation::Popover))
            .overflow_hidden()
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
                v_flex()
                    .p_1p5()
                    .gap_2()
                    .when_some(self.input.clone(), |menu, input| {
                        menu.child(input_style(
                            Input::new(&input).prefix(
                                Icon::new(IconName::Search)
                                    .small()
                                    .text_color(colors.text.muted),
                            ),
                            size,
                            true,
                            focused,
                            false,
                            cx,
                        ))
                    }),
            )
            .child(
                v_flex()
                    .px_1p5()
                    .pb_1p5()
                    .gap_0p5()
                    .when(items.is_empty(), |menu| {
                        menu.child(
                            typography(div().px_2().py_2(), TypographyRole::Caption, size, cx)
                                .text_color(colors.text.muted)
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
                    .border_color(colors.border.subtle)
                    .bg(colors.surface.sunken)
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(colors.text.muted)
                            .child(t!("command.footer.hints")),
                    ),
            )
    }
}

enum CanvasShortcut {
    Undo,
    Redo,
    Delete,
}

impl CanvasShortcut {
    fn from_event(event: &KeyDownEvent, cx: &App) -> Option<Self> {
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "z" if modifiers.secondary(cx) && modifiers.shift => Some(Self::Redo),
            "z" if modifiers.secondary(cx) => Some(Self::Undo),
            "delete" | "backspace" => Some(Self::Delete),
            _ => None,
        }
    }
}

struct CanvasContextMenu {
    position: node_graph::Point,
    menu: Entity<PopupMenu>,
    target_nodes: Option<Vec<app::NodeId>>,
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

fn tool_button(
    cx: &App,
    id: &'static str,
    icon: IconName,
    label: String,
    selected: bool,
) -> Button {
    icon_button(id, icon, label, true, cx).selected(selected)
}

fn canvas_menu_item(
    icon: IconName,
    label: SharedString,
    shortcut: Option<SharedString>,
    danger: bool,
    enabled: bool,
    cx: &App,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    let size = app_theme(cx).style.default_size;
    let accessibility_label = label.clone();
    PopupMenuItem::element(move |_window, cx| {
        let theme = app_theme(cx);
        let metrics = theme.style.size_metrics(size);
        let colors = &theme.colors;
        let foreground = if danger {
            colors.status.danger
        } else {
            colors.text.primary
        };
        clickable(h_flex().id("content"), enabled)
            .flex_1()
            .min_w_0()
            .min_h(scaled_length(metrics.list_row_height, cx))
            .mx_neg_2()
            .px_2()
            .items_center()
            .gap(metrics.gap)
            .rounded(theme.style.radius.sm)
            .when(enabled, |row| {
                row.hover(|style| style.bg(colors.surface.raised.blend(colors.state.hover)))
                    .active(|style| style.bg(colors.surface.raised.blend(colors.state.pressed)))
            })
            .child(Icon::new(icon).xsmall().text_color(foreground))
            .child(
                typography(div().flex_1().min_w_0(), TypographyRole::Control, size, cx)
                    .text_color(foreground)
                    .child(label.clone()),
            )
            .when_some(shortcut.clone(), |row, shortcut| {
                row.child(
                    typography(div(), TypographyRole::Shortcut, size, cx)
                        .text_color(colors.text.muted)
                        .flex_shrink_0()
                        .child(shortcut),
                )
            })
            .when(!enabled, |row| row.opacity(theme.style.disabled_opacity()))
    })
    .accessibility_label(accessibility_label)
    .disabled(!enabled)
    .on_click(handler)
}

fn canvas_shortcut(key: &str, shift: bool) -> SharedString {
    if key == "delete" {
        return if cfg!(target_os = "macos") {
            "⌫".into()
        } else {
            "Del".into()
        };
    }
    let key = key.to_uppercase();
    if cfg!(target_os = "macos") {
        if shift {
            format!("⇧⌘{key}")
        } else {
            format!("⌘{key}")
        }
    } else if shift {
        format!("Ctrl+Shift+{key}")
    } else {
        format!("Ctrl+{key}")
    }
    .into()
}

fn scaled_length(length: Pixels, cx: &App) -> Pixels {
    let base_size = app_theme(cx).style.font.size_md;
    length * (cx.theme().font_size / base_size)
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
    use super::{HighlightCache, HighlightKey, canvas_menu_item, screen_to_world_point};
    use crate::canvas::projection::ReferenceIndex;
    use gpui_kit::assets::IconName;
    use gpui_kit::component::menu::PopupMenu;
    use gpui_kit::component::v_flex;
    use gpui_kit::{
        App, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, point, px,
    };
    use node_graph::{Point, Viewport};
    use std::cell::Cell;
    use std::rc::Rc;
    use theme::{ThemePreference, ThemeRegistry};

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

    fn install_theme(cx: &mut App) {
        gpui_kit::init(cx);
        theme::install(
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
            cx,
        );
    }

    struct MenuProbe(Entity<PopupMenu>);

    impl Render for MenuProbe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .cursor_default()
                .child(v_flex().w(px(220.)).child(self.0.clone()))
        }
    }

    #[gpui_kit::test]
    fn shortcut_menu_row_uses_pointer_and_activates(cx: &mut TestAppContext) {
        cx.update(install_theme);
        let app = cx.clone();
        let clicks = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|window, cx| {
            let undo_clicks = clicks.clone();
            let add_clicks = clicks.clone();
            let disabled_clicks = clicks.clone();
            MenuProbe(PopupMenu::build(window, cx, move |menu, _, cx| {
                menu.item(canvas_menu_item(
                    IconName::Undo2,
                    "Undo".into(),
                    Some("Ctrl+Z".into()),
                    false,
                    true,
                    cx,
                    move |_, _, _| undo_clicks.set(undo_clicks.get() + 1),
                ))
                .item(canvas_menu_item(
                    IconName::Plus,
                    "Add node".into(),
                    None,
                    false,
                    true,
                    cx,
                    move |_, _, _| add_clicks.set(add_clicks.get() + 1),
                ))
                .item(canvas_menu_item(
                    IconName::Trash,
                    "Delete".into(),
                    Some("Del".into()),
                    true,
                    false,
                    cx,
                    move |_, _, _| disabled_clicks.set(disabled_clicks.get() + 1),
                ))
            }))
        });

        for (x, y, expected) in [
            (1., 14., "Arrow"),
            (5., 14., "PointingHand"),
            (100., 14., "PointingHand"),
            (215., 14., "PointingHand"),
            (100., 42., "PointingHand"),
            (100., 68., "Arrow"),
        ] {
            let position = point(px(x), px(y));
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.simulate_mouse_move(position, cx);
                window.draw(cx).clear(cx);
            });
            app.update(|cx| {
                let debug_state = cx.debug_state();
                let cursor = debug_state["windows"][0]["cursor_style"]
                    .as_str()
                    .unwrap_or("Arrow");
                assert_eq!(cursor, expected, "{x}, {y}");
            });
        }
        window.simulate_click(point(px(5.), px(68.)), Modifiers::default());
        assert_eq!(clicks.get(), 0);
        window.simulate_click(point(px(5.), px(14.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
    }
}
