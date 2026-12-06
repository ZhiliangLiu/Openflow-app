use canvas::{
    ArrangeScope, CanvasCommand, CanvasDocument, CanvasError, CanvasSession, NodeId, Point, Size,
};
use serde_json::{Value, json};

fn parse_document(value: Value) -> CanvasDocument {
    CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn size(width: f64, height: f64) -> Size {
    Size::new(width, height).unwrap()
}

fn measured(items: &[(&str, f64, f64)]) -> Vec<(NodeId, Size)> {
    items
        .iter()
        .map(|(name, width, height)| (id(name), size(*width, *height)))
        .collect()
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).unwrap()
}

fn node(id: &str, x: f64, y: f64) -> Value {
    json!({
        "id": id,
        "type": "testNode",
        "position": {"x": x, "y": y},
        "data": {"label": id}
    })
}

#[test]
fn layout_preserves_rank_and_component_rules() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [
            node("a", 0.0, 0.0),
            node("b", 200.0, 30.0),
            node("c", 0.0, 300.0),
            {
                "id": "group",
                "type": "canvasGroup",
                "position": {"x": 400, "y": 0},
                "style": {"width": "220px", "height": "160px"},
                "data": {"label": "group"}
            },
            {
                "id": "child",
                "type": "testNode",
                "parentNode": "group",
                "position": {"x": 20, "y": 30},
                "data": {"label": "child"}
            }
        ],
        "edges": [
            {"id": "ab", "source": "a", "target": "b", "sourceHandle": "out", "targetHandle": "in"}
        ],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[
        ("a", 100.0, 50.0),
        ("b", 120.0, 60.0),
        ("c", 80.0, 40.0),
        ("group", 220.0, 160.0),
        ("child", 50.0, 50.0),
    ]);
    let input = document
        .arrangement_input(ArrangeScope::All, &measured, Some(size(1400.0, 900.0)))
        .unwrap();
    let arrangement = input.compute().unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let source = session
        .document()
        .node(&id("a"))
        .unwrap()
        .position()
        .unwrap();
    let target = session
        .document()
        .node(&id("b"))
        .unwrap()
        .position()
        .unwrap();
    assert!(source.x() < target.x());
    let child = session.document().node(&id("child")).unwrap();
    assert_eq!(child.position().unwrap().x(), 20.0);
    assert_eq!(child.position().unwrap().y(), 30.0);
    for name in ["a", "b", "c", "group"] {
        let position = session
            .document()
            .node(&id(name))
            .unwrap()
            .position()
            .unwrap();
        assert!(position.x().is_finite());
        assert!(position.y().is_finite());
    }
    let boxes = [
        ("a", (100.0, 50.0)),
        ("b", (120.0, 60.0)),
        ("c", (80.0, 40.0)),
        ("group", (220.0, 160.0)),
    ]
    .map(|(name, size)| {
        let position = session
            .document()
            .node(&id(name))
            .unwrap()
            .position()
            .unwrap();
        (position.x(), position.y(), size.0, size.1)
    });
    for left in 0..boxes.len() {
        for right in left + 1..boxes.len() {
            let first = boxes[left];
            let second = boxes[right];
            assert!(
                first.0 + first.2 <= second.0
                    || second.0 + second.2 <= first.0
                    || first.1 + first.3 <= second.1
                    || second.1 + second.3 <= first.1
            );
        }
    }
}

#[test]
fn full_layout_separates_nodes_in_the_same_rank() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [node("a", 0.0, 0.0), node("b", 0.0, 10.0), node("c", 0.0, 20.0)],
        "edges": [{"source": "a", "target": "b"}, {"source": "a", "target": "c"}],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[("a", 240.0, 50.0), ("b", 40.0, 400.0), ("c", 80.0, 400.0)]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let [source, first, second] = ["a", "b", "c"].map(|id_text| {
        session
            .document()
            .node(&id(id_text))
            .unwrap()
            .position()
            .unwrap()
    });
    assert_eq!(first.x(), second.x());
    assert!(first.x() >= source.x() + 240.0 + 160.0);
    assert!((first.y() - second.y()).abs() >= 400.0 + 100.0);
}

#[test]
fn selection_layout_validates_only_participating_parents() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [
            node("a", 0.0, 0.0),
            node("b", 0.0, 100.0),
            {
                "id": "orphan",
                "type": "testNode",
                "parentNode": "bad/parent",
                "position": {"x": 0, "y": 400}
            }
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[("a", 50.0, 50.0), ("b", 50.0, 50.0), ("orphan", 50.0, 50.0)]);
    assert!(matches!(
        document.arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("orphan")]),
            &measured,
            None,
        ),
        Err(CanvasError::InvalidCommand)
    ));
    let arrangement = document
        .arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("b")]),
            &measured,
            None,
        )
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let document = session.document();
    assert_eq!(
        document.node(&id("b")).unwrap().position(),
        Some(point(130.0, 0.0))
    );
    assert_eq!(
        document.node(&id("orphan")).unwrap().parent(),
        Some("bad/parent")
    );
}

#[test]
fn selection_layout_preserves_parent_links_and_group_bounds() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [
            {
                "id": "group",
                "type": "canvasGroup",
                "position": {"x": 100, "y": 50},
                "style": {"width": "300px", "height": "220px"},
                "data": {"label": "group"}
            },
            {
                "id": "a",
                "type": "testNode",
                "parentNode": "group",
                "position": {"x": 40, "y": 50},
                "data": {"label": "a"}
            },
            {
                "id": "b",
                "type": "testNode",
                "parentNode": "group",
                "position": {"x": 120, "y": 140},
                "data": {"label": "b"}
            }
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[
        ("a", 50.0, 50.0),
        ("b", 70.0, 60.0),
        ("group", 300.0, 220.0),
    ]);
    let input = document
        .arrangement_input(
            ArrangeScope::Horizontal(vec![id("a"), id("b")]),
            &measured,
            None,
        )
        .unwrap();
    let arrangement = input.compute().unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    let group = session.document().node(&id("group")).unwrap();
    let a = session.document().node(&id("a")).unwrap();
    let b = session.document().node(&id("b")).unwrap();
    assert_eq!(a.parent(), Some("group"));
    assert_eq!(b.parent(), Some("group"));
    let world_a = group.position().unwrap().x() + a.position().unwrap().x();
    let world_b = group.position().unwrap().x() + b.position().unwrap().x();
    assert!(world_a < world_b);
    assert!(
        group.fields()["style"]["width"]
            .as_str()
            .unwrap()
            .ends_with("px")
    );
    assert!(
        group.fields()["style"]["height"]
            .as_str()
            .unwrap()
            .ends_with("px")
    );
    session.undo().unwrap().unwrap();
    let restored_a = session
        .document()
        .node(&id("a"))
        .unwrap()
        .position()
        .unwrap();
    assert_eq!(restored_a.x(), 40.0);
    assert_eq!(restored_a.y(), 50.0);
}

#[test]
fn layout_fixture_is_usable() {
    let fixture: Value =
        serde_json::from_slice(include_bytes!("fixtures/legacy-layout.json")).unwrap();
    let document =
        CanvasDocument::parse(&serde_json::to_vec(&fixture["document"]).unwrap()).unwrap();
    let measured = fixture["measured"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                id(item["id"].as_str().unwrap()),
                size(
                    item["width"].as_f64().unwrap(),
                    item["height"].as_f64().unwrap(),
                ),
            )
        })
        .collect::<Vec<_>>();
    let available = size(
        fixture["available"]["width"].as_f64().unwrap(),
        fixture["available"]["height"].as_f64().unwrap(),
    );
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, Some(available))
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Arrange {
            arrangement,
            expected_revision: 0,
        })
        .unwrap();
    assert!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .is_some()
    );
}

#[test]
fn layout_refuses_missing_dimensions_or_immovable_nodes() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [node("a", 0.0, 0.0)],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    assert!(matches!(
        document.arrangement_input(ArrangeScope::All, &[], None),
        Err(CanvasError::MissingDimensions)
    ));
    let measured = measured(&[("a", 100.0, 50.0)]);
    assert!(
        document
            .arrangement_input(ArrangeScope::All, &measured, None)
            .is_ok()
    );

    let locked = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [{
            "id": "a",
            "type": "testNode",
            "draggable": false,
            "position": {"x": 0, "y": 0},
            "data": {"label": "a"}
        }],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    assert!(matches!(
        locked.arrangement_input(ArrangeScope::All, &measured, None),
        Err(CanvasError::NotMovable)
    ));

    let broken_parent = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [{
            "id": "a",
            "type": "testNode",
            "parentNode": "a/b",
            "position": {"x": 0, "y": 0},
            "data": {"label": "a"}
        }],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    assert!(matches!(
        broken_parent.arrangement_input(ArrangeScope::All, &measured, None),
        Err(CanvasError::InvalidCommand)
    ));
}

#[test]
fn stale_layout_cannot_be_applied() {
    let document = parse_document(json!({
        "openflowCanvas": true,
        "nodes": [node("a", 0.0, 0.0), node("b", 200.0, 0.0)],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }));
    let measured = measured(&[("a", 100.0, 50.0), ("b", 100.0, 50.0)]);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 10.0))],
        })
        .unwrap();
    let before = session
        .document()
        .node(&id("b"))
        .unwrap()
        .position()
        .unwrap();
    let result = session.apply(CanvasCommand::Arrange {
        arrangement,
        expected_revision: 0,
    });
    assert!(matches!(result, Err(CanvasError::StaleArrangement)));
    let after = session
        .document()
        .node(&id("b"))
        .unwrap()
        .position()
        .unwrap();
    assert_eq!(before, after);
}
