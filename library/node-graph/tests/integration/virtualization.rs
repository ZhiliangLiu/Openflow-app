use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::Hsla;
use gpui_kit::Modifiers;
use gpui_kit::MouseButton;
use gpui_kit::TestAppContext;
use node_graph::EdgeId;
use node_graph::EdgePresentation;
use node_graph::GraphEvent;
use node_graph::GraphNode;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::Rect;
use node_graph::Size;
use node_graph::Viewport;

use crate::support::RecordedEvent;
use crate::support::capture;
use crate::support::count;
use crate::support::grid_graph;
use crate::support_host::host_point;
use crate::support_host::open_host;
use crate::support_host::viewport;

const VIEW: Size = Size::new(1000.0, 800.0);
const OVERSCAN: f32 = 200.0;

fn visible_world_rect(viewport: Viewport) -> Rect {
    let top_left = Point::new(
        (0.0 - viewport.offset.x) / viewport.zoom,
        (0.0 - viewport.offset.y) / viewport.zoom,
    );
    let bottom_right = Point::new(
        (VIEW.width - viewport.offset.x) / viewport.zoom,
        (VIEW.height - viewport.offset.y) / viewport.zoom,
    );
    Rect::from_corners(top_left, bottom_right).inflate(OVERSCAN / viewport.zoom)
}

fn expected_visible(nodes: &[GraphNode], viewport: Viewport) -> HashSet<NodeId> {
    let visible = visible_world_rect(viewport);
    nodes
        .iter()
        .filter(|node| {
            let rect = Rect::new(node.position, node.size.unwrap_or_default());
            rect.intersects(&visible)
        })
        .map(|node| node.id.clone())
        .collect()
}

fn rendered_set(rendered: &[NodeId]) -> HashSet<NodeId> {
    rendered.iter().cloned().collect()
}

#[gpui_kit::test]
fn five_thousand_nodes_render_only_visible_and_overscan(cx: &mut TestAppContext) {
    let (nodes, edges) = grid_graph(100, 50, 200.0, Some(Size::new(160.0, 80.0)));
    let (host, cx) = open_host(cx, nodes, edges);
    let viewports = [
        viewport(Point::default(), 1.0),
        viewport(Point::new(-500.0, 0.0), 1.0),
        viewport(Point::default(), 0.5),
        viewport(Point::default(), 4.0),
    ];
    for next in viewports {
        host.update(cx, |host, cx| {
            host.viewport = next;
            cx.notify();
        });
        cx.run_until_parked();
        let (rendered, expected) = host.read_with(cx, |host, _| {
            let rendered = rendered_set(&host.rendered.borrow());
            let expected = expected_visible(&host.nodes, next);
            (rendered, expected)
        });
        assert_eq!(rendered, expected);
        assert!(rendered.len() < 200, "{} nodes rendered", rendered.len());
    }
}

#[gpui_kit::test]
fn viewport_only_updates_do_no_graph_work(cx: &mut TestAppContext) {
    let (nodes, edges) = grid_graph(100, 50, 200.0, Some(Size::new(160.0, 80.0)));
    let (host, cx) = open_host(cx, nodes, edges);
    let viewports = [
        viewport(Point::new(-500.0, 0.0), 1.0),
        viewport(Point::default(), 0.5),
        viewport(Point::default(), 4.0),
    ];
    let (_, events) = capture(|| {
        for next in viewports {
            host.update(cx, |host, cx| {
                host.viewport = next;
                cx.notify();
            });
            cx.run_until_parked();
        }
    });
    assert_eq!(count(&events, "graph projection built"), 0);
    assert_eq!(count(&events, "graph projection updated"), 0);
    assert_eq!(count(&events, "spatial index rebuilt"), 0);
    assert_eq!(count(&events, "edge geometry computed"), 0);
}

#[gpui_kit::test]
fn moved_node_is_hit_at_new_position(cx: &mut TestAppContext) {
    let (nodes, edges) = grid_graph(5, 1, 200.0, Some(Size::new(160.0, 80.0)));
    let (host, cx) = open_host(cx, nodes, edges);
    let ((selected, cleared), recorded) = capture(|| {
        host.update(cx, |host, cx| {
            if let Some(node) = host
                .nodes
                .iter_mut()
                .find(|node| node.id == NodeId::new("n-0-2"))
            {
                node.position = Point::new(node.position.x, node.position.y + 100.0);
            }
            let nodes = host.nodes.clone();
            let edges = host.edges.clone();
            host.graph
                .update(cx, |graph, _| graph.replace(nodes, edges));
            cx.notify();
        });
        cx.run_until_parked();
        host.update(cx, |host, _| host.events.borrow_mut().clear());
        cx.simulate_mouse_down(
            host_point(480.0, 140.0),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            host_point(480.0, 140.0),
            MouseButton::Left,
            Modifiers::default(),
        );
        let selected = host.read_with(cx, |host, _| {
            host.events.borrow().iter().fold(None, |found, event| {
                if let GraphEvent::SelectionChanged(selection) = event {
                    Some(selection.clone())
                } else {
                    found
                }
            })
        });
        host.update(cx, |host, _| host.events.borrow_mut().clear());
        cx.simulate_mouse_down(
            host_point(480.0, 70.0),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            host_point(480.0, 70.0),
            MouseButton::Left,
            Modifiers::default(),
        );
        let cleared = host.read_with(cx, |host, _| {
            host.events.borrow().iter().fold(None, |found, event| {
                if let GraphEvent::SelectionChanged(selection) = event {
                    Some(selection.clone())
                } else {
                    found
                }
            })
        });
        (selected, cleared)
    });
    assert_eq!(
        selected.map(|selection| selection.nodes().to_vec()),
        Some(vec![NodeId::new("n-0-2")])
    );
    assert!(cleared.is_none_or(|selection| selection.is_empty()));
    let geometry_events: Vec<&RecordedEvent> = recorded
        .iter()
        .filter(|event| event.message == "edge geometry computed")
        .collect();
    assert_eq!(geometry_events.len(), 2);
    assert!(
        geometry_events
            .iter()
            .all(|event| event.level == tracing::Level::TRACE)
    );
}

#[gpui_kit::test]
fn edge_presentation_updates_do_no_graph_work(cx: &mut TestAppContext) {
    let (nodes, edges) = grid_graph(100, 50, 200.0, Some(Size::new(160.0, 80.0)));
    let (host, cx) = open_host(cx, nodes, edges);
    let highlight = Arc::new(HashSet::from([EdgeId::new("e-0-0")]));
    let (_, events) = capture(|| {
        for presentation in [
            EdgePresentation::new().with_visible(false),
            EdgePresentation::new().with_active_color(Some(Hsla {
                h: 0.4,
                s: 0.6,
                l: 0.5,
                a: 1.0,
            })),
            EdgePresentation::new().with_highlighted_edges(highlight.clone()),
            EdgePresentation::new().with_animated(true),
            EdgePresentation::new().with_reduced_motion(true),
        ] {
            host.update(cx, |host, cx| {
                host.edge_presentation = presentation;
                cx.notify();
            });
            cx.run_until_parked();
        }
    });
    assert_eq!(count(&events, "graph projection built"), 0);
    assert_eq!(count(&events, "graph projection updated"), 0);
    assert_eq!(count(&events, "spatial index rebuilt"), 0);
    assert_eq!(count(&events, "edge geometry computed"), 0);
}
