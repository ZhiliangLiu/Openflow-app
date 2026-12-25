use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::Entity;
use gpui_kit::Modifiers;
use gpui_kit::TestAppContext;
use gpui_kit::VisualTestContext;
use gpui_kit::test::TestWindowExt;
use node_graph::EdgeId;
use node_graph::EdgePresentation;
use node_graph::EdgeStyle;
use node_graph::FrameSample;
use node_graph::GraphEdge;
use node_graph::GraphNode;
use node_graph::GraphPerfSink;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::PortSide;
use node_graph::Selection;
use node_graph::Size;

use crate::support::RecordedEvent;
use crate::support::capture;
use crate::support::count;
use crate::support_host::Host;
use crate::support_host::default_padding;
use crate::support_host::host_point;
use crate::support_host::node_with_port;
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
fn provisional_node_measures_once_when_full_detail_is_required(cx: &mut TestAppContext) {
    let mut measured_node = GraphNode::default();
    measured_node.id = NodeId::new("a");
    measured_node.position = Point::new(10.0, 10.0);
    let (host, cx) = open_host(cx, vec![measured_node], vec![]);
    cx.run_until_parked();
    host.update(cx, |host, cx| {
        host.detail_threshold = 0.72;
        host.measure_full_detail_only = true;
        host.viewport = make_viewport(Point::default(), 0.4);
        host.nodes[0].size_is_provisional = true;
        let nodes = host.nodes.clone();
        host.graph
            .update(cx, |graph, _| graph.replace(nodes, Vec::new()));
        cx.notify();
    });
    frame(cx);
    host.read_with(cx, |host, _| {
        let simplified = host
            .levels
            .borrow()
            .iter()
            .any(|(_, level)| *level == node_graph::DetailLevel::Simplified);
        assert!(simplified);
        let measured = host
            .events
            .borrow()
            .iter()
            .filter(|event| matches!(event, node_graph::GraphEvent::NodeMeasured(_, _)))
            .count();
        assert_eq!(measured, 2);
    });
}

#[gpui_kit::test]
fn provisional_size_does_not_constrain_initial_layout(cx: &mut TestAppContext) {
    let mut provisional = node("provisional", 10.0, 10.0, 120.0, 60.0);
    provisional.size_is_provisional = true;
    let mut unmeasured = GraphNode::default();
    unmeasured.id = NodeId::new("unmeasured");
    unmeasured.position = Point::new(200.0, 10.0);
    let (host, cx) = open_host(cx, vec![provisional, unmeasured], vec![]);

    host.read_with(cx, |host, _| {
        let events = host.events.borrow();
        let measured = |node: &str| {
            events.iter().find_map(|event| match event {
                node_graph::GraphEvent::NodeMeasured(id, size) if id.as_str() == node => {
                    Some(*size)
                }
                _ => None,
            })
        };
        assert!(measured("unmeasured").is_some());
        assert_eq!(measured("provisional"), measured("unmeasured"));
    });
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

fn edge_fixture() -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let (a, from) = node_with_port(
        "a",
        Point::new(0.0, 0.0),
        Size::new(200.0, 100.0),
        "out",
        PortSide::Right,
        50.0,
    );
    let (b, to) = node_with_port(
        "b",
        Point::new(300.0, 0.0),
        Size::new(200.0, 100.0),
        "in",
        PortSide::Left,
        50.0,
    );
    let mut edge = GraphEdge::default();
    edge.id = EdgeId::new("e");
    edge.from = from;
    edge.to = to;
    edge.style = EdgeStyle::Bezier;
    (vec![a, b], vec![edge])
}

fn set_presentation(
    host: &Entity<Host>,
    cx: &mut VisualTestContext,
    presentation: EdgePresentation,
) {
    host.update(cx, |host, cx| {
        host.edge_presentation = presentation;
        cx.notify();
    });
    cx.run_until_parked();
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

fn last_field<'a>(events: &'a [RecordedEvent], message: &str, name: &str) -> Option<&'a str> {
    events
        .iter()
        .rev()
        .find(|event| event.message == message)
        .and_then(|event| {
            event
                .fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        })
}

fn last_visible_edges(events: &[RecordedEvent]) -> Option<usize> {
    last_field(events, "node graph frame", "visible_edges").and_then(|value| value.parse().ok())
}

#[gpui_kit::test]
fn edge_presentation_controls_visibility_and_keeps_highlighted_edges(cx: &mut TestAppContext) {
    let (nodes, edges) = edge_fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let highlight = Arc::new(HashSet::from([EdgeId::new("e")]));

    let (_, events) = capture(|| {
        set_presentation(&host, cx, EdgePresentation::new());
        frame(cx);
    });
    assert_eq!(last_visible_edges(&events), Some(1));

    let (_, events) = capture(|| {
        set_presentation(&host, cx, EdgePresentation::new().with_visible(false));
        frame(cx);
    });
    assert_eq!(last_visible_edges(&events), Some(0));

    let (_, events) = capture(|| {
        set_presentation(
            &host,
            cx,
            EdgePresentation::new()
                .with_visible(false)
                .with_highlighted_edges(highlight.clone()),
        );
        frame(cx);
    });
    assert_eq!(last_visible_edges(&events), Some(1));
    assert_eq!(count(&events, "edge path skipped"), 0);

    let (_, events) = capture(|| {
        host.update(cx, |host, cx| {
            host.selection = Selection::new(vec![NodeId::new("a")], Vec::new());
            host.edge_presentation = EdgePresentation::new().with_visible(false);
            cx.notify();
        });
        frame(cx);
    });
    assert_eq!(last_visible_edges(&events), Some(1));
    assert_eq!(count(&events, "edge path skipped"), 0);
}

#[gpui_kit::test]
fn hovered_or_focused_card_lights_its_edges_only_while_the_canvas_rests(cx: &mut TestAppContext) {
    let (nodes, edges) = edge_fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let lit = |cx: &mut VisualTestContext| {
        let (_, events) = capture(|| {
            host.update(cx, |_, cx| cx.notify());
            frame(cx);
        });
        last_field(&events, "node graph frame", "lit_card") == Some("true")
    };
    let wait = Duration::from_secs(1);
    frame(cx);

    cx.simulate_mouse_move(host_point(100.0, 90.0), None, Modifiers::default());
    assert!(!lit(cx));
    cx.background_executor.advance_clock(wait);
    assert!(lit(cx));

    cx.simulate_mouse_move(host_point(900.0, 700.0), None, Modifiers::default());
    assert!(lit(cx));
    cx.background_executor.advance_clock(wait);
    assert!(!lit(cx));

    set_presentation(
        &host,
        cx,
        EdgePresentation::new().with_focused_node(Some(NodeId::new("b"))),
    );
    cx.background_executor.advance_clock(wait);
    assert!(lit(cx));

    let (_, events) = capture(|| {
        host.update(cx, |host, cx| {
            host.viewport = make_viewport(Point::new(-20.0, 0.0), 1.0);
            cx.notify();
        });
        cx.run_until_parked();
    });
    assert!(events.iter().any(|event| {
        event.message == "node graph frame"
            && event
                .fields
                .iter()
                .any(|(name, value)| name == "lit_card" && value == "false")
    }));

    let (_, events) = capture(|| {
        cx.background_executor.advance_clock(wait);
        cx.run_until_parked();
    });
    assert_eq!(
        last_field(&events, "node graph frame", "lit_card"),
        Some("true")
    );
}

#[gpui_kit::test]
fn focused_card_wins_over_the_card_under_a_resting_pointer(cx: &mut TestAppContext) {
    let (mut nodes, edges) = edge_fixture();
    nodes.push(node("without-edges", 0.0, 300.0, 200.0, 100.0));
    let (host, cx) = open_host(cx, nodes, edges);
    let lit_after_wait = |cx: &mut VisualTestContext| {
        cx.background_executor.advance_clock(Duration::from_secs(1));
        let (_, events) = capture(|| {
            host.update(cx, |_, cx| cx.notify());
            frame(cx);
        });
        last_field(&events, "node graph frame", "lit_card") == Some("true")
    };
    frame(cx);

    cx.simulate_mouse_move(host_point(100.0, 90.0), None, Modifiers::default());
    frame(cx);
    assert!(lit_after_wait(cx));

    set_presentation(
        &host,
        cx,
        EdgePresentation::new().with_focused_node(Some(NodeId::new("without-edges"))),
    );
    assert!(!lit_after_wait(cx));
}

#[gpui_kit::test]
fn run_dot_requests_frames_only_inside_one_visible_pulse(cx: &mut TestAppContext) {
    let (nodes, edges) = edge_fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let edge = EdgeId::new("e");
    let running = Arc::new(HashSet::from([edge.clone()]));
    let start = cx.background_executor.now();
    set_presentation(
        &host,
        cx,
        EdgePresentation::new()
            .with_animated(true)
            .with_running_edges(running.clone())
            .with_run_starts(Arc::new(HashMap::from([(edge.clone(), start)]))),
    );
    let (_, events) = capture(|| frame(cx));
    assert!(count(&events, "run glow painted") >= 1);
    assert!(count(&events, "run dot frame requested") >= 1);

    let (_, events) = capture(|| frame(cx));
    assert!(count(&events, "run dot frame requested") >= 1);

    cx.background_executor
        .advance_clock(Duration::from_millis(400));
    let (_, events) = capture(|| frame(cx));
    assert_eq!(count(&events, "run dot frame requested"), 0);
    assert!(count(&events, "run glow painted") >= 1);

    let start = cx.background_executor.now();
    set_presentation(
        &host,
        cx,
        EdgePresentation::new()
            .with_animated(true)
            .with_reduced_motion(true)
            .with_running_edges(running.clone())
            .with_run_starts(Arc::new(HashMap::from([(edge.clone(), start)]))),
    );
    let (_, events) = capture(|| frame(cx));
    assert_eq!(count(&events, "run dot frame requested"), 0);
    assert!(count(&events, "run glow painted") >= 1);

    let start = cx.background_executor.now();
    set_presentation(
        &host,
        cx,
        EdgePresentation::new()
            .with_running_edges(running.clone())
            .with_run_starts(Arc::new(HashMap::from([(edge.clone(), start)]))),
    );
    let (_, events) = capture(|| frame(cx));
    assert_eq!(count(&events, "run dot frame requested"), 0);

    host.update(cx, |host, cx| {
        host.viewport = make_viewport(Point::new(-2400.0, -1600.0), 0.2);
        cx.notify();
    });
    cx.run_until_parked();
    let start = cx.background_executor.now();
    set_presentation(
        &host,
        cx,
        EdgePresentation::new()
            .with_animated(true)
            .with_running_edges(running.clone())
            .with_run_starts(Arc::new(HashMap::from([(edge.clone(), start)]))),
    );
    let (_, events) = capture(|| frame(cx));
    assert_eq!(count(&events, "run dot frame requested"), 0);

    let (_, events) = capture(|| {
        set_presentation(
            &host,
            cx,
            EdgePresentation::new()
                .with_animated(true)
                .with_highlighted_edges(Arc::new(HashSet::from([edge]))),
        );
        frame(cx);
    });
    assert_eq!(
        count(&events, "run dot frame requested"),
        0,
        "a highlighted idle edge never animates a dot"
    );
}

#[gpui_kit::test]
fn run_dot_is_consumed_by_pause_and_glow_stays_static(cx: &mut TestAppContext) {
    let (nodes, edges) = edge_fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let edge = EdgeId::new("e");
    let running = Arc::new(HashSet::from([edge.clone()]));
    let start = cx.background_executor.now();
    set_presentation(
        &host,
        cx,
        EdgePresentation::new()
            .with_animated(true)
            .with_reduced_motion(true)
            .with_running_edges(running.clone())
            .with_run_starts(Arc::new(HashMap::from([(edge.clone(), start)]))),
    );
    let (_, events) = capture(|| frame(cx));
    assert_eq!(count(&events, "run dot frame requested"), 0);
    assert!(count(&events, "run glow painted") >= 1);

    set_presentation(
        &host,
        cx,
        EdgePresentation::new()
            .with_animated(true)
            .with_running_edges(running.clone())
            .with_run_starts(Arc::new(HashMap::from([(edge.clone(), start)]))),
    );
    let (_, events) = capture(|| frame(cx));
    assert_eq!(
        count(&events, "run dot frame requested"),
        0,
        "a start suppressed by a pause is consumed"
    );
    assert!(count(&events, "run glow painted") >= 1);

    cx.background_executor
        .advance_clock(Duration::from_millis(400));
    let (_, events) = capture(|| frame(cx));
    assert_eq!(count(&events, "run dot frame requested"), 0);
    assert!(count(&events, "run glow painted") >= 1);
}

#[derive(Default)]
struct SampleSink {
    samples: RefCell<Vec<FrameSample>>,
}

impl GraphPerfSink for SampleSink {
    fn frame(&self, sample: FrameSample) {
        self.samples.borrow_mut().push(sample);
    }
}

#[gpui_kit::test]
fn frame_phases_are_measured_without_detailed_logging(cx: &mut TestAppContext) {
    let (nodes, edges) = edge_fixture();
    let (host, cx) = open_host(cx, nodes, edges);
    let sink = Rc::new(SampleSink::default());
    assert!(!sink.detailed());
    host.update(cx, |host, cx| {
        host.perf_sink = Some(sink.clone());
        host.viewport = make_viewport(Point::new(12.0, 8.0), 1.0);
        cx.notify();
    });
    frame(cx);

    let samples = sink.samples.borrow();
    assert!(samples.iter().any(|sample| sample.offscreen_us() > 0));
    for sample in samples.iter() {
        assert_eq!(
            sample.total_us(),
            sample.prepaint_us() + sample.offscreen_us() + sample.paint_us()
        );
        assert!(sample.offscreen_us() >= sample.render_us());
    }
}
