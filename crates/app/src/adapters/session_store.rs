use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};

use agent::{
    AgentError, SessionFile, SessionListing, SessionRevision, SessionStore, StoredSession,
    WorkspaceId,
};
use types::CancellationToken;
use workspace::{
    EntryType, FileRevision, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode,
    WriteOptions,
};

use crate::PortFuture;

const SESSION_ROOT: &str = ".openflow/sessions";
const COMPACTION_APPEND_THRESHOLD: usize = 64;
const BUSY_RETRY_LIMIT: usize = 12;
const BUSY_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(20);

pub(crate) struct WorkspaceSessionStore {
    workspace: Workspace,
    workspace_id: WorkspaceId,
    appends: StdMutex<HashMap<SessionFile, usize>>,
}

impl WorkspaceSessionStore {
    pub(crate) fn new(root: WorkspaceRoot, workspace_id: WorkspaceId) -> Self {
        Self {
            workspace: Workspace::new(root),
            workspace_id,
            appends: StdMutex::default(),
        }
    }

    fn append_count(&self, file: &SessionFile) -> usize {
        self.appends
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(file)
            .copied()
            .unwrap_or_default()
    }

    fn record_append(&self, file: SessionFile) {
        *self
            .appends
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(file)
            .or_default() += 1;
    }

    fn reset_append_count(&self, file: &SessionFile) {
        self.appends
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(file);
    }

    async fn ensure_directory(&self) -> Result<(), WorkspaceError> {
        let path = WorkspacePath::parse(SESSION_ROOT).map_err(|_| WorkspaceError::InvalidPath)?;
        self.workspace.create_directory(&path).await
    }

    fn session_path(&self, file: &SessionFile) -> Result<WorkspacePath, AgentError> {
        WorkspacePath::parse(&format!("{SESSION_ROOT}/{}", file.as_str()))
            .map_err(|_| AgentError::InvalidCommand("session_file".to_owned()))
    }
}

impl SessionStore for WorkspaceSessionStore {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> PortFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let root =
                WorkspacePath::parse(SESSION_ROOT).map_err(|_| AgentError::SessionStoreIo)?;
            let entries = match self.workspace.list(&root).await {
                Ok(entries) => entries,
                Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                    return Ok(Vec::new());
                }
                Err(error) => return Err(session_error(error)),
            };
            let mut listings = Vec::new();
            for entry in entries {
                if entry.entry_type() != EntryType::File {
                    continue;
                }
                let name = entry.path().as_str().rsplit('/').next().unwrap_or_default();
                let Ok(file) = SessionFile::parse(name) else {
                    continue;
                };
                let Some(info) = self
                    .workspace
                    .stat(entry.path())
                    .await
                    .map_err(session_error)?
                else {
                    continue;
                };
                if info.entry_type() != EntryType::File {
                    continue;
                }
                let modified_ms = system_time_ms(info.modified());
                let revision =
                    SessionRevision::from_host(format!("meta:{modified_ms}:{}", info.size()));
                listings.push(SessionListing::new(
                    file,
                    revision,
                    modified_ms,
                    info.size(),
                ));
            }
            listings.sort_by(|left, right| left.file.as_str().cmp(right.file.as_str()));
            Ok(listings)
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> PortFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let path = self.session_path(&file)?;
            let content = self
                .workspace
                .read(&path, &CancellationToken::new())
                .await
                .map_err(session_error)?;
            let (bytes, revision) = content.into_parts();
            Ok(StoredSession {
                bytes,
                revision: SessionRevision::from_host(revision.as_str()),
            })
        })
    }

    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> PortFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let path = self.session_path(&file)?;
            let mut attempts = 0;
            loop {
                let outcome = match self.ensure_directory().await {
                    Ok(()) => {
                        self.workspace
                            .write_with_options(
                                &path,
                                &bytes,
                                WriteMode::CreateNew,
                                WriteOptions::default().owner_only(),
                            )
                            .await
                    }
                    Err(error) => Err(error),
                };
                match outcome {
                    Ok(revision) => {
                        self.reset_append_count(&file);
                        return Ok(SessionRevision::from_host(revision.as_str()));
                    }
                    Err(WorkspaceError::Busy) if attempts < BUSY_RETRY_LIMIT => {
                        attempts += 1;
                        tokio::time::sleep(BUSY_RETRY_DELAY).await;
                    }
                    Err(error) => return Err(session_error(error)),
                }
            }
        })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> PortFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            let path = self.session_path(&file)?;
            let mut attempts = 0;
            loop {
                let outcome = match self.workspace.entry_key(&path).await {
                    Ok(entry_key) => {
                        let expected_revision =
                            FileRevision::from_text(expected.as_str().to_owned())
                                .map_err(session_error)?;
                        self.workspace
                            .write_with_options(
                                &path,
                                &bytes,
                                WriteMode::Overwrite {
                                    expected: Some(expected_revision),
                                },
                                WriteOptions::default()
                                    .owner_only()
                                    .with_expected_entry(entry_key),
                            )
                            .await
                    }
                    Err(error) => Err(error),
                };
                match outcome {
                    Ok(revision) => {
                        self.reset_append_count(&file);
                        return Ok(SessionRevision::from_host(revision.as_str()));
                    }
                    Err(WorkspaceError::Busy) if attempts < BUSY_RETRY_LIMIT => {
                        attempts += 1;
                        tokio::time::sleep(BUSY_RETRY_DELAY).await;
                    }
                    Err(error) => return Err(session_error(error)),
                }
            }
        })
    }

    fn append(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        appended: Vec<u8>,
    ) -> PortFuture<'_, Result<Option<SessionRevision>, AgentError>> {
        Box::pin(async move {
            if workspace != self.workspace_id {
                return Err(AgentError::SessionNotFound);
            }
            if self.append_count(&file) >= COMPACTION_APPEND_THRESHOLD {
                return Ok(None);
            }
            let path = self.session_path(&file)?;
            let expected =
                FileRevision::from_text(expected.as_str().to_owned()).map_err(session_error)?;
            let mut attempts = 0;
            loop {
                let outcome = match self.workspace.entry_key(&path).await {
                    Ok(entry_key) => {
                        self.workspace
                            .append_with_options(
                                &path,
                                &appended,
                                &expected,
                                WriteOptions::default()
                                    .owner_only()
                                    .with_expected_entry(entry_key),
                            )
                            .await
                    }
                    Err(error) => Err(error),
                };
                match outcome {
                    Ok(revision) => {
                        self.record_append(file);
                        return Ok(Some(SessionRevision::from_host(revision.as_str())));
                    }
                    Err(WorkspaceError::UnsupportedEntry) => return Ok(None),
                    Err(WorkspaceError::Busy) if attempts < BUSY_RETRY_LIMIT => {
                        attempts += 1;
                        tokio::time::sleep(BUSY_RETRY_DELAY).await;
                    }
                    Err(error) => return Err(session_error(error)),
                }
            }
        })
    }
}

fn session_error(error: WorkspaceError) -> AgentError {
    match error {
        WorkspaceError::Cancelled => AgentError::Cancelled,
        WorkspaceError::NotFound => AgentError::SessionNotFound,
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            AgentError::SessionWriteConflict
        }
        _ => AgentError::SessionStoreIo,
    }
}

fn system_time_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub(crate) trait AgentLifecycle: Send + Sync {
    fn on_project_closed(&self, project_id: u64) -> PortFuture<'_, ()>;
    fn on_shutdown(&self) -> PortFuture<'_, ()>;
}

struct InstalledAgent {
    lifecycle: Arc<dyn AgentLifecycle>,
    handle: Arc<dyn Any + Send + Sync>,
}

#[derive(Default)]
pub(crate) struct AgentCoordinator {
    installed: StdMutex<Option<InstalledAgent>>,
}

impl AgentCoordinator {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get_or_init<T, E>(
        &self,
        init: impl FnOnce() -> Result<Arc<T>, E>,
    ) -> Result<Arc<T>, E>
    where
        T: AgentLifecycle + 'static,
    {
        let mut slot = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = slot.as_ref()
            && let Ok(typed) = Arc::clone(&existing.handle).downcast::<T>()
        {
            return Ok(typed);
        }
        let created = init()?;
        let lifecycle = Arc::clone(&created) as Arc<dyn AgentLifecycle>;
        let handle = Arc::clone(&created) as Arc<dyn Any + Send + Sync>;
        *slot = Some(InstalledAgent { lifecycle, handle });
        Ok(created)
    }

    pub(crate) async fn on_project_closed(&self, project_id: u64) {
        let lifecycle = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|entry| Arc::clone(&entry.lifecycle));
        if let Some(lifecycle) = lifecycle {
            lifecycle.on_project_closed(project_id).await;
        }
    }

    pub(crate) async fn on_shutdown(&self) {
        let lifecycle = self
            .installed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .map(|entry| entry.lifecycle);
        if let Some(lifecycle) = lifecycle {
            lifecycle.on_shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::Duration;

    use super::*;

    async fn temporary_store() -> (tempfile::TempDir, WorkspaceSessionStore, WorkspaceId) {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open(directory.path()).await.expect("root");
        let workspace = WorkspaceId::new();
        let store = WorkspaceSessionStore::new(root, workspace.clone());
        (directory, store, workspace)
    }

    #[tokio::test]
    async fn replace_checks_the_expected_revision_and_missing_files() {
        let (directory, store, workspace) = temporary_store().await;
        let file = SessionFile::new();
        let first = store
            .create(workspace.clone(), file.clone(), b"first".to_vec())
            .await
            .expect("create");
        let second = store
            .replace(
                workspace.clone(),
                file.clone(),
                first.clone(),
                b"second".to_vec(),
            )
            .await
            .expect("replace");
        let loaded = store
            .load(workspace.clone(), file.clone())
            .await
            .expect("load");
        assert_eq!(loaded.bytes, b"second");
        assert_eq!(loaded.revision.as_str(), second.as_str());

        for expected in [first, SessionRevision::from_host("meta:1:6")] {
            let error = store
                .replace(
                    workspace.clone(),
                    file.clone(),
                    expected,
                    b"third".to_vec(),
                )
                .await
                .map(|_| ())
                .expect_err("mismatched revision");
            assert_eq!(error.code(), "agent.session_write_conflict");
        }
        let disk_path = directory.path().join(SESSION_ROOT).join(file.as_str());
        assert_eq!(std::fs::read(&disk_path).expect("read"), b"second");

        std::fs::remove_file(&disk_path).expect("remove");
        let error = store
            .replace(workspace, file, second, b"third".to_vec())
            .await
            .map(|_| ())
            .expect_err("missing file");
        assert_eq!(error.code(), "agent.session_not_found");
        assert!(!disk_path.exists());
    }

    #[tokio::test]
    async fn append_keeps_full_file_revisions_and_requests_periodic_compaction() {
        let (directory, store, workspace) = temporary_store().await;
        let file = SessionFile::new();
        let disk_path = directory.path().join(SESSION_ROOT).join(file.as_str());
        let mut content = b"header\n".to_vec();
        let mut revision = store
            .create(workspace.clone(), file.clone(), content.clone())
            .await
            .expect("create");
        for index in 0..COMPACTION_APPEND_THRESHOLD {
            let line = format!("line {index}\n").into_bytes();
            content.extend_from_slice(&line);
            revision = store
                .append(workspace.clone(), file.clone(), revision, line)
                .await
                .expect("append")
                .expect("appended revision");
            assert_eq!(
                revision.as_str(),
                FileRevision::from_bytes(&content).as_str()
            );
        }
        assert_eq!(std::fs::read(&disk_path).expect("read"), content);
        let loaded = store
            .load(workspace.clone(), file.clone())
            .await
            .expect("load");
        assert_eq!(loaded.revision.as_str(), revision.as_str());

        assert!(
            store
                .append(
                    workspace.clone(),
                    file.clone(),
                    revision.clone(),
                    b"last\n".to_vec(),
                )
                .await
                .expect("compaction request")
                .is_none()
        );
        assert_eq!(std::fs::read(&disk_path).expect("read"), content);
        content.extend_from_slice(b"last\n");
        let revision = store
            .replace(workspace.clone(), file.clone(), revision, content)
            .await
            .expect("compact");
        assert!(
            store
                .append(workspace, file, revision, b"next\n".to_vec())
                .await
                .expect("append after compaction")
                .is_some()
        );
    }

    #[tokio::test]
    async fn append_conflicts_after_an_external_edit() {
        let (directory, store, workspace) = temporary_store().await;
        let file = SessionFile::new();
        let first = store
            .create(workspace.clone(), file.clone(), b"first\n".to_vec())
            .await
            .expect("create");
        let second = store
            .append(workspace.clone(), file.clone(), first, b"second\n".to_vec())
            .await
            .expect("append")
            .expect("appended revision");
        let disk_path = directory.path().join(SESSION_ROOT).join(file.as_str());
        std::fs::write(&disk_path, b"external\n").expect("external edit");
        let error = store
            .append(
                workspace.clone(),
                file.clone(),
                second.clone(),
                b"third\n".to_vec(),
            )
            .await
            .map(|_| ())
            .expect_err("external edit");
        assert_eq!(error.code(), "agent.session_write_conflict");
        assert_eq!(std::fs::read(&disk_path).expect("read"), b"external\n");

        std::fs::remove_file(&disk_path).expect("remove");
        let error = store
            .append(workspace, file, second, b"third\n".to_vec())
            .await
            .map(|_| ())
            .expect_err("missing file");
        assert_eq!(error.code(), "agent.session_not_found");
        assert!(!disk_path.exists());
    }

    #[tokio::test]
    async fn listing_revision_depends_only_on_size_and_modified_time() {
        let (directory, store, workspace) = temporary_store().await;
        let file = SessionFile::new();
        store
            .create(workspace.clone(), file.clone(), b"first".to_vec())
            .await
            .expect("create");
        let disk_path = directory.path().join(SESSION_ROOT).join(file.as_str());
        for (content, seconds, expected) in [
            ("first", 1, "meta:1000:5"),
            ("first", 1, "meta:1000:5"),
            ("other", 1, "meta:1000:5"),
            ("other", 2, "meta:2000:5"),
            ("longer", 2, "meta:2000:6"),
        ] {
            std::fs::write(&disk_path, content).expect("write");
            File::options()
                .write(true)
                .open(&disk_path)
                .expect("open")
                .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
                .expect("set modified");
            let listings = store.list(workspace.clone()).await.expect("list");
            assert_eq!(listings.len(), 1);
            assert_eq!(listings[0].revision.as_str(), expected);
        }
    }
}
