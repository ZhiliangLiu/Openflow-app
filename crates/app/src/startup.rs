use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::*;

pub struct App {
    handle: AppHandle,
    logs: Option<LogHandle>,
    log_guard: Option<LogGuard>,
}

impl App {
    pub async fn start(config: AppConfig, ports: PlatformPorts) -> Result<Self, AppError> {
        let runtime = config
            .runtime()
            .cloned()
            .or_else(|| tokio::runtime::Handle::try_current().ok())
            .ok_or_else(|| app_error("app.runtime_unavailable"))?;
        let task = runtime.spawn(Self::start_inner(config, ports, runtime.clone()));
        task.await.map_err(join_error)?
    }

    async fn start_inner(
        config: AppConfig,
        ports: PlatformPorts,
        runtime: tokio::runtime::Handle,
    ) -> Result<Self, AppError> {
        let started = std::time::Instant::now();
        let environment = crate::directories::DirectoryEnvironment::current();
        let startup_directory = crate::directories::startup_directory(&environment);
        let installation = WorkspaceRoot::open(&config.installation_directory).await?;
        let log_config = config
            .log_config
            .clone()
            .with_events(agent::LOG_EVENTS)
            .with_events(providers::LOG_EVENTS)
            .with_events(connectors::LOG_EVENTS)
            .with_events(workspace::LOG_EVENTS)
            .with_events(canvas::LOG_EVENTS)
            .with_events(plugins::LOG_EVENTS)
            .with_events(media::LOG_EVENTS)
            .with_events(crate::LOG_EVENTS);
        let logging = runtime
            .spawn_blocking(move || logging::init(log_config))
            .await
            .map_err(join_error);
        let (logs, log_guard, logging_error) = match logging {
            Ok(Ok((logs, guard))) => (Some(logs), Some(guard), None),
            Ok(Err(error)) => (None, None, Some(logging_failure(&startup_directory, error))),
            Err(error) => (None, None, Some(logging_worker_failure(error))),
        };
        let (lock_directory, lock_error) = match config.lock_directory.clone() {
            Some(directory) => (directory, None),
            None => match crate::directories::lock_directory(&environment) {
                Ok(directory) => (directory, None),
                Err(error) => (PathBuf::new(), Some(error)),
            },
        };
        let plugin_storage = match &lock_error {
            Some(_) => Err(app_error("app.lock_directory_unavailable")),
            None => {
                crate::adapters::plugin_host::DataPluginStorage::open(
                    &config.data_directory,
                    &lock_directory,
                )
                .await
            }
        };
        let (settings, registry, settings_error) =
            match workspace::SettingsStore::open(&config.data_directory).await {
                Ok(settings) => {
                    let registry = ProjectRegistry::new(settings.clone());
                    match registry.recent().and_then(|_| registry.current()) {
                        Ok(_) => (Some(settings), Some(registry), None),
                        Err(error) => (Some(settings), None, Some(error.into())),
                    }
                }
                Err(error) => (None, None, Some(error.into())),
            };
        let data_root = WorkspaceRoot::open_or_create(&config.data_directory)
            .await
            .ok();
        let (events, _) = broadcast::channel(256);
        let storage = StoragePaths::from_app_config(&config);
        let semantic_settings = settings.as_ref().map(|store| store.snapshot());
        let reopen_last_project = semantic_settings
            .as_ref()
            .is_some_and(|settings| restore_last_project(settings));
        let ports = crate::media_generation::install_semantic_media_ports(
            ports,
            &config.data_directory,
            semantic_settings.as_ref(),
        )
        .await;
        let audio_staging_directory =
            crate::media_generation::audio_conversion_staging_root(&config.data_directory);
        if let Err(error) = WorkspaceRoot::open_or_create(&audio_staging_directory).await {
            logging::warn!(
                error.code = %error.code(),
                "app.audio_conversion_staging_root_unavailable"
            );
        }
        let credentials = config.credential_store.clone().unwrap_or_else(|| {
            Arc::new(crate::credentials::FileCredentialStore::new(
                config.data_directory.join("credentials.json"),
                Some(Arc::new(crate::credentials::SystemCredentialStore::new())
                    as Arc<dyn CredentialStore>),
            ))
        });
        let updates = Arc::new(crate::updates::UpdateCoordinator::new(
            config.update_config.clone(),
        ));
        let user_directory = config
            .user_directory
            .clone()
            .or_else(|| crate::directories::current_user_openflow_directory().ok());
        let handle = AppHandle(Arc::new(Shared {
            runtime,
            installation,
            data_directory: config.data_directory.clone(),
            data_root,
            user_directory,
            user_root: OnceLock::new(),
            storage,
            startup_directory: startup_directory.as_ref().ok().cloned(),
            lock_directory,
            lock_error,
            ports,
            credentials,
            updates,
            registry,
            settings,
            logs: logs.clone(),
            media: Arc::new(crate::media_generation::MediaCoordinator::new()),
            generating_nodes: Arc::default(),
            plugins: Arc::new(crate::plugins_runtime::PluginCoordinator::new()),
            agent: Arc::new(crate::adapters::session_store::AgentCoordinator::new()),
            clipboard: StateMutex::new(None),
            clipboard_lock: Mutex::new(()),
            settings_error: settings_error.clone(),
            lifecycle: Mutex::new(()),
            personalization_lock: Mutex::new(()),
            connector_settings_lock: Mutex::new(()),
            balance_cache: StateMutex::new(Default::default()),
            quote_cache: StateMutex::new(Default::default()),
            prompt_readbacks: StateMutex::new(Default::default()),
            media_loopback_downloads: config.media_loopback_downloads,
            audio_conversion_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            audio_staging_directory,
            media_registry: crate::adapters::media_provider_plugin::MediaRegistryService::new(),
            #[cfg(feature = "test-support")]
            scripted_text: StateMutex::new(None),
            state: StateMutex::new(State {
                project: None,
                closing: false,
                closed: false,
                sequence: 0,
                next_id: 0,
                events: Some(events),
                unavailable: Vec::new(),
                tasks: crate::tasks::TaskRegistry::default(),
                refused_legacy_project: None,
            }),
        }));
        if let Some(error) = logging_error {
            handle.state().capability_unavailable(error);
        }
        if let Err(error) = startup_directory {
            handle.state().capability_unavailable(error);
        }
        if let Some(error) = &handle.0.lock_error {
            handle.state().capability_unavailable(error.clone());
        }
        if let Some(error) = settings_error {
            handle.state().capability_unavailable(error);
        }
        if reopen_last_project && let Some(registry) = &handle.0.registry {
            match registry.current() {
                Ok(Some(project)) => {
                    let location = ProjectLocation::new(project.directory().to_path_buf());
                    match handle.open_semantic_project(location).await {
                        Ok(_) => {}
                        Err(error) if error.code().as_str() == "project_model.legacy_project" => {
                            logging::warn!(
                                error.code = %error.code(),
                                "app.remembered_project_is_a_legacy_project"
                            );
                            handle.state().refused_legacy_project =
                                Some(project.directory().to_path_buf());
                            handle.state().capability_unavailable(error);
                        }
                        Err(error) => handle.state().capability_unavailable(error),
                    }
                }
                Ok(None) => {}
                Err(error) => handle.state().capability_unavailable(error.into()),
            }
        }
        if let Err(error) = handle.0.plugins.start(&handle, plugin_storage).await {
            handle.state().capability_unavailable(error);
        }
        logging::info!(
            duration_ms = started.elapsed().as_millis() as u64,
            "app.started"
        );
        Ok(Self {
            handle,
            logs,
            log_guard,
        })
    }

    pub fn handle(&self) -> AppHandle {
        self.handle.clone()
    }

    pub async fn shutdown(&mut self) -> Result<FlushOutcome, AppError> {
        let started = std::time::Instant::now();
        let close_result = self.handle.close(true).await;
        let handle = self.handle.clone();
        let teardown = self
            .handle
            .on_runtime(async move {
                handle.cancel_all_tasks_on_shutdown();
                handle.0.plugins.on_shutdown().await;
                handle.0.agent.on_shutdown().await;
                handle.0.media.on_shutdown().await;
                if let Err(error) = handle.close_connector_clients().await {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.connector_clients_shutdown_failed"
                    );
                }
                Ok(())
            })
            .await;
        close_result?;
        teardown?;
        let Some(logs) = self.logs.take() else {
            return Ok(FlushOutcome::Degraded);
        };
        let guard = self.log_guard.take();
        let runtime = self.handle.0.runtime.clone();
        logging::info!(
            duration_ms = started.elapsed().as_millis() as u64,
            "app.stopped"
        );
        runtime
            .spawn_blocking(move || {
                let outcome = logs.flush(Duration::from_secs(2));
                drop(guard);
                outcome
            })
            .await
            .map_err(join_error)
    }
}

fn logging_failure(
    startup_directory: &Result<PathBuf, AppError>,
    error: logging::LogError,
) -> AppError {
    let failure =
        AppError::builder(ErrorCode::from_static("app.logging_unavailable")).source(error);
    if let Ok(directory) = startup_directory
        && let Err(write_error) =
            logging::record_startup_failure(directory, env!("CARGO_PKG_VERSION"), error)
    {
        return failure.source(write_error).build();
    }
    failure.build()
}

fn logging_worker_failure(error: AppError) -> AppError {
    AppError::builder(ErrorCode::from_static("app.logging_unavailable"))
        .source(error)
        .build()
}

fn restore_last_project(settings: &Map<String, Value>) -> bool {
    let root = settings
        .get("settings")
        .and_then(Value::as_object)
        .unwrap_or(settings);
    root.get("general")
        .and_then(|general| general.get("restoreLastProject"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

impl AppHandle {
    pub async fn settings(&self) -> Result<Settings, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            match &handle.0.settings {
                Some(store) => Ok(Settings {
                    revision: store.revision(),
                    values: store.snapshot(),
                }),
                None => Err(handle
                    .0
                    .settings_error
                    .clone()
                    .unwrap_or_else(|| app_error("app.settings_unavailable"))),
            }
        })
        .await
    }

    pub async fn update_settings(
        &self,
        expected: SettingsRevision,
        patch: SettingsPatch,
    ) -> Result<Settings, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let store = match &handle.0.settings {
                Some(store) => store,
                None => {
                    return Err(handle
                        .0
                        .settings_error
                        .clone()
                        .unwrap_or_else(|| app_error("app.settings_unavailable")));
                }
            };
            let mut changes = Vec::with_capacity(patch.values().len() + patch.paths().len());
            for (key, value) in patch.values() {
                changes.push((vec![key.clone()], value.clone()));
            }
            for (path, value) in patch.paths() {
                if path.is_empty() || path.iter().any(String::is_empty) {
                    return Err(WorkspaceError::InvalidSettingsValue.into());
                }
                changes.push((path.clone(), value.clone()));
            }
            store
                .set_many_if(&expected, changes)
                .await
                .map_err(|error| match error {
                    WorkspaceError::Conflict => app_error("app.conflict"),
                    other => other.into(),
                })?;
            let updated = Settings {
                revision: store.revision(),
                values: store.snapshot(),
            };
            handle.state().emit(AppEvent::SettingsChanged {
                settings: updated.clone(),
            });
            Ok(updated)
        })
        .await
    }

    pub fn logs(&self) -> LogsHandle {
        LogsHandle {
            handle: self.0.logs.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, Value};

    async fn test_app() -> (tempfile::TempDir, App, AppHandle) {
        let temp = tempfile::tempdir().expect("temp");
        let data = temp.path().join("data");
        let install = temp.path().join("install");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&install).expect("install");
        let config = AppConfig::new(
            data,
            install,
            LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
        )
        .with_lock_directory(temp.path().join("locks"))
        .with_runtime(tokio::runtime::Handle::current());
        let app = App::start(config, PlatformPorts::default())
            .await
            .expect("start");
        let handle = app.handle();
        (temp, app, handle)
    }

    #[tokio::test]
    async fn startup_opens_the_data_root_for_reuse() {
        let (_temp, mut app, handle) = test_app().await;
        assert!(handle.0.data_root.is_some());
        let first = handle.data_root().await.expect("data root");
        let second = handle.data_root().await.expect("data root");
        assert_eq!(first.path(), second.path());
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn update_settings_applies_root_and_nested_paths_atomically() {
        let (_temp, mut app, handle) = test_app().await;
        let settings = handle.settings().await.expect("settings");
        let stale = settings.revision().clone();
        let patch = SettingsPatch::new(Map::from_iter([(
            "unknownRoot".to_owned(),
            Value::Bool(true),
        )]))
        .with_path(
            vec!["settings".into(), "ui".into(), "theme".into()],
            Value::String("dark".into()),
        );
        let updated = handle
            .update_settings(settings.revision().clone(), patch)
            .await
            .expect("update");
        let settings = updated
            .value("settings")
            .and_then(Value::as_object)
            .expect("settings");
        assert_eq!(settings["ui"]["theme"], "dark");
        assert_eq!(updated.value("unknownRoot"), Some(&Value::Bool(true)));

        let empty = handle
            .update_settings(
                updated.revision().clone(),
                SettingsPatch::default().with_path(Vec::new(), Value::Null),
            )
            .await
            .expect_err("empty path");
        assert_eq!(empty.code().as_str(), "workspace.invalid_settings_value");
        let empty_segment = handle
            .update_settings(
                updated.revision().clone(),
                SettingsPatch::default().with_path(
                    vec!["settings".into(), "".into(), "theme".into()],
                    Value::Null,
                ),
            )
            .await
            .expect_err("empty segment");
        assert_eq!(
            empty_segment.code().as_str(),
            "workspace.invalid_settings_value"
        );
        let conflict = handle
            .update_settings(stale, SettingsPatch::default())
            .await
            .expect_err("empty patch revision");
        assert_eq!(conflict.code().as_str(), "app.conflict");
        app.shutdown().await.expect("shutdown");
    }

    #[test]
    fn restore_last_project_reads_both_settings_root_shapes() {
        let settings = |nested: bool, restore: Option<bool>| {
            let mut general = Map::new();
            if let Some(restore) = restore {
                general.insert("restoreLastProject".to_owned(), Value::Bool(restore));
            }
            let mut root = Map::new();
            root.insert("general".to_owned(), Value::Object(general));
            if !nested {
                return root;
            }
            let mut wrapper = Map::new();
            wrapper.insert("settings".to_owned(), Value::Object(root));
            wrapper
        };
        for nested in [true, false] {
            assert!(!restore_last_project(&settings(nested, None)));
            assert!(!restore_last_project(&settings(nested, Some(false))));
            assert!(restore_last_project(&settings(nested, Some(true))));
        }
    }
}
