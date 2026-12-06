#![allow(dead_code, reason = "host ports are wired by the app assembly")]

use std::time::{SystemTime, UNIX_EPOCH};

use providers::{CachedFile, FileCache, FileCacheKey};
use serde::{Deserialize, Serialize};
use workspace::{Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode};

use crate::PortFuture;
use crate::adapters::attachment_store::sha256_hex;

const CACHE_ROOT: &str = "file-cache";

pub(crate) struct WorkspaceFileCache {
    workspace: Workspace,
    revision_directory: String,
}

#[derive(Serialize, Deserialize)]
struct CacheRecord {
    provider_id: String,
    content_sha256: String,
    file_id: String,
    expires_at: i64,
}

impl WorkspaceFileCache {
    pub(crate) fn new(root: WorkspaceRoot, connection_revision: &str) -> Self {
        Self {
            workspace: Workspace::new(root),
            revision_directory: sha256_hex(connection_revision.as_bytes()),
        }
    }

    fn directory(&self) -> String {
        format!("{CACHE_ROOT}/{}", self.revision_directory)
    }

    fn path(&self, key: &FileCacheKey) -> Option<WorkspacePath> {
        if key.provider_id.is_empty() || key.content_sha256.is_empty() {
            return None;
        }
        let name = sha256_hex(format!("{}\0{}", key.provider_id, key.content_sha256).as_bytes());
        WorkspacePath::parse(&format!("{}/{name}.json", self.directory())).ok()
    }

    async fn ensure_directory(&self) -> Result<(), WorkspaceError> {
        let path = WorkspacePath::parse(&self.directory())?;
        self.workspace.create_directory(&path).await
    }

    async fn read_record(&self, key: &FileCacheKey) -> Option<CacheRecord> {
        let path = self.path(key)?;
        let content = match self
            .workspace
            .read(&path, &types::CancellationToken::new())
            .await
        {
            Ok(content) => content,
            Err(WorkspaceError::NotFound) => return None,
            Err(error) => {
                logging::warn!(error.code = %error.code(), "file cache read failed");
                return None;
            }
        };
        let (bytes, _) = content.into_parts();
        let record: CacheRecord = match serde_json::from_slice(&bytes) {
            Ok(record) => record,
            Err(_) => {
                logging::warn!("file cache record is invalid");
                return None;
            }
        };
        if record.provider_id != key.provider_id || record.content_sha256 != key.content_sha256 {
            return None;
        }
        Some(record)
    }

    async fn remove_path(&self, path: &WorkspacePath) {
        let target = match self.workspace.prepare_deletion(path, false).await {
            Ok(target) => target,
            Err(WorkspaceError::NotFound) => return,
            Err(error) => {
                logging::warn!(error.code = %error.code(), "file cache delete failed");
                return;
            }
        };
        if let Err(error) = self.workspace.remove(target.confirmed_by_user()).await {
            logging::warn!(error.code = %error.code(), "file cache delete failed");
        }
    }
}

impl FileCache for WorkspaceFileCache {
    fn get<'a>(&'a self, key: &'a FileCacheKey) -> PortFuture<'a, Option<CachedFile>> {
        Box::pin(async move {
            let record = self.read_record(key).await?;
            if record.expires_at <= now_ms() {
                if let Some(path) = self.path(key) {
                    self.remove_path(&path).await;
                }
                return None;
            }
            Some(CachedFile::new(record.file_id, record.expires_at))
        })
    }

    fn put<'a>(&'a self, key: &'a FileCacheKey, file: CachedFile) -> PortFuture<'a, ()> {
        Box::pin(async move {
            let Some(path) = self.path(key) else {
                logging::warn!("file cache key is invalid");
                return;
            };
            if let Err(error) = self.ensure_directory().await {
                logging::warn!(error.code = %error.code(), "file cache directory failed");
                return;
            }
            let record = CacheRecord {
                provider_id: key.provider_id.clone(),
                content_sha256: key.content_sha256.clone(),
                file_id: file.file_id,
                expires_at: file.expires_at,
            };
            let bytes = match serde_json::to_vec(&record) {
                Ok(bytes) => bytes,
                Err(_) => {
                    logging::warn!("file cache record could not be encoded");
                    return;
                }
            };
            if let Err(error) = self
                .workspace
                .write(&path, &bytes, WriteMode::Overwrite { expected: None })
                .await
            {
                logging::warn!(error.code = %error.code(), "file cache write failed");
            }
        })
    }

    fn remove<'a>(&'a self, key: &'a FileCacheKey) -> PortFuture<'a, ()> {
        Box::pin(async move {
            if let Some(path) = self.path(key) {
                self.remove_path(&path).await;
            }
        })
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
