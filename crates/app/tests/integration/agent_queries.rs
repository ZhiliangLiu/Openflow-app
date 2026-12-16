use crate::common;

use app::{
    AutomationCommand, AutomationInput, AutomationSchedule, CanvasNode, CanvasNodeData, GroupContent,
    MediaContent, MediaNodeKind, MentionCandidateRef, MentionQuery, MentionScope,
    NewSemanticProject, NoteContent, Point, PrevizContent, ProjectLocation, Protocol,
    ReferenceView, SemanticCanvasEdit, SettingsPatch, ViewPatch,
};
use types::CancellationToken;

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
  </variant>
</entity>
"#;

fn canvas_node(id: &str, target: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Reference(ReferenceView::new(target.to_owned()).expect("reference target")),
        Point::new(x, y).expect("point"),
    )
}

fn note_node(id: &str, text: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Note(NoteContent::new(text.to_owned())),
        Point::new(x, y).expect("point"),
    )
}

fn media_node(id: &str, src: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Media(MediaContent::new(src.to_owned()).expect("media src")),
        Point::new(x, y).expect("point"),
    )
}

fn placeholder_node(id: &str, kind: MediaNodeKind, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Media(MediaContent::placeholder(kind)),
        Point::new(x, y).expect("point"),
    )
}

fn group_node(id: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Group(GroupContent::new()),
        Point::new(x, y).expect("point"),
    )
}

fn previz_node(id: &str, src: &str, x: f64, y: f64) -> CanvasNode {
    CanvasNode::new(
        app::NodeId::parse(id).expect("node id"),
        CanvasNodeData::Previz(PrevizContent::new(src.to_owned()).expect("scene src")),
        Point::new(x, y).expect("point"),
    )
}

#[tokio::test]
async fn mention_queries_use_the_semantic_canvas_and_project_sessions() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = common::empty_project_directory(&temp, "semantic-mentions");
    handle
        .create_semantic_project(NewSemanticProject::new(directory, "Mentions"))
        .await
        .expect("create semantic project");
    let canvas = common::path("canvases/main/canvas.json");
    handle
        .write_project_file(&common::path("entities/linxiao.xml"), ENTITY_XML, None)
        .await
        .expect("write entity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    let edit = SemanticCanvasEdit::new(canvas.clone())
        .expected_revision(view.revision().clone())
        .with_patch(ViewPatch::AddNode {
            index: 0,
            node: canvas_node("c1", "linxiao", 10.0, 10.0),
        })
        .with_patch(ViewPatch::AddNode {
            index: 1,
            node: note_node("c2", "hello mention", 100.0, 10.0),
        });
    handle
        .apply_semantic_canvas_edit(edit, CancellationToken::new())
        .await
        .expect("canvas edit");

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

    let page = handle
        .mention_candidates(MentionQuery::new(MentionScope::CanvasFile {
            path: canvas.clone(),
        }))
        .await
        .expect("mentions");
    assert_eq!(page.items().len(), 2);
    assert!(page.items().iter().any(|item| item.label() == "林霄"));

    let mut query = MentionQuery::new(MentionScope::CanvasFile {
        path: canvas.clone(),
    });
    query.limit = Some(1);
    let page = handle.mention_candidates(query).await.expect("page");
    assert_eq!(page.items().len(), 1);
    let cursor = page.next().expect("cursor").clone();
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    handle
        .apply_semantic_canvas_edit(
            SemanticCanvasEdit::new(canvas.clone())
                .expected_revision(view.revision().clone())
                .with_patch(ViewPatch::AddNode {
                    index: 2,
                    node: note_node("c3", "third", 200.0, 10.0),
                }),
            CancellationToken::new(),
        )
        .await
        .expect("edit");
    let mut stale = MentionQuery::new(MentionScope::CanvasFile {
        path: canvas.clone(),
    });
    stale.cursor = Some(cursor);
    let error = handle
        .mention_candidates(stale)
        .await
        .expect_err("stale cursor");
    assert_eq!(error.code().as_str(), "app.stale_cursor");

    let mention = handle
        .resolve_mention(MentionCandidateRef::CanvasOutput {
            canvas: canvas.clone(),
            node: app::NodeId::parse("c1").expect("node id"),
            output_id: None,
        })
        .await
        .expect("resolve");
    assert_eq!(mention.data_type, "REFERENCE");
    assert_eq!(mention.value, serde_json::json!("linxiao"));
    let session = handle.open_agent_session(None).await.expect("session");
    let frozen = handle
        .agent_project_context()
        .freeze(
            session,
            app::UserMessage::new("show @c1").with_mentions(vec![mention.clone()]),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("context");
    let card = frozen
        .cards()
        .iter()
        .find(|card| card["id"] == "canvas:canvases/main/canvas.json#c1")
        .expect("mention card");
    assert_eq!(card["category"], "entity");
    let error = handle
        .resolve_mention(MentionCandidateRef::CanvasFile {
            path: canvas.clone(),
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

#[tokio::test]
async fn every_canvas_node_kind_resolves_to_a_typed_mention() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = common::empty_project_directory(&temp, "canvas-node-mentions");
    let project_directory = directory.clone();
    handle
        .create_semantic_project(NewSemanticProject::new(directory, "Node mentions"))
        .await
        .expect("create semantic project");
    let canvas = common::path("canvases/main/canvas.json");
    handle
        .write_project_file(&common::path("entities/linxiao.xml"), ENTITY_XML, None)
        .await
        .expect("write entity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let view = handle
        .open_semantic_canvas(&canvas)
        .await
        .expect("canvas view");
    let nodes = [
        canvas_node("ref", "linxiao", 0.0, 0.0),
        media_node("image", "media/photo.png", 100.0, 0.0),
        media_node("archive", "media/archive.xyz", 200.0, 0.0),
        note_node("note", "hello", 300.0, 0.0),
        note_node("empty-note", "", 400.0, 0.0),
        group_node("group", 500.0, 0.0),
        previz_node("previz", "scenes/intro/scene.json", 600.0, 0.0),
        canvas_node("stale-ref", "linxiao", 700.0, 0.0),
        placeholder_node("placeholder", MediaNodeKind::Video, 800.0, 0.0),
    ];
    let mut edit = SemanticCanvasEdit::new(canvas.clone()).expected_revision(view.revision().clone());
    for (index, node) in nodes.into_iter().enumerate() {
        edit = edit.with_patch(ViewPatch::AddNode { index, node });
    }
    handle
        .apply_semantic_canvas_edit(edit, CancellationToken::new())
        .await
        .expect("canvas edit");

    let expected = [
        ("ref", "REFERENCE", serde_json::json!("linxiao")),
        (
            "image",
            "IMAGE",
            serde_json::json!({"url": "media/photo.png", "mimeType": "image/png"}),
        ),
        (
            "archive",
            "FILE",
            serde_json::json!({"url": "media/archive.xyz", "mimeType": "application/octet-stream"}),
        ),
        ("note", "STRING", serde_json::json!("hello")),
        ("empty-note", "STRING", serde_json::json!("")),
        ("group", "NODE", serde_json::Value::Null),
        (
            "previz",
            "FILE",
            serde_json::json!({"url": "scenes/intro/scene.json", "mimeType": "application/json"}),
        ),
    ];
    for (id, data_type, value) in expected {
        let mention = handle
            .resolve_mention(MentionCandidateRef::CanvasOutput {
                canvas: canvas.clone(),
                node: app::NodeId::parse(id).expect("node id"),
                output_id: None,
            })
            .await
            .unwrap_or_else(|error| panic!("{id} did not resolve: {error:?}"));
        assert_eq!(mention.data_type, data_type, "{id}");
        assert_eq!(mention.value, value, "{id}");
    }

    let placeholder_ref = MentionCandidateRef::CanvasOutput {
        canvas: canvas.clone(),
        node: app::NodeId::parse("placeholder").expect("node id"),
        output_id: None,
    };
    let candidates = handle
        .mention_candidates(MentionQuery::new(MentionScope::CanvasFile {
            path: canvas.clone(),
        }))
        .await
        .expect("candidates");
    let placeholder = candidates
        .items()
        .iter()
        .find(|item| item.reference() == &placeholder_ref)
        .expect("placeholder media is listed");
    assert_eq!(placeholder.label(), "video");
    assert_eq!(placeholder.data_type(), Some("VIDEO"));
    assert!(!placeholder.available());
    assert!(placeholder.thumbnail().is_none());
    let error = handle
        .resolve_mention(placeholder_ref)
        .await
        .expect_err("placeholder media is unavailable");
    assert_eq!(error.code().as_str(), "app.not_found");

    let missing_ref = MentionCandidateRef::CanvasOutput {
        canvas: canvas.clone(),
        node: app::NodeId::parse("stale-ref").expect("node id"),
        output_id: None,
    };
    std::fs::remove_file(project_directory.join("entities/linxiao.xml")).expect("remove entity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh after removal");
    let missing = handle
        .mention_candidates(MentionQuery::new(MentionScope::CanvasFile {
            path: canvas.clone(),
        }))
        .await
        .expect("candidates")
        .items()
        .iter()
        .find(|item| item.reference() == &missing_ref)
        .cloned()
        .expect("unresolved reference candidate is listed");
    assert!(!missing.available());
    let error = handle
        .resolve_mention(missing_ref)
        .await
        .expect_err("unresolved reference target");
    assert_eq!(error.code().as_str(), "app.not_found");

    let error = handle
        .resolve_mention(MentionCandidateRef::CanvasOutput {
            canvas: canvas.clone(),
            node: app::NodeId::parse("ref").expect("node id"),
            output_id: Some("out".to_owned()),
        })
        .await
        .expect_err("canvas outputs are not mentionable");
    assert_eq!(error.code().as_str(), "app.node_input_missing");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn automations_populate_protocol_on_save_and_backfill_legacy_records_on_load() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = common::empty_project_directory(&temp, "automation-protocol");
    handle
        .create_semantic_project(NewSemanticProject::new(directory.clone(), "Automations"))
        .await
        .expect("create semantic project");

    let current = handle.settings().await.expect("settings");
    let providers = serde_json::json!([
        {
            "id": "claude",
            "apiUrl": "https://api.anthropic.com",
            "protocol": "anthropic-messages",
            "apiKey": "test-key",
            "models": [{
                "id": "claude-sonnet-4",
                "label": "Claude Sonnet 4",
                "contextWindow": 200000,
                "maxOutputTokens": 8192
            }]
        }
    ]);
    handle
        .update_settings(
            current.revision().clone(),
            SettingsPatch::default().with_path(
                vec!["settings".to_owned(), "customProviders".to_owned()],
                providers,
            ),
        )
        .await
        .expect("update providers");

    let saved = handle
        .update_automation(AutomationCommand::Save {
            id: None,
            revision: None,
            input: AutomationInput {
                name: "Nightly review".to_owned(),
                prompt: "Check continuity".to_owned(),
                schedule: AutomationSchedule::Interval {
                    every_seconds: 3600,
                },
                session_file: None,
                provider_id: "claude".to_owned(),
                model_id: "claude-sonnet-4".to_owned(),
                thinking_level: None,
                protocol: None,
            },
        })
        .await
        .expect("save automation");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].input.protocol, Some(Protocol::AnthropicMessages));

    let store_path = temp.path().join("data/agentAutomations.json");
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&store_path).expect("read automations"))
            .expect("parse automations");
    assert_eq!(raw[0]["task"]["protocol"], "anthropic-messages");

    app.shutdown().await.expect("shutdown");

    let mut legacy = raw;
    legacy[0]["task"]
        .as_object_mut()
        .expect("task object")
        .remove("protocol");
    std::fs::write(
        &store_path,
        serde_json::to_vec(&legacy).expect("serialize legacy"),
    )
    .expect("write legacy");

    let (mut restarted, restarted_handle) = common::start_app(&temp).await;
    restarted_handle
        .open_project(ProjectLocation::new(directory))
        .await
        .expect("reopen project");
    let loaded = restarted_handle
        .automations()
        .await
        .expect("load automations");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].input.protocol, Some(Protocol::AnthropicMessages));
    restarted.shutdown().await.expect("shutdown restarted");
}
