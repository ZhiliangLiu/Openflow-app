use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use logging::Secret;
use providers::{
    MediaCheckpoint, MediaClient, ProviderConfig, ProviderError, TaskCheckpointSink, TextClient,
    model_limits, model_reasoning_for_config, provider_config_from_value,
};
use serde_json::{Map, Value};
use types::{CancellationToken, ErrorCode, TaskId};
use workspace::WorkspaceRoot;

use crate::adapters::media_provider_plugin::{
    canonical_loopback_origin, parse_provider_catalog, validate_provider_settings,
};
use crate::adapters::model_resolver::connection_digest;
use crate::tasks::TaskDescriptor;
use crate::*;

#[derive(Default)]
pub(crate) struct BalanceCache {
    entries: HashMap<(String, String), ProviderBalanceSnapshot>,
}

impl BalanceCache {
    fn get(&self, provider: &str, revision: &str) -> Option<ProviderBalanceSnapshot> {
        self.entries
            .get(&(provider.to_owned(), revision.to_owned()))
            .cloned()
    }

    fn insert(&mut self, provider: &str, revision: &str, snapshot: ProviderBalanceSnapshot) {
        if self.entries.len() >= 500
            && !self
                .entries
                .contains_key(&(provider.to_owned(), revision.to_owned()))
        {
            self.entries.clear();
        }
        self.entries
            .insert((provider.to_owned(), revision.to_owned()), snapshot);
    }
}

const SETTINGS_WRITE_ATTEMPTS: usize = 3;

enum PendingCredentialOp {
    Set(CredentialKey, Secret<String>),
    Delete(CredentialKey),
}

impl AppHandle {
    pub async fn text_provider_settings(&self) -> Result<TextProviderSettings, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let store = handle.settings_store()?;
            text_provider_settings_from(&handle, &store)
        })
        .await
    }

    pub async fn text_model_choices(&self) -> Result<Vec<TextModelChoice>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            text_model_choices(&handle)
        })
        .await
    }

    pub async fn apply_text_provider_settings(
        &self,
        expected: SettingsRevision,
        change: TextProviderChange,
    ) -> Result<TextProviderSettings, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .apply_text_provider_settings_in_runtime(expected, change)
                .await
        })
        .await
    }

    async fn apply_text_provider_settings_in_runtime(
        &self,
        expected: SettingsRevision,
        change: TextProviderChange,
    ) -> Result<TextProviderSettings, AppError> {
        let store = self.settings_store()?;
        let mut revision = expected;
        for attempt in 0..SETTINGS_WRITE_ATTEMPTS {
            let (values, pending_credential) = prepare_text_provider_change(&store, &change)?;
            let mut staged = Vec::new();
            let credential_to_delete = match pending_credential {
                Some(PendingCredentialOp::Set(key, secret)) => {
                    match self.stage_credential(&key, &secret) {
                        Ok(credential) => staged.push(credential),
                        Err(error) => {
                            self.rollback_credentials(staged);
                            return Err(error);
                        }
                    }
                    None
                }
                Some(PendingCredentialOp::Delete(key)) => Some(key),
                None => None,
            };
            match store
                .set_if(
                    &revision,
                    &["settings", "customProviders"],
                    Value::Array(values),
                )
                .await
            {
                Ok(()) => {
                    if let Some(key) = credential_to_delete {
                        self.apply_credential_deletes(std::iter::once(&key));
                    }
                    publish_settings(self);
                    return text_provider_settings_from(self, &store);
                }
                Err(workspace::WorkspaceError::Conflict)
                    if attempt + 1 < SETTINGS_WRITE_ATTEMPTS =>
                {
                    self.rollback_credentials(staged);
                    store.reload().await.map_err(map_settings_error)?;
                    revision = store.revision();
                }
                Err(error) => {
                    self.rollback_credentials(staged);
                    return Err(map_settings_error(error));
                }
            }
        }
        Err(app_error("app.conflict"))
    }

    pub fn discover_text_models(
        &self,
        draft: TextProviderDraft,
    ) -> Result<TaskHandle<Vec<DiscoveredModel>>, AppError> {
        self.state().available()?;
        validate_text_provider(&draft.config, &[], None)?;
        let key = match draft.api_key {
            Some(key) => key,
            None => self.existing_provider_key(&draft.config.id)?,
        };
        let registration = self.register_task_with(
            TaskId::new(),
            None,
            TaskState::Queued,
            TaskDescriptor::new(TaskType::ProviderSetup).named(draft.config.label.clone()),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            let started = std::time::Instant::now();
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Err(app_error("app.cancelled"))));
                return;
            }
            #[cfg(feature = "test-support")]
            if let Some(scripted) = app.scripted_text() {
                let models = scripted.discovered_models();
                app.finish_task_execution(&task_id, execution_id, TaskState::Succeeded);
                logging::info!(
                    task_id = %task_id,
                    provider_id = %draft.config.id,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "app.model_discovery_finished"
                );
                drop(result_tx.send(Ok(models)));
                return;
            }
            let outcome = match TextClient::new(draft.config.clone(), Secret::new(key)) {
                Ok(client) => client.list_models(cancel.clone()).await.map_err(|error| {
                    if matches!(error, ProviderError::Cancelled) {
                        app_error("app.cancelled")
                    } else {
                        AppError::from(error)
                    }
                }),
                Err(error) => Err(AppError::from(error)),
            };
            let terminal = match &outcome {
                Ok(_) => TaskState::Succeeded,
                Err(error) if error.code().as_str() == "app.cancelled" => TaskState::Cancelled,
                Err(error) => TaskState::Failed(error.clone()),
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            match &outcome {
                Ok(_) => logging::info!(
                    task_id = %task_id,
                    provider_id = %draft.config.id,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "app.model_discovery_finished"
                ),
                Err(error) => logging::warn!(
                    task_id = %task_id,
                    provider_id = %draft.config.id,
                    error.code = %error.code(),
                    "app.model_discovery_failed"
                ),
            }
            drop(result_tx.send(outcome));
        });
        Ok(handle)
    }

    pub async fn media_provider_settings(&self) -> Result<MediaProviderSettings, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let store = handle.settings_store()?;
            media_provider_settings_from(&handle, &store).await
        })
        .await
    }

    pub async fn apply_media_provider_settings(
        &self,
        expected: SettingsRevision,
        change: MediaProviderChange,
    ) -> Result<MediaProviderSettings, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .apply_media_provider_settings_in_runtime(expected, change)
                .await
        })
        .await
    }

    async fn apply_media_provider_settings_in_runtime(
        &self,
        expected: SettingsRevision,
        change: MediaProviderChange,
    ) -> Result<MediaProviderSettings, AppError> {
        let store = self.settings_store()?;
        let change = match change {
            MediaProviderChange::RemoveLegacy {
                file_name,
                confirmation,
            } => {
                let data_root = data_root(self).await?;
                let snapshot = store.snapshot();
                let configs = media_provider_map(&snapshot);
                let entries = crate::adapters::legacy_providers::scan_providers(
                    &data_root,
                    &configs
                        .into_iter()
                        .map(|(id, map)| (id, Value::Object(map)))
                        .collect(),
                )
                .await?;
                let Some(entry) = entries.iter().find(|entry| entry.file_name == file_name) else {
                    return Err(app_error("app.legacy_provider_invalid"));
                };
                crate::adapters::legacy_providers::delete_provider(
                    &data_root,
                    entry,
                    &confirmation,
                )
                .await?;
                publish_settings(self);
                return media_provider_settings_from(self, &store).await;
            }
            change => change,
        };
        let mut revision = expected;
        for attempt in 0..SETTINGS_WRITE_ATTEMPTS {
            let Some((path, value, pending_credential)) =
                prepare_media_provider_write(self, &store, &change).await?
            else {
                publish_settings(self);
                return media_provider_settings_from(self, &store).await;
            };
            let mut staged = Vec::new();
            let credential_to_delete = match pending_credential {
                Some(PendingCredentialOp::Set(key, secret)) => {
                    match self.stage_credential(&key, &secret) {
                        Ok(credential) => staged.push(credential),
                        Err(error) => {
                            self.rollback_credentials(staged);
                            return Err(error);
                        }
                    }
                    None
                }
                Some(PendingCredentialOp::Delete(key)) => Some(key),
                None => None,
            };
            match store.set_if(&revision, &path, value).await {
                Ok(()) => {
                    if let Some(key) = credential_to_delete {
                        self.apply_credential_deletes(std::iter::once(&key));
                    }
                    self.0.media_registry.invalidate().await;
                    match &change {
                        MediaProviderChange::Configure { provider, .. } => {
                            logging::info!(provider_id = %provider, "app.provider_settings_updated");
                        }
                        MediaProviderChange::Clear { provider } => {
                            logging::info!(provider_id = %provider, "app.provider_settings_cleared");
                        }
                        MediaProviderChange::SelectPlugin {
                            provider, plugin, ..
                        }
                        | MediaProviderChange::RebindPlugin {
                            provider, plugin, ..
                        } => {
                            logging::info!(
                                provider_id = %provider,
                                plugin_id = plugin.as_str(),
                                "media provider source selected"
                            );
                        }
                        MediaProviderChange::SetCostReminder { .. }
                        | MediaProviderChange::RemoveLegacy { .. } => {}
                    }
                    publish_settings(self);
                    return media_provider_settings_from(self, &store).await;
                }
                Err(workspace::WorkspaceError::Conflict)
                    if attempt + 1 < SETTINGS_WRITE_ATTEMPTS =>
                {
                    self.rollback_credentials(staged);
                    store.reload().await.map_err(map_settings_error)?;
                    revision = store.revision();
                }
                Err(error) => {
                    self.rollback_credentials(staged);
                    return Err(map_settings_error(error));
                }
            }
        }
        Err(app_error("app.conflict"))
    }

    pub fn media_balance(
        &self,
        provider: &str,
        fresh: bool,
    ) -> Result<TaskHandle<ProviderBalanceSnapshot>, AppError> {
        self.state().available()?;
        if provider.trim().is_empty() {
            return Err(provider_error("providers.invalid_config"));
        }
        let provider = provider.to_owned();
        let registration = self.register_task_with(
            TaskId::new(),
            None,
            TaskState::Queued,
            TaskDescriptor::new(TaskType::ProviderSetup).named(provider.clone()),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            let started = std::time::Instant::now();
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Err(app_error("app.cancelled"))));
                return;
            }
            let outcome = balance_inner(&app, &provider, fresh, cancel.clone()).await;
            let terminal = match &outcome {
                Ok(_) => TaskState::Succeeded,
                Err(error) if error.code().as_str() == "app.cancelled" => TaskState::Cancelled,
                Err(error) => TaskState::Failed(error.clone()),
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            logging::info!(
                task_id = %task_id,
                provider_id = %provider,
                from_cache = outcome.as_ref().map(ProviderBalanceSnapshot::from_cache).unwrap_or(false),
                duration_ms = started.elapsed().as_millis() as u64,
                "app.media_balance_query_finished"
            );
            drop(result_tx.send(outcome));
        });
        Ok(handle)
    }

    fn settings_store(&self) -> Result<workspace::SettingsStore, AppError> {
        self.0.settings.clone().ok_or_else(|| {
            self.0
                .settings_error
                .clone()
                .unwrap_or_else(|| app_error("app.settings_unavailable"))
        })
    }

    fn existing_provider_key(&self, provider: &str) -> Result<String, AppError> {
        let Some(store) = &self.0.settings else {
            return Ok(String::new());
        };
        let value = configured_text_providers(&store.snapshot())
            .into_iter()
            .find(|value| value.get("id").and_then(Value::as_str) == Some(provider));
        match value {
            Some(value) => Ok(resolve_api_key(self, &value)?
                .map(Secret::into_inner)
                .unwrap_or_default()),
            None => Ok(String::new()),
        }
    }
}

fn prepare_text_provider_change(
    store: &workspace::SettingsStore,
    change: &TextProviderChange,
) -> Result<(Vec<Value>, Option<PendingCredentialOp>), AppError> {
    let mut values = configured_text_providers(&store.snapshot());
    let mut pending_credential: Option<PendingCredentialOp> = None;
    match change {
        TextProviderChange::Upsert { config, api_key } => {
            validate_text_provider(config, &values, Some(&config.id))?;
            let existing = values
                .iter()
                .position(|value| value.get("id").and_then(Value::as_str) == Some(&config.id));
            let credential = CredentialKey::text_provider(&config.id)?;
            let existing_value = existing.and_then(|index| values.get(index));
            let reference = match api_key {
                Some(key) if key.trim().is_empty() => {
                    pending_credential = Some(PendingCredentialOp::Delete(credential));
                    None
                }
                Some(key) => {
                    let reference = credential.reference();
                    pending_credential = Some(PendingCredentialOp::Set(
                        credential,
                        Secret::new(key.clone()),
                    ));
                    Some(reference)
                }
                None => match existing_value {
                    Some(value) => {
                        if let Some(reference) = api_key_reference(value) {
                            Some(reference)
                        } else if let Some(legacy) = legacy_api_key(value) {
                            let reference = credential.reference();
                            pending_credential = Some(PendingCredentialOp::Set(
                                credential,
                                Secret::new(legacy.to_owned()),
                            ));
                            Some(reference)
                        } else {
                            None
                        }
                    }
                    None => None,
                },
            };
            let value = provider_value(config, reference.as_deref());
            if let Some(index) = existing {
                values[index] = value;
            } else {
                values.push(value);
            }
        }
        TextProviderChange::Remove { provider } => {
            let Some(index) = values
                .iter()
                .position(|value| value.get("id").and_then(Value::as_str) == Some(provider))
            else {
                return Err(provider_error("providers.invalid_config"));
            };
            if let Ok(credential) = CredentialKey::text_provider(provider) {
                pending_credential = Some(PendingCredentialOp::Delete(credential));
            }
            values.remove(index);
        }
        TextProviderChange::UpdateModel { provider, model } => {
            let Some(index) = values
                .iter()
                .position(|value| value.get("id").and_then(Value::as_str) == Some(provider))
            else {
                return Err(provider_error("providers.invalid_config"));
            };
            let (mut config, secret) = provider_config_from_value(&values[index])?;
            if !config.models.iter().any(|existing| existing.id == model.id) {
                return Err(provider_error("providers.invalid_config"));
            }
            let credential = CredentialKey::text_provider(provider)?;
            let reference = if let Some(reference) = api_key_reference(&values[index]) {
                Some(reference)
            } else if !secret.expose().is_empty() {
                let reference = credential.reference();
                pending_credential = Some(PendingCredentialOp::Set(
                    credential,
                    Secret::new(secret.expose().clone()),
                ));
                Some(reference)
            } else {
                None
            };
            let position = config
                .models
                .iter()
                .position(|existing| existing.id == model.id)
                .ok_or_else(|| provider_error("providers.invalid_config"))?;
            config.models[position] = model.clone();
            values[index] = provider_value(&config, reference.as_deref());
        }
    }
    Ok((values, pending_credential))
}

fn select_plugin_provider_write<'a>(
    app: &AppHandle,
    store: &workspace::SettingsStore,
    provider: &'a str,
    plugin: &plugins::PluginId,
    package_digest: &str,
    confirmed_switch: bool,
) -> Result<(Vec<&'a str>, Value), AppError> {
    if provider.trim().is_empty() || package_digest.trim().is_empty() {
        return Err(provider_error("providers.invalid_config"));
    }
    let digest = plugins::PackageDigest::parse_hex(package_digest)
        .map_err(|_| provider_error("providers.invalid_config"))?;
    let instances = app.0.plugins.media_provider_instances();
    let instance = instances
        .iter()
        .find(|instance| instance.handle.id() == plugin)
        .ok_or_else(|| provider_error("providers.invalid_config"))?;
    if instance.digest != digest
        || !instance
            .provider_ids
            .iter()
            .any(|candidate| candidate.as_str() == provider)
    {
        return Err(provider_error("providers.invalid_config"));
    }
    let snapshot = store.snapshot();
    let configs = media_provider_map(&snapshot);
    if let Some(existing) = configs.get(provider) {
        match existing.get("source").and_then(Value::as_object) {
            Some(source) => {
                if source.get("kind").and_then(Value::as_str) != Some("plugin") {
                    return Err(provider_error("providers.invalid_config"));
                }
                let Some(source_plugin) = source.get("plugin").and_then(Value::as_str) else {
                    return Err(provider_error("providers.invalid_config"));
                };
                if source_plugin != plugin.as_str() {
                    let source_installed = plugins::PluginId::parse(source_plugin)
                        .ok()
                        .is_some_and(|source_plugin| {
                            app.0.plugins.plugin_installed(&source_plugin)
                        });
                    if source_installed && !confirmed_switch {
                        return Err(provider_error("providers.invalid_config"));
                    }
                }
            }
            None if !existing.is_empty() => {
                return Err(provider_error("providers.invalid_config"));
            }
            None => {}
        }
    }
    let mut entry = configs.get(provider).cloned().unwrap_or_default();
    entry.insert(
        "source".to_owned(),
        serde_json::json!({
            "kind": "plugin",
            "plugin": plugin.as_str(),
            "provider": provider,
            "digest": digest.to_hex(),
        }),
    );
    Ok((
        vec!["settings", "mediaProviderConfigs", provider],
        Value::Object(entry),
    ))
}

impl AppHandle {
    pub async fn plugin_media_provider_choices(
        &self,
    ) -> Result<Vec<PluginMediaProviderChoice>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { plugin_media_provider_choices(&handle).await })
            .await
    }
}

async fn plugin_media_provider_choices(
    handle: &AppHandle,
) -> Result<Vec<PluginMediaProviderChoice>, AppError> {
    let configured = handle
        .0
        .settings
        .as_ref()
        .map(|store| media_provider_map(&store.snapshot()))
        .unwrap_or_default();
    let instances = handle.0.plugins.media_provider_instances();
    let mut choices = Vec::new();
    for instance in instances {
        let wit_version = instance.handle.manifest().wit_version();
        let granted_origins: BTreeSet<String> = instance
            .grants
            .network_origins()
            .iter()
            .filter_map(|origin| {
                let url = url::Url::parse(origin).ok()?;
                (url.scheme() == "https").then(|| url.origin().ascii_serialization())
            })
            .collect();
        for provider_id in &instance.provider_ids {
            let provider = match instance.handle.provider(provider_id) {
                Ok(provider) => provider,
                Err(error) => {
                    logging::warn!(
                        plugin_id = %instance.handle.id().as_str(),
                        provider_id = %provider_id,
                        error.code = %error.code().as_str(),
                        "media provider choice skipped"
                    );
                    continue;
                }
            };
            let binding = plugins::ProviderBinding::new(provider_id.clone(), "{}");
            let catalog = tokio::time::timeout(
                Duration::from_secs(15),
                provider.bind(binding, CancellationToken::new()),
            )
            .await;
            let catalog = match catalog {
                Ok(Ok(catalog)) => catalog,
                Ok(Err(error)) => {
                    logging::warn!(
                        plugin_id = %instance.handle.id().as_str(),
                        provider_id = %provider_id,
                        error.code = %error.code().as_str(),
                        "media provider choice bind failed"
                    );
                    continue;
                }
                Err(_) => {
                    logging::warn!(
                        plugin_id = %instance.handle.id().as_str(),
                        provider_id = %provider_id,
                        "media provider choice bind timed out"
                    );
                    continue;
                }
            };
            let saved = configured.get(provider_id);
            let confirmed_origin =
                saved.and_then(crate::adapters::media_provider_plugin::confirmed_loopback_origin);
            let loopback = crate::adapters::media_provider_plugin::LoopbackGrant {
                permitted: instance.grants.permits_loopback(),
                confirmed_origin: confirmed_origin.as_deref(),
            };
            let saved_settings = saved.cloned().unwrap_or_default();
            let parsed = match parse_provider_catalog(
                provider_id,
                wit_version,
                &catalog,
                &granted_origins,
                loopback,
                &saved_settings,
            ) {
                Ok(parsed) => parsed,
                Err(error) => {
                    logging::warn!(
                        plugin_id = %instance.handle.id().as_str(),
                        provider_id = %provider_id,
                        error.code = %error.code().as_str(),
                        "media provider choice catalog rejected"
                    );
                    continue;
                }
            };
            let configured = configured.get(provider_id).is_some_and(|config| {
                config
                    .get("source")
                    .and_then(Value::as_object)
                    .is_some_and(|source| {
                        source.get("kind").and_then(Value::as_str) == Some("plugin")
                            && source.get("plugin").and_then(Value::as_str)
                                == Some(instance.handle.id().as_str())
                    })
            });
            choices.push(PluginMediaProviderChoice {
                plugin: instance.handle.id().clone(),
                plugin_name: instance.name.clone(),
                version: instance.version.clone(),
                provider_id: provider_id.clone(),
                label: parsed.descriptor.label.clone(),
                rules: parsed.descriptor.rules.clone(),
                requires_secret: parsed.descriptor.requires_secret,
                models: parsed
                    .descriptor
                    .models
                    .iter()
                    .map(|model| model.label.clone())
                    .collect(),
                configured,
            });
        }
    }
    choices.sort_by(|left, right| {
        left.plugin
            .cmp(&right.plugin)
            .then_with(|| left.provider_id.cmp(&right.provider_id))
    });
    handle.0.media_registry.invalidate().await;
    Ok(choices)
}

async fn balance_inner(
    app: &AppHandle,
    provider: &str,
    fresh: bool,
    cancel: CancellationToken,
) -> Result<ProviderBalanceSnapshot, AppError> {
    let snapshot = app.media_snapshot().await?;
    let identity = snapshot
        .identities
        .get(provider)
        .ok_or_else(|| provider_error("providers.unsupported"))?;
    if !fresh
        && let Some(snapshot) = app
            .0
            .balance_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(provider, &identity.connection_revision)
    {
        return Ok(ProviderBalanceSnapshot {
            from_cache: true,
            ..snapshot
        });
    }
    let client = MediaClient::from_registry(
        Arc::clone(&snapshot.registry),
        Arc::new(NoopCheckpointSink) as Arc<dyn TaskCheckpointSink>,
    )
    .map(|client| app.apply_media_download_policy(client))
    .map_err(AppError::from)?;
    let balance = tokio::time::timeout(Duration::from_secs(20), client.balance(provider, cancel))
        .await
        .map_err(|_| provider_error("providers.network"))?
        .map_err(AppError::from)?;
    let snapshot = ProviderBalanceSnapshot {
        provider: provider.to_owned(),
        balance,
        fetched_at_ms: now_ms(),
        from_cache: false,
    };
    app.0
        .balance_cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(provider, &identity.connection_revision, snapshot.clone());
    Ok(snapshot)
}

struct NoopCheckpointSink;

impl TaskCheckpointSink for NoopCheckpointSink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        _checkpoint: &'a MediaCheckpoint,
    ) -> crate::PortFuture<'a, Result<(), ProviderError>> {
        Box::pin(async { Ok(()) })
    }
}

fn text_provider_settings_from(
    handle: &AppHandle,
    store: &workspace::SettingsStore,
) -> Result<TextProviderSettings, AppError> {
    let providers = configured_text_providers(&store.snapshot())
        .into_iter()
        .filter_map(|value| {
            let (config, _) = provider_config_from_value(&value).ok()?;
            let has_api_key = match resolve_api_key(handle, &value) {
                Ok(Some(secret)) => !secret.expose().is_empty(),
                Ok(None) => false,
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.provider_api_key_lookup_failed"
                    );
                    false
                }
            };
            Some(TextProviderEntry {
                config,
                has_api_key,
            })
        })
        .collect();
    Ok(TextProviderSettings {
        revision: store.revision(),
        providers,
    })
}

fn text_model_choices(handle: &AppHandle) -> Result<Vec<TextModelChoice>, AppError> {
    let values = crate::adapters::model_stream::provider_values_from_settings(handle);
    let mut choices = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for value in &values {
        let (config, secret) = match provider_config_from_value(value) {
            Ok(parsed) => parsed,
            Err(error) => {
                logging::warn!(
                    provider_id = value
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default(),
                    error.code = %error.code(),
                    "app.text_model_choices_skipped_an_invalid_provider"
                );
                continue;
            }
        };
        if seen.contains(&config.id) {
            logging::warn!(
                provider_id = %config.id,
                error.code = "providers.invalid_config",
                "app.text_model_choices_skipped_a_duplicate_provider"
            );
            continue;
        }
        seen.push(config.id.clone());
        let connection_revision = connection_digest(&config, secret.expose());
        for model in &config.models {
            let limits = model_limits(&config.id, model);
            let reasoning = model_reasoning_for_config(&config, model, config.protocol);
            let selection = ModelSelection::new(
                config.id.clone(),
                config.protocol,
                model.id.clone(),
                limits.context_window,
                limits.max_output_tokens,
            )
            .with_connection_revision(connection_revision.clone());
            choices.push(TextModelChoice::new(
                format!("{} · {}", config.label, model.label),
                selection,
                reasoning.levels,
            ));
        }
    }
    Ok(choices)
}

async fn media_provider_settings_from(
    app: &AppHandle,
    store: &workspace::SettingsStore,
) -> Result<MediaProviderSettings, AppError> {
    let root = data_root(app).await?;
    let snapshot = app.media_snapshot().await?;
    let settings = store.snapshot();
    let configs = media_provider_map(&settings);
    let reminders = media_reminder_map(&settings);
    let mut providers: BTreeMap<String, MediaProviderEntry> = BTreeMap::new();
    for descriptor in snapshot.registry.list_providers() {
        let provider_id = descriptor.id.clone();
        let config = configs.get(&provider_id).cloned().unwrap_or_default();
        let entry = media_provider_entry(
            app,
            descriptor,
            config,
            snapshot
                .sources
                .get(&provider_id)
                .cloned()
                .unwrap_or(MediaProviderSource::Builtin),
            Vec::new(),
            reminders.get(&provider_id),
        );
        providers.insert(provider_id, entry);
    }
    for (provider_id, pending) in &snapshot.pending {
        if providers.contains_key(provider_id) {
            continue;
        }
        let config = configs.get(provider_id).cloned().unwrap_or_default();
        let source = snapshot.sources.get(provider_id).cloned().unwrap_or(
            MediaProviderSource::Unavailable {
                reason: provider_error("providers.source_disabled"),
            },
        );
        providers.insert(
            provider_id.clone(),
            media_provider_entry(
                app,
                pending.descriptor.clone(),
                config,
                source,
                vec!["apiKey".to_owned()],
                reminders.get(provider_id),
            ),
        );
    }
    for (provider_id, error) in &snapshot.failures {
        if providers.contains_key(provider_id) {
            continue;
        }
        let descriptor = snapshot
            .descriptor(provider_id)
            .unwrap_or_else(|| unavailable_media_descriptor(provider_id));
        let config = configs.get(provider_id).cloned().unwrap_or_default();
        let source = snapshot
            .sources
            .get(provider_id)
            .cloned()
            .unwrap_or_else(|| MediaProviderSource::Unavailable {
                reason: error.clone(),
            });
        providers.insert(
            provider_id.clone(),
            media_provider_entry(
                app,
                descriptor,
                config,
                source,
                Vec::new(),
                reminders.get(provider_id),
            ),
        );
    }
    let providers = providers.into_values().collect();
    let legacy_providers = crate::adapters::legacy_providers::scan_providers(
        &root,
        &configs
            .into_iter()
            .map(|(id, map)| (id, Value::Object(map)))
            .collect(),
    )
    .await?
    .into_iter()
    .map(|entry| LegacyMediaProvider {
        provider: Some(entry.provider_id),
        file_name: entry.file_name,
        sha256: entry.sha256,
        config_keys: entry.config_keys,
    })
    .collect();
    Ok(MediaProviderSettings {
        revision: store.revision(),
        providers,
        legacy_providers,
    })
}

fn media_provider_entry(
    app: &AppHandle,
    descriptor: ProviderDescriptor,
    settings: Map<String, Value>,
    source: MediaProviderSource,
    missing_fields: Vec<String>,
    reminder: Option<&Map<String, Value>>,
) -> MediaProviderEntry {
    let plugin_sourced = settings
        .get("source")
        .and_then(Value::as_object)
        .and_then(|source| source.get("kind"))
        .and_then(Value::as_str)
        == Some("plugin");
    let has_api_key = match resolve_api_key(app, &Value::Object(settings.clone())) {
        Ok(Some(secret)) => !secret.expose().is_empty(),
        Ok(None) => false,
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                "app.provider_api_key_lookup_failed"
            );
            false
        }
    };
    let filtered = settings
        .iter()
        .filter(|(key, _)| {
            !is_secret_key(key) && key.as_str() != "apiKeyRef" && key.as_str() != "source"
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<String, Value>>();
    let mut missing_fields = missing_fields;
    if descriptor.requires_secret
        && !has_api_key
        && !missing_fields.iter().any(|field| field == "apiKey")
    {
        missing_fields.push("apiKey".to_owned());
    }
    MediaProviderEntry {
        available_models: descriptor
            .models
            .iter()
            .map(|model| model.id.clone())
            .collect(),
        cost_reminder: reminder_from(reminder),
        descriptor,
        settings: filtered,
        has_api_key,
        source,
        plugin_sourced,
        missing_fields,
    }
}

fn provider_error_with_origin(code: &'static str, origin: &str) -> AppError {
    AppError::builder(ErrorCode::from_static(code))
        .param("origin", origin)
        .build()
}

fn unavailable_media_descriptor(provider_id: &str) -> ProviderDescriptor {
    let mut descriptor = ProviderDescriptor::new(provider_id, provider_id, "0.0.0");
    descriptor.requires_secret = false;
    descriptor
}

fn configured_text_providers(settings: &Map<String, Value>) -> Vec<Value> {
    if let Some(values) = settings
        .get("settings")
        .and_then(|settings| settings.get("customProviders"))
        .and_then(Value::as_array)
    {
        return values.clone();
    }
    settings
        .get("customProviders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn media_provider_map(
    settings: &Map<String, Value>,
) -> BTreeMap<String, Map<String, Value>> {
    let nested = settings
        .get("settings")
        .and_then(|settings| settings.get("mediaProviderConfigs"))
        .and_then(Value::as_object);
    let source = nested.or_else(|| {
        settings
            .get("mediaProviderConfigs")
            .and_then(Value::as_object)
    });
    source
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    value
                        .as_object()
                        .map(|object| (key.clone(), object.clone()))
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn prepare_media_provider_write<'a>(
    app: &AppHandle,
    store: &workspace::SettingsStore,
    change: &'a MediaProviderChange,
) -> Result<Option<(Vec<&'a str>, Value, Option<PendingCredentialOp>)>, AppError> {
    let write = match change {
        MediaProviderChange::Configure {
            provider,
            settings,
            api_key,
            confirm_loopback,
        } => {
            if provider.trim().is_empty() {
                return Err(provider_error("providers.invalid_config"));
            }
            let snapshot = app.media_snapshot().await?;
            let Some(descriptor) = snapshot.descriptor(provider) else {
                return Err(provider_error("providers.invalid_config"));
            };
            validate_provider_settings(&descriptor.rules, settings)?;
            let snapshot_values = store.snapshot();
            let mut existing = media_provider_map(&snapshot_values)
                .get(provider)
                .cloned()
                .unwrap_or_default();
            let stored_loopback = existing
                .get("loopbackOrigin")
                .and_then(Value::as_str)
                .and_then(canonical_loopback_origin);
            existing.remove("loopbackOrigin");
            if descriptor.requires_loopback_confirmation {
                let raw = settings
                    .get("baseUrl")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(canonical) = canonical_loopback_origin(raw) else {
                    return Err(provider_error_with_origin(
                        "providers.loopback_invalid_origin",
                        raw,
                    ));
                };
                if stored_loopback.as_deref() != Some(canonical.as_str()) && !*confirm_loopback {
                    return Err(provider_error_with_origin(
                        "providers.loopback_confirmation_required",
                        &canonical,
                    ));
                }
                existing.insert("loopbackOrigin".to_owned(), Value::String(canonical));
            }
            let credential = CredentialKey::media_provider(provider)?;
            let mut pending_credential: Option<PendingCredentialOp> = None;
            match api_key {
                Some(key) if key.trim().is_empty() => {
                    pending_credential = Some(PendingCredentialOp::Delete(credential));
                    existing.remove("apiKey");
                    existing.remove("api_key");
                    existing.remove("apiKeyRef");
                }
                Some(key) => {
                    existing.insert(
                        "apiKeyRef".to_owned(),
                        Value::String(credential.reference()),
                    );
                    pending_credential = Some(PendingCredentialOp::Set(
                        credential,
                        Secret::new(key.clone()),
                    ));
                    existing.remove("apiKey");
                    existing.remove("api_key");
                }
                None => {
                    if existing.get("apiKeyRef").is_none()
                        && let Some(legacy) = existing
                            .get("apiKey")
                            .or_else(|| existing.get("api_key"))
                            .and_then(Value::as_str)
                            .filter(|key| !key.trim().is_empty())
                            .map(str::to_owned)
                    {
                        existing.insert(
                            "apiKeyRef".to_owned(),
                            Value::String(credential.reference()),
                        );
                        pending_credential =
                            Some(PendingCredentialOp::Set(credential, Secret::new(legacy)));
                        existing.remove("apiKey");
                        existing.remove("api_key");
                    }
                }
            }
            for rule in &descriptor.rules {
                if let Some(field) = rule.get("field").and_then(Value::as_str) {
                    existing.remove(field);
                }
            }
            for (key, value) in settings {
                if !is_secret_key(key)
                    && key != "apiKeyRef"
                    && key != "loopbackOrigin"
                    && key != "source"
                {
                    existing.insert(key.clone(), value.clone());
                }
            }
            (
                vec!["settings", "mediaProviderConfigs", provider.as_str()],
                Value::Object(existing),
                pending_credential,
            )
        }
        MediaProviderChange::Clear { provider } => {
            let pending_credential = CredentialKey::media_provider(provider)
                .ok()
                .map(PendingCredentialOp::Delete);
            let snapshot = store.snapshot();
            let mut configs = media_provider_map(&snapshot);
            configs.remove(provider);
            let object = configs
                .into_iter()
                .map(|(key, value)| (key, Value::Object(value)))
                .collect::<Map<String, Value>>();
            (
                vec!["settings", "mediaProviderConfigs"],
                Value::Object(object),
                pending_credential,
            )
        }
        MediaProviderChange::SetCostReminder { provider, reminder } => {
            if !reminder.amount.is_finite() || reminder.amount < 0.0 {
                return Err(app_error("providers.invalid_cost_reminder"));
            }
            (
                vec!["settings", "mediaCostReminders", provider.as_str()],
                serde_json::json!({
                    "remindersEnabled": reminder.enabled,
                    "reminderAmount": reminder.amount,
                }),
                None,
            )
        }
        MediaProviderChange::SelectPlugin {
            provider,
            plugin,
            package_digest,
        }
        | MediaProviderChange::RebindPlugin {
            provider,
            plugin,
            package_digest,
        } => {
            let confirmed_switch = matches!(change, MediaProviderChange::RebindPlugin { .. });
            let (path, value) = select_plugin_provider_write(
                app,
                store,
                provider.as_str(),
                plugin,
                package_digest.as_str(),
                confirmed_switch,
            )?;
            (path, value, None)
        }
        MediaProviderChange::RemoveLegacy { .. } => {
            return Ok(None);
        }
    };
    Ok(Some(write))
}

fn media_reminder_map(settings: &Map<String, Value>) -> BTreeMap<String, Map<String, Value>> {
    let source = settings
        .get("settings")
        .and_then(|settings| settings.get("mediaCostReminders"))
        .and_then(Value::as_object)
        .or_else(|| {
            settings
                .get("mediaCostReminders")
                .and_then(Value::as_object)
        });
    source
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    value
                        .as_object()
                        .map(|object| (key.clone(), object.clone()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn reminder_from(value: Option<&Map<String, Value>>) -> CostReminder {
    let Some(value) = value else {
        return CostReminder::default();
    };
    let enabled = value
        .get("remindersEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let amount = value
        .get("reminderAmount")
        .and_then(Value::as_f64)
        .filter(|amount| amount.is_finite() && *amount >= 0.0)
        .unwrap_or(30.0);
    CostReminder::new(enabled, amount)
}

fn provider_value(config: &ProviderConfig, api_key_ref: Option<&str>) -> Value {
    let mut object = config.extra.clone();
    object.retain(|key, _| !is_secret_key(key));
    object.insert("id".to_owned(), Value::String(config.id.clone()));
    object.insert("label".to_owned(), Value::String(config.label.clone()));
    object.insert(
        "apiUrl".to_owned(),
        Value::String(config.api_url.to_string()),
    );
    object.insert(
        "protocol".to_owned(),
        Value::String(config.protocol.as_str().to_owned()),
    );
    let headers = config
        .headers
        .iter()
        .map(|(name, value)| (name.clone(), Value::String(value.clone())))
        .collect::<Map<String, Value>>();
    if !headers.is_empty() {
        object.insert("headers".to_owned(), Value::Object(headers));
    }
    if let Some(bytes) = config.max_request_bytes {
        object.insert("maxRequestBytes".to_owned(), Value::from(bytes));
    }
    if let Some(bytes) = config.max_request_image_bytes {
        object.insert("maxRequestImageBytes".to_owned(), Value::from(bytes));
    }
    object.insert(
        "models".to_owned(),
        Value::Array(config.models.iter().map(model_value).collect()),
    );
    match api_key_ref {
        Some(reference) => {
            object.insert("apiKeyRef".to_owned(), Value::String(reference.to_owned()));
        }
        None => {
            object.remove("apiKeyRef");
        }
    }
    Value::Object(object)
}

fn api_key_reference(value: &Value) -> Option<String> {
    value
        .get("apiKeyRef")
        .and_then(Value::as_str)
        .filter(|reference| CredentialKey::parse_reference(reference).is_some())
        .map(str::to_owned)
}

fn legacy_api_key(value: &Value) -> Option<&str> {
    value
        .get("apiKey")
        .and_then(Value::as_str)
        .filter(|key| !key.trim().is_empty())
}

fn resolve_api_key(handle: &AppHandle, value: &Value) -> Result<Option<Secret<String>>, AppError> {
    if let Some(key) = legacy_api_key(value) {
        return Ok(Some(Secret::new(key.to_owned())));
    }
    let Some(reference) = value.get("apiKeyRef").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(credential) = CredentialKey::parse_reference(reference) else {
        return Err(app_error("app.invalid_credential_reference"));
    };
    handle.credential(&credential)
}

pub(crate) fn hydrate_text_provider_values(
    handle: &AppHandle,
    mut values: Vec<Value>,
) -> Vec<Value> {
    for value in &mut values {
        if legacy_api_key(value).is_some() {
            continue;
        }
        let Some(reference) = value.get("apiKeyRef").and_then(Value::as_str) else {
            continue;
        };
        let Some(credential) = CredentialKey::parse_reference(reference) else {
            continue;
        };
        match handle.credential(&credential) {
            Ok(Some(secret)) => {
                let Some(object) = value.as_object_mut() else {
                    continue;
                };
                object.insert("apiKey".to_owned(), Value::String(secret.into_inner()));
            }
            Ok(None) => {}
            Err(error) => logging::warn!(
                error.code = %error.code().as_str(),
                error.id = %error.id(),
                "app.provider_credential_unavailable"
            ),
        }
    }
    values
}

pub(crate) fn hydrate_media_settings(
    handle: &AppHandle,
    settings: &Map<String, Value>,
) -> Result<Map<String, Value>, AppError> {
    let mut hydrated = settings.clone();
    if let Some(configs) = hydrated
        .get_mut("settings")
        .and_then(|settings| settings.get_mut("mediaProviderConfigs"))
        .and_then(Value::as_object_mut)
    {
        hydrate_media_configs(handle, configs)?;
    }
    if let Some(configs) = hydrated
        .get_mut("mediaProviderConfigs")
        .and_then(Value::as_object_mut)
    {
        hydrate_media_configs(handle, configs)?;
    }
    Ok(hydrated)
}

fn hydrate_media_configs(
    handle: &AppHandle,
    configs: &mut Map<String, Value>,
) -> Result<(), AppError> {
    for config in configs.values_mut() {
        if legacy_api_key(config).is_some() {
            continue;
        }
        let Some(object) = config.as_object_mut() else {
            continue;
        };
        let Some(reference) = object.get("apiKeyRef").and_then(Value::as_str) else {
            continue;
        };
        let Some(credential) = CredentialKey::parse_reference(reference) else {
            continue;
        };
        if let Some(secret) = handle.credential(&credential)? {
            object.insert("apiKey".to_owned(), Value::String(secret.into_inner()));
        }
    }
    Ok(())
}

fn model_value(model: &ModelConfig) -> Value {
    let mut object = model.extra.clone();
    object.insert("id".to_owned(), Value::String(model.id.clone()));
    object.insert("label".to_owned(), Value::String(model.label.clone()));
    if let Some(value) = model.context_window {
        object.insert("contextWindow".to_owned(), Value::from(value));
    }
    if let Some(value) = model.max_output_tokens {
        object.insert("maxOutputTokens".to_owned(), Value::from(value));
    }
    match &model.reasoning_efforts {
        providers::ReasoningEfforts::Inherit => {}
        providers::ReasoningEfforts::Disabled => {
            object.insert("reasoningEfforts".to_owned(), Value::Bool(false));
        }
        providers::ReasoningEfforts::Explicit(levels) => {
            let mut efforts = Map::new();
            for (level, value) in levels {
                efforts.insert(
                    level.as_str().to_owned(),
                    value
                        .as_ref()
                        .map(|value| Value::String(value.clone()))
                        .unwrap_or(Value::Null),
                );
            }
            object.insert("reasoningEfforts".to_owned(), Value::Object(efforts));
        }
        _ => {}
    }
    Value::Object(object)
}

fn validate_text_provider(
    config: &ProviderConfig,
    existing: &[Value],
    skip: Option<&str>,
) -> Result<(), AppError> {
    config.validate().map_err(AppError::from)?;
    if config.api_url.query().is_some() {
        return Err(provider_error("providers.invalid_config"));
    }
    if !valid_provider_id(&config.id) {
        return Err(provider_error("providers.invalid_config"));
    }
    for value in existing {
        let Some(id) = value.get("id").and_then(Value::as_str) else {
            continue;
        };
        if Some(id) == skip {
            continue;
        }
        if id.eq_ignore_ascii_case(&config.id) {
            return Err(provider_error("providers.invalid_config"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    for model in &config.models {
        if !seen.insert(model.id.clone()) {
            return Err(provider_error("providers.invalid_config"));
        }
    }
    Ok(())
}

fn valid_provider_id(id: &str) -> bool {
    let mut characters = id.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

fn is_secret_key(key: &str) -> bool {
    matches!(
        key,
        "apiKey" | "api_key" | "secret" | "token" | "accessToken" | "access_token"
    )
}

fn map_settings_error(error: workspace::WorkspaceError) -> AppError {
    match error {
        workspace::WorkspaceError::Conflict => app_error("app.conflict"),
        other => other.into(),
    }
}

fn publish_settings(handle: &AppHandle) {
    if let Some(store) = &handle.0.settings {
        let settings = Settings {
            revision: store.revision(),
            values: store.snapshot(),
        };
        handle.state().emit(AppEvent::SettingsChanged { settings });
    }
}

fn provider_error(code: &'static str) -> AppError {
    AppError::new(ErrorCode::from_static(code))
}

async fn data_root(handle: &AppHandle) -> Result<WorkspaceRoot, AppError> {
    handle.data_root().await
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_ids_are_strict() {
        assert!(valid_provider_id("OpenAI"));
        assert!(valid_provider_id("local-1"));
        assert!(!valid_provider_id("-openai"));
        assert!(!valid_provider_id("open ai"));
        assert!(!valid_provider_id("open/ai"));
    }

    #[test]
    fn configure_settings_are_validated_against_the_provider_rules() {
        let rules = vec![
            serde_json::json!({ "field": "region", "type": "select", "label": "Region",
                "options": [{ "value": "global", "label": "Global" }] }),
            serde_json::json!({ "field": "retries", "type": "number", "label": "Retries",
                "minimum": 0.0, "maximum": 5.0 }),
            serde_json::json!({ "field": "name", "type": "input", "label": "Name" }),
            serde_json::json!({ "field": "enabled", "type": "boolean", "label": "Enabled" }),
        ];
        let mut settings = Map::new();
        settings.insert("region".into(), Value::String("global".into()));
        settings.insert("retries".into(), Value::from(2));
        settings.insert("name".into(), Value::String("openflow".into()));
        settings.insert("enabled".into(), Value::Bool(true));
        crate::adapters::media_provider_plugin::validate_provider_settings(&rules, &settings)
            .expect("valid settings");
        settings.insert("source".into(), Value::String("builtin".into()));
        assert!(
            crate::adapters::media_provider_plugin::validate_provider_settings(&rules, &settings)
                .is_err()
        );
        settings.remove("source");
        settings.insert("apiKey".into(), Value::String("sk-plaintext".into()));
        assert!(
            crate::adapters::media_provider_plugin::validate_provider_settings(&rules, &settings)
                .is_err()
        );
    }

    #[test]
    fn builtin_provider_rules_validate_loosely() {
        let rules = vec![serde_json::json!({
            "type": "input",
            "field": "baseUrl",
            "titleKey": "providers.rules.volcengine.baseUrl",
            "value": "https://example.com",
        })];
        let mut settings = Map::new();
        settings.insert(
            "baseUrl".into(),
            Value::String("https://example.com".into()),
        );
        crate::adapters::media_provider_plugin::validate_provider_settings(&rules, &settings)
            .expect("builtin settings");
        settings.insert("unknown".into(), Value::Bool(true));
        assert!(
            crate::adapters::media_provider_plugin::validate_provider_settings(&rules, &settings)
                .is_err()
        );
    }
}

#[cfg(all(test, feature = "test-support"))]
mod app_tests {
    use std::sync::Arc;

    use serde_json::{Map, Value, json};

    use logging::Secret;

    use crate::provider_settings::{hydrate_media_settings, hydrate_text_provider_values};
    use crate::test_support::{ScriptedMediaProvider, TestAppHarness};
    use crate::{
        CostReminder, CredentialKey, MediaProviderChange, MediaProviderSource, ProviderDescriptor,
        SettingsPatch,
    };

    fn scripted_descriptor() -> ProviderDescriptor {
        let mut descriptor = ProviderDescriptor::new("scripted-media", "Scripted Media", "1.0.0");
        descriptor.rules = vec![json!({
            "field": "baseUrl",
            "type": "input",
            "label": "Base URL"
        })];
        descriptor
    }

    async fn harness_with_media_provider() -> TestAppHarness {
        let harness = TestAppHarness::start().await.expect("harness");
        harness.install_media_provider(Arc::new(ScriptedMediaProvider::new(scripted_descriptor())));
        harness
    }

    fn media_plugin_package(plugin: &str, name: &str) -> Vec<u8> {
        let manifest = format!(
            "schema_version = 1\nid = \"{plugin}\"\nname = \"{name}\"\nversion = \"1.0.0\"\nworld = \"media-provider-plugin\"\nwit_version = \"1.0.0\"\n\n[permissions]\nnetwork_origins = [\"https://media.example.com\"]\n\n[contributions]\n[[contributions.media_providers]]\nid = \"example-media\"\n"
        );
        plugins::test_support::package(
            &manifest,
            &plugins::test_support::media_minimal(),
            &[("en", plugins::test_support::MEDIA_LOCALE_EN)],
        )
    }

    async fn configure_plugin_media_provider(
        handle: &crate::AppHandle,
        api_key: &str,
    ) -> crate::MediaProviderSettings {
        let media = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::Configure {
                    provider: "example-media".to_owned(),
                    settings: Map::new(),
                    api_key: Some(api_key.to_owned()),
                    confirm_loopback: false,
                },
            )
            .await
            .expect("configure plugin media provider")
    }

    async fn select_media_plugin(
        handle: &crate::AppHandle,
        installed: &crate::InstalledPlugin,
        change: impl FnOnce(String, plugins::PluginId, String) -> MediaProviderChange,
    ) -> crate::MediaProviderSettings {
        let media = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        handle
            .apply_media_provider_settings(
                media.revision().clone(),
                change(
                    "example-media".to_owned(),
                    installed.plugin().clone(),
                    installed.digest().to_hex(),
                ),
            )
            .await
            .expect("select plugin source")
    }

    fn select_plugin_change(
        provider: String,
        plugin: plugins::PluginId,
        package_digest: String,
    ) -> MediaProviderChange {
        MediaProviderChange::SelectPlugin {
            provider,
            plugin,
            package_digest,
        }
    }

    fn rebind_plugin_change(
        provider: String,
        plugin: plugins::PluginId,
        package_digest: String,
    ) -> MediaProviderChange {
        MediaProviderChange::RebindPlugin {
            provider,
            plugin,
            package_digest,
        }
    }

    fn configure_change(
        settings: Map<String, Value>,
        api_key: Option<String>,
    ) -> MediaProviderChange {
        MediaProviderChange::Configure {
            provider: "scripted-media".to_owned(),
            settings,
            api_key,
            confirm_loopback: false,
        }
    }

    #[tokio::test]
    async fn configure_rejects_non_rule_fields_and_keeps_the_secret_out_of_settings() {
        let harness = harness_with_media_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let revision = media.revision().clone();
        let mut unknown = Map::new();
        unknown.insert("unknown".to_owned(), json!(true));
        let error = handle
            .apply_media_provider_settings(revision.clone(), configure_change(unknown, None))
            .await
            .expect_err("unknown field");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
        let mut plaintext = Map::new();
        plaintext.insert("apiKey".to_owned(), json!("sk-plaintext"));
        let error = handle
            .apply_media_provider_settings(revision.clone(), configure_change(plaintext, None))
            .await
            .expect_err("plaintext secret");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
        let mut valid = Map::new();
        valid.insert("baseUrl".to_owned(), json!("https://media.example.com"));
        let applied = handle
            .apply_media_provider_settings(
                revision,
                configure_change(valid, Some("sk-test-secret".to_owned())),
            )
            .await
            .expect("configure");
        let entry = applied
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "scripted-media")
            .expect("configured provider");
        assert!(entry.is_ready());
        assert!(entry.has_api_key());
        assert_eq!(
            entry.settings().get("baseUrl").and_then(Value::as_str),
            Some("https://media.example.com")
        );
        assert!(entry.settings().get("apiKey").is_none());
        assert!(
            entry
                .settings()
                .values()
                .all(|value| value.as_str() != Some("sk-test-secret"))
        );
        let stored = std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
            .expect("settings file");
        assert!(!stored.contains("sk-test-secret"));
        assert!(stored.contains("apiKeyRef"));
        assert_eq!(
            harness.credentials().value("media-provider:scripted-media"),
            Some("sk-test-secret".to_owned())
        );

        let current = handle.media_provider_settings().await.expect("settings");
        let cleared = handle
            .apply_media_provider_settings(
                current.revision().clone(),
                configure_change(Map::new(), Some(String::new())),
            )
            .await
            .expect("clear secret");
        let entry = cleared
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "scripted-media")
            .expect("configured provider");
        assert!(!entry.has_api_key());
        assert!(!entry.is_ready());
        assert!(entry.missing_fields().iter().any(|field| field == "apiKey"));
        assert!(
            harness
                .credentials()
                .value("media-provider:scripted-media")
                .is_none()
        );
        let cleared = std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
            .expect("settings file");
        assert!(!cleared.contains("sk-test-secret"));
    }

    #[tokio::test]
    async fn clearing_an_optional_rule_removes_it_from_stored_settings() {
        let harness = harness_with_media_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let mut rule_values = Map::new();
        rule_values.insert("baseUrl".to_owned(), json!("https://media.example.com"));
        handle
            .apply_media_provider_settings(
                media.revision().clone(),
                configure_change(rule_values, Some("sk-keep".to_owned())),
            )
            .await
            .expect("configure");
        let current = handle.media_provider_settings().await.expect("settings");
        let cleared = handle
            .apply_media_provider_settings(
                current.revision().clone(),
                configure_change(Map::new(), None),
            )
            .await
            .expect("clear optional rule");
        let entry = cleared
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "scripted-media")
            .expect("configured provider");
        assert!(entry.settings().get("baseUrl").is_none());
        assert!(entry.has_api_key());
    }

    #[tokio::test]
    async fn configure_restores_the_previous_key_when_the_settings_write_fails() {
        let harness = harness_with_media_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let mut rule_values = Map::new();
        rule_values.insert("baseUrl".to_owned(), json!("https://media.example.com"));
        handle
            .apply_media_provider_settings(
                media.revision().clone(),
                configure_change(rule_values.clone(), Some("sk-first".to_owned())),
            )
            .await
            .expect("first configure");
        let current = handle.media_provider_settings().await.expect("settings");
        let settings_path = handle.storage_paths().data().join("settings.json");
        let settings = std::fs::read(&settings_path).expect("settings file");
        std::fs::write(&settings_path, b"{").expect("corrupt settings");
        handle
            .apply_media_provider_settings(
                current.revision().clone(),
                configure_change(rule_values, Some("sk-second".to_owned())),
            )
            .await
            .expect_err("settings write fails");
        assert_eq!(
            harness.credentials().value("media-provider:scripted-media"),
            Some("sk-first".to_owned())
        );
        std::fs::write(&settings_path, &settings).expect("restore settings");
        assert!(!String::from_utf8_lossy(&settings).contains("sk-second"));
    }

    #[tokio::test]
    async fn clearing_a_configured_provider_deletes_its_stored_key() {
        let harness = harness_with_media_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let mut rule_values = Map::new();
        rule_values.insert("baseUrl".to_owned(), json!("https://media.example.com"));
        handle
            .apply_media_provider_settings(
                media.revision().clone(),
                configure_change(rule_values, Some("sk-clear".to_owned())),
            )
            .await
            .expect("configure");
        assert_eq!(
            harness.credentials().value("media-provider:scripted-media"),
            Some("sk-clear".to_owned())
        );
        let current = handle.media_provider_settings().await.expect("settings");
        let cleared = handle
            .apply_media_provider_settings(
                current.revision().clone(),
                MediaProviderChange::Clear {
                    provider: "scripted-media".to_owned(),
                },
            )
            .await
            .expect("clear");
        let entry = cleared
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "scripted-media")
            .expect("test provider remains registered");
        assert!(!entry.has_api_key());
        assert!(!entry.is_plugin_sourced());
        assert!(
            harness
                .credentials()
                .value("media-provider:scripted-media")
                .is_none()
        );
        let stored = std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
            .expect("settings file");
        assert!(!stored.contains("sk-clear"));
        assert!(!stored.contains("scripted-media"));
    }

    #[tokio::test]
    async fn selecting_an_unknown_plugin_source_is_rejected() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let error = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::SelectPlugin {
                    provider: "ghost".to_owned(),
                    plugin: plugins::PluginId::parse("example.ghost").expect("plugin id"),
                    package_digest: "0".repeat(64),
                },
            )
            .await
            .expect_err("unknown plugin");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
        let after = handle.media_provider_settings().await.expect("settings");
        assert_eq!(after.revision(), media.revision());
        assert!(
            after
                .providers()
                .iter()
                .all(|entry| entry.descriptor().id != "ghost")
        );
    }

    #[tokio::test]
    async fn selecting_a_plugin_source_checks_the_contribution_digest_and_retries_stale_revision() {
        let harness = TestAppHarness::start().await.expect("harness");
        let installed = harness
            .install_plugin_fixture("example.media")
            .await
            .expect("plugin");
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        for (provider, digest) in [
            ("not-a-contribution".to_owned(), installed.digest().to_hex()),
            ("example-media".to_owned(), "0".repeat(64)),
        ] {
            let error = handle
                .apply_media_provider_settings(
                    media.revision().clone(),
                    MediaProviderChange::SelectPlugin {
                        provider,
                        plugin: installed.plugin().clone(),
                        package_digest: digest,
                    },
                )
                .await
                .expect_err("invalid contribution or digest");
            assert_eq!(error.code().as_str(), "providers.invalid_config");
        }
        let settings = handle.settings().await.expect("settings");
        handle
            .update_settings(
                settings.revision().clone(),
                SettingsPatch::new(Map::new()).with_value("selectionProbe", json!(true)),
            )
            .await
            .expect("settings write");
        let applied = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::SelectPlugin {
                    provider: "example-media".to_owned(),
                    plugin: installed.plugin().clone(),
                    package_digest: installed.digest().to_hex(),
                },
            )
            .await
            .expect("select after stale revision");
        let entry = applied
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("selected provider");
        assert!(entry.is_plugin_sourced());
        match entry.source() {
            MediaProviderSource::Plugin { plugin, digest, .. } => {
                assert_eq!(plugin, installed.plugin());
                assert_eq!(digest, &installed.digest().to_hex());
            }
            other => panic!("unexpected source: {other:?}"),
        }
        let settings = handle.settings().await.expect("settings");
        assert_eq!(applied.revision(), settings.revision());
        assert_eq!(settings.value("selectionProbe"), Some(&json!(true)));
    }

    #[tokio::test]
    async fn a_missing_plugin_source_stays_visible_and_keeps_its_configuration() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let settings = handle.settings().await.expect("settings");
        let patch = SettingsPatch::new(Map::new()).with_path(
            vec![
                "settings".to_owned(),
                "mediaProviderConfigs".to_owned(),
                "ghost".to_owned(),
            ],
            json!({
                "source": {
                    "kind": "plugin",
                    "plugin": "example.ghost",
                    "provider": "ghost",
                    "digest": "0".repeat(64),
                },
                "region": "global",
            }),
        );
        handle
            .update_settings(settings.revision().clone(), patch)
            .await
            .expect("settings");
        let media = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        let entry = media
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "ghost")
            .expect("disabled source entry");
        match entry.source() {
            MediaProviderSource::Unavailable { reason } => {
                assert_eq!(reason.code().as_str(), "providers.source_disabled");
            }
            other => panic!("unexpected source: {other:?}"),
        }
        assert!(entry.is_plugin_sourced());
        assert!(!entry.is_ready());
        assert_eq!(
            entry.settings().get("region").and_then(Value::as_str),
            Some("global")
        );
    }

    #[tokio::test]
    async fn a_failed_plugin_provider_stays_deletable() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let settings = handle.settings().await.expect("settings");
        let patch = SettingsPatch::new(Map::new()).with_path(
            vec![
                "settings".to_owned(),
                "mediaProviderConfigs".to_owned(),
                "broken".to_owned(),
            ],
            json!({
                "source": {
                    "kind": "plugin",
                    "plugin": "not a plugin id",
                    "provider": "broken",
                    "digest": "0".repeat(64),
                },
                "region": "global",
            }),
        );
        handle
            .update_settings(settings.revision().clone(), patch)
            .await
            .expect("settings");
        let media = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        let entry = media
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "broken")
            .expect("failed plugin entry");
        match entry.source() {
            MediaProviderSource::Unavailable { reason } => {
                assert_eq!(reason.code().as_str(), "providers.invalid_config");
            }
            other => panic!("unexpected source: {other:?}"),
        }
        assert!(entry.is_plugin_sourced());
        assert!(!entry.is_ready());
    }

    #[tokio::test]
    async fn rebinding_an_uninstalled_plugin_source_keeps_settings_and_key() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let original = harness
            .install_plugin_package(media_plugin_package("example.media-a", "Media A"))
            .await
            .expect("install original");
        select_media_plugin(&handle, &original, select_plugin_change).await;
        configure_plugin_media_provider(&handle, "sk-rebind").await;
        let settings = handle.settings().await.expect("settings");
        let patch = SettingsPatch::new(Map::new()).with_path(
            vec![
                "settings".to_owned(),
                "mediaProviderConfigs".to_owned(),
                "example-media".to_owned(),
                "region".to_owned(),
            ],
            json!("global"),
        );
        handle
            .update_settings(settings.revision().clone(), patch)
            .await
            .expect("seed provider setting");
        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .uninstall_plugin(crate::PluginUninstallRequest::new(
                original.plugin().clone(),
                generation,
            ))
            .await
            .expect("uninstall original");
        let disabled = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        let entry = disabled
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("disabled provider");
        match entry.source() {
            MediaProviderSource::Unavailable { reason } => {
                assert_eq!(reason.code().as_str(), "providers.source_disabled");
            }
            other => panic!("unexpected source: {other:?}"),
        }
        assert!(entry.is_plugin_sourced());
        let replacement = harness
            .install_plugin_package(media_plugin_package("example.media-b", "Media B"))
            .await
            .expect("install replacement");
        let rebound = select_media_plugin(&handle, &replacement, select_plugin_change).await;
        let entry = rebound
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("rebound provider");
        assert!(entry.is_plugin_sourced());
        match entry.source() {
            MediaProviderSource::Plugin { plugin, digest, .. } => {
                assert_eq!(plugin, replacement.plugin());
                assert_eq!(digest, &replacement.digest().to_hex());
            }
            other => panic!("unexpected source: {other:?}"),
        }
        let stored: Value = serde_json::from_str(
            &std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
                .expect("settings file"),
        )
        .expect("settings json");
        let config = &stored["settings"]["mediaProviderConfigs"]["example-media"];
        assert_eq!(config["source"]["plugin"], json!("example.media-b"));
        assert_eq!(
            config["source"]["digest"],
            json!(replacement.digest().to_hex())
        );
        assert_eq!(config["region"], json!("global"));
        assert!(config.get("apiKeyRef").is_some());
        assert_eq!(
            harness.credentials().value("media-provider:example-media"),
            Some("sk-rebind".to_owned())
        );
        assert!(!stored.to_string().contains("sk-rebind"));
    }

    #[tokio::test]
    async fn switching_from_an_installed_plugin_requires_confirmation() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let first = harness
            .install_plugin_package(media_plugin_package("example.media-a", "Media A"))
            .await
            .expect("install first");
        let second = harness
            .install_plugin_package(media_plugin_package("example.media-b", "Media B"))
            .await
            .expect("install second");
        select_media_plugin(&handle, &first, select_plugin_change).await;
        configure_plugin_media_provider(&handle, "sk-confirm").await;
        let media = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        let error = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::SelectPlugin {
                    provider: "example-media".to_owned(),
                    plugin: second.plugin().clone(),
                    package_digest: second.digest().to_hex(),
                },
            )
            .await
            .expect_err("unconfirmed switch");
        assert_eq!(error.code().as_str(), "providers.invalid_config");
        let unchanged = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        assert_eq!(unchanged.revision(), media.revision());
        let entry = unchanged
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("configured provider");
        assert!(entry.is_plugin_sourced());
        match entry.source() {
            MediaProviderSource::Plugin { plugin, .. } => {
                assert_eq!(plugin, first.plugin());
            }
            other => panic!("unexpected source: {other:?}"),
        }
        let rebound = select_media_plugin(&handle, &second, rebind_plugin_change).await;
        let entry = rebound
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("rebound provider");
        assert!(entry.is_plugin_sourced());
        match entry.source() {
            MediaProviderSource::Plugin { plugin, digest, .. } => {
                assert_eq!(plugin, second.plugin());
                assert_eq!(digest, &second.digest().to_hex());
            }
            other => panic!("unexpected source: {other:?}"),
        }
        let stored: Value = serde_json::from_str(
            &std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
                .expect("settings file"),
        )
        .expect("settings json");
        let config = &stored["settings"]["mediaProviderConfigs"]["example-media"];
        assert!(config.get("apiKeyRef").is_some());
        assert_eq!(
            harness.credentials().value("media-provider:example-media"),
            Some("sk-confirm".to_owned())
        );
    }

    #[tokio::test]
    async fn clearing_a_plugin_sourced_provider_removes_its_configuration_and_key() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let installed = harness
            .install_plugin_package(media_plugin_package("example.media-a", "Media A"))
            .await
            .expect("install");
        select_media_plugin(&handle, &installed, select_plugin_change).await;
        configure_plugin_media_provider(&handle, "sk-clear-plugin").await;
        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .uninstall_plugin(crate::PluginUninstallRequest::new(
                installed.plugin().clone(),
                generation,
            ))
            .await
            .expect("uninstall");
        let media = handle
            .media_provider_settings()
            .await
            .expect("media settings");
        let entry = media
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "example-media")
            .expect("disabled plugin provider");
        assert!(entry.is_plugin_sourced());
        let cleared = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::Clear {
                    provider: "example-media".to_owned(),
                },
            )
            .await
            .expect("clear provider");
        assert!(
            cleared
                .providers()
                .iter()
                .all(|entry| entry.descriptor().id != "example-media")
        );
        assert_eq!(
            harness.credentials().value("media-provider:example-media"),
            None
        );
        let stored = std::fs::read_to_string(handle.storage_paths().data().join("settings.json"))
            .expect("settings file");
        assert!(!stored.contains("example-media"));
        assert!(!stored.contains("sk-clear-plugin"));
    }

    fn loopback_descriptor() -> ProviderDescriptor {
        let mut descriptor = ProviderDescriptor::new("loopback-media", "Loopback Media", "1.2.0");
        descriptor.rules = vec![json!({
            "field": "baseUrl",
            "type": "input",
            "label": "Client address",
            "required": true
        })];
        descriptor.requires_secret = false;
        descriptor.requires_loopback_confirmation = true;
        descriptor
    }

    async fn harness_with_loopback_provider() -> TestAppHarness {
        let harness = TestAppHarness::start().await.expect("harness");
        harness.install_media_provider(Arc::new(ScriptedMediaProvider::new(loopback_descriptor())));
        harness
    }

    fn loopback_change(base_url: &str, confirm_loopback: bool) -> MediaProviderChange {
        let mut settings = Map::new();
        settings.insert("baseUrl".to_owned(), json!(base_url));
        MediaProviderChange::Configure {
            provider: "loopback-media".to_owned(),
            settings,
            api_key: None,
            confirm_loopback,
        }
    }

    fn stored_loopback(entry: &crate::MediaProviderEntry) -> Option<&str> {
        entry
            .settings()
            .get("loopbackOrigin")
            .and_then(Value::as_str)
    }

    #[tokio::test]
    async fn loopback_confirmation_writes_the_grant_only_with_consent() {
        let harness = harness_with_loopback_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let revision = media.revision().clone();
        let error = handle
            .apply_media_provider_settings(
                revision.clone(),
                loopback_change("http://127.0.0.1:8295", false),
            )
            .await
            .expect_err("confirmation required");
        assert_eq!(
            error.code().as_str(),
            "providers.loopback_confirmation_required"
        );
        assert_eq!(
            error.params().get("origin"),
            Some(&crate::ParamValue::Text("http://127.0.0.1:8295".to_owned()))
        );
        let unchanged = handle.media_provider_settings().await.expect("settings");
        assert!(
            unchanged
                .providers()
                .iter()
                .all(|entry| stored_loopback(entry).is_none())
        );

        let applied = handle
            .apply_media_provider_settings(
                revision,
                loopback_change("http://localhost:8295/", true),
            )
            .await
            .expect("confirmed save");
        let entry = applied
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "loopback-media")
            .expect("provider");
        assert_eq!(stored_loopback(entry), Some("http://127.0.0.1:8295"));

        let error = handle
            .apply_media_provider_settings(
                applied.revision().clone(),
                loopback_change("http://127.0.0.1:9000", false),
            )
            .await
            .expect_err("changed origin needs confirmation");
        assert_eq!(
            error.code().as_str(),
            "providers.loopback_confirmation_required"
        );

        let error = handle
            .apply_media_provider_settings(
                applied.revision().clone(),
                loopback_change("http://192.168.1.4:9000/", true),
            )
            .await
            .expect_err("invalid origin");
        assert_eq!(error.code().as_str(), "providers.loopback_invalid_origin");
    }

    #[tokio::test]
    async fn loopback_grant_survives_unchanged_saves_and_clears() {
        let harness = harness_with_loopback_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let applied = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                loopback_change("http://127.0.0.1:8295", true),
            )
            .await
            .expect("first save");
        let applied = handle
            .apply_media_provider_settings(
                applied.revision().clone(),
                loopback_change("http://127.0.0.1:8295", false),
            )
            .await
            .expect("same origin saves without a second confirmation");
        let entry = applied
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "loopback-media")
            .expect("provider");
        assert_eq!(stored_loopback(entry), Some("http://127.0.0.1:8295"));

        let cleared = handle
            .apply_media_provider_settings(
                applied.revision().clone(),
                MediaProviderChange::Clear {
                    provider: "loopback-media".to_owned(),
                },
            )
            .await
            .expect("clear provider");
        let entry = cleared
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "loopback-media")
            .expect("provider");
        assert!(stored_loopback(entry).is_none());
    }

    #[tokio::test]
    async fn empty_api_key_still_hydrates_from_api_key_ref() {
        let harness = harness_with_loopback_provider().await;
        let handle = harness.handle();
        let text_key = CredentialKey::text_provider("custom-text").expect("text key");
        handle
            .stage_credential(&text_key, &Secret::new("text-secret".to_owned()))
            .expect("stage text credential");
        let hydrated_text = hydrate_text_provider_values(
            &handle,
            vec![serde_json::json!({
                "id": "custom-text",
                "apiKey": "",
                "apiKeyRef": text_key.reference(),
            })],
        );
        assert_eq!(
            hydrated_text[0].get("apiKey").and_then(Value::as_str),
            Some("text-secret")
        );

        let media_key = CredentialKey::media_provider("loopback-media").expect("media key");
        handle
            .stage_credential(&media_key, &Secret::new("media-secret".to_owned()))
            .expect("stage media credential");
        let mut settings = Map::new();
        settings.insert(
            "mediaProviderConfigs".to_owned(),
            serde_json::json!({
                "loopback-media": {
                    "apiKey": "   ",
                    "apiKeyRef": media_key.reference(),
                }
            }),
        );
        let hydrated_media = hydrate_media_settings(&handle, &settings).expect("hydrate media");
        assert_eq!(
            hydrated_media["mediaProviderConfigs"]["loopback-media"]["apiKey"].as_str(),
            Some("media-secret")
        );
    }

    #[tokio::test]
    async fn configure_blocks_source_overwrite_and_rejects_invalid_cost_reminder() {
        let harness = harness_with_loopback_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let mut forged = Map::new();
        forged.insert(
            "source".to_owned(),
            serde_json::json!({"pluginId": "evil.plugin"}),
        );
        forged.insert(
            "baseUrl".to_owned(),
            Value::String("http://127.0.0.1:8295".to_owned()),
        );
        let rejected = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::Configure {
                    provider: "loopback-media".to_owned(),
                    api_key: None,
                    settings: forged,
                    confirm_loopback: true,
                },
            )
            .await
            .expect_err("source is a reserved field");
        assert_eq!(rejected.code().as_str(), "providers.invalid_config");

        let mut settings = Map::new();
        settings.insert(
            "baseUrl".to_owned(),
            Value::String("http://127.0.0.1:8295".to_owned()),
        );
        let applied = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::Configure {
                    provider: "loopback-media".to_owned(),
                    api_key: None,
                    settings,
                    confirm_loopback: true,
                },
            )
            .await
            .expect("configure");
        let entry = applied
            .providers()
            .iter()
            .find(|entry| entry.descriptor().id == "loopback-media")
            .expect("provider");
        assert!(!entry.settings().contains_key("source"));
        assert!(!entry.settings().contains_key("apiKeyRef"));

        let negative = handle
            .apply_media_provider_settings(
                applied.revision().clone(),
                MediaProviderChange::SetCostReminder {
                    provider: "loopback-media".to_owned(),
                    reminder: CostReminder::new(true, -5.0),
                },
            )
            .await
            .expect_err("negative cost reminder rejected");
        assert_eq!(negative.code().as_str(), "providers.invalid_cost_reminder");

        let nan = handle
            .apply_media_provider_settings(
                applied.revision().clone(),
                MediaProviderChange::SetCostReminder {
                    provider: "loopback-media".to_owned(),
                    reminder: CostReminder::new(true, f64::NAN),
                },
            )
            .await
            .expect_err("nan cost reminder rejected");
        assert_eq!(nan.code().as_str(), "providers.invalid_cost_reminder");
    }

    #[tokio::test]
    async fn rotating_media_provider_api_key_invalidates_cached_media_snapshot() {
        let harness = harness_with_loopback_provider().await;
        let handle = harness.handle();
        let media = handle.media_provider_settings().await.expect("settings");
        let mut settings = Map::new();
        settings.insert(
            "baseUrl".to_owned(),
            Value::String("http://127.0.0.1:8295".to_owned()),
        );
        let first = handle
            .apply_media_provider_settings(
                media.revision().clone(),
                MediaProviderChange::Configure {
                    provider: "loopback-media".to_owned(),
                    api_key: Some("sk-first".to_owned()),
                    settings: settings.clone(),
                    confirm_loopback: true,
                },
            )
            .await
            .expect("first configure");
        let first_snapshot = handle.media_snapshot().await.expect("first snapshot");
        let second = handle
            .apply_media_provider_settings(
                first.revision().clone(),
                MediaProviderChange::Configure {
                    provider: "loopback-media".to_owned(),
                    api_key: Some("sk-second".to_owned()),
                    settings,
                    confirm_loopback: true,
                },
            )
            .await
            .expect("second configure");
        assert_eq!(second.revision(), first.revision());
        let second_snapshot = handle.media_snapshot().await.expect("second snapshot");
        assert!(!Arc::ptr_eq(&first_snapshot, &second_snapshot));
    }
}
