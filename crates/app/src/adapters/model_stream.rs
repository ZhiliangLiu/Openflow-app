use std::sync::{Arc, Weak};

use agent::{
    AgentError, ModelEvents, ModelResolveRequest, ModelResolver, ModelSelection, ModelStream,
};
use providers::{
    MessageBlock, ProviderConfig, ProviderError, TextClient, TextRequest,
    provider_config_from_value,
};
use serde_json::Value;
use types::CancellationToken;

use crate::adapters::file_cache::WorkspaceFileCache;
use crate::adapters::model_resolver::{SettingsModelResolver, connection_digest};
use crate::{AppHandle, PortFuture, Shared};

pub(crate) struct AppModelResolver {
    handle: Weak<Shared>,
}

impl AppModelResolver {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

impl ModelResolver for AppModelResolver {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::Cancelled);
            };
            let values = provider_values_from_settings(&handle);
            let resolver = SettingsModelResolver::from_settings(&values)?;
            resolver.resolve(request, cancel).await
        })
    }
}

pub(crate) struct AppModelStream {
    handle: Weak<Shared>,
}

impl AppModelStream {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

impl ModelStream for AppModelStream {
    fn stream(
        &self,
        selection: ModelSelection,
        request: TextRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<ModelEvents, ProviderError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(ProviderError::Cancelled);
            };
            #[cfg(feature = "test-support")]
            if let Some(scripted) = handle.scripted_text() {
                let title_request = agent::test_support::is_session_title_request(&request);
                let outcome = if title_request {
                    scripted
                        .next_title_step()
                        .map(|step| step.into_outcome())
                        .unwrap_or_else(|| Ok(Vec::new()))
                } else {
                    scripted.record_request(request);
                    scripted
                        .next_step()
                        .map(|step| step.into_outcome())
                        .unwrap_or_else(|| Ok(Vec::new()))
                };
                return match outcome {
                    Ok(events) => {
                        let stream: futures::stream::BoxStream<
                            'static,
                            Result<providers::TextEvent, ProviderError>,
                        > = Box::pin(futures::stream::iter(events.into_iter().map(Ok)));
                        Ok(stream)
                    }
                    Err(error) => Err(error),
                };
            }
            let values = provider_values_from_settings(&handle);
            let (mut config, secret, revision) = resolve_provider(&values, &selection.provider_id)?;
            let has_replay = request_has_reasoning_replay(&request);
            if revision != selection.connection_revision {
                if has_replay {
                    return Err(ProviderError::invalid_config(
                        "reasoning replay is not allowed across changed provider connections",
                    ));
                }
                return Err(ProviderError::invalid_config(
                    "provider connection configuration changed",
                ));
            }
            if has_replay && !replay_matches_selection(&request, &selection) {
                return Err(ProviderError::invalid_config(
                    "reasoning replay does not match selected provider connection",
                ));
            }
            config.protocol = selection.protocol;
            let mut client = TextClient::new(config, secret)?;
            match handle.data_root().await {
                Ok(data_root) => {
                    let cache = Arc::new(WorkspaceFileCache::new(data_root, &revision));
                    client = client.with_file_cache(cache);
                }
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.model_stream_file_cache_unavailable"
                    );
                }
            }
            client.stream(request, cancel).await
        })
    }
}

pub(crate) fn provider_values_from_settings(handle: &AppHandle) -> Vec<Value> {
    let Some(store) = &handle.0.settings else {
        return Vec::new();
    };
    let snapshot = store.snapshot();
    let values = if let Some(items) = snapshot
        .get("settings")
        .and_then(|settings| settings.get("customProviders"))
        .and_then(Value::as_array)
    {
        items.clone()
    } else if let Some(items) = snapshot.get("customProviders").and_then(Value::as_array) {
        items.clone()
    } else if let Some(items) = snapshot.get("providers").and_then(Value::as_array) {
        items.clone()
    } else if let Some(items) = snapshot
        .get("ai")
        .and_then(|ai| ai.get("providers"))
        .and_then(Value::as_array)
    {
        items.clone()
    } else if let Some(items) = snapshot
        .get("stores")
        .and_then(|stores| stores.get("openflow.providers"))
        .and_then(Value::as_array)
    {
        items.clone()
    } else {
        Vec::new()
    };
    crate::provider_settings::hydrate_text_provider_values(handle, values)
}

fn resolve_provider(
    values: &[Value],
    provider_id: &str,
) -> Result<(ProviderConfig, logging::Secret<String>, String), ProviderError> {
    let mut seen_ids = std::collections::HashSet::new();
    let mut matched = None;
    for value in values {
        let (config, secret) = provider_config_from_value(value)?;
        if !seen_ids.insert(config.id.clone()) {
            return Err(ProviderError::invalid_config("provider id is duplicated"));
        }
        if config.id == provider_id {
            let revision = connection_digest(&config, secret.expose());
            matched = Some((config, secret, revision));
        }
    }
    matched.ok_or_else(|| ProviderError::unsupported("selected provider is not configured"))
}

fn request_has_reasoning_replay(request: &TextRequest) -> bool {
    request.messages.iter().any(|message| {
        message.blocks.iter().any(|block| match block {
            MessageBlock::Thinking {
                replay: Some(_), ..
            } => true,
            MessageBlock::Thinking { replay: None, .. }
            | MessageBlock::Text(_)
            | MessageBlock::Image { .. }
            | MessageBlock::ToolCall { .. }
            | MessageBlock::ToolResult { .. }
            | MessageBlock::Video { .. }
            | MessageBlock::Document { .. } => false,
            _ => false,
        })
    })
}

fn replay_matches_selection(request: &TextRequest, selection: &ModelSelection) -> bool {
    request.messages.iter().all(|message| {
        message.blocks.iter().all(|block| match block {
            MessageBlock::Thinking {
                replay: Some(replay),
                ..
            } => {
                replay.provider_id == selection.provider_id && replay.protocol == selection.protocol
            }
            MessageBlock::Thinking { replay: None, .. }
            | MessageBlock::Text(_)
            | MessageBlock::Image { .. }
            | MessageBlock::ToolCall { .. }
            | MessageBlock::ToolResult { .. }
            | MessageBlock::Video { .. }
            | MessageBlock::Document { .. } => true,
            _ => true,
        })
    })
}
