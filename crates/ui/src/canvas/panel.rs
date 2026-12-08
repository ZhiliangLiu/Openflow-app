use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::v_flex;
use gpui_kit::component::label::Label;
use gpui_kit::*;
use node_graph::{
    GraphConfig, GraphController, GraphData, GraphEvent, NodeGraph, Selection, Viewport,
};
use rust_i18n::t;

use crate::canvas::node_card::{NodeCardRenderer, ThumbnailCache};
use crate::canvas::projection::CanvasProjection;
use crate::state::{AppState, UiPreferences};

pub struct CanvasPanel {
    canvas_id: app::CanvasId,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    counters: std::sync::Arc<crate::perf::WorkloadCounters>,
    graph: Entity<GraphData>,
    controller: GraphController,
    projection: Rc<RefCell<CanvasProjection>>,
    selection: Selection,
    viewport: Viewport,
    thumbnails: Entity<ThumbnailCache>,
    node_card: NodeCardRenderer,
    focus_handle: FocusHandle,
    has_canvas: bool,
    viewport_generation: u64,
    viewport_moving: bool,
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
                {
                    let mut converted = Viewport::default();
                    converted.offset =
                        node_graph::Point::new(viewport.x() as f32, viewport.y() as f32);
                    converted.zoom = viewport.zoom() as f32;
                    converted
                }
            })
            .unwrap_or_default();
        let focus_handle = cx.focus_handle().tab_stop(true);
        Self {
            canvas_id,
            app_state,
            prefs,
            counters,
            graph,
            controller: GraphController::new(),
            projection: Rc::new(RefCell::new(projection)),
            selection: Selection::default(),
            viewport,
            thumbnails,
            node_card,
            focus_handle,
            has_canvas,
            viewport_generation: 0,
            viewport_moving: false,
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

    pub fn zoom_percent(&self) -> u32 {
        (self.viewport.zoom * 100.0).round().clamp(20.0, 800.0) as u32
    }

    fn handle_event(&mut self, event: GraphEvent, _window: &mut Window, cx: &mut Context<Self>) {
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
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            if let Ok(change) = result
                                && let Ok(view) =
                                    panel.app_state.read(cx).handle().canvas_view(&canvas)
                            {
                                panel.projection.borrow_mut().apply_change(
                                    view.document(),
                                    &change,
                                    &panel.graph,
                                    cx,
                                );
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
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
                self.viewport_generation = self.viewport_generation.saturating_add(1);
                let generation = self.viewport_generation;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(300))
                        .await;
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            if panel.viewport_generation != generation {
                                return;
                            }
                            panel.viewport_moving = false;
                            panel.commit_viewport(cx);
                            cx.notify();
                        });
                    }
                })
                .detach();
                cx.notify();
            }
            GraphEvent::NodeMeasured(id, size) => {
                if let Ok(id) = app::NodeId::parse(id.as_str()) {
                    self.projection.borrow_mut().apply_node_measured(&id, size);
                }
            }
            GraphEvent::NodeHovered(_)
            | GraphEvent::EdgeActivated(_)
            | GraphEvent::NodeActivated(_)
            | GraphEvent::MiniMapNodeClicked(_)
            | GraphEvent::MiniMapNodeActivated(_)
            | GraphEvent::MiniMapNodeHovered(_)
            | GraphEvent::CanvasDoubleClicked { .. }
            | GraphEvent::ConnectionDropped { .. }
            | GraphEvent::ContextMenu { .. }
            | GraphEvent::Drop { .. } => {}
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

    fn graph_element(&self, cx: &mut Context<Self>) -> AnyElement {
        let projection = Rc::clone(&self.projection);
        let zoom = self.viewport.zoom;
        let node_card = self.node_card.clone();
        let viewport = self.viewport;
        let mut config = GraphConfig::default();
        config.min_zoom = 0.2;
        config.max_zoom = 8.0;
        config.snap = Some(16.0);
        let this = cx.weak_entity();
        let graph = NodeGraph::new(
            ("canvas-graph", self.canvas_id.as_u64()),
            self.graph.clone(),
        )
        .selection(&self.selection)
        .viewport(viewport)
        .config(config)
        .controller(&self.controller)
        .detail_level(CanvasProjection::detail_level)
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
            .child(graph)
            .into_any_element()
    }
}

impl Render for CanvasPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.prefs;
        let _ = &self.counters;
        let _ = &self.thumbnails;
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
                .child(Label::new(t!("canvas.empty.no_nodes")).text_sm())
                .into_any_element();
        }
        self.graph_element(cx)
    }
}
