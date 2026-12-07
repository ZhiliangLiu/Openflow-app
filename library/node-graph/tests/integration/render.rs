use gpui_kit::TestAppContext;
use node_graph::GraphNode;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::Size;

use crate::support::capture;
use crate::support::count;
use crate::support_host::default_padding;
use crate::support_host::open_host;
use crate::support_host::open_host_without_theme;
use crate::support_host::viewport as make_viewport;

fn node(id: &str, x: f32, y: f32, width: f32, height: f32) -> GraphNode {
    let mut node = GraphNode::default();
    node.id = NodeId::new(id);
    node.position = Point::new(x, y);
    node.size = Some(Size::new(width, height));
    node
}

fn assert_close(actual: f32, expected: f32, epsilon: f32) {
    assert!(
        (actual - expected).abs() <= epsilon,
        "expected {expected}, got {actual}"
    );
}

#[gpui_kit::test]
fn node_elements_follow_viewport_transform(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 100.0, 50.0, 200.0, 100.0)], vec![]);
    let viewport = make_viewport(Point::new(20.0, 30.0), 2.0);
    host.update(cx, |host, cx| {
        host.viewport = viewport;
        cx.notify();
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("node-a").expect("node-a bounds");
    let padding = default_padding();
    let expected_origin = Point::new(
        100.0 * 2.0 + 20.0 + padding * 2.0,
        50.0 * 2.0 + 30.0 + padding * 2.0,
    );
    assert_close(f32::from(bounds.origin.x), expected_origin.x, 0.01);
    assert_close(f32::from(bounds.origin.y), expected_origin.y, 0.01);
    assert_close(
        f32::from(bounds.size.width),
        (200.0 - padding * 2.0) * 2.0,
        0.01,
    );
    assert_close(
        f32::from(bounds.size.height),
        (100.0 - padding * 2.0) * 2.0,
        0.01,
    );
}

#[gpui_kit::test]
fn node_content_scales_with_zoom(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 10.0, 10.0, 400.0, 200.0)], vec![]);
    host.update(cx, |host, cx| {
        host.node_rem_width = Some(4.0);
        host.node_rem_height = 4.0;
        cx.notify();
    });
    cx.run_until_parked();
    let width_at_one = cx
        .debug_bounds("content-a")
        .map(|bounds| f32::from(bounds.size.width))
        .expect("content-a bounds at zoom 1");
    host.update(cx, |host, cx| {
        host.viewport = make_viewport(Point::default(), 2.0);
        cx.notify();
    });
    cx.run_until_parked();
    let width_at_two = cx
        .debug_bounds("content-a")
        .map(|bounds| f32::from(bounds.size.width))
        .expect("content-a bounds at zoom 2");
    assert_close(width_at_two, width_at_one * 2.0, 0.5);
}

#[gpui_kit::test]
fn detail_level_resolver_receives_zoom(cx: &mut TestAppContext) {
    let (host, cx) = open_host(cx, vec![node("a", 10.0, 10.0, 200.0, 100.0)], vec![]);
    host.update(cx, |host, cx| {
        host.viewport = make_viewport(Point::default(), 1.0);
        cx.notify();
    });
    cx.run_until_parked();
    let full = host.read_with(cx, |host, _| {
        host.levels
            .borrow()
            .iter()
            .any(|(_, level)| *level == node_graph::DetailLevel::Full)
    });
    assert!(full);
    host.update(cx, |host, cx| {
        host.viewport = make_viewport(Point::default(), 0.4);
        cx.notify();
    });
    cx.run_until_parked();
    let simplified = host.read_with(cx, |host, _| {
        host.levels
            .borrow()
            .iter()
            .any(|(_, level)| *level == node_graph::DetailLevel::Simplified)
    });
    assert!(simplified);
}

#[gpui_kit::test]
fn unmeasured_node_reports_measured_size_once(cx: &mut TestAppContext) {
    let mut measured_node = GraphNode::default();
    measured_node.id = NodeId::new("a");
    measured_node.position = Point::new(10.0, 10.0);
    let (host, cx) = open_host(cx, vec![measured_node], vec![]);
    cx.run_until_parked();
    let first = host.read_with(cx, |host, _| {
        host.events
            .borrow()
            .iter()
            .filter(|event| matches!(event, node_graph::GraphEvent::NodeMeasured(_, _)))
            .count()
    });
    assert_eq!(first, 1);
    host.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let second = host.read_with(cx, |host, _| {
        host.events
            .borrow()
            .iter()
            .filter(|event| matches!(event, node_graph::GraphEvent::NodeMeasured(_, _)))
            .count()
    });
    assert_eq!(second, 1);
}

#[gpui_kit::test]
fn missing_theme_warns_once_and_renders(cx: &mut TestAppContext) {
    let (rendered, events) = capture(|| {
        let (host, cx) =
            open_host_without_theme(cx, vec![node("a", 10.0, 10.0, 200.0, 100.0)], vec![]);
        host.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        host.read_with(cx, |host, _| host.rendered.borrow().len())
    });
    assert_eq!(count(&events, "theme global missing"), 1);
    assert_eq!(rendered, 1);
}
