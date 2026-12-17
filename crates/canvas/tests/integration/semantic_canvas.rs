use canvas::{
    ArrangeScope, CanvasClipboard, CanvasDocument, CanvasError, CanvasNode, CanvasNodeData,
    CanvasNodeType, CanvasPatch, CanvasSessionV2, MediaContent, NodeId, NodeLayout, NoteContent,
    Point, PrevizContent, ProjectionLine, ProjectionPurpose, Size, ViewPatch, Viewport,
};
use serde_json::{Value, json};
use std::collections::HashMap;

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn point(x: f64, y: f64) -> Point {
    Point::new(x, y).unwrap()
}

fn size(width: f64, height: f64) -> Size {
    Size::new(width, height).unwrap()
}

fn full_document() -> CanvasDocument {
    let media = CanvasNode::new(
        id("m1"),
        CanvasNodeData::Media(
            MediaContent::new("media/imports/young.png".to_owned())
                .unwrap()
                .with_label("front".to_owned())
                .unwrap(),
        ),
        point(500.0, 10.0),
    );
    let note = CanvasNode::new(
        id("n1"),
        CanvasNodeData::Note(NoteContent::new("remember the rain".to_owned())),
        point(500.0, 120.0),
    );
    let scene = CanvasNode::new(
        id("t1"),
        CanvasNodeData::Previz(
            PrevizContent::new("scenes/street/scene.json".to_owned())
                .unwrap()
                .with_name("Street".to_owned())
                .unwrap(),
        ),
        point(500.0, 240.0),
    );
    let shot_layout = NodeLayout::new(id("shot"), point(10.0, 20.0))
        .with_size(size(320.0, 180.0))
        .with_collapsed(true);
    CanvasDocument::new("main".to_owned(), "主画布".to_owned())
        .unwrap()
        .with_aliases(vec!["Main".to_owned()])
        .unwrap()
        .with_layout(vec![shot_layout])
        .unwrap()
        .with_nodes(vec![media, note, scene])
        .unwrap()
}

fn parse_value(value: Value) -> Result<CanvasDocument, CanvasError> {
    CanvasDocument::parse(&serde_json::to_vec(&value).unwrap())
}

fn minimal_value() -> Value {
    json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": []
    })
}

#[test]
fn version_three_round_trips_with_layout_and_freeform_nodes() {
    let document = full_document();
    let bytes = document.to_bytes().unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.starts_with("{\n  \"openflowCanvas\": true,\n  \"version\": 3,"));
    assert!(text.contains("\n  \"id\": \"main\","));
    assert!(text.contains("\"layout\""));
    assert!(text.contains("\"shot\""));
    assert!(text.contains("\"collapsed\": true"));
    assert!(text.contains("\"type\": \"media\""));
    assert!(text.contains("\"type\": \"note\""));
    assert!(text.contains("\"type\": \"previz\""));
    assert!(!text.contains("\"type\": \"ref\""));
    assert!(!text.contains("\"type\": \"group\""));
    assert!(!text.contains("\"viewport\""));
    assert!(!text.contains("\"edges\""));
    assert!(!text.contains("\"parentNode\""));

    let reparsed = CanvasDocument::parse(&bytes).unwrap();
    assert_eq!(reparsed.id(), "main");
    assert_eq!(reparsed.name(), "主画布");
    assert_eq!(reparsed.aliases(), ["Main".to_owned()]);
    let ids: Vec<&str> = reparsed
        .nodes()
        .iter()
        .map(|node| node.id().as_str())
        .collect();
    assert_eq!(ids, ["m1", "n1", "t1"]);
    let layout = reparsed.layout(&id("shot")).unwrap();
    assert_eq!(layout.position(), point(10.0, 20.0));
    assert_eq!(layout.size(), Some(size(320.0, 180.0)));
    assert!(layout.collapsed());
    assert_eq!(reparsed.layouts().len(), 1);
    assert!(reparsed.to_bytes().unwrap() == bytes);
}

#[test]
fn parsed_bytes_survive_until_the_first_edit() {
    let bytes: &[u8] =
        br#"{"openflowCanvas":true,  "version":3,"id":"main","name":"Main","layout":{},"nodes":[]}"#;
    let mut session = CanvasSessionV2::open(CanvasDocument::parse(bytes).unwrap());
    assert_eq!(session.document().to_bytes().unwrap(), bytes.to_vec());

    let note = CanvasNode::new(
        id("n1"),
        CanvasNodeData::Note(NoteContent::new("hello".to_owned())),
        point(1.0, 2.0),
    );
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::AddNode {
                index: 0,
                node: note,
            }),
        )
        .unwrap();
    let written = session.document().to_bytes().unwrap();
    assert_ne!(written, bytes.to_vec());
    assert!(
        String::from_utf8(written)
            .unwrap()
            .starts_with("{\n  \"openflowCanvas\": true")
    );
}

#[test]
fn node_kinds_expose_their_data() {
    let document = full_document();
    let layout = document.layout(&id("shot")).unwrap();
    assert_eq!(layout.position(), point(10.0, 20.0));
    assert_eq!(layout.size(), Some(size(320.0, 180.0)));
    assert!(layout.collapsed());

    let media = document.node(&id("m1")).unwrap();
    let CanvasNodeData::Media(content) = media.data() else {
        panic!("media node");
    };
    assert_eq!(content.src(), "media/imports/young.png");
    assert_eq!(content.label(), Some("front"));

    let note = document.node(&id("n1")).unwrap();
    let CanvasNodeData::Note(content) = note.data() else {
        panic!("note node");
    };
    assert_eq!(content.text(), "remember the rain");

    let scene = document.node(&id("t1")).unwrap();
    let CanvasNodeData::Previz(content) = scene.data() else {
        panic!("previz node");
    };
    assert_eq!(content.src(), "scenes/street/scene.json");
    assert_eq!(content.name(), Some("Street"));
}

#[test]
fn edited_document_serializes_in_fixed_key_order() {
    let mut session = CanvasSessionV2::open(full_document());
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::MoveNode {
                node: id("shot"),
                position: point(30.0, 40.0),
            }),
        )
        .unwrap();
    let text = String::from_utf8(session.document().to_bytes().unwrap()).unwrap();
    let marker = text.find("\"openflowCanvas\"").unwrap();
    let version = text.find("\"version\"").unwrap();
    let canvas_id = text.find("\"id\": \"main\"").unwrap();
    let name = text.find("\"name\": \"主画布\"").unwrap();
    let aliases = text.find("\"aliases\"").unwrap();
    let layout = text.find("\"layout\"").unwrap();
    let nodes = text.find("\"nodes\"").unwrap();
    assert!(marker < version && version < canvas_id && canvas_id < name);
    assert!(name < aliases && aliases < layout && layout < nodes);
    assert!(text.contains("\"x\": 30.0"));
    let reparsed = CanvasDocument::parse(text.as_bytes()).unwrap();
    assert_eq!(
        reparsed.layout(&id("shot")).unwrap().position(),
        point(30.0, 40.0)
    );
}

#[test]
fn version_and_root_validation_reject_bad_documents() {
    assert!(parse_value(minimal_value()).is_ok());

    let mut missing_marker = minimal_value();
    missing_marker
        .as_object_mut()
        .unwrap()
        .remove("openflowCanvas");
    assert!(matches!(
        parse_value(missing_marker),
        Err(CanvasError::NotCanvas)
    ));

    let mut version_two = minimal_value();
    version_two["version"] = json!(2);
    assert!(matches!(
        parse_value(version_two),
        Err(CanvasError::InvalidDocument("version"))
    ));

    let mut wrong_version = minimal_value();
    wrong_version["version"] = json!(4);
    assert!(matches!(
        parse_value(wrong_version),
        Err(CanvasError::InvalidDocument("version"))
    ));

    let missing_version =
        json!({"openflowCanvas": true, "id": "main", "name": "Main", "layout": {}, "nodes": []});
    assert!(matches!(
        parse_value(missing_version),
        Err(CanvasError::InvalidDocument("version"))
    ));

    let mut missing_layout = minimal_value();
    missing_layout.as_object_mut().unwrap().remove("layout");
    assert!(matches!(
        parse_value(missing_layout),
        Err(CanvasError::InvalidDocument("layout"))
    ));

    let mut bad_layout = minimal_value();
    bad_layout["layout"] = json!({"a": {"position": {"x": 0, "y": 0}, "unknown": true}});
    assert!(matches!(
        parse_value(bad_layout),
        Err(CanvasError::InvalidDocument("layout"))
    ));

    let mut bad_id = minimal_value();
    bad_id["id"] = json!("Main");
    assert!(matches!(
        parse_value(bad_id),
        Err(CanvasError::InvalidDocument("id"))
    ));

    let mut bad_name = minimal_value();
    bad_name["name"] = json!("");
    assert!(matches!(
        parse_value(bad_name),
        Err(CanvasError::InvalidDocument("name"))
    ));

    let mut viewport = minimal_value();
    viewport["viewport"] = json!({"x": 0, "y": 0, "zoom": 1});
    assert!(matches!(
        parse_value(viewport),
        Err(CanvasError::InvalidDocument("root"))
    ));

    let extra_node = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{"id": "a", "type": "note", "position": {"x": 0, "y": 0}, "data": {"text": ""}, "unknown": 1}]
    });
    assert!(matches!(
        parse_value(extra_node),
        Err(CanvasError::InvalidDocument("node"))
    ));

    let unknown_data = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{"id": "a", "type": "note", "position": {"x": 0, "y": 0}, "data": {"text": "", "extra": 1}}]
    });
    assert!(matches!(
        parse_value(unknown_data),
        Err(CanvasError::InvalidDocument("data"))
    ));

    let unknown_type = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{"id": "a", "type": "remote-textNode", "position": {"x": 0, "y": 0}, "data": {}}]
    });
    assert!(matches!(
        parse_value(unknown_type),
        Err(CanvasError::InvalidDocument("node"))
    ));

    let ref_node = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{"id": "a", "type": "ref", "position": {"x": 0, "y": 0}, "data": {"target": "linxiao"}}]
    });
    assert!(matches!(
        parse_value(ref_node),
        Err(CanvasError::InvalidDocument("node"))
    ));
}

#[test]
fn byte_order_mark_survives_round_trip() {
    let bytes: &[u8] =
        b"\xef\xbb\xbf{\"openflowCanvas\":true,\"version\":3,\"id\":\"main\",\"name\":\"Main\",\"layout\":{},\"nodes\":[]}";
    let document = CanvasDocument::parse(bytes).unwrap();
    assert_eq!(document.to_bytes().unwrap(), bytes);
    assert_eq!(document.id(), "main");
}

#[test]
fn legacy_roots_nodes_and_versions_are_rejected() {
    let mut edges = minimal_value();
    edges["edges"] = json!([]);
    assert!(matches!(
        parse_value(edges),
        Err(CanvasError::InvalidDocument("root"))
    ));

    let mut legacy_version = minimal_value();
    legacy_version["version"] = json!(1);
    assert!(matches!(
        parse_value(legacy_version),
        Err(CanvasError::InvalidDocument("version"))
    ));

    let cached_path = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{
            "id": "a",
            "type": "media",
            "cachedPath": "media/imports/a.png",
            "position": {"x": 0, "y": 0},
            "data": {"src": "media/imports/a.png"}
        }]
    });
    assert!(matches!(
        parse_value(cached_path),
        Err(CanvasError::InvalidDocument("node"))
    ));

    let root_kind = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{
            "id": "a",
            "type": "note",
            "rootKind": "text",
            "position": {"x": 0, "y": 0},
            "data": {"text": ""}
        }]
    });
    assert!(matches!(
        parse_value(root_kind),
        Err(CanvasError::InvalidDocument("node"))
    ));

    let legacy_data = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{
            "id": "a",
            "type": "note",
            "position": {"x": 0, "y": 0},
            "data": {"text": "", "promptModel": []}
        }]
    });
    assert!(matches!(
        parse_value(legacy_data),
        Err(CanvasError::InvalidDocument("data"))
    ));
}

#[test]
fn node_validation_rejects_duplicates_and_bad_structure() {
    let duplicate = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [
            {"id": "a", "type": "note", "position": {"x": 0, "y": 0}, "data": {"text": ""}},
            {"id": "a", "type": "note", "position": {"x": 1, "y": 1}, "data": {"text": ""}}
        ]
    });
    assert!(matches!(
        parse_value(duplicate),
        Err(CanvasError::InvalidNodeId)
    ));

    let cross_duplicate = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {"a": {"position": {"x": 0, "y": 0}}},
        "nodes": [
            {"id": "a", "type": "note", "position": {"x": 0, "y": 0}, "data": {"text": ""}}
        ]
    });
    assert!(matches!(
        parse_value(cross_duplicate),
        Err(CanvasError::InvalidNodeId)
    ));

    let negative_size = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{"id": "a", "type": "note", "position": {"x": 0, "y": 0}, "size": {"width": -1, "height": 10}, "data": {"text": ""}}]
    });
    assert!(matches!(
        parse_value(negative_size),
        Err(CanvasError::InvalidDocument("size"))
    ));

    let missing_position = json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {},
        "nodes": [{"id": "a", "type": "note", "data": {"text": ""}}]
    });
    assert!(matches!(
        parse_value(missing_position),
        Err(CanvasError::InvalidDocument("position"))
    ));

    let huge_coordinate = br#"{"openflowCanvas":true,"version":3,"id":"main","name":"Main","layout":{},"nodes":[{"id":"a","type":"note","position":{"x":1e400,"y":0},"data":{"text":""}}]}"#;
    assert!(matches!(
        CanvasDocument::parse(huge_coordinate),
        Err(CanvasError::Json(_))
    ));
}

#[test]
fn identity_validation_rejects_invalid_aliases_and_names() {
    let mut aliases = minimal_value();
    aliases["aliases"] = json!(["Same", "same"]);
    assert!(matches!(
        parse_value(aliases),
        Err(CanvasError::InvalidDocument("aliases"))
    ));

    let mut too_many = minimal_value();
    too_many["aliases"] = json!(["a", "b", "c", "d", "e", "f", "g", "h", "i"]);
    assert!(matches!(
        parse_value(too_many),
        Err(CanvasError::InvalidDocument("aliases"))
    ));

    let mut empty_alias = minimal_value();
    empty_alias["aliases"] = json!(["  "]);
    assert!(matches!(
        parse_value(empty_alias),
        Err(CanvasError::InvalidDocument("aliases"))
    ));

    let mut control_alias = minimal_value();
    control_alias["aliases"] = json!(["\tSame"]);
    assert!(matches!(
        parse_value(control_alias),
        Err(CanvasError::InvalidDocument("aliases"))
    ));

    assert!(matches!(
        MediaContent::new("/absolute.png".to_owned()),
        Err(CanvasError::InvalidDocument("data"))
    ));
    assert!(matches!(
        MediaContent::new("media/../secret.png".to_owned()),
        Err(CanvasError::InvalidDocument("data"))
    ));
    assert!(matches!(
        MediaContent::new("media/imports/a\nb.png".to_owned()),
        Err(CanvasError::InvalidDocument("data"))
    ));
    assert!(matches!(
        PrevizContent::new("scenes/street/other.json".to_owned()),
        Err(CanvasError::InvalidDocument("data"))
    ));
}

#[test]
fn view_patches_update_nodes_and_layout_entries_atomically() {
    let mut session = CanvasSessionV2::open(full_document());
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision())
                .with(ViewPatch::MoveNode {
                    node: id("shot"),
                    position: point(30.0, 40.0),
                })
                .with(ViewPatch::ResizeNode {
                    node: id("m1"),
                    size: size(410.0, 310.0),
                }),
        )
        .unwrap();
    assert_eq!(change.changed(), [id("m1"), id("shot")]);
    assert!(change.added().is_empty() && change.removed().is_empty());
    assert!(!change.edges_changed() && !change.viewport_changed());
    assert_eq!(session.content_revision(), 1);
    assert_eq!(
        session.document().layout(&id("shot")).unwrap().position(),
        point(30.0, 40.0)
    );
    assert_eq!(
        session.document().node(&id("m1")).unwrap().size(),
        Some(size(410.0, 310.0))
    );

    let added = CanvasNode::new(
        id("n2"),
        CanvasNodeData::Note(NoteContent::new("second".to_owned())),
        point(0.0, 200.0),
    );
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::AddNode {
                index: 0,
                node: added,
            }),
        )
        .unwrap();
    assert_eq!(change.added(), [id("n2")]);
    assert_eq!(session.document().nodes().first().unwrap().id(), &id("n2"));
    assert!(session.document().node(&id("n2")).is_some());

    let change = session
        .apply(
            CanvasPatch::new(session.content_revision())
                .with(ViewPatch::RemoveNode { node: id("n2") }),
        )
        .unwrap();
    assert_eq!(change.removed(), [id("n2")]);
    assert!(session.document().node(&id("n2")).is_none());
    assert_eq!(session.content_revision(), 3);

    let change = session
        .apply(
            CanvasPatch::new(session.content_revision())
                .with(ViewPatch::ClearSize { node: id("m1") }),
        )
        .unwrap();
    assert_eq!(change.changed(), [id("m1")]);
    assert_eq!(session.document().node(&id("m1")).unwrap().size(), None);
}

#[test]
fn move_node_creates_a_layout_entry_and_layout_patches_update_it() {
    let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .unwrap()
        .with_nodes(vec![CanvasNode::new(
            id("note"),
            CanvasNodeData::Note(NoteContent::new("note".to_owned())),
            point(0.0, 0.0),
        )])
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::MoveNode {
                node: id("shot"),
                position: point(120.0, 80.0),
            }),
        )
        .unwrap();
    assert_eq!(change.added(), [id("shot")]);
    assert_eq!(
        session.document().layout(&id("shot")).unwrap().position(),
        point(120.0, 80.0)
    );
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::ResizeNode {
                node: id("shot"),
                size: size(300.0, 200.0),
            }),
        )
        .unwrap();
    assert_eq!(
        session.document().layout(&id("shot")).unwrap().size(),
        Some(size(300.0, 200.0))
    );
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::SetLayout {
                layout: NodeLayout::new(id("shot"), point(10.0, 20.0))
                    .with_size(size(260.0, 140.0))
                    .with_collapsed(true),
            }),
        )
        .unwrap();
    let layout = session.document().layout(&id("shot")).unwrap();
    assert_eq!(layout.position(), point(10.0, 20.0));
    assert_eq!(layout.size(), Some(size(260.0, 140.0)));
    assert!(layout.collapsed());
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::ClearSize {
                node: id("shot"),
            }),
        )
        .unwrap();
    assert_eq!(session.document().layout(&id("shot")).unwrap().size(), None);
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::RemoveNode {
                node: id("shot"),
            }),
        )
        .unwrap();
    assert_eq!(change.removed(), [id("shot")]);
    assert!(session.document().layout(&id("shot")).is_none());
}

#[test]
fn bringing_nodes_to_front_reorders_nodes_and_layout_entries() {
    let mut session = CanvasSessionV2::open(full_document());
    let before = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().clone())
        .collect::<Vec<_>>();
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::BringNodesToFront {
                nodes: vec![id("shot"), id("n1")],
            }),
        )
        .unwrap();
    assert!(change.changed().contains(&id("n1")));
    assert!(!change.is_empty());
    assert_eq!(session.content_revision(), 1);
    let after = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().clone())
        .collect::<Vec<_>>();
    assert_eq!(after, vec![id("m1"), id("t1"), id("n1")]);
    assert_eq!(before.len(), after.len());
    assert_eq!(
        session
            .document()
            .layouts()
            .iter()
            .map(|entry| entry.id().clone())
            .collect::<Vec<_>>(),
        vec![id("shot")]
    );

    let bytes = session.document().to_bytes().unwrap();
    let reparsed = CanvasDocument::parse(&bytes).unwrap();
    let order = reparsed
        .nodes()
        .iter()
        .map(|node| node.id().clone())
        .collect::<Vec<_>>();
    assert_eq!(order, after);

    let error = session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::BringNodesToFront {
                nodes: vec![id("missing")],
            }),
        )
        .unwrap_err();
    assert!(matches!(error, CanvasError::NodeNotFound));
    assert_eq!(session.content_revision(), 1);
    assert_eq!(session.document().to_bytes().unwrap(), bytes);
}

#[test]
fn bringing_nodes_to_front_moves_nodes_in_requested_order() {
    let first = CanvasNode::new(
        id("first"),
        CanvasNodeData::Note(NoteContent::new("first".to_owned())),
        point(20.0, 40.0),
    );
    let second = CanvasNode::new(
        id("second"),
        CanvasNodeData::Note(NoteContent::new("second".to_owned())),
        point(300.0, 40.0),
    );
    let other = CanvasNode::new(
        id("other"),
        CanvasNodeData::Note(NoteContent::new("other".to_owned())),
        point(700.0, 0.0),
    );
    let document = CanvasDocument::new("main".to_owned(), "Main".to_owned())
        .unwrap()
        .with_nodes(vec![first, second, other])
        .unwrap()
        .with_layout(vec![
            NodeLayout::new(id("l1"), point(0.0, 0.0)),
            NodeLayout::new(id("l2"), point(100.0, 0.0)),
        ])
        .unwrap();

    let mut session = CanvasSessionV2::open(document.clone());
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::BringNodesToFront {
                nodes: vec![id("first"), id("l1")],
            }),
        )
        .unwrap();
    let order = session
        .document()
        .nodes()
        .iter()
        .map(|node| node.id().clone())
        .collect::<Vec<_>>();
    assert_eq!(order, vec![id("second"), id("other"), id("first")]);
    let layout_order = session
        .document()
        .layouts()
        .iter()
        .map(|entry| entry.id().clone())
        .collect::<Vec<_>>();
    assert_eq!(layout_order, vec![id("l2"), id("l1")]);
    session.document().validate().unwrap();
    let bytes = session.document().to_bytes().unwrap();
    let reparsed = CanvasDocument::parse(&bytes).unwrap();
    let reparsed_order = reparsed
        .nodes()
        .iter()
        .map(|node| node.id().clone())
        .collect::<Vec<_>>();
    assert_eq!(reparsed_order, order);
}

#[test]
fn cancelling_view_patches_reports_no_change() {
    let mut session = CanvasSessionV2::open(full_document());
    let note = CanvasNode::new(
        id("n2"),
        CanvasNodeData::Note(NoteContent::new("temporary".to_owned())),
        point(0.0, 200.0),
    );
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision())
                .with(ViewPatch::AddNode {
                    index: 3,
                    node: note,
                })
                .with(ViewPatch::RemoveNode { node: id("n2") }),
        )
        .unwrap();
    assert!(change.is_empty());
    assert_eq!(session.edit_revision(), 0);
    assert_eq!(session.content_revision(), 0);
    assert!(!session.is_modified());

    let change = session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::MoveNode {
                node: id("shot"),
                position: point(10.0, 20.0),
            }),
        )
        .unwrap();
    assert!(change.is_empty());
    assert_eq!(session.content_revision(), 0);

    let replacement = CanvasNode::new(
        id("t1"),
        CanvasNodeData::Note(NoteContent::new("replacement".to_owned())),
        point(0.0, 0.0),
    );
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision())
                .with(ViewPatch::RemoveNode { node: id("t1") })
                .with(ViewPatch::AddNode {
                    index: 2,
                    node: replacement,
                }),
        )
        .unwrap();
    assert_eq!(change.changed(), [id("t1")]);
    assert!(change.added().is_empty() && change.removed().is_empty());
    assert_eq!(
        session.document().node(&id("t1")).unwrap().node_type(),
        CanvasNodeType::Note
    );

    session.mark_saved(session.edit_revision());
    assert!(!session.is_modified());
    session
        .apply(
            CanvasPatch::new(session.content_revision()).with(ViewPatch::MoveNode {
                node: id("t1"),
                position: point(5.0, 5.0),
            }),
        )
        .unwrap();
    assert!(session.is_modified());
    session.mark_saved(0);
    assert!(session.is_modified());
}

#[test]
fn reordering_nodes_is_reported_as_a_change() {
    let document = full_document();
    let media = document.node(&id("m1")).unwrap().clone();
    let mut session = CanvasSessionV2::open(document);
    let change = session
        .apply(
            CanvasPatch::new(session.content_revision())
                .with(ViewPatch::RemoveNode { node: id("m1") })
                .with(ViewPatch::AddNode {
                    index: 2,
                    node: media,
                }),
        )
        .unwrap();
    assert!(change.changed().contains(&id("m1")));
    assert_eq!(session.document().nodes().last().unwrap().id(), &id("m1"));
    assert_eq!(session.edit_revision(), 1);
}

#[test]
fn view_patches_reject_stale_or_invalid_edits_without_changing_the_document() {
    let mut session = CanvasSessionV2::open(full_document());
    let revision = session.content_revision();
    assert!(matches!(
        session.apply(CanvasPatch::new(revision + 1).with(ViewPatch::MoveNode {
            node: id("shot"),
            position: point(1.0, 1.0),
        })),
        Err(CanvasError::StaleArrangement)
    ));
    assert_eq!(session.content_revision(), revision);

    assert!(matches!(
        session.apply(
            CanvasPatch::new(revision)
                .with(ViewPatch::MoveNode {
                    node: id("shot"),
                    position: point(1.0, 1.0),
                })
                .with(ViewPatch::ResizeNode {
                    node: id("missing"),
                    size: size(10.0, 10.0),
                })
        ),
        Err(CanvasError::NodeNotFound)
    ));
    assert_eq!(session.content_revision(), revision);
    assert_eq!(
        session.document().layout(&id("shot")).unwrap().position(),
        point(10.0, 20.0)
    );

    let mismatched = CanvasNodeData::Note(NoteContent::new("wrong kind".to_owned()));
    assert!(matches!(
        session.apply(CanvasPatch::new(revision).with(ViewPatch::SetData {
            node: id("m1"),
            data: mismatched,
        })),
        Err(CanvasError::InvalidCommand)
    ));
    assert_eq!(session.content_revision(), revision);

    let duplicate = CanvasNode::new(
        id("m1"),
        CanvasNodeData::Note(NoteContent::new("duplicate".to_owned())),
        point(0.0, 0.0),
    );
    assert!(matches!(
        session.apply(CanvasPatch::new(revision).with(ViewPatch::AddNode {
            index: 0,
            node: duplicate,
        })),
        Err(CanvasError::InvalidCommand)
    ));
    let misplaced = CanvasNode::new(
        id("n2"),
        CanvasNodeData::Note(NoteContent::new("misplaced".to_owned())),
        point(0.0, 0.0),
    );
    assert!(matches!(
        session.apply(CanvasPatch::new(revision).with(ViewPatch::AddNode {
            index: 99,
            node: misplaced,
        })),
        Err(CanvasError::InvalidCommand)
    ));
    assert_eq!(session.content_revision(), revision);

    assert!(matches!(
        session.apply(CanvasPatch::new(revision).with(ViewPatch::RemoveNode { node: id("missing") })),
        Err(CanvasError::NodeNotFound)
    ));
    assert_eq!(session.content_revision(), revision);
}

#[test]
fn layout_uses_externally_supplied_projection_lines() {
    let document = parse_value(json!({
        "openflowCanvas": true,
        "version": 3,
        "id": "main",
        "name": "Main",
        "layout": {
            "a": {"position": {"x": 0, "y": 0}},
            "b": {"position": {"x": 400, "y": 0}}
        },
        "nodes": []
    }))
    .unwrap();
    let measured = [(id("a"), size(200.0, 100.0)), (id("b"), size(200.0, 100.0))];
    let line = ProjectionLine::new(id("a"), id("b"), ProjectionPurpose::StructuralInput);
    let arrangement = document
        .arrangement_input(ArrangeScope::All, &measured, None, &[line])
        .unwrap()
        .compute()
        .unwrap();
    assert_eq!(arrangement.positions().len(), 2);
    let patches = arrangement.into_patches(&document).unwrap();
    assert!(!patches.is_empty());
    let patch_count = patches.len();
    let session_patches = CanvasPatch::new(0).with_patches(patches);
    let mut session = CanvasSessionV2::open(document.clone());
    let change = session.apply(session_patches).unwrap();
    assert_eq!(change.changed().len(), patch_count);
    let left = session.document().layout(&id("a")).unwrap().position();
    let right = session.document().layout(&id("b")).unwrap().position();
    assert!(left.x() < right.x());

    let missing = ProjectionLine::new(id("a"), id("missing"), ProjectionPurpose::Prompt);
    assert!(matches!(
        document.arrangement_input(ArrangeScope::All, &measured, None, &[missing]),
        Err(CanvasError::InvalidCommand)
    ));

    assert!(matches!(
        document.arrangement_input(ArrangeScope::All, &measured[..1], None, &[]),
        Err(CanvasError::MissingDimensions)
    ));
}

#[test]
fn selection_arrangement_places_nodes_horizontally() {
    let document = full_document();
    let measured = [
        (id("shot"), size(100.0, 100.0)),
        (id("m1"), size(100.0, 100.0)),
    ];
    let arrangement = document
        .arrangement_input(
            ArrangeScope::Horizontal(vec![id("shot"), id("m1")]),
            &measured,
            None,
            &[],
        )
        .unwrap()
        .compute()
        .unwrap();
    let mut session = CanvasSessionV2::open(document);
    let change = session
        .apply(
            CanvasPatch::new(0).with_patches(arrangement.into_patches(session.document()).unwrap()),
        )
        .unwrap();
    assert_eq!(change.changed(), [id("m1"), id("shot")]);
    assert_eq!(
        session.document().layout(&id("shot")).unwrap().position(),
        point(10.0, 10.0)
    );
    assert_eq!(
        session.document().node(&id("m1")).unwrap().position(),
        point(190.0, 10.0)
    );
}

#[test]
fn clipboard_copies_layout_entries_and_pastes_with_new_ids() {
    let document = full_document();
    let clipboard = CanvasClipboard::copy(&document, &[id("shot")], "project-a").unwrap();
    assert_eq!(clipboard.source_project(), "project-a");
    assert!(clipboard.contains_generation_nodes());
    assert_eq!(clipboard.layouts().len(), 1);
    assert_eq!(clipboard.layouts()[0].id(), &id("shot"));

    let mut mapping = HashMap::new();
    mapping.insert(id("shot"), id("shot-copy"));
    let patches = canvas::paste_canvas_nodes_with_layouts(
        &document,
        &clipboard,
        point(1000.0, 1000.0),
        "project-a",
        &mapping,
    )
    .unwrap();
    assert_eq!(patches.len(), 1);
    let mut session = CanvasSessionV2::open(document.clone());
    session
        .apply(CanvasPatch::new(0).with_patches(patches))
        .unwrap();
    let pasted = session.document().layout(&id("shot-copy")).unwrap();
    assert_eq!(pasted.position(), point(1000.0, 1000.0));
    assert_eq!(pasted.size(), Some(size(320.0, 180.0)));
    assert!(pasted.collapsed());

    assert!(matches!(
        canvas::paste_canvas_nodes(&document, &clipboard, point(0.0, 0.0), "project-a"),
        Err(CanvasError::ClipboardInvalid)
    ));
    assert!(matches!(
        canvas::paste_canvas_nodes_with_layouts(
            &document,
            &clipboard,
            point(0.0, 0.0),
            "project-b",
            &mapping
        ),
        Err(CanvasError::ClipboardInvalid)
    ));
    assert!(matches!(
        CanvasClipboard::copy(&document, &[], "project-a"),
        Err(CanvasError::ClipboardInvalid)
    ));
}

#[test]
fn clipboard_pastes_media_notes_and_previz_within_the_source_project() {
    let document = full_document();
    let clipboard =
        CanvasClipboard::copy(&document, &[id("n1"), id("m1")], "project-a").unwrap();
    assert!(!clipboard.contains_generation_nodes());
    let patches =
        canvas::paste_canvas_nodes(&document, &clipboard, point(0.0, 0.0), "project-a").unwrap();
    assert_eq!(patches.len(), 2);
    assert!(
        matches!(&patches[0], ViewPatch::AddNode { node, .. } if node.node_type() == CanvasNodeType::Note)
    );
    assert!(
        matches!(&patches[1], ViewPatch::AddNode { node, .. } if node.node_type() == CanvasNodeType::Media)
    );
    let pasted = &clipboard.nodes()[0];
    assert_eq!(pasted.position(), point(500.0, 120.0));
}

#[test]
fn viewport_lives_outside_the_document_with_a_clamped_zoom() {
    assert_eq!(Viewport::DEFAULT.x(), 0.0);
    assert_eq!(Viewport::DEFAULT.y(), 0.0);
    assert_eq!(Viewport::DEFAULT.zoom(), 1.0);
    assert_eq!(Viewport::clamped(0.0, 0.0, 100.0).unwrap().zoom(), 8.0);
    assert_eq!(Viewport::clamped(0.0, 0.0, 0.01).unwrap().zoom(), 0.2);
    assert!(matches!(
        Viewport::clamped(f64::NAN, 0.0, 1.0),
        Err(CanvasError::InvalidCommand)
    ));
}
