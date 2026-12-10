use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use providers::{
    CheckpointAsset, CheckpointFile, GeneratedMedia, MediaCheckpoint, MediaClient,
    MediaProviderPlugin, MediaSource, MediaType, ProviderError, ProviderTaskData, SubmissionStage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::{Mutex as AsyncMutex, Notify, oneshot};
use types::{AppError, CancellationToken, ErrorCode, TaskEvent, TaskId};
use uuid::Uuid;
use workspace::{
    EntryType, FileRevision, Workspace, WorkspaceEntryKey, WorkspaceError, WorkspacePath,
    WorkspaceRoot, WriteMode, WriteOptions,
};

use crate::adapters::attachment_store::sha256_hex;
use crate::adapters::media_checkpoint::restore_legacy_blob;
use crate::adapters::media_provider_plugin::{
    assemble_media_registry, load_or_create_connection_key,
};
use crate::adapters::task_checkpoint_sink::MediaTaskCheckpointSink;
use crate::tasks::{TaskDescriptor, TaskRetryInput};
use crate::{
    AppHandle, AssetType, CanvasId, GenerationOutput, GenerationRequest, NodeId, TaskHandle,
    TaskResult, TaskResultMedia, TaskSource, TaskState, TaskType, app_error,
};

const MEDIA_TASKS_V2_DIR: &str = "mediaTasks/v2";
const GENERATED_ASSETS_DIR: &str = "assets/generated";
const MEDIA_RECORD_VERSION: u32 = 2;
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PersistedMediaState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Interrupted,
    ResultUnknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CanvasAttachmentIntent {
    pub(crate) canvas_path: String,
    pub(crate) node_id: String,
    pub(crate) original_reference: String,
    pub(crate) target_reference: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PublishedMediaArtifact {
    pub(crate) index: usize,
    pub(crate) relative_path: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
    pub(crate) mime_type: String,
    pub(crate) media_type: MediaType,
}

fn generation_task_descriptor(
    handle: &AppHandle,
    request: &GenerationRequest,
    project_id: u64,
    project_name: &str,
) -> TaskDescriptor {
    let media_type = request.request().media_type();
    let task_type = generation_task_type(media_type);
    let mut source = TaskSource::project(project_id, project_name);
    if let Some((canvas, node)) = request.target() {
        source = source.with_node(*canvas, node.clone());
        if let Ok(slot) = handle.canvas_slot(canvas)
            && let Some(label) = slot
                .shared_view()
                .document()
                .node(node)
                .and_then(|node| node.label())
        {
            source = source.with_node_label(label.to_owned());
        }
    }
    TaskDescriptor::new(task_type)
        .named(request.request().prompt().to_owned())
        .with_source(source)
        .with_retry(TaskRetryInput::Generation(Arc::new(request.clone())))
}

fn generation_task_type(media_type: MediaType) -> TaskType {
    match media_type {
        MediaType::Image => TaskType::ImageGeneration,
        MediaType::Video => TaskType::VideoGeneration,
        MediaType::Audio => TaskType::AudioGeneration,
        _ => TaskType::Other,
    }
}

fn asset_type_for_media_type(media_type: MediaType) -> AssetType {
    match media_type {
        MediaType::Image => AssetType::Image,
        MediaType::Video => AssetType::Video,
        MediaType::Audio => AssetType::Audio,
        _ => AssetType::Other,
    }
}

fn media_result(artifacts: &[PublishedMediaArtifact]) -> Option<TaskResult> {
    let media = artifacts
        .iter()
        .filter_map(|artifact| {
            WorkspacePath::parse(&artifact.relative_path)
                .ok()
                .map(|path| {
                    TaskResultMedia::project_file(
                        path,
                        asset_type_for_media_type(artifact.media_type),
                    )
                })
        })
        .collect::<Vec<_>>();
    (!media.is_empty()).then(|| TaskResult::media(media))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MediaTaskRecordV2 {
    pub(crate) version: u32,
    pub(crate) task_id: String,
    pub(crate) project_directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) attachment_intent: Option<CanvasAttachmentIntent>,
    pub(crate) provider_id: String,
    pub(crate) model_id: String,
    pub(crate) media_type: MediaType,
    pub(crate) connection_revision: String,
    pub(crate) state: PersistedMediaState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) terminal_at_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) error_code: Option<String>,
    pub(crate) created_at_us: i64,
    pub(crate) updated_at_us: i64,
    pub(crate) checkpoint: MediaCheckpoint,
    #[serde(default)]
    pub(crate) artifacts: Vec<PublishedMediaArtifact>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyMediaRecordV1 {
    version: u32,
    task_id: String,
    cwd: String,
    #[serde(default)]
    media_type: Option<MediaType>,
    #[serde(default)]
    request: Option<Value>,
    #[serde(default)]
    node_id: Option<String>,
    #[serde(default)]
    canvas_path: Option<String>,
    state: String,
    #[serde(default)]
    created_at: Option<f64>,
    #[serde(default)]
    updated_at: Option<f64>,
    checkpoint: LegacyCheckpointV1,
    #[serde(default)]
    blobs: Vec<LegacyBlobV1>,
    #[serde(default)]
    result: Option<LegacyResultV1>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyCheckpointV1 {
    #[serde(default)]
    provider_data: Option<Map<String, Value>>,
    #[serde(default)]
    assets: Vec<LegacyAssetV1>,
    #[serde(default)]
    asset_count: Option<usize>,
    #[serde(default)]
    files: Vec<LegacyFileV1>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyAssetV1 {
    media_type: MediaType,
    url: String,
    #[serde(default)]
    mime_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyFileV1 {
    index: usize,
    path: String,
    mime_type: String,
    media_type: MediaType,
    hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBlobV1 {
    path: Vec<LegacyBlobSegment>,
    hash: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LegacyBlobSegment {
    Key(String),
    Index(usize),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyResultV1 {
    code: i64,
    #[serde(default)]
    data: Option<Vec<LegacyResultMediaV1>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyResultMediaV1 {
    path: String,
    mime_type: String,
    media_type: MediaType,
}

struct ActiveTaskEntry {
    cancel: CancellationToken,
}

enum InFlightResume {
    Reserving {
        project_id: u64,
        waiters: Vec<oneshot::Sender<Result<GenerationOutput, AppError>>>,
        cancel_requested: bool,
    },
    Active {
        project_id: u64,
        execution_id: u64,
        cancel: CancellationToken,
        waiters: Vec<oneshot::Sender<Result<GenerationOutput, AppError>>>,
    },
}

impl InFlightResume {
    fn project_id(&self) -> u64 {
        match self {
            Self::Reserving { project_id, .. } | Self::Active { project_id, .. } => *project_id,
        }
    }

    fn waiters_mut(&mut self) -> &mut Vec<oneshot::Sender<Result<GenerationOutput, AppError>>> {
        match self {
            Self::Reserving { waiters, .. } | Self::Active { waiters, .. } => waiters,
        }
    }

    fn into_cancel_and_waiters(
        self,
    ) -> (
        Option<CancellationToken>,
        Vec<oneshot::Sender<Result<GenerationOutput, AppError>>>,
    ) {
        match self {
            Self::Reserving { waiters, .. } => (None, waiters),
            Self::Active {
                cancel, waiters, ..
            } => (Some(cancel), waiters),
        }
    }
}

enum ResumeReservation {
    Reserved,
    Attached(oneshot::Receiver<Result<GenerationOutput, AppError>>),
    Rejected(AppError),
}

#[derive(Default)]
struct CoordinatorState {
    shutting_down: bool,
    shutdown_complete: bool,
    closing_projects: HashSet<u64>,
    closed_projects: HashSet<u64>,
    active_tasks: HashMap<u64, HashMap<u64, ActiveTaskEntry>>,
    in_flight_resumes: HashMap<TaskId, InFlightResume>,
    in_flight_writes: HashMap<u64, usize>,
    observed_checkpoints: HashMap<TaskId, MediaCheckpoint>,
    plugins: Vec<Arc<dyn MediaProviderPlugin>>,
}

impl CoordinatorState {
    fn is_accepting(&self, project_id: u64) -> bool {
        !self.shutting_down
            && !self.closing_projects.contains(&project_id)
            && !self.closed_projects.contains(&project_id)
    }

    fn allows_writes(&self, project_id: u64) -> bool {
        !self.shutdown_complete && !self.closed_projects.contains(&project_id)
    }
}

pub(crate) struct MediaCoordinator {
    state: StdMutex<CoordinatorState>,
    write_lock: AsyncMutex<()>,
    writes_notify: Arc<Notify>,
    tasks_notify: Arc<Notify>,
}

impl Default for MediaCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

struct WriteGuard {
    coordinator: Arc<MediaCoordinator>,
    project_id: u64,
    released: AtomicBool,
}

impl Drop for WriteGuard {
    fn drop(&mut self) {
        if !self.released.swap(true, Ordering::SeqCst) {
            self.coordinator.finish_write(self.project_id);
        }
    }
}

struct ActiveTaskGuard {
    coordinator: Arc<MediaCoordinator>,
    project_id: u64,
    execution_id: u64,
}

impl Drop for ActiveTaskGuard {
    fn drop(&mut self) {
        self.coordinator
            .unregister_active_task(self.project_id, self.execution_id);
    }
}

enum LoadedMediaRecord {
    Native {
        record: MediaTaskRecordV2,
        revision: FileRevision,
        entry_key: WorkspaceEntryKey,
    },
    Legacy {
        record: MediaTaskRecordV2,
    },
}

struct VerifiedArtifacts {
    indices: BTreeSet<usize>,
    media: Vec<GeneratedMedia>,
    artifacts: Vec<PublishedMediaArtifact>,
}

struct MediaStreamContext {
    data_workspace: Workspace,
    project_workspace: Workspace,
    project_id: u64,
    task_id: TaskId,
    execution_id: u64,
    cancel: CancellationToken,
    existing_media: Vec<GeneratedMedia>,
    existing_artifacts: Vec<PublishedMediaArtifact>,
}

impl MediaCoordinator {
    pub(crate) fn new() -> Self {
        Self {
            state: StdMutex::new(CoordinatorState::default()),
            write_lock: AsyncMutex::new(()),
            writes_notify: Arc::new(Notify::new()),
            tasks_notify: Arc::new(Notify::new()),
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, CoordinatorState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn is_accepting(&self, project_id: u64) -> bool {
        self.lock_state().is_accepting(project_id)
    }

    pub(crate) fn plugins_snapshot(&self) -> Vec<Arc<dyn MediaProviderPlugin>> {
        self.lock_state().plugins.clone()
    }
    #[cfg(feature = "test-support")]
    pub(crate) fn install_plugin(&self, plugin: Arc<dyn MediaProviderPlugin>) {
        self.lock_state().plugins.push(plugin);
    }

    fn try_register_active_task(
        self: &Arc<Self>,
        project_id: u64,
        execution_id: u64,
        cancel: CancellationToken,
    ) -> Option<ActiveTaskGuard> {
        let mut state = self.lock_state();
        if !state.is_accepting(project_id) {
            return None;
        }
        state
            .active_tasks
            .entry(project_id)
            .or_default()
            .insert(execution_id, ActiveTaskEntry { cancel });
        Some(ActiveTaskGuard {
            coordinator: Arc::clone(self),
            project_id,
            execution_id,
        })
    }

    fn unregister_active_task(&self, project_id: u64, execution_id: u64) {
        let mut state = self.lock_state();
        if let Some(tasks) = state.active_tasks.get_mut(&project_id) {
            tasks.remove(&execution_id);
            if tasks.is_empty() {
                state.active_tasks.remove(&project_id);
            }
        }
        drop(state);
        self.tasks_notify.notify_waiters();
    }

    fn begin_write(self: &Arc<Self>, project_id: u64) -> Result<WriteGuard, ProviderError> {
        let mut state = self.lock_state();
        if !state.allows_writes(project_id) {
            return Err(ProviderError::Cancelled);
        }
        *state.in_flight_writes.entry(project_id).or_insert(0) += 1;
        Ok(WriteGuard {
            coordinator: Arc::clone(self),
            project_id,
            released: AtomicBool::new(false),
        })
    }

    fn finish_write(&self, project_id: u64) {
        let mut state = self.lock_state();
        if let Some(count) = state.in_flight_writes.get_mut(&project_id) {
            if *count <= 1 {
                state.in_flight_writes.remove(&project_id);
            } else {
                *count -= 1;
            }
        }
        drop(state);
        self.writes_notify.notify_waiters();
    }

    fn remember_checkpoint(&self, task_id: &TaskId, checkpoint: &MediaCheckpoint) {
        let mut state = self.lock_state();
        let merged = merge_checkpoint(state.observed_checkpoints.get(task_id), checkpoint);
        state.observed_checkpoints.insert(task_id.clone(), merged);
    }

    fn observed_checkpoint(&self, task_id: &TaskId) -> Option<MediaCheckpoint> {
        self.lock_state().observed_checkpoints.get(task_id).cloned()
    }

    fn observed_remote_id(&self, task_id: &TaskId) -> Option<String> {
        self.observed_checkpoint(task_id)
            .and_then(|checkpoint| checkpoint.provider_data.and_then(|data| data.remote_id))
    }

    fn forget_checkpoint(&self, task_id: &TaskId) {
        self.lock_state().observed_checkpoints.remove(task_id);
    }

    fn finish_in_flight_resume(
        &self,
        task_id: &TaskId,
        execution_id: u64,
        outcome: Result<GenerationOutput, AppError>,
    ) {
        let waiters = {
            let mut state = self.lock_state();
            let matches_execution = match state.in_flight_resumes.get(task_id) {
                Some(InFlightResume::Active {
                    execution_id: active_id,
                    ..
                }) => *active_id == execution_id,
                Some(InFlightResume::Reserving { .. }) | None => false,
            };
            if matches_execution {
                state
                    .in_flight_resumes
                    .remove(task_id)
                    .map(|entry| entry.into_cancel_and_waiters().1)
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        };
        for waiter in waiters {
            drop(waiter.send(outcome.clone()));
        }
    }

    pub(crate) async fn persist_checkpoint(
        self: &Arc<Self>,
        data_workspace: &Workspace,
        project_id: u64,
        task_id: &TaskId,
        checkpoint: &MediaCheckpoint,
    ) -> Result<(), ProviderError> {
        self.remember_checkpoint(task_id, checkpoint);
        let _write_guard = self.begin_write(project_id)?;
        let _lock = self.write_lock.lock().await;
        let path = media_task_v2_path(task_id).map_err(|_| checkpoint_write_failed())?;
        let existing = match data_workspace.read(&path, &CancellationToken::new()).await {
            Ok(content) => Some(content),
            Err(WorkspaceError::NotFound) => None,
            Err(error) => {
                logging::warn!(
                    task_id = %task_id,
                    error.code = %error.code(),
                    "media task record read failed during checkpoint save"
                );
                return Err(checkpoint_write_failed());
            }
        };
        let Some(content) = existing else {
            return Err(checkpoint_write_failed());
        };
        let entry_key = content.entry_key().clone();
        let (bytes, revision) = content.into_parts();
        let mut record: MediaTaskRecordV2 =
            serde_json::from_slice(&bytes).map_err(|_| checkpoint_write_failed())?;
        let merged = merge_checkpoint(Some(&record.checkpoint), checkpoint);
        self.remember_checkpoint(task_id, &merged);
        record.checkpoint = merged;
        record.updated_at_us = now_microseconds();
        let encoded = serde_json::to_vec(&record).map_err(|_| checkpoint_write_failed())?;
        match data_workspace
            .write_with_options(
                &path,
                &encoded,
                WriteMode::Overwrite {
                    expected: Some(revision),
                },
                WriteOptions::default()
                    .owner_only()
                    .with_expected_entry(entry_key),
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => {
                logging::warn!(
                    task_id = %task_id,
                    error.code = %error.code(),
                    "media checkpoint write failed"
                );
                Err(checkpoint_write_failed())
            }
        }
    }

    async fn update_v2_record(
        self: &Arc<Self>,
        data_workspace: &Workspace,
        project_id: u64,
        task_id: &TaskId,
        mutate: impl FnOnce(&mut MediaTaskRecordV2),
    ) -> Result<(), AppError> {
        let _write_guard = self.begin_write(project_id).map_err(AppError::from)?;
        let _lock = self.write_lock.lock().await;
        let path = media_task_v2_path(task_id)?;
        let content = data_workspace
            .read(&path, &CancellationToken::new())
            .await?;
        let entry_key = content.entry_key().clone();
        let (bytes, revision) = content.into_parts();
        let mut record: MediaTaskRecordV2 =
            serde_json::from_slice(&bytes).map_err(|_| app_error("app.worker_failed"))?;
        if let Some(observed) = self.observed_checkpoint(task_id) {
            record.checkpoint = merge_checkpoint(Some(&record.checkpoint), &observed);
        }
        mutate(&mut record);
        let is_terminal = is_terminal_persisted_state(record.state);
        record.updated_at_us = now_microseconds();
        let encoded = serde_json::to_vec(&record).map_err(|_| app_error("app.worker_failed"))?;
        data_workspace
            .write_with_options(
                &path,
                &encoded,
                WriteMode::Overwrite {
                    expected: Some(revision),
                },
                WriteOptions::default()
                    .owner_only()
                    .with_expected_entry(entry_key),
            )
            .await?;
        if is_terminal {
            self.forget_checkpoint(task_id);
        }
        Ok(())
    }

    async fn write_or_create_v2_record(
        self: &Arc<Self>,
        data_workspace: &Workspace,
        project_id: u64,
        record: &MediaTaskRecordV2,
        existing: Option<(FileRevision, WorkspaceEntryKey)>,
    ) -> Result<(), AppError> {
        let _write_guard = self.begin_write(project_id).map_err(AppError::from)?;
        let _lock = self.write_lock.lock().await;
        let directory =
            WorkspacePath::parse(MEDIA_TASKS_V2_DIR).map_err(|_| app_error("app.worker_failed"))?;
        data_workspace.create_directory(&directory).await?;
        let task_id = TaskId::parse(&record.task_id).map_err(|_| app_error("app.worker_failed"))?;
        let path = media_task_v2_path(&task_id)?;
        let encoded = serde_json::to_vec(record).map_err(|_| app_error("app.worker_failed"))?;
        let (mode, options) = match existing {
            Some((revision, entry_key)) => (
                WriteMode::Overwrite {
                    expected: Some(revision),
                },
                WriteOptions::default()
                    .owner_only()
                    .with_expected_entry(entry_key),
            ),
            None => (WriteMode::CreateNew, WriteOptions::default().owner_only()),
        };
        data_workspace
            .write_with_options(&path, &encoded, mode, options)
            .await?;
        if is_terminal_persisted_state(record.state) {
            self.forget_checkpoint(&task_id);
        }
        Ok(())
    }

    pub(crate) async fn on_project_closed(&self, project_id: u64) {
        let (cancels, resume_waiters) = {
            let mut state = self.lock_state();
            state.closing_projects.insert(project_id);
            let mut cancels: Vec<CancellationToken> = state
                .active_tasks
                .get(&project_id)
                .map(|entries| entries.values().map(|entry| entry.cancel.clone()).collect())
                .unwrap_or_default();
            let matching_resumes: Vec<TaskId> = state
                .in_flight_resumes
                .iter()
                .filter(|(_, entry)| entry.project_id() == project_id)
                .map(|(task_id, _)| task_id.clone())
                .collect();
            let mut waiters = Vec::new();
            for task_id in matching_resumes {
                if let Some(entry) = state.in_flight_resumes.remove(&task_id) {
                    let (cancel, entry_waiters) = entry.into_cancel_and_waiters();
                    if let Some(cancel) = cancel {
                        cancels.push(cancel);
                    }
                    waiters.extend(entry_waiters);
                }
            }
            (cancels, waiters)
        };
        for cancel in cancels {
            cancel.cancel();
        }
        for waiter in resume_waiters {
            drop(waiter.send(Err(app_error("app.cancelled"))));
        }
        self.wait_for_project_drain(project_id).await;
        let mut state = self.lock_state();
        state.closing_projects.remove(&project_id);
        state.closed_projects.insert(project_id);
    }

    pub(crate) async fn on_shutdown(&self) {
        let (cancels, resume_waiters) = {
            let mut state = self.lock_state();
            state.shutting_down = true;
            let mut cancels: Vec<CancellationToken> = state
                .active_tasks
                .values()
                .flat_map(|entries| entries.values().map(|entry| entry.cancel.clone()))
                .collect();
            let mut waiters = Vec::new();
            for (_, entry) in state.in_flight_resumes.drain() {
                let (cancel, entry_waiters) = entry.into_cancel_and_waiters();
                if let Some(cancel) = cancel {
                    cancels.push(cancel);
                }
                waiters.extend(entry_waiters);
            }
            (cancels, waiters)
        };
        for cancel in cancels {
            cancel.cancel();
        }
        for waiter in resume_waiters {
            drop(waiter.send(Err(app_error("app.shutdown_in_progress"))));
        }
        self.wait_for_all_drain().await;
        self.lock_state().shutdown_complete = true;
    }

    async fn wait_for_project_drain(&self, project_id: u64) {
        let deadline = tokio::time::Instant::now() + SHUTDOWN_WAIT_TIMEOUT;
        loop {
            let notified_writes = self.writes_notify.notified();
            tokio::pin!(notified_writes);
            notified_writes.as_mut().enable();
            let notified_tasks = self.tasks_notify.notified();
            tokio::pin!(notified_tasks);
            notified_tasks.as_mut().enable();

            let remaining = {
                let state = self.lock_state();
                let writes = state
                    .in_flight_writes
                    .get(&project_id)
                    .copied()
                    .unwrap_or(0);
                let tasks = state
                    .active_tasks
                    .get(&project_id)
                    .map(HashMap::len)
                    .unwrap_or(0);
                writes + tasks
            };
            if remaining == 0 {
                return;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                logging::warn!(project_id, remaining, "media project drain timed out");
                return;
            }
            let wait_for = deadline - now;
            if tokio::time::timeout(wait_for, async {
                tokio::select! {
                    () = notified_writes => {}
                    () = notified_tasks => {}
                }
            })
            .await
            .is_err()
            {
                logging::warn!(project_id, remaining, "media project drain timed out");
                return;
            }
        }
    }

    async fn wait_for_all_drain(&self) {
        let deadline = tokio::time::Instant::now() + SHUTDOWN_WAIT_TIMEOUT;
        loop {
            let notified_writes = self.writes_notify.notified();
            tokio::pin!(notified_writes);
            notified_writes.as_mut().enable();
            let notified_tasks = self.tasks_notify.notified();
            tokio::pin!(notified_tasks);
            notified_tasks.as_mut().enable();

            let remaining = {
                let state = self.lock_state();
                let writes: usize = state.in_flight_writes.values().sum();
                let tasks: usize = state.active_tasks.values().map(HashMap::len).sum();
                writes + tasks
            };
            if remaining == 0 {
                return;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                logging::warn!(remaining, "media shutdown drain timed out");
                return;
            }
            let wait_for = deadline - now;
            if tokio::time::timeout(wait_for, async {
                tokio::select! {
                    () = notified_writes => {}
                    () = notified_tasks => {}
                }
            })
            .await
            .is_err()
            {
                logging::warn!(remaining, "media shutdown drain timed out");
                return;
            }
        }
    }
}

impl AppHandle {
    pub fn generate(
        &self,
        request: GenerationRequest,
    ) -> Result<TaskHandle<GenerationOutput>, AppError> {
        let (project_id, project_name, project_root, project_workspace, project_directory) = {
            let state = self.state();
            state.available()?;
            let project = state.project()?;
            (
                project.id,
                project.summary.name().to_owned(),
                project.root.clone(),
                project.workspace.clone(),
                project.root.path().to_path_buf(),
            )
        };
        if !self.0.media.is_accepting(project_id) {
            return Err(app_error("app.shutdown_in_progress"));
        }
        let descriptor = generation_task_descriptor(self, &request, project_id, &project_name);
        let task_id = TaskId::new();
        let registration = self.register_task_with(
            task_id.clone(),
            Some(project_id),
            TaskState::Queued,
            descriptor,
            None,
        );
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let Some(active_guard) =
            self.0
                .media
                .try_register_active_task(project_id, execution_id, cancel.clone())
        else {
            self.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
            return Err(app_error("app.shutdown_in_progress"));
        };
        let (result_tx, result_rx) = oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);

        let app_handle = self.clone();
        self.0.runtime.spawn(async move {
            let _active_guard = active_guard;
            let outcome = app_handle
                .run_generate(
                    project_id,
                    project_root,
                    project_workspace,
                    project_directory,
                    task_id.clone(),
                    execution_id,
                    request,
                    cancel,
                )
                .await;
            drop(result_tx.send(outcome));
        });
        Ok(handle)
    }

    pub fn resume_generation(
        &self,
        task: &TaskId,
    ) -> Result<TaskHandle<GenerationOutput>, AppError> {
        let (project_id, project_root, project_workspace, project_directory) = {
            let state = self.state();
            state.available()?;
            let project = state.project()?;
            (
                project.id,
                project.root.clone(),
                project.workspace.clone(),
                project.root.path().to_path_buf(),
            )
        };
        let reservation = {
            let mut state = self.0.media.lock_state();
            if !state.is_accepting(project_id) {
                ResumeReservation::Rejected(app_error("app.shutdown_in_progress"))
            } else if let Some(existing) = state.in_flight_resumes.get_mut(task) {
                if existing.project_id() != project_id {
                    ResumeReservation::Rejected(app_error("app.task_not_resumable"))
                } else {
                    let (shared_tx, shared_rx) = oneshot::channel();
                    existing.waiters_mut().push(shared_tx);
                    ResumeReservation::Attached(shared_rx)
                }
            } else {
                state.in_flight_resumes.insert(
                    task.clone(),
                    InFlightResume::Reserving {
                        project_id,
                        waiters: Vec::new(),
                        cancel_requested: false,
                    },
                );
                ResumeReservation::Reserved
            }
        };
        match reservation {
            ResumeReservation::Rejected(error) => return Err(error),
            ResumeReservation::Attached(shared_rx) => {
                return Ok(self.make_shared_resume_handle(task.clone(), project_id, shared_rx));
            }
            ResumeReservation::Reserved => {}
        }

        let registration = self.register_task_with(
            task.clone(),
            Some(project_id),
            TaskState::Queued,
            TaskDescriptor::default(),
            None,
        );
        let (result_tx, result_rx) = oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);

        let activation = {
            let mut state = self.0.media.lock_state();
            if !state.is_accepting(project_id) {
                let waiters = state
                    .in_flight_resumes
                    .remove(task)
                    .map(|entry| entry.into_cancel_and_waiters().1)
                    .unwrap_or_default();
                Err(waiters)
            } else {
                match state.in_flight_resumes.remove(task) {
                    Some(InFlightResume::Reserving {
                        project_id: reserved_project_id,
                        mut waiters,
                        cancel_requested,
                    }) if reserved_project_id == project_id => {
                        waiters.push(result_tx);
                        state.in_flight_resumes.insert(
                            task.clone(),
                            InFlightResume::Active {
                                project_id,
                                execution_id: registration.execution_id,
                                cancel: registration.cancel.clone(),
                                waiters,
                            },
                        );
                        state.active_tasks.entry(project_id).or_default().insert(
                            registration.execution_id,
                            ActiveTaskEntry {
                                cancel: registration.cancel.clone(),
                            },
                        );
                        Ok((
                            ActiveTaskGuard {
                                coordinator: Arc::clone(&self.0.media),
                                project_id,
                                execution_id: registration.execution_id,
                            },
                            cancel_requested,
                        ))
                    }
                    Some(other) => Err(other.into_cancel_and_waiters().1),
                    None => Err(Vec::new()),
                }
            }
        };
        let (active_guard, cancel_requested) = match activation {
            Ok(activated) => activated,
            Err(waiters) => {
                for waiter in waiters {
                    drop(waiter.send(Err(app_error("app.shutdown_in_progress"))));
                }
                self.finish_task_execution(task, registration.execution_id, TaskState::Cancelled);
                return Err(app_error("app.shutdown_in_progress"));
            }
        };
        if cancel_requested {
            self.cancel_task_execution(task, registration.execution_id);
        }

        let app_handle = self.clone();
        let coordinator = Arc::clone(&self.0.media);
        let task_id = task.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        self.0.runtime.spawn(async move {
            let _active_guard = active_guard;
            let outcome = app_handle
                .run_resume(
                    project_id,
                    project_root,
                    project_workspace,
                    project_directory,
                    task_id.clone(),
                    execution_id,
                    cancel,
                )
                .await;
            coordinator.finish_in_flight_resume(&task_id, execution_id, outcome);
        });
        Ok(handle)
    }

    fn cancel_in_flight_resume(&self, task_id: &TaskId, project_id: u64) {
        let execution_id = {
            let mut state = self.0.media.lock_state();
            match state.in_flight_resumes.get_mut(task_id) {
                Some(InFlightResume::Reserving {
                    project_id: reserved_project_id,
                    cancel_requested,
                    ..
                }) if *reserved_project_id == project_id => {
                    *cancel_requested = true;
                    None
                }
                Some(InFlightResume::Active {
                    project_id: active_project_id,
                    execution_id,
                    ..
                }) if *active_project_id == project_id => Some(*execution_id),
                Some(InFlightResume::Reserving { .. } | InFlightResume::Active { .. }) | None => {
                    None
                }
            }
        };
        if let Some(execution_id) = execution_id {
            self.cancel_task_execution(task_id, execution_id);
        }
    }

    fn make_shared_resume_handle(
        &self,
        task_id: TaskId,
        project_id: u64,
        result_rx: oneshot::Receiver<Result<GenerationOutput, AppError>>,
    ) -> TaskHandle<GenerationOutput> {
        let handle = self.clone();
        let cancel_task_id = task_id.clone();
        let cancel = Arc::new(move || {
            handle.cancel_in_flight_resume(&cancel_task_id, project_id);
        });
        let result = Box::pin(async move {
            result_rx
                .await
                .unwrap_or_else(|_| Err(app_error("app.worker_failed")))
        });
        TaskHandle {
            id: task_id,
            cancel: Some(cancel),
            result: Some(result),
        }
    }

    fn media_attachment_intent(
        &self,
        target: Option<&(CanvasId, NodeId)>,
    ) -> Option<CanvasAttachmentIntent> {
        let (canvas, node) = target?;
        let state = self.state();
        let slot = state.project.as_ref()?.canvases.get(canvas)?;
        Some(CanvasAttachmentIntent {
            canvas_path: slot.path.as_str().to_owned(),
            node_id: node.as_str().to_owned(),
            original_reference: String::new(),
            target_reference: String::new(),
        })
    }

    async fn read_latest_settings(&self) -> Option<Map<String, Value>> {
        let settings = self.0.settings.as_ref()?;
        if let Err(error) = settings.reload().await {
            logging::debug!(
                error.code = %error.code(),
                "settings reload skipped before media assembly"
            );
        }
        Some(settings.snapshot())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "media generation binds explicit project scope and execution state"
    )]
    async fn run_generate(
        &self,
        project_id: u64,
        _project_root: WorkspaceRoot,
        project_workspace: Workspace,
        project_directory: PathBuf,
        task_id: TaskId,
        execution_id: u64,
        request: GenerationRequest,
        cancel: CancellationToken,
    ) -> Result<GenerationOutput, AppError> {
        if cancel.is_cancelled() {
            self.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
            return Err(app_error("app.cancelled"));
        }
        let data_root = match WorkspaceRoot::open_or_create(&self.0.data_directory).await {
            Ok(root) => root,
            Err(error) => {
                let error: AppError = error.into();
                self.finish_task_execution(
                    &task_id,
                    execution_id,
                    TaskState::Failed(error.clone()),
                );
                return Err(error);
            }
        };
        let data_workspace = Workspace::new(data_root.clone());
        let key = match load_or_create_connection_key(&data_workspace).await {
            Ok(key) => key,
            Err(error) => {
                self.finish_task_execution(
                    &task_id,
                    execution_id,
                    TaskState::Failed(error.clone()),
                );
                return Err(error);
            }
        };
        let settings = self.read_latest_settings().await;
        let hydrated = match settings.as_ref() {
            Some(settings) => Some(crate::provider_settings::hydrate_media_settings(
                self, settings,
            )?),
            None => None,
        };
        let plugins = self.0.media.plugins_snapshot();
        let assembled =
            match assemble_media_registry(&data_root, hydrated.as_ref(), &key, &plugins).await {
                Ok(assembled) => assembled,
                Err(error) => {
                    self.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::Failed(error.clone()),
                    );
                    return Err(error);
                }
            };

        let attachment_intent = self.media_attachment_intent(request.target.as_ref());
        let media_request = request.request;
        let provider_id = media_request.selection().provider_id.clone();
        let model_id = media_request.selection().model.clone();
        let media_type = media_request.media_type();
        let Some(identity) = assembled.identities.get(&provider_id).cloned() else {
            let error: AppError =
                ProviderError::unsupported("media provider is not registered").into();
            self.finish_task_execution(&task_id, execution_id, TaskState::Failed(error.clone()));
            return Err(error);
        };

        if cancel.is_cancelled()
            || !self.update_task_state(&task_id, execution_id, TaskState::Running, None)
        {
            self.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
            return Err(app_error("app.cancelled"));
        }

        let now = now_microseconds();
        let initial_checkpoint = MediaCheckpoint::prepared(
            provider_id.clone(),
            identity.adapter_identity.clone(),
            identity.connection_revision.clone(),
        );
        let initial_record = MediaTaskRecordV2 {
            version: MEDIA_RECORD_VERSION,
            task_id: task_id.as_str().to_ascii_lowercase(),
            project_directory: project_directory.to_string_lossy().into_owned(),
            attachment_intent,
            provider_id: provider_id.clone(),
            model_id,
            media_type,
            connection_revision: identity.connection_revision.clone(),
            state: PersistedMediaState::Running,
            terminal_at_us: None,
            error_code: None,
            created_at_us: now,
            updated_at_us: now,
            checkpoint: initial_checkpoint.clone(),
            artifacts: Vec::new(),
        };
        if let Err(error) = self
            .0
            .media
            .write_or_create_v2_record(&data_workspace, project_id, &initial_record, None)
            .await
        {
            logging::warn!(
                task_id = %task_id,
                error.code = %error.code(),
                "media task v2 record exclusive creation failed before submission"
            );
            let not_submitted: AppError = ProviderError::NotSubmitted.into();
            self.finish_task_execution(
                &task_id,
                execution_id,
                TaskState::Failed(not_submitted.clone()),
            );
            return Err(not_submitted);
        }
        self.0
            .media
            .remember_checkpoint(&task_id, &initial_checkpoint);

        if cancel.is_cancelled() {
            self.persist_terminal_record(
                &data_workspace,
                project_id,
                &task_id,
                PersistedMediaState::Cancelled,
                Some("app.cancelled"),
            )
            .await;
            self.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
            return Err(app_error("app.cancelled"));
        }

        let checkpoint_sink = Arc::new(MediaTaskCheckpointSink::new(
            Arc::clone(&self.0.media),
            data_workspace.clone(),
            project_id,
        ));
        let client = match MediaClient::new(assembled.registry, checkpoint_sink) {
            Ok(client) => client,
            Err(error) => {
                let error: AppError = error.into();
                self.persist_terminal_record(
                    &data_workspace,
                    project_id,
                    &task_id,
                    PersistedMediaState::Failed,
                    Some(error.code().as_str()),
                )
                .await;
                self.finish_task_execution(
                    &task_id,
                    execution_id,
                    TaskState::Failed(error.clone()),
                );
                return Err(error);
            }
        };

        let mut stream = client.generate(task_id.clone(), media_request, cancel.clone());
        self.consume_media_stream(
            MediaStreamContext {
                data_workspace,
                project_workspace,
                project_id,
                task_id,
                execution_id,
                cancel,
                existing_media: Vec::new(),
                existing_artifacts: Vec::new(),
            },
            |context| stream.as_mut().poll_next(context),
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "media resume binds explicit project scope and execution state"
    )]
    async fn run_resume(
        &self,
        project_id: u64,
        project_root: WorkspaceRoot,
        project_workspace: Workspace,
        project_directory: PathBuf,
        task_id: TaskId,
        execution_id: u64,
        cancel: CancellationToken,
    ) -> Result<GenerationOutput, AppError> {
        if cancel.is_cancelled()
            || !self.update_task_state(&task_id, execution_id, TaskState::Running, None)
        {
            self.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
            return Err(app_error("app.cancelled"));
        }

        let data_root = match WorkspaceRoot::open_or_create(&self.0.data_directory).await {
            Ok(root) => root,
            Err(error) => {
                let error: AppError = error.into();
                self.finish_task_execution(
                    &task_id,
                    execution_id,
                    TaskState::Failed(error.clone()),
                );
                return Err(error);
            }
        };
        let data_workspace = Workspace::new(data_root.clone());

        let loaded =
            match load_media_record(&data_workspace, &project_root, &project_directory, &task_id)
                .await
            {
                Ok(Some(loaded)) => loaded,
                Ok(None) => {
                    let error = app_error("app.task_not_resumable");
                    self.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::Failed(error.clone()),
                    );
                    return Err(error);
                }
                Err(error) => {
                    self.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::Failed(error.clone()),
                    );
                    return Err(error);
                }
            };

        let (mut record, native_revision) = match loaded {
            LoadedMediaRecord::Native {
                record,
                revision,
                entry_key,
            } => (record, Some((revision, entry_key))),
            LoadedMediaRecord::Legacy { record } => (record, None),
        };
        let is_legacy = native_revision.is_none();

        if !project_matches(&project_root, &project_directory, &record.project_directory).await {
            let error = app_error("app.task_not_resumable");
            self.finish_task_execution(&task_id, execution_id, TaskState::Failed(error.clone()));
            return Err(error);
        }

        if let Some(observed) = self.0.media.observed_checkpoint(&task_id) {
            record.checkpoint = merge_checkpoint(Some(&record.checkpoint), &observed);
        }

        let verified =
            verify_local_artifacts(&project_workspace, &record, is_legacy, &cancel).await;
        let expected_count = record.checkpoint.asset_count.or_else(|| {
            if record.state == PersistedMediaState::Succeeded && !record.artifacts.is_empty() {
                Some(record.artifacts.len())
            } else {
                None
            }
        });
        if let Some(count) = expected_count
            && count > 0
            && (0..count).all(|index| verified.indices.contains(&index))
        {
            let task_result = media_result(&verified.artifacts);
            record.artifacts = verified.artifacts;
            record.checkpoint.files = artifacts_to_checkpoint_files(&record.artifacts);
            record.checkpoint.asset_count = Some(count);
            record.state = PersistedMediaState::Succeeded;
            record.terminal_at_us = Some(now_microseconds());
            record.error_code = None;
            if let Err(error) = self
                .0
                .media
                .write_or_create_v2_record(&data_workspace, project_id, &record, native_revision)
                .await
            {
                logging::warn!(
                    task_id = %task_id,
                    error.code = %error.code(),
                    "media v2 record update failed after offline artifact recovery"
                );
            }
            if let Some(result) = task_result
                && !self.set_task_result(&task_id, execution_id, result)
            {
                logging::warn!(
                    task_id = %task_id,
                    "resumed media task result was not recorded"
                );
            }
            self.finish_task_execution(&task_id, execution_id, TaskState::Succeeded);
            return Ok(GenerationOutput {
                media: verified.media,
            });
        }

        let key = match load_or_create_connection_key(&data_workspace).await {
            Ok(key) => key,
            Err(error) => {
                self.finish_task_execution(
                    &task_id,
                    execution_id,
                    TaskState::Failed(error.clone()),
                );
                return Err(error);
            }
        };
        let settings = self.read_latest_settings().await;
        let hydrated = match settings.as_ref() {
            Some(settings) => Some(crate::provider_settings::hydrate_media_settings(
                self, settings,
            )?),
            None => None,
        };
        let plugins = self.0.media.plugins_snapshot();
        let assembled =
            match assemble_media_registry(&data_root, hydrated.as_ref(), &key, &plugins).await {
                Ok(assembled) => assembled,
                Err(error) => {
                    self.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::Failed(error.clone()),
                    );
                    return Err(error);
                }
            };

        let Some(identity) = assembled.identities.get(&record.provider_id) else {
            let unknown: AppError = ProviderError::ResultUnknown {
                remote_id: record
                    .checkpoint
                    .provider_data
                    .as_ref()
                    .and_then(|data| data.remote_id.clone()),
            }
            .into();
            if native_revision.is_some() {
                self.persist_terminal_record(
                    &data_workspace,
                    project_id,
                    &task_id,
                    PersistedMediaState::ResultUnknown,
                    Some(unknown.code().as_str()),
                )
                .await;
            }
            self.finish_task_execution(
                &task_id,
                execution_id,
                TaskState::ResultUnknown(unknown.clone()),
            );
            return Err(unknown);
        };

        let revision_matches = !record.connection_revision.is_empty()
            && record.connection_revision == identity.connection_revision;
        let adapter_matches = record.checkpoint.adapter_identity.is_empty()
            || record.checkpoint.adapter_identity == identity.adapter_identity;
        if !revision_matches || !adapter_matches {
            logging::warn!(
                task_id = %task_id,
                provider_id = %record.provider_id,
                revision_matches,
                adapter_matches,
                "media resume refused remote query due to provider connection or adapter mismatch"
            );
            let unknown: AppError = ProviderError::ResultUnknown {
                remote_id: record
                    .checkpoint
                    .provider_data
                    .as_ref()
                    .and_then(|data| data.remote_id.clone()),
            }
            .into();
            if native_revision.is_some() {
                self.persist_terminal_record(
                    &data_workspace,
                    project_id,
                    &task_id,
                    PersistedMediaState::ResultUnknown,
                    Some(unknown.code().as_str()),
                )
                .await;
            }
            self.finish_task_execution(
                &task_id,
                execution_id,
                TaskState::ResultUnknown(unknown.clone()),
            );
            return Err(unknown);
        }

        if !has_remote_resumable_evidence(&record.checkpoint) {
            let error = app_error("app.task_not_resumable");
            self.finish_task_execution(&task_id, execution_id, TaskState::Failed(error.clone()));
            return Err(error);
        }

        self.0
            .media
            .remember_checkpoint(&task_id, &record.checkpoint);

        let checkpoint_sink = Arc::new(MediaTaskCheckpointSink::new(
            Arc::clone(&self.0.media),
            data_workspace.clone(),
            project_id,
        ));
        let client = match MediaClient::new(assembled.registry, checkpoint_sink) {
            Ok(client) => client,
            Err(error) => {
                let error: AppError = error.into();
                self.finish_task_execution(
                    &task_id,
                    execution_id,
                    TaskState::Failed(error.clone()),
                );
                return Err(error);
            }
        };

        let mut stream = client.resume(
            task_id.clone(),
            record.checkpoint.clone(),
            verified.indices.clone(),
            cancel.clone(),
        );
        self.consume_media_stream(
            MediaStreamContext {
                data_workspace,
                project_workspace,
                project_id,
                task_id,
                execution_id,
                cancel,
                existing_media: verified.media,
                existing_artifacts: verified.artifacts,
            },
            |context| stream.as_mut().poll_next(context),
        )
        .await
    }

    async fn consume_media_stream(
        &self,
        stream_context: MediaStreamContext,
        mut poll_next: impl FnMut(
            &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<TaskEvent<Vec<GeneratedMedia>>>>,
    ) -> Result<GenerationOutput, AppError> {
        let MediaStreamContext {
            data_workspace,
            project_workspace,
            project_id,
            task_id,
            execution_id,
            cancel,
            existing_media,
            existing_artifacts,
        } = stream_context;
        let mut terminal_outcome: Option<Result<GenerationOutput, AppError>> = None;
        while let Some(event) = poll_fn(&mut poll_next).await {
            match event {
                TaskEvent::Started { .. } => {
                    let _updated =
                        self.update_task_state(&task_id, execution_id, TaskState::Running, None);
                }
                TaskEvent::Progress(progress) => {
                    let _updated = self.update_task_progress(&task_id, execution_id, progress);
                }
                TaskEvent::Succeeded { output, .. } => {
                    match persist_generated_artifacts(
                        &self.0.media,
                        project_id,
                        &project_workspace,
                        &task_id,
                        &output,
                    )
                    .await
                    {
                        Ok(new_artifacts) => {
                            let merged_media =
                                merge_generated_media(existing_media.clone(), output);
                            let merged_artifacts =
                                merge_artifacts(existing_artifacts.clone(), new_artifacts);
                            let checkpoint_files = artifacts_to_checkpoint_files(&merged_artifacts);
                            let task_result = media_result(&merged_artifacts);
                            let total_count = merged_media.len();
                            let persist_result = self
                                .0
                                .media
                                .update_v2_record(&data_workspace, project_id, &task_id, |stored| {
                                    stored.artifacts = merged_artifacts;
                                    stored.checkpoint.files = checkpoint_files;
                                    stored.checkpoint.asset_count =
                                        stored.checkpoint.asset_count.or(Some(total_count));
                                    stored.state = PersistedMediaState::Succeeded;
                                    stored.terminal_at_us = Some(now_microseconds());
                                    stored.error_code = None;
                                })
                                .await;
                            if let Err(error) = persist_result {
                                logging::warn!(
                                    task_id = %task_id,
                                    error.code = %error.code(),
                                    "media terminal v2 record write failed after artifact publish"
                                );
                                self.finish_task_execution(
                                    &task_id,
                                    execution_id,
                                    TaskState::ResultUnknown(error.clone()),
                                );
                                terminal_outcome = Some(Err(error));
                            } else {
                                if let Some(result) = task_result
                                    && !self.set_task_result(&task_id, execution_id, result)
                                {
                                    logging::warn!(
                                        task_id = %task_id,
                                        "media task result was not recorded"
                                    );
                                }
                                self.finish_task_execution(
                                    &task_id,
                                    execution_id,
                                    TaskState::Succeeded,
                                );
                                terminal_outcome = Some(Ok(GenerationOutput {
                                    media: merged_media,
                                }));
                            }
                        }
                        Err(error) => {
                            self.persist_terminal_record(
                                &data_workspace,
                                project_id,
                                &task_id,
                                PersistedMediaState::ResultUnknown,
                                Some(error.code().as_str()),
                            )
                            .await;
                            self.finish_task_execution(
                                &task_id,
                                execution_id,
                                TaskState::ResultUnknown(error.clone()),
                            );
                            terminal_outcome = Some(Err(error));
                        }
                    }
                    break;
                }
                TaskEvent::ResultUnknown { error, .. } => {
                    self.persist_terminal_record(
                        &data_workspace,
                        project_id,
                        &task_id,
                        PersistedMediaState::ResultUnknown,
                        Some(error.code().as_str()),
                    )
                    .await;
                    self.finish_task_execution(
                        &task_id,
                        execution_id,
                        TaskState::ResultUnknown(error.clone()),
                    );
                    terminal_outcome = Some(Err(error));
                    break;
                }
                TaskEvent::Failed { error, .. } => {
                    let had_remote_accept = self
                        .0
                        .media
                        .observed_checkpoint(&task_id)
                        .is_some_and(checkpoint_has_acceptance);
                    if had_remote_accept && is_ambiguous_after_accept(&error) {
                        let unknown: AppError = ProviderError::ResultUnknown {
                            remote_id: self.0.media.observed_remote_id(&task_id),
                        }
                        .into();
                        self.persist_terminal_record(
                            &data_workspace,
                            project_id,
                            &task_id,
                            PersistedMediaState::ResultUnknown,
                            Some(unknown.code().as_str()),
                        )
                        .await;
                        self.finish_task_execution(
                            &task_id,
                            execution_id,
                            TaskState::ResultUnknown(unknown.clone()),
                        );
                        terminal_outcome = Some(Err(unknown));
                    } else {
                        self.persist_terminal_record(
                            &data_workspace,
                            project_id,
                            &task_id,
                            PersistedMediaState::Failed,
                            Some(error.code().as_str()),
                        )
                        .await;
                        self.finish_task_execution(
                            &task_id,
                            execution_id,
                            TaskState::Failed(error.clone()),
                        );
                        terminal_outcome = Some(Err(error));
                    }
                    break;
                }
                TaskEvent::Cancelled { .. } => {
                    let had_remote_accept = self
                        .0
                        .media
                        .observed_checkpoint(&task_id)
                        .is_some_and(checkpoint_has_acceptance);
                    if had_remote_accept && cancel.is_cancelled() {
                        let unknown: AppError = ProviderError::ResultUnknown {
                            remote_id: self.0.media.observed_remote_id(&task_id),
                        }
                        .into();
                        self.persist_terminal_record(
                            &data_workspace,
                            project_id,
                            &task_id,
                            PersistedMediaState::ResultUnknown,
                            Some(unknown.code().as_str()),
                        )
                        .await;
                        self.finish_task_execution(
                            &task_id,
                            execution_id,
                            TaskState::ResultUnknown(unknown.clone()),
                        );
                        terminal_outcome = Some(Err(unknown));
                    } else {
                        self.persist_terminal_record(
                            &data_workspace,
                            project_id,
                            &task_id,
                            PersistedMediaState::Cancelled,
                            Some("app.cancelled"),
                        )
                        .await;
                        self.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                        terminal_outcome = Some(Err(app_error("app.cancelled")));
                    }
                    break;
                }
                TaskEvent::Interrupted { error, .. } => {
                    let error = error.unwrap_or_else(|| app_error("providers.result_unknown"));
                    self.persist_terminal_record(
                        &data_workspace,
                        project_id,
                        &task_id,
                        PersistedMediaState::Interrupted,
                        Some(error.code().as_str()),
                    )
                    .await;
                    self.finish_task_execution(&task_id, execution_id, TaskState::Interrupted);
                    terminal_outcome = Some(Err(error));
                    break;
                }
                _ => {}
            }
        }

        if let Some(outcome) = terminal_outcome {
            return outcome;
        }
        let fallback: AppError = ProviderError::ResultUnknown {
            remote_id: self.0.media.observed_remote_id(&task_id),
        }
        .into();
        self.persist_terminal_record(
            &data_workspace,
            project_id,
            &task_id,
            PersistedMediaState::ResultUnknown,
            Some(fallback.code().as_str()),
        )
        .await;
        self.finish_task_execution(
            &task_id,
            execution_id,
            TaskState::ResultUnknown(fallback.clone()),
        );
        Err(fallback)
    }

    async fn persist_terminal_record(
        &self,
        data_workspace: &Workspace,
        project_id: u64,
        task_id: &TaskId,
        terminal_state: PersistedMediaState,
        error_code: Option<&str>,
    ) {
        let code = error_code.map(str::to_owned);
        if let Err(error) = self
            .0
            .media
            .update_v2_record(data_workspace, project_id, task_id, move |record| {
                record.state = terminal_state;
                record.terminal_at_us = Some(now_microseconds());
                record.error_code = code;
            })
            .await
        {
            logging::warn!(
                task_id = %task_id,
                error.code = %error.code(),
                "media terminal record update failed"
            );
        }
    }
}

fn media_task_v2_path(task_id: &TaskId) -> Result<WorkspacePath, AppError> {
    let parsed =
        Uuid::parse_str(task_id.as_str()).map_err(|_| app_error("app.task_not_resumable"))?;
    let lowercase = parsed.hyphenated().to_string().to_ascii_lowercase();
    WorkspacePath::parse(&format!("{MEDIA_TASKS_V2_DIR}/{lowercase}.json"))
        .map_err(|_| app_error("app.task_not_resumable"))
}

async fn legacy_task_paths(
    project_directory: &Path,
    task_id: &TaskId,
) -> Vec<(String, WorkspacePath)> {
    let Ok(parsed) = Uuid::parse_str(task_id.as_str()) else {
        return Vec::new();
    };
    let compact = parsed.simple().to_string().to_ascii_lowercase();
    let mut candidates = Vec::new();
    let raw = project_directory.to_string_lossy().into_owned();
    candidates.push(raw);
    if let Ok(canonical) = tokio::fs::canonicalize(project_directory).await {
        let canonical_str = canonical.to_string_lossy().into_owned();
        if !candidates.contains(&canonical_str) {
            candidates.push(canonical_str);
        }
    }
    let mut paths = Vec::new();
    for candidate in candidates {
        let identity = if cfg!(windows) {
            candidate.to_ascii_lowercase()
        } else {
            candidate
        };
        let hash = sha256_hex(identity.as_bytes());
        let workspace_dir = format!("mediaTasks/workspace{hash}");
        if let Ok(path) = WorkspacePath::parse(&format!("{workspace_dir}/task{compact}.json")) {
            paths.push((workspace_dir, path));
        }
    }
    paths
}

async fn load_media_record(
    data_workspace: &Workspace,
    project_root: &WorkspaceRoot,
    project_directory: &Path,
    task_id: &TaskId,
) -> Result<Option<LoadedMediaRecord>, AppError> {
    let v2_path = media_task_v2_path(task_id)?;
    match data_workspace
        .read(&v2_path, &CancellationToken::new())
        .await
    {
        Ok(content) => {
            let entry_key = content.entry_key().clone();
            let (bytes, revision) = content.into_parts();
            let record: MediaTaskRecordV2 = serde_json::from_slice(&bytes)
                .map_err(|_| AppError::new(ErrorCode::from_static("app.worker_failed")))?;
            if record.version != MEDIA_RECORD_VERSION {
                return Err(AppError::new(ErrorCode::from_static("app.worker_failed")));
            }
            if !record.task_id.eq_ignore_ascii_case(task_id.as_str()) {
                return Err(AppError::new(ErrorCode::from_static("app.worker_failed")));
            }
            return Ok(Some(LoadedMediaRecord::Native {
                record,
                revision,
                entry_key,
            }));
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }

    for (workspace_dir, legacy_path) in legacy_task_paths(project_directory, task_id).await {
        match data_workspace
            .read(&legacy_path, &CancellationToken::new())
            .await
        {
            Ok(content) => {
                let (bytes, _) = content.into_parts();
                let record = adapt_legacy_v1_record(
                    data_workspace,
                    project_root,
                    project_directory,
                    &workspace_dir,
                    task_id,
                    &bytes,
                )
                .await?;
                return Ok(Some(LoadedMediaRecord::Legacy { record }));
            }
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error.into()),
        }
    }

    Ok(None)
}

async fn adapt_legacy_v1_record(
    data_workspace: &Workspace,
    project_root: &WorkspaceRoot,
    project_directory: &Path,
    workspace_dir: &str,
    expected_task_id: &TaskId,
    bytes: &[u8],
) -> Result<MediaTaskRecordV2, AppError> {
    let legacy: LegacyMediaRecordV1 =
        serde_json::from_slice(bytes).map_err(|_| app_error("app.task_not_resumable"))?;
    if legacy.version != 1 {
        return Err(app_error("app.task_not_resumable"));
    }
    if !legacy
        .task_id
        .eq_ignore_ascii_case(expected_task_id.as_str())
    {
        return Err(app_error("app.task_not_resumable"));
    }
    if !project_matches(project_root, project_directory, &legacy.cwd).await {
        return Err(app_error("app.task_not_resumable"));
    }

    let mut provider_data_map = legacy.checkpoint.provider_data.unwrap_or_default();
    for blob in &legacy.blobs {
        if !is_sha256_hex(&blob.hash) {
            return Err(app_error("app.task_not_resumable"));
        }
        let blob_path = WorkspacePath::parse(&format!("{workspace_dir}/media{}.bin", blob.hash))
            .map_err(|_| app_error("app.task_not_resumable"))?;
        let restored = restore_legacy_blob(data_workspace, &blob_path, &blob.hash, blob.size)
            .await
            .map_err(AppError::from)?;
        apply_blob_patch(&mut provider_data_map, &blob.path, Value::String(restored))
            .ok_or_else(|| app_error("app.task_not_resumable"))?;
    }

    let provider_data = if provider_data_map.is_empty() {
        None
    } else {
        let remote_id = provider_data_map
            .get("remoteId")
            .or_else(|| provider_data_map.get("remote_id"))
            .or_else(|| provider_data_map.get("taskId"))
            .or_else(|| provider_data_map.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut data = ProviderTaskData::default();
        data.remote_id = remote_id;
        data.extra = provider_data_map;
        Some(data)
    };

    let (provider_id, model_id) = extract_legacy_provider_and_model(legacy.request.as_ref());
    let media_type = legacy
        .media_type
        .or_else(|| legacy.checkpoint.files.first().map(|file| file.media_type))
        .or_else(|| {
            legacy
                .checkpoint
                .assets
                .first()
                .map(|asset| asset.media_type)
        })
        .unwrap_or(MediaType::Image);

    let mut assets = Vec::new();
    for (index, asset) in legacy.checkpoint.assets.iter().enumerate() {
        let mime_type = asset
            .mime_type
            .clone()
            .unwrap_or_else(|| default_mime_for_media_type(asset.media_type).to_owned());
        let raw_asset = serde_json::json!({
            "index": index,
            "url": asset.url,
            "mimeType": mime_type,
            "mediaType": asset.media_type,
        });
        if let Ok(checkpoint_asset) = serde_json::from_value::<CheckpointAsset>(raw_asset) {
            assets.push(checkpoint_asset);
        }
    }

    let mut artifacts = Vec::new();
    for file in &legacy.checkpoint.files {
        artifacts.push(PublishedMediaArtifact {
            index: file.index,
            relative_path: file.path.clone(),
            size: 0,
            sha256: file.hash.clone(),
            mime_type: file.mime_type.clone(),
            media_type: file.media_type,
        });
    }
    if artifacts.is_empty()
        && let Some(result) = &legacy.result
        && result.code == 200
        && let Some(items) = &result.data
    {
        for (index, item) in items.iter().enumerate() {
            artifacts.push(PublishedMediaArtifact {
                index,
                relative_path: item.path.clone(),
                size: 0,
                sha256: String::new(),
                mime_type: item.mime_type.clone(),
                media_type: item.media_type,
            });
        }
    }

    let checkpoint_files = artifacts_to_checkpoint_files(&artifacts);
    let mut checkpoint =
        MediaCheckpoint::prepared(provider_id.clone(), String::new(), String::new());
    checkpoint.stage = Some(if !artifacts.is_empty() || !assets.is_empty() {
        SubmissionStage::ResultsAvailable
    } else if provider_data.is_some() {
        SubmissionStage::Accepted
    } else {
        SubmissionStage::Prepared
    });
    checkpoint.provider_data = provider_data;
    checkpoint.assets = assets;
    checkpoint.asset_count = legacy
        .checkpoint
        .asset_count
        .or((!artifacts.is_empty()).then_some(artifacts.len()));
    checkpoint.files = checkpoint_files;

    let attachment_intent = match (legacy.canvas_path, legacy.node_id) {
        (Some(canvas_path), Some(node_id)) => Some(CanvasAttachmentIntent {
            canvas_path,
            node_id,
            original_reference: String::new(),
            target_reference: artifacts
                .first()
                .map(|artifact| artifact.relative_path.clone())
                .unwrap_or_default(),
        }),
        _ => None,
    };

    let state = match legacy.state.as_str() {
        "running" => PersistedMediaState::Running,
        "interrupted" => PersistedMediaState::Interrupted,
        "succeeded" => PersistedMediaState::Succeeded,
        "failed" => PersistedMediaState::Failed,
        "cancelled" => PersistedMediaState::Cancelled,
        _ => PersistedMediaState::ResultUnknown,
    };
    let created_at_us = legacy
        .created_at
        .map(|millis| (millis * 1000.0) as i64)
        .unwrap_or_else(now_microseconds);
    let updated_at_us = legacy
        .updated_at
        .map(|millis| (millis * 1000.0) as i64)
        .unwrap_or(created_at_us);

    Ok(MediaTaskRecordV2 {
        version: MEDIA_RECORD_VERSION,
        task_id: legacy.task_id.to_ascii_lowercase(),
        project_directory: legacy.cwd,
        attachment_intent,
        provider_id,
        model_id,
        media_type,
        connection_revision: String::new(),
        state,
        terminal_at_us: match state {
            PersistedMediaState::Queued | PersistedMediaState::Running => None,
            PersistedMediaState::Succeeded
            | PersistedMediaState::Failed
            | PersistedMediaState::Cancelled
            | PersistedMediaState::Interrupted
            | PersistedMediaState::ResultUnknown => Some(updated_at_us),
        },
        error_code: None,
        created_at_us,
        updated_at_us,
        checkpoint,
        artifacts,
    })
}

fn extract_legacy_provider_and_model(request: Option<&Value>) -> (String, String) {
    let Some(object) = request.and_then(Value::as_object) else {
        return (String::new(), String::new());
    };
    let provider_id = object
        .get("providerId")
        .or_else(|| object.get("provider"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let model_id = object
        .get("model")
        .or_else(|| object.get("modelId"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    (provider_id, model_id)
}

fn apply_blob_patch(
    root: &mut Map<String, Value>,
    path: &[LegacyBlobSegment],
    replacement: Value,
) -> Option<()> {
    let (first, rest) = path.split_first()?;
    let LegacyBlobSegment::Key(first_key) = first else {
        return None;
    };
    if rest.is_empty() {
        root.insert(first_key.clone(), replacement);
        return Some(());
    }
    let mut current = root.get_mut(first_key)?;
    for segment in &rest[..rest.len() - 1] {
        current = match segment {
            LegacyBlobSegment::Key(key) => current.as_object_mut()?.get_mut(key)?,
            LegacyBlobSegment::Index(index) => current.as_array_mut()?.get_mut(*index)?,
        };
    }
    match rest.last()? {
        LegacyBlobSegment::Key(key) => {
            current.as_object_mut()?.insert(key.clone(), replacement);
        }
        LegacyBlobSegment::Index(index) => {
            let slot = current.as_array_mut()?.get_mut(*index)?;
            *slot = replacement;
        }
    }
    Some(())
}

async fn project_matches(
    project_root: &WorkspaceRoot,
    project_directory: &Path,
    recorded_directory: &str,
) -> bool {
    if recorded_directory.is_empty() {
        return false;
    }
    let recorded_path = Path::new(recorded_directory);
    if recorded_path == project_directory {
        return true;
    }
    if let Ok(other_root) = WorkspaceRoot::open(recorded_path).await
        && project_root.same_directory(&other_root)
    {
        return true;
    }
    if let (Ok(left), Ok(right)) = (
        tokio::fs::canonicalize(project_directory).await,
        tokio::fs::canonicalize(recorded_path).await,
    ) {
        return left == right;
    }
    false
}

async fn persist_generated_artifacts(
    coordinator: &Arc<MediaCoordinator>,
    project_id: u64,
    project_workspace: &Workspace,
    task_id: &TaskId,
    media: &[GeneratedMedia],
) -> Result<Vec<PublishedMediaArtifact>, AppError> {
    if media.is_empty() {
        return Ok(Vec::new());
    }
    let _write_guard = coordinator
        .begin_write(project_id)
        .map_err(AppError::from)?;
    let directory =
        WorkspacePath::parse(GENERATED_ASSETS_DIR).map_err(|_| app_error("app.worker_failed"))?;
    project_workspace.create_directory(&directory).await?;
    let compact_id = Uuid::parse_str(task_id.as_str())
        .map(|id| id.simple().to_string().to_ascii_lowercase())
        .unwrap_or_else(|_| sha256_hex(task_id.as_str().as_bytes()));

    let mut ordered: Vec<&GeneratedMedia> = media.iter().collect();
    ordered.sort_by_key(|item| item.index);
    let mut published = Vec::with_capacity(ordered.len());
    for item in ordered {
        let MediaSource::Bytes(bytes) = &item.source else {
            return Err(ProviderError::bad_response("generated media bytes are missing").into());
        };
        let hash = sha256_hex(bytes);
        let size = bytes.len() as u64;
        let extension = extension_for_mime(&item.mime_type);
        let primary_relative = format!(
            "{GENERATED_ASSETS_DIR}/{compact_id}-{}.{extension}",
            item.index
        );
        let primary_path =
            WorkspacePath::parse(&primary_relative).map_err(|_| app_error("app.worker_failed"))?;
        let final_relative = match project_workspace
            .write(&primary_path, bytes, WriteMode::CreateNew)
            .await
        {
            Ok(_) => primary_relative,
            Err(WorkspaceError::AlreadyExists | WorkspaceError::Conflict) => {
                let existing = project_workspace
                    .read(&primary_path, &CancellationToken::new())
                    .await?;
                let (existing_bytes, _) = existing.into_parts();
                if existing_bytes.len() as u64 == size && sha256_hex(&existing_bytes) == hash {
                    primary_relative
                } else {
                    let short_hash = &hash[..12];
                    let alternate_relative = format!(
                        "{GENERATED_ASSETS_DIR}/{compact_id}-{}-{short_hash}.{extension}",
                        item.index
                    );
                    let alternate_path = WorkspacePath::parse(&alternate_relative)
                        .map_err(|_| app_error("app.worker_failed"))?;
                    match project_workspace
                        .write(&alternate_path, bytes, WriteMode::CreateNew)
                        .await
                    {
                        Ok(_) => alternate_relative,
                        Err(WorkspaceError::AlreadyExists | WorkspaceError::Conflict) => {
                            let existing_alt = project_workspace
                                .read(&alternate_path, &CancellationToken::new())
                                .await?;
                            let (alt_bytes, _) = existing_alt.into_parts();
                            if alt_bytes.len() as u64 == size && sha256_hex(&alt_bytes) == hash {
                                alternate_relative
                            } else {
                                return Err(app_error("app.conflict"));
                            }
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            Err(error) => return Err(error.into()),
        };
        published.push(PublishedMediaArtifact {
            index: item.index,
            relative_path: final_relative,
            size,
            sha256: hash,
            mime_type: item.mime_type.clone(),
            media_type: item.kind,
        });
    }
    Ok(published)
}

async fn verify_local_artifacts(
    project_workspace: &Workspace,
    record: &MediaTaskRecordV2,
    is_legacy: bool,
    cancel: &CancellationToken,
) -> VerifiedArtifacts {
    let mut candidates: BTreeMap<usize, PublishedMediaArtifact> = BTreeMap::new();
    for file in &record.checkpoint.files {
        candidates.insert(
            file.index,
            PublishedMediaArtifact {
                index: file.index,
                relative_path: file.path.clone(),
                size: file.bytes,
                sha256: file.hash.clone(),
                mime_type: file.mime_type.clone(),
                media_type: file.media_type.unwrap_or(record.media_type),
            },
        );
    }
    for artifact in &record.artifacts {
        candidates.insert(artifact.index, artifact.clone());
    }

    let mut indices = BTreeSet::new();
    let mut media = Vec::new();
    let mut verified_artifacts = Vec::new();
    for (index, mut artifact) in candidates {
        let Ok(path) = WorkspacePath::parse(&artifact.relative_path) else {
            continue;
        };
        if artifact.sha256.is_empty() && (!is_legacy || !path.as_str().starts_with("assets/")) {
            continue;
        }
        let Ok(Some(info)) = project_workspace.stat(&path).await else {
            continue;
        };
        if info.entry_type() != EntryType::File || info.size() == 0 {
            continue;
        }
        if artifact.size > 0 && info.size() != artifact.size {
            continue;
        }
        let Ok(content) = project_workspace.read(&path, cancel).await else {
            continue;
        };
        let (bytes, _) = content.into_parts();
        if bytes.is_empty() {
            continue;
        }
        if artifact.size > 0 && bytes.len() as u64 != artifact.size {
            continue;
        }
        let computed_hash = sha256_hex(&bytes);
        if !artifact.sha256.is_empty() && computed_hash != artifact.sha256 {
            continue;
        }
        artifact.size = bytes.len() as u64;
        if artifact.sha256.is_empty() {
            artifact.sha256 = computed_hash;
        }
        indices.insert(index);
        media.push(GeneratedMedia::new(
            index,
            artifact.media_type,
            MediaSource::Bytes(bytes),
            artifact.mime_type.clone(),
        ));
        verified_artifacts.push(artifact);
    }
    VerifiedArtifacts {
        indices,
        media,
        artifacts: verified_artifacts,
    }
}

fn artifacts_to_checkpoint_files(artifacts: &[PublishedMediaArtifact]) -> Vec<CheckpointFile> {
    artifacts
        .iter()
        .map(|artifact| {
            CheckpointFile::new(
                artifact.index,
                artifact.relative_path.clone(),
                artifact.size,
                artifact.sha256.clone(),
                artifact.mime_type.clone(),
                Some(artifact.media_type),
            )
        })
        .collect()
}

fn merge_generated_media(
    existing: Vec<GeneratedMedia>,
    incoming: Vec<GeneratedMedia>,
) -> Vec<GeneratedMedia> {
    let mut merged: BTreeMap<usize, GeneratedMedia> = BTreeMap::new();
    for item in existing {
        merged.insert(item.index, item);
    }
    for item in incoming {
        merged.insert(item.index, item);
    }
    merged.into_values().collect()
}

fn merge_artifacts(
    existing: Vec<PublishedMediaArtifact>,
    incoming: Vec<PublishedMediaArtifact>,
) -> Vec<PublishedMediaArtifact> {
    let mut merged: BTreeMap<usize, PublishedMediaArtifact> = BTreeMap::new();
    for item in existing {
        merged.insert(item.index, item);
    }
    for item in incoming {
        merged.insert(item.index, item);
    }
    merged.into_values().collect()
}

fn merge_checkpoint(
    previous: Option<&MediaCheckpoint>,
    incoming: &MediaCheckpoint,
) -> MediaCheckpoint {
    let mut merged = incoming.clone();
    if let Some(previous) = previous {
        if merged.provider_id.is_empty() {
            merged.provider_id = previous.provider_id.clone();
        }
        if merged.adapter_identity.is_empty() {
            merged.adapter_identity = previous.adapter_identity.clone();
        }
        if merged.connection_revision.is_empty() {
            merged.connection_revision = previous.connection_revision.clone();
        }
        if merged.provider_data.is_none() {
            merged.provider_data = previous.provider_data.clone();
        }
        if merged.assets.is_empty() && !previous.assets.is_empty() {
            merged.assets = previous.assets.clone();
        }
        if merged.asset_count.is_none() {
            merged.asset_count = previous.asset_count;
        }
        if merged.files.is_empty() && !previous.files.is_empty() {
            merged.files = previous.files.clone();
        }
        let mut extra = previous.extra.clone();
        extra.extend(merged.extra.clone());
        merged.extra = extra;
    }
    merged
}

fn checkpoint_has_acceptance(checkpoint: MediaCheckpoint) -> bool {
    let accepted_stage = match checkpoint.effective_stage() {
        SubmissionStage::Accepted | SubmissionStage::ResultsAvailable => true,
        SubmissionStage::Prepared => false,
        _ => false,
    };
    accepted_stage
        || checkpoint
            .provider_data
            .as_ref()
            .and_then(|data| data.remote_id.as_deref())
            .is_some_and(|id| !id.is_empty())
}

fn has_remote_resumable_evidence(checkpoint: &MediaCheckpoint) -> bool {
    !checkpoint.assets.is_empty()
        || checkpoint
            .provider_data
            .as_ref()
            .and_then(|data| data.remote_id.as_deref())
            .is_some_and(|id| !id.is_empty())
}

fn is_ambiguous_after_accept(error: &AppError) -> bool {
    matches!(
        error.code().as_str(),
        "providers.server_error"
            | "providers.network"
            | "providers.rate_limited"
            | "providers.result_unknown"
    )
}

fn is_terminal_persisted_state(state: PersistedMediaState) -> bool {
    match state {
        PersistedMediaState::Queued | PersistedMediaState::Running => false,
        PersistedMediaState::Succeeded
        | PersistedMediaState::Failed
        | PersistedMediaState::Cancelled
        | PersistedMediaState::Interrupted
        | PersistedMediaState::ResultUnknown => true,
    }
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn extension_for_mime(mime_type: &str) -> &'static str {
    let lower = mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match lower.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "video/ogg" => "ogv",
        "audio/mpeg" => "mp3",
        "audio/wav" => "wav",
        "audio/ogg" => "ogg",
        "audio/webm" => "weba",
        "audio/flac" => "flac",
        "audio/aac" => "aac",
        "audio/mp4" => "m4a",
        "audio/opus" => "opus",
        "audio/pcm" => "pcm",
        _ => "bin",
    }
}

fn default_mime_for_media_type(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image/png",
        MediaType::Video => "video/mp4",
        MediaType::Audio => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

fn checkpoint_write_failed() -> ProviderError {
    ProviderError::bad_response("media checkpoint could not be persisted")
}

fn now_microseconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_micros()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TaskResultPath, TaskType};

    fn artifact(relative_path: &str, media_type: MediaType) -> PublishedMediaArtifact {
        PublishedMediaArtifact {
            index: 0,
            relative_path: relative_path.to_owned(),
            size: 4,
            sha256: String::new(),
            mime_type: default_mime_for_media_type(media_type).to_owned(),
            media_type,
        }
    }

    #[test]
    fn generated_media_results_become_project_files_with_matching_types() {
        let result = media_result(&[
            artifact("assets/generated/first.png", MediaType::Image),
            artifact("assets/generated/second.mp4", MediaType::Video),
        ])
        .expect("media result");
        assert_eq!(result.media_items().len(), 2);
        assert_eq!(result.media_items()[0].asset_type(), AssetType::Image);
        assert!(matches!(
            result.media_items()[0].path(),
            TaskResultPath::ProjectFile(path) if path.as_str() == "assets/generated/first.png"
        ));
        assert_eq!(result.media_items()[1].asset_type(), AssetType::Video);
    }

    #[test]
    fn generated_media_result_skips_unparsable_paths_and_empty_lists() {
        assert!(media_result(&[artifact("../escape.png", MediaType::Image)]).is_none());
        assert!(media_result(&[]).is_none());
    }

    #[test]
    fn generation_task_types_follow_the_requested_media_type() {
        assert_eq!(
            generation_task_type(MediaType::Image),
            TaskType::ImageGeneration
        );
        assert_eq!(
            generation_task_type(MediaType::Video),
            TaskType::VideoGeneration
        );
        assert_eq!(
            generation_task_type(MediaType::Audio),
            TaskType::AudioGeneration
        );
        assert_eq!(
            asset_type_for_media_type(MediaType::Image),
            AssetType::Image
        );
        assert_eq!(
            asset_type_for_media_type(MediaType::Video),
            AssetType::Video
        );
        assert_eq!(
            asset_type_for_media_type(MediaType::Audio),
            AssetType::Audio
        );
    }
}
