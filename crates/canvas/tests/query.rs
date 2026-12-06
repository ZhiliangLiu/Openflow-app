use canvas::{
    CanvasCommand, CanvasDocument, CanvasError, CanvasQuery, CanvasQueryContext, CanvasSession,
    NodeId, Point, Viewport,
};
use serde_json::{Value, json};

const LEGACY: &[u8] = include_bytes!("fixtures/legacy-canvas.json");
const LEGACY_WRITTEN: &[u8] = include_bytes!("fixtures/legacy-canvas-written.json");
const LEGACY_REFERENCE: &[u8] = include_bytes!("fixtures/legacy-layout-reference.json");

fn node_id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn document_from(value: Value) -> CanvasDocument {
    CanvasDocument::parse(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn empty_document() -> CanvasDocument {
    document_from(json!({
        "openflowCanvas": true,
        "nodes": [],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    }))
}

fn next_cursor(page: &Value) -> Option<String> {
    page["nextCursor"].as_str().map(str::to_owned)
}

fn redact_cursors(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(cursor) = map.get_mut("nextCursor")
                && cursor.is_string()
            {
                *cursor = Value::String("[cursor]".to_owned());
            }
            for entry in map.values_mut() {
                redact_cursors(entry);
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_cursors(item);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn legacy_context() -> CanvasQueryContext {
    CanvasQueryContext::new("画布1.json".to_owned())
        .with_selection(vec![node_id("text."), node_id("image-1")])
        .with_canvases(vec![
            ("画布1.json".to_owned(), "画布 1".to_owned()),
            ("画布2.json".to_owned(), "画布 2".to_owned()),
        ])
        .with_node_types(vec![
            ("textNode".to_owned(), "文本".to_owned()),
            ("remote-imageNode".to_owned(), "图片".to_owned()),
        ])
}

fn written_context() -> CanvasQueryContext {
    CanvasQueryContext::new("scene:01.json".to_owned())
        .with_selection(vec![node_id("text:lead"), node_id("image:frame-01")])
        .with_canvases(vec![
            ("scene:01.json".to_owned(), "第一幕画布".to_owned()),
            ("scene:02.json".to_owned(), "第二幕画布".to_owned()),
        ])
        .with_node_types(vec![
            ("textNode".to_owned(), "文本".to_owned()),
            ("remote-imageNode".to_owned(), "图片".to_owned()),
            ("remote-audioNode".to_owned(), "音频".to_owned()),
            ("canvasGroup".to_owned(), "分组".to_owned()),
        ])
}

#[test]
fn legacy_query_pages() {
    let session = CanvasSession::open(CanvasDocument::parse(LEGACY).unwrap());
    let context = legacy_context();

    let mut overview_pages = Vec::new();
    let mut request = CanvasQuery::Overview(json!({
        "include": ["canvases", "nodeTypes"],
        "limit": 1
    }));
    loop {
        let page = session.query(&request, &context).unwrap();
        let cursor = next_cursor(&page);
        overview_pages.push(page);
        let Some(cursor) = cursor else {
            break;
        };
        request = CanvasQuery::Overview(json!({
            "include": ["canvases", "nodeTypes"],
            "limit": 1,
            "cursor": cursor
        }));
    }

    let mut find_pages = Vec::new();
    let mut request = CanvasQuery::FindNodes(json!({"limit": 2}));
    loop {
        let page = session.query(&request, &context).unwrap();
        let cursor = next_cursor(&page);
        find_pages.push(page);
        let Some(cursor) = cursor else {
            break;
        };
        request = CanvasQuery::FindNodes(json!({"limit": 2, "cursor": cursor}));
    }

    let nodes_page = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text.", "image-1", "loose", "broken-data"],
                "fields": ["label", "type", "position", "ports", "data", "outputs"]
            })),
            &context,
        )
        .unwrap();
    let node_page = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text."],
                "path": ["data", "promptModel"],
                "textLimit": 10
            })),
            &context,
        )
        .unwrap();

    let mut edge_pages = Vec::new();
    let mut request = CanvasQuery::Edges(json!({"limit": 2}));
    loop {
        let page = session.query(&request, &context).unwrap();
        let cursor = next_cursor(&page);
        edge_pages.push(page);
        let Some(cursor) = cursor else {
            break;
        };
        request = CanvasQuery::Edges(json!({"limit": 2, "cursor": cursor}));
    }

    let mut snapshot = json!({
        "overview": overview_pages,
        "findNodes": find_pages,
        "nodes": [nodes_page, node_page],
        "edges": edge_pages
    });
    redact_cursors(&mut snapshot);
    insta::assert_snapshot!(serde_json::to_string_pretty(&snapshot).unwrap());
}

#[test]
fn query_fields_match_legacy_reference() {
    let session = CanvasSession::open(CanvasDocument::parse(LEGACY_WRITTEN).unwrap());
    let context = written_context();
    let reference: Value = serde_json::from_slice(LEGACY_REFERENCE).unwrap();

    let overview = session
        .query(
            &CanvasQuery::Overview(json!({
                "include": ["canvases", "nodeTypes"],
                "limit": 100
            })),
            &context,
        )
        .unwrap();
    assert_eq!(overview, reference["getCanvas"]);

    let find_nodes = session
        .query(&CanvasQuery::FindNodes(json!({"limit": 100})), &context)
        .unwrap();
    assert_eq!(find_nodes, reference["findCanvasNodes"]);

    let nodes = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": [
                    "scene:01",
                    "group:inner",
                    "text:lead",
                    "image:frame-01",
                    "audio:cue",
                    "note:loose"
                ],
                "fields": ["label", "type", "position", "ports", "data", "outputs"]
            })),
            &context,
        )
        .unwrap();
    assert_eq!(nodes, reference["getCanvasNodes"]);

    let edges = session
        .query(&CanvasQuery::Edges(json!({"limit": 100})), &context)
        .unwrap();
    assert_eq!(edges, reference["getCanvasEdges"]);
}

#[test]
fn empty_type_filter_matches_all_nodes() {
    let session = CanvasSession::open(CanvasDocument::parse(LEGACY).unwrap());
    let context = legacy_context();
    let page = session
        .query(
            &CanvasQuery::FindNodes(json!({"types": [], "limit": 1})),
            &context,
        )
        .unwrap();
    assert_eq!(page["nodes"][0]["id"], json!("group:1"));
    assert_eq!(page["hasMore"], json!(true));
}

#[test]
fn sparse_page_can_continue() {
    let mut nodes = Vec::new();
    for index in 0..2002 {
        let node_type = if index == 0 || index == 2001 {
            "alpha"
        } else {
            "beta"
        };
        nodes.push(json!({
            "id": format!("n{index}"),
            "type": node_type,
            "position": {"x": index, "y": 0},
            "data": {"label": "节点"}
        }));
    }
    let session = CanvasSession::open(document_from(json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    })));
    let context = CanvasQueryContext::new("canvas.json".to_owned());

    let first = session
        .query(
            &CanvasQuery::FindNodes(json!({"types": ["alpha"], "limit": 1})),
            &context,
        )
        .unwrap();
    assert_eq!(first["nodes"][0]["id"], json!("n0"));
    assert_eq!(first["hasMore"], json!(true));
    let cursor = next_cursor(&first).unwrap();

    let second = session
        .query(
            &CanvasQuery::FindNodes(json!({"types": ["alpha"], "limit": 1, "cursor": cursor})),
            &context,
        )
        .unwrap();
    assert_eq!(second["nodes"], json!([]));
    assert_eq!(second["hasMore"], json!(true));
    assert_eq!(second["scanned"], json!(2000));
    let cursor = next_cursor(&second).unwrap();

    let third = session
        .query(
            &CanvasQuery::FindNodes(json!({"types": ["alpha"], "limit": 1, "cursor": cursor})),
            &context,
        )
        .unwrap();
    assert_eq!(third["nodes"][0]["id"], json!("n2001"));
    assert_eq!(third["hasMore"], json!(false));
    assert_eq!(third["nextCursor"], Value::Null);
}

#[test]
fn cursor_rejects_changed_document_or_filters() {
    let mut session = CanvasSession::open(CanvasDocument::parse(LEGACY).unwrap());
    let context = legacy_context();
    let first = session
        .query(
            &CanvasQuery::Overview(json!({"include": ["canvases"], "limit": 1})),
            &context,
        )
        .unwrap();
    let cursor = next_cursor(&first).unwrap();

    let changed_limit = session.query(
        &CanvasQuery::Overview(json!({"include": ["canvases"], "limit": 2, "cursor": cursor})),
        &context,
    );
    assert!(matches!(changed_limit, Err(CanvasError::StaleQueryCursor)));

    let changed_filter = session.query(
        &CanvasQuery::Overview(json!({"include": ["nodeTypes"], "limit": 1, "cursor": cursor})),
        &context,
    );
    assert!(matches!(changed_filter, Err(CanvasError::StaleQueryCursor)));

    let malformed = session.query(
        &CanvasQuery::Overview(json!({"limit": 1, "cursor": "not-a-cursor"})),
        &context,
    );
    assert!(matches!(malformed, Err(CanvasError::InvalidQueryCursor)));

    let other = CanvasSession::open(CanvasDocument::parse(LEGACY).unwrap());
    let other_page = other
        .query(
            &CanvasQuery::Overview(json!({"include": ["canvases"], "limit": 1})),
            &context,
        )
        .unwrap();
    let other_cursor = next_cursor(&other_page).unwrap();
    let other_session = session.query(
        &CanvasQuery::Overview(json!({
            "include": ["canvases"],
            "limit": 1,
            "cursor": other_cursor
        })),
        &context,
    );
    assert!(matches!(other_session, Err(CanvasError::StaleQueryCursor)));

    session
        .apply(CanvasCommand::MoveNodes {
            moves: vec![(node_id("text."), Point::new(40.0, 60.0).unwrap())],
        })
        .unwrap();
    let changed_document = session.query(
        &CanvasQuery::Overview(json!({"include": ["canvases"], "limit": 1, "cursor": cursor})),
        &context,
    );
    assert!(matches!(
        changed_document,
        Err(CanvasError::StaleQueryCursor)
    ));
}

#[test]
fn cursor_survives_viewport_change() {
    let mut session = CanvasSession::open(CanvasDocument::parse(LEGACY).unwrap());
    let context = legacy_context();
    let first = session
        .query(&CanvasQuery::FindNodes(json!({"limit": 1})), &context)
        .unwrap();
    assert_eq!(first["nodes"][0]["id"], json!("group:1"));
    let cursor = next_cursor(&first).unwrap();

    session
        .apply(CanvasCommand::SetViewport {
            viewport: Viewport::new(100.0, 50.0, 2.0).unwrap(),
        })
        .unwrap();
    let moved_context =
        CanvasQueryContext::new("画布1.json".to_owned()).with_selection(vec![node_id("image-1")]);

    let second = session
        .query(
            &CanvasQuery::FindNodes(json!({"limit": 1, "cursor": cursor})),
            &moved_context,
        )
        .unwrap();
    assert_eq!(second["nodes"][0]["id"], json!("text."));
    assert_eq!(second["nodes"][0]["selected"], json!(false));
    let cursor = next_cursor(&second).unwrap();

    let selected_context =
        CanvasQueryContext::new("画布1.json".to_owned()).with_selection(vec![node_id("text.")]);
    let third = session
        .query(
            &CanvasQuery::FindNodes(json!({"limit": 1, "cursor": cursor})),
            &selected_context,
        )
        .unwrap();
    assert_eq!(third["nodes"][0]["id"], json!("image-1"));
    assert_eq!(third["nodes"][0]["selected"], json!(false));
}

#[test]
fn value_projection_reports_utf16_offsets() {
    let session = CanvasSession::open(document_from(json!({
        "openflowCanvas": true,
        "nodes": [{
            "id": "text",
            "type": "textNode",
            "position": {"x": 0, "y": 0},
            "data": {
                "label": "文本",
                "body": "😀中B",
                "items": ["a", "b", "c"]
            }
        }],
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    })));
    let context = CanvasQueryContext::new("canvas.json".to_owned());

    let first = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text"],
                "path": ["data", "body"],
                "textLimit": 1
            })),
            &context,
        )
        .unwrap();
    assert_eq!(first["nodes"][0]["value"], json!("😀"));
    assert_eq!(
        first["nodes"][0]["truncated"],
        json!([{"path": ["data", "body"], "reason": "text", "total": 4, "nextOffset": 2}])
    );

    let second = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text"],
                "path": ["data", "body"],
                "textOffset": 2,
                "textLimit": 1
            })),
            &context,
        )
        .unwrap();
    assert_eq!(second["nodes"][0]["value"], json!("中"));
    assert_eq!(
        second["nodes"][0]["truncated"],
        json!([{"path": ["data", "body"], "reason": "text", "total": 4, "nextOffset": 3}])
    );

    let third = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text"],
                "path": ["data", "body"],
                "textOffset": 3,
                "textLimit": 1
            })),
            &context,
        )
        .unwrap();
    assert_eq!(third["nodes"][0]["value"], json!("B"));
    assert_eq!(
        third["nodes"][0]["truncated"],
        json!([{"path": ["data", "body"], "reason": "text", "total": 4}])
    );

    let array_page = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text"],
                "path": ["data", "items"],
                "valueOffset": 1,
                "valueLimit": 1
            })),
            &context,
        )
        .unwrap();
    assert_eq!(array_page["nodes"][0]["value"], json!(["b"]));
    assert_eq!(
        array_page["nodes"][0]["truncated"],
        json!([{"path": ["data", "items"], "reason": "entries", "total": 3, "nextOffset": 2}])
    );

    let array_end = session
        .query(
            &CanvasQuery::Nodes(json!({
                "nodeIds": ["text"],
                "path": ["data", "items"],
                "valueOffset": 2,
                "valueLimit": 1
            })),
            &context,
        )
        .unwrap();
    assert_eq!(array_end["nodes"][0]["value"], json!(["c"]));
    assert_eq!(
        array_end["nodes"][0]["truncated"],
        json!([{"path": ["data", "items"], "reason": "entries", "total": 3}])
    );

    let invalid_offset = session.query(
        &CanvasQuery::Nodes(json!({
            "nodeIds": ["text"],
            "valueOffset": 1
        })),
        &context,
    );
    assert!(matches!(invalid_offset, Err(CanvasError::InvalidQuery)));
}

#[test]
fn query_respects_serialized_budget() {
    let session = CanvasSession::open(empty_document());
    let oversized_context = CanvasQueryContext::new("canvas.json".to_owned())
        .with_canvases(vec![("canvas.json".to_owned(), "x".repeat(60 * 1024))]);
    let oversized = session.query(
        &CanvasQuery::Overview(json!({"include": ["canvases"], "limit": 10})),
        &oversized_context,
    );
    assert!(matches!(oversized, Err(CanvasError::QueryBudget)));

    let mut nodes = Vec::new();
    for index in 0..120 {
        nodes.push(json!({
            "id": format!("node-{index}"),
            "type": "textNode",
            "position": {"x": index, "y": 0},
            "data": {"label": format!("{}-{}", "L".repeat(900), index)}
        }));
    }
    let session = CanvasSession::open(document_from(json!({
        "openflowCanvas": true,
        "nodes": nodes,
        "edges": [],
        "viewport": {"x": 0, "y": 0, "zoom": 1}
    })));
    let context = CanvasQueryContext::new("canvas.json".to_owned());
    let page = session
        .query(&CanvasQuery::FindNodes(json!({"limit": 100})), &context)
        .unwrap();
    let items = page["nodes"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(items.len() < 100);
    assert_eq!(page["hasMore"], json!(true));
    assert!(serde_json::to_vec(&page).unwrap().len() <= 64 * 1024);
    assert!(
        items
            .iter()
            .all(|item| item["labelTruncated"] == json!(true))
    );

    let cursor = next_cursor(&page).unwrap();
    let rest = session
        .query(
            &CanvasQuery::FindNodes(json!({"limit": 100, "cursor": cursor})),
            &context,
        )
        .unwrap();
    assert_eq!(rest["hasMore"], json!(false));
    assert_eq!(rest["nodes"].as_array().unwrap().len() + items.len(), 120);
}
