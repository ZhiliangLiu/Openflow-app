use std::collections::HashMap;
use std::collections::HashSet;
use std::io;
use std::io::Read;
use std::io::Write;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::Weak;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use serde_json::Map;
use serde_json::Value;
use tokio::sync::Mutex as AsyncMutex;
use types::CancellationToken;
use uuid::Uuid;

use crate::error::WorkspaceError;
use crate::files::FileRevision;
use crate::files::Workspace;
use crate::files::WriteMode;
use crate::files::WriteOptions;
use crate::files::blocking;
use crate::files::hash_file;
use crate::path::WorkspacePath;
use crate::path::is_valid_segment;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryKind;
use crate::platform::entry_identity;

pub(crate) const OPENFLOW_DIRECTORY: &str = ".openflow";
pub(crate) const JOURNAL_DIRECTORY: &str = ".openflow/journal";
pub(crate) const LOCAL_STATE_PATH: &str = ".openflow/state.json";
const JOURNAL_VERSION: u64 = 1;
const MAX_INTENT_BYTES: u64 = 64 * 1024 * 1024;
const COMMIT_MARKER: &[u8] = b"commit";
const JOURNAL_RECORD_MODE: u16 = 0o700;
const FILE_MODE: u32 = 0o600;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum JournalFault {
    Stage,
    Intent,
    Commit,
    Apply { change: usize },
    DirectorySync,
    Cleanup,
}

#[derive(Clone, Debug)]
enum ProjectChangeOperation {
    Write {
        path: WorkspacePath,
        bytes: Arc<[u8]>,
        expected: Option<FileRevision>,
    },
    Delete {
        path: WorkspacePath,
        expected: FileRevision,
    },
    Move {
        from: WorkspacePath,
        to: WorkspacePath,
        expected: FileRevision,
    },
}

#[derive(Clone, Debug)]
pub struct ProjectChange {
    kind: ProjectChangeOperation,
}

impl ProjectChange {
    pub fn write(
        path: WorkspacePath,
        bytes: impl Into<Arc<[u8]>>,
        expected: Option<FileRevision>,
    ) -> Self {
        Self {
            kind: ProjectChangeOperation::Write {
                path,
                bytes: bytes.into(),
                expected,
            },
        }
    }

    pub fn create(path: WorkspacePath, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::write(path, bytes, None)
    }

    pub fn delete(path: WorkspacePath, expected: FileRevision) -> Self {
        Self {
            kind: ProjectChangeOperation::Delete { path, expected },
        }
    }

    pub fn move_file(from: WorkspacePath, to: WorkspacePath, expected: FileRevision) -> Self {
        Self {
            kind: ProjectChangeOperation::Move { from, to, expected },
        }
    }

    fn paths(&self) -> Vec<&WorkspacePath> {
        match &self.kind {
            ProjectChangeOperation::Write { path, .. }
            | ProjectChangeOperation::Delete { path, .. } => {
                vec![path]
            }
            ProjectChangeOperation::Move { from, to, .. } => vec![from, to],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProjectWriteBatch {
    changes: Vec<ProjectChange>,
}

impl ProjectWriteBatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, change: ProjectChange) {
        self.changes.push(change);
    }

    pub fn with(mut self, change: ProjectChange) -> Self {
        self.changes.push(change);
        self
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct PublishedRevision {
    path: WorkspacePath,
    revision: FileRevision,
}

impl PublishedRevision {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }
}

#[derive(Clone, Debug)]
pub struct PublishReceipt {
    transaction_id: String,
    revisions: Vec<PublishedRevision>,
}

impl PublishReceipt {
    pub fn transaction_id(&self) -> &str {
        &self.transaction_id
    }

    pub fn revisions(&self) -> &[PublishedRevision] {
        &self.revisions
    }

    pub fn revision(&self, path: &WorkspacePath) -> Option<&FileRevision> {
        self.revisions
            .iter()
            .find(|published| &published.path == path)
            .map(|published| &published.revision)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RecoveryConflict {
    Revision {
        transaction_id: String,
        path: WorkspacePath,
    },
    ParentIdentity {
        transaction_id: String,
        path: WorkspacePath,
    },
    Unreadable {
        transaction_id: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct RecoveryReport {
    completed: u64,
    discarded: u64,
    conflicts: Vec<RecoveryConflict>,
}

impl RecoveryReport {
    pub fn completed(&self) -> u64 {
        self.completed
    }

    pub fn discarded(&self) -> u64 {
        self.discarded
    }

    pub fn conflicts(&self) -> &[RecoveryConflict] {
        &self.conflicts
    }

    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum LocalStateStatus {
    Missing,
    Current(LocalState),
    Corrupt {
        revision: FileRevision,
    },
    ProjectMismatch {
        found: Option<String>,
        revision: FileRevision,
    },
}

#[derive(Clone, Debug)]
pub struct LocalState {
    project_id: String,
    value: Value,
    revision: FileRevision,
}

impl LocalState {
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn into_value(self) -> Value {
        self.value
    }
}

struct InFlightGuard {
    identity: EntryIdentity,
    paths: Vec<String>,
}

impl InFlightGuard {
    fn mark(identity: EntryIdentity, paths: &[WorkspacePath]) -> Self {
        let mut registry = in_flight()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut marked = Vec::with_capacity(paths.len());
        for path in paths {
            let text = path.as_str().to_owned();
            registry.insert((identity, text.clone()));
            marked.push(text);
        }
        Self {
            identity,
            paths: marked,
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut registry = in_flight()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for path in &self.paths {
            registry.remove(&(self.identity, path.clone()));
        }
    }
}

pub(crate) fn is_in_flight(identity: EntryIdentity, path: &WorkspacePath) -> bool {
    in_flight()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .contains(&(identity, path.as_str().to_owned()))
}

fn in_flight() -> &'static Mutex<HashSet<(EntryIdentity, String)>> {
    static IN_FLIGHT: OnceLock<Mutex<HashSet<(EntryIdentity, String)>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

fn journal_queues() -> &'static Mutex<HashMap<EntryIdentity, Weak<AsyncMutex<()>>>> {
    static QUEUES: OnceLock<Mutex<HashMap<EntryIdentity, Weak<AsyncMutex<()>>>>> = OnceLock::new();
    QUEUES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn journal_queue(identity: EntryIdentity) -> Arc<AsyncMutex<()>> {
    let mut queues = journal_queues()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(existing) = queues.get(&identity).and_then(Weak::upgrade) {
        return existing;
    }
    queues.retain(|_, entry| entry.strong_count() > 0);
    let queue = Arc::new(AsyncMutex::new(()));
    queues.insert(identity, Arc::downgrade(&queue));
    queue
}

struct IntentWrite {
    path: WorkspacePath,
    parent: EntryIdentity,
    leaf: String,
    expected: Option<FileRevision>,
    revision: FileRevision,
    staged: String,
}

struct IntentDelete {
    path: WorkspacePath,
    parent: EntryIdentity,
    leaf: String,
    expected: FileRevision,
}

struct IntentMove {
    from: WorkspacePath,
    parent: EntryIdentity,
    leaf: String,
    to: WorkspacePath,
    target_parent: EntryIdentity,
    target_leaf: String,
    expected: FileRevision,
}

enum IntentChange {
    Write(IntentWrite),
    Delete(IntentDelete),
    Move(IntentMove),
}

impl IntentChange {
    fn path(&self) -> &WorkspacePath {
        match self {
            Self::Write(write) => &write.path,
            Self::Delete(delete) => &delete.path,
            Self::Move(movement) => &movement.from,
        }
    }

    fn target_path(&self) -> Option<&WorkspacePath> {
        match self {
            Self::Write(_) | Self::Delete(_) => None,
            Self::Move(movement) => Some(&movement.to),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Write(write) => {
                let mut object = Map::new();
                object.insert("kind".to_owned(), Value::String("write".to_owned()));
                object.insert(
                    "path".to_owned(),
                    Value::String(write.path.as_str().to_owned()),
                );
                object.insert("parent_device".to_owned(), Value::from(write.parent.device));
                object.insert("parent_inode".to_owned(), Value::from(write.parent.inode));
                object.insert("leaf".to_owned(), Value::String(write.leaf.clone()));
                object.insert(
                    "expected".to_owned(),
                    write
                        .expected
                        .as_ref()
                        .map(|revision| Value::String(revision.as_str().to_owned()))
                        .unwrap_or(Value::Null),
                );
                object.insert(
                    "revision".to_owned(),
                    Value::String(write.revision.as_str().to_owned()),
                );
                object.insert("staged".to_owned(), Value::String(write.staged.clone()));
                Value::Object(object)
            }
            Self::Delete(delete) => {
                let mut object = Map::new();
                object.insert("kind".to_owned(), Value::String("delete".to_owned()));
                object.insert(
                    "path".to_owned(),
                    Value::String(delete.path.as_str().to_owned()),
                );
                object.insert(
                    "parent_device".to_owned(),
                    Value::from(delete.parent.device),
                );
                object.insert("parent_inode".to_owned(), Value::from(delete.parent.inode));
                object.insert("leaf".to_owned(), Value::String(delete.leaf.clone()));
                object.insert(
                    "expected".to_owned(),
                    Value::String(delete.expected.as_str().to_owned()),
                );
                Value::Object(object)
            }
            Self::Move(movement) => {
                let mut object = Map::new();
                object.insert("kind".to_owned(), Value::String("move".to_owned()));
                object.insert(
                    "path".to_owned(),
                    Value::String(movement.from.as_str().to_owned()),
                );
                object.insert(
                    "parent_device".to_owned(),
                    Value::from(movement.parent.device),
                );
                object.insert(
                    "parent_inode".to_owned(),
                    Value::from(movement.parent.inode),
                );
                object.insert("leaf".to_owned(), Value::String(movement.leaf.clone()));
                object.insert(
                    "target".to_owned(),
                    Value::String(movement.to.as_str().to_owned()),
                );
                object.insert(
                    "target_parent_device".to_owned(),
                    Value::from(movement.target_parent.device),
                );
                object.insert(
                    "target_parent_inode".to_owned(),
                    Value::from(movement.target_parent.inode),
                );
                object.insert(
                    "target_leaf".to_owned(),
                    Value::String(movement.target_leaf.clone()),
                );
                object.insert(
                    "expected".to_owned(),
                    Value::String(movement.expected.as_str().to_owned()),
                );
                Value::Object(object)
            }
        }
    }
}

static JOURNAL_SEQUENCE: AtomicU64 = AtomicU64::new(1);

fn next_journal_sequence() -> u64 {
    JOURNAL_SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

fn current_timestamp_nanos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

struct JournalIntent {
    transaction_id: String,
    sequence: u64,
    created_nanos: u64,
    changes: Vec<IntentChange>,
}

impl JournalIntent {
    fn to_value(&self) -> Value {
        let changes = self
            .changes
            .iter()
            .map(IntentChange::to_value)
            .collect::<Vec<_>>();
        let mut object = Map::new();
        object.insert("version".to_owned(), Value::from(JOURNAL_VERSION));
        object.insert(
            "transaction".to_owned(),
            Value::String(self.transaction_id.clone()),
        );
        object.insert("sequence".to_owned(), Value::from(self.sequence));
        object.insert("created_nanos".to_owned(), Value::from(self.created_nanos));
        object.insert("changes".to_owned(), Value::Array(changes));
        Value::Object(object)
    }

    fn from_value(value: &Value) -> Result<Self, WorkspaceError> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid_record("read journal intent"))?;
        let version = object.get("version").and_then(Value::as_u64);
        if version != Some(JOURNAL_VERSION) {
            return Err(invalid_record("read journal version"));
        }
        let transaction_id = required_text(object, "transaction")?.to_owned();
        let sequence = object.get("sequence").and_then(Value::as_u64).unwrap_or(0);
        let created_nanos = object
            .get("created_nanos")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let changes = object
            .get("changes")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid_record("read journal changes"))?;
        if changes.is_empty() {
            return Err(invalid_record("read journal changes"));
        }
        let changes = changes
            .iter()
            .map(IntentChange::from_value)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            transaction_id,
            sequence,
            created_nanos,
            changes,
        })
    }
}

impl IntentChange {
    fn from_value(value: &Value) -> Result<Self, WorkspaceError> {
        let object = value
            .as_object()
            .ok_or_else(|| invalid_record("read journal change"))?;
        match required_text(object, "kind")? {
            "write" => {
                let expected = match object.get("expected") {
                    Some(Value::Null) | None => None,
                    Some(Value::String(text)) => Some(FileRevision::from_text(text.clone())?),
                    Some(_) => return Err(invalid_record("read journal revision")),
                };
                Ok(Self::Write(IntentWrite {
                    path: required_path(object, "path")?,
                    parent: required_identity(object, "parent_device", "parent_inode")?,
                    leaf: required_leaf(object, "leaf")?,
                    expected,
                    revision: FileRevision::from_text(
                        required_text(object, "revision")?.to_owned(),
                    )?,
                    staged: required_staged(object, "staged")?,
                }))
            }
            "delete" => Ok(Self::Delete(IntentDelete {
                path: required_path(object, "path")?,
                parent: required_identity(object, "parent_device", "parent_inode")?,
                leaf: required_leaf(object, "leaf")?,
                expected: FileRevision::from_text(required_text(object, "expected")?.to_owned())?,
            })),
            "move" => Ok(Self::Move(IntentMove {
                from: required_path(object, "path")?,
                parent: required_identity(object, "parent_device", "parent_inode")?,
                leaf: required_leaf(object, "leaf")?,
                to: required_path(object, "target")?,
                target_parent: required_identity(
                    object,
                    "target_parent_device",
                    "target_parent_inode",
                )?,
                target_leaf: required_leaf(object, "target_leaf")?,
                expected: FileRevision::from_text(required_text(object, "expected")?.to_owned())?,
            })),
            _ => Err(invalid_record("read journal change")),
        }
    }
}

fn required_text<'a>(
    object: &'a Map<String, Value>,
    key: &'static str,
) -> Result<&'a str, WorkspaceError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid_record("read journal field"))
}

fn required_path(
    object: &Map<String, Value>,
    key: &'static str,
) -> Result<WorkspacePath, WorkspaceError> {
    let text = required_text(object, key)?;
    let path = WorkspacePath::parse(text).map_err(|_| invalid_record("read journal path"))?;
    if path.as_str().is_empty() || is_journal_path(&path) {
        return Err(invalid_record("read journal path"));
    }
    Ok(path)
}

fn required_leaf(object: &Map<String, Value>, key: &'static str) -> Result<String, WorkspaceError> {
    let text = required_text(object, key)?;
    if !is_valid_segment(text) {
        return Err(invalid_record("read journal leaf"));
    }
    Ok(text.to_owned())
}

fn required_staged(
    object: &Map<String, Value>,
    key: &'static str,
) -> Result<String, WorkspaceError> {
    let text = required_text(object, key)?;
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_record("read journal stage"));
    }
    Ok(text.to_owned())
}

fn required_identity(
    object: &Map<String, Value>,
    device_key: &'static str,
    inode_key: &'static str,
) -> Result<EntryIdentity, WorkspaceError> {
    let device = object
        .get(device_key)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid_record("read journal identity"))?;
    let inode = object
        .get(inode_key)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid_record("read journal identity"))?;
    Ok(EntryIdentity { device, inode })
}

struct PreparedJournal {
    intent: JournalIntent,
    revisions: Vec<PublishedRevision>,
}

enum StageFailure {
    Injected(WorkspaceError),
    Failed(WorkspaceError),
}

enum ApplyFailure {
    Conflict(RecoveryConflict),
    Failed(WorkspaceError),
}

impl Workspace {
    pub async fn publish_batch(
        &self,
        batch: ProjectWriteBatch,
        cancel: &CancellationToken,
    ) -> Result<PublishReceipt, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        if batch.is_empty() {
            return Ok(PublishReceipt {
                transaction_id: Uuid::new_v4().hyphenated().to_string(),
                revisions: Vec::new(),
            });
        }
        let queue = journal_queue(self.root().identity());
        let _queue = tokio::select! {
            queue = queue.lock() => queue,
            _ = cancel.cancelled() => return Err(WorkspaceError::Cancelled),
        };
        self.create_private_directory(&openflow_directory()?)
            .await?;
        self.create_private_directory(&journal_directory()?).await?;
        let workspace = self.clone();
        let cancel = cancel.clone();
        blocking("publish project batch", move || {
            workspace.publish_batch_blocking(batch, &cancel)
        })
        .await
    }

    pub async fn pending_recovery(
        &self,
        cancel: &CancellationToken,
    ) -> Result<bool, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let queue = journal_queue(self.root().identity());
        let _queue = tokio::select! {
            queue = queue.lock() => queue,
            _ = cancel.cancelled() => return Err(WorkspaceError::Cancelled),
        };
        let workspace = self.clone();
        let cancel = cancel.clone();
        blocking("inspect project journal", move || {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let journal = match workspace.resolve_directory(&journal_directory()?) {
                Ok(journal) => journal,
                Err(WorkspaceError::NotFound) => return Ok(false),
                Err(error) => return Err(error),
            };
            has_committed_record(&journal)
        })
        .await
    }

    pub(crate) fn ensure_no_committed_record(&self) -> Result<(), WorkspaceError> {
        let journal = match self.resolve_directory(&journal_directory()?) {
            Ok(journal) => journal,
            Err(WorkspaceError::NotFound) => return Ok(()),
            Err(error) => return Err(error),
        };
        if has_committed_record(&journal)? {
            return Err(WorkspaceError::RecoveryRequired);
        }
        Ok(())
    }

    pub async fn recover_project(
        &self,
        cancel: &CancellationToken,
    ) -> Result<RecoveryReport, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let queue = journal_queue(self.root().identity());
        let _queue = tokio::select! {
            queue = queue.lock() => queue,
            _ = cancel.cancelled() => return Err(WorkspaceError::Cancelled),
        };
        let workspace = self.clone();
        let cancel = cancel.clone();
        blocking("recover project journal", move || {
            workspace.recover_project_blocking(&cancel)
        })
        .await
    }

    pub async fn read_local_state(
        &self,
        expected_project_id: &str,
        cancel: &CancellationToken,
    ) -> Result<LocalStateStatus, WorkspaceError> {
        if expected_project_id.trim().is_empty() {
            return Err(WorkspaceError::InvalidSettingsValue);
        }
        let path = local_state_path()?;
        let content = match self.read(&path, cancel).await {
            Ok(content) => content,
            Err(WorkspaceError::NotFound) => return Ok(LocalStateStatus::Missing),
            Err(error) => return Err(error),
        };
        let (bytes, revision) = content.into_parts();
        let value = match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(object)) => Value::Object(object),
            Ok(_) | Err(_) => return Ok(LocalStateStatus::Corrupt { revision }),
        };
        let project_id = value
            .get("project_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        match project_id {
            Some(project_id) if project_id == expected_project_id => {
                Ok(LocalStateStatus::Current(LocalState {
                    project_id,
                    value,
                    revision,
                }))
            }
            found => Ok(LocalStateStatus::ProjectMismatch { found, revision }),
        }
    }

    pub async fn write_local_state(
        &self,
        project_id: &str,
        value: Value,
        expected: Option<&FileRevision>,
        cancel: &CancellationToken,
    ) -> Result<FileRevision, WorkspaceError> {
        if project_id.trim().is_empty() {
            return Err(WorkspaceError::InvalidSettingsValue);
        }
        let Value::Object(mut object) = value else {
            return Err(WorkspaceError::InvalidSettingsValue);
        };
        if let Some(existing) = object.get("project_id")
            && existing.as_str() != Some(project_id)
        {
            return Err(WorkspaceError::Conflict);
        }
        let current = match self.read_local_state(project_id, cancel).await? {
            LocalStateStatus::Missing => None,
            LocalStateStatus::Current(state) => Some(state.revision),
            LocalStateStatus::Corrupt { .. } => return Err(WorkspaceError::Conflict),
            LocalStateStatus::ProjectMismatch { revision, .. } => {
                if expected != Some(&revision) {
                    return Err(WorkspaceError::Conflict);
                }
                Some(revision)
            }
        };
        if let Some(expected) = expected
            && current.as_ref() != Some(expected)
        {
            return Err(WorkspaceError::Conflict);
        }
        object.insert(
            "project_id".to_owned(),
            Value::String(project_id.to_owned()),
        );
        let mut bytes = serde_json::to_vec_pretty(&Value::Object(object))
            .map_err(|_| WorkspaceError::InvalidSettingsValue)?;
        bytes.push(b'\n');
        self.create_private_directory(&openflow_directory()?)
            .await?;
        let path = local_state_path()?;
        let mode = match current {
            Some(revision) => WriteMode::Overwrite {
                expected: Some(revision),
            },
            None => WriteMode::CreateNew,
        };
        let result = self
            .write_with_options(
                &path,
                &bytes,
                mode,
                WriteOptions::default()
                    .owner_only()
                    .with_cancel(cancel.clone()),
            )
            .await;
        match result {
            Ok(revision) => Ok(revision),
            Err(WorkspaceError::AlreadyExists) => Err(WorkspaceError::Conflict),
            Err(error) => Err(error),
        }
    }

    fn publish_batch_blocking(
        &self,
        batch: ProjectWriteBatch,
        cancel: &CancellationToken,
    ) -> Result<PublishReceipt, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let started = Instant::now();
        let fault = self.journal_fault();
        let journal_path = journal_directory()?;
        let mut paths = Vec::new();
        for change in &batch.changes {
            paths.extend(change.paths().into_iter().cloned());
        }
        let mut path_refs = paths.iter().collect::<Vec<_>>();
        path_refs.push(&journal_path);
        let _structural = self.lock_structure(&path_refs)?;
        let journal = self.resolve_directory(&journal_path)?;
        if has_committed_record(&journal)? {
            logging::warn!(
                state = "degraded",
                count = 1_u64,
                "workspace.project_batch_publication_blocked_by_unrecovered_journal"
            );
            return Err(WorkspaceError::RecoveryRequired);
        }
        let prepared = self.prepare_batch(&journal, &batch, fault, cancel)?;
        if cancel.is_cancelled() {
            remove_record(&journal, &prepared.intent.transaction_id);
            return Err(WorkspaceError::Cancelled);
        }
        let record = journal.open_dir(&prepared.intent.transaction_id)?;
        let _in_flight = InFlightGuard::mark(self.root().identity(), &paths);
        if fault == Some(JournalFault::Commit) {
            return Err(injected_fault());
        }
        write_record_file(&record, "commit", COMMIT_MARKER).map_err(|error| {
            if matches!(record_is_committed(&record), Ok(false)) {
                return error;
            }
            journal_recovery_error(&error)
        })?;
        record
            .sync()
            .map_err(|error| journal_recovery_error(&error))?;
        journal
            .sync()
            .map_err(|error| journal_recovery_error(&error))?;
        let parents = match self.apply_record(&record, &prepared.intent, fault) {
            Ok(parents) => parents,
            Err(ApplyFailure::Conflict(_)) => {
                logging::warn!(
                    state = "degraded",
                    count = 1_u64,
                    "workspace.project_batch_publication_needs_journal_recovery"
                );
                return Err(WorkspaceError::RecoveryRequired);
            }
            Err(ApplyFailure::Failed(error)) => {
                return Err(journal_recovery_error(&error));
            }
        };
        if fault == Some(JournalFault::DirectorySync) {
            return Err(WorkspaceError::RecoveryRequired);
        }
        sync_directories(&parents).map_err(|error| journal_recovery_error(&error))?;
        journal
            .sync()
            .map_err(|error| journal_recovery_error(&error))?;
        if fault == Some(JournalFault::Cleanup) {
            return Err(WorkspaceError::RecoveryRequired);
        }
        remove_record(&journal, &prepared.intent.transaction_id);
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        logging::debug!(
            state = "success",
            count = prepared.intent.changes.len(),
            duration_ms,
            "workspace.project_batch_published"
        );
        Ok(PublishReceipt {
            transaction_id: prepared.intent.transaction_id.clone(),
            revisions: prepared.revisions,
        })
    }

    fn prepare_batch(
        &self,
        journal: &DirectoryHandle,
        batch: &ProjectWriteBatch,
        fault: Option<JournalFault>,
        cancel: &CancellationToken,
    ) -> Result<PreparedJournal, WorkspaceError> {
        let transaction_id = Uuid::new_v4().hyphenated().to_string();
        let mut changes = Vec::with_capacity(batch.changes.len());
        let mut revisions = Vec::new();
        let mut occupied = HashSet::new();
        for change in &batch.changes {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let prepared = self.prepare_change(change, changes.len(), &mut occupied)?;
            if let IntentChange::Write(write) = &prepared {
                revisions.push(PublishedRevision {
                    path: write.path.clone(),
                    revision: write.revision.clone(),
                });
            }
            if let IntentChange::Move(movement) = &prepared {
                revisions.push(PublishedRevision {
                    path: movement.to.clone(),
                    revision: movement.expected.clone(),
                });
            }
            changes.push(prepared);
        }
        let record_name = transaction_id.clone();
        journal.create_dir_mode(&record_name, JOURNAL_RECORD_MODE)?;
        let record = journal.open_dir(&record_name)?;
        let intent = JournalIntent {
            transaction_id,
            sequence: next_journal_sequence(),
            created_nanos: current_timestamp_nanos(),
            changes,
        };
        self.stage_record(journal, &record, &intent, batch, fault, cancel)
            .map_err(|failure| match failure {
                StageFailure::Injected(error) => error,
                StageFailure::Failed(error) => {
                    remove_record(journal, &record_name);
                    error
                }
            })?;
        Ok(PreparedJournal { intent, revisions })
    }

    fn prepare_change(
        &self,
        change: &ProjectChange,
        index: usize,
        occupied: &mut HashSet<String>,
    ) -> Result<IntentChange, WorkspaceError> {
        match &change.kind {
            ProjectChangeOperation::Write {
                path,
                bytes,
                expected,
            } => {
                let (parent, leaf, parent_path) = self.prepare_target(path, occupied)?;
                let (expected, leaf, path) = match expected {
                    Some(expected) => {
                        let info = parent.inspect(&leaf)?.ok_or(WorkspaceError::Conflict)?;
                        if info.kind != EntryKind::File {
                            return Err(WorkspaceError::UnsupportedEntry);
                        }
                        let file = parent.open_regular_file(&leaf)?;
                        let file_identity = entry_identity(&file)?;
                        if hash_file(file)? != *expected {
                            return Err(WorkspaceError::Conflict);
                        }
                        let name = parent.resolve_actual_name(&leaf, file_identity, || {
                            let file = parent.open_regular_file(&leaf)?;
                            entry_identity(&file)
                        })?;
                        let path = parent_path.join(&name)?;
                        (Some(expected.clone()), name, path)
                    }
                    None => {
                        if parent.inspect(&leaf)?.is_some() {
                            return Err(WorkspaceError::AlreadyExists);
                        }
                        let path = parent_path.join(&leaf)?;
                        (None, leaf, path)
                    }
                };
                Ok(IntentChange::Write(IntentWrite {
                    path,
                    parent: parent.identity(),
                    leaf,
                    expected,
                    revision: FileRevision::from_bytes(bytes),
                    staged: index.to_string(),
                }))
            }
            ProjectChangeOperation::Delete { path, expected } => {
                let (parent, leaf, parent_path) = self.prepare_target(path, occupied)?;
                let info = parent.inspect(&leaf)?.ok_or(WorkspaceError::Conflict)?;
                if info.kind != EntryKind::File {
                    return Err(WorkspaceError::UnsupportedEntry);
                }
                let file = parent.open_regular_file(&leaf)?;
                let file_identity = entry_identity(&file)?;
                if hash_file(file)? != *expected {
                    return Err(WorkspaceError::Conflict);
                }
                let name = parent.resolve_actual_name(&leaf, file_identity, || {
                    let file = parent.open_regular_file(&leaf)?;
                    entry_identity(&file)
                })?;
                Ok(IntentChange::Delete(IntentDelete {
                    path: parent_path.join(&name)?,
                    parent: parent.identity(),
                    leaf: name,
                    expected: expected.clone(),
                }))
            }
            ProjectChangeOperation::Move { from, to, expected } => {
                let (parent, leaf, parent_path) = self.prepare_target(from, occupied)?;
                let info = parent.inspect(&leaf)?.ok_or(WorkspaceError::Conflict)?;
                if info.kind != EntryKind::File {
                    return Err(WorkspaceError::UnsupportedEntry);
                }
                let file = parent.open_regular_file(&leaf)?;
                let file_identity = entry_identity(&file)?;
                if hash_file(file)? != *expected {
                    return Err(WorkspaceError::Conflict);
                }
                let name = parent.resolve_actual_name(&leaf, file_identity, || {
                    let file = parent.open_regular_file(&leaf)?;
                    entry_identity(&file)
                })?;
                let from_path = parent_path.join(&name)?;
                let (target_parent, target_leaf, target_path) =
                    self.prepare_target(to, occupied)?;
                if target_parent.inspect(&target_leaf)?.is_some() {
                    return Err(WorkspaceError::AlreadyExists);
                }
                if target_parent.identity().device != parent.identity().device {
                    return Err(WorkspaceError::UnsupportedFilesystem);
                }
                Ok(IntentChange::Move(IntentMove {
                    from: from_path,
                    parent: parent.identity(),
                    leaf: name,
                    to: target_path.join(&target_leaf)?,
                    target_parent: target_parent.identity(),
                    target_leaf,
                    expected: expected.clone(),
                }))
            }
        }
    }

    fn prepare_target(
        &self,
        path: &WorkspacePath,
        occupied: &mut HashSet<String>,
    ) -> Result<(DirectoryHandle, String, WorkspacePath), WorkspaceError> {
        if path.as_str().is_empty() || is_journal_path(path) {
            return Err(WorkspaceError::Protected);
        }
        if !occupied.insert(path.as_str().to_lowercase()) {
            return Err(WorkspaceError::InvalidPath);
        }
        self.resolve_access_parent(path)
    }

    fn stage_record(
        &self,
        journal: &DirectoryHandle,
        record: &DirectoryHandle,
        intent: &JournalIntent,
        batch: &ProjectWriteBatch,
        fault: Option<JournalFault>,
        cancel: &CancellationToken,
    ) -> Result<(), StageFailure> {
        if intent
            .changes
            .iter()
            .any(|change| matches!(change, IntentChange::Write(_)))
        {
            record
                .create_dir_mode("stage", JOURNAL_RECORD_MODE)
                .map_err(StageFailure::Failed)?;
            let stage = record.open_dir("stage").map_err(StageFailure::Failed)?;
            for (index, change) in batch.changes.iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(StageFailure::Failed(WorkspaceError::Cancelled));
                }
                if let ProjectChangeOperation::Write { bytes, .. } = &change.kind {
                    write_record_file(&stage, &index.to_string(), bytes)
                        .map_err(StageFailure::Failed)?;
                }
            }
            stage.sync().map_err(StageFailure::Failed)?;
        }
        if fault == Some(JournalFault::Stage) {
            return Err(StageFailure::Injected(injected_fault()));
        }
        let bytes = serde_json::to_vec(&intent.to_value())
            .map_err(|_| StageFailure::Failed(invalid_record("serialize journal intent")))?;
        if fault == Some(JournalFault::Intent) {
            let partial = &bytes[..bytes.len() / 2];
            write_partial_file(record, "intent.json", partial).map_err(StageFailure::Failed)?;
            return Err(StageFailure::Injected(injected_fault()));
        }
        write_record_file(record, "intent.json", &bytes).map_err(StageFailure::Failed)?;
        record.sync().map_err(StageFailure::Failed)?;
        journal.sync().map_err(StageFailure::Failed)?;
        Ok(())
    }

    fn apply_record(
        &self,
        record: &DirectoryHandle,
        intent: &JournalIntent,
        fault: Option<JournalFault>,
    ) -> Result<Vec<DirectoryHandle>, ApplyFailure> {
        let mut parents = Vec::new();
        for (index, change) in intent.changes.iter().enumerate() {
            if fault == Some(JournalFault::Apply { change: index }) {
                return Err(ApplyFailure::Failed(injected_fault()));
            }
            let touched = self.apply_change(record, intent, change)?;
            merge_parents(&mut parents, touched);
        }
        Ok(parents)
    }

    fn apply_change(
        &self,
        record: &DirectoryHandle,
        intent: &JournalIntent,
        change: &IntentChange,
    ) -> Result<Vec<DirectoryHandle>, ApplyFailure> {
        match change {
            IntentChange::Write(write) => self.apply_write(record, &intent.transaction_id, write),
            IntentChange::Delete(delete) => self.apply_delete(&intent.transaction_id, delete),
            IntentChange::Move(movement) => self.apply_move(&intent.transaction_id, movement),
        }
    }

    fn apply_write(
        &self,
        record: &DirectoryHandle,
        transaction_id: &str,
        write: &IntentWrite,
    ) -> Result<Vec<DirectoryHandle>, ApplyFailure> {
        let parent = self.resolve_checked_parent(&write.path, write.parent, transaction_id)?;
        let current = match parent.inspect(&write.leaf) {
            Ok(current) => current,
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                return Err(revision_conflict(transaction_id, &write.path));
            }
            Err(error) => return Err(ApplyFailure::Failed(error)),
        };
        let current_revision = match current {
            Some(info) if info.kind == EntryKind::File => {
                let file = parent
                    .open_regular_file(&write.leaf)
                    .map_err(ApplyFailure::Failed)?;
                Some(hash_file(file).map_err(ApplyFailure::Failed)?)
            }
            Some(_) => return Err(revision_conflict(transaction_id, &write.path)),
            None => None,
        };
        if current_revision.as_ref() == Some(&write.revision) {
            return Ok(vec![parent]);
        }
        let can_apply = match &current_revision {
            Some(current) => write.expected.as_ref() == Some(current),
            None => write.expected.is_none(),
        };
        if !can_apply {
            return Err(revision_conflict(transaction_id, &write.path));
        }
        let bytes = self.staged_bytes(record, transaction_id, write)?;
        let replace = write.expected.is_some();
        match publish_bytes(&parent, &write.leaf, &bytes, replace) {
            Ok(()) => Ok(vec![parent]),
            Err(WorkspaceError::AlreadyExists) => {
                Err(revision_conflict(transaction_id, &write.path))
            }
            Err(error) => Err(ApplyFailure::Failed(error)),
        }
    }

    fn apply_delete(
        &self,
        transaction_id: &str,
        delete: &IntentDelete,
    ) -> Result<Vec<DirectoryHandle>, ApplyFailure> {
        let parent = self.resolve_checked_parent(&delete.path, delete.parent, transaction_id)?;
        let current = match parent.inspect(&delete.leaf) {
            Ok(current) => current,
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                return Err(revision_conflict(transaction_id, &delete.path));
            }
            Err(error) => return Err(ApplyFailure::Failed(error)),
        };
        let Some(info) = current else {
            return Ok(vec![parent]);
        };
        if info.kind != EntryKind::File {
            return Err(revision_conflict(transaction_id, &delete.path));
        }
        let file = parent
            .open_regular_file(&delete.leaf)
            .map_err(ApplyFailure::Failed)?;
        if hash_file(file).map_err(ApplyFailure::Failed)? != delete.expected {
            return Err(revision_conflict(transaction_id, &delete.path));
        }
        parent
            .remove_file(&delete.leaf)
            .map_err(ApplyFailure::Failed)?;
        Ok(vec![parent])
    }

    fn apply_move(
        &self,
        transaction_id: &str,
        movement: &IntentMove,
    ) -> Result<Vec<DirectoryHandle>, ApplyFailure> {
        let source =
            self.resolve_checked_parent(&movement.from, movement.parent, transaction_id)?;
        let target =
            self.resolve_checked_parent(&movement.to, movement.target_parent, transaction_id)?;
        let source_revision = match source.inspect(&movement.leaf) {
            Ok(Some(info)) if info.kind == EntryKind::File => {
                let file = source
                    .open_regular_file(&movement.leaf)
                    .map_err(ApplyFailure::Failed)?;
                Some(hash_file(file).map_err(ApplyFailure::Failed)?)
            }
            Ok(Some(_)) => return Err(revision_conflict(transaction_id, &movement.from)),
            Ok(None) => None,
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                return Err(revision_conflict(transaction_id, &movement.from));
            }
            Err(error) => return Err(ApplyFailure::Failed(error)),
        };
        let target_revision = match target.inspect(&movement.target_leaf) {
            Ok(Some(info)) if info.kind == EntryKind::File => {
                let file = target
                    .open_regular_file(&movement.target_leaf)
                    .map_err(ApplyFailure::Failed)?;
                Some(hash_file(file).map_err(ApplyFailure::Failed)?)
            }
            Ok(Some(_)) => return Err(revision_conflict(transaction_id, &movement.to)),
            Ok(None) => None,
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                return Err(revision_conflict(transaction_id, &movement.to));
            }
            Err(error) => return Err(ApplyFailure::Failed(error)),
        };
        if target_revision.as_ref() == Some(&movement.expected) {
            if source_revision.is_none() {
                return Ok(vec![source, target]);
            }
            return Err(revision_conflict(transaction_id, &movement.to));
        }
        if target_revision.is_some() || source_revision.as_ref() != Some(&movement.expected) {
            return Err(revision_conflict(transaction_id, &movement.from));
        }
        source
            .rename(&movement.leaf, &target, &movement.target_leaf, false)
            .map_err(ApplyFailure::Failed)?;
        Ok(vec![source, target])
    }

    fn resolve_checked_parent(
        &self,
        path: &WorkspacePath,
        expected: EntryIdentity,
        transaction_id: &str,
    ) -> Result<DirectoryHandle, ApplyFailure> {
        match self.resolve_access_parent(path) {
            Ok((parent, _, _)) if parent.identity() == expected => Ok(parent),
            Ok(_) => Err(ApplyFailure::Conflict(RecoveryConflict::ParentIdentity {
                transaction_id: transaction_id.to_owned(),
                path: path.clone(),
            })),
            Err(WorkspaceError::NotFound) => {
                Err(ApplyFailure::Conflict(RecoveryConflict::ParentIdentity {
                    transaction_id: transaction_id.to_owned(),
                    path: path.clone(),
                }))
            }
            Err(error) => Err(ApplyFailure::Failed(error)),
        }
    }

    fn staged_bytes(
        &self,
        record: &DirectoryHandle,
        transaction_id: &str,
        write: &IntentWrite,
    ) -> Result<Vec<u8>, ApplyFailure> {
        let unreadable = || {
            ApplyFailure::Conflict(RecoveryConflict::Unreadable {
                transaction_id: transaction_id.to_owned(),
            })
        };
        let stage = match record.open_dir("stage") {
            Ok(stage) => stage,
            Err(
                WorkspaceError::NotFound
                | WorkspaceError::Symlink
                | WorkspaceError::UnsupportedEntry,
            ) => return Err(unreadable()),
            Err(error) => return Err(ApplyFailure::Failed(error)),
        };
        let mut file = match stage.open_regular_file(&write.staged) {
            Ok(file) => file,
            Err(
                WorkspaceError::NotFound
                | WorkspaceError::Symlink
                | WorkspaceError::UnsupportedEntry,
            ) => return Err(unreadable()),
            Err(error) => return Err(ApplyFailure::Failed(error)),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|error| {
            ApplyFailure::Failed(WorkspaceError::io("read staged journal file", None, error))
        })?;
        if FileRevision::from_bytes(&bytes) != write.revision {
            return Err(unreadable());
        }
        Ok(bytes)
    }

    fn recover_project_blocking(
        &self,
        cancel: &CancellationToken,
    ) -> Result<RecoveryReport, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let journal = match self.resolve_directory(&journal_directory()?) {
            Ok(journal) => journal,
            Err(WorkspaceError::NotFound) => return Ok(RecoveryReport::default()),
            Err(error) => return Err(error),
        };
        let mut names = Vec::new();
        for entry in journal.entries()? {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let entry = entry.map_err(|error| WorkspaceError::io("list journal", None, error))?;
            let file_type = entry
                .file_type()
                .map_err(|error| WorkspaceError::io("read journal entry", None, error))?;
            if !file_type.is_dir() {
                continue;
            }
            if let Some(name) = entry.file_name().to_str() {
                names.push(name.to_owned());
            }
        }
        names.sort();
        let mut report = RecoveryReport::default();
        let mut committed_records = Vec::new();
        for name in names {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            if !is_record_name(&name) {
                continue;
            }
            let record = match journal.open_dir(&name) {
                Ok(record) => record,
                Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(error),
            };
            let committed = match record_is_committed(&record) {
                Ok(committed) => committed,
                Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                    report.conflicts.push(RecoveryConflict::Unreadable {
                        transaction_id: name,
                    });
                    continue;
                }
                Err(error) => return Err(error),
            };
            if !committed {
                remove_record(&journal, &name);
                report.discarded = report.discarded.saturating_add(1);
                continue;
            }
            let intent = match read_intent(&record) {
                Ok(intent) => intent,
                Err(_) => {
                    report.conflicts.push(RecoveryConflict::Unreadable {
                        transaction_id: name,
                    });
                    continue;
                }
            };
            let commit_time = record
                .inspect("commit")
                .ok()
                .flatten()
                .map(|info| info.modified)
                .unwrap_or(UNIX_EPOCH);
            committed_records.push((
                (
                    commit_time,
                    intent.created_nanos,
                    intent.sequence,
                    name.clone(),
                ),
                name,
                record,
                intent,
            ));
        }
        committed_records.sort_by(|left, right| left.0.cmp(&right.0));
        for (_, name, record, intent) in committed_records {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let mut paths = Vec::new();
            for change in &intent.changes {
                paths.push(change.path().clone());
                if let Some(target) = change.target_path() {
                    paths.push(target.clone());
                }
            }
            let path_refs = paths.iter().collect::<Vec<_>>();
            let _structural = self.lock_structure(&path_refs)?;
            let _in_flight = InFlightGuard::mark(self.root().identity(), &paths);
            match self.apply_record(&record, &intent, None) {
                Ok(parents) => {
                    sync_directories(&parents)?;
                    journal.sync()?;
                    remove_record(&journal, &name);
                    report.completed = report.completed.saturating_add(1);
                }
                Err(ApplyFailure::Conflict(conflict)) => {
                    report.conflicts.push(conflict);
                }
                Err(ApplyFailure::Failed(error)) => return Err(error),
            }
        }
        if !report.is_clean() {
            logging::warn!(
                state = "degraded",
                count = report.conflicts.len(),
                "workspace.project_journal_recovery_requires_attention"
            );
        }
        logging::debug!(
            state = "success",
            count = report.completed.saturating_add(report.discarded),
            "workspace.project_journal_recovery_finished"
        );
        Ok(report)
    }
}

fn openflow_directory() -> Result<WorkspacePath, WorkspaceError> {
    WorkspacePath::parse(OPENFLOW_DIRECTORY)
}

fn journal_directory() -> Result<WorkspacePath, WorkspaceError> {
    WorkspacePath::parse(JOURNAL_DIRECTORY)
}

fn local_state_path() -> Result<WorkspacePath, WorkspaceError> {
    WorkspacePath::parse(LOCAL_STATE_PATH)
}

pub(crate) fn is_journal_path(path: &WorkspacePath) -> bool {
    let mut segments = path.segments();
    matches!(
        (segments.next(), segments.next()),
        (Some(first), Some(second))
            if first.eq_ignore_ascii_case(OPENFLOW_DIRECTORY)
                && second.eq_ignore_ascii_case("journal")
    )
}
fn is_record_name(name: &str) -> bool {
    Uuid::parse_str(name).is_ok_and(|uuid| uuid.hyphenated().to_string() == name)
}

fn invalid_record(operation: &'static str) -> WorkspaceError {
    WorkspaceError::io(
        operation,
        None,
        io::Error::new(io::ErrorKind::InvalidData, "journal record is invalid"),
    )
}

fn injected_fault() -> WorkspaceError {
    WorkspaceError::io(
        "injected journal fault",
        None,
        io::Error::other("injected journal fault"),
    )
}

fn journal_recovery_error(error: &WorkspaceError) -> WorkspaceError {
    logging::warn!(
        state = "degraded",
        count = 1_u64,
        "error.code" = %error.code(),
        "workspace.project_batch_publication_needs_journal_recovery"
    );
    WorkspaceError::RecoveryRequired
}

fn revision_conflict(transaction_id: &str, path: &WorkspacePath) -> ApplyFailure {
    ApplyFailure::Conflict(RecoveryConflict::Revision {
        transaction_id: transaction_id.to_owned(),
        path: path.clone(),
    })
}

fn write_record_file(
    directory: &DirectoryHandle,
    name: &str,
    bytes: &[u8],
) -> Result<(), WorkspaceError> {
    let mut file = directory.create_temp_file(name, FILE_MODE)?;
    let written = (|| {
        file.write_all(bytes)
            .map_err(|error| WorkspaceError::io("write journal file", None, error))?;
        file.sync_all()
            .map_err(|error| WorkspaceError::io("sync journal file", None, error))
    })();
    drop(file);
    written
}

fn write_partial_file(
    directory: &DirectoryHandle,
    name: &str,
    bytes: &[u8],
) -> Result<(), WorkspaceError> {
    let mut file = directory.create_temp_file(name, FILE_MODE)?;
    let written = file
        .write_all(bytes)
        .map_err(|error| WorkspaceError::io("write journal file", None, error));
    drop(file);
    written
}

fn has_committed_record(journal: &DirectoryHandle) -> Result<bool, WorkspaceError> {
    for entry in journal.entries()? {
        let entry = entry.map_err(|error| WorkspaceError::io("list journal", None, error))?;
        let file_type = entry
            .file_type()
            .map_err(|error| WorkspaceError::io("read journal entry", None, error))?;
        if !file_type.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_record_name(&name) {
            continue;
        }
        let record = match journal.open_dir(&name) {
            Ok(record) => record,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error),
        };
        match record_is_committed(&record) {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => return Ok(true),
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn record_is_committed(record: &DirectoryHandle) -> Result<bool, WorkspaceError> {
    let mut file = match record.open_regular_file("commit") {
        Ok(file) => file,
        Err(WorkspaceError::NotFound) => return Ok(false),
        Err(error) => return Err(error),
    };
    let length = file
        .metadata()
        .map_err(|error| WorkspaceError::io("read journal commit", None, error))?
        .len();
    if length != COMMIT_MARKER.len() as u64 {
        return Ok(false);
    }
    let mut bytes = Vec::with_capacity(COMMIT_MARKER.len());
    file.read_to_end(&mut bytes)
        .map_err(|error| WorkspaceError::io("read journal commit", None, error))?;
    Ok(bytes == COMMIT_MARKER)
}

fn read_intent(record: &DirectoryHandle) -> Result<JournalIntent, WorkspaceError> {
    let mut file = record.open_regular_file("intent.json")?;
    let length = file
        .metadata()
        .map_err(|error| WorkspaceError::io("read journal intent", None, error))?
        .len();
    if length > MAX_INTENT_BYTES {
        return Err(invalid_record("read journal intent"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| WorkspaceError::io("read journal intent", None, error))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| invalid_record("parse journal"))?;
    JournalIntent::from_value(&value)
}

fn remove_record(journal: &DirectoryHandle, record_name: &str) {
    if journal.remove_dir_all(record_name).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.journal_record_cleanup_failed"
        );
        return;
    }
    if journal.sync().is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.journal_directory_sync_failed"
        );
    }
}

fn merge_parents(parents: &mut Vec<DirectoryHandle>, incoming: Vec<DirectoryHandle>) {
    for parent in incoming {
        if parents
            .iter()
            .all(|existing| existing.identity() != parent.identity())
        {
            parents.push(parent);
        }
    }
}

fn sync_directories(parents: &[DirectoryHandle]) -> Result<(), WorkspaceError> {
    for parent in parents {
        parent.sync()?;
    }
    Ok(())
}

fn publish_bytes(
    parent: &DirectoryHandle,
    leaf: &str,
    bytes: &[u8],
    replace: bool,
) -> Result<(), WorkspaceError> {
    let temporary = format!(".openflow-{}.tmp", Uuid::new_v4());
    let mut file = parent.create_temp_file(&temporary, FILE_MODE)?;
    let identity = file
        .metadata()
        .map(|metadata| EntryIdentity::from_std_metadata(&metadata))
        .map_err(|error| WorkspaceError::io("read journal temporary metadata", None, error))?;
    let written = (|| {
        file.write_all(bytes)
            .map_err(|error| WorkspaceError::io("write journal temporary", None, error))?;
        file.sync_all()
            .map_err(|error| WorkspaceError::io("sync journal temporary", None, error))
    })();
    if let Err(error) = written {
        drop(file);
        cleanup_temporary(parent, &temporary, identity);
        return Err(error);
    }
    drop(file);
    if let Err(error) = parent.rename(&temporary, parent, leaf, replace) {
        cleanup_temporary(parent, &temporary, identity);
        return Err(error);
    }
    Ok(())
}

fn cleanup_temporary(parent: &DirectoryHandle, temporary: &str, identity: EntryIdentity) {
    let matches = matches!(
        parent.inspect(temporary),
        Ok(Some(info)) if info.identity == identity
    );
    if !matches {
        return;
    }
    if parent.remove_file(temporary).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.journal_temporary_cleanup_failed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::WorkspaceRoot;

    fn temporary_root() -> (tempfile::TempDir, WorkspaceRoot) {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        (directory, root)
    }

    #[tokio::test]
    async fn local_state_write_ignores_a_busy_sessions_directory() {
        let (directory, root) = temporary_root();
        std::fs::create_dir(directory.path().join(OPENFLOW_DIRECTORY)).expect(".openflow");
        std::fs::create_dir(directory.path().join(".openflow/sessions")).expect("sessions");
        let workspace = Workspace::new(root);
        let sessions = WorkspacePath::parse(".openflow/sessions").expect("sessions path");
        let in_flight = workspace
            .lock_structure(&[&sessions])
            .expect("sessions permit");
        workspace
            .write_local_state(
                "project-a",
                serde_json::json!({ "panel_width": 312 }),
                None,
                &CancellationToken::new(),
            )
            .await
            .expect("local state write");
        assert!(matches!(
            workspace
                .read_local_state("project-a", &CancellationToken::new())
                .await
                .expect("read local state"),
            LocalStateStatus::Current(_)
        ));
        drop(in_flight);
    }
}
