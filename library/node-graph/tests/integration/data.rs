use node_graph::EdgeId;
use node_graph::GraphData;
use node_graph::GraphEdge;
use node_graph::NodeId;
use node_graph::Point;
use node_graph::PortId;
use node_graph::PortRef;
use node_graph::Size;

use crate::support::RecordedEvent;
use crate::support::capture;
use crate::support::count;
use crate::support::grid_graph;

fn field<'a>(events: &'a [RecordedEvent], message: &str, name: &str) -> Option<&'a str> {
    events
        .iter()
        .find(|event| event.message == message)
        .and_then(|event| {
            event
                .fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        })
}

#[test]
fn new_builds_projection_once() {
    let (nodes, edges) = grid_graph(100, 1, 200.0, Some(Size::new(160.0, 80.0)));
    let (_, events) = capture(|| GraphData::new(nodes, edges));
    assert_eq!(
        field(&events, "graph projection built", "nodes"),
        Some("100")
    );
    assert_eq!(
        field(&events, "graph projection built", "edges"),
        Some("99")
    );
    assert_eq!(count(&events, "graph projection built"), 1);
    assert_eq!(count(&events, "spatial index rebuilt"), 1);
    assert_eq!(count(&events, "edge geometry computed"), 99);
    assert_eq!(count(&events, "graph projection updated"), 0);
}

#[test]
fn identical_replace_does_no_work() {
    let (nodes, edges) = grid_graph(100, 1, 200.0, Some(Size::new(160.0, 80.0)));
    let mut data = GraphData::new(nodes.clone(), edges.clone());
    let (_, events) = capture(|| data.replace(nodes, edges));
    assert_eq!(count(&events, "edge geometry computed"), 0);
    assert_eq!(count(&events, "spatial index rebuilt"), 0);
    assert_eq!(count(&events, "graph projection updated"), 1);
    assert_eq!(
        field(&events, "graph projection updated", "changed_nodes"),
        Some("0")
    );
    assert_eq!(
        field(&events, "graph projection updated", "removed_nodes"),
        Some("0")
    );
    assert_eq!(
        field(&events, "graph projection updated", "changed_edges"),
        Some("0")
    );
    assert_eq!(
        field(&events, "graph projection updated", "removed_edges"),
        Some("0")
    );
}

#[test]
fn moving_one_node_recomputes_only_its_edges() {
    let (nodes, edges) = grid_graph(100, 1, 200.0, Some(Size::new(160.0, 80.0)));
    let mut data = GraphData::new(nodes.clone(), edges.clone());
    let mut moved = nodes;
    moved[1].position = Point::new(moved[1].position.x, moved[1].position.y + 40.0);
    let (_, events) = capture(|| data.replace(moved, edges));
    assert_eq!(count(&events, "edge geometry computed"), 2);
}

#[test]
fn invalid_input_warns_once_per_reason() {
    let (nodes, edges) = grid_graph(2, 1, 200.0, Some(Size::new(160.0, 80.0)));
    let mut data = GraphData::new(Vec::new(), Vec::new());
    let mut invalid_nodes = nodes.clone();
    invalid_nodes.push(nodes[0].clone());
    let mut dangling = GraphEdge::default();
    dangling.id = EdgeId::new("dangling");
    let mut from = PortRef::default();
    from.node = NodeId::new("missing");
    from.port = PortId::new("in");
    let mut to = PortRef::default();
    to.node = nodes[0].id.clone();
    to.port = PortId::new("in");
    dangling.from = from;
    dangling.to = to;
    let mut invalid_edges = edges;
    invalid_edges.push(dangling);
    let (_, events) = capture(|| {
        data.replace(invalid_nodes.clone(), invalid_edges.clone());
        data.replace(invalid_nodes, invalid_edges);
    });
    assert_eq!(count(&events, "ignored invalid graph input"), 2);
    let reasons: Vec<&str> = events
        .iter()
        .filter(|event| event.message == "ignored invalid graph input")
        .filter_map(|event| {
            event
                .fields
                .iter()
                .find(|(key, _)| key == "reason")
                .map(|(_, value)| value.as_str())
        })
        .collect();
    assert_eq!(reasons, vec!["duplicate_node", "missing_node"]);
}
