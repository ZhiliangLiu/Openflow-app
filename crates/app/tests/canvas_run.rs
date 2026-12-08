mod common;

use app::{CanvasCommand, NewConnection, NodeId, RunScope};
use serde_json::json;

#[tokio::test]
async fn canvas_runs_reject_cycles_and_unrunnable_nodes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _) = common::create_project(&handle, &temp, "project").await;
    let canvas = handle
        .open_canvas(&common::path("画布1.json"))
        .await
        .expect("canvas");
    let first = NodeId::new();
    let second = NodeId::new();
    let static_node = NodeId::new();
    handle
        .apply_canvas(
            canvas.id(),
            CanvasCommand::Batch {
                commands: vec![
                    CanvasCommand::AddNode {
                        id: Some(first.clone()),
                        node_type: "remote-textNode".into(),
                        position: app::Point::new(0.0, 0.0).expect("point"),
                        data: json!({
                            "label": "first",
                            "prompt": "hello",
                            "model": {"provider": "p", "model": "m"},
                        }),
                        parent: None,
                    },
                    CanvasCommand::AddNode {
                        id: Some(second.clone()),
                        node_type: "remote-textNode".into(),
                        position: app::Point::new(100.0, 0.0).expect("point"),
                        data: json!({
                            "label": "second",
                            "prompt": "hello",
                            "model": {"provider": "p", "model": "m"},
                        }),
                        parent: None,
                    },
                    CanvasCommand::AddNode {
                        id: Some(static_node.clone()),
                        node_type: "remote-imageNode".into(),
                        position: app::Point::new(200.0, 0.0).expect("point"),
                        data: json!({"label": "static"}),
                        parent: None,
                    },
                ],
            },
        )
        .await
        .expect("nodes");
    handle
        .apply_canvas(
            canvas.id(),
            CanvasCommand::Connect {
                connections: vec![
                    NewConnection::new(first.clone(), "text".into(), second.clone(), "in".into())
                        .expect("connection"),
                    NewConnection::new(second, "text".into(), first, "in".into())
                        .expect("connection"),
                ],
            },
        )
        .await
        .expect("cycle");
    let error = handle
        .run_canvas(canvas.id(), RunScope::All)
        .err()
        .expect("cycle");
    assert_eq!(error.code().as_str(), "app.canvas_cycle");
    let error = handle
        .run_canvas(canvas.id(), RunScope::Node(static_node))
        .err()
        .expect("static node");
    assert_eq!(error.code().as_str(), "app.node_not_runnable");
    assert!(
        handle
            .node_run_states(canvas.id())
            .expect("states")
            .is_empty()
    );
    app.shutdown().await.expect("shutdown");
}
