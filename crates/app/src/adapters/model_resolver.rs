#![allow(dead_code, reason = "host ports are wired by the app assembly")]

use agent::{AgentError, ModelResolveRequest, ModelResolver, ModelSelection};
use providers::{
    ProviderConfig, ProviderError, ThinkingLevel, model_limits, model_reasoning,
    provider_config_from_value,
};
use serde_json::Value;
use types::CancellationToken;

use crate::PortFuture;
use crate::adapters::attachment_store::sha256_hex;

struct ResolvedProvider {
    config: ProviderConfig,
    connection_revision: String,
}

pub(crate) struct SettingsModelResolver {
    providers: Vec<ResolvedProvider>,
}

impl SettingsModelResolver {
    pub(crate) fn from_settings(values: &[Value]) -> Result<Self, AgentError> {
        let mut providers = Vec::new();
        for value in values {
            let (config, secret) =
                provider_config_from_value(value).map_err(AgentError::Provider)?;
            if providers
                .iter()
                .any(|provider: &ResolvedProvider| provider.config.id == config.id)
            {
                return Err(AgentError::Provider(ProviderError::invalid_config(
                    "provider id is duplicated",
                )));
            }
            let connection_revision = connection_digest(&config, secret.expose());
            providers.push(ResolvedProvider {
                config,
                connection_revision,
            });
        }
        Ok(Self { providers })
    }
}

impl ModelResolver for SettingsModelResolver {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let provider = self
                .providers
                .iter()
                .find(|provider| provider.config.id == request.provider_id)
                .ok_or(AgentError::ModelUnavailable)?;
            let model = provider
                .config
                .model(&request.model_id)
                .ok_or(AgentError::ModelUnavailable)?;
            let protocol = request.protocol.unwrap_or(provider.config.protocol);
            let thinking = request.thinking_level.unwrap_or(ThinkingLevel::Off);
            if thinking != ThinkingLevel::Off {
                let reasoning = model_reasoning(&provider.config.id, model, protocol);
                if !reasoning.levels.contains(&thinking) {
                    return Err(AgentError::UnsupportedReasoningEffort);
                }
            }
            let limits = model_limits(&provider.config.id, model);
            let selection = ModelSelection::new(
                provider.config.id.clone(),
                protocol,
                model.id.clone(),
                limits.context_window,
                limits.max_output_tokens,
            )
            .with_thinking(thinking)
            .with_connection_revision(provider.connection_revision.clone());
            Ok(selection)
        })
    }
}

fn connection_digest(config: &ProviderConfig, api_key: &str) -> String {
    let mut input = String::new();
    push_part(&mut input, &config.id);
    push_part(&mut input, config.protocol.as_str());
    push_part(&mut input, config.api_url.as_str());
    push_part(&mut input, api_key);
    for (name, value) in &config.headers {
        push_part(&mut input, name);
        push_part(&mut input, value);
    }
    for model in &config.models {
        push_part(&mut input, &model.id);
        push_part(&mut input, &model.label);
        push_part(
            &mut input,
            &model
                .context_window
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        push_part(
            &mut input,
            &model
                .max_output_tokens
                .map(|v| v.to_string())
                .unwrap_or_default(),
        );
        push_part(&mut input, &format!("{:?}", model.reasoning_efforts));
    }
    if let Ok(extra) = serde_json::to_string(&config.extra) {
        push_part(&mut input, &extra);
    }
    sha256_hex(input.as_bytes())
}

fn push_part(input: &mut String, value: &str) {
    input.push_str(&value.len().to_string());
    input.push(':');
    input.push_str(value);
    input.push('\n');
}
