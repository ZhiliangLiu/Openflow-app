use crate::common;

use app::{
    CostReminder, MediaProviderChange, ModelConfig, Protocol, ProviderConfig, SettingsPatch,
    TextProviderChange,
};
use serde_json::Value;

fn provider(id: &str) -> ProviderConfig {
    ProviderConfig::new(
        id,
        "https://example.com/v1".parse().expect("url"),
        Protocol::OpenAiCompletions,
    )
    .with_label(id)
    .with_models(vec![ModelConfig::new("model-a", "Model A")])
}

#[tokio::test]
async fn text_provider_settings_preserve_fields_and_reject_invalid_config() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let settings = handle.settings().await.expect("settings");
    handle
        .update_settings(
            settings.revision().clone(),
            SettingsPatch::default().with_path(
                vec!["settings".into(), "ui".into(), "theme".into()],
                Value::String("dark".into()),
            ),
        )
        .await
        .expect("sibling settings");
    let settings = handle.settings().await.expect("settings");
    let applied = handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config: provider("openai"),
                api_key: Some("secret".into()),
            },
        )
        .await
        .expect("upsert");
    assert_eq!(applied.providers().len(), 1);
    assert!(applied.providers()[0].has_api_key());
    let value = handle.settings().await.expect("settings");
    let settings_value = value
        .value("settings")
        .and_then(Value::as_object)
        .expect("settings");
    assert_eq!(settings_value["ui"]["theme"], "dark");
    assert_eq!(settings_value["customProviders"][0]["id"], "openai");
    assert!(settings_value["customProviders"][0].get("apiKey").is_none());
    assert_eq!(
        settings_value["customProviders"][0]["apiKeyRef"],
        "keyring:v1:text-provider:openai"
    );

    let settings = handle.settings().await.expect("settings");
    let replaced = handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config: provider("openai"),
                api_key: None,
            },
        )
        .await
        .expect("replace preserves key");
    assert!(replaced.providers()[0].has_api_key());

    let settings = handle.settings().await.expect("settings");
    let cleared = handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config: provider("openai"),
                api_key: Some(String::new()),
            },
        )
        .await
        .expect("clear key");
    assert!(!cleared.providers()[0].has_api_key());

    let settings = handle.settings().await.expect("settings");
    let mut invalid = provider("bad id");
    invalid.api_url = "https://example.com/v1?key=value".parse().expect("url");
    let error = handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config: invalid,
                api_key: None,
            },
        )
        .await
        .expect_err("invalid provider");
    assert_eq!(error.code().as_str(), "providers.invalid_config");

    let settings = handle.settings().await.expect("settings");
    let error = handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Upsert {
                config: provider("OpenAI"),
                api_key: None,
            },
        )
        .await
        .expect_err("case duplicate");
    assert_eq!(error.code().as_str(), "providers.invalid_config");

    let settings = handle.settings().await.expect("settings");
    let removed = handle
        .apply_text_provider_settings(
            settings.revision().clone(),
            TextProviderChange::Remove {
                provider: "openai".into(),
            },
        )
        .await
        .expect("remove");
    assert!(removed.providers().is_empty());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn text_provider_save_retries_after_unrelated_settings_change() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let settings = handle.settings().await.expect("settings");
    let stale = settings.revision().clone();
    handle
        .update_settings(
            settings.revision().clone(),
            SettingsPatch::default().with_path(
                vec!["settings".into(), "ui".into(), "theme".into()],
                Value::String("dark".into()),
            ),
        )
        .await
        .expect("unrelated settings change");
    let applied = handle
        .apply_text_provider_settings(
            stale,
            TextProviderChange::Upsert {
                config: provider("openai"),
                api_key: Some("secret".into()),
            },
        )
        .await
        .expect("save after stale revision");
    assert_eq!(applied.providers().len(), 1);
    assert!(applied.providers()[0].has_api_key());
    let value = handle.settings().await.expect("settings");
    let settings_value = value
        .value("settings")
        .and_then(Value::as_object)
        .expect("settings");
    assert_eq!(settings_value["ui"]["theme"], "dark");
    assert_eq!(settings_value["customProviders"][0]["id"], "openai");
    assert_eq!(
        settings_value["customProviders"][0]["apiKeyRef"],
        "keyring:v1:text-provider:openai"
    );
    assert!(settings_value["customProviders"][0].get("apiKey").is_none());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn media_provider_save_retries_after_unrelated_settings_change() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let media = handle
        .media_provider_settings()
        .await
        .expect("media settings");
    let stale = media.revision().clone();
    let settings = handle.settings().await.expect("settings");
    handle
        .update_settings(
            settings.revision().clone(),
            SettingsPatch::default().with_path(
                vec!["settings".into(), "ui".into(), "theme".into()],
                Value::String("dark".into()),
            ),
        )
        .await
        .expect("unrelated settings change");
    let applied = handle
        .apply_media_provider_settings(
            stale,
            MediaProviderChange::SetCostReminder {
                provider: "test-provider".to_owned(),
                reminder: CostReminder::new(true, 1.0),
            },
        )
        .await
        .expect("save after stale revision");
    let value = handle.settings().await.expect("settings");
    assert_eq!(applied.revision(), value.revision());
    let settings_value = value
        .value("settings")
        .and_then(Value::as_object)
        .expect("settings");
    assert_eq!(settings_value["ui"]["theme"], "dark");
    assert_eq!(
        settings_value["mediaCostReminders"]["test-provider"]["remindersEnabled"],
        true
    );
    assert_eq!(
        settings_value["mediaCostReminders"]["test-provider"]["reminderAmount"],
        1.0
    );
    app.shutdown().await.expect("shutdown");
}
