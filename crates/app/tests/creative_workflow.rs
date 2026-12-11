mod common;

use std::collections::BTreeMap;

use app::{NleExportFormat, ProjectLocation, WorkspacePath};
use project_model::{
    AdoptedDigestRecord, DialogueLine, InstantiatedSubgraph, MatrixAxis, MatrixShootSpec,
    RecipeEdgeTemplate, RecipeNodeTemplate, RoughCutTimeline, SpendCategory, SpendEntry,
    SubgraphRecipe, SymbolId, VoiceBinding,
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

#[tokio::test]
async fn matrix_shoot_enforces_budget_cap_and_commits_atomically_with_single_undo() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("matrix-shoot");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(directory, "Matrix Shoot"))
        .await
        .expect("create semantic project");

    let target_path = WorkspacePath::parse("nodes/shot_01.xml").expect("target path");
    let target_xml = r#"<image-gen id="shot_01" name="Matrix Target"><params provider="studio" model="image-preview" /><prompt>Rainy neon alley</prompt></image-gen>"#;
    let epoch = handle.project_epoch().expect("epoch");
    let tx = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
        target_path,
        target_xml.as_bytes().to_vec(),
        None,
    ));
    handle
        .commit_project_edit(tx, types::CancellationToken::new())
        .await
        .expect("create target node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let expensive_spec = MatrixShootSpec {
        target_node: "shot_01".into(),
        base_prompt: "Rainy neon alley".into(),
        default_cost_cents: 1_500,
        axes: vec![MatrixAxis::Seed {
            label: "Seed".into(),
            seeds: vec![101, 202],
        }],
    };
    let blocked = handle
        .dispatch_matrix_shoot(&expensive_spec, true)
        .await
        .expect_err("over per-run soft cap should be blocked");
    assert_eq!(blocked.code().as_str(), "creative.budget_exceeded");

    let affordable_spec = MatrixShootSpec {
        default_cost_cents: 150,
        ..expensive_spec
    };
    let dispatched = handle
        .dispatch_matrix_shoot(&affordable_spec, true)
        .await
        .expect("affordable matrix shoot");
    assert_eq!(dispatched.created_nodes, vec!["shot_01_m1", "shot_01_m2"]);
    assert_eq!(dispatched.total_estimated_cost_cents, 300);
    assert!(dispatched.receipt.can_undo());

    let p1 = WorkspacePath::parse("nodes/shot_01_m1.xml").expect("path1");
    let p2 = WorkspacePath::parse("nodes/shot_01_m2.xml").expect("path2");
    assert!(handle.read_project_file(&p1).await.is_ok());
    assert!(handle.read_project_file(&p2).await.is_ok());
    let matrix_xml = String::from_utf8(
        handle
            .read_project_file(&p1)
            .await
            .expect("matrix node bytes"),
    )
    .expect("matrix node utf8");
    let parsed = project_model::parse_generation_node(&matrix_xml, "rev-1");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    assert!(matrix_xml.contains("seed=\"101\""));
    assert!(matrix_xml.contains("provider=\"studio\""));
    assert!(matrix_xml.contains("model=\"image-preview\""));
    assert_eq!(matrix_xml.matches("seed=").count(), 1);
    assert_eq!(
        handle
            .load_budget_ledger()
            .expect("ledger")
            .total_spend_cents(),
        300
    );

    handle.undo_project().await.expect("undo").expect("receipt");
    assert!(handle.read_project_file(&p1).await.is_err());
    assert!(handle.read_project_file(&p2).await.is_err());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn audio_first_synthesizes_scratch_wav_and_exports_srt_safely() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("audio-first");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory.clone(),
            "Audio First",
        ))
        .await
        .expect("create semantic project");

    let lines = vec![DialogueLine {
        index: 0,
        shot_heading: "Shot 1".into(),
        speaker_id: "char_lin".into(),
        text: "Tonight we cross the bridge.".into(),
        byte_range: 0..26,
    }];
    let measured = BTreeMap::from([(0usize, 1800u64)]);
    let tracks = handle
        .synthesize_scratch_audio_tracks(&lines, &measured)
        .await
        .expect("scratch wav tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].duration_ms, 1800);
    let wav_path = directory.join(&tracks[0].relative_path);
    let wav_bytes = std::fs::read(&wav_path).expect("wav file");
    assert_eq!(&wav_bytes[0..4], b"RIFF");
    assert_eq!(&wav_bytes[8..12], b"WAVE");

    let out_dir = tempfile::tempdir().expect("srt out");
    let srt_path = out_dir.path().join("dialogue.srt");
    let written = handle
        .export_dialogue_srt_to_path(&lines, &srt_path)
        .await
        .expect("srt export");
    assert!(written > 0);
    let srt_text = std::fs::read_to_string(&srt_path).expect("srt content");
    assert!(srt_text.contains("Tonight we cross the bridge."));

    let rel_err = handle
        .export_dialogue_srt_to_path(&lines, std::path::Path::new("dialogue.srt"))
        .await
        .expect_err("relative srt path rejected");
    assert_eq!(rel_err.code().as_str(), "app.invalid_path");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn bind_entity_voice_persists_voice_element_and_supports_undo() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("voice-bind");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(app::NewSemanticProject::new(
            directory.clone(),
            "Voice Bind",
        ))
        .await
        .expect("create semantic project");

    let entity_path = WorkspacePath::parse("entities/char_lin.xml").expect("entity path");
    let entity_xml = r#"<entity id="char_lin" kind="character" name="Lin"><summary>Lead</summary><variant id="default" name="Lin"><desc /></variant></entity>"#;
    let epoch = handle.project_epoch().expect("epoch");
    let tx = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::write(
        entity_path.clone(),
        entity_xml.as_bytes().to_vec(),
        None,
    ));
    handle
        .commit_project_edit(tx, types::CancellationToken::new())
        .await
        .expect("create entity");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");

    let voice = VoiceBinding {
        provider: "elevenlabs".into(),
        voice_id: "voice_lin_01".into(),
        reference_audio: Some("assets/lin_ref.wav".into()),
        speech_rate: 1.05,
        pitch_semitones: 0.0,
        emotion_default: Some("calm".into()),
    };
    let receipt = handle
        .bind_entity_voice(&SymbolId::parse("char_lin").expect("id"), voice)
        .await
        .expect("bind voice");
    assert!(receipt.can_undo());

    let updated = String::from_utf8(
        handle
            .read_project_file(&entity_path)
            .await
            .expect("read updated entity"),
    )
    .expect("utf8");
    assert!(updated.contains("<voice"));
    assert!(updated.contains("voice_lin_01"));

    handle.undo_project().await.expect("undo").expect("receipt");
    let reverted = String::from_utf8(
        handle
            .read_project_file(&entity_path)
            .await
            .expect("read reverted entity"),
    )
    .expect("utf8");
    assert!(!reverted.contains("<voice"));

    app.shutdown().await.expect("shutdown");
}
