mod common;

use app::{CanvasCommand, MentionCandidateRef, MentionQuery, MentionScope, NodeId};
use serde_json::json;

#[tokio::test]
async fn mention_queries_and_session_lists_use_current_project() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _project) = common::create_project(&handle, &temp, "project").await;
    let canvas = handle
        .open_canvas(&common::path("画布1.json"))
        .await
        .expect("canvas");
    assert!(
        handle
            .list_agent_sessions()
            .await
            .expect("sessions")
            .is_empty()
    );
    assert!(
        handle
            .list_skills()
            .await
            .expect("skills")
            .iter()
            .any(|skill| skill.name == "protocol/entity")
    );
    assert!(handle.automations().await.expect("automations").is_empty());

    let first = NodeId::new();
    let second = NodeId::new();
    handle
        .apply_canvas(
            canvas.id(),
            CanvasCommand::Batch {
                commands: vec![
                    CanvasCommand::AddNode {
                        id: Some(first.clone()),
                        node_type: "remote-textNode".into(),
                        position: app::Point::new(10.0, 10.0).expect("point"),
                        data: json!({
                            "label": "First",
                            "textSnapshot": "hello mention",
                            "handles": [{
                                "id": "text",
                                "type": "source",
                                "label": "Text",
                                "dataType": "STRING",
                            }],
                        }),
                        parent: None,
                    },
                    CanvasCommand::AddNode {
                        id: Some(second.clone()),
                        node_type: "remote-textNode".into(),
                        position: app::Point::new(100.0, 10.0).expect("point"),
                        data: json!({"label": "Second"}),
                        parent: None,
                    },
                ],
            },
        )
        .await
        .expect("nodes");

    let page = handle
        .mention_candidates(MentionQuery::new(MentionScope::CurrentCanvas {
            canvas: *canvas.id(),
        }))
        .await
        .expect("mentions");
    assert_eq!(page.items().len(), 2);
    assert!(page.items().iter().any(|item| item.label() == "First"));

    let mut query = MentionQuery::new(MentionScope::CurrentCanvas {
        canvas: *canvas.id(),
    });
    query.limit = Some(1);
    let page = handle.mention_candidates(query).await.expect("page");
    assert_eq!(page.items().len(), 1);
    let cursor = page.next().expect("cursor").clone();
    handle
        .apply_canvas(
            canvas.id(),
            CanvasCommand::AddNode {
                id: Some(NodeId::new()),
                node_type: "remote-textNode".into(),
                position: app::Point::new(200.0, 10.0).expect("point"),
                data: json!({"label": "Third"}),
                parent: None,
            },
        )
        .await
        .expect("edit");
    let mut stale = MentionQuery::new(MentionScope::CurrentCanvas {
        canvas: *canvas.id(),
    });
    stale.cursor = Some(cursor);
    let error = handle
        .mention_candidates(stale)
        .await
        .expect_err("stale cursor");
    assert_eq!(error.code().as_str(), "app.stale_cursor");

    let mention = handle
        .resolve_mention(MentionCandidateRef::CanvasOutput {
            canvas: canvas.path().clone(),
            node: first.clone(),
            output_id: Some("text".into()),
        })
        .await
        .expect("resolve");
    assert_eq!(mention.data_type, "STRING");
    assert_eq!(mention.value, json!("hello mention"));
    let node_only = handle
        .resolve_mention(MentionCandidateRef::CanvasOutput {
            canvas: canvas.path().clone(),
            node: first,
            output_id: None,
        })
        .await
        .expect("node resolve");
    assert_eq!(node_only.data_type, "NODE");
    let error = handle
        .resolve_mention(MentionCandidateRef::CanvasFile {
            path: canvas.path().clone(),
        })
        .await
        .expect_err("canvas file invalid");
    assert_eq!(error.code().as_str(), "agent.mention_invalid");
    let error = handle
        .delete_agent_session(&app::SessionFile::parse("session-missing.jsonl").expect("file"))
        .await
        .expect_err("missing session");
    assert_eq!(error.code().as_str(), "app.not_found");
    app.shutdown().await.expect("shutdown");
}
