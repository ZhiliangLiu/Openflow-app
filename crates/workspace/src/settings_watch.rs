use std::ffi::OsStr;
use std::time::Instant;

use notify::EventKind;
use notify::RecursiveMode;
use notify::Watcher;
use tokio::sync::mpsc;

use crate::error::WorkspaceError;
use crate::settings::SettingsRevision;
use crate::settings::SettingsStore;

const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(200);

#[derive(Debug)]
#[non_exhaustive]
pub enum SettingsChange {
    Reloaded(SettingsRevision),
    ReloadFailed(WorkspaceError),
}

pub struct SettingsWatcher {
    receiver: mpsc::UnboundedReceiver<SettingsChange>,
    task: tokio::task::JoinHandle<()>,
    _watcher: notify::RecommendedWatcher,
}

impl SettingsWatcher {
    pub async fn next(&mut self) -> Option<SettingsChange> {
        self.receiver.recv().await
    }
}

impl Drop for SettingsWatcher {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) async fn watch(store: &SettingsStore) -> Result<SettingsWatcher, WorkspaceError> {
    let root = store.root_path().to_path_buf();
    let (event_sender, mut event_receiver) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        let Ok(event) = result else {
            return;
        };
        match event.kind {
            EventKind::Access(_) => return,
            EventKind::Any
            | EventKind::Other
            | EventKind::Create(_)
            | EventKind::Modify(_)
            | EventKind::Remove(_) => {}
        }
        if event
            .paths
            .iter()
            .any(|path| path.file_name() == Some(OsStr::new("settings.json")))
            && event_sender.send(()).is_err()
        {
            logging::debug!(state = "stopped", "workspace.settings_watch_channel_closed");
        }
    })
    .map_err(|error| {
        WorkspaceError::io("watch settings", Some(&root), std::io::Error::other(error))
    })?;
    watcher
        .watch(&root, RecursiveMode::NonRecursive)
        .map_err(|error| {
            WorkspaceError::io("watch settings", Some(&root), std::io::Error::other(error))
        })?;

    let (change_sender, change_receiver) = mpsc::unbounded_channel();
    let store = store.clone();
    let runtime =
        tokio::runtime::Handle::try_current().map_err(|_| WorkspaceError::UnsupportedFilesystem)?;
    logging::debug!(state = "started", "workspace.settings_watch_started");
    let task = runtime.spawn(async move {
        while event_receiver.recv().await.is_some() {
            tokio::time::sleep(DEBOUNCE).await;
            while event_receiver.try_recv().is_ok() {}
            let started = Instant::now();
            match store.reload_if_changed().await {
                Ok(Some(current)) => {
                    let duration_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    logging::info!(duration_ms, "workspace.settings_reloaded");
                    if change_sender
                        .send(SettingsChange::Reloaded(current))
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    logging::warn!("error.code" = %error.code(), "workspace.settings_reload_failed");
                    if change_sender
                        .send(SettingsChange::ReloadFailed(error))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        logging::debug!(state = "stopped", "workspace.settings_watch_stopped");
    });

    Ok(SettingsWatcher {
        receiver: change_receiver,
        task,
        _watcher: watcher,
    })
}
