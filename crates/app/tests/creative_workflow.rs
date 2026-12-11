mod common;

use std::collections::BTreeMap;

use app::{NleExportFormat, ProjectLocation, WorkspacePath};
use project_model::{
    AdoptedDigestRecord, InstantiatedSubgraph, RecipeEdgeTemplate, RecipeNodeTemplate,
    RoughCutTimeline, SpendCategory, SpendEntry, SubgraphRecipe, SymbolId,
};

#[tokio::test]
async fn creative_studio_state_persists_to_the_project_local_state_file() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("studio-state");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory.clone(),
            "Studio State",
        ))
        .await
        .expect("create semantic project");

    handle
        .record_budget_spend(SpendEntry {
            node_id: "shot_01".into(),
            take_id: "take-1".into(),
            category: SpendCategory::Video,
            cost_cents: 240,
            adopted: false,
        })
        .await
        .expect("budget spend");
    handle
        .save_adopted_digest(
            "shot_01".into(),
            AdoptedDigestRecord {
                prompt_digest: Some("prompt".into()),
                params_digest: Some("params".into()),
                upstream_revisions: BTreeMap::from([("char_lin".into(), "rev-3".into())]),
                media_digests: BTreeMap::new(),
            },
        )
        .await
        .expect("adopted digest");
    handle
        .save_subgraph_recipe(recipe())
        .await
        .expect("recipe saved");

    let state_text =
        std::fs::read_to_string(directory.join(".openflow/state.json")).expect("state file");
    let state: serde_json::Value = serde_json::from_str(&state_text).expect("state json");
    assert_eq!(
        state["creative_studio"]["budget_ledger"]["entries"][0]["cost_cents"],
        serde_json::json!(240)
    );
    assert_eq!(
        state["creative_studio"]["adopted_digests"]["shot_01"]["prompt_digest"],
        serde_json::json!("prompt")
    );
    assert_eq!(
        state["creative_studio"]["recipes"][0]["id"],
        serde_json::json!("cine_still")
    );

    let local = handle.local_project_state().expect("local state");
    assert_eq!(local.budget_ledger().total_spend_cents(), 240);
    assert_eq!(
        local
            .adopted_digests()
            .get("shot_01")
            .and_then(|record| record.prompt_digest.as_deref()),
        Some("prompt")
    );
    assert_eq!(local.subgraph_recipes(), vec![recipe()]);

    handle
        .open_project(ProjectLocation::new(directory))
        .await
        .expect("reopen project");
    let reopened = handle.local_project_state().expect("reopened state");
    assert_eq!(reopened.budget_ledger().total_spend_cents(), 240);
    assert_eq!(
        reopened
            .adopted_digests()
            .get("shot_01")
            .and_then(|record| record.params_digest.as_deref()),
        Some("params")
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn instantiated_recipe_commits_atomically_and_undoes_in_one_step() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("recipe-commit");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Recipe Commit"))
        .await
        .expect("create semantic project");

    let instantiated = instantiate_recipe();
    let receipt = handle
        .commit_instantiated_recipe(&instantiated)
        .await
        .expect("recipe commit");
    assert!(receipt.can_undo());
    assert_eq!(receipt.paths().len(), 2);

    for node in &instantiated.nodes {
        let path = WorkspacePath::parse(&node.relative_path).expect("path");
        let content = handle.read_project_file(&path).await.expect("node file");
        assert_eq!(String::from_utf8(content).expect("utf8"), node.xml_content);
    }

    let undo = handle.undo_project().await.expect("undo").expect("receipt");
    assert!(undo.can_redo());
    for node in &instantiated.nodes {
        let path = WorkspacePath::parse(&node.relative_path).expect("path");
        assert!(handle.read_project_file(&path).await.is_err());
    }

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rough_cut_export_writes_through_the_workspace_root() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let timeline = RoughCutTimeline::project(
        "Export Cut",
        &project_model::SemanticSnapshot::empty(),
        &[SymbolId::parse("shot_01").expect("node")],
        &BTreeMap::new(),
        3000,
    );
    let output_directory = tempfile::tempdir().expect("output");
    let output = output_directory.path().join("rough-cut.otio");
    let written = handle
        .export_rough_cut_to_path(&timeline, NleExportFormat::Otio, &output)
        .await
        .expect("rough cut export");
    assert!(written > 0);
    let content = std::fs::read_to_string(&output).expect("exported file");
    assert!(content.contains("\"OTIO_SCHEMA\": \"Timeline.1\""));

    let relative = std::path::Path::new("rough-cut.otio");
    let error = handle
        .export_rough_cut_to_path(&timeline, NleExportFormat::Otio, relative)
        .await
        .expect_err("relative export path");
    assert_eq!(error.code().as_str(), "app.invalid_path");

    app.shutdown().await.expect("shutdown");
}

fn recipe() -> SubgraphRecipe {
    SubgraphRecipe {
        id: "cine_still".into(),
        name: "Cine Still".into(),
        description: "Keyframe followed by a short video".into(),
        params: Vec::new(),
        nodes: vec![
            RecipeNodeTemplate {
                slot_id: "keyframe".into(),
                display_name: "Keyframe".into(),
                kind: "image-gen".into(),
                provider: Some("studio".into()),
                model: Some("image-preview".into()),
                prompt_template: "Rainy street establishing shot".into(),
                params: BTreeMap::new(),
                offset_x: 0.0,
                offset_y: 0.0,
            },
            RecipeNodeTemplate {
                slot_id: "video".into(),
                display_name: "Video".into(),
                kind: "video-gen".into(),
                provider: Some("studio".into()),
                model: Some("video-preview".into()),
                prompt_template: "Animate the keyframe".into(),
                params: BTreeMap::new(),
                offset_x: 360.0,
                offset_y: 0.0,
            },
        ],
        edges: vec![RecipeEdgeTemplate {
            from_slot: "keyframe".into(),
            from_selector: None,
            to_slot: "video".into(),
            role: "first-frame".into(),
        }],
    }
}

fn instantiate_recipe() -> InstantiatedSubgraph {
    recipe()
        .instantiate("ep01", &BTreeMap::new(), 0.0, 0.0)
        .expect("instantiate")
}
