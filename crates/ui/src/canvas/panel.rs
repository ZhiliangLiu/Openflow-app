use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use node_graph::{
    EdgePresentation, GraphConfig, GraphController, GraphData, GraphEvent, GraphTool, NodeGraph,
    Selection, Viewport,
};
use rust_i18n::t;

use crate::canvas::node_card::{NodeCardRenderer, ThumbnailCache};
use crate::canvas::projection::CanvasProjection;
use crate::state::{AppState, AppStateEvent, UiPreferences};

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
    hovered: Option<app::NodeId>,
    selected_edge: Option<app::EdgeId>,
    add_node: Option<app::Point>,
    error: Option<app::AppError>,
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
        let node_card = NodeCardRenderer::new(thumbnails.clone());
        let mut projection = CanvasProjection::new(counters.clone());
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
            hovered: None,
            selected_edge: None,
            add_node: None,
            error: None,
            _subscriptions: Vec::new(),
        };
        let mut panel = panel;
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            this.handle_state_event(event, cx);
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
        (self.viewport.zoom * 100.0).round().clamp(20.0, 800.0) as u32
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
                cx.spawn(async move |this, cx| {
                    let result = handle
                        .apply_canvas(&canvas, app::CanvasCommand::MoveNodes { moves })
                        .await;
                    if let Some(this) = this.upgrade()
                        && let Err(error) = result
                    {
                        this.update(cx, |panel, cx| {
                            panel.error = Some(error);
                            cx.notify();
                        });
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
                cx.spawn(async move |_this, _cx| {
                    if let Err(error) = handle
                        .apply_canvas(
                            &canvas,
                            app::CanvasCommand::Connect {
                                connections: vec![connection],
                            },
                        )
                        .await
                    {
                        logging::warn!(
                            error.code = %error.code(),
                            error.id = %error.id(),
                            "canvas connect rejected"
                        );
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
                cx.spawn(async move |_this, _cx| {
                    if let Err(error) = handle
                        .apply_canvas(&canvas, app::CanvasCommand::DeleteEdges { ids })
                        .await
                    {
                        logging::warn!(
                            error.code = %error.code(),
                            error.id = %error.id(),
                            "canvas edge delete rejected"
                        );
                    }
                })
                .detach();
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
                cx.notify();
            }
            GraphEvent::NodeMeasured(id, size) => {
                if let Ok(id) = app::NodeId::parse(id.as_str()) {
                    self.projection.borrow_mut().apply_node_measured(&id, size);
                }
            }
            GraphEvent::NodeHovered(node) => {
                self.hovered = node.and_then(|node| app::NodeId::parse(node.as_str()).ok());
                cx.notify();
            }
            GraphEvent::EdgeActivated(edge) => {
                self.selected_edge = app::EdgeId::parse(edge.as_str()).ok();
                cx.notify();
            }
            GraphEvent::CanvasDoubleClicked { position }
            | GraphEvent::ConnectionDropped { position, .. } => {
                let point = app::Point::new(position.x as f64, position.y as f64).ok();
                self.add_node = point;
                cx.notify();
            }
            GraphEvent::Drop { position, payload } => {
                let point = app::Point::new(position.x as f64, position.y as f64).ok();
                let files = match payload {
                    node_graph::DropPayload::Files(files) => files,
                    _ => Vec::new(),
                };
                if let (Some(position), false) = (point, files.is_empty()) {
                    cx.spawn(async move |this, cx| {
                        if let Err(error) = handle
                            .import_files_to_canvas(&canvas, files, position)
                            .await
                            && let Some(this) = this.upgrade()
                        {
                            this.update(cx, |panel, cx| {
                                panel.error = Some(error);
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }
            GraphEvent::NodeActivated(_)
            | GraphEvent::ContextMenu { .. }
            | GraphEvent::MiniMapNodeClicked(_)
            | GraphEvent::MiniMapNodeActivated(_)
            | GraphEvent::MiniMapNodeHovered(_) => {}
            _ => {}
        }
        let _ = window;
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

    fn add_node(&mut self, node_type: &str, cx: &mut Context<Self>) {
        let Some(position) = self.add_node.take() else {
            return;
        };
        let node_type = node_type.to_owned();
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |this, cx| {
            let label = match node_type.as_str() {
                "remote-textNode" => t!("canvas.node.text").into_owned(),
                "remote-imageNode" => t!("canvas.node.image").into_owned(),
                "remote-imageGenerationNode" => t!("canvas.node.image_generation").into_owned(),
                "remote-videoGenerationNode" => t!("canvas.node.video_generation").into_owned(),
                "remote-audioGenerationNode" => t!("canvas.node.audio_generation").into_owned(),
                other => other.to_owned(),
            };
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
                this.update(cx, |panel, cx| {
                    panel.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn edge_presentation(&self, cx: &Context<Self>) -> EdgePresentation {
        let prefs = self.prefs.read(cx);
        let mut highlighted = HashSet::new();
        if let Some(node) = &self.hovered {
            for edge in self.projection.borrow().references().related_edges(node) {
                highlighted.insert(node_graph::EdgeId::new(edge.as_str()));
            }
        }
        for node in self.selection.nodes() {
            if let Ok(node) = app::NodeId::parse(node.as_str()) {
                for edge in self.projection.borrow().references().related_edges(&node) {
                    highlighted.insert(node_graph::EdgeId::new(edge.as_str()));
                }
            }
        }
        let color = match prefs.edge_color_mode() {
            "custom" => parse_color(prefs.edge_color()),
            _ => Some(cx.theme().accent),
        };
        EdgePresentation::new()
            .with_visible(true)
            .with_active_color(color)
            .with_highlighted_edges(std::sync::Arc::new(highlighted))
            .with_animated(prefs.edge_animation_enabled() && !self.viewport_moving)
            .with_reduced_motion(cx.reduce_motion())
    }

    fn graph_element(&self, cx: &mut Context<Self>) -> AnyElement {
        let projection = Rc::clone(&self.projection);
        let zoom = self.viewport.zoom;
        let node_card = self.node_card.clone();
        let mut config = GraphConfig::default();
        config.min_zoom = 0.2;
        config.max_zoom = 8.0;
        config.snap = Some(16.0);
        config.tool = GraphTool::Select;
        let this = cx.weak_entity();
        let graph = NodeGraph::new(
            ("canvas-graph", self.canvas_id.as_u64()),
            self.graph.clone(),
        )
        .selection(&self.selection)
        .viewport(self.viewport)
        .config(config)
        .controller(&self.controller)
        .detail_level(CanvasProjection::detail_level)
        .edge_presentation(self.edge_presentation(cx))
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
            .track_focus(&self.focus_handle)
            .id("canvas-focus")
            .on_key_down(cx.listener(|this, event, _window, cx| {
                this.handle_key(event, cx);
            }))
            .child(graph)
            .into_any_element()
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "delete" | "backspace" => {
                let ids = self
                    .selection
                    .nodes()
                    .iter()
                    .filter_map(|id| app::NodeId::parse(id.as_str()).ok())
                    .collect::<Vec<_>>();
                if !ids.is_empty() {
                    self.delete_nodes(ids, cx);
                }
            }
            "escape" => {
                self.add_node = None;
                self.selected_edge = None;
                cx.notify();
            }
            "z" if modifiers.secondary(cx) => {
                let handle = self.app_state.read(cx).handle().clone();
                let canvas = self.canvas_id;
                cx.spawn(async move |_this, _cx| {
                    if modifiers.shift {
                        if let Err(error) = handle.redo(&canvas).await {
                            logging::warn!(reason = ?error, "canvas redo failed");
                        }
                    } else {
                        if let Err(error) = handle.undo(&canvas).await {
                            logging::warn!(reason = ?error, "canvas undo failed");
                        }
                    }
                })
                .detach();
            }
            _ => {}
        }
    }

    fn delete_nodes(&mut self, ids: Vec<app::NodeId>, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let canvas = self.canvas_id;
        cx.spawn(async move |_this, _cx| {
            if let Err(error) = handle
                .apply_canvas(&canvas, app::CanvasCommand::DeleteNodes { ids })
                .await
            {
                logging::warn!(
                    error.code = %error.code(),
                    error.id = %error.id(),
                    "canvas delete rejected"
                );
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
        if self.projection.borrow().node_count() == 0 {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Label::new(t!("canvas.empty.no_nodes")).text_sm())
                .child(
                    Button::new("canvas-add-first")
                        .primary()
                        .label(t!("canvas.toolbar.add_node"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.add_node = app::Point::new(0.0, 0.0).ok();
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        let toolbar = h_flex()
            .absolute()
            .top(px(12.0))
            .left(px(12.0))
            .gap_1()
            .child(
                Button::new("canvas-add-node")
                    .small()
                    .label(t!("canvas.toolbar.add_node"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.add_node = app::Point::new(0.0, 0.0).ok();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("canvas-fit")
                    .small()
                    .ghost()
                    .label(t!("canvas.zoom.fit"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.controller.fit(None, 0.4, window);
                        cx.notify();
                    })),
            )
            .child(Label::new(format!("{}%", self.zoom_percent())).text_xs());
        let mut add_menu = None;
        if let Some(_position) = self.add_node {
            let mut menu = v_flex()
                .absolute()
                .top(px(48.0))
                .left(px(12.0))
                .w(px(240.0))
                .gap_1()
                .p_2()
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .rounded(cx.theme().radius);
            for (id, key, node_type) in [
                ("add-text", "canvas.node.text", "remote-textNode"),
                ("add-image", "canvas.node.image", "remote-imageNode"),
                (
                    "add-image-gen",
                    "canvas.node.image_generation",
                    "remote-imageGenerationNode",
                ),
                (
                    "add-video-gen",
                    "canvas.node.video_generation",
                    "remote-videoGenerationNode",
                ),
                (
                    "add-audio-gen",
                    "canvas.node.audio_generation",
                    "remote-audioGenerationNode",
                ),
            ] {
                let node_type = node_type.to_owned();
                menu = menu.child(Button::new(id).ghost().w_full().label(t!(key)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.add_node(&node_type, cx);
                    }),
                ));
            }
            add_menu = Some(menu);
        }
        let disconnect = self.selected_edge.clone().map(|edge| {
            Button::new("canvas-disconnect")
                .small()
                .danger()
                .label(t!("canvas.edge.disconnect"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let handle = this.app_state.read(cx).handle().clone();
                    let canvas = this.canvas_id;
                    let edge = edge.clone();
                    cx.spawn(async move |_this, _cx| {
                        if let Err(error) = handle
                            .apply_canvas(
                                &canvas,
                                app::CanvasCommand::DeleteEdges { ids: vec![edge] },
                            )
                            .await
                        {
                            logging::warn!(reason = ?error, "canvas edge deletion failed");
                        }
                    })
                    .detach();
                }))
        });
        v_flex()
            .size_full()
            .relative()
            .child(self.graph_element(cx))
            .child(toolbar)
            .when_some(add_menu, |view, menu| view.child(menu))
            .when_some(disconnect, |view, button| {
                view.child(
                    h_flex()
                        .absolute()
                        .bottom(px(72.0))
                        .left(px(12.0))
                        .child(button),
                )
            })
            .when_some(self.error.as_ref(), |view, error| {
                view.child(
                    Label::new(crate::i18n::localize_error(error).message)
                        .absolute()
                        .bottom(px(12.0))
                        .left(px(12.0))
                        .text_xs()
                        .text_color(cx.theme().danger),
                )
            })
            .into_any_element()
    }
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
