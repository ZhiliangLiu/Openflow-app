#![cfg(feature = "test-support")]

use app::test_support::{
    RecordingPlatformPorts, ScriptedTextProvider, ScriptedTextStep, TestAppHarness,
};
use app::{
    AgentMessage, ModelConfig, NewSemanticProject, Protocol, ProviderConfig, RunOptions,
    SaveTarget, TextProviderChange, UserMessage, WorkspacePath,
};
use providers::{FinishReason, TextEvent};
use std::sync::Arc;

#[tokio::test]
async fn harness_starts_records_ports_and_shuts_down() {
    let save = tempfile::tempdir().expect("save");
    let save_target = SaveTarget::new(save.path().join("project.zip"));
    let ports = RecordingPlatformPorts::new()
        .with_save_target(Some(save_target))
        .with_confirmation(true);
    let harness = TestAppHarness::start_with_ports(ports)
        .await
        .expect("start harness");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project");
    std::fs::create_dir_all(project.path()).expect("project dir");
    handle
        .create_semantic_project(NewSemanticProject::new(
            project.path().to_path_buf(),
            "project",
        ))
        .await
        .expect("create project");
    let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
    handle.reveal_project_entry(&canvas).await.expect("reveal");
    assert_eq!(harness.ports().revealed_paths().len(), 1);
    handle.open_url("https://example.com").await.expect("url");
    assert_eq!(harness.ports().opened_urls(), vec!["https://example.com"]);
    let selected = handle
        .select_save_file("project.zip".into())
        .await
        .expect("select save")
        .expect("target");
    assert_eq!(selected.path(), save.path().join("project.zip"));
    harness.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn reveal_registered_project_rejects_unregistered_directory() {
    let harness = TestAppHarness::start().await.expect("start harness");
    let handle = harness.handle();
    let project = tempfile::tempdir().expect("project");
    handle
        .create_semantic_project(NewSemanticProject::new(
            project.path().to_path_buf(),
            "project",
        ))
        .await
        .expect("create project");
    let registered = handle.list_projects().await.expect("projects")[0]
        .directory()
        .to_path_buf();
    let unregistered = tempfile::tempdir().expect("unregistered");

    let error = handle
        .reveal_registered_project(unregistered.path())
        .await
        .expect_err("unregistered directory is rejected");
    assert_eq!(error.code().as_str(), "app.project_not_registered");
    assert!(harness.ports().revealed_paths().is_empty());

    handle
        .reveal_registered_project(&registered)
        .await
        .expect("reveal registered project");
    assert_eq!(harness.ports().revealed_paths(), vec![registered]);
    harness.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn text_model_choices_are_accepted_by_a_send() {
    let harness = TestAppHarness::start().await.expect("start harness");
    let handle = harness.handle();
    let scripted = Arc::new(ScriptedTextProvider::new());
    scripted.push_step(ScriptedTextStep::events(vec![
        TextEvent::TextDelta {
            block_id: "block-1".to_owned(),
            text: "hello".to_owned(),
        },
        TextEvent::Finished {
            reason: FinishReason::Stop,
        },
    ]));
    harness.install_text_provider(scripted.clone());
    let provider = ProviderConfig::new(
        "local-test",
        "https://example.com/v1".parse().expect("url"),
        Protocol::OpenAiCompletions,
    )
    .with_label("Local Test")
    .with_models(vec![ModelConfig::new("test-model", "Test Model")]);
    let settings = handle.settings().await.expect("settings");
    handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config: provider,
                api_key: Some("test-key".to_owned()),
            },
        )
        .await
        .expect("provider settings");

    let project = tempfile::tempdir().expect("project");
    handle
        .create_semantic_project(NewSemanticProject::new(
            project.path().to_path_buf(),
            "project",
        ))
        .await
        .expect("create project");

    let choices = handle.text_model_choices().await.expect("choices");
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].label(), "Local Test · Test Model");
    assert_eq!(choices[0].selection().model_id, "test-model");
    assert_eq!(choices[0].selection().connection_revision.len(), 64);
    assert_eq!(
        choices[0].thinking_levels(),
        &[
            app::ThinkingLevel::Off,
            app::ThinkingLevel::Low,
            app::ThinkingLevel::Medium,
            app::ThinkingLevel::High
        ]
    );

    let session = handle.open_agent_session(None).await.expect("session");
    let request = AgentMessage::new(
        session,
        UserMessage::new("hello"),
        RunOptions::new(choices[0].selection().clone()),
    );
    let task = handle.send_agent_message(request).await.expect("send");
    let output = task.result().await.expect("result");
    assert_eq!(output.outcome(), &app::RunOutcome::Completed);
    assert_eq!(scripted.recorded_requests().len(), 1);
    harness.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn text_model_choices_skip_invalid_and_duplicate_providers() {
    let harness = TestAppHarness::start().await.expect("start harness");
    let handle = harness.handle();
    let valid = serde_json::json!({
        "id": "valid-provider",
        "label": "Valid Provider",
        "apiUrl": "https://example.com/v1",
        "protocol": "openai-completions",
        "apiKey": "test-key",
        "models": [{
            "id": "valid-model",
            "label": "Valid Model",
            "contextWindow": 64000,
            "maxOutputTokens": 2048
        }]
    });
    let invalid = serde_json::json!({
        "id": "invalid-provider",
        "label": "Invalid Provider",
        "protocol": "openai-completions",
        "models": [{"id": "invalid-model", "label": "Invalid Model"}]
    });
    let duplicate = serde_json::json!({
        "id": "valid-provider",
        "label": "Duplicate Provider",
        "apiUrl": "https://duplicate.example.com/v1",
        "protocol": "openai-completions",
        "models": [{"id": "duplicate-model", "label": "Duplicate Model"}]
    });
    let settings = handle.settings().await.expect("settings");
    handle
        .update_settings(
            settings.revision().clone(),
            app::SettingsPatch::default().with_path(
                vec!["settings".to_owned(), "customProviders".to_owned()],
                serde_json::Value::Array(vec![valid, invalid, duplicate]),
            ),
        )
        .await
        .expect("provider settings");

    let choices = handle.text_model_choices().await.expect("choices");
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].label(), "Valid Provider · Valid Model");
    assert_eq!(choices[0].selection().provider_id, "valid-provider");
    assert_eq!(choices[0].selection().model_id, "valid-model");
    harness.shutdown().await.expect("shutdown");
}
