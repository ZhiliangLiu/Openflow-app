mod common;

use app::{
    CanvasNode, CanvasNodeData, MentionCandidateRef, MentionQuery, MentionScope,
    NewSemanticProject, NoteContent, Point, ReferenceView, SemanticCanvasEdit, ViewPatch,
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

#[tokio::test]
async fn mention_queries_use_the_semantic_canvas_and_project_sessions() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = common::empty_project_directory(&temp, "semantic-mentions");
    handle
        .create_semantic_project(NewSemanticProject::new(directory, "Mentions"))
        .await
        .expect("create semantic project");
    let canvas = common::path("canvases/main.json");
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
    assert_eq!(mention.data_type, "entity");
    assert_eq!(mention.value, serde_json::json!("linxiao"));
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
