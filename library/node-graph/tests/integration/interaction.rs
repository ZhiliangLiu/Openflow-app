use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::Entity;
use gpui_kit::ExternalPaths;
use gpui_kit::FileDropEvent;
use gpui_kit::Modifiers;
use gpui_kit::MouseButton;
use gpui_kit::MouseDownEvent;
use gpui_kit::MouseExitEvent;
use gpui_kit::PinchEvent;
use gpui_kit::ScrollDelta;
use gpui_kit::ScrollEvent;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::point;
use gpui_kit::px;
use node_graph::EdgeId;
use node_graph::EdgePresentation;
use node_graph::EdgeStyle;
use node_graph::GraphController;
use node_graph::GraphEdge;
use node_graph::GraphEvent;
use node_graph::GraphNode;
use node_graph::GraphTool;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::PortId;
use node_graph::PortRef;
use node_graph::PortSide;
use node_graph::Selection;
use node_graph::Size;

use crate::support_host::Host;
use crate::support_host::host_point;
use crate::support_host::last_viewport;
use crate::support_host::node_with_port;
use crate::support_host::open_host;
use crate::support_host::screen_world;
use crate::support_host::selection_of;
use crate::support_host::viewport as make_viewport;

fn node(id: &str, x: f32, y: f32, width: f32, height: f32) -> GraphNode {
    let mut node = GraphNode::default();
    node.id = NodeId::new(id);
    node.position = Point::new(x, y);
    node.size = Some(Size::new(width, height));
    node
}

fn edge(id: &str, from: PortRef, to: PortRef) -> GraphEdge {
    let mut edge = GraphEdge::default();
    edge.id = EdgeId::new(id);
    edge.from = from;
    edge.to = to;
    edge.style = EdgeStyle::Bezier;
    edge
}

fn port_ref(node: &str, port: &str) -> PortRef {
    let mut port_ref = PortRef::default();
    port_ref.node = NodeId::new(node);
    port_ref.port = PortId::new(port);
    port_ref
}

fn fixture() -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let (mut a, a_out) = node_with_port(
        "a",
        Point::new(0.0, 0.0),
        Size::new(200.0, 100.0),
        "out",
        PortSide::Right,
        50.0,
    );
    a.resizable = true;
    let (b, b_in) = node_with_port(
        "b",
        Point::new(300.0, 0.0),
        Size::new(200.0, 100.0),
        "in",
        PortSide::Left,
        50.0,
    );
    let c = node("c", 0.0, 200.0, 200.0, 100.0);
    let mut d = node("d", 300.0, 200.0, 200.0, 100.0);
    d.draggable = false;
    (vec![a, b, c, d], vec![edge("e", a_out, b_in)])
}

fn events(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<GraphEvent> {
    host.read_with(cx, |host, _| host.events.borrow().clone())
}

fn clear_events(host: &Entity<Host>, cx: &mut VisualTestContext) {
    host.update(cx, |host, _| host.events.borrow_mut().clear());
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Default::default()
    }
}

fn control() -> Modifiers {
    Modifiers {
        control: true,
        ..Default::default()
    }
}

fn click(cx: &mut VisualTestContext, x: f32, y: f32) {
    click_with(cx, x, y, Modifiers::default());
}

fn click_with(cx: &mut VisualTestContext, x: f32, y: f32, modifiers: Modifiers) {
    cx.simulate_mouse_down(host_point(x, y), MouseButton::Left, modifiers);
    cx.simulate_mouse_up(host_point(x, y), MouseButton::Left, modifiers);
}

fn drag(cx: &mut VisualTestContext, from: (f32, f32), to: (f32, f32), steps: usize) {
    drag_with(cx, from, to, steps, Modifiers::default());
}

fn drag_with(
    cx: &mut VisualTestContext,
    from: (f32, f32),
    to: (f32, f32),
    steps: usize,
    modifiers: Modifiers,
) {
    cx.simulate_mouse_down(host_point(from.0, from.1), MouseButton::Left, modifiers);
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        cx.simulate_mouse_move(
            host_point(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t),
            Some(MouseButton::Left),
            modifiers,
        );
    }
    cx.simulate_mouse_up(host_point(to.0, to.1), MouseButton::Left, modifiers);
}

fn selected_node_ids(selection: &Selection) -> Vec<NodeId> {
    selection.nodes().to_vec()
}

fn double_click_at(cx: &mut VisualTestContext, x: f32, y: f32) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: host_point(x, y),
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_mouse_up(host_point(x, y), MouseButton::Left, Modifiers::default());
}

fn hover_events(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<Option<NodeId>> {
    events(host, cx)
        .into_iter()
        .filter_map(|event| match event {
            GraphEvent::NodeHovered(node) => Some(node),
            _ => None,
        })
        .collect()
}

fn move_mouse(cx: &mut VisualTestContext, x: f32, y: f32) {
    cx.simulate_mouse_move(host_point(x, y), None, Modifiers::default());
}

fn reset_viewport(host: &Entity<Host>, cx: &mut VisualTestContext) {
    host.update(cx, |host, cx| {
        host.viewport = make_viewport(Point::default(), 1.0);
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn drag_emits_single_nodes_moved_on_release(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        cx.simulate_mouse_move(
            host_point(100.0 + 40.0 * t, 50.0 + 40.0 * t),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        let moved = events(&host, cx)
            .iter()
            .filter(|event| matches!(event, GraphEvent::NodesMoved(_)))
            .count();
        assert_eq!(moved, 0);
    }
    cx.simulate_mouse_up(
        host_point(140.0, 90.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    let host_events = events(&host, cx);
    let moved: Vec<_> = host_events
        .iter()
        .filter_map(|event| match event {
            GraphEvent::NodesMoved(positions) => Some(positions.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0], vec![(NodeId::new("a"), Point::new(40.0, 40.0))]);
}

#[gpui_kit::test]
fn rejected_move_restores_position(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, _| host.apply_events = false);
    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(140.0, 90.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let padding = crate::support_host::default_padding();
    let dragged = cx.debug_bounds("node-a").expect("dragged bounds");
    assert!((f32::from(dragged.origin.x) - (40.0 + padding)).abs() < 1.0);
    cx.simulate_mouse_up(
        host_point(140.0, 90.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let restored = cx.debug_bounds("node-a").expect("restored bounds");
    assert!((f32::from(restored.origin.x) - padding).abs() < 1.0);
}

#[gpui_kit::test]
fn multi_selection_drag_moves_selected_draggable_nodes(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 100.0, 50.0);
    click_with(cx, 400.0, 50.0, shift());
    click_with(cx, 400.0, 250.0, shift());
    clear_events(&host, cx);
    drag(cx, (100.0, 50.0), (140.0, 90.0), 4);
    let moved: Vec<Vec<(NodeId, Point)>> = events(&host, cx)
        .iter()
        .filter_map(|event| match event {
            GraphEvent::NodesMoved(positions) => Some(positions.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(moved.len(), 1);
    let ids: Vec<NodeId> = moved[0].iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(ids, vec![NodeId::new("a"), NodeId::new("b")]);
    assert!(!ids.contains(&NodeId::new("c")));
    assert!(!ids.contains(&NodeId::new("d")));
}

#[gpui_kit::test]
fn drag_snaps_each_node_to_grid(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.config.snap = Some(16.0);
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, (100.0, 50.0), (140.0, 80.0), 4);
    let positions: Vec<(NodeId, Point)> = events(&host, cx)
        .iter()
        .find_map(|event| match event {
            GraphEvent::NodesMoved(positions) => Some(positions.clone()),
            _ => None,
        })
        .expect("nodes moved");
    assert_eq!(positions, vec![(NodeId::new("a"), Point::new(48.0, 32.0))]);
    for (_, position) in positions {
        assert_eq!(position.x % 16.0, 0.0);
        assert_eq!(position.y % 16.0, 0.0);
    }
}

#[gpui_kit::test]
fn click_without_drag_reports_node_clicked(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 100.0, 50.0);
    let clicked: Vec<NodeId> = events(&host, cx)
        .into_iter()
        .filter_map(|event| match event {
            GraphEvent::NodeClicked(node) => Some(node),
            _ => None,
        })
        .collect();
    assert_eq!(clicked, vec![NodeId::new("a")]);
    clear_events(&host, cx);
    drag(cx, (100.0, 50.0), (140.0, 90.0), 6);
    assert!(
        !events(&host, cx)
            .iter()
            .any(|event| matches!(event, GraphEvent::NodeClicked(_)))
    );
    clear_events(&host, cx);
    drag(cx, (400.0, 250.0), (440.0, 290.0), 6);
    assert!(
        !events(&host, cx)
            .iter()
            .any(|event| matches!(event, GraphEvent::NodeClicked(_)))
    );
}

#[gpui_kit::test]
fn click_node_selects_it(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 100.0, 50.0);
    let recorded = events(&host, cx);
    let selection = selection_of(&recorded).expect("selection changed");
    assert_eq!(selected_node_ids(selection), vec![NodeId::new("a")]);
    clear_events(&host, cx);
    click_with(cx, 400.0, 50.0, shift());
    let recorded = events(&host, cx);
    let selection = selection_of(&recorded).expect("selection changed");
    assert_eq!(
        selected_node_ids(selection),
        vec![NodeId::new("a"), NodeId::new("b")]
    );
    clear_events(&host, cx);
    click_with(cx, 100.0, 50.0, shift());
    let recorded = events(&host, cx);
    let selection = selection_of(&recorded).expect("selection changed");
    assert_eq!(selected_node_ids(selection), vec![NodeId::new("b")]);
    clear_events(&host, cx);
    click_with(cx, 900.0, 700.0, shift());
    assert!(selection_of(&events(&host, cx)).is_none());
}

#[gpui_kit::test]
fn click_blank_clears_selection(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 100.0, 50.0);
    clear_events(&host, cx);
    click(cx, 900.0, 700.0);
    let recorded = events(&host, cx);
    let selection = selection_of(&recorded).expect("selection changed");
    assert!(selection.is_empty());
}

#[gpui_kit::test]
fn click_edge_selects_it(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 250.0, 50.0);
    let recorded = events(&host, cx);
    let selection = selection_of(&recorded).expect("selection changed");
    assert_eq!(selection.edges(), &[EdgeId::new("e")]);
    assert!(selection.nodes().is_empty());
}

#[gpui_kit::test]
fn marquee_selects_partially_overlapping_nodes(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    clear_events(&host, cx);
    drag_with(cx, (150.0, 150.0), (250.0, 250.0), 4, shift());
    let last = events(&host, cx)
        .iter()
        .rev()
        .find_map(|event| match event {
            GraphEvent::SelectionChanged(selection) => Some(selection.clone()),
            _ => None,
        })
        .expect("marquee selection");
    assert_eq!(selected_node_ids(&last), vec![NodeId::new("c")]);
    assert!(last_viewport(&events(&host, cx)).is_none());
}

#[gpui_kit::test]
fn marquee_tool_drag_marquees_without_shift(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.config.tool = GraphTool::Marquee;
        cx.notify();
    });
    cx.run_until_parked();
    clear_events(&host, cx);
    drag(cx, (150.0, 150.0), (250.0, 250.0), 4);
    let last = events(&host, cx)
        .iter()
        .rev()
        .find_map(|event| match event {
            GraphEvent::SelectionChanged(selection) => Some(selection.clone()),
            _ => None,
        })
        .expect("marquee tool selection");
    assert_eq!(selected_node_ids(&last), vec![NodeId::new("c")]);
    assert!(last_viewport(&events(&host, cx)).is_none());
}

#[gpui_kit::test]
fn plain_left_drag_on_empty_canvas_pans_without_changing_selection(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 100.0, 50.0);
    cx.run_until_parked();
    clear_events(&host, cx);
    drag(cx, (900.0, 700.0), (850.0, 650.0), 3);
    let recorded = events(&host, cx);
    assert!(
        recorded
            .iter()
            .all(|event| !matches!(
                event,
                GraphEvent::SelectionChanged(_) | GraphEvent::NodesMoved(_)
            ))
    );
    let viewport = last_viewport(&recorded).expect("empty drag pan");
    assert_eq!(viewport.offset, Point::new(-50.0, -50.0));
    assert_eq!(
        host.read_with(cx, |host, _| host.selection.nodes().to_vec()),
        vec![NodeId::new("a")]
    );
}

#[gpui_kit::test]
fn empty_canvas_drag_mode_is_decided_at_mouse_down(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    clear_events(&host, cx);
    cx.simulate_mouse_down(
        host_point(900.0, 700.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(850.0, 650.0),
        Some(MouseButton::Left),
        shift(),
    );
    cx.simulate_mouse_up(
        host_point(850.0, 650.0),
        MouseButton::Left,
        shift(),
    );
    let recorded = events(&host, cx);
    let viewport = last_viewport(&recorded).expect("pan decided at press");
    assert_eq!(viewport.offset, Point::new(-50.0, -50.0));
    assert!(
        recorded
            .iter()
            .all(|event| !matches!(event, GraphEvent::SelectionChanged(_)))
    );

    reset_viewport(&host, cx);
    clear_events(&host, cx);
    cx.simulate_mouse_down(
        host_point(150.0, 150.0),
        MouseButton::Left,
        shift(),
    );
    cx.simulate_mouse_move(
        host_point(250.0, 250.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        host_point(250.0, 250.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    let recorded = events(&host, cx);
    let last = recorded
        .iter()
        .rev()
        .find_map(|event| match event {
            GraphEvent::SelectionChanged(selection) => Some(selection.clone()),
            _ => None,
        })
        .expect("marquee selection decided at press");
    assert_eq!(selected_node_ids(&last), vec![NodeId::new("c")]);
    assert!(last_viewport(&recorded).is_none());
}

fn connection_fixture(distance: f32) -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let (a, _) = node_with_port(
        "a",
        Point::new(0.0, 0.0),
        Size::new(40.0, 20.0),
        "out",
        PortSide::Right,
        10.0,
    );
    let (b, _) = node_with_port(
        "b",
        Point::new(40.0, distance),
        Size::new(40.0, 20.0),
        "in",
        PortSide::Left,
        10.0,
    );
    (vec![a, b], vec![])
}

fn assert_screen_snap_radius(cx: &mut TestAppContext, zoom: f32) {
    let (nodes, edges) = connection_fixture(200.0 / zoom);
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.viewport = make_viewport(Point::new(100.0, 100.0), zoom);
        cx.notify();
    });
    cx.run_until_parked();
    let start = (100.0 + 40.0 * zoom, 100.0 + 10.0 * zoom);
    let target_y = 100.0 + (200.0 / zoom + 10.0) * zoom;
    for (gap, expected) in [(10.0, true), (30.0, false)] {
        clear_events(&host, cx);
        drag(cx, start, (start.0, target_y - gap), 3);
        let connected = events(&host, cx)
            .iter()
            .any(|event| matches!(event, GraphEvent::Connected { .. }));
        assert_eq!(connected, expected, "zoom {zoom} gap {gap}");
    }
}

#[gpui_kit::test]
fn connection_snap_radius_is_screen_constant_at_min_zoom(cx: &mut TestAppContext) {
    assert_screen_snap_radius(cx, 0.2);
}

#[gpui_kit::test]
fn connection_snap_radius_is_screen_constant_at_max_zoom(cx: &mut TestAppContext) {
    assert_screen_snap_radius(cx, 8.0);
}

#[gpui_kit::test]
fn huge_connection_radius_is_bounded(cx: &mut TestAppContext) {
    let (nodes, edges) = connection_fixture(200.0);
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.config.connection_radius = 1e30;
        host.viewport = make_viewport(Point::new(100.0, 100.0), 1.0);
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, (140.0, 110.0), (140.0, 280.0), 3);
    assert!(
        events(&host, cx)
            .iter()
            .any(|event| matches!(event, GraphEvent::Connected { .. }))
    );
}

#[gpui_kit::test]
fn connection_accepted_by_validator_emits_connected(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    drag(cx, (200.0, 50.0), (300.0, 50.0), 4);
    let connected: Vec<GraphEvent> = events(&host, cx)
        .into_iter()
        .filter(|event| matches!(event, GraphEvent::Connected { .. }))
        .collect();
    assert_eq!(connected.len(), 1);
    assert_eq!(
        connected[0],
        GraphEvent::Connected {
            from: port_ref("a", "out"),
            to: port_ref("b", "in"),
        }
    );
}

#[gpui_kit::test]
fn connection_rejected_or_released_on_blank_emits_dropped(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.accept_connections = false;
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, (200.0, 50.0), (900.0, 700.0), 4);
    let dropped: Vec<GraphEvent> = events(&host, cx)
        .into_iter()
        .filter(|event| matches!(event, GraphEvent::ConnectionDropped { .. }))
        .collect();
    assert_eq!(dropped.len(), 1);
    assert_eq!(
        dropped[0],
        GraphEvent::ConnectionDropped {
            from: port_ref("a", "out"),
            position: Point::new(900.0, 700.0),
        }
    );
    clear_events(&host, cx);
    drag(cx, (200.0, 50.0), (400.0, 50.0), 4);
    assert!(events(&host, cx).iter().all(|event| !matches!(
        event,
        GraphEvent::Connected { .. } | GraphEvent::ConnectionDropped { .. }
    )));
}

#[gpui_kit::test]
fn right_click_reports_context_target(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    for (x, y) in [(100.0, 50.0), (250.0, 50.0), (900.0, 700.0)] {
        cx.simulate_mouse_down(host_point(x, y), MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(host_point(x, y), MouseButton::Right, Modifiers::default());
    }
    let targets: Vec<node_graph::GraphTarget> = events(&host, cx)
        .into_iter()
        .filter_map(|event| match event {
            GraphEvent::ContextMenu { target, .. } => Some(target),
            _ => None,
        })
        .collect();
    assert_eq!(
        targets,
        vec![
            node_graph::GraphTarget::Node(NodeId::new("a")),
            node_graph::GraphTarget::Edge(EdgeId::new("e")),
            node_graph::GraphTarget::Canvas,
        ]
    );
}

#[gpui_kit::test]
fn double_click_activates_node_and_edge(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    for (x, y) in [(100.0, 50.0), (250.0, 50.0)] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: host_point(x, y),
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_mouse_up(host_point(x, y), MouseButton::Left, Modifiers::default());
    }
    let activated: Vec<GraphEvent> = events(&host, cx)
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                GraphEvent::NodeActivated(_) | GraphEvent::EdgeActivated(_)
            )
        })
        .collect();
    assert_eq!(
        activated,
        vec![
            GraphEvent::NodeActivated(NodeId::new("a")),
            GraphEvent::EdgeActivated(EdgeId::new("e")),
        ]
    );
    assert!(
        !events(&host, cx)
            .iter()
            .any(|event| matches!(event, GraphEvent::NodeClicked(_)))
    );
}

#[gpui_kit::test]
fn wheel_pans_and_ctrl_wheel_zooms_at_cursor(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    cx.simulate_event(ScrollEvent {
        position: host_point(500.0, 400.0),
        delta: ScrollDelta::Pixels(point(px(10.0), px(20.0))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    let panned = last_viewport(&events(&host, cx)).expect("pan viewport");
    assert_eq!(panned.offset, Point::new(10.0, 20.0));
    let before = panned;
    cx.simulate_event(ScrollEvent {
        position: host_point(500.0, 400.0),
        delta: ScrollDelta::Pixels(point(px(0.0), px(100.0))),
        modifiers: control(),
        ..Default::default()
    });
    let zoomed = last_viewport(&events(&host, cx)).expect("zoom viewport");
    assert!((zoomed.zoom - 2f32.powf(0.2)).abs() < 1e-5);
    let world_before = screen_world(before, 500.0, 400.0);
    let world_after = screen_world(zoomed, 500.0, 400.0);
    assert!((world_before.x - world_after.x).abs() < 1e-3);
    assert!((world_before.y - world_after.y).abs() < 1e-3);
}

#[gpui_kit::test]
fn pinch_zooms_at_cursor(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    cx.simulate_event(PinchEvent {
        position: host_point(500.0, 400.0),
        delta: 0.1,
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    let viewport = last_viewport(&events(&host, cx)).expect("pinch viewport");
    assert!((viewport.zoom - 1.1).abs() < 1e-5);
    let world = screen_world(viewport, 500.0, 400.0);
    assert!((world.x - 500.0).abs() < 1e-3);
    assert!((world.y - 400.0).abs() < 1e-3);
}

#[gpui_kit::test]
fn middle_drag_pans(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    cx.simulate_mouse_down(
        host_point(500.0, 400.0),
        MouseButton::Middle,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(540.0, 430.0),
        Some(MouseButton::Middle),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        host_point(540.0, 430.0),
        MouseButton::Middle,
        Modifiers::default(),
    );
    let viewport = last_viewport(&events(&host, cx)).expect("middle pan");
    assert_eq!(viewport.offset, Point::new(40.0, 30.0));
}

#[gpui_kit::test]
fn pan_tool_drag_pans_canvas(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.config.tool = GraphTool::Pan;
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, (900.0, 700.0), (850.0, 650.0), 3);
    let viewport = last_viewport(&events(&host, cx)).expect("pan tool viewport");
    assert_eq!(viewport.offset, Point::new(-50.0, -50.0));
}

#[gpui_kit::test]
fn resize_emits_single_node_resized(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 100.0, 50.0);
    cx.run_until_parked();
    clear_events(&host, cx);
    drag(cx, (195.0, 95.0), (215.0, 115.0), 3);
    let resized: Vec<GraphEvent> = events(&host, cx)
        .into_iter()
        .filter(|event| matches!(event, GraphEvent::NodeResized(_, _)))
        .collect();
    assert_eq!(resized.len(), 1);
    assert_eq!(
        resized[0],
        GraphEvent::NodeResized(NodeId::new("a"), Size::new(220.0, 120.0))
    );
}

#[gpui_kit::test]
fn file_drop_reports_world_position(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let mut paths = ExternalPaths::default();
    paths.0.push(PathBuf::from("/tmp/openflow-drop"));
    cx.simulate_event(FileDropEvent::Entered {
        position: host_point(300.0, 200.0),
        paths: paths.clone(),
    });
    cx.simulate_event(FileDropEvent::Submit {
        position: host_point(300.0, 200.0),
    });
    let dropped: Vec<GraphEvent> = events(&host, cx)
        .into_iter()
        .filter(|event| matches!(event, GraphEvent::Drop { .. }))
        .collect();
    assert_eq!(dropped.len(), 1);
    assert_eq!(
        dropped[0],
        GraphEvent::Drop {
            position: Point::new(300.0, 200.0),
            payload: node_graph::DropPayload::Files(vec![PathBuf::from("/tmp/openflow-drop")]),
        }
    );
}

#[gpui_kit::test]
fn delete_emits_edge_remove_requested(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    click(cx, 250.0, 50.0);
    cx.run_until_parked();
    clear_events(&host, cx);
    cx.simulate_keystrokes("delete");
    cx.simulate_keystrokes("backspace");
    let removed: Vec<Vec<EdgeId>> = events(&host, cx)
        .into_iter()
        .filter_map(|event| match event {
            GraphEvent::EdgeRemoveRequested(edges) => Some(edges),
            _ => None,
        })
        .collect();
    assert_eq!(removed.len(), 2);
    assert_eq!(removed[0], vec![EdgeId::new("e")]);
    assert_eq!(removed[1], vec![EdgeId::new("e")]);
}

#[gpui_kit::test]
fn lost_button_cancels_drag(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(140.0, 90.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_move(host_point(160.0, 110.0), None, Modifiers::default());
    cx.simulate_mouse_up(
        host_point(160.0, 110.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(
        events(&host, cx)
            .iter()
            .all(|event| !matches!(event, GraphEvent::NodesMoved(_)))
    );
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let padding = crate::support_host::default_padding();
    let bounds = cx.debug_bounds("node-a").expect("node-a bounds");
    assert!((f32::from(bounds.origin.x) - padding).abs() < 1.0);
}

#[gpui_kit::test]
fn double_click_blank_emits_canvas_double_clicked_in_world_coords(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let viewport = make_viewport(Point::new(100.0, 50.0), 2.0);
    host.update(cx, |host, cx| {
        host.viewport = viewport;
        cx.notify();
    });
    cx.run_until_parked();
    clear_events(&host, cx);
    double_click_at(cx, 900.0, 700.0);
    let position = events(&host, cx)
        .into_iter()
        .find_map(|event| match event {
            GraphEvent::CanvasDoubleClicked { position } => Some(position),
            _ => None,
        })
        .expect("canvas double clicked");
    assert!((position.x - (900.0 - viewport.offset.x) / viewport.zoom).abs() < 1e-3);
    assert!((position.y - (700.0 - viewport.offset.y) / viewport.zoom).abs() < 1e-3);
    clear_events(&host, cx);
    double_click_at(cx, 300.0, 150.0);
    double_click_at(cx, 600.0, 150.0);
    let activated: Vec<GraphEvent> = events(&host, cx)
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                GraphEvent::NodeActivated(_) | GraphEvent::EdgeActivated(_)
            )
        })
        .collect();
    assert_eq!(
        activated,
        vec![
            GraphEvent::NodeActivated(NodeId::new("a")),
            GraphEvent::EdgeActivated(EdgeId::new("e")),
        ]
    );
}

#[gpui_kit::test]
fn node_hover_emits_only_on_change_and_clears_on_leave_or_drag(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let a = NodeId::new("a");
    let b = NodeId::new("b");

    move_mouse(cx, 100.0, 50.0);
    move_mouse(cx, 120.0, 60.0);
    move_mouse(cx, 140.0, 70.0);
    move_mouse(cx, 400.0, 50.0);
    move_mouse(cx, 900.0, 700.0);
    move_mouse(cx, 100.0, 50.0);
    assert_eq!(
        hover_events(&host, cx),
        vec![Some(a.clone()), Some(b.clone()), None, Some(a.clone())]
    );

    cx.simulate_event(MouseExitEvent {
        position: host_point(1200.0, 900.0),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    assert_eq!(hover_events(&host, cx).last(), Some(&None));

    clear_events(&host, cx);
    move_mouse(cx, 100.0, 50.0);
    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(140.0, 90.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        host_point(140.0, 90.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(hover_events(&host, cx), vec![Some(a.clone()), None]);

    reset_viewport(&host, cx);
    clear_events(&host, cx);
    move_mouse(cx, 140.0, 90.0);
    cx.simulate_event(ScrollEvent {
        position: host_point(500.0, 400.0),
        delta: ScrollDelta::Pixels(point(px(10.0), px(20.0))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    assert_eq!(hover_events(&host, cx), vec![Some(a.clone()), None]);
    clear_events(&host, cx);
    cx.simulate_event(ScrollEvent {
        position: host_point(500.0, 400.0),
        delta: ScrollDelta::Pixels(point(px(10.0), px(20.0))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    assert!(hover_events(&host, cx).is_empty());

    reset_viewport(&host, cx);
    clear_events(&host, cx);
    move_mouse(cx, 140.0, 90.0);
    cx.simulate_event(ScrollEvent {
        position: host_point(500.0, 400.0),
        delta: ScrollDelta::Pixels(point(px(0.0), px(100.0))),
        modifiers: control(),
        ..Default::default()
    });
    assert_eq!(hover_events(&host, cx), vec![Some(a.clone()), None]);

    reset_viewport(&host, cx);
    clear_events(&host, cx);
    move_mouse(cx, 140.0, 90.0);
    cx.simulate_event(PinchEvent {
        position: host_point(500.0, 400.0),
        delta: 0.1,
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    assert_eq!(hover_events(&host, cx), vec![Some(a), None]);
}

#[gpui_kit::test]
fn hidden_inactive_edges_are_not_hit_while_highlighted_edges_remain_hittable(
    cx: &mut TestAppContext,
) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.apply_events = false;
        host.edge_presentation = EdgePresentation::new().with_visible(false);
        cx.notify();
    });
    cx.run_until_parked();
    double_click_at(cx, 250.0, 50.0);
    let recorded = events(&host, cx);
    assert!(
        recorded
            .iter()
            .any(|event| matches!(event, GraphEvent::CanvasDoubleClicked { .. }))
    );
    assert!(
        !recorded
            .iter()
            .any(|event| matches!(event, GraphEvent::EdgeActivated(_)))
    );

    clear_events(&host, cx);
    host.update(cx, |host, cx| {
        host.edge_presentation = EdgePresentation::new()
            .with_visible(false)
            .with_highlighted_edges(Arc::new(HashSet::from([EdgeId::new("e")])));
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, 250.0, 50.0);
    let recorded = events(&host, cx);
    let selection = selection_of(&recorded).expect("edge selected");
    assert_eq!(selection.edges(), &[EdgeId::new("e")]);
    clear_events(&host, cx);
    double_click_at(cx, 250.0, 50.0);
    assert!(
        events(&host, cx)
            .iter()
            .any(|event| *event == GraphEvent::EdgeActivated(EdgeId::new("e")))
    );
}

#[gpui_kit::test]
fn removing_hovered_node_clears_hover_to_none(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    move_mouse(cx, 100.0, 50.0);
    assert_eq!(hover_events(&host, cx), vec![Some(NodeId::new("a"))]);
    clear_events(&host, cx);
    host.update(cx, |host, cx| {
        host.nodes.retain(|node| node.id != NodeId::new("a"));
        let nodes = host.nodes.clone();
        let edges = host.edges.clone();
        host.graph
            .update(cx, |graph, _| graph.replace(nodes, edges));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(hover_events(&host, cx), vec![None]);
}

fn alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Default::default()
    }
}

#[gpui_kit::test]
fn drag_alt_while_still_release_and_escape_commit_correctly(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.config.snap = Some(16.0);
        cx.notify();
    });
    cx.run_until_parked();

    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(140.0, 80.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_move(host_point(140.0, 80.0), Some(MouseButton::Left), alt());
    cx.simulate_mouse_up(host_point(140.0, 80.0), MouseButton::Left, alt());
    let moved: Vec<Vec<(NodeId, Point)>> = events(&host, cx)
        .iter()
        .filter_map(|event| match event {
            GraphEvent::NodesMoved(positions) => Some(positions.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(moved.len(), 1, "one commit per drag");
    assert_eq!(moved[0], vec![(NodeId::new("a"), Point::new(40.0, 30.0))]);
    let host_events = events(&host, cx);
    assert!(
        !host_events
            .iter()
            .any(|event| matches!(event, GraphEvent::NodeResized(_, _))),
        "alt inverts the grid instead of resizing"
    );

    clear_events(&host, cx);
    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(160.0, 110.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_move(host_point(160.0, 110.0), None, Modifiers::default());
    cx.simulate_mouse_up(
        host_point(160.0, 110.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(
        !events(&host, cx)
            .iter()
            .any(|event| matches!(event, GraphEvent::NodesMoved(_))),
        "a lost button discards the drag"
    );
}

fn moved_events(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<Vec<(NodeId, Point)>> {
    events(host, cx)
        .iter()
        .filter_map(|event| match event {
            GraphEvent::NodesMoved(positions) => Some(positions.clone()),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn canvas_controller_nudges_and_space_pans(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.controller = Some(GraphController::new());
        cx.notify();
    });
    cx.run_until_parked();
    let controller = host.read_with(cx, |host, _| host.controller.clone().expect("controller"));
    click(cx, 100.0, 50.0);
    cx.run_until_parked();
    clear_events(&host, cx);
    cx.update(|window, cx| {
        assert!(controller.nudge_selection(Point::new(1.0, 0.0), window, cx));
        assert!(controller.nudge_selection(Point::new(10.0, 0.0), window, cx));
    });
    let moved = moved_events(&host, cx);
    assert_eq!(moved.len(), 2, "one event per accepted key press");
    assert_eq!(moved[0], vec![(NodeId::new("a"), Point::new(1.0, 0.0))]);
    assert_eq!(moved[1], vec![(NodeId::new("a"), Point::new(11.0, 0.0))]);

    clear_events(&host, cx);
    cx.update(|window, _| controller.set_space_pan(true, window));
    cx.run_until_parked();
    drag(cx, (900.0, 700.0), (850.0, 650.0), 3);
    assert!(
        moved_events(&host, cx).is_empty(),
        "space drags pan instead of moving nodes"
    );
    let viewport = last_viewport(&events(&host, cx)).expect("space pan");
    assert_eq!(viewport.offset, Point::new(-50.0, -50.0));
    cx.update(|window, _| controller.set_space_pan(false, window));
    cx.run_until_parked();
    clear_events(&host, cx);
    click(cx, 900.0, 700.0);
    assert!(
        !events(&host, cx).iter().any(|event| matches!(
            event,
            GraphEvent::ViewportChanged(_) | GraphEvent::NodesMoved(_)
        )),
        "releasing space ends pan mode for the next press"
    );
}

#[gpui_kit::test]
fn cancelling_a_drag_with_escape_emits_no_move(cx: &mut TestAppContext) {
    let (nodes, edges) = fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    host.update(cx, |host, cx| {
        host.controller = Some(GraphController::new());
        cx.notify();
    });
    cx.run_until_parked();
    let controller = host.read_with(cx, |host, _| host.controller.clone().expect("controller"));
    cx.simulate_mouse_down(
        host_point(100.0, 50.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        host_point(150.0, 90.0),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.update(|window, _| {
        assert!(controller.cancel_gesture(window));
    });
    cx.simulate_mouse_up(
        host_point(150.0, 90.0),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(moved_events(&host, cx).is_empty());
}
