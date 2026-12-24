use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Mutex as StdMutex;
use std::sync::Weak;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Instant;

use types::CancellationToken;
use workspace::CheckpointRequest;
use workspace::CommitId;
use workspace::FileRevision;
use workspace::RepositoryAuthor;
use workspace::RepositoryHistoryRequest;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;

use crate::project_trash::remove_trash_entry_directory;
use crate::project_trash::stored_trash_entries;
use crate::project_trash::trash_file_path;
use crate::project_trash::verified_trash_revision;
use crate::*;

pub const IDLE_CHECKPOINT_DELAY: Duration = Duration::from_secs(5 * 60);

const IDLE_MONITOR_INTERVAL: Duration = Duration::from_secs(30);
const HISTORY_DEFAULT_LIMIT: usize = 50;
const HISTORY_MAXIMUM_LIMIT: usize = 200;
const MANUAL_TITLE_LIMIT: usize = 200;
const TEXT_READ_LIMIT: u64 = 2 * 1024 * 1024;
const MANAGED_DIRECTORIES: [&str; 6] = [
    "entities", "docs", "canvases", "scenes", ".agent", ".agents",
];
const MANAGED_ROOT_FILES: [&str; 2] = [".gitignore", "openflow.toml"];
const TEXT_EXTENSIONS: [&str; 13] = [
    "xml", "md", "json", "toml", "yaml", "yml", "txt", "sh", "py", "js", "ts", "css", "html",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RepositoryStatus {
    Clean,
    PendingChanges,
    Updating,
    Conflict,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckpointOrigin {
    Initialize,
    Automatic,
    Manual,
    Restore,
    External,
}

impl CheckpointOrigin {
    pub fn from_message(message: &str) -> Self {
        if message == "Initialize project" {
            Self::Initialize
        } else if message.starts_with("Auto: ") {
            Self::Automatic
        } else if message.starts_with("Checkpoint: ") {
            Self::Manual
        } else if message.starts_with("Restore: ") {
            Self::Restore
        } else {
            Self::External
        }
    }

    pub fn is_automatic(&self) -> bool {
        match self {
            Self::Automatic => true,
            Self::Initialize | Self::Manual | Self::Restore | Self::External => false,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct HistoryQuery {
    limit: usize,
    after: Option<CommitId>,
}

impl HistoryQuery {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, HISTORY_MAXIMUM_LIMIT),
            after: None,
        }
    }

    pub fn with_after(mut self, after: CommitId) -> Self {
        self.after = Some(after);
        self
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn after(&self) -> Option<&CommitId> {
        self.after.as_ref()
    }
}

impl Default for HistoryQuery {
    fn default() -> Self {
        Self::new(HISTORY_DEFAULT_LIMIT)
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct HistoryEntry {
    commit: RepositoryCommit,
    origin: CheckpointOrigin,
    head: bool,
}

impl HistoryEntry {
    pub fn commit(&self) -> &RepositoryCommit {
        &self.commit
    }

    pub fn origin(&self) -> CheckpointOrigin {
        self.origin
    }

    pub fn is_head(&self) -> bool {
        self.head
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct HistoryPage {
    head: Option<CommitId>,
    entries: Vec<HistoryEntry>,
    next: Option<CommitId>,
}

impl HistoryPage {
    pub fn head(&self) -> Option<&CommitId> {
        self.head.as_ref()
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn next(&self) -> Option<&CommitId> {
        self.next.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum RestoreScope {
    Project,
    Paths(Vec<WorkspacePath>),
}

impl RestoreScope {
    pub fn is_project(&self) -> bool {
        match self {
            Self::Project => true,
            Self::Paths(_) => false,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RestoreTarget {
    commit: CommitId,
    scope: RestoreScope,
}

impl RestoreTarget {
    pub fn project(commit: CommitId) -> Self {
        Self {
            commit,
            scope: RestoreScope::Project,
        }
    }

    pub fn paths(commit: CommitId, paths: Vec<WorkspacePath>) -> Self {
        Self {
            commit,
            scope: RestoreScope::Paths(paths),
        }
    }

    pub fn commit(&self) -> &CommitId {
        &self.commit
    }

    pub fn scope(&self) -> &RestoreScope {
        &self.scope
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RestoreAction {
    Write,
    Delete,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RestoreChange {
    path: WorkspacePath,
    action: RestoreAction,
    before: Option<FileRevision>,
    after_blob: Option<BlobId>,
    before_bytes: Option<Arc<[u8]>>,
    after_bytes: Option<Arc<[u8]>>,
}

impl RestoreChange {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn action(&self) -> RestoreAction {
        self.action
    }

    pub fn before(&self) -> Option<&FileRevision> {
        self.before.as_ref()
    }

    pub fn after_blob(&self) -> Option<&BlobId> {
        self.after_blob.as_ref()
    }

    pub fn before_bytes(&self) -> Option<&[u8]> {
        self.before_bytes.as_deref()
    }

    pub fn after_bytes(&self) -> Option<&[u8]> {
        self.after_bytes.as_deref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RestoreMediaStatus {
    Present,
    FromTrash,
    Missing,
    Conflicted,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RestoreMedia {
    path: WorkspacePath,
    entry: Option<TrashId>,
    status: RestoreMediaStatus,
}

impl RestoreMedia {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn entry(&self) -> Option<&TrashId> {
        self.entry.as_ref()
    }

    pub fn status(&self) -> RestoreMediaStatus {
        self.status
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RestorePlan {
    target: CommitId,
    head: Option<CommitId>,
    scope: RestoreScope,
    changes: Vec<RestoreChange>,
    media: Vec<RestoreMedia>,
}

impl RestorePlan {
    pub fn target(&self) -> &CommitId {
        &self.target
    }

    pub fn head(&self) -> Option<&CommitId> {
        self.head.as_ref()
    }

    pub fn scope(&self) -> &RestoreScope {
        &self.scope
    }

    pub fn changes(&self) -> &[RestoreChange] {
        &self.changes
    }

    pub fn media(&self) -> &[RestoreMedia] {
        &self.media
    }

    pub fn deletions(&self) -> impl Iterator<Item = &WorkspacePath> {
        self.changes
            .iter()
            .filter(|change| change.action == RestoreAction::Delete)
            .map(|change| &change.path)
    }
}

struct IdleState {
    last_activity: Instant,
    idle_checked: bool,
    cascade_checked: bool,
}

impl Default for IdleState {
    fn default() -> Self {
        Self {
            last_activity: Instant::now(),
            idle_checked: false,
            cascade_checked: false,
        }
    }
}

struct HeadReferences {
    head: CommitId,
    paths: Arc<BTreeSet<String>>,
}

#[derive(Default)]
pub(crate) struct ProjectHistory {
    idle: StdMutex<IdleState>,
    head_references: StdMutex<Option<HeadReferences>>,
    monitor: StdMutex<Option<tokio::task::AbortHandle>>,
    trash_version: AtomicU64,
}

impl ProjectHistory {
    pub(crate) fn note_activity(&self) {
        let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
        idle.last_activity = Instant::now();
        idle.idle_checked = false;
        idle.cascade_checked = false;
    }

    pub(crate) fn idle_due(&self, idle_for: Duration) -> bool {
        let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
        if idle.idle_checked || idle.last_activity.elapsed() < idle_for {
            return false;
        }
        idle.idle_checked = true;
        true
    }

    pub(crate) fn cascade_due(&self) -> bool {
        let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
        if idle.cascade_checked {
            return false;
        }
        idle.cascade_checked = true;
        true
    }

    pub(crate) fn reset_cascade(&self) {
        let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
        idle.cascade_checked = false;
    }

    pub(crate) fn reset_idle(&self) {
        let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
        idle.idle_checked = false;
    }

    pub(crate) fn invalidate_head(&self) {
        let mut references = self
            .head_references
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *references = None;
    }

    pub(crate) fn next_trash_version(&self) -> u64 {
        self.trash_version.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn stop_monitor(&self) {
        let mut monitor = self
            .monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(monitor) = monitor.take() {
            monitor.abort();
        }
    }

    pub(crate) fn start_monitor(&self, weak: Weak<Shared>, project: ProjectId) {
        let mut monitor = self
            .monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if monitor.is_some() {
            return;
        }
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(IDLE_MONITOR_INTERVAL).await;
                let Some(shared) = weak.upgrade() else {
                    break;
                };
                let handle = AppHandle(shared);
                let current = handle
                    .semantic_project()
                    .map(|semantic| semantic.epoch().project().clone());
                match current {
                    Ok(current) if current == project => {}
                    Ok(_) | Err(_) => break,
                }
                if let Err(error) = handle
                    .checkpoint_project_if_idle(IDLE_CHECKPOINT_DELAY)
                    .await
                {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.idle_checkpoint_failed"
                    );
                }
            }
        });
        *monitor = Some(task.abort_handle());
    }

    pub(crate) async fn head_paths(
        &self,
        workspace: &Workspace,
        head: Option<&CommitId>,
        cancel: &CancellationToken,
    ) -> Result<Arc<BTreeSet<String>>, AppError> {
        let Some(head) = head else {
            return Ok(Arc::new(BTreeSet::new()));
        };
        {
            let references = self
                .head_references
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(references) = references.as_ref()
                && &references.head == head
            {
                return Ok(Arc::clone(&references.paths));
            }
        }
        let paths = Arc::new(head_paths_uncached(workspace, head, cancel).await?);
        let mut references = self
            .head_references
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *references = Some(HeadReferences {
            head: head.clone(),
            paths: Arc::clone(&paths),
        });
        Ok(paths)
    }
}

pub(crate) async fn managed_files(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<Vec<WorkspacePath>, AppError> {
    let mut files = Vec::new();
    for name in MANAGED_ROOT_FILES {
        let path = WorkspacePath::parse(name)?;
        match workspace.stat(&path).await {
            Ok(Some(info)) if info.entry_type() == EntryType::File => files.push(path),
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
    }
    let mut directories = Vec::new();
    for name in MANAGED_DIRECTORIES {
        directories.push(WorkspacePath::parse(name)?);
    }
    while let Some(directory) = directories.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        match workspace.list(&directory).await {
            Ok(entries) => {
                for entry in entries {
                    match entry.entry_type() {
                        EntryType::File => {
                            if is_managed_text_path(entry.path()) {
                                files.push(entry.path().clone());
                            }
                        }
                        EntryType::Directory => directories.push(entry.path().clone()),
                        _ => {}
                    }
                }
            }
            Err(WorkspaceError::NotFound) => {}
            // `.agents` is often a symlink shared between coding agents; it must not block checkpoints.
            Err(WorkspaceError::Symlink) if directory.as_str() == ".agents" => {}
            Err(error) => return Err(error.into()),
        }
    }
    files.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    files.dedup_by(|left, right| left.as_str() == right.as_str());
    Ok(files)
}

pub(crate) async fn managed_texts(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<Vec<String>, AppError> {
    let mut texts = Vec::new();
    for path in managed_files(workspace, cancel).await? {
        match workspace.read_limited(&path, TEXT_READ_LIMIT, cancel).await {
            Ok(content) => {
                let (bytes, _) = content.into_parts();
                let text = String::from_utf8(bytes)
                    .map_err(|_| app_error("app.media_reference_pending"))?;
                texts.push(text);
            }
            Err(WorkspaceError::NotFound) => {}
            Err(WorkspaceError::FileTooLarge) => {
                return Err(app_error("app.media_reference_pending"));
            }
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(texts)
}

async fn head_paths_uncached(
    workspace: &Workspace,
    head: &CommitId,
    cancel: &CancellationToken,
) -> Result<BTreeSet<String>, AppError> {
    let entries = match workspace.repository_tree(head, cancel).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return Ok(BTreeSet::new()),
        Err(error) => return Err(repository_error(error)),
    };
    let mut paths = BTreeSet::new();
    for entry in entries {
        if !is_managed_text_path(entry.path()) {
            continue;
        }
        let Some(blob) = workspace
            .repository_blob(head, entry.path(), cancel)
            .await
            .map_err(repository_error)?
        else {
            continue;
        };
        let text = String::from_utf8(blob.into_bytes())
            .map_err(|_| app_error("app.media_reference_pending"))?;
        collect_media_paths(&text, &mut paths);
    }
    Ok(paths)
}

pub(crate) fn mentions_media_path(text: &str, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    if references_media_path(text, path) {
        return true;
    }
    mentions_literal_path(text, path)
}

fn references_media_path(text: &str, path: &str) -> bool {
    let range = 0..text.len();
    let ranges = std::slice::from_ref(&range);
    project_model::scan_references(text, ranges).any(|reference| {
        reference.is_valid()
            && reference
                .media()
                .is_some_and(|media| media.decoded_path() == path)
    })
}

fn mentions_literal_path(text: &str, path: &str) -> bool {
    let bytes = text.as_bytes();
    text.match_indices(path).any(|(index, _)| {
        let before = index.checked_sub(1).and_then(|index| bytes.get(index));
        let after = bytes.get(index + path.len());
        !before.is_some_and(|byte| is_path_byte(*byte))
            && !after.is_some_and(|byte| is_path_byte(*byte))
    })
}

fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/')
}

pub(crate) fn repository_error(error: WorkspaceError) -> AppError {
    match &error {
        WorkspaceError::Busy => {
            AppError::builder(ErrorCode::from_static("project_model.git_unavailable"))
                .retryable(true)
                .source(error)
                .build()
        }
        WorkspaceError::NotFound => {
            AppError::builder(ErrorCode::from_static("project_model.git_unavailable"))
                .source(error)
                .build()
        }
        WorkspaceError::Conflict => {
            AppError::builder(ErrorCode::from_static("project_model.git_conflict"))
                .source(error)
                .build()
        }
        WorkspaceError::InvalidPath
        | WorkspaceError::OutsideRoot
        | WorkspaceError::Symlink
        | WorkspaceError::UnsupportedFilesystem
        | WorkspaceError::UnsupportedEntry
        | WorkspaceError::AlreadyExists
        | WorkspaceError::ProjectInUse
        | WorkspaceError::CopyIncomplete { .. }
        | WorkspaceError::Protected
        | WorkspaceError::SettingsCorrupt
        | WorkspaceError::InvalidSettingsValue
        | WorkspaceError::ArchiveLimit
        | WorkspaceError::InvalidArchive
        | WorkspaceError::InvalidRange
        | WorkspaceError::FileTooLarge
        | WorkspaceError::PermissionDenied
        | WorkspaceError::Io { .. }
        | WorkspaceError::Cancelled
        | WorkspaceError::AmbiguousAlias
        | WorkspaceError::InvalidName
        | WorkspaceError::StaleCursor => error.into(),
        _ => error.into(),
    }
}

fn is_managed_text_path(path: &WorkspacePath) -> bool {
    let text = path.as_str();
    if MANAGED_ROOT_FILES.contains(&text) {
        return true;
    }
    if !MANAGED_DIRECTORIES
        .iter()
        .any(|directory| text.strip_prefix(directory).is_some_and(|rest| rest.starts_with('/')))
    {
        return false;
    }
    match text.rsplit_once('.') {
        Some((_, extension)) => TEXT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()),
        None => false,
    }
}

pub(crate) fn task_handle<T: Send + 'static>(
    future: impl Future<Output = Result<T, AppError>> + Send + 'static,
    cancel: Option<CancellationToken>,
) -> TaskHandle<T> {
    let cancel =
        cancel.map(|token| Arc::new(move || token.cancel()) as Arc<dyn Fn() + Send + Sync>);
    TaskHandle {
        id: TaskId::new(),
        cancel,
        result: Some(Box::pin(future)),
    }
}

impl AppHandle {
    pub(crate) fn runtime_task_handle<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T, AppError>> + Send + 'static,
        cancel: Option<CancellationToken>,
    ) -> TaskHandle<T> {
        let runtime = self.clone();
        task_handle(async move { runtime.on_runtime(future).await }, cancel)
    }
}

enum CheckpointTrigger {
    AgentEdit,
    Close,
    Idle,
    Cascade,
}

impl CheckpointTrigger {
    fn message(&self) -> &'static str {
        match self {
            Self::AgentEdit => "Auto: before assistant edit",
            Self::Close => "Auto: on close",
            Self::Idle => "Auto: on idle",
            Self::Cascade => "Auto: before cascade",
        }
    }
}

impl AppHandle {
    pub fn checkpoint_project(
        &self,
        title: String,
    ) -> Result<TaskHandle<Option<CommitSummary>>, AppError> {
        let title = title.trim().to_owned();
        if title.is_empty()
            || title.len() > MANUAL_TITLE_LIMIT
            || title.chars().any(char::is_control)
        {
            return Err(app_error("app.checkpoint_title_invalid"));
        }
        self.spawn_checkpoint(format!("Checkpoint: {title}"))
    }

    pub fn checkpoint_after_restore(
        &self,
        target: CommitId,
    ) -> Result<TaskHandle<Option<CommitSummary>>, AppError> {
        self.spawn_checkpoint(format!("Restore: {}", target.short()))
    }

    fn spawn_checkpoint(
        &self,
        message: String,
    ) -> Result<TaskHandle<Option<CommitSummary>>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let handle = self.clone();
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let future = async move {
            handle.settle_project_operations().await?;
            let _lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, None)?;
            handle
                .checkpoint_locked(
                    &workspace,
                    &semantic,
                    &message,
                    RepositoryAuthor::application(),
                    &task_cancel,
                )
                .await
        };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    pub async fn checkpoint_before_agent_edit(
        &self,
        epoch: ProjectEpoch,
        cancel: CancellationToken,
    ) -> Result<Option<CommitSummary>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .checkpoint_before_agent_edit_in_runtime(epoch, cancel)
                .await
        })
        .await
    }

    async fn checkpoint_before_agent_edit_in_runtime(
        &self,
        epoch: ProjectEpoch,
        cancel: CancellationToken,
    ) -> Result<Option<CommitSummary>, AppError> {
        self.checkpoint_automatic(CheckpointTrigger::AgentEdit, Some(&epoch), &cancel)
            .await
    }

    pub async fn checkpoint_before_cascade(
        &self,
        epoch: ProjectEpoch,
        cancel: CancellationToken,
    ) -> Result<Option<CommitSummary>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .checkpoint_before_cascade_in_runtime(epoch, cancel)
                .await
        })
        .await
    }

    async fn checkpoint_before_cascade_in_runtime(
        &self,
        epoch: ProjectEpoch,
        cancel: CancellationToken,
    ) -> Result<Option<CommitSummary>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        validate_checkpoint_epoch(&semantic, &epoch)?;
        if !semantic.history.cascade_due() {
            return Ok(None);
        }
        if let Err(error) = self.settle_project_operations().await {
            semantic.history.reset_cascade();
            return Err(error);
        }
        let _lane = semantic.lane.lock().await;
        if let Err(error) = self.validate_epoch(&semantic, Some(&epoch)) {
            semantic.history.reset_cascade();
            return Err(error);
        }
        if cancel.is_cancelled() {
            semantic.history.reset_cascade();
            return Err(app_error("app.cancelled"));
        }
        let result = self
            .checkpoint_locked(
                &workspace,
                &semantic,
                CheckpointTrigger::Cascade.message(),
                RepositoryAuthor::application(),
                &cancel,
            )
            .await;
        if result.is_err() {
            semantic.history.reset_cascade();
        }
        result
    }

    pub async fn checkpoint_project_if_idle(
        &self,
        idle_for: Duration,
    ) -> Result<Option<CommitSummary>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .checkpoint_project_if_idle_in_runtime(idle_for)
                .await
        })
        .await
    }

    async fn checkpoint_project_if_idle_in_runtime(
        &self,
        idle_for: Duration,
    ) -> Result<Option<CommitSummary>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        if !semantic.history.idle_due(idle_for) {
            return Ok(None);
        }
        if let Err(error) = self.settle_project_operations().await {
            semantic.history.reset_idle();
            return Err(error);
        }
        let cancel = CancellationToken::new();
        let _lane = semantic.lane.lock().await;
        if let Err(error) = self.validate_epoch(&semantic, None) {
            semantic.history.reset_idle();
            return Err(error);
        }
        let result = self
            .checkpoint_locked(
                &workspace,
                &semantic,
                CheckpointTrigger::Idle.message(),
                RepositoryAuthor::application(),
                &cancel,
            )
            .await;
        if result.is_err() {
            semantic.history.reset_idle();
        }
        result
    }

    async fn checkpoint_automatic(
        &self,
        trigger: CheckpointTrigger,
        epoch: Option<&ProjectEpoch>,
        cancel: &CancellationToken,
    ) -> Result<Option<CommitSummary>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        if let Some(epoch) = epoch {
            validate_checkpoint_epoch(&semantic, epoch)?;
        }
        self.settle_project_operations().await?;
        let _lane = semantic.lane.lock().await;
        self.validate_epoch_with(
            &semantic,
            epoch,
            matches!(trigger, CheckpointTrigger::Close),
        )?;
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        self.checkpoint_locked(
            &workspace,
            &semantic,
            trigger.message(),
            RepositoryAuthor::application(),
            cancel,
        )
        .await
    }

    async fn checkpoint_locked(
        &self,
        workspace: &Workspace,
        semantic: &Arc<crate::semantic::SemanticProject>,
        message: &str,
        author: RepositoryAuthor,
        cancel: &CancellationToken,
    ) -> Result<Option<CommitSummary>, AppError> {
        let result = self
            .checkpoint_repository(workspace, semantic, message, author, cancel)
            .await;
        match &result {
            Ok((_, head)) => {
                self.emit_repository_event(semantic, head.clone(), RepositoryStatus::Clean);
            }
            Err(error) => {
                let status = match error.code().as_str() {
                    "project_model.git_conflict" => RepositoryStatus::Conflict,
                    "project_model.git_unavailable" => RepositoryStatus::Updating,
                    _ => RepositoryStatus::Unavailable,
                };
                self.emit_repository_event(semantic, None, status);
            }
        }
        result.map(|(summary, _)| summary)
    }

    async fn checkpoint_repository(
        &self,
        workspace: &Workspace,
        semantic: &Arc<crate::semantic::SemanticProject>,
        message: &str,
        author: RepositoryAuthor,
        cancel: &CancellationToken,
    ) -> Result<(Option<CommitSummary>, Option<CommitId>), AppError> {
        let head = workspace
            .repository_head(cancel)
            .await
            .map_err(repository_error)?;
        let mut paths = managed_files(workspace, cancel).await?;
        if let Some(head) = head.as_ref() {
            match workspace.repository_tree(head, cancel).await {
                Ok(entries) => {
                    paths.extend(entries.into_iter().map(|entry| entry.path().clone()));
                }
                Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(repository_error(error)),
            }
        }
        paths.sort_by(|left, right| left.as_str().cmp(right.as_str()));
        paths.dedup_by(|left, right| left.as_str() == right.as_str());
        let request = CheckpointRequest::new(message)
            .with_entries(paths)
            .with_expected_head(head.clone())
            .with_author(author);
        let summary = workspace
            .checkpoint_tree(request, cancel)
            .await
            .map_err(repository_error)?;
        let head = match &summary {
            Some(summary) => Some(summary.commit().clone()),
            None => head,
        };
        if let Some(summary) = summary.as_ref() {
            semantic.history.invalidate_head();
            logging::info!(
                file_count = summary.file_count() as u64,
                "app.project_checkpoint_created"
            );
        }
        Ok((summary, head))
    }

    fn emit_repository_event(
        &self,
        semantic: &Arc<crate::semantic::SemanticProject>,
        head: Option<CommitId>,
        status: RepositoryStatus,
    ) {
        let mut state = self.state();
        state.emit(AppEvent::RepositoryChanged {
            project: semantic.epoch().project().clone(),
            head,
            status,
        });
    }

    pub fn project_history(
        &self,
        query: HistoryQuery,
    ) -> Result<TaskHandle<HistoryPage>, AppError> {
        let (workspace, _semantic) = self.semantic_workspace()?;
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let future = async move {
            let head = workspace
                .repository_head(&task_cancel)
                .await
                .map_err(repository_error)?;
            let Some(head) = head else {
                return Ok(HistoryPage {
                    head: None,
                    entries: Vec::new(),
                    next: None,
                });
            };
            let mut request = RepositoryHistoryRequest::new(query.limit()).with_head(head.clone());
            if let Some(after) = query.after() {
                request = request.with_after(after.clone());
            }
            let page = workspace
                .repository_history(request, &task_cancel)
                .await
                .map_err(repository_error)?;
            let entries = page
                .commits()
                .iter()
                .map(|commit| HistoryEntry {
                    commit: commit.clone(),
                    origin: CheckpointOrigin::from_message(commit.message()),
                    head: commit.id() == &head,
                })
                .collect();
            Ok(HistoryPage {
                head: Some(head),
                entries,
                next: page.next().cloned(),
            })
        };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    pub fn preview_project_restore(
        &self,
        target: RestoreTarget,
    ) -> Result<TaskHandle<RestorePlan>, AppError> {
        let (workspace, _semantic) = self.semantic_workspace()?;
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let handle = self.clone();
        let future = async move {
            handle
                .preview_restore_inner(&workspace, target, &task_cancel)
                .await
        };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    pub async fn restore_project(
        &self,
        plan: RestorePlan,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.restore_inner(plan, cancel).await })
            .await
    }

    pub async fn flush_project_edits(&self) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (_, semantic) = handle.semantic_workspace()?;
            handle.settle_project_operations().await?;
            let _lane = semantic.lane.lock().await;
            Ok(())
        })
        .await
    }

    pub(crate) async fn close_history_hooks(&self) {
        let Ok((workspace, semantic)) = self.semantic_workspace() else {
            return;
        };
        let cancel = CancellationToken::new();
        if let Err(error) = self
            .checkpoint_automatic(CheckpointTrigger::Close, None, &cancel)
            .await
        {
            logging::warn!(
                error.code = %error.code(),
                "app.close_checkpoint_failed"
            );
        }
        if let Err(error) = self.purge_expired_trash(&workspace, &semantic).await {
            logging::warn!(
                error.code = %error.code(),
                "app.trash_expiry_failed_on_close"
            );
        }
        crate::scratch::clear_all_scratch_sessions(&workspace).await;
    }

    async fn preview_restore_inner(
        &self,
        workspace: &Workspace,
        target: RestoreTarget,
        cancel: &CancellationToken,
    ) -> Result<RestorePlan, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let head = workspace
            .repository_head(cancel)
            .await
            .map_err(repository_error)?;
        let tree = workspace
            .repository_tree(&target.commit, cancel)
            .await
            .map_err(repository_error)?;
        let selected = match &target.scope {
            RestoreScope::Project => None,
            RestoreScope::Paths(paths) => {
                for path in paths {
                    if !is_managed_text_path(path) {
                        return Err(app_error("app.invalid_restore_path"));
                    }
                }
                Some(
                    paths
                        .iter()
                        .map(|path| path.as_str().to_owned())
                        .collect::<BTreeSet<_>>(),
                )
            }
        };
        let target_paths = tree
            .iter()
            .map(|entry| entry.path().as_str().to_owned())
            .collect::<BTreeSet<_>>();
        let mut changes = Vec::new();
        let mut target_texts = Vec::new();
        for entry in &tree {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            if let Some(selected) = &selected
                && !selected.contains(entry.path().as_str())
            {
                continue;
            }
            let Some(blob) = workspace
                .repository_blob(&target.commit, entry.path(), cancel)
                .await
                .map_err(repository_error)?
            else {
                continue;
            };
            let bytes = blob.into_bytes();
            let path = entry.path().clone();
            match workspace.read(&path, cancel).await {
                Ok(content) => {
                    let (current, revision) = content.into_parts();
                    if current != bytes {
                        changes.push(RestoreChange {
                            path,
                            action: RestoreAction::Write,
                            before: Some(revision),
                            after_blob: Some(entry.blob().clone()),
                            before_bytes: Some(Arc::from(current)),
                            after_bytes: Some(Arc::from(bytes.clone())),
                        });
                    }
                }
                Err(WorkspaceError::NotFound) => changes.push(RestoreChange {
                    path,
                    action: RestoreAction::Write,
                    before: None,
                    after_blob: Some(entry.blob().clone()),
                    before_bytes: None,
                    after_bytes: Some(Arc::from(bytes.clone())),
                }),
                Err(error) => return Err(error.into()),
            }
            if let Ok(text) = String::from_utf8(bytes) {
                target_texts.push(text);
            }
        }
        match &target.scope {
            RestoreScope::Project => {
                for path in managed_files(workspace, cancel).await? {
                    if target_paths.contains(path.as_str()) {
                        continue;
                    }
                    match workspace.read(&path, cancel).await {
                        Ok(content) => {
                            let (current, revision) = content.into_parts();
                            changes.push(RestoreChange {
                                path,
                                action: RestoreAction::Delete,
                                before: Some(revision),
                                after_blob: None,
                                before_bytes: Some(Arc::from(current)),
                                after_bytes: None,
                            });
                        }
                        Err(WorkspaceError::NotFound) => {}
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            RestoreScope::Paths(paths) => {
                let mut seen = BTreeSet::new();
                for path in paths {
                    if !seen.insert(path.as_str()) || target_paths.contains(path.as_str()) {
                        continue;
                    }
                    match workspace.read(path, cancel).await {
                        Ok(content) => {
                            let (current, revision) = content.into_parts();
                            changes.push(RestoreChange {
                                path: path.clone(),
                                action: RestoreAction::Delete,
                                before: Some(revision),
                                after_blob: None,
                                before_bytes: Some(Arc::from(current)),
                                after_bytes: None,
                            });
                        }
                        Err(WorkspaceError::NotFound) => {}
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        let media = self
            .plan_restore_media(workspace, &target_texts, cancel)
            .await?;
        Ok(RestorePlan {
            target: target.commit,
            head,
            scope: target.scope,
            changes,
            media,
        })
    }

    async fn plan_restore_media(
        &self,
        workspace: &Workspace,
        target_texts: &[String],
        cancel: &CancellationToken,
    ) -> Result<Vec<RestoreMedia>, AppError> {
        let mut paths = BTreeSet::new();
        for text in target_texts {
            collect_media_paths(text, &mut paths);
        }
        let stored = stored_trash_entries(workspace, cancel).await?;
        let mut media = Vec::new();
        for text in paths {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let Ok(path) = WorkspacePath::parse(&text) else {
                continue;
            };
            let matching = stored
                .iter()
                .filter(|stored| stored.entry.original_path() == &path)
                .collect::<Vec<_>>();
            let stored_entry = matching.first().copied();
            let entry = stored_entry.map(|stored| stored.entry.id().clone());
            match workspace.stat(&path).await? {
                Some(info) if info.entry_type() == EntryType::File => {
                    let status = match stored_entry {
                        Some(stored) => {
                            match workspace.digest_file_checked(&path, None, cancel).await {
                                Ok(digest)
                                    if digest.blake3() == stored.entry.blake3()
                                        && digest.size() == stored.entry.size() =>
                                {
                                    RestoreMediaStatus::Present
                                }
                                Ok(_) => RestoreMediaStatus::Conflicted,
                                Err(WorkspaceError::NotFound) => RestoreMediaStatus::Missing,
                                Err(WorkspaceError::Cancelled) => {
                                    return Err(app_error("app.cancelled"));
                                }
                                Err(error) => return Err(error.into()),
                            }
                        }
                        None => RestoreMediaStatus::Present,
                    };
                    media.push(RestoreMedia {
                        path,
                        entry,
                        status,
                    });
                }
                Some(_) => media.push(RestoreMedia {
                    path,
                    entry,
                    status: RestoreMediaStatus::Conflicted,
                }),
                None => {
                    let status = if matching.len() > 1 {
                        RestoreMediaStatus::Conflicted
                    } else {
                        match stored_entry {
                            Some(stored) => match trash_file_path(&stored.entry) {
                                Ok(file) => match workspace.stat(&file).await? {
                                    Some(info) if info.entry_type() == EntryType::File => {
                                        RestoreMediaStatus::FromTrash
                                    }
                                    Some(_) | None => RestoreMediaStatus::Missing,
                                },
                                Err(_) => RestoreMediaStatus::Missing,
                            },
                            None => RestoreMediaStatus::Missing,
                        }
                    };
                    media.push(RestoreMedia {
                        path,
                        entry,
                        status,
                    });
                }
            }
        }
        Ok(media)
    }

    async fn restore_inner(
        &self,
        plan: RestorePlan,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let (workspace, semantic) = self.semantic_workspace()?;
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, None)?;
        if semantic.identity_changed() {
            return Err(app_error("project_model.manifest.identity_changed"));
        }
        let head = workspace
            .repository_head(&cancel)
            .await
            .map_err(repository_error)?;
        if head != plan.head {
            return Err(app_error("project_model.stale_plan"));
        }
        let mut transaction = ProjectTransaction::new(semantic.epoch().clone());
        for change in &plan.changes {
            match change.action {
                RestoreAction::Write => {
                    let bytes = change
                        .after_bytes
                        .as_ref()
                        .ok_or_else(|| app_error("app.invalid_restore_path"))?;
                    transaction = transaction.with_patch(ProjectPatch::write(
                        change.path.clone(),
                        Arc::clone(bytes),
                        change.before.clone(),
                    ));
                }
                RestoreAction::Delete => {
                    let expected = change
                        .before
                        .clone()
                        .ok_or_else(|| app_error("app.invalid_restore_path"))?;
                    transaction =
                        transaction.with_patch(ProjectPatch::delete(change.path.clone(), expected));
                }
            }
        }
        let has_trash_media = plan
            .media
            .iter()
            .any(|media| matches!(media.status, RestoreMediaStatus::FromTrash));
        let stored_entries = if has_trash_media {
            stored_trash_entries(&workspace, &cancel).await?
        } else {
            Vec::new()
        };
        let mut restored_trash_ids = Vec::new();
        for media in &plan.media {
            let RestoreMediaStatus::FromTrash = media.status else {
                continue;
            };
            let entry_id = media
                .entry
                .clone()
                .ok_or_else(|| app_error("project_model.media_purged"))?;
            let stored = stored_entries
                .iter()
                .find(|stored| stored.entry.id() == &entry_id)
                .ok_or_else(|| app_error("project_model.media_purged"))?;
            let revision = verified_trash_revision(&workspace, stored, &cancel).await?;
            let file = trash_file_path(&stored.entry)?;
            transaction = transaction
                .with_patch(ProjectPatch::move_file(file, media.path.clone(), revision))
                .with_patch(ProjectPatch::delete(
                    stored.entry_path.clone(),
                    stored.entry_revision.clone(),
                ));
            restored_trash_ids.push(entry_id);
        }
        let receipt = self.commit_locked(transaction, cancel).await?;
        if !restored_trash_ids.is_empty() {
            for id in &restored_trash_ids {
                remove_trash_entry_directory(&workspace, id).await;
            }
            self.emit_trash_changed(&semantic);
        }
        Ok(receipt)
    }

    pub(crate) fn emit_trash_changed(&self, semantic: &Arc<crate::semantic::SemanticProject>) {
        let version = semantic.history.next_trash_version();
        let mut state = self.state();
        state.emit(AppEvent::ProjectTrashChanged {
            project: semantic.epoch().project().clone(),
            version,
        });
    }
}

fn validate_checkpoint_epoch(
    semantic: &Arc<crate::semantic::SemanticProject>,
    epoch: &ProjectEpoch,
) -> Result<(), AppError> {
    if epoch.project() != semantic.epoch().project()
        || epoch.session() != semantic.epoch().session()
    {
        return Err(app_error("project_model.stale_plan"));
    }
    Ok(())
}

pub(crate) fn collect_media_paths(text: &str, destination: &mut BTreeSet<String>) {
    let range = 0..text.len();
    let ranges = std::slice::from_ref(&range);
    for reference in project_model::scan_references(text, ranges) {
        if !reference.is_valid() {
            continue;
        }
        if let Some(media) = reference.media() {
            destination.insert(media.decoded_path().to_owned());
        }
    }
    collect_literal_media_paths(text, destination);
}

fn collect_literal_media_paths(text: &str, destination: &mut BTreeSet<String>) {
    let mut offset = 0;
    while offset < text.len() {
        let Some(relative) = text[offset..].find("media/") else {
            break;
        };
        let start = offset + relative;
        let tail = &text[start..];
        let end = tail
            .find(|character: char| {
                character.is_whitespace()
                    || matches!(
                        character,
                        '"' | '\''
                            | '`'
                            | '<'
                            | '>'
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | '{'
                            | '}'
                            | '|'
                            | '*'
                            | '?'
                            | '#'
                            | ','
                            | ';'
                            | ':'
                    )
            })
            .unwrap_or(tail.len());
        if end > "media/".len() {
            let mut path = &tail[..end];
            while let Some(last) = path.chars().last() {
                if last.is_alphanumeric() || matches!(last, '_' | '-' | '.' | '/') {
                    break;
                }
                path = &path[..path.len() - last.len_utf8()];
            }
            if (path.starts_with("media/imports/") || path.starts_with("media/outputs/"))
                && WorkspacePath::parse(path).is_ok()
            {
                destination.insert(path.to_owned());
            }
            offset = start + end;
        } else {
            offset = start + 1;
        }
    }
}
