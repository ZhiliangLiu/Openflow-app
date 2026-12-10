use gpui_kit::Bounds;
use gpui_kit::Entity;
use gpui_kit::Modifiers;
use gpui_kit::MouseButton;
use gpui_kit::MouseDownEvent;
use gpui_kit::ScrollDelta;
use gpui_kit::ScrollEvent;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::point;
use gpui_kit::px;
use gpui_kit::size;
use gpui_kit::test::TestWindowExt;
use node_graph::GraphController;
use node_graph::GraphEvent;
use node_graph::GraphNode;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::Size;
use node_graph::Viewport;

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
