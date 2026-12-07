use canvas::{
    CanvasCommand, CanvasDocument, CanvasError, CanvasSession, NodeId, NodeStyle, Point, Size,
    Viewport,
};
use serde_json::json;

fn document(nodes: serde_json::Value) -> CanvasDocument {
    document_with_edges(nodes, json!([]))
}

fn document_with_edges(nodes: serde_json::Value, edges: serde_json::Value) -> CanvasDocument {
    let value = json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": edges,
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn node(id: &str, x: f64, y: f64) -> serde_json::Value {
    json!({
        "id": id,
        "type": "testNode",
        "position": {"x": x, "y": y},
        "data": {"label": id}
    })
}

fn group(id_text: &str, x: f64, y: f64, width: f64, height: f64) -> serde_json::Value {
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

fn child(id_text: &str, parent: &str, x: f64, y: f64) -> serde_json::Value {
    json!({
        "id": id_text,
        "type": "testNode",
        "parentNode": parent,
        "position": {"x": x, "y": y},
        "data": {"label": id_text}
    })
}

fn size(width: f64, height: f64) -> Size {
    Size::new(width, height).unwrap()
}

fn order(session: &CanvasSession) -> Vec<String> {
    session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().as_str().to_owned())
        .collect()
}

fn parent_of(session: &CanvasSession, node_id: &NodeId) -> Option<String> {
    session
        .document()
        .node(node_id)
        .and_then(|node| node.parent().map(str::to_owned))
}

fn copy_ids(pairs: &[(&str, &str)]) -> std::collections::HashMap<NodeId, NodeId> {
    pairs
        .iter()
        .map(|(source, target)| (id(source), id(target)))
        .collect()
}

fn data(session: &CanvasSession, node_id: &NodeId) -> serde_json::Value {
    session
        .document()
        .node(node_id)
        .and_then(|node| node.data().cloned())
        .expect("data")
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).unwrap()
}

#[test]
fn empty_stacks_return_ok_none() {
    let mut session = CanvasSession::open(CanvasDocument::new());
    assert!(session.undo().unwrap().is_none());
    assert!(session.redo().unwrap().is_none());
}

#[test]
fn content_revision_is_public_and_ignores_viewport() {
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0)])));
    assert_eq!(session.content_revision(), 0);
    session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(1.0, 2.0, 3.0).unwrap(),
        })
        .unwrap();
    assert_eq!(session.content_revision(), 0);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 10.0))],
        })
        .unwrap();
    assert_eq!(session.content_revision(), 1);
}

#[test]
fn drag_undo_and_viewport_are_independent() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 20.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    assert!(!session.is_modified());
    assert_eq!(session.edit_revision(), 0);

    let change = session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(100.0, 50.0))],
        })
        .unwrap();
    assert_eq!(change.changed(), &[id("a")]);
    assert!(!change.viewport_changed());
    let after_move = session.edit_revision();

    let change = session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(5.0, 6.0, 2.0).unwrap(),
        })
        .unwrap();
    assert!(change.viewport_changed());
    assert!(!change.is_empty());
    assert!(change.changed().is_empty());
    assert_eq!(session.document().viewport().x(), 5.0);
    assert!(session.edit_revision() > after_move);
    assert!(session.can_undo());

    let change = session.undo().unwrap().unwrap();
    assert_eq!(change.changed(), &[id("a")]);
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert_eq!(session.document().viewport().x(), 5.0);
    assert!(session.can_redo());

    let change = session.redo().unwrap().unwrap();
    assert_eq!(change.changed(), &[id("a")]);
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        100.0
    );
    assert_eq!(session.document().viewport().zoom(), 2.0);
}

#[test]
fn bulk_move_is_atomic() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 20.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::MoveNodes {
        moves: vec![
            (id("a"), point(10.0, 10.0)),
            (id("missing"), point(30.0, 30.0)),
        ],
    });
    assert!(matches!(result, Err(CanvasError::NodeNotFound)));
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert!(!session.can_undo());
    assert_eq!(session.edit_revision(), 0);

    let result = session.apply(CanvasCommand::MoveNodes {
        moves: vec![(id("a"), point(10.0, 10.0)), (id("a"), point(20.0, 20.0))],
    });
    assert!(matches!(result, Err(CanvasError::InvalidCommand)));
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
}

#[test]
fn immovable_node_rejects_bulk_move() {
    let document = document(json!([
        node("a", 0.0, 0.0),
        {
            "id": "locked",
            "type": "testNode",
            "draggable": false,
            "position": {"x": 1, "y": 2},
            "data": {"label": "locked"}
        }
    ]));
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::MoveNodes {
        moves: vec![
            (id("a"), point(10.0, 10.0)),
            (id("locked"), point(30.0, 30.0)),
        ],
    });
    assert!(matches!(result, Err(CanvasError::NotMovable)));
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert!(!session.can_undo());
}

#[test]
fn undo_history_keeps_one_hundred_edits() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    for step in 1..=101 {
        session
            .apply(CanvasCommand::MoveNodes {
                moves: vec![(id("a"), point(step as f64, 0.0))],
            })
            .unwrap();
    }
    for _ in 0..100 {
        assert!(session.undo().unwrap().is_some());
    }
    assert!(session.undo().unwrap().is_none());
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        1.0
    );
}

#[test]
fn saved_snapshot_does_not_clear_newer_edits() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 0.0))],
        })
        .unwrap();
    let saved = session.edit_revision();
    session.mark_saved(saved);
    assert!(!session.is_modified());

    session
        .apply(CanvasCommand::RenameNodes {
            renames: vec![(id("a"), "renamed".to_owned())],
        })
        .unwrap();
    assert!(session.is_modified());
    session.mark_saved(saved);
    assert!(session.is_modified());
    session.mark_saved(session.edit_revision() + 1);
    assert!(session.is_modified());
    session.mark_saved(session.edit_revision());
    assert!(!session.is_modified());
}

#[test]
fn rename_writes_only_data_label() {
    let document = document(json!([
        {
            "id": "a",
            "type": "testNode",
            "position": {"x": 0, "y": 0},
            "data": {"label": "old", "keep": 1, "nested": {"value": true}}
        },
        {
            "id": "empty",
            "type": "testNode",
            "position": {"x": 1, "y": 2}
        },
        {
            "id": "broken",
            "type": "testNode",
            "position": {"x": 2, "y": 3},
            "data": ["not", "an", "object"]
        }
    ]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::RenameNodes {
            renames: vec![(id("a"), "new".to_owned())],
        })
        .unwrap();
    let data = session
        .document()
        .node(&id("a"))
        .unwrap()
        .data()
        .unwrap()
        .as_object()
        .unwrap();
    assert_eq!(data["label"], json!("new"));
    assert_eq!(data["keep"], json!(1));
    assert_eq!(data["nested"], json!({"value": true}));

    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "new", "keep": 2}),
        })
        .unwrap();
    session.undo().unwrap().unwrap();
    let data = session
        .document()
        .node(&id("a"))
        .unwrap()
        .data()
        .unwrap()
        .as_object()
        .unwrap();
    assert_eq!(data["label"], json!("old"));
    assert_eq!(data["keep"], json!(2));

    session
        .apply(CanvasCommand::RenameNodes {
            renames: vec![(id("empty"), "filled".to_owned())],
        })
        .unwrap();
    assert_eq!(
        session.document().node(&id("empty")).unwrap().label(),
        Some("filled")
    );
    session.undo().unwrap().unwrap();
    assert!(
        session
            .document()
            .node(&id("empty"))
            .unwrap()
            .data()
            .is_none()
    );

    let result = session.apply(CanvasCommand::RenameNodes {
        renames: vec![(id("broken"), "no".to_owned())],
    });
    assert!(matches!(result, Err(CanvasError::InvalidCommand)));
    assert_eq!(
        session.document().node(&id("broken")).unwrap().data(),
        Some(&json!(["not", "an", "object"]))
    );
}

#[test]
fn edits_replace_only_known_coordinates() {
    let value = json!({
        "openflowCanvas": true,
        "nodes": [{
            "id": "a",
            "type": "testNode",
            "position": {"x": 1, "y": 2, "legacyZ": 9},
            "data": {"label": "a"}
        }],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1, "legacyViewport": true},
        "customRoot": {"unknown": [1, 2]}
    });
    let document = CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(30.0, 40.0))],
        })
        .unwrap();
    session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(5.0, 6.0, 2.0).unwrap(),
        })
        .unwrap();
    let stored =
        serde_json::from_slice::<serde_json::Value>(&session.document().to_bytes().unwrap())
            .unwrap();
    assert_eq!(stored["nodes"][0]["position"]["x"], json!(30.0));
    assert_eq!(stored["nodes"][0]["position"]["legacyZ"], json!(9));
    assert_eq!(stored["viewport"]["x"], json!(5.0));
    assert_eq!(stored["viewport"]["legacyViewport"], json!(true));
    assert_eq!(stored["customRoot"]["unknown"], json!([1, 2]));
}

#[test]
fn data_update_keeps_redo_available() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 0.0))],
        })
        .unwrap();
    session.undo().unwrap().unwrap();
    assert!(session.can_redo());
    let change = session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "a", "keep": 1}),
        })
        .unwrap();
    assert_eq!(change.changed(), &[id("a")]);
    assert!(session.can_redo());
    session.redo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 1}))
    );
}

#[test]
fn failed_batch_keeps_document_and_history() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::Batch {
        commands: vec![
            CanvasCommand::MoveNodes {
                moves: vec![(id("a"), point(10.0, 10.0))],
            },
            CanvasCommand::RenameNodes {
                renames: vec![(id("missing"), "missing".to_owned())],
            },
        ],
    });
    assert!(matches!(result, Err(CanvasError::NodeNotFound)));
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert!(!session.can_undo());
    assert_eq!(session.edit_revision(), 0);

    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 10.0))],
        })
        .unwrap();
    assert!(session.can_undo());
    session.undo().unwrap().unwrap();
    assert!(!session.can_undo());
}

#[test]
fn batch_viewport_is_not_undone() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::MoveNodes {
                    moves: vec![(id("a"), point(30.0, 40.0))],
                },
                CanvasCommand::SetViewport {
                    viewport: Viewport::new(7.0, 8.0, 2.0).unwrap(),
                },
            ],
        })
        .unwrap();
    assert_eq!(session.document().viewport().x(), 7.0);
    session.undo().unwrap().unwrap();
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert_eq!(session.document().viewport().x(), 7.0);
    assert_eq!(session.document().viewport().zoom(), 2.0);
    assert!(session.can_redo());
}

#[test]
fn content_and_viewport_keep_redo_available() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 0.0))],
        })
        .unwrap();
    session.undo().unwrap().unwrap();
    assert!(session.can_redo());
    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "a", "keep": 1}),
        })
        .unwrap();
    assert!(session.can_redo());
    session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(1.0, 2.0, 3.0).unwrap(),
        })
        .unwrap();
    assert!(session.can_redo());
    session.redo().unwrap().unwrap();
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
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 1}))
    );
    assert_eq!(session.document().viewport().x(), 1.0);
}

#[test]
fn net_zero_batch_is_ignored() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let change = session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::MoveNodes {
                    moves: vec![(id("a"), point(10.0, 10.0))],
                },
                CanvasCommand::MoveNodes {
                    moves: vec![(id("a"), point(0.0, 0.0))],
                },
            ],
        })
        .unwrap();
    assert!(change.is_empty());
    assert_eq!(session.edit_revision(), 0);
    assert!(!session.is_modified());
    assert!(!session.can_undo());
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
}

#[test]
fn net_zero_data_batch_is_ignored() {
    let document = document(json!([
        {
            "id": "a",
            "type": "testNode",
            "position": {"x": 0, "y": 0},
            "data": {"label": "a", "keep": 1}
        }
    ]));
    let mut session = CanvasSession::open(document);
    let change = session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": "a", "keep": 2}),
                },
                CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": "a", "keep": 1}),
                },
            ],
        })
        .unwrap();
    assert!(change.is_empty());
    assert_eq!(session.edit_revision(), 0);
    assert!(!session.can_undo());
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 1}))
    );
}

#[test]
fn net_zero_field_is_not_reported_as_changed() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let change = session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::MoveNodes {
                    moves: vec![(id("a"), point(10.0, 10.0))],
                },
                CanvasCommand::MoveNodes {
                    moves: vec![(id("a"), point(0.0, 0.0))],
                },
                CanvasCommand::MoveNodes {
                    moves: vec![(id("b"), point(20.0, 20.0))],
                },
            ],
        })
        .unwrap();
    assert_eq!(change.changed(), &[id("b")]);
    assert_eq!(session.edit_revision(), 1);
}

#[test]
fn batch_rejects_arrange_after_content_change() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 200.0, 0.0)]));
    let measured = vec![
        (id("a"), canvas::Size::new(100.0, 50.0).unwrap()),
        (id("b"), canvas::Size::new(100.0, 50.0).unwrap()),
    ];
    let arrangement = document
        .arrangement_input(canvas::ArrangeScope::All, &measured, None)
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::Batch {
        commands: vec![
            CanvasCommand::MoveNodes {
                moves: vec![(id("a"), point(10.0, 0.0))],
            },
            CanvasCommand::Arrange {
                arrangement,
                expected_revision: 0,
            },
        ],
    });
    assert!(matches!(result, Err(CanvasError::StaleArrangement)));
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert!(!session.can_undo());
}

#[test]
fn nested_batch_is_one_edit() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::Batch {
                    commands: vec![CanvasCommand::MoveNodes {
                        moves: vec![(id("a"), point(10.0, 0.0))],
                    }],
                },
                CanvasCommand::RenameNodes {
                    renames: vec![(id("a"), "renamed".to_owned())],
                },
            ],
        })
        .unwrap();
    assert_eq!(session.edit_revision(), 1);
    session.undo().unwrap().unwrap();
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert_eq!(
        session.document().node(&id("a")).unwrap().label(),
        Some("a")
    );
}

#[test]
fn undo_preserves_later_node_data() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 0.0))],
        })
        .unwrap();
    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "a", "later": true}),
        })
        .unwrap();
    session.undo().unwrap().unwrap();
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "later": true}))
    );
}

#[test]
fn redo_reuses_current_node_data() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 10.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DeleteNodes { ids: vec![id("a")] })
        .unwrap();
    session.undo().unwrap().unwrap();
    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "a", "keep": 7}),
        })
        .unwrap();
    session.redo().unwrap().unwrap();
    assert!(session.document().node(&id("a")).is_none());
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 7}))
    );
}

#[test]
fn batch_data_before_delete_is_restored() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 10.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": "a", "keep": 7}),
                },
                CanvasCommand::DeleteNodes { ids: vec![id("a")] },
            ],
        })
        .unwrap();
    assert!(session.document().node(&id("a")).is_none());
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 7}))
    );
    session.redo().unwrap().unwrap();
    assert!(session.document().node(&id("a")).is_none());
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 7}))
    );
}

#[test]
fn retained_nodes_include_removed_history() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 10.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DeleteNodes { ids: vec![id("a")] })
        .unwrap();
    assert!(session.retained_nodes().any(|node| node.id() == &id("a")));
    session.undo().unwrap().unwrap();
    assert!(session.retained_nodes().any(|node| node.id() == &id("a")));
}

#[test]
fn update_data_keeps_non_string_label_value() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": 7, "keep": 1}),
        })
        .unwrap();
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().label(),
        Some("a")
    );
    session.redo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": 7, "keep": 1}))
    );
}

#[test]
fn redo_keeps_the_latest_non_string_label() {
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0)])));
    session
        .apply(CanvasCommand::Batch {
            commands: [7, 8]
                .map(|label| CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": label}),
                })
                .into(),
        })
        .unwrap();
    for label in [8, 9] {
        session.undo().unwrap().unwrap();
        assert_eq!(
            session.document().node(&id("a")).unwrap().label(),
            Some("a")
        );
        session.redo().unwrap().unwrap();
        assert_eq!(
            session.document().node(&id("a")).unwrap().data(),
            Some(&json!({"label": label}))
        );
        if label == 8 {
            session
                .apply(CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": 9}),
                })
                .unwrap();
        }
    }
}

#[test]
fn undo_skips_canceled_renames_in_a_structural_batch() {
    let mut original = node("a", 0.0, 0.0);
    original["data"]["label"] = json!(7);
    let mut session = CanvasSession::open(document(json!([original])));
    session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::RenameNodes {
                    renames: vec![(id("a"), "draft".to_owned())],
                },
                CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": 8}),
                },
                CanvasCommand::MoveNodes {
                    moves: vec![(id("a"), point(10.0, 0.0))],
                },
            ],
        })
        .unwrap();

    session.undo().unwrap().unwrap();
    let restored = session.document().node(&id("a")).unwrap();
    assert_eq!(restored.position(), Some(point(0.0, 0.0)));
    assert_eq!(restored.data(), Some(&json!({"label": 8})));
}

#[test]
fn update_data_label_change_enters_history() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "new", "keep": 1}),
        })
        .unwrap();
    assert!(session.can_undo());
    session.undo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().label(),
        Some("a")
    );
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "keep": 1}))
    );
}

#[test]
fn canceled_membership_changes_keep_redo_available() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 0.0))],
        })
        .unwrap();
    session.undo().unwrap().unwrap();

    let change = session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::AddNode {
                    id: Some(id("temporary")),
                    node_type: "testNode".to_owned(),
                    position: point(0.0, 0.0),
                    data: json!({}),
                    parent: None,
                },
                CanvasCommand::DeleteNodes {
                    ids: vec![id("temporary")],
                },
                CanvasCommand::SetViewport {
                    viewport: Viewport::new(1.0, 2.0, 3.0).unwrap(),
                },
            ],
        })
        .unwrap();

    assert!(change.viewport_changed());
    assert!(change.added().is_empty());
    assert!(change.removed().is_empty());
    assert!(!session.can_undo());
    assert!(session.can_redo());
}

#[test]
fn batch_update_before_replacing_node_keeps_both_versions() {
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0)])));
    let change = session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::UpdateNodeData {
                    id: id("a"),
                    data: json!({"label": "a", "body": "old"}),
                },
                CanvasCommand::DeleteNodes { ids: vec![id("a")] },
                CanvasCommand::AddNode {
                    id: Some(id("a")),
                    node_type: "testNode".to_owned(),
                    position: point(0.0, 0.0),
                    data: json!({"label": "a", "body": "new"}),
                    parent: None,
                },
            ],
        })
        .unwrap();

    assert_eq!(change.changed(), &[id("a")]);
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "body": "new"}))
    );
    assert_eq!(session.undo().unwrap().unwrap().changed(), &[id("a")]);
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "body": "old"}))
    );
    assert_eq!(session.redo().unwrap().unwrap().changed(), &[id("a")]);
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "body": "new"}))
    );
}

#[test]
fn batch_update_after_replacing_node_keeps_original_snapshot() {
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0)])));
    session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::DeleteNodes { ids: vec![id("a")] },
                CanvasCommand::Batch {
                    commands: vec![
                        CanvasCommand::AddNode {
                            id: Some(id("a")),
                            node_type: "testNode".to_owned(),
                            position: point(0.0, 0.0),
                            data: json!({"label": "draft"}),
                            parent: None,
                        },
                        CanvasCommand::UpdateNodeData {
                            id: id("a"),
                            data: json!({"label": "edited", "body": "new"}),
                        },
                    ],
                },
            ],
        })
        .unwrap();

    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "edited", "body": "new"}))
    );
    assert_eq!(session.undo().unwrap().unwrap().changed(), &[id("a")]);
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a"}))
    );
    assert_eq!(session.redo().unwrap().unwrap().changed(), &[id("a")]);
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "edited", "body": "new"}))
    );
}

#[test]
fn replacing_a_node_with_equal_fields_keeps_a_separate_history_entry() {
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0)])));
    let change = session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::DeleteNodes { ids: vec![id("a")] },
                CanvasCommand::AddNode {
                    id: Some(id("a")),
                    node_type: "testNode".to_owned(),
                    position: point(0.0, 0.0),
                    data: json!({"label": "a"}),
                    parent: None,
                },
            ],
        })
        .unwrap();
    assert_eq!(change.changed(), &[id("a")]);
    session
        .apply(CanvasCommand::UpdateNodeData {
            id: id("a"),
            data: json!({"label": "a", "body": "new"}),
        })
        .unwrap();

    session.undo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a"}))
    );
    session.redo().unwrap().unwrap();
    assert_eq!(
        session.document().node(&id("a")).unwrap().data(),
        Some(&json!({"label": "a", "body": "new"}))
    );
}

#[test]
fn retained_nodes_protect_references_in_replaced_node_history() {
    let mut original = node("a", 0.0, 0.0);
    original["data"]["textPath"] = json!("assets/b/source.md");
    let mut session = CanvasSession::open(document(json!([original])));
    session
        .apply(CanvasCommand::DeleteNodes { ids: vec![id("a")] })
        .unwrap();
    session
        .apply(CanvasCommand::AddNode {
            id: Some(id("a")),
            node_type: "testNode".to_owned(),
            position: point(0.0, 0.0),
            data: json!({"label": "a"}),
            parent: None,
        })
        .unwrap();

    let retained = session.retained_nodes().collect::<Vec<_>>();
    assert!(canvas::removable_asset_directories(&[id("b")], &retained).is_empty());
}

#[test]
fn undo_resize_restores_missing_and_empty_style() {
    let mut empty_style = node("b", 0.0, 0.0);
    empty_style["style"] = json!({});
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0), empty_style])));
    let size = canvas::Size::new(100.0, 100.0).unwrap();
    session
        .apply(CanvasCommand::ResizeNodes {
            sizes: vec![(id("a"), size), (id("b"), size)],
        })
        .unwrap();
    session.undo().unwrap().unwrap();

    assert!(
        !session
            .document()
            .node(&id("a"))
            .unwrap()
            .fields()
            .contains_key("style")
    );
    assert_eq!(
        session
            .document()
            .node(&id("b"))
            .unwrap()
            .fields()
            .get("style"),
        Some(&json!({}))
    );
}

#[test]
fn finish_group_drag_reorders_parent_before_children() {
    let document = document(json!([
        node("a", 300.0, 300.0),
        group("group", 0.0, 0.0, 200.0, 200.0),
        child("child", "group", 10.0, 10.0)
    ]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::FinishGroupDrag {
            moves: vec![(id("a"), point(20.0, 30.0))],
            measured: vec![
                (id("a"), size(50.0, 50.0)),
                (id("group"), size(200.0, 200.0)),
                (id("child"), size(20.0, 20.0)),
            ],
        })
        .unwrap();
    assert_eq!(parent_of(&session, &id("a")), Some("group".to_owned()));
    assert_eq!(order(&session), vec!["group", "a", "child"]);

    session.undo().unwrap().unwrap();
    assert_eq!(order(&session), vec!["a", "group", "child"]);
}

#[test]
fn finish_group_drag_without_reparent_keeps_order() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 100.0, 100.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::FinishGroupDrag {
            moves: vec![(id("b"), point(300.0, 300.0))],
            measured: vec![(id("b"), size(40.0, 40.0))],
        })
        .unwrap();
    assert_eq!(order(&session), vec!["a", "b"]);
    assert_eq!(parent_of(&session, &id("b")), None);
}

#[test]
fn finish_group_drag_reorder_is_one_undo_step() {
    let document = document(json!([
        node("a", 300.0, 300.0),
        group("group", 0.0, 0.0, 200.0, 200.0)
    ]));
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
    assert_eq!(order(&session), vec!["group", "a"]);
    assert!(session.can_undo());
    session.undo().unwrap().unwrap();
    assert_eq!(session.edit_revision(), 2);
    assert_eq!(order(&session), vec!["a", "group"]);
    assert!(!session.can_undo());
}

#[test]
fn finish_group_drag_cross_group_reorders() {
    let document = document(json!([
        group("first", 0.0, 0.0, 100.0, 100.0),
        child("a", "first", 10.0, 10.0),
        group("second", 400.0, 400.0, 100.0, 100.0),
        child("b", "second", 10.0, 10.0)
    ]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::FinishGroupDrag {
            moves: vec![(id("a"), point(420.0, 420.0))],
            measured: vec![
                (id("first"), size(100.0, 100.0)),
                (id("a"), size(20.0, 20.0)),
                (id("second"), size(100.0, 100.0)),
                (id("b"), size(20.0, 20.0)),
            ],
        })
        .unwrap();
    assert_eq!(parent_of(&session, &id("a")), Some("second".to_owned()));
    assert_eq!(order(&session), vec!["first", "second", "a", "b"]);
    session.undo().unwrap().unwrap();
    assert_eq!(order(&session), vec!["first", "a", "second", "b"]);
}

#[test]
fn finish_group_drag_leave_group_reorders() {
    let document = document(json!([
        group("group", 0.0, 0.0, 100.0, 100.0),
        child("a", "group", 10.0, 10.0),
        child("b", "group", 20.0, 20.0)
    ]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::FinishGroupDrag {
            moves: vec![(id("a"), point(500.0, 500.0))],
            measured: vec![
                (id("group"), size(100.0, 100.0)),
                (id("a"), size(20.0, 20.0)),
                (id("b"), size(20.0, 20.0)),
            ],
        })
        .unwrap();
    assert_eq!(parent_of(&session, &id("a")), None);
    assert_eq!(order(&session), vec!["group", "b", "a"]);
    session.undo().unwrap().unwrap();
    assert_eq!(order(&session), vec!["group", "a", "b"]);
}

#[test]
fn duplicate_offsets_roots_by_bounds_plus_sixty_four() {
    let document = document(json!([node("a", 0.0, 0.0), child("b", "a", 10.0, 10.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DuplicateNodes {
            ids: vec![id("a")],
            copy_ids: copy_ids(&[("a", "x"), ("b", "y")]),
            data_patches: std::collections::HashMap::new(),
            measured: vec![(id("a"), size(100.0, 50.0)), (id("b"), size(20.0, 20.0))],
            copy_incoming_edges: false,
            label_suffix: " - copy".to_owned(),
            fallback_label: "Node".to_owned(),
            expected_content_revision: 0,
        })
        .unwrap();
    assert_eq!(order(&session), vec!["a", "b", "x", "y"]);
    let copied_root = session.document().node(&id("x")).unwrap();
    assert_eq!(copied_root.position().unwrap().x(), 164.0);
    assert_eq!(copied_root.position().unwrap().y(), 0.0);
    assert_eq!(parent_of(&session, &id("y")), Some("x".to_owned()));
    let copied_child = session.document().node(&id("y")).unwrap();
    assert_eq!(copied_child.position().unwrap().x(), 10.0);
    assert_eq!(copied_child.position().unwrap().y(), 10.0);
}

#[test]
fn duplicate_uses_caller_supplied_ids() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DuplicateNodes {
            ids: vec![id("a")],
            copy_ids: copy_ids(&[("a", "copy-a")]),
            data_patches: std::collections::HashMap::new(),
            measured: vec![(id("a"), size(10.0, 10.0))],
            copy_incoming_edges: false,
            label_suffix: " - copy".to_owned(),
            fallback_label: "Node".to_owned(),
            expected_content_revision: 0,
        })
        .unwrap();
    assert!(session.document().node(&id("copy-a")).is_some());
    assert_eq!(session.document().nodes().len(), 2);
}

#[test]
fn duplicate_appends_label_suffix_with_fallback() {
    let labelled = node("a", 0.0, 0.0);
    let unlabelled = json!({
        "id": "b",
        "type": "testNode",
        "position": {"x": 100, "y": 0},
        "data": {"keep": 1}
    });
    let document = document(json!([labelled, unlabelled]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DuplicateNodes {
            ids: vec![id("a"), id("b")],
            copy_ids: copy_ids(&[("a", "x"), ("b", "y")]),
            data_patches: std::collections::HashMap::new(),
            measured: vec![(id("a"), size(10.0, 10.0)), (id("b"), size(10.0, 10.0))],
            copy_incoming_edges: false,
            label_suffix: " - copy".to_owned(),
            fallback_label: "Node".to_owned(),
            expected_content_revision: 0,
        })
        .unwrap();
    assert_eq!(data(&session, &id("x"))["label"], json!("a - copy"));
    assert_eq!(data(&session, &id("y"))["label"], json!("Node - copy"));
}

#[test]
fn duplicate_copies_internal_and_external_incoming_edges_when_requested() {
    let document = document_with_edges(
        json!([
            node("a", 0.0, 0.0),
            child("b", "a", 10.0, 10.0),
            node("c", 100.0, 100.0)
        ]),
        json!([
            {"id": "e1", "source": "c", "target": "a"},
            {"id": "e2", "source": "a", "target": "b"}
        ]),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DuplicateNodes {
            ids: vec![id("a")],
            copy_ids: copy_ids(&[("a", "x"), ("b", "y")]),
            data_patches: std::collections::HashMap::new(),
            measured: vec![(id("a"), size(50.0, 50.0)), (id("b"), size(10.0, 10.0))],
            copy_incoming_edges: true,
            label_suffix: " - copy".to_owned(),
            fallback_label: "Node".to_owned(),
            expected_content_revision: 0,
        })
        .unwrap();
    assert_eq!(session.document().edges().len(), 4);
    let copied = session
        .document()
        .edges()
        .iter()
        .filter(|edge| edge.target() == &id("x") || edge.target() == &id("y"))
        .collect::<Vec<_>>();
    assert_eq!(copied.len(), 2);
    let external = copied
        .iter()
        .find(|edge| edge.target() == &id("x"))
        .expect("external edge");
    assert_eq!(external.source().as_str(), "c");
    let internal = copied
        .iter()
        .find(|edge| edge.target() == &id("y"))
        .expect("internal edge");
    assert_eq!(internal.source().as_str(), "x");
    assert!(copied.iter().all(|edge| edge.id().is_some()));
    assert!(
        copied
            .iter()
            .all(|edge| edge.id().map(|id| id.as_str()) != Some("e1")
                && edge.id().map(|id| id.as_str()) != Some("e2"))
    );
}

#[test]
fn duplicate_copies_no_edges_when_not_requested() {
    let document = document_with_edges(
        json!([node("a", 0.0, 0.0), child("b", "a", 10.0, 10.0)]),
        json!([{"id": "e1", "source": "a", "target": "b"}]),
    );
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::DuplicateNodes {
            ids: vec![id("a")],
            copy_ids: copy_ids(&[("a", "x"), ("b", "y")]),
            data_patches: std::collections::HashMap::new(),
            measured: vec![(id("a"), size(50.0, 50.0)), (id("b"), size(10.0, 10.0))],
            copy_incoming_edges: false,
            label_suffix: " - copy".to_owned(),
            fallback_label: "Node".to_owned(),
            expected_content_revision: 0,
        })
        .unwrap();
    assert_eq!(session.document().edges().len(), 1);
    assert!(
        !session
            .document()
            .edges()
            .iter()
            .any(|edge| edge.target() == &id("x") || edge.target() == &id("y"))
    );
}

#[test]
fn duplicate_merges_patches_and_removes_null_keys() {
    let mut source = node("a", 0.0, 0.0);
    source["data"] = json!({"label": "a", "textPath": "old", "keep": 1});
    let document = document(json!([source]));
    let mut session = CanvasSession::open(document);
    let patch = json!({"textSnapshot": "snap", "textPath": null});
    let patches =
        std::collections::HashMap::from([(id("a"), patch.as_object().expect("patch").clone())]);
    session
        .apply(CanvasCommand::DuplicateNodes {
            ids: vec![id("a")],
            copy_ids: copy_ids(&[("a", "x")]),
            data_patches: patches,
            measured: vec![(id("a"), size(10.0, 10.0))],
            copy_incoming_edges: false,
            label_suffix: " - copy".to_owned(),
            fallback_label: "Node".to_owned(),
            expected_content_revision: 0,
        })
        .unwrap();
    let copy = data(&session, &id("x"));
    assert_eq!(copy["textSnapshot"], json!("snap"));
    assert_eq!(copy["keep"], json!(1));
    assert!(copy.get("textPath").is_none());
    assert_eq!(data(&session, &id("a"))["textPath"], json!("old"));
}

#[test]
fn duplicate_with_stale_content_revision_returns_source_changed() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(10.0, 10.0))],
        })
        .unwrap();
    let result = session.apply(CanvasCommand::DuplicateNodes {
        ids: vec![id("a")],
        copy_ids: copy_ids(&[("a", "x")]),
        data_patches: std::collections::HashMap::new(),
        measured: vec![(id("a"), size(10.0, 10.0))],
        copy_incoming_edges: false,
        label_suffix: " - copy".to_owned(),
        fallback_label: "Node".to_owned(),
        expected_content_revision: 0,
    });
    assert!(matches!(result, Err(CanvasError::SourceChanged)));
    assert!(session.document().node(&id("x")).is_none());
    assert_eq!(session.document().nodes().len(), 1);
}

#[test]
fn duplicate_rejects_duplicate_ids() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 10.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::DuplicateNodes {
        ids: vec![id("a"), id("b")],
        copy_ids: copy_ids(&[("a", "x"), ("b", "x")]),
        data_patches: std::collections::HashMap::new(),
        measured: vec![(id("a"), size(10.0, 10.0)), (id("b"), size(10.0, 10.0))],
        copy_incoming_edges: false,
        label_suffix: " - copy".to_owned(),
        fallback_label: "Node".to_owned(),
        expected_content_revision: 0,
    });
    assert!(matches!(result, Err(CanvasError::InvalidCommand)));
    assert_eq!(session.document().nodes().len(), 2);
}

#[test]
fn duplicate_then_finish_group_drag_is_one_undo_step() {
    let document = document(json!([
        group("g", 0.0, 0.0, 100.0, 100.0),
        node("a", 300.0, 300.0)
    ]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::Batch {
            commands: vec![
                CanvasCommand::DuplicateNodes {
                    ids: vec![id("a")],
                    copy_ids: copy_ids(&[("a", "x")]),
                    data_patches: std::collections::HashMap::new(),
                    measured: vec![(id("a"), size(20.0, 20.0))],
                    copy_incoming_edges: false,
                    label_suffix: " - copy".to_owned(),
                    fallback_label: "Node".to_owned(),
                    expected_content_revision: 0,
                },
                CanvasCommand::FinishGroupDrag {
                    moves: vec![(id("x"), point(20.0, 20.0))],
                    measured: vec![(id("x"), size(20.0, 20.0)), (id("g"), size(100.0, 100.0))],
                },
            ],
        })
        .unwrap();
    assert_eq!(session.edit_revision(), 1);
    assert_eq!(parent_of(&session, &id("x")), Some("g".to_owned()));
    assert_eq!(order(&session), vec!["g", "x", "a"]);
    session.undo().unwrap().unwrap();
    assert_eq!(session.edit_revision(), 2);
    assert!(session.document().node(&id("x")).is_none());
    assert_eq!(order(&session), vec!["g", "a"]);
}

#[test]
fn patch_node_data_changes_only_listed_keys() {
    let mut source = node("a", 0.0, 0.0);
    source["data"] = json!({"label": "a", "keep": 1, "old": true});
    let mut session = CanvasSession::open(document(json!([source])));
    session
        .apply(CanvasCommand::PatchNodeData {
            id: id("a"),
            set: json!({"label": "New", "extra": 2})
                .as_object()
                .expect("set")
                .clone(),
            remove: vec!["old".to_owned()],
        })
        .unwrap();
    assert_eq!(
        data(&session, &id("a")),
        json!({"label": "New", "keep": 1, "extra": 2})
    );
}

#[test]
fn patch_node_data_rejects_overlapping_keys() {
    let mut source = node("a", 0.0, 0.0);
    source["data"] = json!({"label": "a", "x": 1});
    let mut session = CanvasSession::open(document(json!([source])));
    let result = session.apply(CanvasCommand::PatchNodeData {
        id: id("a"),
        set: json!({"x": 2}).as_object().expect("set").clone(),
        remove: vec!["x".to_owned()],
    });
    assert!(matches!(result, Err(CanvasError::InvalidCommand)));
    assert_eq!(data(&session, &id("a")), json!({"label": "a", "x": 1}));
}

#[test]
fn set_node_style_changes_only_group_style_keys() {
    let mut group = group("g", 0.0, 0.0, 100.0, 100.0);
    group["style"]["--groupColor"] = json!("#000000");
    group["style"]["--groupOpacity"] = json!("25%");
    let mut session = CanvasSession::open(document(json!([group])));
    let style = NodeStyle::new()
        .with_group_color("#ff0000")
        .expect("color")
        .with_group_opacity(40)
        .expect("opacity");
    session
        .apply(CanvasCommand::SetNodeStyle {
            styles: vec![(id("g"), style)],
        })
        .unwrap();
    let node = session.document().node(&id("g")).unwrap();
    assert_eq!(node.fields()["style"]["--groupColor"], json!("#ff0000"));
    assert_eq!(node.fields()["style"]["--groupOpacity"], json!("40%"));
    assert_eq!(node.fields()["style"]["width"], json!("100px"));
    assert_eq!(node.fields()["style"]["height"], json!("100px"));
}

#[test]
fn set_node_style_rejects_non_group() {
    let mut session = CanvasSession::open(document(json!([node("a", 0.0, 0.0)])));
    let style = NodeStyle::new().with_group_color("#ffffff").expect("color");
    let result = session.apply(CanvasCommand::SetNodeStyle {
        styles: vec![(id("a"), style)],
    });
    assert!(matches!(result, Err(CanvasError::InvalidCommand)));
}

#[test]
fn set_node_style_is_undoable() {
    let mut group = group("g", 0.0, 0.0, 100.0, 100.0);
    group["style"]["--groupColor"] = json!("#000000");
    group["style"]["--groupOpacity"] = json!("25%");
    let mut session = CanvasSession::open(document(json!([group])));
    let style = NodeStyle::new()
        .with_group_color("#ff0000")
        .expect("color")
        .with_group_opacity(40)
        .expect("opacity");
    session
        .apply(CanvasCommand::SetNodeStyle {
            styles: vec![(id("g"), style)],
        })
        .unwrap();
    session.undo().unwrap().unwrap();
    let node = session.document().node(&id("g")).unwrap();
    assert_eq!(node.fields()["style"]["--groupColor"], json!("#000000"));
    assert_eq!(node.fields()["style"]["--groupOpacity"], json!("25%"));
}

#[test]
fn snapshot_is_unchanged_by_later_edits() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let snapshot = session.shared_document();
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(50.0, 60.0))],
        })
        .unwrap();
    assert_eq!(
        snapshot.node(&id("a")).unwrap().position().unwrap().x(),
        0.0
    );
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        50.0
    );
}

#[test]
fn snapshot_is_unchanged_by_undo() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(50.0, 60.0))],
        })
        .unwrap();
    let snapshot = session.shared_document();
    session.undo().unwrap().unwrap();
    assert_eq!(
        snapshot.node(&id("a")).unwrap().position().unwrap().x(),
        50.0
    );
    assert_eq!(
        session
            .document()
            .node(&id("a"))
            .unwrap()
            .position()
            .unwrap()
            .x(),
        0.0
    );
}

#[test]
fn edit_with_live_snapshot_copies_only_touched_node() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 10.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let snapshot = session.shared_document();
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(id("a"), point(50.0, 60.0))],
        })
        .unwrap();
    let current = session.shared_document();
    assert!(!std::sync::Arc::ptr_eq(
        &snapshot.nodes()[0],
        &current.nodes()[0]
    ));
    assert!(std::sync::Arc::ptr_eq(
        &snapshot.nodes()[1],
        &current.nodes()[1]
    ));
}

#[test]
fn shared_document_is_constant_time_shape() {
    let nodes = (0..5000)
        .map(|index| node(&format!("n{index}"), index as f64, 0.0))
        .collect::<Vec<_>>();
    let document = document(json!(nodes));
    let session = CanvasSession::open(document);
    let before = std::sync::Arc::strong_count(&session.document().nodes()[0]);
    let snapshot = session.shared_document();
    assert_eq!(
        std::sync::Arc::strong_count(&session.document().nodes()[0]),
        before
    );
    assert_eq!(snapshot.nodes().len(), 5000);
    assert!(std::sync::Arc::ptr_eq(
        &snapshot.nodes()[0],
        &session.document().nodes()[0]
    ));
}

#[test]
fn duplicate_with_missing_node_returns_node_not_found() {
    let document = document(json!([node("a", 0.0, 0.0)]));
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::DuplicateNodes {
        ids: vec![id("a"), id("missing")],
        copy_ids: copy_ids(&[("a", "x")]),
        data_patches: std::collections::HashMap::new(),
        measured: vec![(id("a"), size(10.0, 10.0))],
        copy_incoming_edges: false,
        label_suffix: " - copy".to_owned(),
        fallback_label: "Node".to_owned(),
        expected_content_revision: 0,
    });
    assert!(matches!(result, Err(CanvasError::NodeNotFound)));
    assert_eq!(session.document().nodes().len(), 1);
}

#[test]
fn duplicate_with_position_overflow_returns_invalid_command() {
    let document = document(json!([node("a", 0.0, 0.0), node("b", 1.0e308, 0.0)]));
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::DuplicateNodes {
        ids: vec![id("a"), id("b")],
        copy_ids: copy_ids(&[("a", "x"), ("b", "y")]),
        data_patches: std::collections::HashMap::new(),
        measured: vec![(id("a"), size(10.0, 10.0)), (id("b"), size(10.0, 10.0))],
        copy_incoming_edges: false,
        label_suffix: " - copy".to_owned(),
        fallback_label: "Node".to_owned(),
        expected_content_revision: 0,
    });
    assert!(matches!(result, Err(CanvasError::InvalidCommand)));
    assert_eq!(session.document().nodes().len(), 2);
}

#[test]
fn patch_node_data_without_data_and_empty_set_is_noop() {
    let document = document(json!([{
        "id": "a",
        "type": "testNode",
        "position": {"x": 0, "y": 0}
    }]));
    let mut session = CanvasSession::open(document);
    let snapshot = session.shared_document();
    let change = session
        .apply(CanvasCommand::PatchNodeData {
            id: id("a"),
            set: serde_json::Map::new(),
            remove: vec!["missing".to_owned()],
        })
        .unwrap();
    assert!(change.is_empty());
    assert_eq!(session.edit_revision(), 0);
    assert!(session.document().node(&id("a")).unwrap().data().is_none());
    assert!(std::sync::Arc::ptr_eq(
        &snapshot,
        &session.shared_document()
    ));
}
