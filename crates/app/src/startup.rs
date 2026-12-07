use std::path::PathBuf;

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
        let environment = crate::directories::DirectoryEnvironment::current();
        let startup_directory = crate::directories::startup_directory(&environment);
        let installation = WorkspaceRoot::open(&config.installation_directory).await?;
        let log_config = config.log_config.clone();
        let logging = runtime
            .spawn_blocking(move || logging::init(log_config))
            .await
            .map_err(join_error);
        let (logs, log_guard, logging_error) = match logging {
            Ok(Ok((logs, guard))) => (Some(logs), Some(guard), None),
            Ok(Err(error)) => (None, None, Some(logging_failure(&startup_directory, error))),
            Err(error) => (None, None, Some(logging_worker_failure(error))),
        };
        let (lock_directory, lock_error) = match crate::directories::lock_directory(&environment) {
            Ok(directory) => (directory, None),
            Err(error) => (PathBuf::new(), Some(error)),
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
        let (events, _) = broadcast::channel(256);
        let handle = AppHandle(Arc::new(Shared {
            runtime,
            installation,
            data_directory: config.data_directory.clone(),
            startup_directory: startup_directory.as_ref().ok().cloned(),
            lock_directory,
            lock_error,
            ports,
            registry,
            settings,
            logs: logs.clone(),
            media: Arc::new(crate::media_generation::MediaCoordinator::new()),
            agent: Arc::new(crate::adapters::session_store::AgentCoordinator::new()),
            clipboard: StateMutex::new(None),
            clipboard_lock: Mutex::new(()),
            settings_error: settings_error.clone(),
            lifecycle: Mutex::new(()),
            state: StateMutex::new(State {
                project: None,
                closing: false,
                closed: false,
                sequence: 0,
                next_id: 0,
                events: Some(events),
                unavailable: Vec::new(),
                tasks: crate::tasks::TaskRegistry::default(),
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
        if let Some(registry) = &handle.0.registry {
            match registry.current() {
                Ok(Some(project)) => {
                    if let Err(error) = handle
                        .open_project(ProjectLocation::new(project.directory().to_path_buf()))
                        .await
                    {
                        handle.state().capability_unavailable(error);
                    }
                }
                Ok(None) => {}
                Err(error) => handle.state().capability_unavailable(error.into()),
            }
        }
        logging::info!("application started");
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
        self.handle.close(true).await?;
        let handle = self.handle.clone();
        self.handle
            .on_runtime(async move {
                handle.cancel_all_tasks_on_shutdown();
                handle.0.agent.on_shutdown().await;
                handle.0.media.on_shutdown().await;
                if let Err(error) = handle.close_connector_clients().await {
                    logging::warn!(
                        error.code = %error.code(),
                        "connector clients shutdown failed"
                    );
                }
                Ok(())
            })
            .await?;
        let Some(logs) = self.logs.take() else {
            return Ok(FlushOutcome::Degraded);
        };
        let guard = self.log_guard.take();
        let runtime = self.handle.0.runtime.clone();
        logging::info!("application stopped");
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
            let mut revision = expected;
            if patch.values().is_empty() {
                if store.revision() != revision {
                    return Err(app_error("app.conflict"));
                }
            } else {
                for (key, value) in patch.values() {
                    store
                        .set_if(&revision, &[key.as_str()], value.clone())
                        .await
                        .map_err(|error| match error {
                            WorkspaceError::Conflict => app_error("app.conflict"),
                            other => other.into(),
                        })?;
                    revision = store.revision();
                }
            }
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
