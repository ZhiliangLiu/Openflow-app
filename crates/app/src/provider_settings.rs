use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use logging::Secret;
use providers::{
    MediaCheckpoint, MediaClient, ProviderConfig, ProviderError, TaskCheckpointSink, TextClient,
    model_limits, model_reasoning, provider_config_from_value,
};
use serde_json::{Map, Value};
use types::{CancellationToken, ErrorCode, TaskId};
use workspace::{Workspace, WorkspaceRoot};

use crate::adapters::media_provider_plugin::{
    assemble_media_registry, load_or_create_connection_key,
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
                    provider = %draft.config.id,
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
                    provider = %draft.config.id,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "app.model_discovery_finished"
                ),
                Err(error) => logging::warn!(
                    task_id = %task_id,
                    provider = %draft.config.id,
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
                prepare_media_provider_write(&store, &change)?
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
                    match &change {
                        MediaProviderChange::Configure { provider, .. } => {
                            logging::info!(provider = %provider, "app.provider_settings_updated");
                        }
                        MediaProviderChange::Clear { provider } => {
                            logging::info!(provider = %provider, "app.provider_settings_cleared");
                        }
                        _ => {}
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
                provider = %provider,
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

async fn balance_inner(
    app: &AppHandle,
    provider: &str,
    fresh: bool,
    cancel: CancellationToken,
) -> Result<ProviderBalanceSnapshot, AppError> {
    let root = data_root(app).await?;
    let data_workspace = Workspace::new(root.clone());
    let key = load_or_create_connection_key(&data_workspace).await?;
    let settings = app.0.settings.as_ref().map(|store| store.snapshot());
    let hydrated = settings
        .as_ref()
        .map(|settings| hydrate_media_settings(app, settings))
        .transpose()?;
    let plugins = app.0.media.plugins_snapshot();
    let assembled = assemble_media_registry(&root, hydrated.as_ref(), &key, &plugins).await?;
    let identity = assembled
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
    let client = MediaClient::new(
        assembled.registry,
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
            let has_api_key = resolve_api_key(handle, &value)
                .ok()
                .flatten()
                .is_some_and(|secret| !secret.expose().is_empty());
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
                    provider = value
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
                provider = %config.id,
                error.code = "providers.invalid_config",
                "app.text_model_choices_skipped_a_duplicate_provider"
            );
            continue;
        }
        seen.push(config.id.clone());
        let connection_revision = connection_digest(&config, secret.expose());
        for model in &config.models {
            let limits = model_limits(&config.id, model);
            let reasoning = model_reasoning(&config.id, model, config.protocol);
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
    let data_workspace = Workspace::new(root.clone());
    let key = load_or_create_connection_key(&data_workspace).await?;
    let snapshot = store.snapshot();
    let hydrated = hydrate_media_settings(app, &snapshot)?;
    let plugins = app.0.media.plugins_snapshot();
    let assembled = assemble_media_registry(&root, Some(&hydrated), &key, &plugins).await?;
    let configs = media_provider_map(&snapshot);
    let reminders = media_reminder_map(&snapshot);
    let providers = assembled
        .registry
        .list_providers()
        .into_iter()
        .map(|descriptor| {
            let settings = configs.get(&descriptor.id).cloned().unwrap_or_default();
            let has_api_key = resolve_api_key(app, &Value::Object(settings.clone()))
                .ok()
                .flatten()
                .is_some_and(|secret| !secret.expose().is_empty());
            let filtered = settings
                .iter()
                .filter(|(key, _)| !is_secret_key(key))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<Map<String, Value>>();
            let reminder = reminder_from(reminders.get(&descriptor.id));
            MediaProviderEntry {
                available_models: descriptor
                    .models
                    .iter()
                    .map(|model| model.id.clone())
                    .collect(),
                descriptor,
                settings: filtered,
                has_api_key,
                cost_reminder: reminder,
            }
        })
        .collect();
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

fn media_provider_map(settings: &Map<String, Value>) -> BTreeMap<String, Map<String, Value>> {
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

fn prepare_media_provider_write<'a>(
    store: &workspace::SettingsStore,
    change: &'a MediaProviderChange,
) -> Result<Option<(Vec<&'a str>, Value, Option<PendingCredentialOp>)>, AppError> {
    let write = match change {
        MediaProviderChange::Configure {
            provider,
            settings,
            api_key,
        } => {
            if provider.trim().is_empty() {
                return Err(provider_error("providers.invalid_config"));
            }
            let snapshot = store.snapshot();
            let mut existing = media_provider_map(&snapshot)
                .get(provider)
                .cloned()
                .unwrap_or_default();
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
            for (key, value) in settings {
                if !is_secret_key(key) && key != "apiKeyRef" {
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
        MediaProviderChange::SetCostReminder { provider, reminder } => (
            vec!["settings", "mediaCostReminders", provider.as_str()],
            serde_json::json!({
                "remindersEnabled": reminder.enabled,
                "reminderAmount": reminder.amount,
            }),
            None,
        ),
        MediaProviderChange::RemoveLegacy { .. } => return Ok(None),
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
    object.remove("apiKey");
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
        if value.get("apiKey").is_some() {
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
                error.code = %error.code(),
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
        let Some(object) = config.as_object_mut() else {
            continue;
        };
        if object.contains_key("apiKey") {
            continue;
        }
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
    Ok(WorkspaceRoot::open(&handle.0.data_directory).await?)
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
}
