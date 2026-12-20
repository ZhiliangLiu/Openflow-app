use gpui_kit::Bounds;
use gpui_kit::Entity;
use gpui_kit::Modifiers;
use gpui_kit::MouseButton;
use gpui_kit::MouseDownEvent;
use gpui_kit::ScrollDelta;
use gpui_kit::ScrollEvent;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::base::motion::Easing;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::size;
use gpui_kit::test::TestWindowExt;
use node_graph::GraphController;
use node_graph::GraphEvent;
use node_graph::GraphNode;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::Rect;
use node_graph::Size;
use node_graph::Viewport;
use theme::MotionTokens;

use crate::support_host::Host;
use crate::support_host::host_point;
use crate::support_host::last_viewport;
use crate::support_host::open_host;
use crate::support_host::selection_of;

fn node(id: &str, x: f32, y: f32, width: f32, height: f32) -> GraphNode {
    let mut node = GraphNode::default();
    node.id = NodeId::new(id);
    node.position = Point::new(x, y);
    node.size = Some(Size::new(width, height));
    node
}

fn empty_host(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
    open_host(cx, Vec::new(), Vec::new())
}

fn attach(
    host: &Entity<Host>,
    cx: &mut VisualTestContext,
    controller: &GraphController,
    canvas: Bounds<gpui_kit::Pixels>,
) {
    let controller = controller.clone();
    host.update(cx, |host, cx| {
        host.controller = Some(controller);
        host.canvas_bounds = Some(canvas);
        cx.notify();
    });
    cx.run_until_parked();
}

fn host_with_minimap(
    cx: &mut TestAppContext,
) -> (Entity<Host>, &mut VisualTestContext, GraphController) {
    let (host, cx) = empty_host(cx);
    let controller = GraphController::new();
    let controller_for_host = controller.clone();
    host.update(cx, |host, cx| {
        host.controller = Some(controller_for_host);
        host.show_minimap = true;
        cx.notify();
    });
    cx.run_until_parked();
    (host, cx, controller)
}

fn minimap_point(world_x: f32, world_y: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
    host_point(796.25 + world_x * 0.1875, 640.0 + world_y * 0.1875)
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

fn assert_close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1e-3,
        "expected {expected}, got {actual}"
    );
}

#[gpui_kit::test]
fn screen_world_conversion_uses_element_origin(cx: &mut TestAppContext) {
    let (host, cx) = empty_host(cx);
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(100.0, 50.0), size(px(800.0), px(600.0))),
    );
    assert_eq!(
        controller.screen_to_world(Point::new(110.0, 70.0)),
        Point::new(10.0, 20.0)
    );
    assert_eq!(
        controller.world_to_screen(Point::new(10.0, 20.0)),
        Point::new(110.0, 70.0)
    );
}

#[gpui_kit::test]
fn fit_emits_viewport_matching_master_formula(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 0.0, 0.0, 1000.0, 500.0)], Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(800.0), px(600.0))),
    );
    cx.update(|window, _| controller.fit(None, 0.1, window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 0.728);
    assert_close(viewport.offset.x, 36.0);
    assert_close(viewport.offset.y, 118.0);
}

#[gpui_kit::test]
fn center_on_keeps_zoom_when_none(cx: &mut TestAppContext) {
    let (host, cx) = empty_host(cx);
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(800.0), px(600.0))),
    );
    host.update(cx, |host, cx| {
        let mut viewport = Viewport::default();
        viewport.zoom = 2.0;
        host.viewport = viewport;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, _| controller.center_on(Point::new(500.0, 250.0), None, window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 2.0);
    assert_close(viewport.offset.x, -600.0);
    assert_close(viewport.offset.y, -200.0);
}

#[gpui_kit::test]
fn minimap_click_centers_view(cx: &mut TestAppContext) {
    let (host, cx, _) = host_with_minimap(cx);
    let target = minimap_point(250.0, 200.0);
    cx.simulate_mouse_down(target, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 1.0);
    assert_close(viewport.offset.x, 250.0);
    assert_close(viewport.offset.y, 200.0);
}

#[gpui_kit::test]
fn minimap_drag_pans(cx: &mut TestAppContext) {
    let (host, cx, _) = host_with_minimap(cx);
    host.update(cx, |host, _| host.apply_events = false);
    cx.simulate_mouse_down(
        minimap_point(250.0, 200.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        minimap_point(300.0, 300.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        minimap_point(300.0, 300.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(cx);
    let events = host.read_with(cx, |host, _| host.events.borrow().clone());
    let viewport = last_viewport(&events).expect("minimap drag viewport");
    assert_close(viewport.zoom, 1.0);
    assert_close(viewport.offset.x, 200.0);
    assert_close(viewport.offset.y, 100.0);
}

#[gpui_kit::test]
fn minimap_wheel_zooms(cx: &mut TestAppContext) {
    let (host, cx, _) = host_with_minimap(cx);
    cx.simulate_event(ScrollEvent {
        position: host_point(890.0, 715.0),
        delta: ScrollDelta::Pixels(point(px(0.0), px(100.0))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    let zoom = 2f32.powf(0.2);
    assert_close(viewport.zoom, zoom);
    assert_close(viewport.offset.x, 500.0 - 500.0 * zoom);
    assert_close(viewport.offset.y, 400.0 - 400.0 * zoom);
}

#[gpui_kit::test]
fn minimap_node_events_report_click_double_click_and_hover(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 0.0, 0.0, 160.0, 80.0)], Vec::new());
    let controller = GraphController::new();
    let controller_for_host = controller.clone();
    host.update(cx, |host, cx| {
        host.controller = Some(controller_for_host);
        host.show_minimap = true;
        host.apply_events = false;
        cx.notify();
    });
    frame(cx);
    let node_point = minimap_point(80.0, 40.0);
    cx.simulate_mouse_move(node_point, None, Modifiers::default());
    cx.simulate_mouse_move(host_point(950.0, 760.0), None, Modifiers::default());
    cx.simulate_mouse_down(node_point, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(node_point, MouseButton::Left, Modifiers::default());
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: node_point,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(node_point, MouseButton::Left, Modifiers::default());
    let events = host.read_with(cx, |host, _| host.events.borrow().clone());
    let relevant: Vec<GraphEvent> = events
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                GraphEvent::MiniMapNodeClicked(_)
                    | GraphEvent::MiniMapNodeActivated(_)
                    | GraphEvent::MiniMapNodeHovered(_)
            )
        })
        .collect();
    assert_eq!(
        relevant,
        vec![
            GraphEvent::MiniMapNodeHovered(Some(NodeId::new("a"))),
            GraphEvent::MiniMapNodeHovered(None),
            GraphEvent::MiniMapNodeClicked(NodeId::new("a")),
            GraphEvent::MiniMapNodeActivated(NodeId::new("a")),
        ]
    );
}

#[gpui_kit::test]
fn fit_with_frame_insets_keeps_content_clear_of_the_top_toolbar(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 0.0, 0.0, 1000.0, 500.0)], Vec::new());
    let controller = GraphController::new();
    controller.set_viewport_frame_insets(0.0, 60.0, 0.0, 0.0);
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(800.0), px(600.0))),
    );
    cx.update(|window, _| controller.fit(None, 0.1, window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 0.728);
    assert_close(viewport.offset.x, 36.0);
    assert_close(viewport.offset.y, 148.0);
}

#[gpui_kit::test]
fn fit_with_occluders_places_compact_min_zoom_content_in_free_space(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("graph", 0.0, 0.0, 1820.0, 3000.0)], Vec::new());
    let controller = GraphController::new();
    controller.set_viewport_frame_insets(0.0, 56.0, 0.0, 0.0);
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(728.0), px(632.0))),
    );
    let occluders = [
        Rect::new(Point::new(12.0, 12.0), Size::new(210.0, 44.0)),
        Rect::new(Point::new(12.0, 576.0), Size::new(223.0, 44.0)),
    ];
    cx.update(|window, _| controller.fit_with_occluders(None, 0.1, &occluders, window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 0.2);
    assert_close(viewport.offset.x, 299.5);
    assert_close(viewport.offset.y, 16.0);
    let fitted = Rect::new(
        Point::new(viewport.offset.x, viewport.offset.y),
        Size::new(1820.0 * viewport.zoom, 3000.0 * viewport.zoom),
    );
    assert!(fitted.origin.x >= 0.0);
    assert!(fitted.origin.y >= 0.0);
    assert!(fitted.right() <= 728.0);
    assert!(fitted.bottom() <= 632.0);
    let overlaps = |left: Rect, right: Rect| {
        left.origin.x < right.right()
            && right.origin.x < left.right()
            && left.origin.y < right.bottom()
            && right.origin.y < left.bottom()
    };
    for occluder in &occluders {
        assert!(!overlaps(fitted, *occluder));
    }
}

#[gpui_kit::test]
fn fit_with_hide_when_fitted_occluders_ignores_hidden_minimap_when_content_fits(
    cx: &mut TestAppContext,
) {
    let (host, cx) = open_host(cx, vec![node("graph", 0.0, 0.0, 1820.0, 3000.0)], Vec::new());
    let controller = GraphController::new();
    controller.set_viewport_frame_insets(0.0, 56.0, 0.0, 0.0);
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(728.0), px(632.0))),
    );
    let occluders = [
        Rect::new(Point::new(12.0, 12.0), Size::new(210.0, 44.0)),
        Rect::new(Point::new(12.0, 576.0), Size::new(223.0, 44.0)),
    ];
    let hide_when_fitted = [Rect::new(Point::new(400.0, 300.0), Size::new(200.0, 200.0))];
    cx.update(|window, _| {
        controller.fit_with_occluders_and_hide_when_fitted(
            None,
            0.1,
            &occluders,
            &hide_when_fitted,
            window,
        )
    });
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 0.2);
    assert_close(viewport.offset.x, 299.5);
    assert_close(viewport.offset.y, 16.0);
}

#[gpui_kit::test]
fn fit_with_hide_when_fitted_occluders_keeps_visible_minimap_space_when_content_overflows(
    cx: &mut TestAppContext,
) {
    let (host, cx) = open_host(cx, vec![node("graph", 0.0, 0.0, 1000.0, 5000.0)], Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(400.0), px(300.0))),
    );
    let hide_when_fitted = [Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 300.0))];
    cx.update(|window, _| {
        controller.fit_with_occluders_and_hide_when_fitted(
            None,
            0.1,
            &[],
            &hide_when_fitted,
            window,
        )
    });
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 0.2);
    assert_close(viewport.offset.x, 150.0);
    assert_close(viewport.offset.y, -350.0);
}

#[gpui_kit::test]
fn fit_with_occluders_centers_oversized_content_in_best_free_rect(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("graph", 0.0, 0.0, 1000.0, 5000.0)], Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(400.0), px(300.0))),
    );
    let occluders = [
        Rect::new(Point::new(10.0, 10.0), Size::new(120.0, 40.0)),
        Rect::new(Point::new(10.0, 240.0), Size::new(160.0, 40.0)),
    ];
    cx.update(|window, _| controller.fit_with_occluders(None, 0.1, &occluders, window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 0.2);
    assert_close(viewport.offset.x, 185.0);
    assert_close(viewport.offset.y, -350.0);
}

#[gpui_kit::test]
fn reveal_bounds_is_a_no_op_when_clear_and_pans_only_as_needed(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, Vec::new(), Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(400.0), px(300.0))),
    );
    let clear = Rect::new(Point::new(50.0, 50.0), Size::new(100.0, 80.0));
    cx.update(|window, _| controller.reveal_bounds(clear, 8.0, 1.0, &[], window));
    frame(cx);
    assert_eq!(host.read_with(cx, |host, _| host.viewport), Viewport::default());
    let clipped = Rect::new(Point::new(350.0, 50.0), Size::new(100.0, 80.0));
    cx.update(|window, _| controller.reveal_bounds(clipped, 8.0, 1.0, &[], window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 1.0);
    assert_close(viewport.offset.x, -64.0);
    assert_close(viewport.offset.y, 0.0);
}

#[gpui_kit::test]
fn reveal_bounds_pans_required_bounds_without_zooming_out_for_an_oversized_neighbor(
    cx: &mut TestAppContext,
) {
    let (host, cx) = open_host(cx, Vec::new(), Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(400.0), px(300.0))),
    );
    let required = Rect::new(Point::new(350.0, 50.0), Size::new(100.0, 80.0));
    let oversized = Rect::new(Point::new(50.0, 50.0), Size::new(380.0, 280.0));
    cx.update(|window, _| {
        controller.reveal_bounds_with_required(oversized, required, 8.0, 1.0, &[], window)
    });
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 1.0);
    assert_close(viewport.offset.x, -64.0);
    assert_close(viewport.offset.y, 0.0);
}

#[gpui_kit::test]
fn fit_with_max_zoom_clamps_small_selection_to_cap(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 0.0, 0.0, 40.0, 30.0)], Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(800.0), px(600.0))),
    );
    let ids = vec![NodeId::new("a")];
    cx.update(|window, _| controller.fit_with_max_zoom(Some(&ids), 0.4, 1.4, window));
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_close(viewport.zoom, 1.4);
    assert_close(viewport.offset.x, 400.0 - 20.0 * 1.4);
    assert_close(viewport.offset.y, 300.0 - 15.0 * 1.4);
    cx.update(|window, _| controller.fit_with_max_zoom(Some(&ids), 0.4, 20.0, window));
    frame(cx);
    assert_close(host.read_with(cx, |host, _| host.viewport.zoom), 8.0);
    cx.update(|window, _| controller.fit_with_max_zoom(Some(&ids), 0.4, 0.05, window));
    frame(cx);
    assert_close(host.read_with(cx, |host, _| host.viewport.zoom), 0.2);
    cx.update(|window, _| controller.fit(Some(&ids), 0.4, window));
    frame(cx);
    assert_close(host.read_with(cx, |host, _| host.viewport.zoom), 8.0);
}

#[gpui_kit::test]
fn fit_with_max_zoom_ignores_invalid_max_zoom(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 0.0, 0.0, 40.0, 30.0)], Vec::new());
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(800.0), px(600.0))),
    );
    let ids = vec![NodeId::new("a")];
    for invalid in [f32::NAN, -1.0] {
        cx.update(|window, _| controller.fit_with_max_zoom(Some(&ids), 0.4, invalid, window));
        frame(cx);
        assert_close(host.read_with(cx, |host, _| host.viewport.zoom), 8.0);
    }
}

#[gpui_kit::test]
fn select_nodes_emits_the_requested_selection(cx: &mut TestAppContext) {
    let (host, cx) = open_host(
        cx,
        vec![
            node("a", 0.0, 0.0, 100.0, 50.0),
            node("b", 200.0, 0.0, 100.0, 50.0),
        ],
        Vec::new(),
    );
    let controller = GraphController::new();
    attach(
        &host,
        cx,
        &controller,
        Bounds::new(host_point(0.0, 0.0), size(px(800.0), px(600.0))),
    );
    let ids = vec![NodeId::new("a"), NodeId::new("b")];
    cx.update(|window, cx| controller.select_nodes(ids.clone(), window, cx));
    let events = host.read_with(cx, |host, _| host.events.borrow().clone());
    let selection = selection_of(&events).expect("selection event");
    assert_eq!(selection.nodes(), ids.as_slice());
    assert!(selection.edges().is_empty());
}

fn animated_host(
    cx: &mut TestAppContext,
) -> (Entity<Host>, &mut VisualTestContext, GraphController) {
    let (host, cx, controller) = host_with_minimap(cx);
    cx.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(false);
    });
    host.update(cx, |host, cx| {
        host.config.viewport_duration = MotionTokens::default().normal;
        cx.notify();
    });
    frame(cx);
    (host, cx, controller)
}

fn commits(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<Viewport> {
    host.read_with(cx, |host, _| {
        host.events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                GraphEvent::ViewportChanged(viewport) => Some(*viewport),
                _ => None,
            })
            .collect()
    })
}

#[gpui_kit::test]
fn viewport_previews_world_center_and_log_zoom_then_commits_once(cx: &mut TestAppContext) {
    let (host, cx, controller) = animated_host(cx);
    let motion = MotionTokens::default();
    cx.update(|window, _| controller.center_on(Point::new(700., 300.), Some(4.), window));
    frame(cx);
    cx.background_executor.advance_clock(motion.normal / 2);
    frame(cx);
    let curve = motion.easing_move;
    let easing = Easing::cubic_bezier(curve.x1, curve.y1, curve.x2, curve.y2).unwrap_or_default();
    let progress = easing.sample(0.5);
    let center = controller.screen_to_world(Point::new(500., 400.));
    assert_close(center.x, 500. + 200. * progress);
    assert_close(center.y, 400. - 100. * progress);
    let sampled = host.read_with(cx, |host, _| host.viewport);
    assert_close(sampled.zoom, 4_f32.powf(progress));
    assert!(commits(&host, cx).is_empty());

    cx.background_executor.advance_clock(motion.normal / 2);
    frame(cx);
    let final_view = host.read_with(cx, |host, _| host.viewport);
    assert_eq!(final_view.zoom, 4.);
    assert_eq!(final_view.offset, Point::new(-2300., -800.));
    assert_eq!(commits(&host, cx), vec![final_view]);
    assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) <= 1);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    cx.update(|window, _| controller.reset_zoom(window));
    frame(cx);
    cx.background_executor.advance_clock(motion.normal);
    frame(cx);
    let reset = host.read_with(cx, |host, _| host.viewport);
    assert_eq!(reset.zoom, 1.);
    assert_eq!(reset.offset, Point::new(-200., 100.));
}

#[gpui_kit::test]
fn pointer_down_commits_the_current_sample_and_stops_the_transition(cx: &mut TestAppContext) {
    let (host, cx, controller) = animated_host(cx);
    let duration = MotionTokens::default().normal;
    cx.update(|window, _| controller.center_on(Point::new(100., 200.), None, window));
    frame(cx);
    cx.background_executor.advance_clock(duration / 2);
    frame(cx);
    let sampled = host.read_with(cx, |host, _| host.viewport);
    assert!(sampled.offset.x > 0. && sampled.offset.x < 400.);
    cx.simulate_mouse_down(
        host_point(60., 80.),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(commits(&host, cx), vec![sampled]);
    cx.background_executor.advance_clock(duration);
    frame(cx);
    assert_eq!(host.read_with(cx, |host, _| host.viewport), sampled);
    assert_eq!(commits(&host, cx), vec![sampled]);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn reduced_motion_jumps_without_previews_or_an_idle_frame(cx: &mut TestAppContext) {
    let (host, cx, controller) = animated_host(cx);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        controller.center_on(Point::new(50., 100.), Some(2.), window);
    });
    frame(cx);
    let viewport = host.read_with(cx, |host, _| host.viewport);
    assert_eq!(viewport.zoom, 2.);
    assert_eq!(viewport.offset, Point::new(400., 200.));
    assert_eq!(commits(&host, cx), vec![viewport]);
    assert!(host.read_with(cx, |host, _| {
        host.events
            .borrow()
            .iter()
            .all(|event| !matches!(event, GraphEvent::ViewportPreview(_)))
    }));
    assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) <= 1);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn minimap_click_animates_but_drag_takes_over_immediately(cx: &mut TestAppContext) {
    let (host, cx, _) = animated_host(cx);
    let duration = MotionTokens::default().normal;
    let target = minimap_point(250., 200.);
    cx.simulate_mouse_down(target, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    frame(cx);
    cx.background_executor.advance_clock(duration / 2);
    frame(cx);
    let sampled = host.read_with(cx, |host, _| host.viewport);
    assert!(sampled.offset.x > 0. && sampled.offset.x < 250.);
    assert!(commits(&host, cx).is_empty());
    cx.simulate_mouse_down(target, MouseButton::Left, Modifiers::default());
    let end = minimap_point(300., 300.);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    let dragged = host.read_with(cx, |host, _| host.viewport);
    assert_ne!(dragged, sampled);
    cx.background_executor.advance_clock(duration);
    frame(cx);
    assert_eq!(host.read_with(cx, |host, _| host.viewport), dragged);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
}

#[gpui_kit::test]
fn node_focus_centers_measured_bounds_then_stops_after_one_glow(cx: &mut TestAppContext) {
    let (host, cx) = open_host(
        cx,
        vec![node("target", 1200., 800., 100., 50.).with_fixed_size(true)],
        Vec::new(),
    );
    let controller = GraphController::new();
    let motion = MotionTokens::default();
    cx.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(false);
    });
    cx.run_until_parked();
    controller.focus_node_on_layout(NodeId::new("target"));
    host.update(cx, |host, cx| {
        host.controller = Some(controller.clone());
        host.config.viewport_duration = motion.normal;
        cx.notify();
    });
    frame(cx);
    frame(cx);
    cx.background_executor.advance_clock(motion.normal);
    frame(cx);
    let target = host.read_with(cx, |host, _| host.viewport);
    assert_eq!(target.offset, Point::new(-750., -425.));
    assert_eq!(commits(&host, cx), vec![target]);
    assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) > 0);
    cx.background_executor.advance_clock(motion.emphasis);
    frame(cx);
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    assert_eq!(commits(&host, cx), vec![target]);
}
