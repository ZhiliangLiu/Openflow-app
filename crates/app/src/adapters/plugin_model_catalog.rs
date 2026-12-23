use std::sync::Weak;

use plugins::{
    CallContext, HostFuture, ModelParameterDescriptor, ModelParameterKind, ParameterValue,
    PluginError, PluginErrorCode,
};
use providers::{
    ModelConfig, ProviderConfig, ThinkingLevel, model_limits, model_reasoning_for_config,
    provider_config_from_value,
};
use serde_json::Value;

use crate::{AppHandle, Shared};

pub(crate) fn model_parameters_for_model(
    shared: &crate::runtime::Shared,
    model_id: &str,
) -> Result<Vec<plugins::ModelParameterDescriptor>, plugins::PluginError> {
    let configs = configured_provider_configs(shared);
    Ok(model_parameters_from_configs(&configs, model_id))
}

fn configured_provider_configs(shared: &Shared) -> Vec<ProviderConfig> {
    let Some(store) = &shared.settings else {
        return Vec::new();
    };
    let snapshot = store.snapshot();
    let values = snapshot
        .get("settings")
        .and_then(|settings| settings.get("customProviders"))
        .and_then(Value::as_array)
        .or_else(|| snapshot.get("customProviders").and_then(Value::as_array))
        .or_else(|| snapshot.get("providers").and_then(Value::as_array))
        .or_else(|| {
            snapshot
                .get("ai")
                .and_then(|ai| ai.get("providers"))
                .and_then(Value::as_array)
        })
        .or_else(|| {
            snapshot
                .get("stores")
                .and_then(|stores| stores.get("openflow.providers"))
                .and_then(Value::as_array)
        })
        .cloned()
        .unwrap_or_default();
    let mut configs = Vec::new();
    let mut seen = Vec::new();
    for value in &values {
        let Ok((config, _)) = provider_config_from_value(value) else {
            continue;
        };
        if seen.contains(&config.id) {
            continue;
        }
        seen.push(config.id.clone());
        configs.push(config);
    }
    configs
}

fn model_parameters_from_configs(
    configs: &[ProviderConfig],
    model_id: &str,
) -> Vec<ModelParameterDescriptor> {
    let Some((config, model)) = find_model(configs, model_id) else {
        return Vec::new();
    };
    descriptors_for_model(config, model)
}

fn find_model<'a>(
    configs: &'a [ProviderConfig],
    model_id: &str,
) -> Option<(&'a ProviderConfig, &'a ModelConfig)> {
    if let Some(found) = configs.iter().find_map(|config| {
        config
            .models
            .iter()
            .find(|model| model.id == model_id)
            .map(|model| (config, model))
    }) {
        return Some(found);
    }
    let (provider_id, model_suffix) = model_id.split_once('/')?;
    configs.iter().find_map(|config| {
        if !config.id.eq_ignore_ascii_case(provider_id) {
            return None;
        }
        config
            .models
            .iter()
            .find(|model| model.id == model_suffix)
            .map(|model| (config, model))
    })
}

fn descriptors_for_model(
    config: &ProviderConfig,
    model: &ModelConfig,
) -> Vec<ModelParameterDescriptor> {
    let mut descriptors = Vec::new();
    let reasoning = model_reasoning_for_config(config, model, config.protocol);
    if reasoning
        .levels
        .iter()
        .any(|level| *level != ThinkingLevel::Off)
    {
        let choices = reasoning
            .levels
            .iter()
            .map(|level| level.as_str().to_owned())
            .collect();
        let default = reasoning
            .levels
            .iter()
            .find(|level| **level == ThinkingLevel::Off)
            .or_else(|| reasoning.levels.first())
            .map(|level| ParameterValue::Choice(level.as_str().to_owned()));
        descriptors.push(ModelParameterDescriptor {
            id: "thinking".to_owned(),
            kind: ModelParameterKind::Choice,
            choices,
            minimum: None,
            maximum: None,
            default,
            description_key: "plugins.model_param.thinking".to_owned(),
        });
    }
    let limits = model_limits(&config.id, model);
    if limits.max_output_tokens > 0 {
        let max_tokens = limits.max_output_tokens;
        descriptors.push(ModelParameterDescriptor {
            id: "max_output_tokens".to_owned(),
            kind: ModelParameterKind::Integer,
            choices: Vec::new(),
            minimum: Some(1.0),
            maximum: Some(max_tokens as f64),
            default: Some(ParameterValue::Integer(
                max_tokens.min(i64::MAX as u64) as i64,
            )),
            description_key: "plugins.model_param.max_output_tokens".to_owned(),
        });
    }
    descriptors
}

pub(crate) struct AppModelCatalogPort {
    handle: Weak<Shared>,
}

impl AppModelCatalogPort {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

impl plugins::ModelCatalogPort for AppModelCatalogPort {
    fn model_parameters(
        &self,
        call: &CallContext,
        model_id: &str,
    ) -> HostFuture<'_, Vec<ModelParameterDescriptor>> {
        let handle = self.handle.upgrade();
        let call = call.clone();
        let model_id = model_id.to_owned();
        Box::pin(async move {
            call.check()?;
            let handle = handle
                .map(AppHandle)
                .ok_or_else(|| PluginError::new(PluginErrorCode::StaleHandle))?;
            let parameters = model_parameters_for_model(handle.0.as_ref(), &model_id)?;
            call.check()?;
            Ok(parameters)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use providers::{Protocol, ReasoningEfforts};
    use url::Url;

    fn provider(id: &str, models: Vec<ModelConfig>) -> ProviderConfig {
        ProviderConfig::new(
            id,
            Url::parse("https://example.com/v1").expect("url"),
            Protocol::OpenAiCompletions,
        )
        .with_models(models)
    }

    #[test]
    fn resolves_exact_model_and_provider_model_suffix() {
        let configs = vec![provider(
            "acme",
            vec![ModelConfig::new("acme-chat", "Acme Chat")],
        )];
        let exact = model_parameters_from_configs(&configs, "acme-chat");
        assert!(exact.iter().any(|descriptor| descriptor.id == "max_output_tokens"));
        let prefixed = model_parameters_from_configs(&configs, "acme/acme-chat");
        assert_eq!(prefixed, exact);
        assert!(model_parameters_from_configs(&configs, "missing-model").is_empty());
    }

    #[test]
    fn exposes_thinking_choices_and_max_output_tokens() {
        let config = provider("acme", Vec::new());
        let model = ModelConfig::new("test-model", "Test")
            .with_output_limits(None, Some(4096))
            .with_reasoning_efforts(ReasoningEfforts::explicit(BTreeMap::from([
                (ThinkingLevel::Off, None),
                (ThinkingLevel::High, Some("high".to_owned())),
            ])));
        let parameters = descriptors_for_model(&config, &model);
        let thinking = parameters
            .iter()
            .find(|descriptor| descriptor.id == "thinking")
            .expect("thinking parameter");
        assert_eq!(thinking.kind, ModelParameterKind::Choice);
        assert_eq!(
            thinking.choices,
            vec!["off".to_owned(), "high".to_owned()]
        );
        assert_eq!(
            thinking.default,
            Some(ParameterValue::Choice("off".to_owned()))
        );
        assert_eq!(thinking.description_key, "plugins.model_param.thinking");
        let max_tokens = parameters
            .iter()
            .find(|descriptor| descriptor.id == "max_output_tokens")
            .expect("max output parameter");
        assert_eq!(max_tokens.kind, ModelParameterKind::Integer);
        assert!(max_tokens.choices.is_empty());
        assert_eq!(max_tokens.minimum, Some(1.0));
        assert_eq!(max_tokens.maximum, Some(4096.0));
        assert_eq!(max_tokens.default, Some(ParameterValue::Integer(4096)));
        assert_eq!(
            max_tokens.description_key,
            "plugins.model_param.max_output_tokens"
        );
    }

    #[test]
    fn deepseek_flash_exposes_the_low_choice_and_pro_does_not() {
        let config = provider("deepseek", Vec::new());
        for (model_id, has_low) in [
            ("deepseek-v4.1-flash", true),
            ("deepseek-flash", true),
            ("deepseek-v4-pro", false),
        ] {
            let model = ModelConfig::new(model_id, "DeepSeek");
            let parameters = descriptors_for_model(&config, &model);
            let thinking = parameters
                .iter()
                .find(|descriptor| descriptor.id == "thinking")
                .expect("thinking parameter");
            assert_eq!(
                thinking.choices.iter().any(|choice| choice == "low"),
                has_low,
                "{model_id}"
            );
        }
    }

    #[test]
    fn custom_provider_on_an_official_host_keeps_its_thinking_choices() {
        let config = ProviderConfig::new(
            "custom-ds",
            Url::parse("https://api.deepseek.com/v1").unwrap(),
            Protocol::OpenAiCompletions,
        );
        for (model_id, expected) in [
            ("deepseek-v4.1-flash", vec!["off", "low", "high", "max"]),
            ("deepseek-v4-pro", vec!["off", "high", "max"]),
        ] {
            let parameters =
                descriptors_for_model(&config, &ModelConfig::new(model_id, "DeepSeek"));
            let thinking = parameters
                .iter()
                .find(|descriptor| descriptor.id == "thinking")
                .expect("thinking parameter");
            assert_eq!(thinking.choices, expected, "{model_id}");
        }
    }

    #[test]
    fn omits_thinking_when_reasoning_is_disabled() {
        let config = provider("acme", Vec::new());
        let model = ModelConfig::new("deepseek-v4.1-flash", "DeepSeek")
            .with_reasoning_efforts(ReasoningEfforts::Disabled);
        let parameters = descriptors_for_model(&config, &model);
        assert!(parameters
            .iter()
            .all(|descriptor| descriptor.id != "thinking"));
        assert!(parameters
            .iter()
            .any(|descriptor| descriptor.id == "max_output_tokens"));
    }
}
