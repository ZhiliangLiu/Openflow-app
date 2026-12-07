use canvas::{
    CanvasCommand, CanvasDocument, CanvasError, CanvasSession, EdgeId, NodeId, Point, Size,
};
use serde_json::{Value, json};

fn document(nodes: Value, edges: Value) -> CanvasDocument {
    let value = json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": edges,
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn node(id: &str, x: f64, y: f64) -> Value {
    json!({
        "id": id,
        "type": "testNode",
        "position": {"x": x, "y": y},
        "data": {"label": id}
    })
}

fn group(id_text: &str, x: f64, y: f64, width: f64, height: f64) -> Value {
    json!({
        "id": id_text,
        "type": "canvasGroup",
        "position": {"x": x, "y": y},
        "style": {"width": format!("{width}px"), "height": format!("{height}px")},
        "connectable": false,
        "expandParent": false,
        "data": {"label": id_text}
    })
}

fn child(id_text: &str, parent: &str, x: f64, y: f64) -> Value {
    json!({
        "id": id_text,
        "type": "testNode",
        "parentNode": parent,
        "position": {"x": x, "y": y},
        "data": {"label": id_text}
    })
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).unwrap()
}

fn size(width: f64, height: f64) -> Size {
    Size::new(width, height).unwrap()
}

fn world(document: &CanvasDocument, node_id: &NodeId) -> (f64, f64) {
    let mut current = document.node(node_id).unwrap();
    let position = current.position().unwrap();
    let mut x = position.x();
    let mut y = position.y();
    while let Some(parent) = current.parent() {
        let parent_id = NodeId::parse(parent).unwrap();
        let parent_node = document.node(&parent_id).unwrap();
        let parent_position = parent_node.position().unwrap();
        x += parent_position.x();
        y += parent_position.y();
        current = parent_node;
    }
    (x, y)
}

fn style_text(document: &CanvasDocument, node_id: &NodeId, key: &str) -> String {
    document.node(node_id).unwrap().fields()["style"][key]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn ambiguous_edge_edit_is_atomic() {
    let document = document(
        json!([
            node("a", 0.0, 0.0),
            node("b", 100.0, 0.0),
            node("c", 200.0, 0.0)
        ]),
        json!([
            {"id": "dup", "source": "a", "target": "b"},
            {"id": "dup", "source": "b", "target": "c"}
        ]),
    );
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::DeleteEdges {
        ids: vec![EdgeId::parse("dup").unwrap()],
    });
    assert!(matches!(result, Err(CanvasError::AmbiguousEdgeId)));
    assert_eq!(session.document().edges().len(), 2);
    assert!(!session.can_undo());
    assert_eq!(session.edit_revision(), 0);
}

#[test]
fn deleting_node_restores_edges_without_ids() {
    let edges = json!([
        {"source": "a", "target": "b", "sourceHandle": "right", "targetHandle": "left"},
        {"source": "b", "target": "c", "sourceHandle": "right", "targetHandle": "left"}
    ]);
    let document = document(
        json!([
            node("a", 0.0, 0.0),
            node("b", 100.0, 0.0),
            node("c", 200.0, 0.0)
        ]),
        edges.clone(),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DeleteNodes { ids: vec![id("b")] })
        .unwrap();
    assert_eq!(session.document().nodes().len(), 2);
    assert!(session.document().edges().is_empty());
    assert!(session.can_undo());

    session.undo().unwrap().unwrap();
    assert_eq!(session.document().nodes().len(), 3);
    assert_eq!(session.document().edges().len(), 2);
    let restored: Vec<Value> = session
        .document()
        .edges()
        .iter()
        .map(|edge| Value::Object(edge.fields().clone()))
        .collect();
    assert_eq!(restored, edges.as_array().unwrap().clone());
    assert!(
        session
            .document()
            .edges()
            .iter()
            .all(|edge| edge.id().is_none())
    );
}

#[test]
fn group_operations_keep_world_positions() {
    let document = document(
        json!([
            {
                "id": "outer",
                "type": "canvasGroup",
                "position": {"x": 100, "y": 200},
                "style": {"width": "200px", "height": "200px", "--groupColor": "#808080"},
                "connectable": false,
                "expandParent": false,
                "data": {"label": "outer-label"}
            },
            {
                "id": "a",
                "type": "testNode",
                "parentNode": "outer",
                "position": {"x": 10, "y": 20},
                "extent": "parent",
                "data": {"label": "a"}
            },
            {
                "id": "b",
                "type": "testNode",
                "parentNode": "outer",
                "position": {"x": 50, "y": 80},
                "data": {"label": "b"}
            },
            {
                "id": "second",
                "type": "canvasGroup",
                "position": {"x": 400, "y": 500},
                "style": {"width": "100px", "height": "80px"},
                "connectable": false,
                "expandParent": false,
                "data": {"label": "second"}
            },
            {
                "id": "c",
                "type": "testNode",
                "parentNode": "second",
                "position": {"x": 5, "y": 5},
                "data": {"label": "c"}
            }
        ]),
        json!([]),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Group {
            ids: vec![id("a"), id("b")],
            measured: vec![(id("a"), size(40.0, 30.0)), (id("b"), size(60.0, 20.0))],
            label: "inner".to_owned(),
        })
        .unwrap();
    let inner = session
        .document()
        .nodes()
        .iter()
        .find(|node| {
            node.node_type() == Some("canvasGroup")
                && node.id().as_str() != "outer"
                && node.id().as_str() != "second"
        })
        .unwrap()
        .id()
        .clone();
    assert_eq!(
        session.document().node(&inner).unwrap().parent(),
        Some("outer")
    );
    let inner_position = session.document().node(&inner).unwrap().position().unwrap();
    assert_eq!(inner_position.x(), -14.0);
    assert_eq!(inner_position.y(), -20.0);
    assert_eq!(style_text(session.document(), &inner, "width"), "148px");
    assert_eq!(style_text(session.document(), &inner, "height"), "144px");
    assert_eq!(
        session.document().node(&id("a")).unwrap().parent(),
        Some(inner.as_str())
    );
    assert_eq!(world(session.document(), &id("a")), (110.0, 220.0));
    assert_eq!(world(session.document(), &id("b")), (150.0, 280.0));
    assert!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .fields()
            .get("extent")
            .is_none()
    );
    assert_eq!(
        session.document().node(&id("a")).unwrap().fields()["expandParent"],
        json!(false)
    );

    session
        .apply(CanvasCommand::Ungroup {
            ids: vec![inner.clone()],
        })
        .unwrap();
    assert!(session.document().node(&inner).is_none());
    assert_eq!(
        session.document().node(&id("a")).unwrap().parent(),
        Some("outer")
    );
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        10.0
    );
    assert_eq!(world(session.document(), &id("a")), (110.0, 220.0));

    let merged = session
        .apply(CanvasCommand::MergeGroups {
            ids: vec![id("outer"), id("second")],
            measured: vec![
                (id("outer"), size(200.0, 200.0)),
                (id("second"), size(100.0, 80.0)),
            ],
        })
        .unwrap();
    assert!(merged.changed().contains(&id("outer")));
    assert!(session.document().node(&id("second")).is_none());
    let outer = session.document().node(&id("outer")).unwrap();
    assert_eq!(outer.parent(), None);
    assert_eq!(outer.position().unwrap().x(), 100.0);
    assert_eq!(outer.position().unwrap().y(), 200.0);
    assert_eq!(
        style_text(session.document(), &id("outer"), "width"),
        "400px"
    );
    assert_eq!(
        style_text(session.document(), &id("outer"), "height"),
        "380px"
    );
    assert_eq!(outer.fields()["style"]["--groupColor"], json!("#808080"));
    assert_eq!(outer.label(), Some("outer-label"));
    assert_eq!(session.document().nodes()[0].id().as_str(), "outer");
    assert_eq!(
        session.document().node(&id("a")).unwrap().parent(),
        Some("outer")
    );
    assert_eq!(
        session.document().node(&id("c")).unwrap().parent(),
        Some("outer")
    );
    assert_eq!(world(session.document(), &id("a")), (110.0, 220.0));
    assert_eq!(world(session.document(), &id("b")), (150.0, 280.0));
    assert_eq!(world(session.document(), &id("c")), (405.0, 505.0));
}

#[test]
fn group_drop_is_one_edit() {
    let document = document(
        json!([
            {
                "id": "group",
                "type": "canvasGroup",
                "position": {"x": 0, "y": 0},
                "style": {"width": "200px", "height": "200px"},
                "connectable": false,
                "expandParent": false,
                "data": {"label": "group"}
            },
            node("a", 300.0, 300.0)
        ]),
        json!([]),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::FinishGroupDrag {
            moves: vec![(id("a"), point(20.0, 30.0))],
            measured: vec![
                (id("a"), size(50.0, 50.0)),
                (id("group"), size(200.0, 200.0)),
            ],
        })
        .unwrap();
    assert_eq!(session.edit_revision(), 1);
    assert_eq!(
        session.document().node(&id("a")).unwrap().parent(),
        Some("group")
    );
    assert_eq!(world(session.document(), &id("a")), (20.0, 30.0));
    assert_eq!(
        session
            .document()
            .node(&id("group"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        -4.0
    );
    assert_eq!(
        session
            .document()
            .node(&id("group"))
            .unwrap()
            .position()
            .unwrap()
            .y(),
        -10.0
    );
    assert_eq!(
        style_text(session.document(), &id("group"), "width"),
        "98px"
    );
    assert_eq!(
        style_text(session.document(), &id("group"), "height"),
        "114px"
    );

    session.undo().unwrap().unwrap();
    let a = session.document().node(&id("a")).unwrap();
    assert_eq!(a.parent(), None);
    assert_eq!(a.position().unwrap().x(), 300.0);
    assert_eq!(a.position().unwrap().y(), 300.0);
    assert_eq!(
        session
            .document()
            .node(&id("group"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert_eq!(
        style_text(session.document(), &id("group"), "width"),
        "200px"
    );
    assert!(!session.can_undo());

    session.redo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().parent(),
        Some("group")
    );
    assert_eq!(world(session.document(), &id("a")), (20.0, 30.0));
}

#[test]
fn merge_groups_inserts_before_first_child() {
    let document = document(
        json!([
            node("x", 0.0, 0.0),
            group("second", 200.0, 200.0, 100.0, 100.0),
            child("b", "second", 10.0, 10.0),
            group("first", 0.0, 0.0, 100.0, 100.0),
            child("a", "first", 10.0, 10.0)
        ]),
        json!([]),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MergeGroups {
            ids: vec![id("first"), id("second")],
            measured: vec![
                (id("first"), size(100.0, 100.0)),
                (id("second"), size(100.0, 100.0)),
            ],
        })
        .unwrap();
    let order = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(order, vec!["x", "first", "b", "a"]);

    session.undo().unwrap().unwrap();
    let restored = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(restored, vec!["x", "second", "b", "first", "a"]);
}

#[test]
fn merge_groups_without_children_appends() {
    let document = document(
        json!([
            group("first", 100.0, 0.0, 100.0, 100.0),
            node("x", 0.0, 0.0),
            group("second", 300.0, 0.0, 100.0, 100.0),
            node("y", 400.0, 0.0)
        ]),
        json!([]),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MergeGroups {
            ids: vec![id("first"), id("second")],
            measured: vec![
                (id("first"), size(100.0, 100.0)),
                (id("second"), size(100.0, 100.0)),
            ],
        })
        .unwrap();
    let order = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(order, vec!["x", "y", "first"]);

    session.undo().unwrap().unwrap();
    let restored = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(restored, vec!["first", "x", "second", "y"]);
}
