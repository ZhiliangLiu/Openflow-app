use crate::*;

pub struct App {
    handle: AppHandle,
    logs: LogHandle,
    log_guard: Option<LogGuard>,
}

impl App {
    pub async fn start(config: AppConfig, _ports: PlatformPorts) -> Result<Self, AppError> {
        let _runtime = config.runtime();
        let lock_directory = super::directories::project_lock_directory()?;
        let installation = WorkspaceRoot::open(&config.installation_directory).await?;
        let (logs, log_guard) =
            tokio::task::spawn_blocking(move || logging::init(config.log_config))
                .await
                .map_err(join_error)?
                .map_err(|error| {
                    AppError::builder(ErrorCode::from_static("app.logging_unavailable"))
                        .source(error)
                        .build()
                })?;
        let (settings, registry, settings_error) =
            match workspace::SettingsStore::open(&config.data_directory).await {
                Ok(settings) => {
                    let registry = ProjectRegistry::new(settings.clone());
                    match registry.recent().and_then(|_| registry.current()) {
                        Ok(_) => (Some(settings), Some(registry), None),
                        Err(error) => (None, None, Some(error.into())),
                    }
                }
                Err(error) => (None, None, Some(error.into())),
            };
        let (events, _) = broadcast::channel(256);
        let handle = AppHandle(Arc::new(Shared {
            installation,
            lock_directory,
            registry,
            settings,
            lifecycle: Mutex::new(()),
            state: StateMutex::new(State {
                project: None,
                closing: false,
                closed: false,
                sequence: 0,
                next_id: 0,
                events: Some(events),
                unavailable: Vec::new(),
            }),
        }));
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
            log_guard: Some(log_guard),
        })
    }

    pub fn handle(&self) -> AppHandle {
        self.handle.clone()
    }

    pub async fn shutdown(&mut self) -> Result<FlushOutcome, AppError> {
        self.handle.close(true).await?;
        let logs = self.logs.clone();
        let guard = self.log_guard.take();
        logging::info!("application stopped");
        tokio::task::spawn_blocking(move || {
            let outcome = logs.flush(Duration::from_secs(2));
            drop(guard);
            outcome
        })
        .await
        .map_err(join_error)
    }
}

impl AppHandle {
    pub async fn settings(&self) -> Result<Settings, AppError> {
        Err(unavailable())
    }

    pub async fn update_settings(
        &self,
        _expected: SettingsRevision,
        _patch: SettingsPatch,
    ) -> Result<Settings, AppError> {
        Err(unavailable())
    }

    pub fn logs(&self) -> LogsHandle {
        LogsHandle::default()
    }
}
