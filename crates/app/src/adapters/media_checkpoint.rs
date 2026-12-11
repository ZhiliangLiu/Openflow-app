use std::collections::HashMap;
use std::sync::Mutex;

use providers::{MediaCheckpoint, ProviderError, TaskCheckpointSink};
use types::{CancellationToken, TaskId};
use workspace::{FileRevision, Workspace, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::PortFuture;
use crate::adapters::attachment_store::sha256_hex;

pub(crate) const MAX_LEGACY_BLOB_BYTES: u64 = 140 * 1024 * 1024;
const CHECKPOINT_ROOT: &str = "media-checkpoints";

pub(crate) struct CheckpointStore {
    workspace: Workspace,
    memory: Mutex<HashMap<TaskId, MediaCheckpoint>>,
    write_lock: tokio::sync::Mutex<()>,
}

impl CheckpointStore {
    pub(crate) fn new(root: WorkspaceRoot) -> Self {
        Self {
            workspace: Workspace::new(root),
            memory: Mutex::new(HashMap::new()),
            write_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn path(&self, task_id: &TaskId) -> Result<WorkspacePath, ProviderError> {
        WorkspacePath::parse(&format!("{CHECKPOINT_ROOT}/{}.json", task_id.as_str()))
            .map_err(|_| checkpoint_invalid())
    }

    async fn read_disk(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<(MediaCheckpoint, FileRevision)>, ProviderError> {
        let path = self.path(task_id)?;
        let content = match self.workspace.read(&path, &CancellationToken::new()).await {
            Ok(content) => content,
            Err(workspace::WorkspaceError::NotFound) => return Ok(None),
            Err(workspace::WorkspaceError::Cancelled) => return Err(ProviderError::Cancelled),
            Err(error) => {
                logging::warn!(error.code = %error.code(), "media checkpoint read failed");
                return Err(checkpoint_write_failed());
            }
        };
        let (bytes, revision) = content.into_parts();
        let checkpoint = serde_json::from_slice(&bytes).map_err(|_| checkpoint_invalid())?;
        Ok(Some((checkpoint, revision)))
    }

    pub(crate) async fn load(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<MediaCheckpoint>, ProviderError> {
        if let Some(checkpoint) = self
            .memory
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(task_id)
            .cloned()
        {
            return Ok(Some(checkpoint));
        }
        let Some((checkpoint, _)) = self.read_disk(task_id).await? else {
            return Ok(None);
        };
        self.remember(task_id, &checkpoint);
        Ok(Some(checkpoint))
    }

    pub(crate) async fn save(
        &self,
        task_id: &TaskId,
        checkpoint: &MediaCheckpoint,
    ) -> Result<(), ProviderError> {
        let _guard = self.write_lock.lock().await;
        let previous = self
            .memory
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(task_id)
            .cloned();
        let mut merged = merge_checkpoint(previous.as_ref(), checkpoint);
        self.remember(task_id, &merged);
        let mut disk = self.read_disk(task_id).await?;
        if previous.is_none()
            && let Some((existing, _)) = &disk
        {
            merged = merge_checkpoint(Some(existing), &merged);
            self.remember(task_id, &merged);
        }
        let root = WorkspacePath::parse(CHECKPOINT_ROOT).map_err(|_| checkpoint_invalid())?;
        if let Err(error) = self.workspace.create_directory(&root).await {
            logging::warn!(error.code = %error.code(), "media checkpoint directory failed");
            return Err(checkpoint_write_failed());
        }
        let path = self.path(task_id)?;
        for attempt in 0..2 {
            let bytes = serde_json::to_vec(&merged).map_err(|_| checkpoint_invalid())?;
            let mode = match &disk {
                Some((_, revision)) => WriteMode::Overwrite {
                    expected: Some(revision.clone()),
                },
                None => WriteMode::CreateNew,
            };
            match self.workspace.write(&path, &bytes, mode).await {
                Ok(_) => return Ok(()),
                Err(
                    workspace::WorkspaceError::Conflict | workspace::WorkspaceError::AlreadyExists,
                ) if attempt == 0 => {
                    disk = self.read_disk(task_id).await?;
                    if let Some((existing, _)) = &disk {
                        merged = merge_checkpoint(Some(existing), &merged);
                        self.remember(task_id, &merged);
                    }
                }
                Err(error) => {
                    logging::warn!(error.code = %error.code(), "media checkpoint write failed");
                    return Err(checkpoint_write_failed());
                }
            }
        }
        Err(checkpoint_write_failed())
    }

    fn remember(&self, task_id: &TaskId, checkpoint: &MediaCheckpoint) {
        self.memory
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(task_id.clone(), checkpoint.clone());
    }
}

impl TaskCheckpointSink for CheckpointStore {
    fn save<'a>(
        &'a self,
        task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> PortFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move { CheckpointStore::save(self, task_id, checkpoint).await })
    }
}

pub(crate) async fn restore_legacy_blob(
    workspace: &Workspace,
    path: &WorkspacePath,
    sha256: &str,
    size: u64,
) -> Result<String, ProviderError> {
    if size == 0 || size > MAX_LEGACY_BLOB_BYTES {
        return Err(checkpoint_invalid());
    }
    let content = workspace
        .read_limited(path, size, &CancellationToken::new())
        .await
        .map_err(|error| match error {
            workspace::WorkspaceError::Cancelled => ProviderError::Cancelled,
            workspace::WorkspaceError::NotFound
            | workspace::WorkspaceError::FileTooLarge
            | workspace::WorkspaceError::UnsupportedEntry => checkpoint_invalid(),
            _ => checkpoint_write_failed(),
        })?;
    let (bytes, _) = content.into_parts();
    if bytes.len() as u64 != size || sha256_hex(&bytes) != sha256 {
        return Err(checkpoint_invalid());
    }
    let text = String::from_utf8(bytes).map_err(|_| checkpoint_invalid())?;
    let lower = text.to_ascii_lowercase();
    let data_url = (lower.starts_with("data:image/")
        || lower.starts_with("data:audio/")
        || lower.starts_with("data:video/"))
        && lower.contains(";base64,");
    if !data_url {
        return Err(checkpoint_invalid());
    }
    Ok(text)
}

fn merge_checkpoint(
    previous: Option<&MediaCheckpoint>,
    incoming: &MediaCheckpoint,
) -> MediaCheckpoint {
    let mut merged = incoming.clone();
    if let Some(previous) = previous {
        if merged.files.is_empty() && !previous.files.is_empty() {
            merged.files = previous.files.clone();
        }
        let mut extra = previous.extra.clone();
        extra.extend(merged.extra.clone());
        merged.extra = extra;
    }
    merged
}

fn checkpoint_invalid() -> ProviderError {
    ProviderError::invalid_config("media checkpoint is invalid")
}

fn checkpoint_write_failed() -> ProviderError {
    ProviderError::bad_response("media checkpoint could not be persisted")
}
