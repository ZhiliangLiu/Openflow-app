use canvas::{
    CanvasCommand, CanvasDocument, CanvasError, CanvasHeader, CanvasSession, NodeId, Point,
    Viewport, is_canvas_header,
};
use serde_json::{Value, json};
use std::sync::Arc;

const LEGACY: &[u8] = include_bytes!("fixtures/legacy-canvas.json");
const LEGACY_WRITTEN: &[u8] = include_bytes!("fixtures/legacy-canvas-written.json");

fn object(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn legacy_canvas_round_trips() {
    let document = CanvasDocument::parse(LEGACY).unwrap();
    assert_eq!(document.nodes().len(), 6);
    assert_eq!(document.edges().len(), 6);
    assert_eq!(document.viewport().x(), 12.5);
    assert_eq!(document.to_bytes().unwrap(), LEGACY);

    let reopened = CanvasDocument::parse(&document.to_bytes().unwrap()).unwrap();
    let original = serde_json::from_slice::<Value>(LEGACY).unwrap();
    let stored = serde_json::from_slice::<Value>(&reopened.to_bytes().unwrap()).unwrap();
    assert_eq!(original, stored);
    assert_eq!(
        stored["customRoot"]["unknown"][2]["deep"],
        Value::String("value".to_owned())
    );
    let text = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "text.")
        .unwrap();
    assert_eq!(text.label(), Some("文本节点"));
    assert_eq!(text.parent(), Some("group:1"));
    assert_eq!(
        text.fields()["data"]["nestedUnknown"]["a"]["b"],
        json!([true, null, 1.5])
    );
    let group = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "group:1")
        .unwrap();
    assert_eq!(group.node_type(), Some("canvasGroup"));
    assert_eq!(group.position().unwrap().x(), 10.0);
    assert_eq!(group.fields()["position"]["legacyZ"], json!(1));
    let unknown = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "loose")
        .unwrap();
    assert!(unknown.position().is_none());
    assert!(unknown.data().is_none());

    let written = CanvasDocument::parse(LEGACY_WRITTEN).unwrap();
    assert_eq!(written.nodes().len(), 7);
    assert_eq!(written.edges().len(), 6);
    assert_eq!(written.viewport().x(), -72.25);
    assert_eq!(written.viewport().y(), 18.5);
    assert_eq!(written.viewport().zoom(), 0.875);
    assert_eq!(written.to_bytes().unwrap(), LEGACY_WRITTEN);

    let reopened = CanvasDocument::parse(&written.to_bytes().unwrap()).unwrap();
    let original = serde_json::from_slice::<Value>(LEGACY_WRITTEN).unwrap();
    let stored = serde_json::from_slice::<Value>(&reopened.to_bytes().unwrap()).unwrap();
    assert_eq!(original, stored);
    assert_eq!(
        stored["legacyRoot"]["nested"][2]["deep"],
        Value::String("value".to_owned())
    );
    assert_eq!(
        stored["viewport"]["legacyViewport"]["restored"],
        json!(true)
    );

    let group = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "scene:01")
        .unwrap();
    assert_eq!(group.node_type(), Some("canvasGroup"));
    assert_eq!(group.position().unwrap().x(), 120.5);
    assert_eq!(group.position().unwrap().y(), -40.0);
    assert_eq!(group.fields()["position"]["z"], json!(3));
    assert_eq!(group.fields()["style"]["--groupOpacity"], json!("25%"));
    assert_eq!(
        group.fields()["data"]["customGroup"]["nested"]["keep"],
        json!(true)
    );

    let text = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "text:lead")
        .unwrap();
    assert_eq!(text.label(), Some("开场旁白"));
    assert_eq!(text.parent(), Some("scene:01"));
    assert_eq!(text.fields()["label"], json!("顶层旧名称"));
    assert_eq!(
        text.fields()["data"]["mediaTask"]["nested"]["progress"],
        json!(0.42)
    );
    assert_eq!(
        text.fields()["data"]["referenceOrder"]["prompt"][2]["legacy"],
        json!(true)
    );
    assert_eq!(
        text.fields()["data"]["promptModel"][0][1]["type"],
        json!("Custom")
    );
    assert_eq!(
        text.fields()["data"]["nestedUnknown"]["a"]["b"],
        json!([true, null, 1.5, "值"])
    );

    let fallback = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "audio:cue")
        .unwrap();
    assert!(fallback.label().is_none());
    assert_eq!(fallback.fields()["label"], json!("只有顶层名称"));
    assert_eq!(fallback.fields()["data"]["label"], Value::Null);

    let unpositioned = reopened
        .nodes()
        .iter()
        .find(|node| node.id().as_str() == "legacy.unpositioned")
        .unwrap();
    assert!(unpositioned.position().is_none());
    assert_eq!(unpositioned.fields()["data"], json!({}));

    let mut session = CanvasSession::open(written);
    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(
                NodeId::parse("image:frame-01").unwrap(),
                Point::new(400.0, 90.0).unwrap(),
            )],
        })
        .unwrap();
    let edited: Value = serde_json::from_slice(&session.document().to_bytes().unwrap()).unwrap();
    let mut expected = original;
    expected["nodes"][3]["position"]["x"] = json!(400.0);
    expected["nodes"][3]["position"]["y"] = json!(90.0);
    assert_eq!(edited, expected);
}

#[test]
fn legacy_edge_identifiers_round_trip() {
    let document = CanvasDocument::parse(LEGACY).unwrap();
    let edges = document.edges();
    assert_eq!(edges[0].id().map(|id| id.as_str()), Some("edge-1"));
    assert_eq!(edges[1].id(), None);
    assert_eq!(edges[2].id(), None);
    assert_eq!(edges[3].id(), None);
    assert_eq!(edges[4].id().map(|id| id.as_str()), Some("duplicate"));
    assert_eq!(edges[5].id().map(|id| id.as_str()), Some("duplicate"));
    assert_eq!(edges[0].source().as_str(), "text.");
    assert_eq!(edges[0].target().as_str(), "image-1");
    assert_eq!(edges[0].source_handle(), Some("text"));
    assert_eq!(edges[0].target_handle(), Some("input"));
    assert_eq!(edges[0].fields()["interactionWidth"], json!(40));
    assert_eq!(edges[0].fields()["sourceX"], json!(1));

    let written = CanvasDocument::parse(LEGACY_WRITTEN).unwrap();
    let edges = written.edges();
    assert_eq!(edges.len(), 6);
    assert_eq!(
        edges[0].id().map(|id| id.as_str()),
        Some("1b4e28ba-2fa1-41d2-883f-0016d3cca427")
    );
    assert_eq!(edges[1].id(), None);
    assert_eq!(edges[2].id(), None);
    assert_eq!(edges[3].id(), None);
    assert_eq!(edges[4].id().map(|id| id.as_str()), Some("duplicate-edge"));
    assert_eq!(edges[5].id().map(|id| id.as_str()), Some("duplicate-edge"));
    assert_eq!(edges[0].source().as_str(), "text:lead");
    assert_eq!(edges[0].target().as_str(), "image:frame-01");
    assert_eq!(edges[0].source_handle(), Some("text"));
    assert_eq!(edges[0].target_handle(), Some("prompt"));
    assert_eq!(edges[0].fields()["interactionWidth"], json!(40));
    assert_eq!(
        edges[0].fields()["data"]["nested"]["keep"],
        json!(["a", null])
    );

    let reopened = CanvasDocument::parse(&written.to_bytes().unwrap()).unwrap();
    let fields = reopened.edges()[1].fields();
    assert!(!fields.contains_key("id"));
    assert_eq!(fields["sourceHandle"], json!("image"));
    assert_eq!(reopened.edges()[2].fields()["id"], json!(""));
    assert_eq!(reopened.edges()[3].fields()["id"], json!(91));
}

#[test]
fn unedited_document_returns_original_bytes() {
    let document = CanvasDocument::parse(LEGACY).unwrap();
    assert_eq!(document.to_bytes().unwrap(), LEGACY);
    let opened = CanvasDocument::parse(&document.to_bytes().unwrap()).unwrap();
    assert_eq!(opened.nodes().len(), document.nodes().len());

    let written = CanvasDocument::parse(LEGACY_WRITTEN).unwrap();
    assert_eq!(written.to_bytes().unwrap(), LEGACY_WRITTEN);
    let reopened = CanvasDocument::parse(&written.to_bytes().unwrap()).unwrap();
    assert_eq!(reopened.nodes().len(), 7);
    assert_eq!(reopened.edges().len(), 6);
    assert_eq!(reopened.to_bytes().unwrap(), LEGACY_WRITTEN);
}

#[test]
fn headers_require_root_marker() {
    assert_eq!(
        is_canvas_header(br#"{"openflowCanvas":true,"#, false),
        CanvasHeader::Candidate
    );
    assert_eq!(
        is_canvas_header(br#"  {"openflowCanvas": true }"#, true),
        CanvasHeader::Candidate
    );
    assert_eq!(
        is_canvas_header(br#"{"nodes":[],"openflowCanvas":true}"#, true),
        CanvasHeader::Candidate
    );
    assert_eq!(
        is_canvas_header(br#"{"nodes":[],"openflowCanvas":true"#, false),
        CanvasHeader::NeedsFullDocument
    );
    assert_eq!(
        is_canvas_header(br#"{"nodes":[]"#, false),
        CanvasHeader::NeedsFullDocument
    );
    assert_eq!(
        is_canvas_header(br#"{"nodes":[]}"#, true),
        CanvasHeader::NotCanvas
    );
    assert_eq!(
        is_canvas_header(br#"{"openflowCanvas":false}"#, true),
        CanvasHeader::NotCanvas
    );
    assert_eq!(
        is_canvas_header(br#"{"nodes":[{"openflowCanvas":true}]}"#, true),
        CanvasHeader::NotCanvas
    );
    assert_eq!(is_canvas_header(b"[]", true), CanvasHeader::NotCanvas);
    assert_eq!(is_canvas_header(b"", true), CanvasHeader::NotCanvas);
    assert_eq!(
        is_canvas_header(br#"{"openflowCanvas":true"#, false),
        CanvasHeader::NeedsFullDocument
    );
    assert_eq!(
        is_canvas_header(br#"{"openflowCanvas":true"#, true),
        CanvasHeader::NotCanvas
    );
}

#[test]
fn bom_canvas_is_detected_and_preserved_until_edited() {
    let mut bytes = b"\xef\xbb\xbf".to_vec();
    bytes.extend_from_slice(LEGACY);

    assert_eq!(
        is_canvas_header(&bytes[..2], false),
        CanvasHeader::NeedsFullDocument
    );
    assert_eq!(is_canvas_header(&bytes, true), CanvasHeader::Candidate);
    assert_eq!(
        is_canvas_header(&[b' '; 4096], false),
        CanvasHeader::NeedsFullDocument
    );
    let document = CanvasDocument::parse(&bytes).unwrap();
    assert_eq!(document.to_bytes().unwrap(), bytes);

    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(2.0, 0.0, 1.0).unwrap(),
        })
        .unwrap();
    let edited = session.document().to_bytes().unwrap();
    assert!(edited.starts_with(br#"{"openflowCanvas":true"#));
}

#[test]
fn legacy_surrogates_preserve_original_bytes_until_edited() {
    let bytes = br#"{
        "nodes": [{"id":"text","data":{
            "label":"test \ud83d",
            "other":["\uDC00","\ud83d\ude00","\\ud83d","\"\uD800","\ud800\u0041"]
        }}],
        "openflowCanvas":true,
        "edges":[],
        "viewport":{"x":0,"y":0,"zoom":1}
    }"#;
    assert_eq!(is_canvas_header(bytes, true), CanvasHeader::Candidate);
    let document = CanvasDocument::parse(bytes).unwrap();
    assert_eq!(document.nodes()[0].label(), Some("test �"));
    assert_eq!(document.to_bytes().unwrap(), bytes);

    let mut session = CanvasSession::open(document);
    session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(2.0, 0.0, 1.0).unwrap(),
        })
        .unwrap();
    let saved: Value = serde_json::from_slice(&session.document().to_bytes().unwrap()).unwrap();
    assert_eq!(saved["nodes"][0]["data"]["label"], json!("test �"));
    assert_eq!(
        saved["nodes"][0]["data"]["other"],
        json!(["�", "😀", r"\ud83d", "\"�", "�A"])
    );

    let mut invalid_utf8 = bytes.to_vec();
    let label = bytes
        .windows(4)
        .position(|window| window == b"test")
        .unwrap();
    invalid_utf8[label] = 0xff;
    assert!(matches!(
        CanvasDocument::parse(&invalid_utf8),
        Err(CanvasError::Json(_))
    ));

    let ambiguous_keys = br#"{
        "openflowCanvas":true,
        "nodes":[],
        "edges":[],
        "viewport":{"x":0,"y":0,"zoom":1},
        "\ud800":1,
        "\ufffd":2
    }"#;
    assert!(matches!(
        CanvasDocument::parse(ambiguous_keys),
        Err(CanvasError::Json(_))
    ));
}

#[test]
fn invalid_structure_is_rejected() {
    assert!(matches!(
        CanvasDocument::parse(br#"[]"#).unwrap_err(),
        CanvasError::NotCanvas
    ));
    assert!(matches!(
        CanvasDocument::parse(br#"{"openflowCanvas":false}"#).unwrap_err(),
        CanvasError::NotCanvas
    ));
    assert!(matches!(
        CanvasDocument::parse(br#"{"openflowCanvas":true}"#).unwrap_err(),
        CanvasError::InvalidDocument("nodes")
    ));
    assert!(matches!(
        CanvasDocument::parse(br#"{"openflowCanvas":true,"nodes":[]}"#).unwrap_err(),
        CanvasError::InvalidDocument("edges")
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":0}}"#
        )
        .unwrap_err(),
        CanvasError::InvalidDocument("viewport")
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a"},{"id":"a"}],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::InvalidNodeId
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"type":"x"}],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::InvalidNodeId
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a/b"}],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::InvalidNodeId
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a"}],"edges":[{"id":"e","source":"a"}],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::DanglingEdge
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a"}],"edges":[{"id":"e","source":"a","target":"b"}],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::DanglingEdge
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":["a"],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::InvalidNodeId
    ));
    assert!(matches!(
        CanvasDocument::parse(
            br#"{"openflowCanvas":true,"nodes":[{"id":"a"}],"edges":["e"],"viewport":{"x":0,"y":0,"zoom":1}}"#
        )
        .unwrap_err(),
        CanvasError::DanglingEdge
    ));
    assert!(matches!(
        CanvasDocument::parse(br#"{"openflowCanvas":true"#).unwrap_err(),
        CanvasError::Json(_)
    ));
}

#[test]
fn constructors_reject_invalid_values() {
    assert!(canvas::Point::new(f64::NAN, 0.0).is_err());
    assert!(canvas::Point::new(0.0, f64::INFINITY).is_err());
    assert!(canvas::Size::new(0.0, 1.0).is_err());
    assert!(canvas::Size::new(1.0, -1.0).is_err());
    assert!(canvas::Viewport::new(0.0, 0.0, 0.0).is_err());
    assert!(canvas::Viewport::new(0.0, 0.0, f64::NAN).is_err());
}

#[test]
fn new_document_has_empty_shape() {
    let bytes = CanvasDocument::new().to_bytes().unwrap();
    let value = serde_json::from_slice::<Value>(&bytes).unwrap();
    assert_eq!(value["openflowCanvas"], json!(true));
    assert_eq!(value["nodes"], json!([]));
    assert_eq!(value["edges"], json!([]));
    assert_eq!(value["viewport"], json!({"x": 0, "y": 0, "zoom": 1}));
    assert!(bytes.starts_with(br#"{"openflowCanvas":true"#));
    assert!(object(&String::from_utf8(bytes).unwrap())["nodes"].is_array());
}

#[test]
fn clone_shares_node_storage() {
    let value = json!({
        "openflowCanvas": true,
        "nodes": [
            {"id": "a", "type": "testNode", "position": {"x": 0, "y": 0}, "data": {"label": "a"}},
            {"id": "b", "type": "testNode", "position": {"x": 10, "y": 0}, "data": {"label": "b"}}
        ],
        "edges": [{"id": "e", "source": "a", "target": "b"}],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    });
    let document = CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    let clone = document.clone();
    assert!(Arc::ptr_eq(&document.nodes()[0], &clone.nodes()[0]));
    assert!(Arc::ptr_eq(&document.nodes()[1], &clone.nodes()[1]));
    assert!(Arc::ptr_eq(&document.edges()[0], &clone.edges()[0]));
}

#[test]
fn unedited_bytes_are_shared_not_copied() {
    let document = CanvasDocument::parse(LEGACY).unwrap();
    let clone = document.clone();
    assert_eq!(document.to_bytes().unwrap(), clone.to_bytes().unwrap());
    assert_eq!(clone.to_bytes().unwrap(), LEGACY.to_vec());
}
