use std::collections::BTreeMap;
use std::sync::Arc;

use project_model::{
    AdoptedDigestRecord, CanvasSelectionPrompt, CreativeDefaults, FileDelta, FreshnessInput,
    NodeCompileState, OutputVerification, RoughCutTimeline, SemanticSnapshot, SemanticUpdate,
    ShotSourceKind, SourceFile, StalenessCause, SymbolId, SymbolScope, build_entity_contact_sheet,
    content_digest_hex, explain_staleness, parse_entity, parse_source, parse_source_in_scope, plan_run,
    summarize_cascade_impact, update_snapshot,
};

fn source(path: &str, text: &str) -> SourceFile {
    SourceFile::new(
        path.to_owned(),
        "rev-1".to_owned(),
        Arc::from(text.as_bytes()),
    )
}

fn file_delta(path: &str, text: &str) -> FileDelta {
    parse_source_in_scope(source(path, text), None, SymbolScope::Global)
}

fn symbol(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("valid symbol")
}

fn project() -> SemanticSnapshot {
    let entity = r#"<entity id="char_lin" kind="character" name="林霄">
  <voice provider="minimax" voice-id="lin_calm" speech-rate="1.05" pitch-semitones="-1.5" />
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="front" src="media/imports/lin.png" name="正面照" />
  </variant>
</entity>
"#;
    let locked = r#"<image-gen id="shot_01" name="定场" locked="true">
  <params provider="studio" model="image-preview" />
  <prompt>@{char_lin} 站在雨夜街头。</prompt>
</image-gen>
"#;
    let middle = r#"<image-gen id="shot_02" name="特写">
  <params provider="studio" model="image-preview" />
  <prompt>@{char_lin} 的面部特写。</prompt>
</image-gen>
"#;
    let final_shot = r#"<video-gen id="shot_03" name="抬眸">
  <params provider="studio" model="video-preview" duration="4" />
  <inputs>
    <ref role="first-frame" target="shot_01" />
    <ref role="reference-image" target="shot_02" />
  </inputs>
  <prompt>承接 @{shot_02}，镜头缓慢推近。</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_defaults(CreativeDefaults::default())
        .with_file(file_delta("entities/char_lin.xml", entity))
        .with_file(file_delta("canvases/main/nodes/shot_01.xml", locked))
        .with_file(file_delta("canvases/main/nodes/shot_02.xml", middle))
        .with_file(file_delta("canvases/main/nodes/shot_03.xml", final_shot))
        .with_file(file_delta(
            "canvases/main/results/shot_01.json",
            r#"{"version":2,"node":"shot_01","src":"media/outputs/shot_01.png"}"#,
        ))
        .with_file(file_delta(
            "canvases/main/results/shot_02.json",
            r#"{"version":2,"node":"shot_02","src":"media/outputs/shot_02.png"}"#,
        ));
    update_snapshot(None, update)
}

#[test]
fn entity_voice_binding_round_trips_through_entity_xml() {
    let entity = r#"<entity id="char_lin" kind="character" name="林霄">
  <voice provider="minimax" voice-id="lin_calm" speech-rate="1.05" pitch-semitones="-1.5" emotion-default="calm" />
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
  </variant>
</entity>
"#;
    let parsed = parse_entity(entity, "rev-1");
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    let entity = parsed.value().expect("entity");
    let voice = entity.voice().expect("voice binding");
    assert_eq!(voice.provider, "minimax");
    assert_eq!(voice.voice_id, "lin_calm");

    let rendered = entity.to_xml();
    let reparsed = parse_entity(&rendered, "rev-2");
    assert!(
        reparsed.diagnostics().is_empty(),
        "{:?}",
        reparsed.diagnostics()
    );
    assert_eq!(
        reparsed
            .value()
            .and_then(|entity| entity.voice())
            .map(|voice| voice.voice_id.as_str()),
        Some("lin_calm")
    );
}

#[test]
fn rough_cut_classifies_node_media_by_media_type() {
    let update = SemanticUpdate::new()
        .with_file(file_delta(
            "canvases/main/nodes/shot_video.xml",
            r#"<image-gen id="shot_video" name="视频镜头">
  <params provider="studio" model="image-preview" />
  <prompt>雨夜街头</prompt>
</image-gen>
"#,
        ))
        .with_file(file_delta(
            "canvases/main/results/shot_video.json",
            r#"{"version":2,"node":"shot_video","src":"media/outputs/shot_video.mp4"}"#,
        ))
        .with_file(file_delta(
            "canvases/main/nodes/shot_image.xml",
            r#"<image-gen id="shot_image" name="关键帧">
  <params provider="studio" model="image-preview" />
  <prompt>雨夜街头</prompt>
</image-gen>
"#,
        ))
        .with_file(file_delta(
            "canvases/main/results/shot_image.json",
            r#"{"version":2,"node":"shot_image","src":"media/outputs/shot_image.png"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    let timeline = RoughCutTimeline::project(
        "Media Types",
        &snapshot,
        &[symbol("shot_video"), symbol("shot_image")],
        &BTreeMap::new(),
        2000,
    );

    assert_eq!(timeline.shots[0].source_kind, ShotSourceKind::AdoptedVideo);
    assert_eq!(
        timeline.shots[0].visual_path.as_deref(),
        Some("media/outputs/shot_video.mp4")
    );
    assert_eq!(
        timeline.shots[1].source_kind,
        ShotSourceKind::AnimaticKeyframe
    );
}

#[test]
fn staleness_cascade_and_contact_sheet_use_dependencies_and_locks() {
    let snapshot = project();
    let locked = symbol("shot_01");
    let middle = symbol("shot_02");
    let final_shot = symbol("shot_03");

    assert!(snapshot.diagnostics("entities/char_lin.xml").is_empty());
    assert!(snapshot.diagnostics("canvases/main/nodes/shot_03.xml").is_empty());

    let snapshot = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_freshness_input(
            FreshnessInput::new(
                middle.clone(),
                NodeCompileState::unbound("stale-run"),
                OutputVerification::Mismatched,
            )
            .with_run_fingerprint("stale-run"),
        ),
    );

    let missing = explain_staleness(&snapshot, &final_shot, None).expect("explanation");
    assert_eq!(missing.freshness, "missing_output");
    assert_eq!(missing.affected_downstream_count, 0);

    let previous = BTreeMap::from([(
        "shot_02".to_string(),
        AdoptedDigestRecord {
            prompt_digest: Some(content_digest_hex("old prompt")),
            params_digest: Some(content_digest_hex("old params")),
            upstream_revisions: BTreeMap::from([("char_lin".to_string(), "rev-old".to_string())]),
            media_digests: BTreeMap::new(),
            consumed_references: Vec::new(),
        },
    )]);
    let explanation =
        explain_staleness(&snapshot, &middle, previous.get("shot_02")).expect("explanation");
    assert_eq!(explanation.freshness, "stale");
    assert!(!explanation.locked);
    assert!(
        explanation
            .causes
            .iter()
            .any(|cause| matches!(cause, StalenessCause::PromptChanged { .. }))
    );
    assert!(explanation.causes.iter().any(|cause| matches!(
        cause,
        StalenessCause::UpstreamSymbolChanged { symbol, .. } if symbol == "char_lin"
    )));

    let costs = BTreeMap::from([
        ("shot_01".to_string(), 30u64),
        ("shot_02".to_string(), 40u64),
        ("shot_03".to_string(), 50u64),
    ]);
    let (plan, summary) = summarize_cascade_impact(
        &snapshot,
        std::slice::from_ref(&final_shot),
        &costs,
        &previous,
    )
    .expect("cascade plan");
    assert_eq!(summary.will_run.len(), 2);
    assert!(summary.will_run.contains(&"shot_02".to_string()));
    assert!(summary.will_run.contains(&"shot_03".to_string()));
    assert_eq!(summary.protected_locked, vec!["shot_01".to_string()]);
    assert_eq!(summary.estimated_run_cost_cents, 90);
    assert_eq!(summary.estimated_saved_by_locks_cents, 30);
    assert!(plan.node_count() >= 2);
    assert!(
        summary
            .explanations
            .iter()
            .any(|entry| entry.node == "shot_01" && entry.locked)
    );

    let sheet = build_entity_contact_sheet(
        &snapshot,
        &symbol("char_lin"),
        &BTreeMap::from([(
            "shot_02".to_string(),
            "media/outputs/adopted.png".to_string(),
        )]),
    );
    assert_eq!(sheet.entity_name, "林霄");
    assert_eq!(
        sheet
            .entries
            .iter()
            .map(|entry| entry.node_id.as_str())
            .collect::<Vec<_>>(),
        vec!["shot_01", "shot_02", "shot_03"]
    );
    assert!(sheet.entries[0].locked);
    assert_eq!(
        sheet.entries[1].adopted_media_path.as_deref(),
        Some("media/outputs/adopted.png")
    );

    let plan = plan_run(&snapshot, std::slice::from_ref(&final_shot)).expect("run plan");
    assert!(plan.skipped().iter().any(|skipped| {
        skipped.node() == &locked && skipped.reason() == project_model::SkipReason::Locked
    }));

    let compiled = CanvasSelectionPrompt {
        selected_nodes: vec!["shot_01".into(), "shot_02".into()],
        instruction: "Unify the lighting".into(),
        respect_locked_nodes: true,
    }
    .compile_agent_prompt(&snapshot)
    .expect("compiled prompt");
    assert!(compiled.contains("Target nodes:\n- @{shot_02}"));
    assert!(compiled.contains("Protected locked nodes (do NOT modify):\n- @{shot_01}"));
    assert!(!compiled.contains("Target nodes:\n- @{shot_01}"));
}
