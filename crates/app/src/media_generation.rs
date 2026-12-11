use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent::ModelStream;
use chrono::{SecondsFormat, Utc};
use futures::future::BoxFuture;
use providers::{
    CheckpointAsset, CheckpointFile, GeneratedMedia, InlineAssetDelivery, MediaCheckpoint,
    MediaClient, MediaProviderConfig, MediaProviderPlugin, MediaSource, MediaType, MessageBlock,
    ProviderError, ProviderRegistry, ProviderTaskData, SubmissionStage, TaskCheckpointSink,
    TextEvent, TextRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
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
use crate::adapters::model_stream::AppModelStream;
use crate::adapters::task_checkpoint_sink::MediaTaskCheckpointSink;
use crate::project_history::{managed_files, mentions_path};
use crate::project_trash::{stored_trash_entries, trash_entry_path};
#[cfg(feature = "test-support")]
use crate::semantic_run::RunQuoteBinding;
use crate::semantic_run::{
    SemanticAttempt, SemanticFileBaseline, SemanticProviderIdentity, SemanticProviderRequest,
    SemanticReadToken, SemanticRunScope,
};
use crate::tasks::{TaskDescriptor, TaskRetryInput};
use crate::{
    AdoptSemanticTake, CandidateCost, CandidateTake, CandidateTakeId, CandidateTakePreview,
    LegacyMigrationAdoption, LegacyMigrationOutput, MediaRequest, ModelSelection, ProjectEpoch,
    ProjectId, ProjectPatch, ProjectTransaction, SymbolId, TransactionReceipt, TrashId,
    TrashReason,
};
use crate::{
    AppEvent, AppHandle, AssetType, CanvasId, GenerationOutput, GenerationRequest, NodeId,
    PlatformPorts, TaskHandle, TaskResult, TaskResultMedia, TaskSource, TaskState, TaskType,
    app_error,
};
#[cfg(feature = "test-support")]
use crate::{RunId, RunQuote, RunQuoteEntry, RunQuoteReason, RunQuoteState};
#[cfg(feature = "test-support")]
use providers::{Message, MessageRole};

const MEDIA_TASKS_V2_DIR: &str = "mediaTasks/v2";
const GENERATED_ASSETS_DIR: &str = "assets/generated";
const MEDIA_RECORD_VERSION: u32 = 2;
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LEGACY_OUTPUT_BYTES: u64 = 100 * 1024 * 1024;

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
    semantic_claims: HashSet<TaskId>,
    semantic_renames: HashMap<TaskId, (SymbolId, SymbolId)>,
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

pub(crate) async fn install_semantic_media_ports(
    ports: PlatformPorts,
    data_directory: &Path,
    settings: Option<&Map<String, Value>>,
) -> PlatformPorts {
    let mut ports = ports;
    if ports.semantic_media_facts().is_none() {
        match media::playback::native_facts_backend() {
            Ok(backend) => ports = ports.with_semantic_media_facts(backend),
            Err(error) => logging::warn!(
                error = ?error,
                "semantic media facts backend unavailable"
            ),
        }
    }
    if ports.semantic_clip_materializer().is_some() {
        return ports;
    }
    let staging_root = data_directory.join("semantic-media").join("clips");
    if let Err(error) = WorkspaceRoot::open_or_create(&staging_root).await {
        logging::warn!(
            error.code = %error.code(),
            "semantic clip staging root unavailable"
        );
        return ports;
    }
    let materializer = match configured_ffmpeg_path(settings) {
        Some(ffmpeg) => match ffprobe_path(&ffmpeg) {
            Some(ffprobe) => Some(media::clip::FfmpegClipMaterializer::new(
                ffmpeg,
                ffprobe,
                staging_root.clone(),
            )),
            None => {
                logging::warn!("configured ffprobe is unavailable");
                media::clip::FfmpegClipMaterializer::from_system_path(staging_root).ok()
            }
        },
        None => media::clip::FfmpegClipMaterializer::from_system_path(staging_root).ok(),
    };
    match materializer {
        Some(materializer) => ports.with_semantic_clip_materializer(Arc::new(materializer)),
        None => {
            logging::warn!("semantic clip materializer unavailable");
            ports
        }
    }
}

fn configured_ffmpeg_path(settings: Option<&Map<String, Value>>) -> Option<PathBuf> {
    let settings = settings?;
    let root = settings
        .get("settings")
        .and_then(Value::as_object)
        .unwrap_or(settings);
    let source = root
        .get("ffmpeg")
        .and_then(Value::as_object)
        .and_then(|ffmpeg| ffmpeg.get("source"))
        .and_then(Value::as_str)?;
    let path = PathBuf::from(source);
    path.is_file().then_some(path)
}

fn ffprobe_path(ffmpeg: &Path) -> Option<PathBuf> {
    let name = ffmpeg.file_name()?.to_str()?;
    let probe_name = name.replacen("ffmpeg", "ffprobe", 1);
    if probe_name != name {
        let sibling = ffmpeg.with_file_name(probe_name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    find_program("ffprobe")
}

fn find_program(name: &str) -> Option<PathBuf> {
    let executable = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(&executable))
        .find(|candidate| candidate.is_file())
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
            Some(settings) => {
                match crate::provider_settings::hydrate_media_settings(self, settings) {
                    Ok(hydrated) => Some(hydrated),
                    Err(error) => {
                        self.finish_task_execution(
                            &task_id,
                            execution_id,
                            TaskState::Failed(error.clone()),
                        );
                        return Err(error);
                    }
                }
            }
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
            Ok(client) => self.apply_media_download_policy(client),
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
            Some(settings) => {
                match crate::provider_settings::hydrate_media_settings(self, settings) {
                    Ok(hydrated) => Some(hydrated),
                    Err(error) => {
                        self.finish_task_execution(
                            &task_id,
                            execution_id,
                            TaskState::Failed(error.clone()),
                        );
                        return Err(error);
                    }
                }
            }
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
            Ok(client) => self.apply_media_download_policy(client),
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

const SEMANTIC_TASKS_DIRECTORY: &str = ".openflow/tasks";
const SEMANTIC_CANDIDATES_DIRECTORY: &str = ".openflow/tasks/candidates";
const SEMANTIC_OUTPUTS_DIRECTORY: &str = "media/outputs";
const SEMANTIC_AUXILIARY_FILE_LIMIT: u64 = 2 * 1024 * 1024;
const SEMANTIC_RECORD_VERSION: u32 = 1;
const SEMANTIC_RECORD_LIMIT: u64 = 4 * 1024 * 1024;
const SEMANTIC_TEXT_LIMIT: u64 = 32 * 1024 * 1024;
const SEMANTIC_CANDIDATE_RETENTION_DAYS: i64 = 7;
const SEMANTIC_EXCERPT_CHARACTERS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SemanticTaskState {
    Pending,
    Running,
    Ready,
    Adopted,
    Failed,
    Cancelled,
    ResultUnknown,
}

impl SemanticTaskState {
    fn is_terminal(self) -> bool {
        match self {
            Self::Pending | Self::Running => false,
            Self::Ready | Self::Adopted | Self::Failed | Self::Cancelled | Self::ResultUnknown => {
                true
            }
        }
    }

    fn exposes_candidates(self) -> bool {
        matches!(self, Self::Ready | Self::Adopted)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredProviderIdentity {
    provider_id: String,
    adapter_identity: String,
    connection_revision: String,
}

impl StoredProviderIdentity {
    fn from_identity(identity: &SemanticProviderIdentity) -> Self {
        Self {
            provider_id: identity.provider_id().to_owned(),
            adapter_identity: identity.adapter_identity().to_owned(),
            connection_revision: identity.connection_revision().to_owned(),
        }
    }

    fn matches(&self, identity: &SemanticProviderIdentity) -> bool {
        self.provider_id == identity.provider_id()
            && self.adapter_identity == identity.adapter_identity()
            && self.connection_revision == identity.connection_revision()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSemanticBaseline {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digest: Option<String>,
}

impl StoredSemanticBaseline {
    fn from_baseline(baseline: &SemanticFileBaseline) -> Self {
        Self {
            path: baseline.path().as_str().to_owned(),
            revision: baseline
                .revision()
                .map(|revision| revision.as_str().to_owned()),
            digest: baseline.digest().map(str::to_owned),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSemanticRequest {
    compiled_text: String,
    parameters: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSemanticCandidate {
    index: u32,
    path: String,
    #[serde(default)]
    mime_type: String,
    media_type: MediaType,
    size: u64,
    #[serde(default)]
    hash: String,
    created_at_milliseconds: i64,
    expires_at_milliseconds: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost_total: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost_price: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_characters: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_excerpt: Option<String>,
}

impl StoredSemanticCandidate {
    fn is_expired(&self, now_milliseconds: i64) -> bool {
        self.expires_at_milliseconds <= now_milliseconds
    }

    fn take(&self, record: &SemanticTaskRecord, project: &ProjectId) -> Option<CandidateTake> {
        let task = TaskId::parse(&record.task_id).ok()?;
        let node = SymbolId::parse(&record.node).ok()?;
        let id = CandidateTakeId::new(task, self.index);
        let preview = match (&self.text_path, self.text_characters, &self.text_excerpt) {
            (Some(_), Some(characters), Some(excerpt)) => {
                CandidateTakePreview::text(characters, excerpt.clone())
            }
            _ => CandidateTakePreview::media(self.media_type, self.mime_type.clone(), self.size),
        };
        let created_at_milliseconds = u64::try_from(self.created_at_milliseconds).unwrap_or(0);
        let mut take =
            CandidateTake::new(id, project.clone(), node, preview, created_at_milliseconds)
                .with_trash_expiry(self.expires_at_milliseconds);
        if let Some(cost_price) = &self.cost_price {
            take = take.with_cost(CandidateCost::new(self.cost_total, cost_price.clone()));
        }
        Some(take)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum StoredSemanticEngine {
    Media,
    Text,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSubmissionFence {
    granted_at_milliseconds: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SemanticTaskRecord {
    version: u32,
    project_id: String,
    task_id: String,
    run_id: String,
    node: String,
    fingerprint: String,
    provider: StoredProviderIdentity,
    model: String,
    engine: StoredSemanticEngine,
    request: StoredSemanticRequest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_digest: Option<String>,
    state: SemanticTaskState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    created_at_milliseconds: i64,
    updated_at_milliseconds: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fence: Option<StoredSubmissionFence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint: Option<MediaCheckpoint>,
    #[serde(default)]
    sources: Vec<StoredSemanticBaseline>,
    #[serde(default)]
    outputs: Vec<StoredSemanticBaseline>,
    #[serde(default)]
    candidates: Vec<StoredSemanticCandidate>,
}

#[derive(Clone, Debug)]
struct LoadedSemanticRecord {
    record: SemanticTaskRecord,
    revision: FileRevision,
    entry_key: WorkspaceEntryKey,
}

struct SemanticTaskStore {
    workspace: Workspace,
    project: ProjectId,
    epoch: ProjectEpoch,
    task_id: TaskId,
    runtime_id: u64,
    coordinator: Arc<MediaCoordinator>,
    path: WorkspacePath,
    inner: AsyncMutex<SemanticTaskStoreState>,
}

struct SemanticTaskStoreState {
    record: SemanticTaskRecord,
    revision: FileRevision,
    entry_key: WorkspaceEntryKey,
}

struct SemanticClaimGuard {
    coordinator: Arc<MediaCoordinator>,
    task_id: TaskId,
}

impl Drop for SemanticClaimGuard {
    fn drop(&mut self) {
        self.coordinator.release_semantic_claim(&self.task_id);
    }
}

fn now_milliseconds() -> i64 {
    now_microseconds() / 1000
}

fn semantic_candidate_expiry(created_at_milliseconds: i64) -> i64 {
    let seconds = SEMANTIC_CANDIDATE_RETENTION_DAYS.saturating_mul(24 * 60 * 60);
    created_at_milliseconds.saturating_add(seconds.saturating_mul(1000))
}

fn canonical_task_stem(task_id: &TaskId) -> Result<String, AppError> {
    let parsed =
        Uuid::parse_str(task_id.as_str()).map_err(|_| app_error("app.task_not_resumable"))?;
    let canonical = parsed.hyphenated().to_string().to_ascii_lowercase();
    if canonical != task_id.as_str() {
        return Err(app_error("app.task_not_resumable"));
    }
    Ok(canonical)
}

fn semantic_task_record_path(task_id: &TaskId) -> Result<WorkspacePath, AppError> {
    let stem = canonical_task_stem(task_id)?;
    WorkspacePath::parse(&format!("{SEMANTIC_TASKS_DIRECTORY}/{stem}.json")).map_err(AppError::from)
}

fn semantic_candidate_name(
    node: &str,
    task_id: &TaskId,
    index: u32,
    extension: &str,
) -> Result<String, AppError> {
    let stem = canonical_task_stem(task_id)?;
    Ok(format!("{node}-{stem}-{index}.{extension}"))
}

fn semantic_candidate_path(
    node: &str,
    task_id: &TaskId,
    index: u32,
    extension: &str,
) -> Result<WorkspacePath, AppError> {
    let name = semantic_candidate_name(node, task_id, index, extension)?;
    WorkspacePath::parse(&format!("{SEMANTIC_CANDIDATES_DIRECTORY}/{name}")).map_err(AppError::from)
}

fn semantic_text_candidate_path(node: &str, task_id: &TaskId) -> Result<WorkspacePath, AppError> {
    semantic_candidate_path(node, task_id, 0, "md")
}

fn semantic_output_path(
    node: &str,
    hash: &str,
    extension: &str,
) -> Result<WorkspacePath, AppError> {
    let prefix = hash.get(..12).unwrap_or(hash);
    WorkspacePath::parse(&format!(
        "{SEMANTIC_OUTPUTS_DIRECTORY}/{node}-{prefix}.{extension}"
    ))
    .map_err(AppError::from)
}

fn semantic_trash_file_path(id: &TrashId, file_name: &str) -> Result<WorkspacePath, AppError> {
    WorkspacePath::parse(&format!(".openflow/trash/files/{id}/{file_name}")).map_err(AppError::from)
}

async fn create_semantic_trash_directories(
    workspace: &Workspace,
    id: &TrashId,
) -> Result<(), AppError> {
    for path in [
        ".openflow/trash".to_owned(),
        ".openflow/trash/entries".to_owned(),
        ".openflow/trash/files".to_owned(),
        format!(".openflow/trash/files/{id}"),
    ] {
        workspace
            .create_directory(&WorkspacePath::parse(&path)?)
            .await?;
    }
    Ok(())
}

fn semantic_trash_id(path: &WorkspacePath) -> Option<TrashId> {
    let rest = path.as_str().strip_prefix(".openflow/trash/files/")?;
    let (id, file_name) = rest.split_once('/')?;
    if file_name.is_empty() || file_name.contains('/') {
        return None;
    }
    TrashId::parse(id).ok()
}

async fn read_semantic_record(
    workspace: &Workspace,
    project_id: &str,
    task_id: &TaskId,
) -> Result<Option<LoadedSemanticRecord>, AppError> {
    let path = semantic_task_record_path(task_id)?;
    let content = match workspace
        .read_limited(&path, SEMANTIC_RECORD_LIMIT, &CancellationToken::new())
        .await
    {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(WorkspaceError::FileTooLarge) => return Err(app_error("app.task_not_resumable")),
        Err(error) => return Err(error.into()),
    };
    let entry_key = content.entry_key().clone();
    let (bytes, revision) = content.into_parts();
    let mut record: SemanticTaskRecord =
        serde_json::from_slice(&bytes).map_err(|_| app_error("app.task_not_resumable"))?;
    reconcile_semantic_candidates(workspace, &mut record, &CancellationToken::new()).await?;
    validate_semantic_record(project_id, task_id, &record)?;
    Ok(Some(LoadedSemanticRecord {
        record,
        revision,
        entry_key,
    }))
}

async fn reconcile_semantic_candidates(
    workspace: &Workspace,
    record: &mut SemanticTaskRecord,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let mut stored_entries = None;
    for candidate in &mut record.candidates {
        if candidate.path.starts_with(".openflow/trash/files/") {
            continue;
        }
        let path = WorkspacePath::parse(&candidate.path)?;
        if workspace.stat(&path).await?.is_some() {
            continue;
        }
        if stored_entries.is_none() {
            stored_entries = Some(stored_trash_entries(workspace, cancel).await?);
        }
        let Some(entries) = stored_entries.as_ref() else {
            continue;
        };
        let Some(stored) = entries.iter().find(|stored| {
            stored.entry.original_path() == &path
                && stored.entry.blake3() == candidate.hash
                && stored.entry.size() == candidate.size
        }) else {
            continue;
        };
        let file_path = stored.entry.file_path()?;
        candidate.path = file_path.as_str().to_owned();
        if candidate.text_path.is_some() {
            candidate.text_path = Some(candidate.path.clone());
        }
        candidate.expires_at_milliseconds = stored.entry.expires_at().timestamp_millis();
    }
    Ok(())
}

fn validate_semantic_record(
    project_id: &str,
    task_id: &TaskId,
    record: &SemanticTaskRecord,
) -> Result<(), AppError> {
    if record.version != SEMANTIC_RECORD_VERSION {
        return Err(app_error("app.task_not_resumable"));
    }
    if record.project_id != project_id {
        return Err(app_error("app.task_not_resumable"));
    }
    let canonical = canonical_task_stem(task_id)?;
    if record.task_id != canonical {
        return Err(app_error("app.task_not_resumable"));
    }
    SymbolId::parse(&record.node).map_err(|_| app_error("app.task_not_resumable"))?;
    if record.run_id.is_empty() || record.fingerprint.is_empty() {
        return Err(app_error("app.task_not_resumable"));
    }
    if record.provider.provider_id.is_empty() || record.provider.adapter_identity.is_empty() {
        return Err(app_error("app.task_not_resumable"));
    }
    let mut indices = BTreeSet::new();
    for candidate in &record.candidates {
        if !indices.insert(candidate.index) {
            return Err(app_error("app.task_not_resumable"));
        }
        let extension = if candidate.text_path.is_some() {
            "md"
        } else {
            extension_for_mime(&candidate.mime_type)
        };
        let suffix = format!("-{canonical}-{}.{}", candidate.index, extension);
        let file_name = candidate
            .path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| app_error("app.task_not_resumable"))?;
        let Some(node_prefix) = file_name.strip_suffix(&suffix) else {
            return Err(app_error("app.task_not_resumable"));
        };
        SymbolId::parse(node_prefix).map_err(|_| app_error("app.task_not_resumable"))?;
        if candidate.path.starts_with(SEMANTIC_CANDIDATES_DIRECTORY) {
            let expected =
                WorkspacePath::parse(&format!("{SEMANTIC_CANDIDATES_DIRECTORY}/{file_name}"))?;
            if candidate.path != expected.as_str() {
                return Err(app_error("app.task_not_resumable"));
            }
        } else if candidate.path.starts_with(".openflow/trash/files/") {
            if semantic_trash_id(&WorkspacePath::parse(&candidate.path)?).is_none() {
                return Err(app_error("app.task_not_resumable"));
            }
        } else {
            return Err(app_error("app.task_not_resumable"));
        }
        if candidate.size == 0 || candidate.hash.len() != 64 {
            return Err(app_error("app.task_not_resumable"));
        }
        if let Some(text_path) = &candidate.text_path
            && text_path != &candidate.path
        {
            return Err(app_error("app.task_not_resumable"));
        }
    }
    Ok(())
}

async fn create_semantic_directory(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<(), WorkspaceError> {
    workspace.create_directory(path).await
}

async fn write_semantic_file(
    workspace: &Workspace,
    path: &WorkspacePath,
    bytes: &[u8],
    mode: WriteMode,
    options: WriteOptions,
) -> Result<(), WorkspaceError> {
    workspace
        .write_with_options(path, bytes, mode, options)
        .await?;
    Ok(())
}

fn rekey_task_record_node(record: &mut SemanticTaskRecord, from: &SymbolId, to: &SymbolId) {
    record.node = to.as_str().to_owned();
    for baseline in record.sources.iter_mut().chain(record.outputs.iter_mut()) {
        baseline.path = rekey_record_path(&baseline.path, from, to);
    }
}

fn rekey_record_path(path: &str, from: &SymbolId, to: &SymbolId) -> String {
    let (directory, file) = match path.rsplit_once('/') {
        Some((directory, file)) => (Some(directory), file),
        None => (None, path),
    };
    let (stem, extension) = match file.rsplit_once('.') {
        Some((stem, extension)) => (stem, Some(extension)),
        None => (file, None),
    };
    if stem != from.as_str() {
        return path.to_owned();
    }
    let file = match extension {
        Some(extension) => format!("{}.{}", to.as_str(), extension),
        None => to.as_str().to_owned(),
    };
    match directory {
        Some(directory) => format!("{directory}/{file}"),
        None => file,
    }
}

pub(crate) async fn rekey_generation_ownership(
    workspace: &Workspace,
    coordinator: &Arc<MediaCoordinator>,
    project: &ProjectId,
    from: &SymbolId,
    to: &SymbolId,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY)?;
    let _lane = coordinator.write_lock.lock().await;
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        if entry.entry_type() != EntryType::File {
            continue;
        }
        let path = entry.path();
        let Some(file_name) = path.as_str().rsplit('/').next() else {
            continue;
        };
        let Some(stem) = file_name.strip_suffix(".json") else {
            continue;
        };
        let Ok(task_id) = TaskId::parse(stem) else {
            continue;
        };
        let Some(mut loaded) = read_semantic_record(workspace, project.as_str(), &task_id).await?
        else {
            continue;
        };
        if loaded.record.node != from.as_str() {
            continue;
        }
        rekey_task_record_node(&mut loaded.record, from, to);
        loaded.record.updated_at_milliseconds = now_milliseconds();
        let encoded = serde_json::to_vec_pretty(&loaded.record)
            .map_err(|_| app_error("app.worker_failed"))?;
        write_semantic_file(
            workspace,
            path,
            &encoded,
            WriteMode::Overwrite {
                expected: Some(loaded.revision.clone()),
            },
            WriteOptions::default()
                .owner_only()
                .with_expected_entry(loaded.entry_key.clone())
                .with_cancel(cancel.clone()),
        )
        .await
        .map_err(|error| match error {
            WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
                app_error("project_model.revision_conflict")
            }
            error => error.into(),
        })?;
        coordinator.remember_semantic_rename(task_id, from.clone(), to.clone());
    }
    Ok(())
}

impl SemanticTaskStore {
    async fn create(
        workspace: Workspace,
        runtime_id: u64,
        coordinator: Arc<MediaCoordinator>,
        project: ProjectId,
        epoch: ProjectEpoch,
        task_id: TaskId,
        record: SemanticTaskRecord,
    ) -> Result<Arc<Self>, AppError> {
        let path = semantic_task_record_path(&task_id)?;
        let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY).map_err(AppError::from)?;
        let encoded =
            serde_json::to_vec_pretty(&record).map_err(|_| app_error("app.worker_failed"))?;
        let _write_guard = coordinator
            .begin_write(runtime_id)
            .map_err(AppError::from)?;
        let _lane = coordinator.write_lock.lock().await;
        create_semantic_directory(&workspace, &directory).await?;
        write_semantic_file(
            &workspace,
            &path,
            &encoded,
            WriteMode::CreateNew,
            WriteOptions::default().owner_only(),
        )
        .await?;
        let loaded = read_semantic_record(&workspace, &record.project_id, &task_id)
            .await?
            .ok_or_else(|| app_error("app.worker_failed"))?;
        drop(_lane);
        drop(_write_guard);
        Ok(Arc::new(Self {
            workspace,
            project,
            epoch,
            task_id,
            runtime_id,
            coordinator,
            path,
            inner: AsyncMutex::new(SemanticTaskStoreState {
                record: loaded.record,
                revision: loaded.revision,
                entry_key: loaded.entry_key,
            }),
        }))
    }

    async fn open_for_submission(
        workspace: Workspace,
        runtime_id: u64,
        coordinator: Arc<MediaCoordinator>,
        project: ProjectId,
        epoch: ProjectEpoch,
        task_id: TaskId,
        record: SemanticTaskRecord,
    ) -> Result<Arc<Self>, AppError> {
        match Self::create(
            workspace.clone(),
            runtime_id,
            Arc::clone(&coordinator),
            project.clone(),
            epoch.clone(),
            task_id.clone(),
            record.clone(),
        )
        .await
        {
            Ok(store) => Ok(store),
            Err(_) => {
                let loaded = {
                    let _lane = coordinator.write_lock.lock().await;
                    read_semantic_record(&workspace, &record.project_id, &task_id).await?
                }
                .ok_or_else(|| AppError::from(ProviderError::NotSubmitted))?;
                if loaded.record.node != record.node
                    || loaded.record.fingerprint != record.fingerprint
                    || loaded.record.provider != record.provider
                {
                    return Err(app_error("app.task_not_resumable"));
                }
                if !definitely_not_submitted(&loaded.record) {
                    return Err(ProviderError::ResultUnknown {
                        remote_id: loaded
                            .record
                            .checkpoint
                            .as_ref()
                            .and_then(|checkpoint| checkpoint.provider_data.as_ref())
                            .and_then(|data| data.remote_id.clone()),
                    }
                    .into());
                }
                let store = Self::restore(
                    workspace,
                    runtime_id,
                    coordinator,
                    project,
                    epoch,
                    task_id,
                    loaded,
                )?;
                store.reauthorize().await?;
                Ok(store)
            }
        }
    }

    async fn reauthorize(&self) -> Result<(), AppError> {
        let mut state = self.inner.lock().await;
        if !definitely_not_submitted(&state.record) {
            return Err(ProviderError::ResultUnknown {
                remote_id: state
                    .record
                    .checkpoint
                    .as_ref()
                    .and_then(|checkpoint| checkpoint.provider_data.as_ref())
                    .and_then(|data| data.remote_id.clone()),
            }
            .into());
        }
        state.record.state = SemanticTaskState::Pending;
        state.record.error_code = None;
        state.record.fence = Some(StoredSubmissionFence {
            granted_at_milliseconds: now_milliseconds(),
        });
        self.persist_locked(&mut state, &CancellationToken::new())
            .await
    }

    fn restore(
        workspace: Workspace,
        runtime_id: u64,
        coordinator: Arc<MediaCoordinator>,
        project: ProjectId,
        epoch: ProjectEpoch,
        task_id: TaskId,
        loaded: LoadedSemanticRecord,
    ) -> Result<Arc<Self>, AppError> {
        let path = semantic_task_record_path(&task_id)?;
        Ok(Arc::new(Self {
            workspace,
            project,
            epoch,
            task_id,
            runtime_id,
            coordinator,
            path,
            inner: AsyncMutex::new(SemanticTaskStoreState {
                record: loaded.record,
                revision: loaded.revision,
                entry_key: loaded.entry_key,
            }),
        }))
    }

    async fn persist_locked(
        &self,
        state: &mut SemanticTaskStoreState,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        state.record.updated_at_milliseconds = now_milliseconds();
        let _write_guard = self
            .coordinator
            .begin_write(self.runtime_id)
            .map_err(AppError::from)?;
        let _lane = self.coordinator.write_lock.lock().await;
        if let Some((from, to)) = self
            .coordinator
            .take_semantic_rename(&self.task_id, &state.record.node)
        {
            rekey_task_record_node(&mut state.record, &from, &to);
            let content = self
                .workspace
                .read(&self.path, cancel)
                .await
                .map_err(AppError::from)?;
            state.entry_key = content.entry_key().clone();
            let (_, revision) = content.into_parts();
            state.revision = revision;
        }
        let encoded =
            serde_json::to_vec_pretty(&state.record).map_err(|_| app_error("app.worker_failed"))?;
        write_semantic_file(
            &self.workspace,
            &self.path,
            &encoded,
            WriteMode::Overwrite {
                expected: Some(state.revision.clone()),
            },
            WriteOptions::default()
                .owner_only()
                .with_expected_entry(state.entry_key.clone())
                .with_cancel(cancel.clone()),
        )
        .await
        .map_err(|error| match error {
            WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
                app_error("project_model.revision_conflict")
            }
            error => error.into(),
        })?;
        let content = self
            .workspace
            .read(&self.path, cancel)
            .await
            .map_err(AppError::from)?;
        state.entry_key = content.entry_key().clone();
        let (_, revision) = content.into_parts();
        state.revision = revision;
        Ok(())
    }

    async fn save_checkpoint(
        &self,
        task_id: &TaskId,
        checkpoint: &MediaCheckpoint,
    ) -> Result<(), ProviderError> {
        if task_id != &self.task_id {
            return Err(checkpoint_write_failed());
        }
        let mut state = self.inner.lock().await;
        let merged = merge_semantic_checkpoint(state.record.checkpoint.as_ref(), checkpoint);
        state.record.checkpoint = Some(merged);
        if matches!(state.record.state, SemanticTaskState::Pending) {
            state.record.state = SemanticTaskState::Running;
        }
        self.persist_locked(&mut state, &CancellationToken::new())
            .await
            .map_err(|_| checkpoint_write_failed())
    }

    async fn stage_assets(
        &self,
        cancel: &CancellationToken,
        assets: &[GeneratedMedia],
    ) -> Result<(), ProviderError> {
        let mut state = self.inner.lock().await;
        let mut ordered: Vec<&GeneratedMedia> = assets.iter().collect();
        ordered.sort_by_key(|asset| asset.index);
        let created_at_milliseconds = now_milliseconds();
        let node = state.record.node.clone();
        let lane = self.coordinator.write_lock.lock().await;
        for asset in ordered {
            let index = u32::try_from(asset.index)
                .map_err(|_| ProviderError::bad_response("asset index"))?;
            let existing = state
                .record
                .candidates
                .iter()
                .find(|candidate| candidate.index == index)
                .cloned();
            let extension = extension_for_mime(&asset.mime_type);
            let path = semantic_candidate_path(&node, &self.task_id, index, extension)
                .map_err(|_| ProviderError::bad_response("asset path"))?;
            match &asset.source {
                MediaSource::Bytes(bytes) => {
                    if let Some(existing) = &existing {
                        let content = self
                            .workspace
                            .read(&path, cancel)
                            .await
                            .map_err(|_| checkpoint_write_failed())?;
                        let (stored, _) = content.into_parts();
                        if stored.len() as u64 == existing.size && stored == *bytes {
                            continue;
                        }
                        return Err(ProviderError::bad_response(
                            "candidate payload does not match its recorded identity",
                        ));
                    }
                    let directory = WorkspacePath::parse(SEMANTIC_CANDIDATES_DIRECTORY)
                        .map_err(|_| checkpoint_write_failed())?;
                    create_semantic_directory(&self.workspace, &directory)
                        .await
                        .map_err(|_| checkpoint_write_failed())?;
                    match write_semantic_file(
                        &self.workspace,
                        &path,
                        bytes,
                        WriteMode::CreateNew,
                        WriteOptions::default().owner_only(),
                    )
                    .await
                    {
                        Ok(_) => {}
                        Err(WorkspaceError::AlreadyExists | WorkspaceError::Conflict) => {
                            let content = self
                                .workspace
                                .read(&path, cancel)
                                .await
                                .map_err(|_| checkpoint_write_failed())?;
                            let (stored, _) = content.into_parts();
                            if stored != *bytes {
                                return Err(ProviderError::bad_response(
                                    "candidate path already holds different content",
                                ));
                            }
                        }
                        Err(_) => return Err(checkpoint_write_failed()),
                    }
                    let digest = self
                        .workspace
                        .digest_file(&path, cancel)
                        .await
                        .map_err(|_| checkpoint_write_failed())?;
                    state.record.candidates.push(StoredSemanticCandidate {
                        index,
                        path: path.as_str().to_owned(),
                        mime_type: asset.mime_type.clone(),
                        media_type: asset.kind,
                        size: digest.size(),
                        hash: digest.blake3().to_owned(),
                        created_at_milliseconds,
                        expires_at_milliseconds: semantic_candidate_expiry(created_at_milliseconds),
                        cost_total: None,
                        cost_price: None,
                        text_path: None,
                        text_characters: None,
                        text_excerpt: None,
                    });
                }
                MediaSource::Url(_) => {
                    if existing.is_none() {
                        return Err(ProviderError::bad_response(
                            "a remote candidate was not downloaded before delivery",
                        ));
                    }
                }
                _ => {
                    return Err(ProviderError::bad_response(
                        "candidate source is not supported",
                    ));
                }
            }
        }
        drop(lane);
        self.persist_locked(&mut state, cancel)
            .await
            .map_err(|_| checkpoint_write_failed())
    }

    async fn stage_text(
        &self,
        cancel: &CancellationToken,
        body: &str,
        cost: Option<CandidateCost>,
    ) -> Result<(), AppError> {
        let mut state = self.inner.lock().await;
        let path = semantic_text_candidate_path(&state.record.node, &self.task_id)?;
        let directory =
            WorkspacePath::parse(SEMANTIC_CANDIDATES_DIRECTORY).map_err(AppError::from)?;
        let lane = self.coordinator.write_lock.lock().await;
        create_semantic_directory(&self.workspace, &directory)
            .await
            .map_err(AppError::from)?;
        match write_semantic_file(
            &self.workspace,
            &path,
            body.as_bytes(),
            WriteMode::CreateNew,
            WriteOptions::default().owner_only(),
        )
        .await
        {
            Ok(_) => {}
            Err(WorkspaceError::AlreadyExists | WorkspaceError::Conflict) => {
                let content = self.workspace.read(&path, cancel).await?;
                let (stored, _) = content.into_parts();
                if stored != body.as_bytes() {
                    return Err(app_error("app.conflict"));
                }
            }
            Err(error) => return Err(error.into()),
        }
        let digest = self.workspace.digest_file(&path, cancel).await?;
        drop(lane);
        let characters = body.chars().count();
        let excerpt = body
            .chars()
            .take(SEMANTIC_EXCERPT_CHARACTERS)
            .collect::<String>();
        let created_at_milliseconds = now_milliseconds();
        let (cost_total, cost_price) = match cost {
            Some(cost) => (cost.total(), Some(cost.price().to_owned())),
            None => (None, None),
        };
        state.record.candidates = vec![StoredSemanticCandidate {
            index: 0,
            path: path.as_str().to_owned(),
            mime_type: "text/markdown".to_owned(),
            media_type: MediaType::Image,
            size: digest.size(),
            hash: digest.blake3().to_owned(),
            created_at_milliseconds,
            expires_at_milliseconds: semantic_candidate_expiry(created_at_milliseconds),
            cost_total,
            cost_price,
            text_path: Some(path.as_str().to_owned()),
            text_characters: Some(characters),
            text_excerpt: Some(excerpt),
        }];
        self.persist_locked(&mut state, cancel).await
    }

    async fn mark_ready(
        &self,
        handle: &AppHandle,
        cancel: &CancellationToken,
        cost: Option<CandidateCost>,
    ) -> Result<Vec<CandidateTake>, AppError> {
        {
            let mut state = self.inner.lock().await;
            if state.record.candidates.is_empty() {
                return Err(ProviderError::bad_response("provider returned no candidate").into());
            }
            if let Some(cost) = cost {
                for candidate in &mut state.record.candidates {
                    candidate.cost_total = cost.total();
                    candidate.cost_price = Some(cost.price().to_owned());
                }
            }
            state.record.state = SemanticTaskState::Ready;
            state.record.error_code = None;
            self.persist_locked(&mut state, cancel).await?;
        }
        if let Err(error) = self.trash_ready_candidates(handle, cancel).await {
            logging::warn!(
                error.code = %error.code(),
                "semantic candidate trash update failed"
            );
        }
        let (takes, node) = {
            let state = self.inner.lock().await;
            (
                stored_candidate_takes(&state.record, now_milliseconds(), &self.project),
                SymbolId::parse(&state.record.node).ok(),
            )
        };
        if let Some(node) = node {
            let version = handle
                .semantic_snapshot()
                .map(|snapshot| snapshot.version())
                .unwrap_or_default();
            let mut app_state = handle.state();
            app_state.emit(AppEvent::SemanticCandidatesChanged {
                project: self.project.clone(),
                epoch: self.epoch.session(),
                version,
                node,
                candidates: takes.clone(),
            });
        }
        Ok(takes)
    }

    async fn trash_ready_candidates(
        &self,
        handle: &AppHandle,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        let (node, task_id, candidates) = {
            let state = self.inner.lock().await;
            let candidates = state
                .record
                .candidates
                .iter()
                .filter(|candidate| candidate.path.starts_with(SEMANTIC_CANDIDATES_DIRECTORY))
                .map(|candidate| (candidate.index, candidate.path.clone()))
                .collect::<Vec<_>>();
            (
                state.record.node.clone(),
                state.record.task_id.clone(),
                candidates,
            )
        };
        if candidates.is_empty() {
            return Ok(());
        }
        let now = Utc::now();
        let removed_at = now.to_rfc3339_opts(SecondsFormat::Secs, true);
        let expires_at_milliseconds = semantic_candidate_expiry(now.timestamp_millis());
        let mut patches = Vec::new();
        let mut moved = Vec::new();
        for (index, path) in candidates {
            let path = WorkspacePath::parse(&path)?;
            let content = match self.workspace.read(&path, cancel).await {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            let (bytes, revision) = content.into_parts();
            let Some(file_name) = path
                .as_str()
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let trash = TrashId::new();
            create_semantic_trash_directories(&self.workspace, &trash).await?;
            let trash_file = semantic_trash_file_path(&trash, file_name)?;
            let record = SemanticTrashEntryRecord {
                version: 1,
                original_path: path.as_str(),
                blake3: blake3::hash(&bytes).to_hex().to_string(),
                size: bytes.len() as u64,
                reason: TrashReason::CandidateNotAdopted,
                removed_at: removed_at.clone(),
                symbol: Some(&node),
                candidate: Some(format!("{task_id}:{index}")),
            };
            let encoded =
                serde_json::to_vec_pretty(&record).map_err(|_| app_error("app.worker_failed"))?;
            patches.push(ProjectPatch::move_file(
                path.clone(),
                trash_file.clone(),
                revision,
            ));
            patches.push(ProjectPatch::write(
                trash_entry_path(&trash)?,
                encoded,
                None,
            ));
            moved.push((
                path.as_str().to_owned(),
                trash_file,
                expires_at_milliseconds,
            ));
        }
        if patches.is_empty() {
            return Ok(());
        }
        let transaction = ProjectTransaction::new(self.epoch.clone())
            .with_patches(patches)
            .without_undo();
        handle
            .commit_project_edit(transaction, cancel.clone())
            .await?;
        let mut state = self.inner.lock().await;
        for (old_path, trash_file, expires_at_milliseconds) in moved {
            for candidate in &mut state.record.candidates {
                if candidate.path == old_path {
                    candidate.path = trash_file.as_str().to_owned();
                    if candidate.text_path.is_some() {
                        candidate.text_path = Some(candidate.path.clone());
                    }
                    candidate.expires_at_milliseconds = expires_at_milliseconds;
                }
            }
        }
        self.persist_locked(&mut state, cancel).await
    }

    async fn mark_terminal(
        &self,
        cancel: &CancellationToken,
        terminal_state: SemanticTaskState,
        error_code: Option<&str>,
    ) -> Result<(), AppError> {
        let mut state = self.inner.lock().await;
        if state.record.state.is_terminal()
            && !matches!(state.record.state, SemanticTaskState::ResultUnknown)
        {
            return Ok(());
        }
        if matches!(terminal_state, SemanticTaskState::Ready) {
            return Err(app_error("app.worker_failed"));
        }
        state.record.state = terminal_state;
        state.record.error_code = error_code.map(str::to_owned);
        self.persist_locked(&mut state, cancel).await
    }

    async fn checkpoint(&self) -> Option<MediaCheckpoint> {
        self.inner.lock().await.record.checkpoint.clone()
    }

    async fn state(&self) -> SemanticTaskState {
        self.inner.lock().await.record.state
    }

    async fn candidates(&self) -> Vec<CandidateTake> {
        let state = self.inner.lock().await;
        stored_candidate_takes(&state.record, now_milliseconds(), &self.project)
    }
}

impl TaskCheckpointSink for SemanticTaskStore {
    fn save<'a>(
        &'a self,
        task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move { self.save_checkpoint(task_id, checkpoint).await })
    }
}

impl InlineAssetDelivery for SemanticTaskStore {
    fn stage<'a>(
        &'a self,
        task_id: &'a TaskId,
        assets: &'a [GeneratedMedia],
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            if task_id != &self.task_id {
                return Err(checkpoint_write_failed());
            }
            self.stage_assets(&CancellationToken::new(), assets).await
        })
    }
}

fn definitely_not_submitted(record: &SemanticTaskRecord) -> bool {
    matches!(
        record.state,
        SemanticTaskState::Failed | SemanticTaskState::Cancelled
    ) && record
        .checkpoint
        .as_ref()
        .is_none_or(|checkpoint| !checkpoint_has_acceptance(checkpoint.clone()))
}

fn submission_stage_rank(stage: SubmissionStage) -> u8 {
    match stage {
        SubmissionStage::Prepared => 0,
        SubmissionStage::Accepted => 1,
        SubmissionStage::ResultsAvailable => 2,
        _ => 3,
    }
}

fn merge_semantic_checkpoint(
    previous: Option<&MediaCheckpoint>,
    incoming: &MediaCheckpoint,
) -> MediaCheckpoint {
    let mut merged = merge_checkpoint(previous, incoming);
    let stage = match (previous.and_then(|previous| previous.stage), incoming.stage) {
        (Some(previous_stage), Some(incoming_stage)) => {
            if submission_stage_rank(previous_stage) >= submission_stage_rank(incoming_stage) {
                Some(previous_stage)
            } else {
                Some(incoming_stage)
            }
        }
        (Some(previous_stage), None) => Some(previous_stage),
        (None, incoming_stage) => incoming_stage,
    };
    merged.stage = stage;
    merged
}

fn stored_candidate_takes(
    record: &SemanticTaskRecord,
    now_milliseconds: i64,
    project: &ProjectId,
) -> Vec<CandidateTake> {
    record
        .candidates
        .iter()
        .filter(|candidate| !candidate.is_expired(now_milliseconds))
        .filter_map(|candidate| candidate.take(record, project))
        .collect()
}

fn record_project_id(scope: &SemanticRunScope) -> String {
    scope.epoch().project().as_str().to_owned()
}

fn record_provider_identity(request: &SemanticProviderRequest) -> SemanticProviderIdentity {
    match request {
        SemanticProviderRequest::Media { identity, .. } => identity.clone(),
        SemanticProviderRequest::Text { selection, .. } => SemanticProviderIdentity::new(
            selection.provider_id.clone(),
            selection.protocol.as_str(),
            selection.connection_revision.clone(),
        ),
    }
}

fn attempt_cost(attempt: &SemanticAttempt) -> Option<CandidateCost> {
    let entry = attempt
        .approved_quote()
        .entries()
        .iter()
        .find(|entry| entry.node() == attempt.node())?;
    let price = entry.quote().price()?;
    Some(CandidateCost::new(price.total_amount, price.price.clone()))
}

fn text_request_body(request: &TextRequest) -> String {
    let mut parts = Vec::new();
    if let Some(system) = &request.system {
        parts.push(system.clone());
    }
    for message in &request.messages {
        for block in &message.blocks {
            if let MessageBlock::Text(text) = block {
                parts.push(text.clone());
            }
        }
    }
    parts.join("\n\n")
}

fn media_request_parameters(request: &MediaRequest) -> Value {
    let selection = request.selection();
    let mut values = selection.other.clone();
    values.insert(
        "provider".to_owned(),
        Value::String(selection.provider_id.clone()),
    );
    values.insert("model".to_owned(), Value::String(selection.model.clone()));
    match request {
        MediaRequest::Image(image) => {
            if let Some(negative) = &image.negative_prompt {
                values.insert(
                    "negative-prompt".to_owned(),
                    Value::String(negative.clone()),
                );
            }
            if let Some(ratio) = &image.ratio {
                values.insert("aspect-ratio".to_owned(), Value::String(ratio.clone()));
            }
            if let Some(size) = &image.size {
                values.insert("resolution".to_owned(), Value::String(size.clone()));
            }
            if let Some(quality) = &image.quality {
                values.insert("quality".to_owned(), Value::String(quality.clone()));
            }
            if let Some(format) = &image.output_format {
                values.insert("output-format".to_owned(), Value::String(format.clone()));
            }
            if let Some(count) = image.n {
                values.insert("image-count".to_owned(), Value::from(count));
            }
        }
        MediaRequest::Video(video) => {
            if let Some(negative) = &video.negative_prompt {
                values.insert(
                    "negative-prompt".to_owned(),
                    Value::String(negative.clone()),
                );
            }
            if let Some(ratio) = &video.ratio {
                values.insert("aspect-ratio".to_owned(), Value::String(ratio.clone()));
            }
            if let Some(resolution) = &video.resolution {
                values.insert("resolution".to_owned(), Value::String(resolution.clone()));
            }
            if let Some(duration) = video.duration {
                values.insert("duration".to_owned(), Value::from(duration));
            }
            if let Some(frame_rate) = video.frame_rate {
                values.insert("fps".to_owned(), Value::from(frame_rate));
            }
            if let Some(generate_audio) = video.generate_audio {
                values.insert("generate-audio".to_owned(), Value::Bool(generate_audio));
            }
            if let Some(watermark) = video.watermark {
                values.insert("watermark".to_owned(), Value::Bool(watermark));
            }
        }
        MediaRequest::Audio(audio) => {
            if let Some(voice) = &audio.voice {
                values.insert("voice".to_owned(), Value::String(voice.clone()));
            }
            if let Some(speed) = audio.speed {
                values.insert("speed".to_owned(), Value::from(speed));
            }
            if let Some(volume) = audio.volume {
                values.insert("volume".to_owned(), Value::from(volume));
            }
            if let Some(pitch) = audio.pitch {
                values.insert("pitch".to_owned(), Value::from(pitch));
            }
            if let Some(emotion) = &audio.emotion {
                values.insert("emotion".to_owned(), Value::String(emotion.clone()));
            }
            if let Some(language) = &audio.language {
                values.insert("language".to_owned(), Value::String(language.clone()));
            }
            if let Some(format) = &audio.format {
                values.insert("format".to_owned(), Value::String(format.clone()));
            }
            if let Some(sample_rate) = audio.sample_rate {
                values.insert("sample-rate".to_owned(), Value::from(sample_rate));
            }
            if let Some(bitrate) = audio.bitrate_kbps {
                values.insert("bitrate-kbps".to_owned(), Value::from(bitrate));
            }
        }
        _ => {}
    }
    Value::Object(values)
}

fn stored_semantic_request(request: &SemanticProviderRequest) -> StoredSemanticRequest {
    match request {
        SemanticProviderRequest::Media { request, .. } => StoredSemanticRequest {
            compiled_text: request.prompt().to_owned(),
            parameters: media_request_parameters(request),
        },
        SemanticProviderRequest::Text { request, selection } => StoredSemanticRequest {
            compiled_text: text_request_body(request),
            parameters: json!({
                "provider": selection.provider_id,
                "model": selection.model_id,
                "thinking": request.thinking.as_str(),
                "max-output-tokens": request.max_output_tokens,
                "tools": request.tools.len(),
            }),
        },
    }
}

fn semantic_record(
    scope: &SemanticRunScope,
    attempt: &SemanticAttempt,
    request: &SemanticProviderRequest,
    identity: &SemanticProviderIdentity,
    model: String,
    engine: StoredSemanticEngine,
) -> SemanticTaskRecord {
    let now = now_milliseconds();
    SemanticTaskRecord {
        version: SEMANTIC_RECORD_VERSION,
        project_id: record_project_id(scope),
        task_id: attempt.attempt_id().as_str().to_owned(),
        run_id: attempt.run_id().as_str().to_owned(),
        node: attempt.node().as_str().to_owned(),
        fingerprint: attempt.fingerprint().to_owned(),
        provider: StoredProviderIdentity::from_identity(identity),
        model,
        engine,
        request: stored_semantic_request(request),
        source_digest: attempt.source_baselines().first().and_then(|baseline| {
            baseline.digest().map(str::to_owned).or_else(|| {
                baseline
                    .revision()
                    .map(|revision| revision.as_str().to_owned())
            })
        }),
        state: SemanticTaskState::Pending,
        error_code: None,
        created_at_milliseconds: now,
        updated_at_milliseconds: now,
        fence: Some(StoredSubmissionFence {
            granted_at_milliseconds: now,
        }),
        checkpoint: None,
        sources: attempt
            .source_baselines()
            .iter()
            .map(StoredSemanticBaseline::from_baseline)
            .collect(),
        outputs: attempt
            .output_baselines()
            .iter()
            .map(StoredSemanticBaseline::from_baseline)
            .collect(),
        candidates: Vec::new(),
    }
}

async fn compare_baselines(
    workspace: &Workspace,
    baselines: &[StoredSemanticBaseline],
    cancel: &CancellationToken,
) -> Result<bool, AppError> {
    for baseline in baselines {
        let path = WorkspacePath::parse(&baseline.path)?;
        let revision = match workspace
            .read_limited(&path, SEMANTIC_TEXT_LIMIT, cancel)
            .await
        {
            Ok(content) => {
                let (_, revision) = content.into_parts();
                Some(revision)
            }
            Err(WorkspaceError::NotFound) => None,
            Err(WorkspaceError::FileTooLarge) => Some(FileRevision::from_bytes(b"too-large")),
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => return Err(error.into()),
        };
        let actual = revision.map(|revision| revision.as_str().to_owned());
        if baseline.revision != actual {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Serialize)]
struct SemanticOutputRecord<'a> {
    version: u32,
    node: &'a str,
    src: &'a str,
}

fn output_record_bytes(node: &str, source: &str) -> Result<Vec<u8>, AppError> {
    let mut bytes = serde_json::to_vec_pretty(&SemanticOutputRecord {
        version: 2,
        node,
        src: source,
    })
    .map_err(|_| app_error("app.worker_failed"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

async fn read_output_source(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<(String, String, FileRevision)>, AppError> {
    let content = match workspace
        .read_limited(path, SEMANTIC_RECORD_LIMIT, cancel)
        .await
    {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(error) => return Err(error.into()),
    };
    let (bytes, revision) = content.into_parts();
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    let source = value.get("src").and_then(Value::as_str);
    let owner = value.get("node").and_then(Value::as_str);
    match (source, owner) {
        (Some(source), Some(owner)) => Ok(Some((source.to_owned(), owner.to_owned(), revision))),
        (Some(_), None) | (None, Some(_)) | (None, None) => Ok(None),
    }
}

async fn output_owner_conflict(
    workspace: &Workspace,
    node: &str,
    source: &str,
    cancel: &CancellationToken,
) -> Result<bool, AppError> {
    let directory = WorkspacePath::parse("results")?;
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        if entry.entry_type() != EntryType::File {
            continue;
        }
        let path = entry.path();
        if !path.as_str().ends_with(".json") {
            continue;
        }
        let Some((other_source, other_node, _)) =
            read_output_source(workspace, path, cancel).await?
        else {
            continue;
        };
        if other_source != source {
            continue;
        }
        let Some(file_name) = path.as_str().rsplit('/').next() else {
            continue;
        };
        let Some(owner) = file_name.strip_suffix(".json") else {
            continue;
        };
        if owner != other_node || owner != node {
            return Ok(true);
        }
    }
    Ok(false)
}

impl MediaCoordinator {
    fn remember_semantic_rename(&self, task_id: TaskId, from: SymbolId, to: SymbolId) {
        let mut state = self.lock_state();
        state
            .semantic_renames
            .entry(task_id)
            .and_modify(|(_, latest)| *latest = to.clone())
            .or_insert((from, to));
    }

    fn take_semantic_rename(&self, task_id: &TaskId, node: &str) -> Option<(SymbolId, SymbolId)> {
        let mut state = self.lock_state();
        let (from, to) = state.semantic_renames.get(task_id)?.clone();
        state.semantic_renames.remove(task_id);
        if node == from.as_str() {
            Some((from, to))
        } else {
            None
        }
    }

    fn claim_semantic_attempt(self: &Arc<Self>, task_id: &TaskId) -> Option<SemanticClaimGuard> {
        let mut state = self.lock_state();
        if !state.semantic_claims.insert(task_id.clone()) {
            return None;
        }
        Some(SemanticClaimGuard {
            coordinator: Arc::clone(self),
            task_id: task_id.clone(),
        })
    }

    fn release_semantic_claim(&self, task_id: &TaskId) {
        self.lock_state().semantic_claims.remove(task_id);
    }
}

impl AppHandle {
    pub(crate) fn apply_media_download_policy(&self, client: MediaClient) -> MediaClient {
        if self.0.media_loopback_downloads {
            client.with_loopback_downloads_for_tests()
        } else {
            client
        }
    }

    fn live_semantic_media_identity(
        &self,
        model_id: &str,
    ) -> Result<SemanticProviderIdentity, AppError> {
        let provider = self
            .0
            .ports
            .semantic_media_provider()
            .cloned()
            .ok_or_else(|| app_error("providers.model_unavailable"))?;
        let descriptor = provider.descriptor();
        let connection_revision = match provider.parameter_schema(model_id) {
            Some(schema) => {
                crate::platform_entry::provider_connection_revision(&descriptor, &schema)
            }
            None => format!("test-{}", provider.adapter_identity()),
        };
        Ok(SemanticProviderIdentity::new(
            descriptor.id,
            provider.adapter_identity().to_owned(),
            connection_revision,
        ))
    }

    fn semantic_media_registry(
        &self,
        identity: &SemanticProviderIdentity,
    ) -> Result<ProviderRegistry, AppError> {
        let provider = self
            .0
            .ports
            .semantic_media_provider()
            .cloned()
            .ok_or_else(|| app_error("providers.model_unavailable"))?;
        if provider.descriptor().id != identity.provider_id()
            || provider.adapter_identity() != identity.adapter_identity()
        {
            return Err(app_error("providers.model_unavailable"));
        }
        let mut registry = ProviderRegistry::new();
        let config =
            MediaProviderConfig::new(identity.provider_id(), identity.connection_revision());
        registry
            .register_plugin(config, provider)
            .map_err(AppError::from)?;
        Ok(registry)
    }

    fn semantic_media_client_from_registry(
        &self,
        registry: ProviderRegistry,
        store: &Arc<SemanticTaskStore>,
    ) -> Result<MediaClient, AppError> {
        let sink: Arc<dyn TaskCheckpointSink> = Arc::clone(store) as Arc<dyn TaskCheckpointSink>;
        let delivery: Arc<dyn InlineAssetDelivery> =
            Arc::clone(store) as Arc<dyn InlineAssetDelivery>;
        let client = MediaClient::new(registry, sink).map_err(AppError::from)?;
        Ok(self
            .apply_media_download_policy(client)
            .with_inline_asset_delivery(delivery))
    }

    async fn semantic_media_client(
        &self,
        identity: &SemanticProviderIdentity,
        store: &Arc<SemanticTaskStore>,
    ) -> Result<MediaClient, AppError> {
        let registry = self.semantic_media_registry(identity)?;
        self.semantic_media_client_from_registry(registry, store)
    }

    async fn execute_semantic_text(
        &self,
        scope: &SemanticRunScope,
        attempt: &SemanticAttempt,
        request: TextRequest,
        selection: ModelSelection,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        if attempt.node().as_str().is_empty() {
            return Err(app_error("app.task_not_resumable"));
        }
        let identity = SemanticProviderIdentity::new(
            selection.provider_id.clone(),
            selection.protocol.as_str(),
            selection.connection_revision.clone(),
        );
        let model_stream = AppModelStream::new(Arc::downgrade(&self.0));
        let record = semantic_record(
            scope,
            attempt,
            &SemanticProviderRequest::Text {
                request: request.clone(),
                selection: selection.clone(),
            },
            &identity,
            selection.model_id.clone(),
            StoredSemanticEngine::Text,
        );
        let store = SemanticTaskStore::open_for_submission(
            scope.workspace().clone(),
            scope.runtime_id(),
            Arc::clone(&self.0.media),
            scope.epoch().project().clone(),
            scope.epoch().clone(),
            attempt.attempt_id().clone(),
            record,
        )
        .await
        .map_err(|error| match error.code().as_str() {
            "providers.result_unknown" | "app.task_not_resumable" => error,
            _ => AppError::from(ProviderError::NotSubmitted),
        })?;
        let mut stream = match model_stream
            .stream(selection, request, cancel.clone())
            .await
        {
            Ok(stream) => stream,
            Err(error) => {
                let local = error.is_local();
                let app_error: AppError = error.into();
                let state = if local {
                    SemanticTaskState::Failed
                } else {
                    SemanticTaskState::ResultUnknown
                };
                store
                    .mark_terminal(
                        &CancellationToken::new(),
                        state,
                        Some(app_error.code().as_str()),
                    )
                    .await?;
                return Err(app_error);
            }
        };
        let mut body = String::new();
        let cost = attempt_cost(attempt);
        loop {
            let next = poll_fn(|context| stream.as_mut().poll_next(context)).await;
            let Some(event) = next else {
                let unknown: AppError = ProviderError::ResultUnknown { remote_id: None }.into();
                if let Err(error) = store
                    .mark_terminal(
                        &CancellationToken::new(),
                        SemanticTaskState::ResultUnknown,
                        Some(unknown.code().as_str()),
                    )
                    .await
                {
                    logging::warn!(
                        error.code = %error.code(),
                        "semantic task terminal record update failed"
                    );
                }
                return Err(unknown);
            };
            match event {
                Ok(TextEvent::TextDelta { text, .. }) => body.push_str(&text),
                Ok(TextEvent::Finished { .. }) => {
                    store.stage_text(&cancel, &body, cost).await?;
                    return store.mark_ready(self, &cancel, None).await;
                }
                Ok(
                    TextEvent::ThinkingDelta { .. }
                    | TextEvent::ReasoningReplay { .. }
                    | TextEvent::ToolCallStarted { .. }
                    | TextEvent::ToolCallArguments { .. }
                    | TextEvent::ToolCallFinished { .. }
                    | TextEvent::Usage(_),
                ) => {}
                Ok(_) => {}
                Err(error) => {
                    let ambiguous = !error.is_local();
                    let app_error: AppError = error.into();
                    let state = if ambiguous {
                        SemanticTaskState::ResultUnknown
                    } else {
                        SemanticTaskState::Failed
                    };
                    store
                        .mark_terminal(
                            &CancellationToken::new(),
                            state,
                            Some(app_error.code().as_str()),
                        )
                        .await?;
                    return Err(app_error);
                }
            }
        }
    }

    async fn execute_semantic_media(
        &self,
        scope: &SemanticRunScope,
        attempt: &SemanticAttempt,
        request: MediaRequest,
        identity: SemanticProviderIdentity,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let registry = self.semantic_media_registry(&identity)?;
        let record = semantic_record(
            scope,
            attempt,
            &SemanticProviderRequest::Media {
                request: request.clone(),
                identity: identity.clone(),
            },
            &identity,
            request.selection().model.clone(),
            StoredSemanticEngine::Media,
        );
        let store = SemanticTaskStore::open_for_submission(
            scope.workspace().clone(),
            scope.runtime_id(),
            Arc::clone(&self.0.media),
            scope.epoch().project().clone(),
            scope.epoch().clone(),
            attempt.attempt_id().clone(),
            record,
        )
        .await
        .map_err(|error| match error.code().as_str() {
            "providers.result_unknown" | "app.task_not_resumable" => error,
            _ => AppError::from(ProviderError::NotSubmitted),
        })?;
        let client = self.semantic_media_client_from_registry(registry, &store)?;
        let cost = attempt_cost(attempt);
        let mut stream = client.generate(attempt.attempt_id().clone(), request, cancel.clone());
        self.consume_semantic_media_stream(store, &cancel, cost, |context| {
            stream.as_mut().poll_next(context)
        })
        .await
    }

    async fn resume_semantic_media(
        &self,
        scope: &SemanticRunScope,
        task_id: TaskId,
        loaded: LoadedSemanticRecord,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let store = SemanticTaskStore::restore(
            scope.workspace().clone(),
            scope.runtime_id(),
            Arc::clone(&self.0.media),
            scope.epoch().project().clone(),
            scope.epoch().clone(),
            task_id.clone(),
            loaded,
        )?;
        let state = store.state().await;
        if state.exposes_candidates() {
            return Ok(store.candidates().await);
        }
        let checkpoint = store.checkpoint().await;
        let accepted = checkpoint.as_ref().is_some_and(|checkpoint| {
            checkpoint_has_acceptance(checkpoint.clone()) || !checkpoint.assets.is_empty()
        });
        if !accepted {
            let unknown: AppError = ProviderError::ResultUnknown { remote_id: None }.into();
            if let Err(error) = store
                .mark_terminal(
                    &CancellationToken::new(),
                    SemanticTaskState::ResultUnknown,
                    Some(unknown.code().as_str()),
                )
                .await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "semantic task terminal record update failed"
                );
            }
            return Err(unknown);
        }
        let Some(checkpoint) = checkpoint else {
            return Err(app_error("app.task_not_resumable"));
        };
        let (stored_provider, model_id) = {
            let guard = store.inner.lock().await;
            (guard.record.provider.clone(), guard.record.model.clone())
        };
        let verified_identity = self
            .live_semantic_media_identity(&model_id)
            .and_then(|identity| {
                let revision_matches = !checkpoint.connection_revision.is_empty()
                    && checkpoint.connection_revision == identity.connection_revision()
                    && stored_provider.matches(&identity);
                let adapter_matches = !checkpoint.adapter_identity.is_empty()
                    && checkpoint.adapter_identity == identity.adapter_identity();
                if !revision_matches || !adapter_matches {
                    return Err(app_error("providers.model_unavailable"));
                }
                Ok(identity)
            });
        let client = match verified_identity {
            Ok(identity) => self.semantic_media_client(&identity, &store).await,
            Err(error) => Err(error),
        };
        let client = match client {
            Ok(client) => client,
            Err(error) => {
                let unknown: AppError = ProviderError::ResultUnknown {
                    remote_id: checkpoint
                        .provider_data
                        .as_ref()
                        .and_then(|data| data.remote_id.clone()),
                }
                .into();
                if let Err(error) = store
                    .mark_terminal(
                        &CancellationToken::new(),
                        SemanticTaskState::ResultUnknown,
                        Some(unknown.code().as_str()),
                    )
                    .await
                {
                    logging::warn!(
                        error.code = %error.code(),
                        "semantic task terminal record update failed"
                    );
                }
                logging::warn!(
                    error.code = %error.code(),
                    "semantic media resume refused remote query"
                );
                return Err(unknown);
            }
        };
        let verified = store
            .inner
            .lock()
            .await
            .record
            .candidates
            .iter()
            .filter_map(|candidate| usize::try_from(candidate.index).ok())
            .collect::<BTreeSet<_>>();
        let cost = None;
        let mut stream = client.resume(task_id, checkpoint, verified, cancel.clone());
        self.consume_semantic_media_stream(store, &cancel, cost, |context| {
            stream.as_mut().poll_next(context)
        })
        .await
    }

    async fn consume_semantic_media_stream(
        &self,
        store: Arc<SemanticTaskStore>,
        cancel: &CancellationToken,
        cost: Option<CandidateCost>,
        mut poll_next: impl FnMut(
            &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<TaskEvent<Vec<GeneratedMedia>>>>,
    ) -> Result<Vec<CandidateTake>, AppError> {
        while let Some(event) = poll_fn(&mut poll_next).await {
            match event {
                TaskEvent::Started { .. } | TaskEvent::Progress(_) => {}
                TaskEvent::Succeeded { output, .. } => {
                    store
                        .stage_assets(cancel, &output)
                        .await
                        .map_err(AppError::from)?;
                    return store.mark_ready(self, cancel, cost).await;
                }
                TaskEvent::ResultUnknown { error, .. } => {
                    store
                        .mark_terminal(
                            &CancellationToken::new(),
                            SemanticTaskState::ResultUnknown,
                            Some(error.code().as_str()),
                        )
                        .await?;
                    return Err(error);
                }
                TaskEvent::Failed { error, .. } => {
                    let checkpoint = store.checkpoint().await;
                    let had_acceptance = checkpoint
                        .as_ref()
                        .is_some_and(|checkpoint| checkpoint_has_acceptance(checkpoint.clone()));
                    if had_acceptance && is_ambiguous_after_accept(&error) {
                        let unknown: AppError = ProviderError::ResultUnknown {
                            remote_id: checkpoint.and_then(|checkpoint| {
                                checkpoint.provider_data.and_then(|data| data.remote_id)
                            }),
                        }
                        .into();
                        store
                            .mark_terminal(
                                &CancellationToken::new(),
                                SemanticTaskState::ResultUnknown,
                                Some(unknown.code().as_str()),
                            )
                            .await?;
                        return Err(unknown);
                    }
                    let state = if had_acceptance {
                        SemanticTaskState::ResultUnknown
                    } else {
                        SemanticTaskState::Failed
                    };
                    let returned = if matches!(state, SemanticTaskState::Failed) {
                        error.clone()
                    } else {
                        AppError::from(ProviderError::ResultUnknown { remote_id: None })
                    };
                    store
                        .mark_terminal(
                            &CancellationToken::new(),
                            state,
                            Some(returned.code().as_str()),
                        )
                        .await?;
                    return Err(returned);
                }
                TaskEvent::Cancelled { .. } => {
                    let checkpoint = store.checkpoint().await;
                    let had_acceptance = checkpoint
                        .as_ref()
                        .is_some_and(|checkpoint| checkpoint_has_acceptance(checkpoint.clone()));
                    if had_acceptance {
                        let unknown: AppError =
                            ProviderError::ResultUnknown { remote_id: None }.into();
                        store
                            .mark_terminal(
                                &CancellationToken::new(),
                                SemanticTaskState::ResultUnknown,
                                Some(unknown.code().as_str()),
                            )
                            .await?;
                        return Err(unknown);
                    }
                    store
                        .mark_terminal(
                            &CancellationToken::new(),
                            SemanticTaskState::Cancelled,
                            Some("app.cancelled"),
                        )
                        .await?;
                    return Err(app_error("app.cancelled"));
                }
                TaskEvent::Interrupted { error, .. } => {
                    let unknown: AppError = error.unwrap_or_else(|| {
                        AppError::from(ProviderError::ResultUnknown { remote_id: None })
                    });
                    store
                        .mark_terminal(
                            &CancellationToken::new(),
                            SemanticTaskState::ResultUnknown,
                            Some(unknown.code().as_str()),
                        )
                        .await?;
                    return Err(unknown);
                }
                _ => {}
            }
        }
        let unknown: AppError = ProviderError::ResultUnknown { remote_id: None }.into();
        store
            .mark_terminal(
                &CancellationToken::new(),
                SemanticTaskState::ResultUnknown,
                Some(unknown.code().as_str()),
            )
            .await?;
        Err(unknown)
    }
}
impl AppHandle {
    pub(crate) async fn execute_semantic_generation(
        &self,
        scope: &SemanticRunScope,
        attempt: SemanticAttempt,
        request: SemanticProviderRequest,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let Some(_claim) = self.0.media.claim_semantic_attempt(attempt.attempt_id()) else {
            return Err(app_error("app.task_already_running"));
        };
        let project_id = scope.epoch().project().as_str().to_owned();
        let task_id = attempt.attempt_id().clone();
        let identity = record_provider_identity(&request);
        let existing = {
            let _lane = self.0.media.write_lock.lock().await;
            read_semantic_record(scope.workspace(), &project_id, &task_id)
                .await
                .map_err(|error| {
                    if matches!(
                        error.code().as_str(),
                        "app.task_not_resumable" | "workspace.unsupported_entry"
                    ) {
                        AppError::from(ProviderError::NotSubmitted)
                    } else {
                        error
                    }
                })?
        };
        if let Some(existing) = existing {
            if existing.record.node != attempt.node().as_str()
                || existing.record.fingerprint != attempt.fingerprint()
                || !existing.record.provider.matches(&identity)
            {
                return Err(app_error("app.task_not_resumable"));
            }
            if existing.record.state.exposes_candidates() {
                let project = scope.epoch().project().clone();
                return Ok(stored_candidate_takes(
                    &existing.record,
                    now_milliseconds(),
                    &project,
                ));
            }
            if !definitely_not_submitted(&existing.record) {
                let remote_id = existing
                    .record
                    .checkpoint
                    .as_ref()
                    .and_then(|checkpoint| checkpoint.provider_data.as_ref())
                    .and_then(|data| data.remote_id.clone());
                let unknown: AppError = ProviderError::ResultUnknown { remote_id }.into();
                if matches!(
                    existing.record.state,
                    SemanticTaskState::Pending | SemanticTaskState::Running
                ) {
                    let store = SemanticTaskStore::restore(
                        scope.workspace().clone(),
                        scope.runtime_id(),
                        Arc::clone(&self.0.media),
                        scope.epoch().project().clone(),
                        scope.epoch().clone(),
                        task_id,
                        existing,
                    )?;
                    store
                        .mark_terminal(
                            &CancellationToken::new(),
                            SemanticTaskState::ResultUnknown,
                            Some(unknown.code().as_str()),
                        )
                        .await?;
                }
                return Err(unknown);
            }
        }
        match request {
            SemanticProviderRequest::Media { request, identity } => {
                self.execute_semantic_media(scope, &attempt, request, identity, cancel)
                    .await
            }
            SemanticProviderRequest::Text { request, selection } => {
                self.execute_semantic_text(scope, &attempt, request, selection, cancel)
                    .await
            }
        }
    }

    pub(crate) async fn semantic_candidate_takes_inner(
        &self,
        node: SymbolId,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let project = semantic.manifest().id().clone();
        let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY)?;
        let _lane = self.0.media.write_lock.lock().await;
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut takes = Vec::new();
        for entry in entries {
            if entry.entry_type() != EntryType::File {
                continue;
            }
            let path = entry.path();
            let Some(file_name) = path.as_str().rsplit('/').next() else {
                continue;
            };
            let Some(stem) = file_name.strip_suffix(".json") else {
                continue;
            };
            let Ok(task_id) = TaskId::parse(stem) else {
                continue;
            };
            let Ok(Some(loaded)) =
                read_semantic_record(&workspace, project.as_str(), &task_id).await
            else {
                continue;
            };
            if loaded.record.node != node.as_str() || !loaded.record.state.exposes_candidates() {
                continue;
            }
            takes.extend(stored_candidate_takes(
                &loaded.record,
                now_milliseconds(),
                &project,
            ));
        }
        takes.sort_by(|left, right| {
            left.created_at_milliseconds()
                .cmp(&right.created_at_milliseconds())
                .then_with(|| left.id().to_string().cmp(&right.id().to_string()))
        });
        Ok(takes)
    }

    pub(crate) async fn resume_semantic_generation_inner(
        &self,
        task: TaskId,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let runtime_id = {
            let state = self.state();
            state.available()?;
            state.project()?.id
        };
        let (workspace, semantic) = self.semantic_workspace()?;
        let project = semantic.manifest().id().clone();
        let loaded = {
            let _lane = self.0.media.write_lock.lock().await;
            read_semantic_record(&workspace, project.as_str(), &task).await?
        };
        let Some(loaded) = loaded else {
            return Err(app_error("app.task_not_resumable"));
        };
        let project_id = semantic.snapshot().project_id().to_owned();
        let scope = SemanticRunScope::new(
            semantic.epoch().clone(),
            runtime_id,
            workspace,
            SemanticReadToken::new(semantic.snapshot().version(), semantic.watch_generation()),
            semantic.snapshot(),
        );
        if loaded.record.project_id != project_id {
            return Err(app_error("app.task_not_resumable"));
        }
        if loaded.record.state.exposes_candidates() {
            return Ok(stored_candidate_takes(
                &loaded.record,
                now_milliseconds(),
                &project,
            ));
        }
        let Some(_claim) = self.0.media.claim_semantic_attempt(&task) else {
            return Err(app_error("app.task_already_running"));
        };
        if matches!(loaded.record.engine, StoredSemanticEngine::Text) {
            let unknown: AppError = ProviderError::ResultUnknown { remote_id: None }.into();
            let store = SemanticTaskStore::restore(
                scope.workspace().clone(),
                scope.runtime_id(),
                Arc::clone(&self.0.media),
                scope.epoch().project().clone(),
                scope.epoch().clone(),
                task,
                loaded,
            )?;
            store
                .mark_terminal(
                    &CancellationToken::new(),
                    SemanticTaskState::ResultUnknown,
                    Some(unknown.code().as_str()),
                )
                .await?;
            return Err(unknown);
        }
        self.resume_semantic_media(&scope, task, loaded, cancel)
            .await
    }

    pub(crate) async fn adopt_semantic_take_inner(
        &self,
        request: AdoptSemanticTake,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let runtime_id = {
            let state = self.state();
            state.available()?;
            state.project()?.id
        };
        let (workspace, semantic) = self.semantic_workspace()?;
        if request.epoch().project() != semantic.epoch().project()
            || request.epoch().session() != semantic.epoch().session()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        let project = semantic.manifest().id().clone();
        let task_id = request.take().task().clone();
        let loaded = {
            let _lane = self.0.media.write_lock.lock().await;
            read_semantic_record(&workspace, project.as_str(), &task_id).await?
        };
        let Some(loaded) = loaded else {
            return Err(app_error("app.task_not_resumable"));
        };
        if loaded.record.node != request.node().as_str() {
            return Err(app_error("app.task_not_resumable"));
        }
        if !loaded.record.state.exposes_candidates() {
            return Err(app_error("app.task_not_resumable"));
        }
        let index = request.take().output_index();
        let candidate = loaded
            .record
            .candidates
            .iter()
            .find(|candidate| candidate.index == index)
            .cloned()
            .ok_or_else(|| app_error("project_model.media_purged"))?;
        if candidate.is_expired(now_milliseconds()) {
            return Err(app_error("project_model.media_purged"));
        }
        let snapshot = semantic.snapshot();
        if snapshot.version() != request.expected_snapshot_version() {
            return Err(app_error("project_model.stale_plan"));
        }
        let stale_confirmed = match request.stale_confirmation() {
            Some(confirmed) => {
                if confirmed != request.expected_snapshot_version() {
                    return Err(app_error("project_model.stale_plan"));
                }
                true
            }
            None => false,
        };
        if !stale_confirmed {
            if !compare_baselines(&workspace, &loaded.record.sources, &cancel).await? {
                return Err(app_error("project_model.stale_plan"));
            }
            if !compare_baselines(&workspace, &loaded.record.outputs, &cancel).await? {
                return Err(app_error("project_model.stale_plan"));
            }
        }
        let row = snapshot
            .row(request.node().as_str())
            .ok_or_else(|| app_error("app.not_found"))?;
        if row.generation_kind().is_none() {
            return Err(app_error("app.not_found"));
        }
        if row.generation_locked() {
            return Err(app_error("app.node_locked"));
        }
        let node = request.node().as_str().to_owned();
        let result_json = WorkspacePath::parse(&format!("results/{node}.json"))?;
        let result_markdown = WorkspacePath::parse(&format!("results/{node}.md"))?;
        let existing_output = read_output_source(&workspace, &result_json, &cancel).await?;
        if let Some((_, owner, _)) = &existing_output
            && owner != &node
        {
            return Err(app_error("project_model.output_owner_conflict"));
        }
        let staged = WorkspacePath::parse(&candidate.path)?;
        let (candidate_bytes, candidate_revision) =
            read_candidate_bytes(&workspace, &staged, &candidate, &cancel).await?;
        let candidate_trash = semantic_trash_id(&staged);
        let mut patches = Vec::new();
        let new_output = if candidate.text_path.is_some() {
            let expected = current_revision(&workspace, &result_markdown, &cancel).await?;
            patches.push(ProjectPatch::write(
                result_markdown.clone(),
                candidate_bytes,
                expected,
            ));
            if staged != result_markdown {
                patches.push(ProjectPatch::delete(
                    staged.clone(),
                    candidate_revision.clone(),
                ));
            }
            if let Some(revision) = current_revision(&workspace, &result_json, &cancel).await? {
                patches.push(ProjectPatch::delete(result_json.clone(), revision));
            }
            append_candidate_trash_entry_delete(
                &workspace,
                candidate_trash.as_ref(),
                &cancel,
                &mut patches,
            )
            .await?;
            None
        } else {
            let extension = extension_for_mime(&candidate.mime_type);
            let output_path = semantic_output_path(&node, &candidate.hash, extension)?;
            if output_owner_conflict(&workspace, &node, output_path.as_str(), &cancel).await? {
                return Err(app_error("project_model.output_owner_conflict"));
            }
            match workspace.read(&output_path, &cancel).await {
                Ok(content) => {
                    let (existing, _) = content.into_parts();
                    if existing != candidate_bytes {
                        return Err(app_error("app.conflict"));
                    }
                    if staged != output_path {
                        patches.push(ProjectPatch::delete(
                            staged.clone(),
                            candidate_revision.clone(),
                        ));
                    }
                    append_candidate_trash_entry_delete(
                        &workspace,
                        candidate_trash.as_ref(),
                        &cancel,
                        &mut patches,
                    )
                    .await?;
                }
                Err(WorkspaceError::NotFound) => {
                    if candidate_trash.is_some() {
                        patches.push(ProjectPatch::move_file(
                            staged.clone(),
                            output_path.clone(),
                            candidate_revision.clone(),
                        ));
                        append_candidate_trash_entry_delete(
                            &workspace,
                            candidate_trash.as_ref(),
                            &cancel,
                            &mut patches,
                        )
                        .await?;
                    } else {
                        patches.push(ProjectPatch::write(
                            output_path.clone(),
                            candidate_bytes,
                            None,
                        ));
                        if staged != output_path {
                            patches.push(ProjectPatch::delete(
                                staged.clone(),
                                candidate_revision.clone(),
                            ));
                        }
                    }
                }
                Err(error) => return Err(error.into()),
            }
            let expected = current_revision(&workspace, &result_json, &cancel).await?;
            patches.push(ProjectPatch::write(
                result_json.clone(),
                output_record_bytes(&node, output_path.as_str())?,
                expected,
            ));
            if let Some(revision) = current_revision(&workspace, &result_markdown, &cancel).await? {
                patches.push(ProjectPatch::delete(result_markdown.clone(), revision));
            }
            Some(output_path)
        };
        if let Some((old_source, _, _)) = existing_output {
            let old_path = WorkspacePath::parse(&old_source)?;
            if new_output.as_ref() != Some(&old_path)
                && old_path != staged
                && !superseded_output_is_referenced(
                    &workspace,
                    &semantic,
                    &old_path,
                    &[result_json, result_markdown],
                    &cancel,
                )
                .await?
            {
                append_superseded_output_trash(&workspace, &node, &old_path, &cancel, &mut patches)
                    .await?;
            }
        }
        let transaction = ProjectTransaction::new(request.epoch().clone()).with_patches(patches);
        let receipt = self
            .commit_project_edit(transaction, cancel.clone())
            .await?;
        let store = SemanticTaskStore::restore(
            workspace,
            runtime_id,
            Arc::clone(&self.0.media),
            project.clone(),
            request.epoch().clone(),
            task_id,
            loaded.clone(),
        )?;
        log_semantic_terminal(store.mark_adopted(&cancel).await);
        if !stale_confirmed {
            let freshness = project_model::FreshnessInput::new(
                request.node().clone(),
                project_model::NodeCompileState::ready(loaded.record.fingerprint.clone()),
                project_model::OutputVerification::Verified,
            )
            .with_run_fingerprint(loaded.record.fingerprint.clone());
            let mut applied = false;
            for _ in 0..4 {
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                let version = match self.semantic_snapshot() {
                    Ok(snapshot) => snapshot.version(),
                    Err(_) => break,
                };
                if self
                    .apply_freshness_inputs(version, vec![freshness.clone()], Vec::new())
                    .is_ok()
                {
                    applied = true;
                    break;
                }
            }
            if !applied {
                logging::warn!("semantic freshness update failed");
            }
        }
        Ok(receipt)
    }

    pub(crate) async fn adopt_legacy_output_inner(
        &self,
        adoption: LegacyMigrationAdoption,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let node = adoption.node();
        let row = snapshot
            .row(node)
            .ok_or_else(|| app_error("app.not_found"))?;
        if row.generation_kind().is_none() {
            return Err(app_error("app.not_found"));
        }
        if row.generation_locked() {
            return Err(app_error("app.node_locked"));
        }
        let source = WorkspacePath::parse(adoption.source())?;
        if !source.as_str().starts_with("media/imports/") {
            return Err(app_error("app.migration_adoption_invalid"));
        }
        let content = workspace
            .read_limited(&source, MAX_LEGACY_OUTPUT_BYTES, &cancel)
            .await
            .map_err(|error| match error {
                WorkspaceError::FileTooLarge => app_error("app.file_too_large"),
                other => other.into(),
            })?;
        let (bytes, _) = content.into_parts();
        let result_json = WorkspacePath::parse(&format!("results/{node}.json"))?;
        let result_markdown = WorkspacePath::parse(&format!("results/{node}.md"))?;
        let existing_output = read_output_source(&workspace, &result_json, &cancel).await?;
        if let Some((_, owner, _)) = &existing_output
            && owner != node
        {
            return Err(app_error("project_model.output_owner_conflict"));
        }
        let mut patches = Vec::new();
        let new_output = match adoption.output() {
            LegacyMigrationOutput::Media => {
                let extension = migration_output_extension(&source);
                if matches!(extension, "md" | "txt") {
                    return Err(app_error("app.migration_adoption_invalid"));
                }
                let hash = blake3::hash(&bytes).to_hex().to_string();
                let output_path = semantic_output_path(node, &hash, extension)?;
                if output_owner_conflict(&workspace, node, output_path.as_str(), &cancel).await? {
                    return Err(app_error("project_model.output_owner_conflict"));
                }
                match workspace.read(&output_path, &cancel).await {
                    Ok(existing) => {
                        let (existing, _) = existing.into_parts();
                        if existing != bytes {
                            return Err(app_error("app.conflict"));
                        }
                    }
                    Err(WorkspaceError::NotFound) => {
                        patches.push(ProjectPatch::write(
                            output_path.clone(),
                            bytes.clone(),
                            None,
                        ));
                    }
                    Err(error) => return Err(error.into()),
                }
                let expected = current_revision(&workspace, &result_json, &cancel).await?;
                patches.push(ProjectPatch::write(
                    result_json.clone(),
                    output_record_bytes(node, output_path.as_str())?,
                    expected,
                ));
                if let Some(revision) =
                    current_revision(&workspace, &result_markdown, &cancel).await?
                {
                    patches.push(ProjectPatch::delete(result_markdown.clone(), revision));
                }
                Some(output_path)
            }
            LegacyMigrationOutput::Text => {
                std::str::from_utf8(&bytes).map_err(|_| app_error("app.invalid_utf8"))?;
                let expected = current_revision(&workspace, &result_markdown, &cancel).await?;
                patches.push(ProjectPatch::write(
                    result_markdown.clone(),
                    bytes,
                    expected,
                ));
                if let Some(revision) = current_revision(&workspace, &result_json, &cancel).await? {
                    patches.push(ProjectPatch::delete(result_json.clone(), revision));
                }
                None
            }
        };
        if let Some((old_source, _, _)) = existing_output {
            let old_path = WorkspacePath::parse(&old_source)?;
            if new_output.as_ref() != Some(&old_path)
                && old_path != source
                && !superseded_output_is_referenced(
                    &workspace,
                    &semantic,
                    &old_path,
                    &[result_json, result_markdown],
                    &cancel,
                )
                .await?
            {
                append_superseded_output_trash(&workspace, node, &old_path, &cancel, &mut patches)
                    .await?;
            }
        }
        let transaction = ProjectTransaction::new(semantic.epoch().clone()).with_patches(patches);
        self.commit_project_edit(transaction, cancel).await
    }
}

fn migration_output_extension(path: &WorkspacePath) -> &str {
    path.as_str()
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 8
                && extension
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        })
        .unwrap_or("bin")
}

fn log_semantic_terminal(result: Result<(), AppError>) {
    if let Err(error) = result {
        logging::warn!(
            error.code = %error.code(),
            "semantic task record update failed"
        );
    }
}

async fn read_candidate_bytes(
    workspace: &Workspace,
    path: &WorkspacePath,
    candidate: &StoredSemanticCandidate,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, FileRevision), AppError> {
    let content = workspace
        .read(path, cancel)
        .await
        .map_err(|error| match error {
            WorkspaceError::NotFound => app_error("project_model.media_purged"),
            error => error.into(),
        })?;
    let (bytes, revision) = content.into_parts();
    let digest = blake3::hash(&bytes).to_hex().to_string();
    if bytes.len() as u64 != candidate.size || digest != candidate.hash {
        return Err(app_error("app.conflict"));
    }
    Ok((bytes, revision))
}

async fn append_candidate_trash_entry_delete(
    workspace: &Workspace,
    trash: Option<&TrashId>,
    cancel: &CancellationToken,
    patches: &mut Vec<ProjectPatch>,
) -> Result<(), AppError> {
    let Some(trash) = trash else {
        return Ok(());
    };
    let entry_path = trash_entry_path(trash)?;
    if let Some(revision) = current_revision(workspace, &entry_path, cancel).await? {
        patches.push(ProjectPatch::delete(entry_path, revision));
    }
    Ok(())
}

async fn superseded_output_is_referenced(
    workspace: &Workspace,
    semantic: &Arc<crate::semantic::SemanticProject>,
    path: &WorkspacePath,
    replacing: &[WorkspacePath],
    cancel: &CancellationToken,
) -> Result<bool, AppError> {
    let head = workspace
        .repository_head(cancel)
        .await
        .map_err(crate::project_history::repository_error)?;
    let head_paths = semantic
        .history
        .head_paths(workspace, head.as_ref(), cancel)
        .await?;
    if head_paths.contains(path.as_str()) {
        return Ok(true);
    }
    for managed in managed_files(workspace, cancel).await? {
        if replacing.contains(&managed) || managed == *path {
            continue;
        }
        let content = match workspace
            .read_limited(&managed, SEMANTIC_AUXILIARY_FILE_LIMIT, cancel)
            .await
        {
            Ok(content) => content,
            Err(WorkspaceError::NotFound) => continue,
            Err(WorkspaceError::FileTooLarge) => return Ok(true),
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => return Err(error.into()),
        };
        let (bytes, _) = content.into_parts();
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        if mentions_path(&text, path.as_str()) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Serialize)]
struct SemanticTrashEntryRecord<'a> {
    version: u32,
    original_path: &'a str,
    blake3: String,
    size: u64,
    reason: TrashReason,
    removed_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    symbol: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidate: Option<String>,
}

async fn append_superseded_output_trash(
    workspace: &Workspace,
    node: &str,
    old_path: &WorkspacePath,
    cancel: &CancellationToken,
    patches: &mut Vec<ProjectPatch>,
) -> Result<(), AppError> {
    if !old_path.as_str().starts_with(SEMANTIC_OUTPUTS_DIRECTORY) {
        return Ok(());
    }
    let content = match workspace.read(old_path, cancel).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let (bytes, revision) = content.into_parts();
    let file_name = old_path
        .as_str()
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| app_error("app.invalid_path"))?;
    let trash = TrashId::new();
    create_semantic_trash_directories(workspace, &trash).await?;
    let trash_file = semantic_trash_file_path(&trash, file_name)?;
    let record = SemanticTrashEntryRecord {
        version: 1,
        original_path: old_path.as_str(),
        blake3: blake3::hash(&bytes).to_hex().to_string(),
        size: bytes.len() as u64,
        reason: TrashReason::TakeSuperseded,
        removed_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        symbol: Some(node),
        candidate: None,
    };
    let encoded = serde_json::to_vec_pretty(&record).map_err(|_| app_error("app.worker_failed"))?;
    patches.push(ProjectPatch::move_file(
        old_path.clone(),
        trash_file,
        revision,
    ));
    patches.push(ProjectPatch::write(
        trash_entry_path(&trash)?,
        encoded,
        None,
    ));
    Ok(())
}

async fn current_revision(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    match workspace.stat(path).await {
        Ok(Some(info)) if info.entry_type() == EntryType::File => {}
        Ok(_) => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let content = workspace.read(path, cancel).await?;
    let (_, revision) = content.into_parts();
    Ok(Some(revision))
}

impl SemanticTaskStore {
    async fn mark_adopted(&self, cancel: &CancellationToken) -> Result<(), AppError> {
        let mut state = self.inner.lock().await;
        if matches!(state.record.state, SemanticTaskState::Adopted) {
            return Ok(());
        }
        state.record.state = SemanticTaskState::Adopted;
        state.record.error_code = None;
        self.persist_locked(&mut state, cancel).await
    }
}

#[cfg(feature = "test-support")]
impl AppHandle {
    async fn semantic_test_run(
        &self,
        node: &SymbolId,
        attempt_id: TaskId,
    ) -> Result<(SemanticRunScope, SemanticAttempt), AppError> {
        let runtime_id = {
            let state = self.state();
            state.available()?;
            state.project()?.id
        };
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let row = snapshot
            .row(node.as_str())
            .ok_or_else(|| app_error("app.not_found"))?;
        if row.generation_kind().is_none() {
            return Err(app_error("app.not_found"));
        }
        let source_path = WorkspacePath::parse(row.file())?;
        let source_revision = semantic.source_revision(&source_path);
        let source_digest = source_revision
            .as_ref()
            .map(|revision| revision.as_str().to_owned());
        let sources = vec![SemanticFileBaseline::new(
            source_path,
            source_revision,
            source_digest,
        )];
        let mut outputs = Vec::new();
        for path in [
            WorkspacePath::parse(&format!("results/{node}.json"))?,
            WorkspacePath::parse(&format!("results/{node}.md"))?,
        ] {
            let baseline = match workspace.read(&path, &CancellationToken::new()).await {
                Ok(content) => {
                    let (bytes, revision) = content.into_parts();
                    let digest = FileRevision::from_bytes(&bytes);
                    SemanticFileBaseline::new(
                        path,
                        Some(revision),
                        Some(digest.as_str().to_owned()),
                    )
                }
                Err(WorkspaceError::NotFound) => SemanticFileBaseline::absent(path),
                Err(error) => return Err(error.into()),
            };
            outputs.push(baseline);
        }
        let epoch = semantic.epoch().clone();
        let binding = RunQuoteBinding::new(
            vec![node.clone()],
            vec![node.clone()],
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            None,
        );
        let entry = RunQuoteEntry::new(
            node.clone(),
            RunQuoteReason::Scheduled {
                prerequisite: false,
            },
            snapshot.version(),
            RunQuoteState::Unknown,
        );
        let quote = RunQuote::new(
            TaskId::new(),
            epoch.clone(),
            snapshot.version(),
            vec![vec![node.clone()]],
            vec![entry],
            binding,
        );
        let attempt = SemanticAttempt::new(
            RunId::new(),
            attempt_id,
            node.clone(),
            row.revision().to_owned(),
            quote,
            sources,
            outputs,
        );
        let scope = SemanticRunScope::new(
            epoch,
            runtime_id,
            workspace,
            SemanticReadToken::new(snapshot.version(), semantic.watch_generation()),
            snapshot,
        );
        Ok((scope, attempt))
    }

    pub async fn semantic_generation_execute_media_for_test(
        &self,
        node: SymbolId,
        attempt_id: TaskId,
        request: MediaRequest,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let provider = self
            .0
            .ports
            .semantic_media_provider()
            .cloned()
            .ok_or_else(|| app_error("providers.model_unavailable"))?;
        let descriptor = provider.descriptor();
        let identity = SemanticProviderIdentity::new(
            descriptor.id,
            provider.adapter_identity().to_owned(),
            format!("test-{}", provider.adapter_identity()),
        );
        let (scope, attempt) = self.semantic_test_run(&node, attempt_id).await?;
        self.execute_semantic_generation(
            &scope,
            attempt,
            SemanticProviderRequest::Media { request, identity },
            CancellationToken::new(),
        )
        .await
    }

    pub async fn semantic_generation_execute_text_for_test(
        &self,
        node: SymbolId,
        attempt_id: TaskId,
        prompt: String,
        provider_id: String,
        model_id: String,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let (scope, attempt) = self.semantic_test_run(&node, attempt_id).await?;
        let selection = ModelSelection::new(
            provider_id,
            crate::Protocol::OpenAiCompletions,
            model_id,
            128_000,
            8_192,
        );
        let request = TextRequest::new(
            selection.model_id.clone(),
            vec![Message::new(
                MessageRole::User,
                vec![MessageBlock::Text(prompt)],
            )],
        );
        self.execute_semantic_generation(
            &scope,
            attempt,
            SemanticProviderRequest::Text { request, selection },
            CancellationToken::new(),
        )
        .await
    }

    pub async fn semantic_generation_record_for_test(
        &self,
        task: &TaskId,
    ) -> Result<Option<Value>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let project = semantic.manifest().id().clone();
        let Some(loaded) = read_semantic_record(&workspace, project.as_str(), task).await? else {
            return Ok(None);
        };
        serde_json::to_value(&loaded.record)
            .map(Some)
            .map_err(|_| app_error("app.worker_failed"))
    }

    pub async fn semantic_generation_write_record_for_test(
        &self,
        task: &TaskId,
        value: Value,
    ) -> Result<(), AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let project = semantic.manifest().id().clone();
        let record: SemanticTaskRecord =
            serde_json::from_value(value).map_err(|_| app_error("app.task_not_resumable"))?;
        validate_semantic_record(project.as_str(), task, &record)?;
        let path = semantic_task_record_path(task)?;
        let encoded =
            serde_json::to_vec_pretty(&record).map_err(|_| app_error("app.worker_failed"))?;
        let _write_guard = self
            .0
            .media
            .begin_write(semantic.epoch().session())
            .map_err(AppError::from)?;
        let existing = match workspace.read(&path, &CancellationToken::new()).await {
            Ok(content) => {
                let entry = content.entry_key().clone();
                let (_, revision) = content.into_parts();
                Some((revision, entry))
            }
            Err(WorkspaceError::NotFound) => None,
            Err(error) => return Err(error.into()),
        };
        let (mode, options) = match existing {
            Some((revision, entry)) => (
                WriteMode::Overwrite {
                    expected: Some(revision),
                },
                WriteOptions::default()
                    .owner_only()
                    .with_expected_entry(entry),
            ),
            None => (WriteMode::CreateNew, WriteOptions::default().owner_only()),
        };
        workspace
            .write_with_options(&path, &encoded, mode, options)
            .await?;
        Ok(())
    }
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
