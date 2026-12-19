use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cargo_packager_updater::{Config, Update, UpdaterBuilder};

use crate::tasks::TaskDescriptor;
use crate::*;

#[derive(Default)]
struct UpdatePayload {
    update: Option<Update>,
    downloaded: Option<(String, Vec<u8>)>,
    generation: u64,
}

pub(crate) struct UpdateCoordinator {
    config: UpdateConfig,
    operation: StateMutex<()>,
    status: StateMutex<UpdateStatus>,
    payload: StateMutex<UpdatePayload>,
    emission: StateMutex<()>,
}

impl UpdateCoordinator {
    pub(crate) fn new(config: UpdateConfig) -> Self {
        let status = if config.uses_package_manager() {
            UpdateStatus::PackageManager {
                channel: config.channel().to_owned(),
            }
        } else if !config.is_configured() {
            UpdateStatus::Unavailable {
                channel: config.channel().to_owned(),
                reason: "app.update_source_unavailable".to_owned(),
            }
        } else {
            UpdateStatus::Idle {
                channel: config.channel().to_owned(),
                checked_at_ms: None,
            }
        };
        Self {
            config,
            operation: StateMutex::new(()),
            status: StateMutex::new(status),
            payload: StateMutex::new(UpdatePayload::default()),
            emission: StateMutex::new(()),
        }
    }

    fn lock_emission(&self) -> std::sync::MutexGuard<'_, ()> {
        self.emission
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn status(&self) -> UpdateStatus {
        self.status
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn set_status(&self, status: UpdateStatus) {
        *self
            .status
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = status;
    }

    fn set_status_if_generation(&self, generation: u64, status: UpdateStatus) -> bool {
        let payload = self
            .payload
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if payload.generation != generation {
            return false;
        }
        self.set_status(status);
        true
    }

    fn current_status_if_generation(&self, generation: u64) -> Option<UpdateStatus> {
        let payload = self
            .payload
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if payload.generation != generation {
            return None;
        }
        Some(self.status())
    }

    fn next_generation(&self) -> u64 {
        let mut payload = self
            .payload
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        payload.generation = payload.generation.saturating_add(1);
        payload.generation
    }

    fn reset_download_locked(&self) -> UpdateStatus {
        let available = {
            let mut payload = self
                .payload
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            payload.downloaded = None;
            payload
                .update
                .as_ref()
                .map(|update| (update.version.clone(), update.body.clone()))
        };
        let channel = self.config.channel().to_owned();
        let status = if let Some((version, notes)) = available {
            UpdateStatus::Available {
                channel,
                version,
                notes,
            }
        } else {
            UpdateStatus::UpToDate {
                channel,
                version: env!("CARGO_PKG_VERSION").to_owned(),
                checked_at_ms: now_ms(),
            }
        };
        self.set_status(status.clone());
        status
    }

    fn fail_locked(&self, channel: String, error: AppError) -> AppError {
        self.set_status(UpdateStatus::Failed {
            channel,
            error: error.clone(),
        });
        error
    }

    pub(crate) fn check(&self) -> (Result<UpdateStatus, AppError>, u64) {
        let _op = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let generation = self.next_generation();
        let channel = self.config.channel().to_owned();
        if self.config.uses_package_manager() {
            let status = UpdateStatus::PackageManager { channel };
            self.set_status(status.clone());
            return (Ok(status), generation);
        }
        if !self.config.is_configured() {
            let status = UpdateStatus::Unavailable {
                channel,
                reason: "app.update_source_unavailable".to_owned(),
            };
            self.set_status(status.clone());
            return (Ok(status), generation);
        }
        self.set_status(UpdateStatus::Checking {
            channel: channel.clone(),
        });
        let endpoint = match self
            .config
            .endpoint()
            .ok_or_else(|| app_error("app.update_source_unavailable"))
            .and_then(|value| {
                value.parse().map_err(|error| {
                    AppError::builder(app_error("app.update_source_invalid").code().clone())
                        .source(error)
                        .build()
                })
            }) {
            Ok(endpoint) => endpoint,
            Err(error) => return (Err(self.fail_locked(channel, error)), generation),
        };
        let pubkey = match self
            .config
            .public_key()
            .ok_or_else(|| app_error("app.update_source_unavailable"))
        {
            Ok(pubkey) => pubkey.to_owned(),
            Err(error) => return (Err(self.fail_locked(channel, error)), generation),
        };
        let config = Config {
            endpoints: vec![endpoint],
            pubkey,
            windows: None,
        };
        let version = match env!("CARGO_PKG_VERSION").parse().map_err(|error| {
            AppError::builder(app_error("app.update_source_invalid").code().clone())
                .source(error)
                .build()
        }) {
            Ok(version) => version,
            Err(error) => return (Err(self.fail_locked(channel, error)), generation),
        };
        let updater = match UpdaterBuilder::new(version, config)
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(update_error)
        {
            Ok(updater) => updater,
            Err(error) => return (Err(self.fail_locked(channel, error)), generation),
        };
        let update = match updater.check().map_err(update_error) {
            Ok(update) => update,
            Err(error) => return (Err(self.fail_locked(channel, error)), generation),
        };
        let checked_at_ms = now_ms();
        match update {
            Some(update) => {
                let status = UpdateStatus::Available {
                    channel,
                    version: update.version.clone(),
                    notes: update.body.clone(),
                };
                let mut payload = self
                    .payload
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                payload.update = Some(update);
                payload.downloaded = None;
                drop(payload);
                self.set_status(status.clone());
                (Ok(status), generation)
            }
            None => {
                let status = UpdateStatus::UpToDate {
                    channel,
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    checked_at_ms,
                };
                let mut payload = self
                    .payload
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                payload.update = None;
                payload.downloaded = None;
                drop(payload);
                self.set_status(status.clone());
                (Ok(status), generation)
            }
        }
    }

    pub(crate) fn download(
        &self,
        cancel: &CancellationToken,
        on_progress: impl Fn(u64, &str, u64, Option<u64>) + Send + Sync,
    ) -> (Result<UpdateStatus, AppError>, Option<u64>) {
        let _op = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if cancel.is_cancelled() {
            return (Err(app_error("app.cancelled")), None);
        }
        let generation = self.next_generation();
        let channel = self.config.channel().to_owned();
        let update = match self
            .payload
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .update
            .clone()
            .ok_or_else(|| app_error("app.update_not_available"))
        {
            Ok(update) => update,
            Err(error) => {
                return (Err(self.fail_locked(channel, error)), Some(generation));
            }
        };
        let version = update.version.clone();
        self.set_status(UpdateStatus::Downloading {
            channel: channel.clone(),
            version: version.clone(),
            received: 0,
            total: None,
        });
        let cumulative = Cell::new(0u64);
        let downloaded = update.download_extended(
            |chunk, total| {
                let received = cumulative.get().saturating_add(chunk as u64);
                cumulative.set(received);
                on_progress(generation, &version, received, total);
            },
            || {},
        );
        if cancel.is_cancelled() {
            self.reset_download_locked();
            return (Err(app_error("app.cancelled")), Some(generation));
        }
        let bytes = match downloaded.map_err(update_error) {
            Ok(bytes) => bytes,
            Err(error) => {
                return (Err(self.fail_locked(channel, error)), Some(generation));
            }
        };
        self.payload
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .downloaded = Some((version.clone(), bytes));
        let status = UpdateStatus::Downloaded { channel, version };
        self.set_status(status.clone());
        (Ok(status), Some(generation))
    }

    pub(crate) fn clear_downloaded(&self, generation: u64) -> Option<UpdateStatus> {
        let _op = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let current = {
            let payload = self
                .payload
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            payload.generation == generation && payload.downloaded.is_some()
        };
        if current {
            Some(self.reset_download_locked())
        } else {
            None
        }
    }

    pub(crate) fn install(&self) -> (Result<UpdateStatus, AppError>, u64) {
        let _op = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let generation = self.next_generation();
        let channel = self.config.channel().to_owned();
        let (update, bytes) = {
            let payload = self
                .payload
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let Some(update) = payload.update.clone() else {
                return (Err(app_error("app.update_not_available")), generation);
            };
            let Some((downloaded_version, bytes)) = payload.downloaded.as_ref() else {
                return (Err(app_error("app.update_not_available")), generation);
            };
            if downloaded_version != &update.version {
                return (Err(app_error("app.update_not_available")), generation);
            }
            (update, bytes.clone())
        };
        let version = update.version.clone();
        self.set_status(UpdateStatus::Installing {
            channel: channel.clone(),
            version: version.clone(),
        });
        if let Err(error) = update.install(bytes) {
            self.set_status(UpdateStatus::Downloaded { channel, version });
            return (Err(update_error(error)), generation);
        }
        {
            let mut payload = self
                .payload
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            payload.downloaded = None;
        }
        let status = UpdateStatus::Installing { channel, version };
        self.set_status(status.clone());
        (Ok(status), generation)
    }
}

impl AppHandle {
    pub fn update_status(&self) -> UpdateStatus {
        self.0.updates.status()
    }

    pub fn check_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError> {
        self.spawn_update_task(false)
    }

    pub fn download_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError> {
        self.spawn_update_task(true)
    }

    pub fn install_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError> {
        let registration = self.register_task_with(
            TaskId::new(),
            None,
            TaskState::Queued,
            TaskDescriptor::new(TaskType::Update),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Err(app_error("app.cancelled"))));
                return;
            }
            let coordinator = Arc::clone(&app.0.updates);
            let joined = tokio::task::spawn_blocking(move || coordinator.install())
                .await
                .map_err(join_error);
            let (outcome, generation) = match joined {
                Ok((outcome, generation)) => (outcome, Some(generation)),
                Err(error) => (Err(error), None),
            };
            let join_failure = match (&outcome, generation) {
                (Err(error), None) => Some(error.clone()),
                _ => None,
            };
            let cancelled = cancel.is_cancelled();
            let (terminal, emitted, delivery) =
                resolve_install_outcome(outcome, cancelled, || app.0.updates.status());
            app.finish_task_execution(&task_id, execution_id, terminal);
            if let Some(generation) = generation {
                app.emit_update_if_current(generation, emitted);
            } else if let Some(error) = join_failure {
                app.emit_update_failure(error);
            }
            drop(result_tx.send(delivery));
        });
        Ok(task_handle)
    }

    fn spawn_update_task(&self, download: bool) -> Result<TaskHandle<UpdateStatus>, AppError> {
        let registration = self.register_task_with(
            TaskId::new(),
            None,
            TaskState::Queued,
            TaskDescriptor::new(TaskType::Update),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Err(app_error("app.cancelled"))));
                return;
            }
            let coordinator = Arc::clone(&app.0.updates);
            let progress_app = app.clone();
            let progress_cancel = cancel.clone();
            let download_cancel = cancel.clone();
            let joined = tokio::task::spawn_blocking(move || {
                if download {
                    coordinator.download(
                        &download_cancel,
                        move |generation, version, received, total| {
                            if progress_cancel.is_cancelled() {
                                return;
                            }
                            progress_app.emit_update_if_current(
                                generation,
                                UpdateStatus::Downloading {
                                    channel: progress_app.0.updates.config.channel().to_owned(),
                                    version: version.to_owned(),
                                    received,
                                    total,
                                },
                            );
                        },
                    )
                } else {
                    let (result, generation) = coordinator.check();
                    (result, Some(generation))
                }
            })
            .await
            .map_err(join_error);
            let (outcome, generation, join_failure) = match joined {
                Ok((outcome, generation)) => (outcome, generation, None),
                Err(error) => (Err(error.clone()), None, Some(error)),
            };
            let cancelled = cancel.is_cancelled();
            let mut cleared_status = None;
            if cancelled
                && download
                && outcome.is_ok()
                && let Some(generation) = generation
            {
                let coordinator = Arc::clone(&app.0.updates);
                match tokio::task::spawn_blocking(move || coordinator.clear_downloaded(generation))
                    .await
                {
                    Ok(status) => cleared_status = status,
                    Err(error) => {
                        logging::warn!(reason = %error, "app.update_clear_downloaded_join_failed");
                    }
                }
            }
            let terminal = if cancelled {
                TaskState::Cancelled
            } else {
                match &outcome {
                    Ok(_) => TaskState::Succeeded,
                    Err(error) if error.code().as_str() == "app.cancelled" => TaskState::Cancelled,
                    Err(error) => TaskState::Failed(error.clone()),
                }
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            if let Some(generation) = generation {
                match &outcome {
                    Ok(status) if !cancelled => {
                        app.emit_update_if_current(generation, status.clone());
                    }
                    Ok(_) => {
                        if let Some(status) = cleared_status
                            .or_else(|| app.0.updates.current_status_if_generation(generation))
                        {
                            app.emit_update_if_current(generation, status);
                        }
                    }
                    Err(error) if error.code().as_str() == "app.cancelled" => {
                        if let Some(status) = app.0.updates.current_status_if_generation(generation)
                        {
                            app.emit_update_if_current(generation, status);
                        }
                    }
                    Err(error) => {
                        app.emit_update_if_current(
                            generation,
                            UpdateStatus::Failed {
                                channel: app.0.updates.config.channel().to_owned(),
                                error: error.clone(),
                            },
                        );
                    }
                }
            } else if let Some(error) = join_failure {
                app.emit_update_failure(error);
            }
            drop(result_tx.send(if cancelled {
                Err(app_error("app.cancelled"))
            } else {
                outcome
            }));
        });
        Ok(task_handle)
    }

    fn emit_update_if_current(&self, generation: u64, status: UpdateStatus) {
        let _emission = self.0.updates.lock_emission();
        if self
            .0
            .updates
            .set_status_if_generation(generation, status.clone())
        {
            self.state().emit(AppEvent::UpdateChanged { status });
        }
    }

    fn emit_update_failure(&self, error: AppError) {
        let _emission = self.0.updates.lock_emission();
        let status = UpdateStatus::Failed {
            channel: self.0.updates.config.channel().to_owned(),
            error,
        };
        self.0.updates.set_status(status.clone());
        self.state().emit(AppEvent::UpdateChanged { status });
    }
}

fn update_error(error: cargo_packager_updater::Error) -> AppError {
    AppError::builder(app_error("app.update_failed").code().clone())
        .source(error)
        .build()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn resolve_install_outcome<F>(
    outcome: Result<UpdateStatus, AppError>,
    cancelled: bool,
    fallback_status: F,
) -> (TaskState, UpdateStatus, Result<UpdateStatus, AppError>)
where
    F: FnOnce() -> UpdateStatus,
{
    match outcome {
        Ok(status) => (TaskState::Succeeded, status.clone(), Ok(status)),
        Err(error) => {
            let status = fallback_status();
            if cancelled || error.code().as_str() == "app.cancelled" {
                (
                    TaskState::Cancelled,
                    status,
                    Err(app_error("app.cancelled")),
                )
            } else {
                (TaskState::Failed(error.clone()), status, Err(error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_cancellation_after_install_success_reports_succeeded() {
        let installing = UpdateStatus::Installing {
            channel: "stable".to_owned(),
            version: "1.2.3".to_owned(),
        };
        let (terminal, emitted, delivery) =
            resolve_install_outcome(Ok(installing.clone()), true, || UpdateStatus::Idle {
                channel: "stable".to_owned(),
                checked_at_ms: None,
            });
        assert!(matches!(terminal, TaskState::Succeeded));
        assert!(matches!(
            emitted,
            UpdateStatus::Installing { channel, version }
                if channel == "stable" && version == "1.2.3"
        ));
        assert!(matches!(
            delivery.expect("delivery"),
            UpdateStatus::Installing { channel, version }
                if channel == "stable" && version == "1.2.3"
        ));
    }

    #[test]
    fn stale_generation_does_not_replace_current_status() {
        let coordinator = UpdateCoordinator::new(UpdateConfig::development());
        let stale = coordinator.next_generation();
        let current = coordinator.next_generation();
        assert!(!coordinator.set_status_if_generation(
            stale,
            UpdateStatus::Checking {
                channel: "dev".to_owned(),
            }
        ));
        assert!(coordinator.set_status_if_generation(
            current,
            UpdateStatus::Installing {
                channel: "dev".to_owned(),
                version: "1.2.3".to_owned(),
            }
        ));
        assert!(coordinator.current_status_if_generation(stale).is_none());
        assert!(matches!(
            coordinator.current_status_if_generation(current),
            Some(UpdateStatus::Installing { version, .. }) if version == "1.2.3"
        ));
        assert!(matches!(
            coordinator.status(),
            UpdateStatus::Installing { version, .. } if version == "1.2.3"
        ));
    }

    #[test]
    fn cancellation_on_install_error_reports_cancelled() {
        let fallback = UpdateStatus::Idle {
            channel: "stable".to_owned(),
            checked_at_ms: None,
        };
        let (terminal, emitted, delivery) =
            resolve_install_outcome(Err(app_error("app.update_failed")), true, || {
                fallback.clone()
            });
        assert!(matches!(terminal, TaskState::Cancelled));
        assert!(matches!(
            emitted,
            UpdateStatus::Idle { channel, checked_at_ms: None } if channel == "stable"
        ));
        assert_eq!(
            delivery.expect_err("cancelled").code().as_str(),
            "app.cancelled"
        );
    }
}
