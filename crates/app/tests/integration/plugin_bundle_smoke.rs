#![cfg(feature = "test-support")]

use crate::common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use app::{
    AppError, AppHandle, CancellationToken, CreativeDefaults, InstalledPlugin, MediaProviderChange,
    MediaProviderSettings, MediaProviderSource, NewSemanticProject, PluginInstallRequest,
    SemanticModelParameterType, SymbolId, WorkspacePath,
};
use serde_json::{Map, Value};

const BUNDLE_ENV: &str = "OPENFLOW_SMOKE_OFPLUGIN";
const PLUGIN: &str = "toonflow.media-providers";
const COLAB_ORIGIN: &str = "http://127.0.0.1:8295";
const PROVIDERS: [&str; 5] = ["ark", "colab", "google", "minimax", "openrouter"];

fn colab_settings() -> Map<String, Value> {
    serde_json::json!({ "baseUrl": COLAB_ORIGIN })
        .as_object()
        .cloned()
        .expect("settings object")
}

async fn install_bundle(handle: &AppHandle, temp: &tempfile::TempDir) -> InstalledPlugin {
    let source = PathBuf::from(
        std::env::var_os(BUNDLE_ENV).expect("set OPENFLOW_SMOKE_OFPLUGIN to the bundle path"),
    );
    let path = temp.path().join("bundle.ofplugin");
    std::fs::copy(&source, &path).expect("bundle copy");
    let inspection = handle
        .inspect_plugin_package(path, "en".to_owned(), CancellationToken::new())
        .await
        .expect("bundle inspection");
    assert_eq!(inspection.plugin().as_str(), PLUGIN);
    assert_eq!(inspection.world(), "media-provider-plugin");
    assert_eq!(inspection.wit_version(), "1.2.0");
    assert!(
        inspection
            .permissions()
            .iter()
            .any(|permission| permission == "loopback")
    );
    handle
        .confirm_plugin_install(
            PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions(),
            CancellationToken::new(),
        )
        .await
        .expect("bundle installation")
}

async fn select_provider(handle: &AppHandle, installed: &InstalledPlugin, provider: &str) {
    let settings = handle.media_provider_settings().await.expect("settings");
    handle
        .apply_media_provider_settings(
            settings.revision().clone(),
            MediaProviderChange::SelectPlugin {
                provider: provider.to_owned(),
                plugin: installed.plugin().clone(),
                package_digest: installed.digest().to_hex(),
            },
        )
        .await
        .expect("provider selection");
}

async fn configure_provider(
    handle: &AppHandle,
    provider: &str,
    settings: Map<String, Value>,
    api_key: &str,
    confirm_loopback: bool,
) -> Result<MediaProviderSettings, AppError> {
    let current = handle.media_provider_settings().await.expect("settings");
    handle
        .apply_media_provider_settings(
            current.revision().clone(),
            MediaProviderChange::Configure {
                provider: provider.to_owned(),
                settings,
                api_key: Some(api_key.to_owned()),
                confirm_loopback,
            },
        )
        .await
}

fn model_ids(entry: &app::MediaProviderEntry) -> BTreeSet<&str> {
    entry
        .descriptor()
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect()
}

async fn google_tts_schema(handle: &AppHandle, temp: &tempfile::TempDir) -> app::SemanticModelSchema {
    let directory = temp.path().join("project");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory, "bundle-smoke")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("semantic project");
    let node = r#"<audio-gen id="voice" name="Voice">
  <params provider="google" model="gemini-3.8-flash-tts" mode="tts" />
  <prompt>Speak this.</prompt>
</audio-gen>
"#;
    let path = WorkspacePath::parse("nodes/voice.xml").expect("node path");
    handle
        .write_project_file(&path, node, None)
        .await
        .expect("write node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let node = SymbolId::parse("voice").expect("voice symbol");
    handle
        .semantic_model_schema(node)
        .await
        .expect("model schema")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn real_bundle_smoke_loads_and_binds_every_contribution() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;

    let installed = install_bundle(&handle, &temp).await;
    assert_eq!(installed.version().to_string(), "1.1.0");
    assert!(installed.enabled());

    let choices = handle
        .plugin_media_provider_choices()
        .await
        .expect("provider choices");
    let choice_ids = choices
        .iter()
        .map(|choice| choice.provider_id().to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        choice_ids,
        PROVIDERS.map(str::to_owned).into_iter().collect()
    );
    for choice in &choices {
        assert!(
            !choice.models().is_empty(),
            "{} exposes no models",
            choice.provider_id()
        );
        assert!(!choice.label().is_empty());
    }

    for provider in PROVIDERS {
        select_provider(&handle, &installed, provider).await;
    }
    let rejected = configure_provider(
        &handle,
        "colab",
        colab_settings(),
        "colab-smoke-key",
        false,
    )
    .await
    .expect_err("colab requires the loopback confirmation");
    assert_eq!(
        rejected.code().as_str(),
        "providers.loopback_confirmation_required"
    );
    configure_provider(
        &handle,
        "colab",
        colab_settings(),
        "colab-smoke-key",
        true,
    )
    .await
    .expect("colab configured");
    for provider in ["openrouter", "minimax", "ark", "google"] {
        configure_provider(
            &handle,
            provider,
            Map::new(),
            &format!("{provider}-smoke-key"),
            false,
        )
        .await
        .expect("provider configured");
    }

    let settings = handle
        .media_provider_settings()
        .await
        .expect("media provider settings");
    assert_eq!(settings.providers().len(), PROVIDERS.len());
    let mut seen = BTreeSet::new();
    for entry in settings.providers() {
        let provider = entry.descriptor().id.as_str();
        let models = model_ids(entry);
        seen.insert(provider.to_owned());
        assert!(!models.is_empty(), "{provider} exposes no models");
        assert!(
            entry.is_ready(),
            "{provider} is not ready: {:?}",
            entry.missing_fields()
        );
        assert!(entry.has_api_key(), "{provider} has no stored key");
        assert!(matches!(
            entry.source(),
            MediaProviderSource::Plugin { .. }
        ));
        match provider {
            "colab" => {
                assert_eq!(entry.descriptor().auth_scheme.as_deref(), Some("Bearer"));
                assert!(entry.descriptor().requires_loopback_confirmation);
                assert_eq!(
                    entry.settings().get("baseUrl").and_then(Value::as_str),
                    Some(COLAB_ORIGIN)
                );
                assert_eq!(
                    entry.settings().get("loopbackOrigin").and_then(Value::as_str),
                    Some(COLAB_ORIGIN)
                );
                assert!(models.contains("qwen-image-2.1-nsfw"));
                assert!(models.contains("minimax-h3-r2v"));
            }
            "openrouter" => {
                assert_eq!(entry.descriptor().auth_scheme.as_deref(), Some("Bearer"));
                assert!(models.contains("qwen/qwen-image-3"));
            }
            "minimax" => {
                assert_eq!(entry.descriptor().auth_scheme.as_deref(), Some("Bearer"));
                assert!(models.contains("MiniMax-H3"));
            }
            "ark" => {
                assert_eq!(entry.descriptor().auth_scheme.as_deref(), Some("Bearer"));
                assert!(models.contains("doubao-seedance-2-5-260628"));
            }
            "google" => {
                assert_eq!(entry.descriptor().auth_scheme, None);
                assert!(models.contains("gemini-omni-1.2-flash"));
                assert!(models.contains("gemini-3.8-flash-tts"));
            }
            other => panic!("unexpected provider {other}"),
        }
    }
    assert_eq!(seen, PROVIDERS.map(str::to_owned).into_iter().collect());

    let schema = google_tts_schema(&handle, &temp).await;
    assert_eq!(schema.provider(), "google");
    assert_eq!(schema.model(), "gemini-3.8-flash-tts");
    let format = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "format")
        .expect("format parameter");
    assert_eq!(
        format.value_type(),
        SemanticModelParameterType::Enumeration
    );
    assert!(
        format
            .allowed_values()
            .iter()
            .any(|value| value == "mp3"),
        "TTS format does not allow mp3: {:?}",
        format.allowed_values()
    );

    app.shutdown().await.expect("shutdown");
}
