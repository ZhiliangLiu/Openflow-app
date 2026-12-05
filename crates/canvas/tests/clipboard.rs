use std::collections::HashMap;

use canvas::{
    CanvasCommand, CanvasDocument, CanvasError, CanvasSession, ClipboardPayload, NodeId, Point,
    removable_asset_directories,
};
use serde_json::{Value, json};

const LEGACY: &[u8] = include_bytes!("fixtures/legacy-canvas.json");

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn document() -> CanvasDocument {
    CanvasDocument::parse(LEGACY).unwrap()
}

fn mapping(document: &CanvasDocument) -> HashMap<NodeId, NodeId> {
    document
        .nodes()
        .iter()
        .map(|node| (node.id().clone(), NodeId::new()))
        .collect()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut output = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = (bytes[index + 1] as char).to_digit(16).unwrap() as u8;
            let low = (bytes[index + 2] as char).to_digit(16).unwrap() as u8;
            output.push(high * 16 + low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).unwrap()
}

#[test]
fn copy_clears_runtime_fields() {
    let document = document();
    let mut remap = mapping(&document);
    remap.insert(id("text."), id("new-text"));
    let copy = document
        .copy_with_remap(
            &remap,
            &[("assets/text.".to_owned(), "assets/new-text".to_owned())],
            &HashMap::from([(id("text."), "assets/new-text/content.md".to_owned())]),
        )
        .unwrap();
    let runtime = [
        "computedPosition",
        "handleBounds",
        "selected",
        "dimensions",
        "isParent",
        "resizing",
        "dragging",
        "events",
        "initialized",
    ];
    for node in copy.nodes() {
        for field in runtime {
            assert!(!node.fields().contains_key(field), "node field {field}");
        }
        if let Some(data) = node.data().and_then(Value::as_object) {
            assert!(!data.contains_key("mediaTask"));
        }
    }
    for edge in copy.edges() {
        for field in [
            "selected",
            "sourceNode",
            "targetNode",
            "sourceX",
            "sourceY",
            "targetX",
            "targetY",
            "events",
        ] {
            assert!(!edge.fields().contains_key(field), "edge field {field}");
        }
    }
    let text = copy
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "new-text")
        .unwrap();
    assert_eq!(
        text.data().unwrap()["textPath"],
        json!("assets/new-text/content.md")
    );
    assert!(text.data().unwrap().get("mediaTask").is_none());
    assert_eq!(
        text.parent(),
        Some(remap.get(&id("group:1")).unwrap().as_str())
    );
}

#[test]
fn clipboard_detaches_external_parent() {
    let document = document();
    let payload = ClipboardPayload::copy(&document, &[id("text.")], &HashMap::new()).unwrap();
    let node = &payload.nodes()[0];
    assert!(node.parent().is_none());
    assert_eq!(node.position().unwrap().x(), 44.0);
    assert_eq!(node.position().unwrap().y(), 80.0);
    assert!(!node.fields().contains_key("extent"));
    assert_eq!(node.fields()["expandParent"], json!(false));
}

#[test]
fn copy_preserves_root_and_viewport_fields() {
    let document = document();
    let copy = document
        .copy_with_remap(&mapping(&document), &[], &HashMap::new())
        .unwrap();
    let stored = serde_json::from_slice::<Value>(&copy.to_bytes().unwrap()).unwrap();
    assert_eq!(stored["customRoot"]["unknown"][2]["deep"], json!("value"));
    assert_eq!(stored["viewport"]["legacyViewportField"], json!("kept"));
}

#[test]
fn copy_requires_complete_node_mapping() {
    let document = document();
    let full = mapping(&document);
    assert!(
        document
            .copy_with_remap(&full, &[], &HashMap::new())
            .is_ok()
    );

    let mut missing = full.clone();
    missing.remove(&id("text."));
    assert!(matches!(
        document.copy_with_remap(&missing, &[], &HashMap::new()),
        Err(CanvasError::InvalidCommand)
    ));

    let mut extra = full.clone();
    extra.insert(NodeId::new(), NodeId::new());
    assert!(matches!(
        document.copy_with_remap(&extra, &[], &HashMap::new()),
        Err(CanvasError::InvalidCommand)
    ));

    let mut duplicate = full.clone();
    let target = duplicate.get(&id("text.")).unwrap().clone();
    duplicate.insert(id("image-1"), target);
    assert!(matches!(
        document.copy_with_remap(&duplicate, &[], &HashMap::new()),
        Err(CanvasError::InvalidCommand)
    ));

    assert!(matches!(
        document.copy_with_remap(
            &full,
            &[("".to_owned(), "assets/x".to_owned())],
            &HashMap::new()
        ),
        Err(CanvasError::InvalidCommand)
    ));
}

#[test]
fn copy_keeps_shared_assets() {
    let document = document();
    let mut remap = mapping(&document);
    remap.insert(id("text."), id("new-text"));
    let copy = document
        .copy_with_remap(
            &remap,
            &[("assets/text.".to_owned(), "assets/new-text".to_owned())],
            &HashMap::new(),
        )
        .unwrap();
    let text = copy
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "new-text")
        .unwrap();
    assert_eq!(
        text.data().unwrap()["textPath"],
        json!("assets/new-text/content.md")
    );
    let image = copy
        .nodes()
        .iter()
        .find(|node| node.node_type() == Some("remote-imageNode"))
        .unwrap();
    assert_eq!(
        image.data().unwrap()["outputs"]["image"]["value"]["url"],
        json!("assets/image-1/result.png")
    );
}

#[test]
fn copy_remaps_references_and_edges() {
    let document = document();
    let mut remap = mapping(&document);
    remap.insert(id("text."), id("new-text"));
    remap.insert(id("image-1"), id("new-image"));
    let copy = document
        .copy_with_remap(&remap, &[], &HashMap::new())
        .unwrap();
    let text = copy
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "new-text")
        .unwrap();
    let data = text.data().unwrap();
    let reference = data["referenceOrder"]["input"][1].as_str().unwrap();
    let decoded = percent_decode(reference);
    assert!(decoded.contains("new-text"));
    assert!(!decoded.contains("text."));
    let html = data["promptModel"][0][1]["html"].as_str().unwrap();
    assert!(html.contains("new-text"));
    assert!(!html.contains("text."));
    let new_image = copy
        .edges()
        .iter()
        .find(|edge| edge.source().as_str() == "new-text" && edge.target().as_str() == "new-image")
        .unwrap();
    assert_eq!(new_image.source_handle(), Some("text"));
    assert_eq!(new_image.target_handle(), Some("input"));
    let mut ids = std::collections::HashSet::new();
    for edge in copy.edges() {
        assert!(edge.id().is_some());
        assert!(ids.insert(edge.id().unwrap().as_str().to_owned()));
    }
}

#[test]
fn clipboard_flags_relative_media_and_text() {
    let value = json!({
        "openflowCanvas": true,
        "nodes": [
            {
                "id": "text",
                "type": "textNode",
                "position": {"x": 0, "y": 0},
                "data": {"label": "text", "textPath": "assets/text/content.md"}
            },
            {
                "id": "media",
                "type": "remote-imageNode",
                "position": {"x": 10, "y": 0},
                "data": {
                    "label": "media",
                    "outputs": {
                        "image": {
                            "dataType": "IMAGE",
                            "value": {"url": "assets/media/result.png", "mimeType": "image/png"}
                        }
                    }
                }
            },
            {
                "id": "remote",
                "type": "remote-imageNode",
                "position": {"x": 20, "y": 0},
                "data": {
                    "label": "remote",
                    "outputs": {
                        "image": {
                            "dataType": "IMAGE",
                            "value": {"url": "https://example.test/result.png", "mimeType": "image/png"}
                        }
                    }
                }
            }
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    let document = CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(
        ClipboardPayload::copy(&document, &[id("text")], &HashMap::new())
            .unwrap()
            .has_workspace_references()
    );
    assert!(
        ClipboardPayload::copy(&document, &[id("media")], &HashMap::new())
            .unwrap()
            .has_workspace_references()
    );
    assert!(
        !ClipboardPayload::copy(&document, &[id("remote")], &HashMap::new())
            .unwrap()
            .has_workspace_references()
    );
}

#[test]
fn clipboard_remaps_groups_ports_and_references() {
    let document = document();
    let payload = ClipboardPayload::copy(
        &document,
        &[id("group:1")],
        &HashMap::from([(id("text."), "snapshot text".to_owned())]),
    )
    .unwrap();
    let mut session = CanvasSession::open(document);
    let change = session
        .apply(CanvasCommand::Paste {
            payload,
            at: Point::new(100.0, 200.0).unwrap(),
        })
        .unwrap();
    assert_eq!(change.added().len(), 3);
    assert!(change.edges_changed());

    let nodes = change
        .added()
        .iter()
        .map(|id| session.document().node(id).unwrap())
        .collect::<Vec<_>>();
    let group = nodes
        .iter()
        .find(|node| node.node_type() == Some("canvasGroup"))
        .unwrap();
    assert_eq!(group.position().unwrap().x(), 100.0);
    assert_eq!(group.position().unwrap().y(), 200.0);
    let text = nodes
        .iter()
        .find(|node| node.node_type() == Some("textNode"))
        .unwrap();
    assert_eq!(text.parent(), Some(group.id().as_str()));
    assert_eq!(text.data().unwrap()["textSnapshot"], json!("snapshot text"));
    assert!(text.data().unwrap().get("textPath").is_none());
    assert!(text.data().unwrap().get("mediaTask").is_none());
    let reference = text.data().unwrap()["referenceOrder"]["input"][1]
        .as_str()
        .unwrap();
    assert!(percent_decode(reference).contains(text.id().as_str()));
    let html = text.data().unwrap()["promptModel"][0][1]["html"]
        .as_str()
        .unwrap();
    assert!(html.contains(text.id().as_str()));
    let image = nodes
        .iter()
        .find(|node| node.node_type() == Some("remote-imageNode"))
        .unwrap();
    assert_eq!(image.parent(), Some(group.id().as_str()));
    assert_eq!(
        image.data().unwrap()["outputs"]["image"]["value"]["url"],
        json!("assets/image-1/result.png")
    );

    let new_ids: std::collections::HashSet<&str> =
        change.added().iter().map(NodeId::as_str).collect();
    let mut edge_ids = std::collections::HashSet::new();
    let mut internal = 0;
    for edge in session.document().edges() {
        if !new_ids.contains(edge.source().as_str()) || !new_ids.contains(edge.target().as_str()) {
            continue;
        }
        internal += 1;
        assert!(edge_ids.insert(edge.id().unwrap().as_str().to_owned()));
        assert!(!edge.fields().contains_key("selected"));
        assert!(!edge.fields().contains_key("sourceX"));
        assert!(edge.source_handle().is_some());
        assert!(edge.target_handle().is_some());
    }
    assert_eq!(internal, 3);
}

#[test]
fn paste_reanchors_large_coordinates_and_rejects_unrepresentable_results() {
    let document = CanvasDocument::parse(
        br#"{
            "openflowCanvas":true,
            "nodes":[
                {"id":"left","type":"testNode","position":{"x":-1e308,"y":0}},
                {"id":"right","type":"testNode","position":{"x":1e308,"y":0}}
            ],
            "edges":[],
            "viewport":{"x":0,"y":0,"zoom":1}
        }"#,
    )
    .unwrap();
    let single = ClipboardPayload::copy(&document, &[id("right")], &HashMap::new()).unwrap();
    let mut session = CanvasSession::open(CanvasDocument::new());
    session
        .apply(CanvasCommand::Paste {
            payload: single,
            at: Point::new(1.0, 2.0).unwrap(),
        })
        .unwrap();
    assert_eq!(
        session.document().nodes()[0].position(),
        Some(Point::new(1.0, 2.0).unwrap())
    );

    let both =
        ClipboardPayload::copy(&document, &[id("left"), id("right")], &HashMap::new()).unwrap();
    session
        .apply(CanvasCommand::Paste {
            payload: both.clone(),
            at: Point::new(-1e308, 0.0).unwrap(),
        })
        .unwrap();
    assert_eq!(
        session.document().nodes()[2].position(),
        Some(Point::new(1e308, 0.0).unwrap())
    );
    let previous_bytes = session.document().to_bytes().unwrap();
    let previous_revision = session.edit_revision();
    let invalid = session.apply(CanvasCommand::Paste {
        payload: both,
        at: Point::new(1e308, 0.0).unwrap(),
    });
    assert!(matches!(invalid, Err(CanvasError::ClipboardInvalid)));
    assert_eq!(session.document().to_bytes().unwrap(), previous_bytes);
    assert_eq!(session.edit_revision(), previous_revision);
}

#[test]
fn clipboard_rejects_parent_cycles() {
    let value = json!({
        "openflowCanvas": true,
        "nodes": [
            {
                "id": "a",
                "type": "testNode",
                "parentNode": "b",
                "position": {"x": 0, "y": 0},
                "data": {"label": "a"}
            },
            {
                "id": "b",
                "type": "testNode",
                "parentNode": "a",
                "position": {"x": 10, "y": 0},
                "data": {"label": "b"}
            }
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    let document = CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    let payload = ClipboardPayload::copy(&document, &[id("a")], &HashMap::new()).unwrap();
    let mut session = CanvasSession::open(document);
    let result = session.apply(CanvasCommand::Paste {
        payload,
        at: Point::new(100.0, 100.0).unwrap(),
    });
    assert!(matches!(result, Err(CanvasError::ClipboardInvalid)));
    assert_eq!(session.document().nodes().len(), 2);
}

#[test]
fn cleanup_keeps_referenced_or_retained_directories() {
    let value = json!({
        "openflowCanvas": true,
        "nodes": [
            {"id": "a", "type": "x", "data": {}},
            {"id": "b", "type": "x", "data": {"reference": "assets/shared/file.png"}},
            {"id": "C", "type": "x", "data": {}}
        ],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    let document = CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    let retained = vec![document.node(&id("b")).unwrap()];
    let removed = vec![id("a"), id("A"), id("b"), id("C"), id("con"), id("a:bad")];
    assert_eq!(
        removable_asset_directories(&removed, &retained),
        vec!["assets/a".to_owned(), "assets/C".to_owned()]
    );
}
