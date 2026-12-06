use canvas::{CanvasCommand, CanvasDocument, CanvasError, CanvasSession, NodeId, Point, Viewport};
use serde_json::json;

fn document(nodes: serde_json::Value) -> CanvasDocument {
    let value = json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": [],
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
