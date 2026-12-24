use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent::ModelStream;
use chrono::{SecondsFormat, Utc};
use futures::future::BoxFuture;
use project_model::{
    CompilePlan, GenerationKind, NodeKey, PromptPart, SlotSource, SymbolCategory, SymbolScope,
    Target, resolve_in_scope,
};
use providers::{
    GeneratedMedia, InlineAssetDelivery, MediaCheckpoint, MediaClient, MediaProviderConfig,
    MediaProviderPlugin, MediaSource, MediaType, MessageBlock, ProviderError, ProviderRegistry,
    SubmissionStage, TaskCheckpointSink, TextEvent, TextRequest, json_number_from_f64,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::Mutex as AsyncMutex;
use types::{AppError, CancellationToken, TaskEvent, TaskId};
use uuid::Uuid;
use workspace::{
    DirectoryEntry, EntryType, FileContent, FileRevision, Workspace, WorkspaceEntryKey, WorkspaceError, WorkspacePath,
    WorkspaceRoot, WriteMode, WriteOptions,
};

use crate::adapters::model_stream::AppModelStream;
use crate::project_history::{collect_media_paths, managed_files, mentions_media_path};
use crate::project_trash::{TrashEntry, journal_pending, stored_trash_entries, trash_entry_path};
#[cfg(feature = "test-support")]
use crate::semantic_run::RunQuoteBinding;
use crate::semantic::SemanticSnapshot;
use crate::semantic_run::{
    PreparedSemanticGeneration, PreparedSemanticRequest, SemanticAttempt, SemanticFileBaseline,
    SemanticProviderIdentity, SemanticProviderRequest, SemanticReadToken, SemanticRunScope,
};
use crate::{
    AdoptSemanticTake, CandidateCost, CandidateTake, CandidateTakeId, CandidateTakePreview,
    DiscardReport, DiscardSemanticTakes, LegacyMigrationAdoption, LegacyMigrationOutput,
    MediaRequest, ModelSelection, NodeId, ProjectEpoch, ProjectId, ProjectPatch, ProjectTransaction,
    SymbolId, TaskDisplay, TaskSnapshot, TaskSource, TaskState, TaskType, TransactionReceipt,
    TrashId, TrashReason,
};
use crate::{AppEvent, AppHandle, PlatformPorts, app_error};
#[cfg(feature = "test-support")]
use crate::{RunId, RunQuote, RunQuoteEntry, RunQuoteReason, RunQuoteState};
#[cfg(feature = "test-support")]
use providers::{Message, MessageRole};

const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CACHED_FACTS: usize = 2048;
const MAX_LEGACY_OUTPUT_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Default)]
struct CoordinatorState {
    shutting_down: bool,
    shutdown_complete: bool,
    closing_projects: HashSet<u64>,
    closed_projects: HashSet<u64>,
    in_flight_writes: HashMap<u64, usize>,
    semantic_claims: HashSet<TaskId>,
    semantic_renames: HashMap<TaskId, (NodeKey, NodeKey)>,
    plugins: Vec<Arc<dyn MediaProviderPlugin>>,
}

impl CoordinatorState {
    fn allows_writes(&self, project_id: u64) -> bool {
        !self.shutting_down
            && !self.shutdown_complete
            && !self.closing_projects.contains(&project_id)
            && !self.closed_projects.contains(&project_id)
    }
}

pub(crate) type SharedFactProbe =
    Arc<tokio::sync::OnceCell<Result<project_model::MediaFactEntry, AppError>>>;

pub(crate) type FactProbeKey = (PathBuf, String, bool);

struct CachedFactProbe {
    size: u64,
    modified: SystemTime,
    identity: workspace::FileIdentity,
    entry: project_model::MediaFactEntry,
}

struct CachedStaleness {
    dependencies: blake3::Hash,
    task_id: String,
    media: Vec<(WorkspacePath, u64, SystemTime)>,
    staleness: NodeStaleness,
}

pub(crate) struct MediaCoordinator {
    state: StdMutex<CoordinatorState>,
    write_lock: AsyncMutex<()>,
    candidate_events_lock: AsyncMutex<()>,
    writes_notify: Arc<tokio::sync::Notify>,
    fact_probes: StdMutex<HashMap<FactProbeKey, SharedFactProbe>>,
    fact_cache: StdMutex<HashMap<FactProbeKey, CachedFactProbe>>,
    staleness_cache: StdMutex<HashMap<NodeKey, CachedStaleness>>,
}

impl Default for MediaCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaCoordinator {
    pub(crate) fn new() -> Self {
        Self {
            state: StdMutex::new(CoordinatorState::default()),
            write_lock: AsyncMutex::new(()),
            candidate_events_lock: AsyncMutex::new(()),
            writes_notify: Arc::new(tokio::sync::Notify::new()),
            fact_probes: StdMutex::new(HashMap::new()),
            fact_cache: StdMutex::new(HashMap::new()),
            staleness_cache: StdMutex::new(HashMap::new()),
        }
    }

    pub(crate) fn cached_fact(
        &self,
        key: &FactProbeKey,
        info: &workspace::FileInfo,
    ) -> Option<project_model::MediaFactEntry> {
        let cache = self
            .fact_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache
            .get(key)
            .filter(|cached| {
                cached.size == info.size()
                    && cached.modified == info.modified()
                    && &cached.identity == info.identity()
            })
            .map(|cached| cached.entry.clone())
    }

    pub(crate) fn remember_fact(
        &self,
        key: FactProbeKey,
        info: &workspace::FileInfo,
        entry: project_model::MediaFactEntry,
    ) {
        let mut cache = self
            .fact_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if cache.len() >= MAX_CACHED_FACTS
            && !cache.contains_key(&key)
            && let Some(evicted) = cache.keys().next().cloned()
        {
            cache.remove(&evicted);
        }
        cache.insert(
            key,
            CachedFactProbe {
                size: info.size(),
                modified: info.modified(),
                identity: info.identity().clone(),
                entry,
            },
        );
    }

    fn staleness_cache(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<NodeKey, CachedStaleness>> {
        self.staleness_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn join_fact_probe(&self, key: &FactProbeKey) -> SharedFactProbe {
        let mut probes = self
            .fact_probes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        Arc::clone(probes.entry(key.clone()).or_default())
    }

    pub(crate) fn finish_fact_probe(&self, key: &FactProbeKey, probe: &SharedFactProbe) {
        let mut probes = self
            .fact_probes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if probes
            .get(key)
            .is_some_and(|current| Arc::ptr_eq(current, probe))
        {
            probes.remove(key);
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, CoordinatorState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn plugins_snapshot(&self) -> Vec<Arc<dyn MediaProviderPlugin>> {
        self.lock_state().plugins.clone()
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn install_plugin(&self, plugin: Arc<dyn MediaProviderPlugin>) {
        self.lock_state().plugins.push(plugin);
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

    pub(crate) async fn on_project_closed(&self, project_id: u64) {
        {
            let mut state = self.lock_state();
            state.closing_projects.insert(project_id);
        }
        self.wait_for_project_drain(project_id).await;
        let mut state = self.lock_state();
        state.closing_projects.remove(&project_id);
        state.closed_projects.insert(project_id);
    }

    pub(crate) async fn on_shutdown(&self) {
        self.lock_state().shutting_down = true;
        self.wait_for_all_drain().await;
        self.lock_state().shutdown_complete = true;
    }

    async fn wait_for_project_drain(&self, project_id: u64) {
        let deadline = tokio::time::Instant::now() + SHUTDOWN_WAIT_TIMEOUT;
        loop {
            let notified = self.writes_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let remaining = self
                .lock_state()
                .in_flight_writes
                .get(&project_id)
                .copied()
                .unwrap_or(0);
            if remaining == 0 {
                return;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                logging::warn!(project_id, remaining, "app.media_project_drain_timed_out");
                return;
            }
            if tokio::time::timeout(deadline - now, notified)
                .await
                .is_err()
            {
                logging::warn!(project_id, remaining, "app.media_project_drain_timed_out");
                return;
            }
        }
    }

    async fn wait_for_all_drain(&self) {
        let deadline = tokio::time::Instant::now() + SHUTDOWN_WAIT_TIMEOUT;
        loop {
            let notified = self.writes_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let remaining: usize = self.lock_state().in_flight_writes.values().sum();
            if remaining == 0 {
                return;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                logging::warn!(remaining, "app.media_shutdown_drain_timed_out");
                return;
            }
            if tokio::time::timeout(deadline - now, notified)
                .await
                .is_err()
            {
                logging::warn!(remaining, "app.media_shutdown_drain_timed_out");
                return;
            }
        }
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
                error.code = error.code(),
                "app.semantic_media_facts_backend_unavailable"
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
            "app.semantic_clip_staging_root_unavailable"
        );
        return ports;
    }
    let materializer = resolve_ffmpeg_tools(settings).map(|tools| {
        media::clip::FfmpegClipMaterializer::new(tools.ffmpeg, tools.ffprobe, staging_root.clone())
    });
    match materializer {
        Some(materializer) => ports.with_semantic_clip_materializer(Arc::new(materializer)),
        None => {
            logging::warn!("app.semantic_clip_materializer_unavailable");
            ports
        }
    }
}

pub(crate) fn audio_conversion_staging_root(data_directory: &Path) -> PathBuf {
    data_directory.join("audio-conversion")
}

#[derive(Clone, Debug)]
pub(crate) struct FfmpegTools {
    pub(crate) ffmpeg: PathBuf,
    pub(crate) ffprobe: PathBuf,
}

pub(crate) fn resolve_ffmpeg_tools(settings: Option<&Map<String, Value>>) -> Option<FfmpegTools> {
    let configured = configured_ffmpeg_path(settings);
    match configured {
        Some(ffmpeg) => match ffprobe_path(&ffmpeg) {
            Some(ffprobe) => Some(FfmpegTools { ffmpeg, ffprobe }),
            None => {
                logging::warn!("app.configured_ffprobe_is_unavailable");
                system_ffmpeg_tools()
            }
        },
        None => system_ffmpeg_tools(),
    }
}

pub(crate) fn resolve_ffmpeg(settings: Option<&Map<String, Value>>) -> Option<PathBuf> {
    configured_ffmpeg_path(settings).or_else(|| media::probe::find_executable("ffmpeg"))
}

fn system_ffmpeg_tools() -> Option<FfmpegTools> {
    let ffmpeg = media::probe::find_executable("ffmpeg")?;
    let ffprobe = media::probe::find_executable("ffprobe")?;
    Some(FfmpegTools { ffmpeg, ffprobe })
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
    media::probe::find_executable("ffprobe")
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
        let result_snapshot = incoming.stage == Some(SubmissionStage::ResultsAvailable)
            || !incoming.assets.is_empty()
            || !incoming.files.is_empty();
        if merged.assets.is_empty() && !previous.assets.is_empty() && !result_snapshot {
            merged.assets = previous.assets.clone();
        }
        if merged.asset_count.is_none() {
            merged.asset_count = previous.asset_count;
        }
        if merged.files.is_empty() && !previous.files.is_empty() && !result_snapshot {
            merged.files = previous.files.clone();
        }
        let mut extra = previous.extra.clone();
        extra.extend(merged.extra.clone());
        merged.extra = extra;
    }
    merged
}

async fn read_staged_asset(
    workspace: &Workspace,
    path: &str,
    hash: &str,
    size: u64,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ProviderError> {
    if size == 0 || size > MAX_STAGED_MEDIA_BYTES || !path.starts_with(STAGING_PREFIX) {
        return Err(ProviderError::bad_response(
            "staged media result has an invalid identity",
        ));
    }
    let parsed = WorkspacePath::parse(path)
        .map_err(|_| ProviderError::bad_response("staged media result path is invalid"))?;
    let content = workspace
        .read_limited(&parsed, size, cancel)
        .await
        .map_err(|_| ProviderError::bad_response("staged media result is unavailable"))?;
    let (bytes, _) = content.into_parts();
    if bytes.len() as u64 != size {
        return Err(ProviderError::bad_response(
            "staged media result size does not match",
        ));
    }
    let digest = workspace
        .digest_file(&parsed, cancel)
        .await
        .map_err(|_| ProviderError::bad_response("staged media result is unavailable"))?;
    if digest.blake3() != hash {
        return Err(ProviderError::bad_response(
            "staged media result hash does not match",
        ));
    }
    Ok(bytes)
}

async fn remove_workspace_entry(
    workspace: &Workspace,
    path: &WorkspacePath,
    recursive: bool,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let target = match workspace.prepare_deletion(path, recursive).await {
        Ok(target) => target,
        Err(WorkspaceError::NotFound) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if cancel.is_cancelled() {
        return Ok(());
    }
    match workspace.remove(target.confirmed_by_user()).await {
        Ok(()) | Err(WorkspaceError::NotFound) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn sweep_staging(workspace: &Workspace, cancel: &CancellationToken) {
    let Ok(root) = WorkspacePath::parse(STAGING_DIRECTORY) else {
        return;
    };
    let entries = match workspace.list(&root).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return,
        Err(error) => {
            logging::warn!(
                error.code = %AppError::from(error).code(),
                "media staging sweep list failed"
            );
            return;
        }
    };
    let now = SystemTime::now();
    for entry in entries {
        if cancel.is_cancelled() {
            return;
        }
        let modified = match workspace.stat(entry.path()).await {
            Ok(Some(info)) => info.modified(),
            Ok(None) => continue,
            Err(error) => {
                logging::warn!(
                    error.code = %AppError::from(error).code(),
                    "media staging sweep stat failed"
                );
                continue;
            }
        };
        if now.duration_since(modified).unwrap_or_default() < STAGING_MAX_AGE {
            continue;
        }
        let recursive = entry.entry_type() == EntryType::Directory;
        if let Err(error) = remove_workspace_entry(workspace, entry.path(), recursive, cancel).await
        {
            logging::warn!(
                error.code = %error.code(),
                "media staging sweep removal failed"
            );
        }
    }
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

fn is_ambiguous_after_accept(error: &AppError) -> bool {
    matches!(
        error.code().as_str(),
        "providers.server_error"
            | "providers.network"
            | "providers.rate_limited"
            | "providers.result_unknown"
    )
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
        "image/heic" => "heic",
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
const STAGING_DIRECTORY: &str = ".openflow/tasks/staging";
const STAGING_PREFIX: &str = ".openflow/tasks/staging/";
const MAX_STAGED_MEDIA_BYTES: u64 = 100 * 1024 * 1024;
const STAGING_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const SEMANTIC_CANDIDATES_DIRECTORY: &str = ".openflow/tasks/candidates";
const SEMANTIC_OUTPUTS_DIRECTORY: &str = "media/outputs";
const SEMANTIC_AUXILIARY_FILE_LIMIT: u64 = 2 * 1024 * 1024;
const SEMANTIC_RECORD_VERSION: u32 = 1;
const SEMANTIC_RECORD_LIMIT: u64 = 4 * 1024 * 1024;
const SEMANTIC_RECORD_READ_CONCURRENCY: usize = 6;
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
    #[serde(default)]
    adopted: bool,
    #[serde(default)]
    discarded: bool,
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
    fn effective_adopted(
        &self,
        record: &SemanticTaskRecord,
        adopted: Option<(&str, u32)>,
    ) -> bool {
        adopted == Some((record.task_id.as_str(), self.index))
    }

    fn effective_expiry(&self, adopted: bool, now_milliseconds: i64) -> i64 {
        if adopted {
            self.expires_at_milliseconds
        } else if self.adopted && self.expires_at_milliseconds <= now_milliseconds {
            semantic_candidate_expiry(now_milliseconds)
        } else {
            self.expires_at_milliseconds
        }
    }

    fn is_expired(
        &self,
        record: &SemanticTaskRecord,
        adopted: Option<(&str, u32)>,
        now_milliseconds: i64,
    ) -> bool {
        let effective_adopted = self.effective_adopted(record, adopted);
        !effective_adopted
            && self.effective_expiry(effective_adopted, now_milliseconds) <= now_milliseconds
    }

    fn take(
        &self,
        record: &SemanticTaskRecord,
        project: &ProjectId,
        adopted: Option<(&str, u32)>,
        now_milliseconds: i64,
    ) -> Option<CandidateTake> {
        if self.discarded {
            return None;
        }
        let task = TaskId::parse(&record.task_id).ok()?;
        let node = record.node_key()?;
        let id = CandidateTakeId::new(task, self.index);
        let preview = match (&self.text_path, self.text_characters, &self.text_excerpt) {
            (Some(_), Some(characters), Some(excerpt)) => {
                CandidateTakePreview::text(characters, excerpt.clone())
            }
            _ => CandidateTakePreview::media(self.media_type, self.mime_type.clone(), self.size),
        };
        let created_at_milliseconds = u64::try_from(self.created_at_milliseconds).unwrap_or(0);
        let is_text = matches!(&preview, CandidateTakePreview::Text { .. });
        let effective_adopted = self.effective_adopted(record, adopted);
        let mut take = CandidateTake::new(id, project.clone(), node, preview, created_at_milliseconds)
            .with_adopted(effective_adopted);
        if !effective_adopted {
            take =
                take.with_trash_expiry(self.effective_expiry(effective_adopted, now_milliseconds));
        }
        if !is_text {
            take = take.with_media_path(self.path.clone());
        }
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
    #[serde(default = "default_record_scope")]
    scope: String,
    fingerprint: String,
    #[serde(skip)]
    legacy_fingerprint: Option<String>,
    provider: StoredProviderIdentity,
    model: String,
    engine: StoredSemanticEngine,
    request: StoredSemanticRequest,
    state: SemanticTaskState,
    #[serde(default)]
    dismissed: bool,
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

fn default_record_scope() -> String {
    "global".to_owned()
}

impl SemanticTaskRecord {
    fn node_key(&self) -> Option<NodeKey> {
        let scope = SymbolScope::parse(&self.scope).ok()?;
        let id = SymbolId::parse(&self.node).ok()?;
        Some(NodeKey::new(scope, id))
    }

    fn matches_recorded(&self, recorded: &str) -> bool {
        self.fingerprint.as_str() == recorded
            || self.legacy_fingerprint.as_deref() == Some(recorded)
    }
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

fn record_remote_id(record: &SemanticTaskRecord) -> Option<&str> {
    record
        .checkpoint
        .as_ref()
        .and_then(|checkpoint| checkpoint.provider_data.as_ref())
        .and_then(|data| data.remote_id.as_deref())
        .filter(|remote_id| !remote_id.is_empty())
}

fn record_has_acceptance(record: &SemanticTaskRecord) -> bool {
    record_remote_id(record).is_some()
        || record.checkpoint.as_ref().is_some_and(|checkpoint| {
            checkpoint_has_acceptance(checkpoint.clone())
                || !checkpoint.files.is_empty()
                || !checkpoint.assets.is_empty()
        })
}

fn is_pre_acceptance_rejection(error_code: Option<&str>) -> bool {
    error_code.is_some_and(|code| {
        matches!(
            code,
            "providers.rate_limited"
                | "providers.insufficient_balance"
                | "providers.unauthorized"
                | "providers.invalid_config"
                | "providers.not_submitted"
                | "providers.request_too_large"
                | "providers.unsupported"
        )
    })
}

async fn write_loaded_semantic_record(
    workspace: &Workspace,
    path: &WorkspacePath,
    loaded: &mut LoadedSemanticRecord,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    loaded.record.updated_at_milliseconds = now_milliseconds();
    let encoded =
        serde_json::to_vec_pretty(&loaded.record).map_err(|_| app_error("app.worker_failed"))?;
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
    let content = workspace.read(path, cancel).await.map_err(AppError::from)?;
    loaded.entry_key = content.entry_key().clone();
    let (_, revision) = content.into_parts();
    loaded.revision = revision;
    Ok(())
}

fn media_type_from_mime(mime_type: &str) -> Option<MediaType> {
    let lower = mime_type.to_ascii_lowercase();
    if lower.starts_with("image/") {
        Some(MediaType::Image)
    } else if lower.starts_with("video/") {
        Some(MediaType::Video)
    } else if lower.starts_with("audio/") {
        Some(MediaType::Audio)
    } else {
        None
    }
}

fn record_media_type(record: &SemanticTaskRecord, snapshot: &SemanticSnapshot) -> Option<MediaType> {
    if let Some(node) = record.node_key()
        && let Some(row) = snapshot
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
        && let Some(kind) = row.generation_kind()
    {
        match kind {
            GenerationKind::Image => return Some(MediaType::Image),
            GenerationKind::Video => return Some(MediaType::Video),
            GenerationKind::Audio => return Some(MediaType::Audio),
            GenerationKind::Text => {}
            _ => {}
        }
    }
    if let Some(media_type) = record
        .request
        .parameters
        .get("media-type")
        .and_then(Value::as_str)
    {
        match media_type {
            "image" => return Some(MediaType::Image),
            "video" => return Some(MediaType::Video),
            "audio" => return Some(MediaType::Audio),
            _ => {}
        }
    }
    if let Some(candidate) = record.candidates.first() {
        return Some(candidate.media_type);
    }
    if let Some(checkpoint) = record.checkpoint.as_ref() {
        for file in &checkpoint.files {
            if let Some(media_type) = file.media_type {
                return Some(media_type);
            }
            if let Some(media_type) = media_type_from_mime(&file.mime_type) {
                return Some(media_type);
            }
        }
        for asset in &checkpoint.assets {
            if let Some(media_type) = asset.media_type {
                return Some(media_type);
            }
            if let Some(media_type) = media_type_from_mime(&asset.mime_type) {
                return Some(media_type);
            }
        }
    }
    if let Some(parameters) = record.request.parameters.as_object() {
        if parameters.contains_key("duration")
            || parameters.contains_key("fps")
            || parameters.contains_key("generate-audio")
        {
            return Some(MediaType::Video);
        }
        if parameters.contains_key("voice")
            || parameters.contains_key("speed")
            || parameters.contains_key("volume")
            || parameters.contains_key("pitch")
            || parameters.contains_key("emotion")
            || parameters.contains_key("sample-rate")
            || parameters.contains_key("bitrate-kbps")
        {
            return Some(MediaType::Audio);
        }
        if parameters.contains_key("quality")
            || parameters.contains_key("output-format")
            || parameters.contains_key("image-count")
        {
            return Some(MediaType::Image);
        }
    }
    None
}

fn generation_task_type(record: &SemanticTaskRecord, snapshot: &SemanticSnapshot) -> TaskType {
    match record_media_type(record, snapshot) {
        Some(MediaType::Image) => TaskType::ImageGeneration,
        Some(MediaType::Video) => TaskType::VideoGeneration,
        Some(MediaType::Audio) => TaskType::AudioGeneration,
        _ => TaskType::Other,
    }
}

fn record_node_label(record: &SemanticTaskRecord, snapshot: &SemanticSnapshot) -> String {
    if let Some(node) = record.node_key()
        && let Some(row) = snapshot
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
        && !row.display_name().trim().is_empty()
    {
        return row.display_name().to_owned();
    }
    record.node.clone()
}

pub(crate) async fn recover_semantic_generation_snapshots(
    app: &AppHandle,
    workspace: &Workspace,
    project_id: &str,
    project_name: &str,
    runtime_project_id: u64,
    snapshot: &SemanticSnapshot,
) -> Vec<TaskSnapshot> {
    let directory = match WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY) {
        Ok(directory) => directory,
        Err(error) => {
            logging::debug!(reason = ?error, "app.semantic_task_recovery_path_rejected");
            return Vec::new();
        }
    };
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(error) => {
            logging::debug!(reason = ?error, "app.semantic_task_recovery_listing_failed");
            return Vec::new();
        }
    };
    let _write_guard = match app.0.media.begin_write(runtime_project_id) {
        Ok(guard) => guard,
        Err(error) => {
            logging::debug!(
                error.code = %AppError::from(error).code(),
                "app.semantic_task_recovery_write_denied"
            );
            return Vec::new();
        }
    };
    let _lane = app.0.media.write_lock.lock().await;
    let loaded_records = read_semantic_records(workspace, project_id, entries).await;
    let mut latest_ready: HashMap<NodeKey, i64> = HashMap::new();
    for (_, loaded) in &loaded_records {
        if !matches!(
            loaded.record.state,
            SemanticTaskState::Ready | SemanticTaskState::Adopted
        ) {
            continue;
        }
        let Some(node) = loaded.record.node_key() else {
            continue;
        };
        let latest = latest_ready
            .entry(node)
            .or_insert(loaded.record.created_at_milliseconds);
        if loaded.record.created_at_milliseconds > *latest {
            *latest = loaded.record.created_at_milliseconds;
        }
    }
    let cancel = CancellationToken::new();
    let mut recovered = Vec::new();
    for (task_id, mut loaded) in loaded_records {
        if loaded.record.engine != StoredSemanticEngine::Media {
            continue;
        }
        if loaded.record.dismissed {
            continue;
        }
        if !matches!(
            loaded.record.state,
            SemanticTaskState::Pending
                | SemanticTaskState::Running
                | SemanticTaskState::ResultUnknown
        ) {
            continue;
        }
        let Ok(path) = semantic_task_record_path(&task_id) else {
            continue;
        };
        if !record_has_acceptance(&loaded.record)
            && is_pre_acceptance_rejection(loaded.record.error_code.as_deref())
        {
            loaded.record.state = SemanticTaskState::Failed;
            if let Err(error) =
                write_loaded_semantic_record(workspace, &path, &mut loaded, &cancel).await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "app.semantic_task_record_update_failed"
                );
            }
            continue;
        }
        let superseded = loaded
            .record
            .node_key()
            .and_then(|node| latest_ready.get(&node).copied())
            .is_some_and(|latest| latest > loaded.record.created_at_milliseconds);
        if superseded {
            loaded.record.dismissed = true;
            if let Err(error) =
                write_loaded_semantic_record(workspace, &path, &mut loaded, &cancel).await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "app.semantic_task_record_update_failed"
                );
            }
            continue;
        }
        recovered.push((
            loaded.record.created_at_milliseconds,
            recovered_generation_snapshot(
                &loaded.record,
                task_id,
                project_name,
                runtime_project_id,
                snapshot,
            ),
        ));
    }
    drop(_lane);
    drop(_write_guard);
    recovered.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.id().as_str().cmp(right.1.id().as_str()))
    });
    recovered
        .into_iter()
        .map(|(_, snapshot)| snapshot)
        .collect()
}

async fn read_semantic_records(
    workspace: &Workspace,
    project_id: &str,
    entries: Vec<DirectoryEntry>,
) -> Vec<(TaskId, LoadedSemanticRecord)> {
    let mut task_ids = Vec::new();
    let mut paths = Vec::new();
    let mut inspected = 0usize;
    for entry in entries {
        if entry.entry_type() != EntryType::File {
            continue;
        }
        inspected = inspected.saturating_add(1);
        if inspected > 500 {
            logging::debug!("app.semantic_task_recovery_reached_the_record_limit");
            break;
        }
        let Some(file_name) = entry.path().as_str().rsplit('/').next() else {
            continue;
        };
        let Some(stem) = file_name.strip_suffix(".json") else {
            continue;
        };
        let Ok(task_id) = TaskId::parse(stem) else {
            continue;
        };
        let Ok(path) = semantic_task_record_path(&task_id) else {
            continue;
        };
        task_ids.push(task_id);
        paths.push(path);
    }
    let contents = workspace
        .read_batch(
            &paths,
            SEMANTIC_RECORD_READ_CONCURRENCY,
            &CancellationToken::new(),
        )
        .await;
    let mut loaded_records = Vec::new();
    for (task_id, (_, content)) in task_ids.into_iter().zip(contents) {
        let Ok(content) = content else {
            continue;
        };
        let Ok(loaded) = parse_semantic_record(workspace, project_id, &task_id, content).await
        else {
            continue;
        };
        loaded_records.push((task_id, loaded));
    }
    loaded_records
}

fn recovered_generation_snapshot(
    record: &SemanticTaskRecord,
    task_id: TaskId,
    project_name: &str,
    runtime_project_id: u64,
    snapshot: &SemanticSnapshot,
) -> TaskSnapshot {
    let label = record_node_label(record, snapshot);
    let name: String = label.chars().take(120).collect();
    let mut source = TaskSource::project(runtime_project_id, project_name);
    if let Ok(node) = NodeId::parse(record.node.as_str()) {
        source = source.with_node(node);
    }
    source = source.with_node_label(label);
    let mut display = TaskDisplay::new(name, generation_task_type(record, snapshot), source);
    display.finished_at = Some(display.started_at);
    let error: AppError = ProviderError::ResultUnknown {
        remote_id: record_remote_id(record).map(str::to_owned),
    }
    .into();
    TaskSnapshot {
        id: task_id,
        display: Box::new(display),
        progress: None,
        cancellation_requested: false,
        state: TaskState::ResultUnknown(error),
    }
}

async fn dismiss_superseded_generation_records(
    handle: &AppHandle,
    runtime_id: u64,
    workspace: &Workspace,
    project_id: &str,
    node: &NodeKey,
    ready_task_id: &TaskId,
    ready_created_at_milliseconds: i64,
) -> Result<(), AppError> {
    let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY)?;
    let write_guard = handle
        .0
        .media
        .begin_write(runtime_id)
        .map_err(AppError::from)?;
    let lane = handle.0.media.write_lock.lock().await;
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => {
            drop(lane);
            drop(write_guard);
            handle.remove_tasks(std::slice::from_ref(ready_task_id));
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let cancel = CancellationToken::new();
    let mut removed = vec![ready_task_id.clone()];
    for entry in entries {
        if entry.entry_type() != EntryType::File {
            continue;
        }
        let Some(file_name) = entry.path().as_str().rsplit('/').next() else {
            continue;
        };
        let Some(stem) = file_name.strip_suffix(".json") else {
            continue;
        };
        let Ok(task_id) = TaskId::parse(stem) else {
            continue;
        };
        if &task_id == ready_task_id || handle.0.media.semantic_attempt_claimed(&task_id) {
            continue;
        }
        let Ok(Some(mut loaded)) = read_semantic_record(workspace, project_id, &task_id).await
        else {
            continue;
        };
        if loaded.record.node_key().as_ref() != Some(node)
            || loaded.record.created_at_milliseconds >= ready_created_at_milliseconds
            || !matches!(
                loaded.record.state,
                SemanticTaskState::Pending
                    | SemanticTaskState::Running
                    | SemanticTaskState::ResultUnknown
            )
        {
            continue;
        }
        if !loaded.record.dismissed {
            loaded.record.dismissed = true;
            let path = entry.path().clone();
            if let Err(error) =
                write_loaded_semantic_record(workspace, &path, &mut loaded, &cancel).await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "app.semantic_task_record_update_failed"
                );
                continue;
            }
        }
        removed.push(task_id);
    }
    drop(lane);
    drop(write_guard);
    handle.remove_tasks(&removed);
    Ok(())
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
    parse_semantic_record(workspace, project_id, task_id, content)
        .await
        .map(Some)
}

async fn parse_semantic_record(
    workspace: &Workspace,
    project_id: &str,
    task_id: &TaskId,
    content: FileContent,
) -> Result<LoadedSemanticRecord, AppError> {
    let entry_key = content.entry_key().clone();
    let (bytes, revision) = content.into_parts();
    if bytes.len() as u64 > SEMANTIC_RECORD_LIMIT {
        return Err(app_error("app.task_not_resumable"));
    }
    let mut record: SemanticTaskRecord =
        serde_json::from_slice(&bytes).map_err(|_| app_error("app.task_not_resumable"))?;
    reconcile_semantic_candidates(workspace, &mut record, &CancellationToken::new()).await?;
    validate_semantic_record(project_id, task_id, &record)?;
    Ok(LoadedSemanticRecord {
        record,
        revision,
        entry_key,
    })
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
        if !candidate.adopted {
            candidate.expires_at_milliseconds = stored.entry.expires_at().timestamp_millis();
        }
    }
    Ok(())
}

fn semantic_candidate_name_is_valid(
    file_name: &str,
    canonical: &str,
    index: u32,
    extension: &str,
) -> bool {
    let suffix = format!("-{canonical}-{index}.{extension}");
    file_name
        .strip_suffix(&suffix)
        .is_some_and(|node_prefix| SymbolId::parse(node_prefix).is_ok())
}

fn semantic_output_name_is_valid(file_name: &str, hash: &str, extension: &str) -> bool {
    let prefix = hash.get(..12).unwrap_or(hash);
    let suffix = format!("-{prefix}.{extension}");
    file_name
        .strip_suffix(&suffix)
        .is_some_and(|node_prefix| SymbolId::parse(node_prefix).is_ok())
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
    record
        .node_key()
        .ok_or_else(|| app_error("app.task_not_resumable"))?;
    if record.run_id.is_empty() || record.fingerprint.is_empty() {
        return Err(app_error("app.task_not_resumable"));
    }
    if record.provider.provider_id.is_empty() {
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
        let file_name = candidate
            .path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| app_error("app.task_not_resumable"))?;
        let candidate_name_valid =
            semantic_candidate_name_is_valid(file_name, &canonical, candidate.index, extension);
        let media_output_name_valid =
            semantic_output_name_is_valid(file_name, &candidate.hash, extension);
        let text_output_name_valid = candidate.text_path.is_some()
            && file_name
                .strip_suffix(".md")
                .is_some_and(|node| SymbolId::parse(node).is_ok());
        if candidate.path.starts_with(SEMANTIC_OUTPUTS_DIRECTORY) {
            let expected =
                WorkspacePath::parse(&format!("{SEMANTIC_OUTPUTS_DIRECTORY}/{file_name}"))?;
            if candidate.path != expected.as_str()
                || candidate.text_path.is_some()
                || !media_output_name_valid
            {
                return Err(app_error("app.task_not_resumable"));
            }
        } else if candidate.adopted && candidate.text_path.is_some() {
            let key = record
                .node_key()
                .ok_or_else(|| app_error("app.task_not_resumable"))?;
            let expected =
                crate::semantic_canvas::result_path_for_key(&key, "md")?;
            if candidate.path != expected.as_str() || !text_output_name_valid {
                return Err(app_error("app.task_not_resumable"));
            }
        } else if candidate.path.starts_with(SEMANTIC_CANDIDATES_DIRECTORY) {
            let expected =
                WorkspacePath::parse(&format!("{SEMANTIC_CANDIDATES_DIRECTORY}/{file_name}"))?;
            if candidate.path != expected.as_str() || !candidate_name_valid {
                return Err(app_error("app.task_not_resumable"));
            }
        } else if candidate.path.starts_with(".openflow/trash/files/") {
            if semantic_trash_id(&WorkspacePath::parse(&candidate.path)?).is_none() {
                return Err(app_error("app.task_not_resumable"));
            }
            if !candidate_name_valid && !media_output_name_valid && !text_output_name_valid {
                return Err(app_error("app.task_not_resumable"));
            }
        } else {
            return Err(app_error("app.task_not_resumable"));
        }
        if (candidate.size == 0 && candidate.text_path.is_none()) || candidate.hash.len() != 64 {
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

fn rekey_task_record_node(record: &mut SemanticTaskRecord, from: &NodeKey, to: &NodeKey) {
    record.node = to.id().as_str().to_owned();
    record.scope = to.scope().to_string();
    for baseline in record.sources.iter_mut().chain(record.outputs.iter_mut()) {
        baseline.path = rekey_record_path(&baseline.path, from, to);
    }
}

fn rekey_record_path(path: &str, from: &NodeKey, to: &NodeKey) -> String {
    let mut path = path.to_owned();
    if from.scope() != to.scope()
        && let (Some(old), Some(new)) = (
            crate::semantic_canvas::scope_directory(from.scope()),
            crate::semantic_canvas::scope_directory(to.scope()),
        )
        && let Some(rest) = path.strip_prefix(&format!("{old}/"))
    {
        path = format!("{new}/{rest}");
    } else if from.scope() != to.scope()
        && !from.scope().is_global()
        && to.scope().is_global()
    {
        if let Some(old) = crate::semantic_canvas::scope_directory(from.scope())
            && let Some(rest) = path.strip_prefix(&format!("{old}/"))
        {
            path = rest.to_owned();
        }
    }
    let (directory, file) = match path.rsplit_once('/') {
        Some((directory, file)) => (Some(directory), file),
        None => (None, path.as_str()),
    };
    let (stem, extension) = match file.rsplit_once('.') {
        Some((stem, extension)) => (stem, Some(extension)),
        None => (file, None),
    };
    let from_id = from.id().as_str();
    let to_id = to.id().as_str();
    if stem != from_id {
        return path;
    }
    let file = match extension {
        Some(extension) => format!("{to_id}.{extension}"),
        None => to_id.to_owned(),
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
    from: &NodeKey,
    to: &NodeKey,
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
        if loaded.record.node_key().as_ref() != Some(from) {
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
    if let Some((mut binding, _)) =
        crate::adoption_binding::read_adoption_binding(workspace, project, from, cancel).await?
    {
        binding.node_id = to.id().as_str().to_owned();
        binding.scope = to.scope().to_string();
        let target_path = crate::adoption_binding::AdoptedNodeBinding::path_for_key(to)?;
        let target_revision =
            crate::adoption_binding::read_adoption_binding_revision(workspace, to, cancel).await?;
        if let Some(parent) = target_path.as_str().rsplit_once('/').map(|(parent, _)| parent)
            && !parent.is_empty()
        {
            create_semantic_directory(workspace, &WorkspacePath::parse(parent)?).await?;
        }
        let encoded = crate::adoption_binding::encode_adoption_binding(&binding)?;
        let write_mode = match target_revision {
            Some(revision) => WriteMode::Overwrite {
                expected: Some(revision),
            },
            None => WriteMode::CreateNew,
        };
        write_semantic_file(
            workspace,
            &target_path,
            &encoded,
            write_mode,
            WriteOptions::default()
                .owner_only()
                .with_cancel(cancel.clone()),
        )
        .await
        .map_err(AppError::from)?;
        if target_path
            != crate::adoption_binding::AdoptedNodeBinding::path_for_key(from)?
        {
            let old_path = crate::adoption_binding::AdoptedNodeBinding::path_for_key(from)?;
            remove_workspace_entry(workspace, &old_path, false, cancel).await?;
        }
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
                if loaded.record.node_key() != record.node_key()
                    || !record.matches_recorded(&loaded.record.fingerprint)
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
        if let Some(key) = state.record.node_key()
            && let Some((from, to)) = self.coordinator.take_semantic_rename(&self.task_id, &key)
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
        let _write_guard = self.coordinator.begin_write(self.runtime_id)?;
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
            let payload = match &asset.source {
                MediaSource::Bytes(bytes) => Some(bytes.clone()),
                MediaSource::Staged { path, hash, size } => {
                    Some(read_staged_asset(&self.workspace, path, hash, *size, cancel).await?)
                }
                MediaSource::Url(_) => None,
                _ => {
                    return Err(ProviderError::bad_response(
                        "candidate source is not supported",
                    ));
                }
            };
            match payload {
                Some(bytes) => {
                    if let Some(existing) = &existing {
                        let content = self
                            .workspace
                            .read(&path, cancel)
                            .await
                            .map_err(|_| checkpoint_write_failed())?;
                        let (stored, _) = content.into_parts();
                        if stored.len() as u64 == existing.size && stored == bytes {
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
                        &bytes,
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
                            if stored != bytes {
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
                        adopted: false,
                        discarded: false,
                        created_at_milliseconds,
                        expires_at_milliseconds: semantic_candidate_expiry(created_at_milliseconds),
                        cost_total: None,
                        cost_price: None,
                        text_path: None,
                        text_characters: None,
                        text_excerpt: None,
                    });
                }
                None => {
                    if existing.is_none() {
                        return Err(ProviderError::bad_response(
                            "a remote candidate was not downloaded before delivery",
                        ));
                    }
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
        let _write_guard = self
            .coordinator
            .begin_write(self.runtime_id)
            .map_err(AppError::from)?;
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
            adopted: false,
            discarded: false,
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
        self.remove_delivered_staging_files(cancel).await;
        if let Err(error) = self.trash_ready_candidates(handle, cancel).await {
            logging::warn!(
                error.code = %error.code(),
                "app.semantic_candidate_trash_update_failed"
            );
        }
        let node = {
            let state = self.inner.lock().await;
            state.record.node_key()
        };
        let binding = match &node {
            Some(node) => {
                crate::adoption_binding::read_adoption_binding(
                    &self.workspace,
                    &self.project,
                    node,
                    cancel,
                )
                .await?
            }
            None => None,
        };
        let adopted = adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
        let takes = {
            let state = self.inner.lock().await;
            stored_candidate_takes(
                &state.record,
                now_milliseconds(),
                &self.project,
                adopted,
            )
        };
        if let Some(node) = node {
            let _event = self.coordinator.candidate_events_lock.lock().await;
            if let Ok(semantic) = handle.semantic_project()
                && semantic.epoch() == &self.epoch
            {
                let version = semantic.snapshot().version();
                let full_takes = {
                    let _lane = self.coordinator.write_lock.lock().await;
                    semantic_node_candidate_takes(
                        &self.workspace,
                        &self.project,
                        &node,
                        &CancellationToken::new(),
                    )
                    .await
                };
                let candidates = match full_takes {
                    Ok(candidates) => candidates,
                    Err(error) => {
                        logging::warn!(
                            error.code = %error.code(),
                            "app.semantic_task_record_skipped"
                        );
                        takes.clone()
                    }
                };
                let mut app_state = handle.state();
                app_state.emit(AppEvent::SemanticCandidatesChanged {
                    project: self.project.clone(),
                    epoch: self.epoch.session(),
                    version,
                    node,
                    candidates,
                });
            }
        }
        self.dismiss_superseded_records(handle).await;
        Ok(takes)
    }

    async fn remove_delivered_staging_files(&self, cancel: &CancellationToken) {
        let paths = {
            let state = self.inner.lock().await;
            state
                .record
                .checkpoint
                .as_ref()
                .map(|checkpoint| {
                    checkpoint
                        .files
                        .iter()
                        .filter(|file| file.path.starts_with(STAGING_PREFIX))
                        .map(|file| file.path.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        for path in paths {
            let Ok(path) = WorkspacePath::parse(&path) else {
                continue;
            };
            if let Err(error) = remove_workspace_entry(&self.workspace, &path, false, cancel).await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "media staging cleanup failed"
                );
            }
        }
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

    async fn candidates(&self, cancel: &CancellationToken) -> Result<Vec<CandidateTake>, AppError> {
        let node = {
            let state = self.inner.lock().await;
            state.record.node_key()
        };
        let Some(node) = node else {
            return Ok(Vec::new());
        };
        let _lane = self.coordinator.write_lock.lock().await;
        semantic_node_candidate_takes(&self.workspace, &self.project, &node, cancel).await
    }

    async fn dismiss_superseded_records(&self, handle: &AppHandle) {
        let (node, task_id, created_at_milliseconds) = {
            let state = self.inner.lock().await;
            (
                state.record.node_key(),
                TaskId::parse(&state.record.task_id).ok(),
                state.record.created_at_milliseconds,
            )
        };
        let (Some(node), Some(task_id)) = (node, task_id) else {
            return;
        };
        if let Err(error) = dismiss_superseded_generation_records(
            handle,
            self.runtime_id,
            &self.workspace,
            self.project.as_str(),
            &node,
            &task_id,
            created_at_milliseconds,
        )
        .await
        {
            logging::warn!(
                error.code = %error.code(),
                "app.semantic_task_supersede_failed"
            );
        }
    }

    async fn task_candidates(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let node = {
            let state = self.inner.lock().await;
            state.record.node_key()
        };
        let binding = match &node {
            Some(node) => {
                crate::adoption_binding::read_adoption_binding(
                    &self.workspace,
                    &self.project,
                    node,
                    cancel,
                )
                .await?
            }
            None => None,
        };
        let adopted = adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
        let state = self.inner.lock().await;
        Ok(stored_candidate_takes(
            &state.record,
            now_milliseconds(),
            &self.project,
            adopted,
        ))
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
    adopted: Option<(&str, u32)>,
) -> Vec<CandidateTake> {
    record
        .candidates
        .iter()
        .filter(|candidate| !candidate.discarded)
        .filter(|candidate| !candidate.is_expired(record, adopted, now_milliseconds))
        .filter_map(|candidate| {
            candidate.take(record, project, adopted, now_milliseconds)
        })
        .collect()
}

fn adopted_candidate_target(
    binding: Option<&crate::adoption_binding::AdoptedNodeBinding>,
) -> Option<(&str, u32)> {
    binding.map(|binding| (binding.task_id.as_str(), binding.output_index))
}

pub(crate) struct TrashCandidateLocation {
    pub(crate) node: NodeKey,
    pub(crate) discarded: bool,
}

pub(crate) struct PreparedSemanticCandidateUpdate {
    pub(crate) node: NodeKey,
    pub(crate) path: WorkspacePath,
    pub(crate) bytes: Vec<u8>,
    pub(crate) revision: FileRevision,
}

fn trash_candidate_identity(entry: &TrashEntry) -> Option<(TaskId, u32)> {
    if entry.node().is_none() {
        return None;
    }
    let candidate = entry.candidate()?;
    let (task_text, index_text) = candidate.rsplit_once(':')?;
    let index = index_text.parse::<u32>().ok()?;
    let task_id = TaskId::parse(task_text).ok()?;
    Some((task_id, index))
}

pub(crate) async fn trash_candidate_location(
    workspace: &Workspace,
    project_id: &str,
    entry: &TrashEntry,
) -> Result<Option<TrashCandidateLocation>, AppError> {
    let Some((task_id, index)) = trash_candidate_identity(entry) else {
        return Ok(None);
    };
    let Some(loaded) = read_semantic_record(workspace, project_id, &task_id).await? else {
        return Ok(None);
    };
    let Some(node) = loaded.record.node_key() else {
        return Ok(None);
    };
    let Some(candidate) = loaded
        .record
        .candidates
        .iter()
        .find(|candidate| candidate.index == index)
    else {
        return Ok(None);
    };
    Ok(Some(TrashCandidateLocation {
        node,
        discarded: candidate.discarded,
    }))
}

pub(crate) async fn restored_semantic_candidate_for_trash_entry(
    workspace: &Workspace,
    project_id: &str,
    entry: &TrashEntry,
) -> Result<Option<PreparedSemanticCandidateUpdate>, AppError> {
    let Some((task_id, index)) = trash_candidate_identity(entry) else {
        return Ok(None);
    };
    let Some(mut loaded) = read_semantic_record(workspace, project_id, &task_id).await? else {
        return Ok(None);
    };
    let Some(node) = loaded.record.node_key() else {
        return Ok(None);
    };
    let Some(candidate) = loaded
        .record
        .candidates
        .iter_mut()
        .find(|candidate| candidate.index == index)
    else {
        return Ok(None);
    };
    let now = now_milliseconds();
    candidate.discarded = false;
    candidate.expires_at_milliseconds = semantic_candidate_expiry(now);
    loaded.record.updated_at_milliseconds = now;
    let bytes =
        serde_json::to_vec_pretty(&loaded.record).map_err(|_| app_error("app.worker_failed"))?;
    let path = semantic_task_record_path(&task_id)?;
    Ok(Some(PreparedSemanticCandidateUpdate {
        node,
        path,
        bytes,
        revision: loaded.revision,
    }))
}

pub(crate) async fn removed_semantic_candidate_for_trash_entry(
    workspace: &Workspace,
    project_id: &str,
    entry: &TrashEntry,
) -> Result<Option<PreparedSemanticCandidateUpdate>, AppError> {
    let Some((task_id, index)) = trash_candidate_identity(entry) else {
        return Ok(None);
    };
    let Some(mut loaded) = read_semantic_record(workspace, project_id, &task_id).await? else {
        return Ok(None);
    };
    let Some(node) = loaded.record.node_key() else {
        return Ok(None);
    };
    let before = loaded.record.candidates.len();
    loaded
        .record
        .candidates
        .retain(|candidate| candidate.index != index);
    if loaded.record.candidates.len() == before {
        return Ok(None);
    }
    loaded.record.updated_at_milliseconds = now_milliseconds();
    let bytes =
        serde_json::to_vec_pretty(&loaded.record).map_err(|_| app_error("app.worker_failed"))?;
    let path = semantic_task_record_path(&task_id)?;
    Ok(Some(PreparedSemanticCandidateUpdate {
        node,
        path,
        bytes,
        revision: loaded.revision,
    }))
}

pub(crate) async fn remove_semantic_candidate_for_trash_entry(
    workspace: &Workspace,
    project_id: &str,
    entry: &TrashEntry,
    cancel: &CancellationToken,
) -> Result<Option<NodeKey>, AppError> {
    let Some((task_id, index)) = trash_candidate_identity(entry) else {
        return Ok(None);
    };
    let Some(mut loaded) = read_semantic_record(workspace, project_id, &task_id).await? else {
        return Ok(None);
    };
    let Some(node) = loaded.record.node_key() else {
        return Ok(None);
    };
    let before = loaded.record.candidates.len();
    loaded
        .record
        .candidates
        .retain(|candidate| candidate.index != index);
    if loaded.record.candidates.len() == before {
        return Ok(None);
    }
    loaded.record.updated_at_milliseconds = now_milliseconds();
    let bytes =
        serde_json::to_vec_pretty(&loaded.record).map_err(|_| app_error("app.worker_failed"))?;
    let path = semantic_task_record_path(&task_id)?;
    write_semantic_file(
        workspace,
        &path,
        &bytes,
        WriteMode::Overwrite {
            expected: Some(loaded.revision),
        },
        WriteOptions::default()
            .owner_only()
            .with_expected_entry(loaded.entry_key)
            .with_cancel(cancel.clone()),
    )
    .await
    .map_err(|error| match error {
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            app_error("project_model.revision_conflict")
        }
        WorkspaceError::Cancelled => app_error("app.cancelled"),
        error => error.into(),
    })?;
    Ok(Some(node))
}

pub(crate) async fn emit_semantic_candidates_changed(
    handle: &AppHandle,
    workspace: &Workspace,
    project: &ProjectId,
    epoch: &ProjectEpoch,
    node: &NodeKey,
) {
    let _event = handle.0.media.candidate_events_lock.lock().await;
    let Ok(current) = handle.semantic_project() else {
        return;
    };
    if current.epoch() != epoch {
        return;
    }
    let version = current.snapshot().version();
    let full_takes = {
        let _lane = handle.0.media.write_lock.lock().await;
        semantic_node_candidate_takes(workspace, project, node, &CancellationToken::new()).await
    };
    let candidates = match full_takes {
        Ok(candidates) => candidates,
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                "app.semantic_task_record_skipped"
            );
            Vec::new()
        }
    };
    let mut app_state = handle.state();
    app_state.emit(AppEvent::SemanticCandidatesChanged {
        project: project.clone(),
        epoch: epoch.session(),
        version,
        node: node.clone(),
        candidates,
    });
}

struct DemotedSemanticTake {
    record_task_id: String,
    candidate: StoredSemanticCandidate,
    new_path: Option<WorkspacePath>,
    skip_record_update: bool,
}

struct SemanticCandidateDemotion {
    candidate_index: u32,
    path: WorkspacePath,
}

fn collect_demoted_semantic_takes(
    target: &LoadedSemanticRecord,
    others: &[(TaskId, LoadedSemanticRecord)],
    binding: Option<&crate::adoption_binding::AdoptedNodeBinding>,
    adopted_output_index: u32,
) -> Vec<DemotedSemanticTake> {
    let target_task_id = target.record.task_id.as_str();
    let mut demoted = Vec::new();
    let mut seen = BTreeSet::new();
    let mut consider = |record: &SemanticTaskRecord, candidate: &StoredSemanticCandidate| {
        if record.task_id == target_task_id && candidate.index == adopted_output_index {
            return;
        }
        if !seen.insert((record.task_id.clone(), candidate.index)) {
            return;
        }
        demoted.push(DemotedSemanticTake {
            record_task_id: record.task_id.clone(),
            candidate: candidate.clone(),
            new_path: None,
            skip_record_update: false,
        });
    };
    for record in std::iter::once(&target.record)
        .chain(others.iter().map(|(_, loaded)| &loaded.record))
    {
        for candidate in &record.candidates {
            if candidate.adopted {
                consider(record, candidate);
            }
        }
    }
    if let Some(binding) = binding {
        for record in std::iter::once(&target.record)
            .chain(others.iter().map(|(_, loaded)| &loaded.record))
        {
            if record.task_id != binding.task_id {
                continue;
            }
            if let Some(candidate) = record
                .candidates
                .iter()
                .find(|candidate| candidate.index == binding.output_index)
            {
                consider(record, candidate);
            }
            break;
        }
    }
    demoted
}

fn candidate_owns_output_path(
    node: &str,
    candidate: &StoredSemanticCandidate,
    path: &WorkspacePath,
) -> bool {
    if candidate.path == path.as_str() {
        return true;
    }
    if candidate.text_path.is_some() {
        return false;
    }
    semantic_output_path(node, &candidate.hash, extension_for_mime(&candidate.mime_type))
        .ok()
        .as_ref()
        == Some(path)
}

async fn load_other_semantic_node_records(
    workspace: &Workspace,
    project_id: &str,
    node: &NodeKey,
    excluded_task_id: &str,
    cancel: &CancellationToken,
) -> Result<Vec<(TaskId, LoadedSemanticRecord)>, AppError> {
    let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY)?;
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut records = Vec::new();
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
        if task_id.as_str() == excluded_task_id {
            continue;
        }
        let Ok(Some(loaded)) = read_semantic_record(workspace, project_id, &task_id).await else {
            continue;
        };
        if loaded.record.node_key().as_ref() != Some(node)
            || loaded.record.task_id == excluded_task_id
        {
            continue;
        }
        records.push((task_id, loaded));
    }
    Ok(records)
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
    values.insert(
        "media-type".to_owned(),
        Value::String(request.media_type().as_str().to_owned()),
    );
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
                values.insert("duration".to_owned(), json_number_from_f64(duration));
            }
            if let Some(frame_rate) = video.frame_rate {
                values.insert("fps".to_owned(), json_number_from_f64(frame_rate));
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
                values.insert("speed".to_owned(), json_number_from_f64(speed));
            }
            if let Some(volume) = audio.volume {
                values.insert("volume".to_owned(), json_number_from_f64(volume));
            }
            if let Some(pitch) = audio.pitch {
                values.insert("pitch".to_owned(), json_number_from_f64(pitch));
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
                "thinking": request.thinking.map(|level| level.as_str()),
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
        node: attempt.node().id().as_str().to_owned(),
        scope: attempt.node().scope().to_string(),
        fingerprint: attempt.fingerprint().to_owned(),
        legacy_fingerprint: attempt.legacy_fingerprint().map(str::to_owned),
        provider: StoredProviderIdentity::from_identity(identity),
        model,
        engine,
        request: stored_semantic_request(request),
        state: SemanticTaskState::Pending,
        dismissed: false,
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

fn stored_output_baseline<'record>(
    record: &'record SemanticTaskRecord,
    path: &WorkspacePath,
) -> Option<&'record StoredSemanticBaseline> {
    record
        .outputs
        .iter()
        .find(|baseline| baseline.path == path.as_str())
}

async fn expected_output_revision(
    workspace: &Workspace,
    record: &SemanticTaskRecord,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    let Some(baseline) = stored_output_baseline(record, path) else {
        return Ok(None);
    };
    match workspace.digest_file_checked(path, None, cancel).await {
        Ok(digest) => {
            let revision = digest
                .revision()
                .cloned()
                .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
            if baseline.revision.as_deref() != Some(revision.as_str()) {
                return Err(app_error("project_model.revision_conflict"));
            }
            Ok(Some(revision))
        }
        Err(WorkspaceError::NotFound) => Ok(None),
        Err(WorkspaceError::Cancelled) => Err(app_error("app.cancelled")),
        Err(error) => Err(error.into()),
    }
}

async fn expected_output_revision_for_adoption(
    workspace: &Workspace,
    record: &SemanticTaskRecord,
    path: &WorkspacePath,
    managed_revision: Option<&FileRevision>,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    match expected_output_revision(workspace, record, path, cancel).await {
        Ok(revision) => Ok(revision),
        Err(error)
            if error.code().as_str() == "project_model.revision_conflict"
                && managed_revision.is_some() =>
        {
            Ok(managed_revision.cloned())
        }
        Err(error) => Err(error),
    }
}

async fn managed_text_result_revision(
    workspace: &Workspace,
    binding_candidate: Option<&StoredSemanticCandidate>,
    result_markdown: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    let Some(candidate) = binding_candidate else {
        return Ok(None);
    };
    if candidate.text_path.is_none() {
        return Ok(None);
    }
    let content = match workspace.read(result_markdown, cancel).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let (bytes, revision) = content.into_parts();
    if verify_candidate_bytes(candidate, &bytes).is_err() {
        return Ok(None);
    }
    Ok(Some(revision))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ExternalOutputProvenance {
    pub(crate) source: String,
    pub(crate) plugin_id: String,
    pub(crate) delivery_id: String,
    pub(crate) origin: String,
    pub(crate) digest_sha256: String,
    pub(crate) mime_type: String,
    pub(crate) adopted_at_unix_ms: u64,
}

#[derive(Serialize)]
struct SemanticOutputRecord<'a> {
    version: u32,
    node: &'a str,
    src: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    provenance: Option<&'a ExternalOutputProvenance>,
}

fn output_record_bytes(node: &str, source: &str) -> Result<Vec<u8>, AppError> {
    output_record_bytes_with_provenance(node, source, None)
}

pub(crate) fn moved_output_record_bytes(bytes: &[u8], node: &str) -> Result<Vec<u8>, AppError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
    let source = value
        .get("src")
        .and_then(Value::as_str)
        .ok_or_else(|| app_error("project_model.invalid_schema"))?;
    let provenance = value
        .get("provenance")
        .cloned()
        .map(serde_json::from_value::<ExternalOutputProvenance>)
        .transpose()
        .map_err(|_| app_error("project_model.invalid_schema"))?;
    output_record_bytes_with_provenance(node, source, provenance.as_ref())
}

fn output_record_bytes_with_provenance(
    node: &str,
    source: &str,
    provenance: Option<&ExternalOutputProvenance>,
) -> Result<Vec<u8>, AppError> {
    let mut bytes = serde_json::to_vec_pretty(&SemanticOutputRecord {
        version: 2,
        node,
        src: source,
        provenance,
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
    scope: &SymbolScope,
    node: &str,
    source: &str,
    cancel: &CancellationToken,
) -> Result<bool, AppError> {
    let directory = crate::semantic_canvas::scope_directory(scope)
        .map(|directory| format!("{directory}/results"))
        .ok_or_else(|| app_error("app.invalid_path"))?;
    let directory = WorkspacePath::parse(&directory)?;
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
    fn remember_semantic_rename(&self, task_id: TaskId, from: NodeKey, to: NodeKey) {
        let mut state = self.lock_state();
        state
            .semantic_renames
            .entry(task_id)
            .and_modify(|(_, latest)| *latest = to.clone())
            .or_insert((from, to));
    }

    fn take_semantic_rename(&self, task_id: &TaskId, node: &NodeKey) -> Option<(NodeKey, NodeKey)> {
        let mut state = self.lock_state();
        let (from, to) = state.semantic_renames.get(task_id)?.clone();
        state.semantic_renames.remove(task_id);
        if node == &from {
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

    fn semantic_attempt_claimed(&self, task_id: &TaskId) -> bool {
        self.lock_state().semantic_claims.contains(task_id)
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

    async fn live_semantic_media_identity(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Result<SemanticProviderIdentity, AppError> {
        if let Some(provider) = self.0.ports.semantic_media_provider().cloned() {
            let descriptor = provider.descriptor();
            if descriptor.id != provider_id {
                return Err(app_error("providers.model_unavailable"));
            }
            let connection_revision = match provider.parameter_schema(model_id) {
                Some(schema) => {
                    crate::platform_entry::provider_connection_revision(&descriptor, &schema)
                }
                None => format!("test-{}", provider.adapter_identity()),
            };
            return Ok(SemanticProviderIdentity::new(
                descriptor.id,
                provider.adapter_identity().to_owned(),
                connection_revision,
            ));
        }
        let snapshot = self.media_snapshot().await?;
        let identity = snapshot
            .identities
            .get(provider_id)
            .ok_or_else(|| app_error("providers.model_unavailable"))?;
        if snapshot.schema(provider_id, model_id).is_none() {
            return Err(app_error("providers.model_unavailable"));
        }
        Ok(SemanticProviderIdentity::new(
            provider_id,
            identity.adapter_identity.clone(),
            identity.connection_revision.clone(),
        ))
    }

    async fn semantic_media_registry(
        &self,
        identity: &SemanticProviderIdentity,
    ) -> Result<Arc<ProviderRegistry>, AppError> {
        if let Some(provider) = self.0.ports.semantic_media_provider().cloned() {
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
            return Ok(Arc::new(registry));
        }
        let snapshot = self.media_snapshot().await?;
        let resolved = snapshot
            .identities
            .get(identity.provider_id())
            .ok_or_else(|| app_error("providers.model_unavailable"))?;
        if resolved.adapter_identity != identity.adapter_identity()
            || resolved.connection_revision != identity.connection_revision()
        {
            return Err(app_error("providers.model_unavailable"));
        }
        Ok(Arc::clone(&snapshot.registry))
    }

    fn semantic_media_client_from_registry(
        &self,
        registry: Arc<ProviderRegistry>,
        store: &Arc<SemanticTaskStore>,
    ) -> Result<MediaClient, AppError> {
        let sink: Arc<dyn TaskCheckpointSink> = Arc::clone(store) as Arc<dyn TaskCheckpointSink>;
        let delivery: Arc<dyn InlineAssetDelivery> =
            Arc::clone(store) as Arc<dyn InlineAssetDelivery>;
        let client = MediaClient::from_registry(registry, sink).map_err(AppError::from)?;
        Ok(self
            .apply_media_download_policy(client)
            .with_inline_asset_delivery(delivery))
    }

    async fn semantic_media_client(
        &self,
        identity: &SemanticProviderIdentity,
        store: &Arc<SemanticTaskStore>,
    ) -> Result<MediaClient, AppError> {
        let registry = self.semantic_media_registry(identity).await?;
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
        if attempt.node().id().as_str().is_empty() {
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
                        "app.semantic_task_terminal_record_update_failed"
                    );
                }
                return Err(unknown);
            };
            match event {
                Ok(TextEvent::TextDelta { text, .. }) => body.push_str(&text),
                Ok(TextEvent::Finished { .. }) => {
                    if let Err(error) = store.stage_text(&cancel, &body, cost).await {
                        if let Err(persist_error) = store
                            .mark_terminal(
                                &CancellationToken::new(),
                                SemanticTaskState::Failed,
                                Some(error.code().as_str()),
                            )
                            .await
                        {
                            logging::warn!(
                                error.code = %persist_error.code(),
                                "app.semantic_task_terminal_record_update_failed"
                            );
                        }
                        return Err(error);
                    }
                    let ready = store.mark_ready(self, &cancel, None).await;
                    if let Err(error) = &ready
                        && let Err(persist_error) = store
                            .mark_terminal(
                                &CancellationToken::new(),
                                SemanticTaskState::Failed,
                                Some(error.code().as_str()),
                            )
                            .await
                    {
                        logging::warn!(
                            error.code = %persist_error.code(),
                            "app.semantic_task_terminal_record_update_failed"
                        );
                    }
                    return ready;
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
        sweep_staging(scope.workspace(), &cancel).await;
        let registry = self.semantic_media_registry(&identity).await?;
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
        self.consume_semantic_media_stream(store, cost, |context| {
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
        sweep_staging(scope.workspace(), &cancel).await;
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
        if matches!(state, SemanticTaskState::Cancelled) {
            return Err(app_error("app.task_not_resumable"));
        }
        if state.exposes_candidates() {
            return Ok(store.task_candidates(&cancel).await?);
        }
        let checkpoint = store.checkpoint().await;
        let accepted = checkpoint.as_ref().is_some_and(|checkpoint| {
            checkpoint_has_acceptance(checkpoint.clone())
                || !checkpoint.assets.is_empty()
                || !checkpoint.files.is_empty()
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
                    "app.semantic_task_terminal_record_update_failed"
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
        let verified_identity = match self
            .live_semantic_media_identity(&stored_provider.provider_id, &model_id)
            .await
        {
            Ok(identity) => {
                let provider_matches = stored_provider.provider_id.is_empty()
                    || stored_provider.provider_id == identity.provider_id();
                if !provider_matches {
                    Err(app_error("providers.model_unavailable"))
                } else {
                    let identity_changed = !checkpoint.adapter_identity.is_empty()
                        && checkpoint.adapter_identity != identity.adapter_identity();
                    let revision_changed = !checkpoint.connection_revision.is_empty()
                        && checkpoint.connection_revision != identity.connection_revision();
                    if identity_changed || revision_changed {
                        logging::debug!(
                            task_id = %task_id,
                            adapter_identity_changed = identity_changed,
                            connection_revision_changed = revision_changed,
                            "app.semantic_media_checkpoint_identity_differs_resuming_saved_state_without_resubmitting"
                        );
                    }
                    Ok(identity)
                }
            }
            Err(error) => Err(error),
        };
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
                        "app.semantic_task_terminal_record_update_failed"
                    );
                }
                logging::warn!(
                    error.code = %error.code(),
                    "app.semantic_media_resume_refused_remote_query"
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
        self.consume_semantic_media_stream(store, cost, |context| {
            stream.as_mut().poll_next(context)
        })
        .await
    }

    async fn consume_semantic_media_stream(
        &self,
        store: Arc<SemanticTaskStore>,
        cost: Option<CandidateCost>,
        mut poll_next: impl FnMut(
            &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<TaskEvent<Vec<GeneratedMedia>>>>,
    ) -> Result<Vec<CandidateTake>, AppError> {
        while let Some(event) = poll_fn(&mut poll_next).await {
            match event {
                TaskEvent::Started { .. } | TaskEvent::Progress(_) => {}
                TaskEvent::Succeeded { output, .. } => {
                    let store_cancel = CancellationToken::new();
                    if let Err(error) = store.stage_assets(&store_cancel, &output).await {
                        let error: AppError = error.into();
                        if let Err(persist_error) = store
                            .mark_terminal(
                                &CancellationToken::new(),
                                SemanticTaskState::Failed,
                                Some(error.code().as_str()),
                            )
                            .await
                        {
                            logging::warn!(
                                error.code = %persist_error.code(),
                                "app.semantic_task_terminal_record_update_failed"
                            );
                        }
                        return Err(error);
                    }
                    let ready = store.mark_ready(self, &store_cancel, cost).await;
                    if let Err(error) = &ready
                        && let Err(persist_error) = store
                            .mark_terminal(
                                &CancellationToken::new(),
                                SemanticTaskState::Failed,
                                Some(error.code().as_str()),
                            )
                            .await
                    {
                        logging::warn!(
                            error.code = %persist_error.code(),
                            "app.semantic_task_terminal_record_update_failed"
                        );
                    }
                    return ready;
                }
                TaskEvent::ResultUnknown { error, .. } => {
                    mark_terminal_best_effort(
                        &store,
                        SemanticTaskState::ResultUnknown,
                        Some(error.code().as_str()),
                    )
                    .await;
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
                        mark_terminal_best_effort(
                            &store,
                            SemanticTaskState::ResultUnknown,
                            Some(unknown.code().as_str()),
                        )
                        .await;
                        return Err(unknown);
                    }
                    mark_terminal_best_effort(
                        &store,
                        SemanticTaskState::Failed,
                        Some(error.code().as_str()),
                    )
                    .await;
                    return Err(error);
                }
                TaskEvent::Cancelled { .. } => {
                    mark_terminal_best_effort(
                        &store,
                        SemanticTaskState::Cancelled,
                        Some("app.cancelled"),
                    )
                    .await;
                    return Err(app_error("app.cancelled"));
                }
                TaskEvent::Interrupted { error, .. } => {
                    let remote_id = store.checkpoint().await.and_then(|checkpoint| {
                        checkpoint.provider_data.and_then(|data| data.remote_id)
                    });
                    let unknown: AppError = error.unwrap_or_else(|| {
                        AppError::from(ProviderError::ResultUnknown { remote_id })
                    });
                    mark_terminal_best_effort(
                        &store,
                        SemanticTaskState::ResultUnknown,
                        Some(unknown.code().as_str()),
                    )
                    .await;
                    return Err(unknown);
                }
                _ => {}
            }
        }
        let remote_id = store
            .checkpoint()
            .await
            .and_then(|checkpoint| checkpoint.provider_data.and_then(|data| data.remote_id));
        let unknown: AppError = ProviderError::ResultUnknown { remote_id }.into();
        mark_terminal_best_effort(
            &store,
            SemanticTaskState::ResultUnknown,
            Some(unknown.code().as_str()),
        )
        .await;
        Err(unknown)
    }
}

async fn mark_terminal_best_effort(
    store: &SemanticTaskStore,
    state: SemanticTaskState,
    error_code: Option<&str>,
) {
    if let Err(persist_error) = store
        .mark_terminal(&CancellationToken::new(), state, error_code)
        .await
    {
        logging::warn!(
            error.code = %persist_error.code().as_str(),
            error.id = %persist_error.id(),
            "app.semantic_media_mark_terminal_failed"
        );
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
            if existing.record.node_key().as_ref() != Some(attempt.node())
                || !attempt.matches_recorded(&existing.record.fingerprint)
                || !existing.record.provider.matches(&identity)
            {
                return Err(app_error("app.task_not_resumable"));
            }
            if existing.record.state.exposes_candidates() {
                let project = scope.epoch().project().clone();
                let binding = match existing.record.node_key() {
                    Some(node) => {
                        crate::adoption_binding::read_adoption_binding(
                            scope.workspace(),
                            &project,
                            &node,
                            &cancel,
                        )
                        .await?
                    }
                    None => None,
                };
                let adopted =
                    adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
                return Ok(stored_candidate_takes(
                    &existing.record,
                    now_milliseconds(),
                    &project,
                    adopted,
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
        node: NodeKey,
        cancel: CancellationToken,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let project = semantic.manifest().id().clone();
        let _lane = self.0.media.write_lock.lock().await;
        semantic_node_candidate_takes(&workspace, &project, &node, &cancel).await
    }
}

async fn semantic_node_candidate_takes(
    workspace: &Workspace,
    project: &ProjectId,
    node: &NodeKey,
    cancel: &CancellationToken,
) -> Result<Vec<CandidateTake>, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let binding = crate::adoption_binding::read_adoption_binding(workspace, project, node, cancel)
        .await?;
    let adopted = adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
    let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY)?;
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
        let Ok(Some(loaded)) = read_semantic_record(workspace, project.as_str(), &task_id).await
        else {
            continue;
        };
        if loaded.record.node_key().as_ref() != Some(node)
            || !loaded.record.state.exposes_candidates()
        {
            continue;
        }
        takes.extend(stored_candidate_takes(
            &loaded.record,
            now_milliseconds(),
            project,
            adopted,
        ));
    }
    takes.sort_by(|left, right| {
        left.created_at_milliseconds()
            .cmp(&right.created_at_milliseconds())
            .then_with(|| left.id().to_string().cmp(&right.id().to_string()))
    });
    Ok(takes)
}

pub(crate) async fn active_semantic_media_inputs(
    workspace: &Workspace,
    project_id: &str,
    cancel: &CancellationToken,
) -> Result<Vec<WorkspacePath>, AppError> {
    let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY)?;
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut inputs = Vec::new();
    let mut seen = BTreeSet::new();
    let mut referenced = BTreeSet::new();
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
        let loaded = match read_semantic_record(workspace, project_id, &task_id).await {
            Ok(loaded) => loaded,
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    task_id = task_id.as_str(),
                    "app.semantic_task_record_skipped"
                );
                continue;
            }
        };
        let Some(loaded) = loaded else {
            continue;
        };
        if loaded.record.state.is_terminal() {
            continue;
        }
        referenced.clear();
        for baseline in &loaded.record.sources {
            if baseline.path.starts_with("media/") {
                referenced.insert(baseline.path.clone());
            }
        }
        collect_media_paths(&loaded.record.request.compiled_text, &mut referenced);
        for path in std::mem::take(&mut referenced) {
            let Ok(path) = WorkspacePath::parse(&path) else {
                continue;
            };
            if seen.insert(path.as_str().to_owned()) {
                inputs.push(path);
            }
        }
    }
    Ok(inputs)
}

impl AppHandle {
    pub async fn active_media_inputs(&self) -> Result<Vec<WorkspacePath>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            let project_id = semantic.manifest().id().as_str().to_owned();
            let cancel = CancellationToken::new();
            active_semantic_media_inputs(&workspace, &project_id, &cancel).await
        })
        .await
    }

    pub async fn dismiss_generation_task(&self, task: TaskId) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.dismiss_generation_task_inner(task).await })
            .await
    }

    async fn dismiss_generation_task_inner(&self, task: TaskId) -> Result<(), AppError> {
        let runtime_id = {
            let state = self.state();
            state.available()?;
            state.project()?.id
        };
        let (workspace, semantic) = self.semantic_workspace()?;
        let project = semantic.manifest().id().clone();
        let path = semantic_task_record_path(&task).map_err(|_| app_error("app.not_found"))?;
        let cancel = CancellationToken::new();
        {
            let _write_guard = self
                .0
                .media
                .begin_write(runtime_id)
                .map_err(AppError::from)?;
            let _lane = self.0.media.write_lock.lock().await;
            let Some(mut loaded) =
                read_semantic_record(&workspace, project.as_str(), &task).await?
            else {
                return Err(app_error("app.not_found"));
            };
            if !matches!(loaded.record.state, SemanticTaskState::ResultUnknown) {
                return Err(app_error("app.task_not_resumable"));
            }
            if self.0.media.semantic_attempt_claimed(&task) {
                return Err(app_error("app.task_already_running"));
            }
            if !loaded.record.dismissed {
                loaded.record.dismissed = true;
                write_loaded_semantic_record(&workspace, &path, &mut loaded, &cancel).await?;
            }
        }
        let removed = self.remove_tasks(std::slice::from_ref(&task));
        logging::info!(removed, "app.generation_task_dismissed");
        Ok(())
}

    pub(crate) async fn discard_semantic_takes_inner(
        &self,
        request: DiscardSemanticTakes,
        cancel: CancellationToken,
    ) -> Result<DiscardReport, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let (_, workspace, semantic) = self.transaction_target(Some(request.epoch()))?;
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, Some(request.epoch()))?;
        if journal_pending(&workspace).await? {
            return Err(app_error("app.media_reference_pending"));
        }
        let project = semantic.project_id();
        let snapshot = semantic.snapshot();
        if snapshot
            .core()
            .row_in_scope(request.node().scope(), request.node().id().as_str())
            .is_none()
        {
            return Err(app_error("app.not_found"));
        }
        let binding = crate::adoption_binding::read_adoption_binding(
            &workspace,
            &project,
            request.node(),
            &cancel,
        )
        .await?;
        let adopted_target =
            adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
        let stored_entries = stored_trash_entries(&workspace, &cancel).await?;
        let mut records: BTreeMap<String, (TaskId, LoadedSemanticRecord)> = BTreeMap::new();
        let mut changed_records = BTreeSet::new();
        let mut patches = Vec::new();
        let mut seen_takes = HashSet::new();
        let mut discarded = Vec::new();
        let mut trash_ids = Vec::new();
        for take in request.takes() {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            if !seen_takes.insert(take.clone()) {
                continue;
            }
            let task_id = take.task().clone();
            let index = take.output_index();
            let record_key = task_id.as_str().to_owned();
            if !records.contains_key(&record_key) {
                let Some(loaded) =
                    read_semantic_record(&workspace, project.as_str(), &task_id).await?
                else {
                    return Err(app_error("app.not_found"));
                };
                if loaded.record.node_key().as_ref() != Some(request.node())
                    || !loaded.record.state.exposes_candidates()
                {
                    return Err(app_error("app.not_found"));
                }
                records.insert(record_key.clone(), (task_id.clone(), loaded));
            }
            let Some(record) = records.get_mut(&record_key) else {
                return Err(app_error("app.not_found"));
            };
            let loaded = &mut record.1;
            let Some(candidate) = loaded
                .record
                .candidates
                .iter()
                .find(|candidate| candidate.index == index)
            else {
                return Err(app_error("app.not_found"));
            };
            if candidate.effective_adopted(&loaded.record, adopted_target) {
                return Err(app_error("app.candidate_adopted"));
            }
            let already_discarded = candidate.discarded;
            if !already_discarded
                && candidate.is_expired(&loaded.record, adopted_target, now_milliseconds())
            {
                return Err(app_error("app.not_found"));
            }
            let candidate_key = format!("{}:{index}", loaded.record.task_id);
            let Some(stored) = stored_entries.iter().find(|stored| {
                stored.entry.candidate() == Some(candidate_key.as_str())
                    && stored.entry.node() == Some(loaded.record.node.as_str())
            }) else {
                return Err(app_error("app.not_found"));
            };
            if stored.entry.reason() != TrashReason::CandidateDiscarded {
                let updated = stored.entry.with_reason(TrashReason::CandidateDiscarded);
                let bytes = updated.encode_record()?;
                patches.push(ProjectPatch::write(
                    stored.entry_path.clone(),
                    bytes,
                    Some(stored.entry_revision.clone()),
                ));
            }
            discarded.push(take.clone());
            trash_ids.push(stored.entry.id().clone());
            if !already_discarded {
                if let Some(candidate) = loaded
                    .record
                    .candidates
                    .iter_mut()
                    .find(|candidate| candidate.index == index)
                {
                    candidate.discarded = true;
                }
                loaded.record.updated_at_milliseconds = now_milliseconds();
                changed_records.insert(record_key.clone());
            }
        }
        for key in &changed_records {
            let Some(record) = records.get(key) else {
                continue;
            };
            let bytes = serde_json::to_vec_pretty(&record.1.record)
                .map_err(|_| app_error("app.worker_failed"))?;
            let path = semantic_task_record_path(&record.0)?;
            patches.push(ProjectPatch::write(
                path,
                bytes,
                Some(record.1.revision.clone()),
            ));
        }
        if !patches.is_empty() {
            let transaction = ProjectTransaction::new(semantic.epoch().clone())
                .with_patches(patches)
                .without_undo();
            self.commit_locked(transaction, cancel).await?;
        }
        self.emit_trash_changed(&semantic);
        emit_semantic_candidates_changed(
            self,
            &workspace,
            &project,
            semantic.epoch(),
            request.node(),
        )
        .await;
        Ok(DiscardReport::new(discarded, trash_ids))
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
        let Some(_claim) = self.0.media.claim_semantic_attempt(&task) else {
            return Err(app_error("app.task_already_running"));
        };
        let loaded = {
            let _lane = self.0.media.write_lock.lock().await;
            read_semantic_record(&workspace, project.as_str(), &task).await?
        };
        let Some(loaded) = loaded else {
            return Err(app_error("app.task_not_resumable"));
        };
        if matches!(loaded.record.state, SemanticTaskState::Cancelled) || loaded.record.dismissed {
            return Err(app_error("app.task_not_resumable"));
        }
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
            let binding = match loaded.record.node_key() {
                Some(node) => {
                    crate::adoption_binding::read_adoption_binding(
                        scope.workspace(),
                        &project,
                        &node,
                        &cancel,
                    )
                    .await?
                }
                None => None,
            };
            let adopted = adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
            return Ok(stored_candidate_takes(
                &loaded.record,
                now_milliseconds(),
                &project,
                adopted,
            ));
        }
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
        let generating_node = loaded.record.node_key();
        let _generating = generating_node
            .as_ref()
            .map(|node| self.0.generating_nodes.register(std::iter::once(node.clone())));
        self.resume_semantic_media(&scope, task, loaded, cancel)
            .await
    }

    pub(crate) async fn adopt_semantic_take_inner(
        &self,
        request: AdoptSemanticTake,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let (receipt, _) = self
            .adopt_semantic_take_with_optional_save(request, None, cancel)
            .await?;
        Ok(receipt)
    }

    pub(crate) async fn adopt_semantic_take_and_save_inner(
        &self,
        request: AdoptSemanticTake,
        target: crate::contracts::EntityMediaTarget,
        cancel: CancellationToken,
    ) -> Result<crate::contracts::EntityImageReceipt, AppError> {
        let (receipt, saved) = self
            .adopt_semantic_take_with_optional_save(request, Some(target), cancel)
            .await?;
        let saved = saved.ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        Ok(crate::contracts::EntityImageReceipt::new(
            receipt,
            saved.entity,
            saved.variant,
            saved.media_id,
            saved.media_path,
            saved.became_primary,
        ))
    }

    async fn adopt_semantic_take_with_optional_save(
        &self,
        request: AdoptSemanticTake,
        save_target: Option<crate::contracts::EntityMediaTarget>,
        cancel: CancellationToken,
    ) -> Result<(TransactionReceipt, Option<PreparedEntityImageMeta>), AppError> {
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
        let current_binding = crate::adoption_binding::read_adoption_binding(
            &workspace,
            &project,
            request.node(),
            &cancel,
        )
        .await?;
        let loaded = {
            let _lane = self.0.media.write_lock.lock().await;
            read_semantic_record(&workspace, project.as_str(), &task_id).await?
        };
        let Some(loaded) = loaded else {
            return Err(app_error("app.task_not_resumable"));
        };
        if loaded.record.node_key().as_ref() != Some(request.node()) {
            return Err(app_error("app.task_not_resumable"));
        }
        if !loaded.record.state.exposes_candidates() {
            return Err(app_error("app.task_not_resumable"));
        }
        let index = request.take().output_index();
        let adopted_target = adopted_candidate_target(
            current_binding.as_ref().map(|(binding, _)| binding),
        );
        let candidate = loaded
            .record
            .candidates
            .iter()
            .find(|candidate| candidate.index == index)
            .cloned()
            .ok_or_else(|| app_error("project_model.media_purged"))?;
        if candidate.discarded {
            return Err(app_error("project_model.media_purged"));
        }
        if candidate.is_expired(&loaded.record, adopted_target, now_milliseconds()) {
            return Err(app_error("project_model.media_purged"));
        }
        let node = request.node().id().as_str().to_owned();
        let other_node_records = {
            let _lane = self.0.media.write_lock.lock().await;
            load_other_semantic_node_records(
                &workspace,
                project.as_str(),
                request.node(),
                &loaded.record.task_id,
                &cancel,
            )
            .await?
        };
        let binding_candidate = current_binding.as_ref().and_then(|(binding, _)| {
            std::iter::once(&loaded.record)
                .chain(
                    other_node_records
                        .iter()
                        .map(|(_, record)| &record.record),
                )
                .find(|record| record.task_id == binding.task_id)
                .and_then(|record| {
                    record
                        .candidates
                        .iter()
                        .find(|candidate| candidate.index == binding.output_index)
                        .cloned()
                })
        });
        let mut demoted_takes = collect_demoted_semantic_takes(
            &loaded,
            &other_node_records,
            current_binding.as_ref().map(|(binding, _)| binding),
            index,
        );
        let result_paths = crate::semantic_canvas::result_paths_in(
            request.node().scope(),
            request.node().id(),
        )?;
        let result_json = result_paths[0].clone();
        let result_markdown = result_paths[1].clone();
        let existing_output = read_output_source(&workspace, &result_json, &cancel).await?;
        if let Some((_, owner, _)) = &existing_output
            && owner != &node
        {
            return Err(app_error("project_model.output_owner_conflict"));
        }
        let managed_result_json_revision = match (&existing_output, &binding_candidate) {
            (Some((source, owner, revision)), Some(candidate))
                if owner == &node && candidate.text_path.is_none() =>
            {
                match WorkspacePath::parse(source) {
                    Ok(source_path)
                        if candidate_owns_output_path(&node, candidate, &source_path) =>
                    {
                        match read_verified_candidate_path(
                            &workspace,
                            &source_path,
                            candidate,
                            &cancel,
                        )
                        .await
                        {
                            Ok(Some(_)) => Some(revision.clone()),
                            Ok(None) => None,
                            Err(error) if error.code().as_str() == "app.conflict" => None,
                            Err(error) => return Err(error),
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let managed_result_markdown_revision = managed_text_result_revision(
            &workspace,
            binding_candidate.as_ref(),
            &result_markdown,
            &cancel,
        )
        .await?;
        let snapshot = semantic.snapshot();
        let row = snapshot
            .core()
            .row_in_scope(request.node().scope(), request.node().id().as_str())
            .ok_or_else(|| app_error("app.not_found"))?;
        if row.generation_kind().is_none() {
            return Err(app_error("app.not_found"));
        }
        if row.generation_locked() {
            return Err(app_error("app.node_locked"));
        }
        let (staged, candidate_bytes, candidate_revision) =
            match read_candidate_bytes(&workspace, &node, &candidate, &cancel).await {
                Ok(found) => found,
                Err(error)
                    if candidate.text_path.is_some()
                        && error.code().as_str() == "project_model.media_purged" =>
                {
                    match read_verified_candidate_path(
                        &workspace,
                        &result_markdown,
                        &candidate,
                        &cancel,
                    )
                    .await?
                    {
                        Some((bytes, revision)) => (result_markdown.clone(), bytes, revision),
                        None => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            };
        let prepared_entity_save = match save_target.as_ref() {
            Some(target) => {
                if candidate.text_path.is_some() {
                    return Err(app_error("app.entity_media_incompatible_target"));
                }
                let verified_extension = detect_verified_image_extension(&candidate_bytes)
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?;
                let validated = ValidatedImageBytes {
                    bytes: candidate_bytes.clone(),
                    extension: verified_extension,
                    default_name: row.display_name().to_owned(),
                };
                Some(
                    build_entity_image_patches(
                        &workspace,
                        snapshot.core(),
                        &validated,
                        target,
                        &cancel,
                    )
                    .await?,
                )
            }
            None => None,
        };
        let candidate_trash = semantic_trash_id(&staged);
        let mut patches = Vec::new();
        let mut result_json_replaced = false;
        let new_output = if candidate.text_path.is_some() {
            let expected = expected_output_revision_for_adoption(
                &workspace,
                &loaded.record,
                &result_markdown,
                managed_result_markdown_revision.as_ref(),
                &cancel,
            )
            .await?;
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
            let delete_revision = if stored_output_baseline(&loaded.record, &result_json)
                .is_some_and(|baseline| baseline.revision.is_some())
            {
                expected_output_revision_for_adoption(
                    &workspace,
                    &loaded.record,
                    &result_json,
                    managed_result_json_revision.as_ref(),
                    &cancel,
                )
                .await?
            } else {
                managed_result_json_revision.clone()
            };
            if let Some(revision) = delete_revision {
                patches.push(ProjectPatch::delete(result_json.clone(), revision));
                result_json_replaced = true;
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
            if output_owner_conflict(
                &workspace,
                request.node().scope(),
                &node,
                output_path.as_str(),
                &cancel,
            )
            .await?
            {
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
            let expected = expected_output_revision_for_adoption(
                &workspace,
                &loaded.record,
                &result_json,
                managed_result_json_revision.as_ref(),
                &cancel,
            )
            .await?;
            patches.push(ProjectPatch::write(
                result_json.clone(),
                output_record_bytes(&node, output_path.as_str())?,
                expected,
            ));
            result_json_replaced = true;
            let delete_revision = if stored_output_baseline(&loaded.record, &result_markdown)
                .is_some_and(|baseline| baseline.revision.is_some())
            {
                expected_output_revision_for_adoption(
                    &workspace,
                    &loaded.record,
                    &result_markdown,
                    managed_result_markdown_revision.as_ref(),
                    &cancel,
                )
                .await?
            } else {
                managed_result_markdown_revision.clone()
            };
            if let Some(revision) = delete_revision {
                patches.push(ProjectPatch::delete(result_markdown.clone(), revision));
            }
            Some(output_path)
        };
        if result_json_replaced && let Some((old_source, _, _)) = existing_output {
            let old_path = WorkspacePath::parse(&old_source)?;
            if new_output.as_ref() != Some(&old_path)
                && old_path != staged
                && !superseded_output_is_referenced(
                    &workspace,
                    &semantic,
                    &old_path,
                    &[result_json, result_markdown.clone()],
                    &cancel,
                )
                .await?
            {
                let old_output_candidate = demoted_takes
                    .iter()
                    .find(|demoted| {
                        candidate_owns_output_path(&node, &demoted.candidate, &old_path)
                    })
                    .map(|demoted| {
                        format!("{}:{}", demoted.record_task_id, demoted.candidate.index)
                    });
                let moved_output = append_superseded_output_trash(
                    &workspace,
                    &node,
                    &old_path,
                    old_output_candidate,
                    &cancel,
                    &mut patches,
                )
                .await?;
                if let Some(trash_file) = moved_output {
                    for demoted in &mut demoted_takes {
                        if candidate_owns_output_path(&node, &demoted.candidate, &old_path) {
                            demoted.new_path = Some(trash_file.clone());
                        }
                    }
                }
            }
        }
        if demoted_takes
            .iter()
            .any(|demoted| demoted.candidate.text_path.is_some())
        {
            let result_markdown_bytes = match workspace.read(&result_markdown, &cancel).await {
                Ok(content) => Some(content.into_parts().0),
                Err(WorkspaceError::NotFound) => None,
                Err(error) => return Err(error.into()),
            };
            let file_name = result_markdown
                .as_str()
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| app_error("app.invalid_path"))?;
            let removed_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
            for demoted in demoted_takes
                .iter_mut()
                .filter(|demoted| demoted.candidate.text_path.is_some())
            {
                let matching_bytes = result_markdown_bytes.as_ref().and_then(|bytes| {
                    verify_candidate_bytes(&demoted.candidate, bytes)
                        .is_ok()
                        .then(|| bytes.clone())
                });
                let old_text_bytes = match matching_bytes {
                    Some(bytes) => bytes,
                    None => {
                        match read_candidate_bytes(
                            &workspace,
                            &node,
                            &demoted.candidate,
                            &cancel,
                        )
                        .await
                        {
                            Ok((_, bytes, _)) => bytes,
                            Err(error)
                                if matches!(
                                    error.code().as_str(),
                                    "project_model.media_purged" | "app.conflict"
                                ) =>
                            {
                                logging::warn!(
                                    error.code = %error.code().as_str(),
                                    "app.semantic_candidate_demotion_skipped"
                                );
                                demoted.skip_record_update = true;
                                continue;
                            }
                            Err(error) => return Err(error),
                        }
                    }
                };
                let trash = TrashId::new();
                create_semantic_trash_directories(&workspace, &trash).await?;
                let trash_file = semantic_trash_file_path(&trash, file_name)?;
                let record = SemanticTrashEntryRecord {
                    version: 1,
                    original_path: result_markdown.as_str(),
                    blake3: blake3::hash(&old_text_bytes).to_hex().to_string(),
                    size: old_text_bytes.len() as u64,
                    reason: TrashReason::TakeSuperseded,
                    removed_at: removed_at.clone(),
                    symbol: Some(&node),
                    candidate: Some(format!(
                        "{}:{}",
                        demoted.record_task_id, demoted.candidate.index
                    )),
                };
                let encoded = serde_json::to_vec_pretty(&record)
                    .map_err(|_| app_error("app.worker_failed"))?;
                patches.push(ProjectPatch::write(
                    trash_file.clone(),
                    old_text_bytes,
                    None,
                ));
                patches.push(ProjectPatch::write(
                    trash_entry_path(&trash)?,
                    encoded,
                    None,
                ));
                demoted.new_path = Some(trash_file);
            }
        }
        let mut demotions_by_record: HashMap<String, Vec<SemanticCandidateDemotion>> =
            HashMap::new();
        for demoted in &demoted_takes {
            if demoted.skip_record_update {
                continue;
            }
            let path = match &demoted.new_path {
                Some(path) => path.clone(),
                None => WorkspacePath::parse(&demoted.candidate.path)?,
            };
            demotions_by_record
                .entry(demoted.record_task_id.clone())
                .or_default()
                .push(SemanticCandidateDemotion {
                    candidate_index: demoted.candidate.index,
                    path,
                });
        }
        let binding_path =
            crate::adoption_binding::AdoptedNodeBinding::path_for_key(request.node())?;
        let binding_revision = crate::adoption_binding::read_adoption_binding_revision(
            &workspace,
            request.node(),
            &cancel,
        )
        .await?;
        if binding_revision.is_none() {
            create_semantic_directory(
                &workspace,
                &WorkspacePath::parse(crate::adoption_binding::ADOPTION_BINDING_DIRECTORY)?,
            )
            .await?;
        }
        let binding = crate::adoption_binding::AdoptedNodeBinding {
            version: crate::adoption_binding::ADOPTION_BINDING_VERSION,
            project_id: project.as_str().to_owned(),
            node_id: request.node().id().as_str().to_owned(),
            scope: request.node().scope().to_string(),
            task_id: task_id.as_str().to_owned(),
            output_index: index,
        };
        let binding_bytes = crate::adoption_binding::encode_adoption_binding(&binding)?;
        patches.push(ProjectPatch::write(
            binding_path,
            binding_bytes,
            binding_revision,
        ));
        let saved_meta = if let Some(prepared) = prepared_entity_save {
            patches.extend(prepared.patches);
            Some(prepared.meta)
        } else {
            None
        };
        let mut transaction =
            ProjectTransaction::new(request.epoch().clone()).with_patches(patches);
        if save_target.is_none()
            && matches!(
                request.node().scope(),
                project_model::SymbolScope::Scratch(_)
            )
        {
            transaction = transaction.without_undo();
        }
        let receipt = self
            .commit_project_edit(transaction, cancel.clone())
            .await?;
        let store = SemanticTaskStore::restore(
            workspace.clone(),
            runtime_id,
            Arc::clone(&self.0.media),
            project.clone(),
            request.epoch().clone(),
            task_id,
            loaded.clone(),
        )?;
        let adopted_output = new_output
            .clone()
            .unwrap_or_else(|| result_markdown.clone());
        let adopted = store.mark_adopted(index, &adopted_output, &cancel).await;
        let adopted_ok = adopted.is_ok();
        log_semantic_terminal(adopted);
        if adopted_ok {
            store.dismiss_superseded_records(self).await;
        }
        let demoted_expires_at_milliseconds = semantic_candidate_expiry(now_milliseconds());
        for (record_task_id, updates) in &demotions_by_record {
            if record_task_id == &loaded.record.task_id {
                log_semantic_terminal(
                    store
                        .mark_demoted(updates, demoted_expires_at_milliseconds, &cancel)
                        .await,
                );
                continue;
            }
            let Some((demoted_task_id, demoted_loaded)) = other_node_records
                .iter()
                .find(|(_, record)| record.record.task_id == record_task_id.as_str())
            else {
                continue;
            };
            match SemanticTaskStore::restore(
                workspace.clone(),
                runtime_id,
                Arc::clone(&self.0.media),
                project.clone(),
                request.epoch().clone(),
                demoted_task_id.clone(),
                demoted_loaded.clone(),
            ) {
                Ok(demoted_store) => log_semantic_terminal(
                    demoted_store
                        .mark_demoted(updates, demoted_expires_at_milliseconds, &cancel)
                        .await,
                ),
                Err(error) => log_semantic_terminal(Err(error)),
            }
        }
        {
            let _event = self.0.media.candidate_events_lock.lock().await;
            if let Ok(current) = self.semantic_project()
                && current.epoch() == request.epoch()
            {
                let version = current.snapshot().version();
                let full_takes = {
                    let _lane = self.0.media.write_lock.lock().await;
                    semantic_node_candidate_takes(
                        &workspace,
                        &project,
                        request.node(),
                        &CancellationToken::new(),
                    )
                    .await
                };
                let candidates = match full_takes {
                    Ok(candidates) => candidates,
                    Err(error) => {
                        logging::warn!(
                            error.code = %error.code(),
                            "app.semantic_task_record_skipped"
                        );
                        match store.candidates(&cancel).await {
                            Ok(candidates) => candidates,
                            Err(error) => {
                                logging::warn!(
                                    error.code = %error.code(),
                                    "app.semantic_task_record_skipped"
                                );
                                Vec::new()
                            }
                        }
                    }
                };
                let mut app_state = self.state();
                app_state.emit(AppEvent::SemanticCandidatesChanged {
                    project: project.clone(),
                    epoch: request.epoch().session(),
                    version,
                    node: request.node().clone(),
                    candidates,
                });
            }
        }
        Ok((receipt, saved_meta))
    }

    pub(crate) async fn save_entity_image_inner(
        &self,
        request: crate::contracts::SaveEntityImageRequest,
        cancel: CancellationToken,
    ) -> Result<crate::contracts::EntityImageReceipt, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        self.state().available()?;
        let (workspace, semantic) = self.semantic_workspace()?;
        if request.epoch().project() != semantic.epoch().project()
            || request.epoch().session() != semantic.epoch().session()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        let snapshot = semantic.snapshot();
        let project = semantic.manifest().id().clone();
        let source_node = request.source().node().clone();
        let node_row = snapshot
            .core()
            .row_in_scope(source_node.scope(), source_node.id().as_str())
            .ok_or_else(|| app_error("app.not_found"))?;
        let default_name = node_row.display_name().to_owned();
        let validated = match request.source() {
            crate::contracts::EntityImageSource::Candidate { node, take } => {
                let task_id = take.task().clone();
                let loaded = {
                    let _lane = self.0.media.write_lock.lock().await;
                    read_semantic_record(&workspace, project.as_str(), &task_id).await?
                };
                let Some(loaded) = loaded else {
                    return Err(app_error("app.task_not_resumable"));
                };
                if loaded.record.node_key().as_ref() != Some(&node)
                    || !loaded.record.state.exposes_candidates()
                {
                    return Err(app_error("app.task_not_resumable"));
                }
                let binding = crate::adoption_binding::read_adoption_binding(
                    &workspace,
                    &project,
                    &node,
                    &cancel,
                )
                .await?;
                let adopted =
                    adopted_candidate_target(binding.as_ref().map(|(binding, _)| binding));
                let index = take.output_index();
                let candidate = loaded
                    .record
                    .candidates
                    .iter()
                    .find(|candidate| candidate.index == index)
                    .cloned()
                    .ok_or_else(|| app_error("project_model.media_purged"))?;
                if candidate.discarded {
                    return Err(app_error("project_model.media_purged"));
                }
                if candidate.is_expired(&loaded.record, adopted, now_milliseconds()) {
                    return Err(app_error("project_model.media_purged"));
                }
                if candidate.text_path.is_some() {
                    return Err(app_error("app.entity_media_incompatible_target"));
                }
                let (_, bytes, _) =
                    read_candidate_bytes(&workspace, node.id().as_str(), &candidate, &cancel)
                        .await?;
                let verified_extension = detect_verified_image_extension(&bytes)
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?;
                ValidatedImageBytes {
                    bytes,
                    extension: verified_extension,
                    default_name,
                }
            }
            crate::contracts::EntityImageSource::AdoptedOutput {
                node,
                expected_result_revision,
            } => {
                let result_json =
                    crate::semantic_canvas::result_path_for_key(&node, "json")?;
                let existing_output = read_output_source(&workspace, &result_json, &cancel).await?;
                let Some((media_source, owner, result_revision)) = existing_output else {
                    return Err(app_error("app.not_found"));
                };
                if owner != node.id().as_str() {
                    return Err(app_error("project_model.output_owner_conflict"));
                }
                if &result_revision != expected_result_revision {
                    return Err(app_error("project_model.revision_conflict"));
                }
                let media_path = WorkspacePath::parse(&media_source)?;
                let (bytes, _) = workspace
                    .read(&media_path, &cancel)
                    .await
                    .map_err(|error| match error {
                        WorkspaceError::NotFound => app_error("project_model.media_purged"),
                        error => error.into(),
                    })?
                    .into_parts();
                let verified_extension = detect_verified_image_extension(&bytes)
                    .ok_or_else(|| app_error("project_model.invalid_schema"))?;
                ValidatedImageBytes {
                    bytes,
                    extension: verified_extension,
                    default_name,
                }
            }
        };

        let prepared = build_entity_image_patches(
            &workspace,
            snapshot.core(),
            &validated,
            request.target(),
            &cancel,
        )
        .await?;
        let transaction =
            ProjectTransaction::new(request.epoch().clone()).with_patches(prepared.patches);
        let receipt = self
            .commit_project_edit(transaction, cancel.clone())
            .await?;
        Ok(crate::contracts::EntityImageReceipt::new(
            receipt,
            prepared.meta.entity,
            prepared.meta.variant,
            prepared.meta.media_id,
            prepared.meta.media_path,
            prepared.meta.became_primary,
        ))
    }

    pub(crate) async fn external_semantic_output_exists(
        &self,
        epoch: ProjectEpoch,
        node: NodeKey,
        cancel: &CancellationToken,
    ) -> Result<bool, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        if epoch.project() != semantic.epoch().project()
            || epoch.session() != semantic.epoch().session()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        let result_json = crate::semantic_canvas::result_path_for_key(&node, "json")?;
        Ok(read_output_source(&workspace, &result_json, cancel)
            .await?
            .is_some())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each verified download attribute is part of the adoption contract"
    )]
    pub(crate) async fn adopt_external_semantic_output(
        &self,
        epoch: ProjectEpoch,
        node: NodeKey,
        expected_media_type: plugins::PluginMediaType,
        staged_path: std::path::PathBuf,
        mime_type: String,
        sha256_hex: String,
        provenance: ExternalOutputProvenance,
        overwrite_confirmed: bool,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        {
            let state = self.state();
            state.available()?;
        }
        let (workspace, semantic) = self.semantic_workspace()?;
        if epoch.project() != semantic.epoch().project()
            || epoch.session() != semantic.epoch().session()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        let snapshot = semantic.snapshot();
        let row = snapshot
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
            .ok_or_else(|| app_error("app.not_found"))?;
        let expected_kind = match expected_media_type {
            plugins::PluginMediaType::Image => GenerationKind::Image,
            plugins::PluginMediaType::Video => GenerationKind::Video,
            plugins::PluginMediaType::Audio => GenerationKind::Audio,
        };
        if row.generation_kind() != Some(expected_kind) {
            return Err(app_error("project_model.invalid_parameter"));
        }
        if row.generation_locked() {
            return Err(app_error("app.node_locked"));
        }
        let node_name = node.id().as_str().to_owned();
        let result_json = crate::semantic_canvas::result_path_for_key(&node, "json")?;
        let existing_output = read_output_source(&workspace, &result_json, &cancel).await?;
        if let Some((_, owner, _)) = &existing_output
            && owner != &node_name
        {
            return Err(app_error("project_model.output_owner_conflict"));
        }
        if existing_output.is_some() && !overwrite_confirmed {
            return Err(app_error("app.conflict"));
        }
        let extension = extension_for_mime(&mime_type);
        let output_path = semantic_output_path(&node_name, &sha256_hex, extension)?;
        if output_owner_conflict(
            &workspace,
            node.scope(),
            &node_name,
            output_path.as_str(),
            &cancel,
        )
        .await?
        {
            return Err(app_error("project_model.output_owner_conflict"));
        }
        let outputs_dir = WorkspacePath::parse("media/outputs")?;
        if let Err(error) = workspace.create_directory(&outputs_dir).await
            && !matches!(error, WorkspaceError::AlreadyExists)
        {
            return Err(error.into());
        }
        let temp_name = format!(
            "media/outputs/.bridge-{}.{extension}",
            uuid::Uuid::new_v4().as_simple()
        );
        let temp_path = WorkspacePath::parse(&temp_name)?;
        let imported = workspace
            .import_external_with_limit(
                &staged_path,
                &temp_path,
                workspace::MAX_TRUSTED_IMPORT_BYTES,
                &cancel,
            )
            .await?;
        let imported_revision = imported.revision().clone();
        let commit_result: Result<TransactionReceipt, AppError> = async {
            let mut patches = Vec::new();
            match workspace.stat(&output_path).await? {
                Some(entry) if entry.entry_type() == EntryType::File => {
                    let existing_revision = match workspace
                        .read_limited(&output_path, workspace::MAX_TRUSTED_IMPORT_BYTES, &cancel)
                        .await
                    {
                        Ok(existing) => existing.into_parts().1,
                        Err(WorkspaceError::FileTooLarge) => return Err(app_error("app.conflict")),
                        Err(error) => return Err(error.into()),
                    };
                    if existing_revision != imported_revision {
                        return Err(app_error("app.conflict"));
                    }
                    patches.push(ProjectPatch::delete(temp_path.clone(), imported_revision));
                }
                Some(_) => {
                    return Err(app_error("project_model.output_owner_conflict"));
                }
                None => {
                    patches.push(ProjectPatch::move_file(
                        temp_path.clone(),
                        output_path.clone(),
                        imported_revision,
                    ));
                }
            }
            if let Some((old_source, _, _)) = &existing_output {
                let old_path = WorkspacePath::parse(old_source)?;
                if old_path != output_path
                    && !superseded_output_is_referenced(
                        &workspace,
                        &semantic,
                        &old_path,
                        std::slice::from_ref(&result_json),
                        &cancel,
                    )
                    .await?
                {
                    let _moved_output = append_superseded_output_trash(
                        &workspace,
                        &node_name,
                        &old_path,
                        None,
                        &cancel,
                        &mut patches,
                    )
                    .await?;
                }
            }
            let expected_json_revision = existing_output
                .as_ref()
                .map(|(_, _, revision)| revision.clone());
            patches.push(ProjectPatch::write(
                result_json.clone(),
                output_record_bytes_with_provenance(
                    &node_name,
                    output_path.as_str(),
                    Some(&provenance),
                )?,
                expected_json_revision,
            ));
            if let Some(binding_revision) = crate::adoption_binding::read_adoption_binding_revision(
                &workspace, &node, &cancel,
            )
            .await?
            {
                let binding_path =
                    crate::adoption_binding::AdoptedNodeBinding::path_for_key(&node)?;
                patches.push(ProjectPatch::delete(binding_path, binding_revision));
            }
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            self.commit_project_edit(transaction, cancel.clone()).await
        }
        .await;
        let receipt = match commit_result {
            Ok(receipt) => receipt,
            Err(error) => {
                if let Ok(target) = workspace.prepare_deletion(&temp_path, false).await
                    && workspace.remove(target.confirmed_by_user()).await.is_err()
                {
                    logging::debug!("app.bridge_temp_cleanup_after_failed_commit_skipped");
                }
                return Err(error);
            }
        };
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
        let symbol = SymbolId::parse(node).map_err(|_| app_error("app.not_found"))?;
        let row = snapshot
            .symbols()
            .find(|row| {
                row.root() == &symbol
                    && row.members().is_empty()
                    && row.category() == SymbolCategory::GenerationNode
            })
            .ok_or_else(|| app_error("app.not_found"))?;
        if row.generation_kind().is_none() {
            return Err(app_error("app.not_found"));
        }
        if row.generation_locked() {
            return Err(app_error("app.node_locked"));
        }
        let result_paths = crate::semantic_canvas::result_paths_in(row.scope(), &symbol)?;
        let result_json = result_paths[0].clone();
        let result_markdown = result_paths[1].clone();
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
                if output_owner_conflict(
                    &workspace,
                    row.scope(),
                    node,
                    output_path.as_str(),
                    &cancel,
                )
                .await?
                {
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
                let _moved_output = append_superseded_output_trash(
                    &workspace,
                    node,
                    &old_path,
                    None,
                    &cancel,
                    &mut patches,
                )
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
            "app.semantic_task_record_update_failed"
        );
    }
}

fn verify_candidate_bytes(
    candidate: &StoredSemanticCandidate,
    bytes: &[u8],
) -> Result<(), AppError> {
    let digest = blake3::hash(bytes).to_hex().to_string();
    if bytes.len() as u64 != candidate.size || digest != candidate.hash {
        return Err(app_error("app.conflict"));
    }
    Ok(())
}

async fn read_verified_candidate_path(
    workspace: &Workspace,
    path: &WorkspacePath,
    candidate: &StoredSemanticCandidate,
    cancel: &CancellationToken,
) -> Result<Option<(Vec<u8>, FileRevision)>, AppError> {
    let content = match workspace.read(path, cancel).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let (bytes, revision) = content.into_parts();
    verify_candidate_bytes(candidate, &bytes)?;
    Ok(Some((bytes, revision)))
}

async fn read_candidate_bytes(
    workspace: &Workspace,
    node: &str,
    candidate: &StoredSemanticCandidate,
    cancel: &CancellationToken,
) -> Result<(WorkspacePath, Vec<u8>, FileRevision), AppError> {
    let recorded = WorkspacePath::parse(&candidate.path)?;
    let mut conflict = None;
    match read_verified_candidate_path(workspace, &recorded, candidate, cancel).await {
        Ok(Some((bytes, revision))) => return Ok((recorded, bytes, revision)),
        Ok(None) => {}
        Err(error) if error.code().as_str() == "app.conflict" => conflict = Some(error),
        Err(error) => return Err(error),
    }
    let output = semantic_output_path(
        node,
        &candidate.hash,
        extension_for_mime(&candidate.mime_type),
    )?;
    match read_verified_candidate_path(workspace, &output, candidate, cancel).await {
        Ok(Some((bytes, revision))) => return Ok((output, bytes, revision)),
        Ok(None) => {}
        Err(error) if error.code().as_str() == "app.conflict" => conflict = Some(error),
        Err(error) => return Err(error),
    }
    for stored in stored_trash_entries(workspace, cancel).await? {
        let entry = &stored.entry;
        if entry.symbol() != Some(node)
            || entry.blake3() != candidate.hash
            || entry.size() != candidate.size
        {
            continue;
        }
        let path = entry.file_path()?;
        match read_verified_candidate_path(workspace, &path, candidate, cancel).await {
            Ok(Some((bytes, revision))) => return Ok((path, bytes, revision)),
            Ok(None) => {}
            Err(error) if error.code().as_str() == "app.conflict" => conflict = Some(error),
            Err(error) => return Err(error),
        }
    }
    match conflict {
        Some(error) => Err(error),
        None => Err(app_error("project_model.media_purged")),
    }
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
        if mentions_media_path(&text, path.as_str()) {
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
    candidate: Option<String>,
    cancel: &CancellationToken,
    patches: &mut Vec<ProjectPatch>,
) -> Result<Option<WorkspacePath>, AppError> {
    if !old_path.as_str().starts_with(SEMANTIC_OUTPUTS_DIRECTORY) {
        return Ok(None);
    }
    let content = match workspace.read(old_path, cancel).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => return Ok(None),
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
        candidate,
    };
    let encoded = serde_json::to_vec_pretty(&record).map_err(|_| app_error("app.worker_failed"))?;
    patches.push(ProjectPatch::move_file(
        old_path.clone(),
        trash_file.clone(),
        revision,
    ));
    patches.push(ProjectPatch::write(
        trash_entry_path(&trash)?,
        encoded,
        None,
    ));
    Ok(Some(trash_file))
}

async fn current_revision(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<FileRevision>, AppError> {
    match workspace.stat(path).await {
        Ok(Some(info)) if info.entry_type() == EntryType::File => {}
        Ok(_) | Err(WorkspaceError::NotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let content = workspace.read(path, cancel).await?;
    let (_, revision) = content.into_parts();
    Ok(Some(revision))
}

impl SemanticTaskStore {
    async fn mark_adopted(
        &self,
        index: u32,
        adopted_path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        let mut state = self.inner.lock().await;
        if matches!(state.record.state, SemanticTaskState::Adopted)
            && state.record.candidates.iter().any(|candidate| {
                candidate.index == index
                    && candidate.adopted
                    && candidate.path == adopted_path.as_str()
            })
        {
            return Ok(());
        }
        state.record.state = SemanticTaskState::Adopted;
        state.record.error_code = None;
        for candidate in &mut state.record.candidates {
            if candidate.index == index {
                candidate.adopted = true;
                candidate.path = adopted_path.as_str().to_owned();
                if candidate.text_path.is_some() {
                    candidate.text_path = Some(candidate.path.clone());
                }
            }
        }
        self.persist_locked(&mut state, cancel).await
    }

    async fn mark_demoted(
        &self,
        updates: &[SemanticCandidateDemotion],
        expires_at_milliseconds: i64,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        let mut state = self.inner.lock().await;
        let mut changed = false;
        for candidate in &mut state.record.candidates {
            let Some(update) = updates
                .iter()
                .find(|update| update.candidate_index == candidate.index)
            else {
                continue;
            };
            candidate.adopted = false;
            candidate.path = update.path.as_str().to_owned();
            if candidate.text_path.is_some() {
                candidate.text_path = Some(candidate.path.clone());
            }
            candidate.expires_at_milliseconds = expires_at_milliseconds;
            changed = true;
        }
        if !changed {
            return Ok(());
        }
        self.persist_locked(&mut state, cancel).await
    }
}

const STALENESS_ATTEMPTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StaleReason {
    PromptChanged,
    ParamsOrModelChanged,
    ReferenceMediaChanged,
    UpstreamOutputChanged,
    UnknownChange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeStaleness {
    Fresh,
    PossiblyStale { reasons: Vec<StaleReason> },
    Indeterminate,
}

impl NodeStaleness {
    pub fn is_stale(&self) -> bool {
        matches!(self, Self::PossiblyStale { .. })
    }

    pub fn reasons(&self) -> &[StaleReason] {
        match self {
            Self::PossiblyStale { reasons } => reasons,
            Self::Fresh | Self::Indeterminate => &[],
        }
    }
}

struct CurrentRecipe {
    prompt: Option<String>,
    provider: String,
    parameters: BTreeMap<String, String>,
    sources: Vec<(String, Option<String>)>,
    upstream_text_changed: bool,
}

impl CurrentRecipe {
    fn from_prepared(
        prepared: &PreparedSemanticRequest,
        engine: StoredSemanticEngine,
        sources: Vec<(String, Option<String>)>,
        upstream_text_changed: bool,
    ) -> Self {
        let plan = prepared.plan();
        let prompt = match engine {
            StoredSemanticEngine::Media => plan.rendered_prompt().map(str::to_owned),
            StoredSemanticEngine::Text => Some(text_plan_body(plan.prompt())),
        };
        Self {
            prompt,
            provider: prepared.provider().provider_id().to_owned(),
            parameters: plan
                .params()
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            sources,
            upstream_text_changed,
        }
    }
}

fn slot_media_sources(
    core: &project_model::SemanticSnapshot,
    scope: &SymbolScope,
    plan: &CompilePlan,
) -> Option<Vec<(String, Option<String>)>> {
    let mut sources = Vec::new();
    for slot in plan.slots() {
        let path = match slot.source() {
            SlotSource::Media { path, .. } => path.clone(),
            SlotSource::Marker { address } => {
                let target = Target::parse(address).ok()?;
                let resolved = resolve_in_scope(core, scope, &target).ok()?;
                resolved.media()?.path().to_owned()
            }
            SlotSource::TextOutput { .. } => continue,
            _ => return None,
        };
        sources.push((path, slot.digest().map(str::to_owned)));
    }
    Some(sources)
}

fn text_plan_body(parts: &[PromptPart]) -> String {
    let mut body = String::new();
    for part in parts {
        match part {
            PromptPart::Text(value) => body.push_str(value),
            PromptPart::Language(language) => {
                body.push_str("\nLanguage: ");
                body.push_str(language);
            }
            PromptPart::Slot(_) => body.push('\n'),
            _ => {}
        }
    }
    body
}

fn same_words(left: &str, right: &str) -> bool {
    left.split_whitespace().eq(right.split_whitespace())
}

fn is_pixel_size(value: &str) -> bool {
    value.split_once(['x', 'X', '*']).is_some_and(|(width, height)| {
        width.trim().parse::<u32>().is_ok() && height.trim().parse::<u32>().is_ok()
    })
}

fn parameter_changed(recorded: &Value, current: &str) -> bool {
    match recorded {
        Value::String(recorded) => {
            is_pixel_size(recorded) == is_pixel_size(current)
                && !recorded.eq_ignore_ascii_case(current)
        }
        Value::Number(recorded) => match (recorded.as_f64(), current.parse::<f64>()) {
            (Some(recorded), Ok(current)) => (recorded - current).abs() > 1e-6,
            _ => false,
        },
        Value::Bool(recorded) => current
            .parse::<bool>()
            .is_ok_and(|current| current != *recorded),
        Value::Null | Value::Array(_) | Value::Object(_) => false,
    }
}

fn stale_reasons(record: &SemanticTaskRecord, current: &CurrentRecipe) -> Vec<StaleReason> {
    let mut reasons = Vec::new();
    if current
        .prompt
        .as_deref()
        .is_some_and(|prompt| !same_words(prompt, &record.request.compiled_text))
    {
        reasons.push(StaleReason::PromptChanged);
    }
    let model_changed = record.provider.provider_id != current.provider
        || current
            .parameters
            .get("model")
            .is_some_and(|model| model != &record.model);
    let parameters_changed = record.request.parameters.as_object().is_some_and(|recorded| {
        recorded
            .iter()
            .filter(|(name, _)| !matches!(name.as_str(), "provider" | "model"))
            .any(|(name, value)| {
                current
                    .parameters
                    .get(name)
                    .is_some_and(|current| parameter_changed(value, current))
            })
    });
    if model_changed || parameters_changed {
        reasons.push(StaleReason::ParamsOrModelChanged);
    }
    let recorded_digests = record
        .sources
        .iter()
        .map(|source| source.digest.as_deref())
        .collect::<Vec<_>>();
    let current_digests = current
        .sources
        .iter()
        .map(|(_, digest)| digest.as_deref())
        .collect::<Vec<_>>();
    let mut upstream_changed =
        current.upstream_text_changed && reasons.contains(&StaleReason::PromptChanged);
    if recorded_digests != current_digests {
        let changed_paths = record
            .sources
            .iter()
            .filter(|source| !current_digests.contains(&source.digest.as_deref()))
            .map(|source| source.path.as_str())
            .chain(
                current
                    .sources
                    .iter()
                    .filter(|(_, digest)| !recorded_digests.contains(&digest.as_deref()))
                    .map(|(path, _)| path.as_str()),
            )
            .collect::<Vec<_>>();
        let is_output = |path: &&str| {
            path.strip_prefix(SEMANTIC_OUTPUTS_DIRECTORY)
                .is_some_and(|rest| rest.starts_with('/'))
        };
        if changed_paths.is_empty() || !changed_paths.iter().all(is_output) {
            reasons.push(StaleReason::ReferenceMediaChanged);
        }
        upstream_changed |= changed_paths.iter().any(is_output);
    }
    if upstream_changed {
        reasons.push(StaleReason::UpstreamOutputChanged);
    }
    reasons
}

fn adopted_before_rename(record: &SemanticTaskRecord, output_index: u32) -> bool {
    record
        .candidates
        .iter()
        .find(|candidate| candidate.index == output_index)
        .and_then(|candidate| candidate.path.rsplit('/').next())
        .is_some_and(|file_name| {
            !file_name.starts_with(&format!("{}-", record.node))
                && file_name != format!("{}.md", record.node)
        })
}

fn recorded_staleness(
    record: &SemanticTaskRecord,
    output_index: u32,
    fingerprint_matches: bool,
    current: &CurrentRecipe,
) -> NodeStaleness {
    if fingerprint_matches {
        return NodeStaleness::Fresh;
    }
    let mut reasons = stale_reasons(record, current);
    if reasons.is_empty() {
        if adopted_before_rename(record, output_index) {
            return NodeStaleness::Indeterminate;
        }
        reasons.push(StaleReason::UnknownChange);
    }
    NodeStaleness::PossiblyStale { reasons }
}

fn staleness_dependencies(
    snapshot: &SemanticSnapshot,
    node: &NodeKey,
    environment: &str,
) -> Result<blake3::Hash, AppError> {
    let core = snapshot.core();
    let row = core
        .row_in_scope(node.scope(), node.id().as_str())
        .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
    let mut hasher = blake3::Hasher::new();
    let mut add = |value: &str| {
        hasher.update(&value.len().to_le_bytes());
        hasher.update(value.as_bytes());
    };
    add(environment);
    let mut pending = vec![(row.file().to_owned(), true)];
    let mut visited = BTreeSet::new();
    while let Some((file, follow)) = pending.pop() {
        if !visited.insert(file.clone()) {
            continue;
        }
        add(&file);
        add(core.text(&file).unwrap_or_default());
        if !follow {
            continue;
        }
        for target in core.file_reference_targets(&file) {
            let Some(row) = target
                .root()
                .and_then(|root| core.resolve_row_in_scope(node.scope(), root.as_str()))
            else {
                continue;
            };
            let is_generation = row.category() == SymbolCategory::GenerationNode;
            pending.push((row.file().to_owned(), !is_generation));
            if is_generation
                && let Ok(results) =
                    crate::semantic_canvas::result_paths_in(row.scope(), row.root())
            {
                pending.extend(results.map(|result| (result.as_str().to_owned(), false)));
            }
        }
    }
    Ok(hasher.finalize())
}

async fn staleness_media_unchanged(
    workspace: &Workspace,
    media: &[(WorkspacePath, u64, SystemTime)],
) -> Result<bool, AppError> {
    for (path, size, modified) in media {
        let unchanged = workspace
            .stat(path)
            .await?
            .is_some_and(|info| info.size() == *size && info.modified() == *modified);
        if !unchanged {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn upstream_text_changed_after(
    workspace: &Workspace,
    core: &project_model::SemanticSnapshot,
    node: &NodeKey,
    created_at_milliseconds: i64,
) -> Result<bool, AppError> {
    let created_at = UNIX_EPOCH
        + Duration::from_millis(u64::try_from(created_at_milliseconds).unwrap_or_default());
    for dependency in core.dependencies_in(node) {
        let is_text = core
            .row_in_scope(dependency.scope(), dependency.id().as_str())
            .is_some_and(|row| row.generation_kind() == Some(GenerationKind::Text));
        if !is_text {
            continue;
        }
        let Ok(path) = crate::semantic_canvas::result_path_for_key(dependency, "md") else {
            continue;
        };
        if workspace
            .stat(&path)
            .await?
            .is_some_and(|info| info.modified() > created_at)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl AppHandle {
    pub async fn canvas_stale_nodes(
        &self,
        canvas: WorkspacePath,
        cancel: CancellationToken,
    ) -> Result<BTreeMap<NodeKey, NodeStaleness>, AppError> {
        let scope = crate::semantic_canvas::canvas_scope(&canvas)
            .ok_or_else(|| app_error("app.invalid_path"))?;
        let handle = self.clone();
        self.on_runtime(async move {
            let nodes = handle
                .capture_semantic_scope()?
                .snapshot()
                .core()
                .rows_in_scope(&scope)
                .filter(|row| {
                    row.category() == SymbolCategory::GenerationNode && row.members().is_empty()
                })
                .map(|row| NodeKey::new(row.scope().clone(), row.root().clone()))
                .collect::<Vec<_>>();
            handle.nodes_staleness(&nodes, &cancel).await
        })
        .await
    }

    pub async fn node_staleness_summary(
        &self,
        node: NodeKey,
        cancel: CancellationToken,
    ) -> Result<NodeStaleness, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let mut summary = handle
                .nodes_staleness(std::slice::from_ref(&node), &cancel)
                .await?;
            Ok(summary
                .remove(&node)
                .unwrap_or(NodeStaleness::Indeterminate))
        })
        .await
    }

    async fn nodes_staleness(
        &self,
        nodes: &[NodeKey],
        cancel: &CancellationToken,
    ) -> Result<BTreeMap<NodeKey, NodeStaleness>, AppError> {
        let mut attempt = 1;
        loop {
            match self.nodes_staleness_once(nodes, cancel).await {
                Err(error)
                    if attempt < STALENESS_ATTEMPTS
                        && error.code().as_str() == "project_model.stale_plan" =>
                {
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    async fn nodes_staleness_once(
        &self,
        nodes: &[NodeKey],
        cancel: &CancellationToken,
    ) -> Result<BTreeMap<NodeKey, NodeStaleness>, AppError> {
        let scope = self.capture_semantic_scope()?;
        let manifest = scope.snapshot().manifest();
        let environment = format!(
            "{}|{:?}|{:?}|{:?}|{:?}",
            scope.epoch().session(),
            self.0.settings.as_ref().map(|settings| settings.revision()),
            self.0
                .plugins
                .inventory()
                .map(|inventory| inventory.generation())
                .ok(),
            manifest.creative_defaults(),
            manifest.model_defaults(),
        );
        let project = manifest.id().clone();
        let mut summary = BTreeMap::new();
        for node in nodes {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let staleness = self
                .node_staleness(&scope, &project, node, &environment, cancel)
                .await?;
            summary.insert(node.clone(), staleness);
        }
        Ok(summary)
    }

    async fn node_staleness(
        &self,
        scope: &SemanticRunScope,
        project: &ProjectId,
        node: &NodeKey,
        environment: &str,
        cancel: &CancellationToken,
    ) -> Result<NodeStaleness, AppError> {
        let workspace = scope.workspace();
        let core = scope.snapshot().core();
        if core.node_state_in(node) != Some(project_model::NodeState::Ready) {
            return Ok(NodeStaleness::Indeterminate);
        }
        let Some((binding, _)) =
            crate::adoption_binding::read_adoption_binding(workspace, project, node, cancel)
                .await?
        else {
            return Ok(NodeStaleness::Indeterminate);
        };
        let dependencies = staleness_dependencies(scope.snapshot(), node, environment)?;
        let cached = self
            .0
            .media
            .staleness_cache()
            .get(node)
            .filter(|cached| {
                cached.dependencies == dependencies && cached.task_id == binding.task_id
            })
            .map(|cached| (cached.media.clone(), cached.staleness.clone()));
        if let Some((media, staleness)) = cached
            && staleness_media_unchanged(workspace, &media).await?
        {
            return Ok(staleness);
        }
        let Ok(task_id) = TaskId::parse(&binding.task_id) else {
            return Ok(NodeStaleness::Indeterminate);
        };
        let Ok(Some(loaded)) = read_semantic_record(workspace, project.as_str(), &task_id).await
        else {
            return Ok(NodeStaleness::Indeterminate);
        };
        let record = loaded.record;
        if record.node_key().as_ref() != Some(node) {
            return Ok(NodeStaleness::Indeterminate);
        }
        let prepared = match self.preview_semantic_generation(scope, node, cancel).await {
            Ok(PreparedSemanticGeneration::Ready(prepared)) => prepared,
            Ok(PreparedSemanticGeneration::Invalid(_)) => {
                return Ok(NodeStaleness::Indeterminate);
            }
            Err(error)
                if matches!(
                    error.code().as_str(),
                    "app.cancelled" | "project_model.stale_plan"
                ) =>
            {
                return Err(error);
            }
            Err(_) => return Ok(NodeStaleness::Indeterminate),
        };
        let plan = prepared.plan();
        if !plan.content_bound() {
            return Ok(NodeStaleness::Indeterminate);
        }
        let Some(sources) = slot_media_sources(core, node.scope(), plan) else {
            return Ok(NodeStaleness::Indeterminate);
        };
        let mut media = Vec::with_capacity(sources.len());
        for (path, _) in &sources {
            let path = WorkspacePath::parse(path)?;
            let Some(info) = workspace.stat(&path).await? else {
                return Ok(NodeStaleness::Indeterminate);
            };
            media.push((path, info.size(), info.modified()));
        }
        let fingerprint_matches = plan.matches_recorded(&record.fingerprint);
        let upstream_text_changed = !fingerprint_matches
            && upstream_text_changed_after(workspace, core, node, record.created_at_milliseconds)
                .await?;
        let current =
            CurrentRecipe::from_prepared(&prepared, record.engine, sources, upstream_text_changed);
        let staleness = recorded_staleness(
            &record,
            binding.output_index,
            fingerprint_matches,
            &current,
        );
        self.0.media.staleness_cache().insert(
            node.clone(),
            CachedStaleness {
                dependencies,
                task_id: binding.task_id,
                media,
                staleness: staleness.clone(),
            },
        );
        Ok(staleness)
    }
}

#[cfg(feature = "test-support")]
impl AppHandle {
    async fn semantic_test_run(
        &self,
        node: &NodeKey,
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
            .core()
            .row_in_scope(node.scope(), node.id().as_str())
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
        for path in crate::semantic_canvas::result_paths_in(node.scope(), node.id())? {
            let baseline = match workspace.read(&path, &CancellationToken::new()).await {
                Ok(content) => {
                    let (bytes, revision) = content.into_parts();
                    let digest = blake3::hash(&bytes).to_hex().to_string();
                    SemanticFileBaseline::new(path, Some(revision), Some(digest))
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
        node: NodeKey,
        attempt_id: TaskId,
        request: MediaRequest,
    ) -> Result<Vec<CandidateTake>, AppError> {
        let identity = self
            .live_semantic_media_identity(
                &request.selection().provider_id,
                &request.selection().model,
            )
            .await?;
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
        node: NodeKey,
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
mod provenance_tests {
    use super::*;

    #[derive(Deserialize)]
    struct ParsedRecord {
        version: u32,
        node: String,
        src: String,
        provenance: Option<ExternalOutputProvenance>,
    }

    fn provenance() -> ExternalOutputProvenance {
        ExternalOutputProvenance {
            source: "plugin.browser_bridge".to_owned(),
            plugin_id: "acme.browser".to_owned(),
            delivery_id: "delivery-1".to_owned(),
            origin: "https://example.com".to_owned(),
            digest_sha256: "digest".to_owned(),
            mime_type: "image/png".to_owned(),
            adopted_at_unix_ms: 1,
        }
    }

    #[test]
    fn legacy_output_records_without_provenance_still_deserialize() {
        let bytes = output_record_bytes("image-1", "media/outputs/image-1.png").expect("record");
        let parsed: ParsedRecord = serde_json::from_slice(&bytes).expect("legacy record");
        assert_eq!(parsed.version, 2);
        assert_eq!(parsed.node, "image-1");
        assert_eq!(parsed.src, "media/outputs/image-1.png");
        assert!(parsed.provenance.is_none());
        let value: Value = serde_json::from_slice(&bytes).expect("json");
        assert!(value.get("provenance").is_none());
    }

    #[test]
    fn provenance_records_round_trip_through_deserialization() {
        let expected = provenance();
        let bytes = output_record_bytes_with_provenance(
            "image-1",
            "media/outputs/image-1.png",
            Some(&expected),
        )
        .expect("record");
        let parsed: ParsedRecord = serde_json::from_slice(&bytes).expect("record");
        assert_eq!(parsed.provenance, Some(expected));
    }
}

#[cfg(test)]
mod staging_tests {
    use super::*;
    use providers::CheckpointFile;

    fn checkpoint_with_files(paths: &[&str]) -> MediaCheckpoint {
        let mut checkpoint = MediaCheckpoint::prepared("google", "plugin", "revision");
        checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
        checkpoint.files = paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                CheckpointFile::new(index, *path, 3, "hash", "image/png", Some(MediaType::Image))
            })
            .collect();
        checkpoint
    }

    #[test]
    fn result_snapshots_replace_stale_checkpoint_files() {
        let previous = checkpoint_with_files(&[".openflow/tasks/staging/old/0.png"]);
        let mut incoming = MediaCheckpoint::prepared("google", "plugin", "revision");
        incoming.stage = Some(SubmissionStage::ResultsAvailable);
        let merged = merge_checkpoint(Some(&previous), &incoming);
        assert!(merged.files.is_empty());
        assert!(merged.assets.is_empty());

        let mut accepted = MediaCheckpoint::prepared("google", "plugin", "revision");
        accepted.stage = Some(SubmissionStage::Accepted);
        let merged = merge_checkpoint(Some(&previous), &accepted);
        assert_eq!(merged.files.len(), 1);
    }

    #[tokio::test]
    async fn staged_assets_are_verified_against_their_hash_and_size() {
        let temp = tempfile::tempdir().expect("temp");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("root");
        let workspace = Workspace::new(root);
        let directory = WorkspacePath::parse(".openflow/tasks/staging/task").expect("directory");
        workspace
            .create_directory(&directory)
            .await
            .expect("staging directory");
        let path =
            WorkspacePath::parse(".openflow/tasks/staging/task/0.png").expect("staging path");
        let bytes = b"staged media".to_vec();
        workspace
            .write_with_options(
                &path,
                &bytes,
                WriteMode::CreateNew,
                WriteOptions::default().owner_only(),
            )
            .await
            .expect("staged write");
        let digest = workspace
            .digest_file(&path, &CancellationToken::new())
            .await
            .expect("digest");
        let read = read_staged_asset(
            &workspace,
            path.as_str(),
            digest.blake3(),
            bytes.len() as u64,
            &CancellationToken::new(),
        )
        .await
        .expect("verified staged asset");
        assert_eq!(read, bytes);
        let mismatched = read_staged_asset(
            &workspace,
            path.as_str(),
            "not-the-hash",
            bytes.len() as u64,
            &CancellationToken::new(),
        )
        .await;
        assert!(mismatched.is_err());
        let wrong_size = read_staged_asset(
            &workspace,
            path.as_str(),
            digest.blake3(),
            bytes.len() as u64 + 1,
            &CancellationToken::new(),
        )
        .await;
        assert!(wrong_size.is_err());
        let outside = read_staged_asset(
            &workspace,
            "media/outputs/0.png",
            digest.blake3(),
            bytes.len() as u64,
            &CancellationToken::new(),
        )
        .await;
        assert!(outside.is_err());
    }

    #[tokio::test]
    async fn staging_sweep_removes_only_entries_older_than_a_day() {
        let temp = tempfile::tempdir().expect("temp");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("root");
        let workspace = Workspace::new(root.clone());
        let old = WorkspacePath::parse(".openflow/tasks/staging/old").expect("old directory");
        let fresh = WorkspacePath::parse(".openflow/tasks/staging/fresh").expect("new directory");
        workspace.create_directory(&old).await.expect("old");
        workspace.create_directory(&fresh).await.expect("fresh");
        let old_file = WorkspacePath::parse(".openflow/tasks/staging/old/0.png").expect("old file");
        workspace
            .write_with_options(
                &old_file,
                b"orphan",
                WriteMode::CreateNew,
                WriteOptions::default().owner_only(),
            )
            .await
            .expect("orphan write");
        let old_path = root.path().join(".openflow/tasks/staging/old");
        let old_time = SystemTime::now() - Duration::from_secs(25 * 60 * 60);
        std::fs::File::open(&old_path)
            .expect("old directory")
            .set_times(std::fs::FileTimes::new().set_modified(old_time))
            .expect("old timestamp");
        sweep_staging(&workspace, &CancellationToken::new()).await;
        assert!(workspace.stat(&old).await.expect("stat").is_none());
        assert!(workspace.stat(&fresh).await.expect("stat").is_some());
    }

    #[tokio::test]
    async fn adopt_external_semantic_output_rejects_mismatched_existing_output() {
        let temp = tempfile::tempdir().expect("temp");
        let data = temp.path().join("data");
        let installation = temp.path().join("installation");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&installation).expect("installation");
        let config = crate::AppConfig::new(
            data,
            installation,
            logging::LogConfig::new(temp.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(tokio::runtime::Handle::current());
        let mut app = crate::App::start(config, crate::PlatformPorts::default())
            .await
            .expect("app");
        let handle = app.handle();
        let project_dir = temp.path().join("project");
        std::fs::create_dir_all(&project_dir).expect("project dir");
        handle
            .create_semantic_project(
                crate::NewSemanticProject::new(project_dir.clone(), "ExternalOutput")
                    .with_creative_defaults(project_model::CreativeDefaults::default()),
            )
            .await
            .expect("create project");
        let epoch = handle.project_epoch().expect("epoch");
        let node = handle
            .create_generation_node(
                crate::SemanticGenerationNodeRequest::new(
                    epoch.clone(),
                    "shot01",
                    project_model::GenerationKind::Image,
                )
                .with_prompt("a calm landscape"),
                crate::SemanticNodeTarget::scratch("test"),
                None,
                CancellationToken::new(),
            )
            .await
            .expect("create node")
            .key()
            .clone();
        let staged_path = temp.path().join("staged.png");
        let new_bytes = b"\x89PNG\r\n\x1a\nnew-payload".to_vec();
        std::fs::write(&staged_path, &new_bytes).expect("write staged");
        let sha256_hex = workspace::FileRevision::from_bytes(&new_bytes)
            .as_str()
            .to_owned();
        let output_path =
            semantic_output_path(node.id().as_str(), &sha256_hex, "png").expect("output path");
        let existing_bytes = b"\x89PNG\r\n\x1a\ncorrupted-existing".to_vec();
        let full_output = project_dir.join(output_path.as_str());
        std::fs::create_dir_all(full_output.parent().expect("parent")).expect("outputs dir");
        std::fs::write(&full_output, &existing_bytes).expect("write existing");
        let provenance = ExternalOutputProvenance {
            source: "plugin".to_owned(),
            plugin_id: "example.bridge".to_owned(),
            delivery_id: "delivery-1".to_owned(),
            origin: "https://example.invalid".to_owned(),
            digest_sha256: sha256_hex.clone(),
            mime_type: "image/png".to_owned(),
            adopted_at_unix_ms: 1,
        };
        let error = handle
            .adopt_external_semantic_output(
                epoch,
                node,
                plugins::PluginMediaType::Image,
                staged_path,
                "image/png".to_owned(),
                sha256_hex,
                provenance,
                true,
                CancellationToken::new(),
            )
            .await
            .expect_err("mismatched existing output must conflict");
        assert_eq!(error.code().as_str(), "app.conflict");
        assert_eq!(std::fs::read(&full_output).expect("read"), existing_bytes);
        app.shutdown().await.expect("shutdown");
    }
}

#[cfg(test)]
mod semantic_candidate_tests {
    use super::*;
    use crate::adoption_binding::{
        ADOPTION_BINDING_VERSION, AdoptedNodeBinding, encode_adoption_binding,
    };

    async fn write_candidate_file(workspace: &Workspace, path: &WorkspacePath) {
        let directory = WorkspacePath::parse(
            path.as_str()
                .rsplit_once('/')
                .expect("candidate directory")
                .0,
        )
        .expect("candidate directory path");
        workspace
            .create_directory(&directory)
            .await
            .expect("candidate directory");
        workspace
            .write_with_options(
                path,
                b"data",
                WriteMode::CreateNew,
                WriteOptions::default().owner_only(),
            )
            .await
            .expect("write candidate");
    }

    fn candidate_record(
        project: &ProjectId,
        task_id: &TaskId,
        node: &NodeKey,
        state: SemanticTaskState,
        adopted: bool,
        candidate_path: String,
        hash: String,
        created_at_milliseconds: i64,
    ) -> SemanticTaskRecord {
        SemanticTaskRecord {
            version: SEMANTIC_RECORD_VERSION,
            project_id: project.as_str().to_owned(),
            task_id: task_id.as_str().to_owned(),
            run_id: "run".to_owned(),
            node: node.id().as_str().to_owned(),
            scope: node.scope().to_string(),
            fingerprint: "fingerprint".to_owned(),
            legacy_fingerprint: None,
            provider: StoredProviderIdentity {
                provider_id: "studio".to_owned(),
                adapter_identity: "adapter".to_owned(),
                connection_revision: "revision".to_owned(),
            },
            model: "video-preview".to_owned(),
            engine: StoredSemanticEngine::Media,
            request: StoredSemanticRequest {
                compiled_text: "a prompt".to_owned(),
                parameters: json!({}),
            },
            state,
            dismissed: false,
            error_code: None,
            created_at_milliseconds,
            updated_at_milliseconds: created_at_milliseconds,
            fence: None,
            checkpoint: None,
            sources: Vec::new(),
            outputs: Vec::new(),
            candidates: vec![StoredSemanticCandidate {
                index: 0,
                path: candidate_path,
                mime_type: "video/mp4".to_owned(),
                media_type: MediaType::Video,
                size: 4,
                hash,
                adopted,
                discarded: false,
                created_at_milliseconds,
                expires_at_milliseconds: semantic_candidate_expiry(created_at_milliseconds),
                cost_total: None,
                cost_price: None,
                text_path: None,
                text_characters: None,
                text_excerpt: None,
            }],
        }
    }

    fn stale_record(node: &str, candidate_path: &str) -> SemanticTaskRecord {
        let node = NodeKey::new(
            SymbolScope::scratch("test").expect("scope"),
            SymbolId::parse(node).expect("node"),
        );
        let mut record = candidate_record(
            &ProjectId::new(),
            &TaskId::new(),
            &node,
            SemanticTaskState::Adopted,
            true,
            candidate_path.to_owned(),
            "a".repeat(64),
            1,
        );
        record.request.parameters = json!({ "resolution": "1080p", "duration": 5.0 });
        record.sources = vec![StoredSemanticBaseline {
            path: "media/imports/hero.png".to_owned(),
            revision: None,
            digest: Some("hero".to_owned()),
        }];
        record
    }

    fn unchanged_recipe() -> CurrentRecipe {
        CurrentRecipe {
            prompt: Some("a  prompt\n".to_owned()),
            provider: "studio".to_owned(),
            parameters: BTreeMap::from([
                ("model".to_owned(), "video-preview".to_owned()),
                ("resolution".to_owned(), "1080p".to_owned()),
                ("duration".to_owned(), "5".to_owned()),
            ]),
            sources: vec![(
                "media/imports/hero.png".to_owned(),
                Some("hero".to_owned()),
            )],
            upstream_text_changed: false,
        }
    }

    #[test]
    fn stale_reasons_name_each_changed_part_of_the_recipe() {
        let record = stale_record("shot", "media/outputs/shot-aaaaaaaaaaaa.mp4");
        assert!(stale_reasons(&record, &unchanged_recipe()).is_empty());

        let mut prompt = unchanged_recipe();
        prompt.prompt = Some("another prompt".to_owned());
        assert_eq!(
            stale_reasons(&record, &prompt),
            [StaleReason::PromptChanged]
        );
        prompt.upstream_text_changed = true;
        assert_eq!(
            stale_reasons(&record, &prompt),
            [
                StaleReason::PromptChanged,
                StaleReason::UpstreamOutputChanged
            ]
        );

        for (name, value) in [
            ("model", "video-next"),
            ("resolution", "720p"),
            ("duration", "8"),
        ] {
            let mut parameters = unchanged_recipe();
            parameters
                .parameters
                .insert(name.to_owned(), value.to_owned());
            assert_eq!(
                stale_reasons(&record, &parameters),
                [StaleReason::ParamsOrModelChanged],
                "{name}"
            );
        }

        let mut media = unchanged_recipe();
        media.sources = vec![(
            "media/imports/hero.png".to_owned(),
            Some("repainted".to_owned()),
        )];
        assert_eq!(
            stale_reasons(&record, &media),
            [StaleReason::ReferenceMediaChanged]
        );

        let mut upstream = unchanged_recipe();
        upstream.sources.push((
            "media/outputs/opening-bbbbbbbbbbbb.mp4".to_owned(),
            Some("take".to_owned()),
        ));
        assert_eq!(
            stale_reasons(&record, &upstream),
            [StaleReason::UpstreamOutputChanged]
        );
    }

    #[test]
    fn unexplained_mismatches_are_unknown_unless_the_node_was_renamed() {
        let recipe = unchanged_recipe();
        let record = stale_record("shot", "media/outputs/shot-aaaaaaaaaaaa.mp4");
        assert_eq!(
            recorded_staleness(&record, 0, true, &recipe),
            NodeStaleness::Fresh
        );
        assert_eq!(
            recorded_staleness(&record, 0, false, &recipe),
            NodeStaleness::PossiblyStale {
                reasons: vec![StaleReason::UnknownChange]
            }
        );
        let renamed = stale_record("finale", "media/outputs/shot-aaaaaaaaaaaa.mp4");
        assert_eq!(
            recorded_staleness(&renamed, 0, false, &recipe),
            NodeStaleness::Indeterminate
        );
    }

    #[cfg(feature = "test-support")]
    #[tokio::test]
    async fn staleness_follows_the_adopted_recipe_and_ignores_sequence_links() {
        let harness = crate::test_support::TestAppHarness::start()
            .await
            .expect("harness");
        let handle = harness.handle();
        let directory = harness.data_directory().join("project");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(crate::NewSemanticProject::new(
                directory.clone(),
                "Staleness",
            ))
            .await
            .expect("create project");
        let write = |path: &str, bytes: &[u8]| {
            let path = directory.join(path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("directory");
            std::fs::write(path, bytes).expect("write project file");
        };
        let card = |inputs: &str, prompt: &str| {
            format!(
                "<video-gen id=\"card\" name=\"Card\">\n  <params model=\"title-card\" provider=\"openflow-local\" />{inputs}\n  <prompt>{prompt}</prompt>\n</video-gen>\n"
            )
        };
        let card_path = "canvases/main/nodes/card.xml";
        let hash = "a".repeat(64);
        let output = semantic_output_path("card", &hash, "mp4").expect("output path");
        write(card_path, card("", "Chapter One").as_bytes());
        write(
            "canvases/main/nodes/opening.xml",
            b"<video-gen id=\"opening\" name=\"Opening\">\n  <params model=\"title-card\" provider=\"openflow-local\" />\n  <prompt>Opening</prompt>\n</video-gen>\n",
        );
        write(output.as_str(), b"data");
        write(
            "canvases/main/results/card.json",
            &output_record_bytes("card", output.as_str()).expect("output record"),
        );
        handle.refresh_semantic_snapshot().await.expect("refresh");
        let canvas = SymbolScope::Canvas(SymbolId::parse("main").expect("canvas"));
        let node = NodeKey::new(canvas, SymbolId::parse("card").expect("node"));
        let staleness = async || {
            handle
                .node_staleness_summary(node.clone(), CancellationToken::new())
                .await
                .expect("staleness")
        };
        assert_eq!(staleness().await, NodeStaleness::Indeterminate);

        let scope = handle.capture_semantic_scope().expect("scope");
        let PreparedSemanticGeneration::Ready(prepared) = handle
            .preview_semantic_generation(&scope, &node, &CancellationToken::new())
            .await
            .expect("preview")
        else {
            panic!("title card compiles");
        };
        let project = scope.snapshot().manifest().id().clone();
        let task_id = TaskId::new();
        let mut record = candidate_record(
            &project,
            &task_id,
            &node,
            SemanticTaskState::Adopted,
            true,
            output.as_str().to_owned(),
            hash,
            now_milliseconds(),
        );
        record.fingerprint = prepared.plan().fingerprint().to_owned();
        record.provider.provider_id = "openflow-local".to_owned();
        record.model = "title-card".to_owned();
        record.request.compiled_text = prepared
            .plan()
            .rendered_prompt()
            .unwrap_or_default()
            .to_owned();
        write(
            semantic_task_record_path(&task_id)
                .expect("record path")
                .as_str(),
            &serde_json::to_vec_pretty(&record).expect("encode record"),
        );
        let binding = AdoptedNodeBinding {
            version: ADOPTION_BINDING_VERSION,
            project_id: project.as_str().to_owned(),
            node_id: node.id().as_str().to_owned(),
            scope: node.scope().to_string(),
            task_id: task_id.as_str().to_owned(),
            output_index: 0,
        };
        write(
            AdoptedNodeBinding::path_for_key(&node)
                .expect("binding path")
                .as_str(),
            &encode_adoption_binding(&binding).expect("encode binding"),
        );
        assert_eq!(staleness().await, NodeStaleness::Fresh);

        write(
            card_path,
            card(
                "\n  <inputs>\n    <ref role=\"sequence\" target=\"opening\" />\n  </inputs>",
                "Chapter One",
            )
            .as_bytes(),
        );
        handle.refresh_semantic_snapshot().await.expect("refresh");
        assert_eq!(staleness().await, NodeStaleness::Fresh);

        write(card_path, card("", "Chapter Two").as_bytes());
        handle.refresh_semantic_snapshot().await.expect("refresh");
        let changed = NodeStaleness::PossiblyStale {
            reasons: vec![StaleReason::PromptChanged],
        };
        assert_eq!(staleness().await, changed);
        let summary = handle
            .canvas_stale_nodes(
                WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path"),
                CancellationToken::new(),
            )
            .await
            .expect("canvas staleness");
        assert_eq!(summary.get(&node), Some(&changed));
        assert_eq!(
            summary
                .iter()
                .find(|(key, _)| key.id().as_str() == "opening")
                .map(|(_, staleness)| staleness),
            Some(&NodeStaleness::Indeterminate)
        );
    }

    #[tokio::test]
    async fn semantic_node_candidate_takes_include_existing_adopted_and_new_ready_tasks() {
        let temp = tempfile::tempdir().expect("temp");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("root");
        let workspace = Workspace::new(root);
        let project = ProjectId::new();
        let node = NodeKey::new(
            SymbolScope::scratch("test").expect("scope"),
            SymbolId::parse("shot01").expect("node"),
        );
        let first_task = TaskId::new();
        let second_task = TaskId::new();
        let now = now_milliseconds();
        let first_hash = "a".repeat(64);
        let second_hash = "b".repeat(64);
        let first_path = semantic_output_path(node.id().as_str(), &first_hash, "mp4")
            .expect("first candidate path");
        let second_path = semantic_candidate_path(node.id().as_str(), &second_task, 0, "mp4")
            .expect("second candidate path");
        write_candidate_file(&workspace, &first_path).await;
        write_candidate_file(&workspace, &second_path).await;
        let first = candidate_record(
            &project,
            &first_task,
            &node,
            SemanticTaskState::Adopted,
            true,
            first_path.as_str().to_owned(),
            first_hash,
            now.saturating_sub(2_000),
        );
        let second = candidate_record(
            &project,
            &second_task,
            &node,
            SemanticTaskState::Ready,
            false,
            second_path.as_str().to_owned(),
            second_hash,
            now.saturating_sub(1_000),
        );
        let tasks_directory =
            WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY).expect("tasks directory");
        workspace
            .create_directory(&tasks_directory)
            .await
            .expect("tasks directory");
        for (task_id, record) in [(&first_task, &first), (&second_task, &second)] {
            let path = semantic_task_record_path(task_id).expect("record path");
            let encoded = serde_json::to_vec_pretty(record).expect("encode record");
            write_semantic_file(
                &workspace,
                &path,
                &encoded,
                WriteMode::CreateNew,
                WriteOptions::default().owner_only(),
            )
            .await
            .expect("write record");
        }
        let binding = AdoptedNodeBinding {
            version: ADOPTION_BINDING_VERSION,
            project_id: project.as_str().to_owned(),
            node_id: node.id().as_str().to_owned(),
            scope: node.scope().to_string(),
            task_id: first_task.as_str().to_owned(),
            output_index: 0,
        };
        let binding_path =
            AdoptedNodeBinding::path_for_key(&node).expect("adoption binding path");
        let binding_directory = WorkspacePath::parse(
            binding_path
                .as_str()
                .rsplit_once('/')
                .expect("binding directory")
                .0,
        )
        .expect("binding directory path");
        workspace
            .create_directory(&binding_directory)
            .await
            .expect("adoption binding directory");
        let encoded_binding = encode_adoption_binding(&binding).expect("encode adoption binding");
        write_semantic_file(
            &workspace,
            &binding_path,
            &encoded_binding,
            WriteMode::CreateNew,
            WriteOptions::default().owner_only(),
        )
        .await
        .expect("write adoption binding");
        let takes = semantic_node_candidate_takes(
            &workspace,
            &project,
            &node,
            &CancellationToken::new(),
        )
        .await
        .expect("candidate takes");
        assert_eq!(takes.len(), 2);
        assert_eq!(takes[0].id(), &CandidateTakeId::new(first_task, 0));
        assert!(takes[0].is_adopted());
        assert_eq!(takes[1].id(), &CandidateTakeId::new(second_task, 0));
        assert!(!takes[1].is_adopted());
    }

    #[tokio::test]
    async fn batched_task_records_match_single_reads_and_skip_unusable_files() {
        let temp = tempfile::tempdir().expect("temp");
        let root = WorkspaceRoot::open_or_create(temp.path())
            .await
            .expect("root");
        let workspace = Workspace::new(root);
        let project = ProjectId::new();
        let node = NodeKey::new(
            SymbolScope::scratch("test").expect("scope"),
            SymbolId::parse("shot01").expect("node"),
        );
        let tasks = temp.path().join(SEMANTIC_TASKS_DIRECTORY);
        std::fs::create_dir_all(tasks.join("staging")).expect("tasks directory");
        let write = |task_id: &TaskId, bytes: &[u8]| {
            std::fs::write(tasks.join(format!("{}.json", task_id.as_str())), bytes)
                .expect("write record");
        };
        let mut expected = BTreeMap::new();
        for index in 0..12 {
            let task_id = TaskId::new();
            let mut record = candidate_record(
                &project,
                &task_id,
                &node,
                SemanticTaskState::ResultUnknown,
                false,
                String::new(),
                String::new(),
                index,
            );
            record.candidates.clear();
            write(&task_id, &serde_json::to_vec(&record).expect("encode record"));
            expected.insert(task_id.as_str().to_owned(), index);
        }
        let foreign_task = TaskId::new();
        let mut foreign = candidate_record(
            &ProjectId::new(),
            &foreign_task,
            &node,
            SemanticTaskState::Pending,
            false,
            String::new(),
            String::new(),
            1,
        );
        foreign.candidates.clear();
        write(
            &foreign_task,
            &serde_json::to_vec(&foreign).expect("encode record"),
        );
        write(&TaskId::new(), b"{\"version\":1");
        let oversized_task = TaskId::new();
        foreign.project_id = project.as_str().to_owned();
        foreign.task_id = oversized_task.as_str().to_owned();
        let mut oversized = serde_json::to_vec(&foreign).expect("encode record");
        oversized.resize(SEMANTIC_RECORD_LIMIT as usize + 1, b' ');
        write(&oversized_task, &oversized);
        std::fs::write(tasks.join("notes.txt"), b"ignored").expect("write notes");

        let directory = WorkspacePath::parse(SEMANTIC_TASKS_DIRECTORY).expect("tasks path");
        let entries = workspace.list(&directory).await.expect("list tasks");
        let loaded = read_semantic_records(&workspace, project.as_str(), entries).await;
        let actual = loaded
            .iter()
            .map(|(task_id, loaded)| {
                (
                    task_id.as_str().to_owned(),
                    loaded.record.created_at_milliseconds,
                )
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(actual, expected);
        for (task_id, batched) in &loaded {
            let single = read_semantic_record(&workspace, project.as_str(), task_id)
                .await
                .expect("read record")
                .expect("record");
            assert_eq!(batched.revision, single.revision);
            assert_eq!(batched.entry_key, single.entry_key);
        }
    }

    #[test]
    fn pre_acceptance_reclassification_requires_an_exact_code_and_no_acceptance() {
        for code in [
            "providers.rate_limited",
            "providers.insufficient_balance",
            "providers.unauthorized",
            "providers.invalid_config",
            "providers.not_submitted",
            "providers.request_too_large",
            "providers.unsupported",
        ] {
            assert!(is_pre_acceptance_rejection(Some(code)), "{code}");
        }
        for code in [
            "providers.result_unknown",
            "providers.server_error",
            "providers.network",
            "providers.unsupported_request",
            "app.cancelled",
        ] {
            assert!(!is_pre_acceptance_rejection(Some(code)), "{code}");
        }
        assert!(!is_pre_acceptance_rejection(None));

        let project = ProjectId::new();
        let task = TaskId::new();
        let node = NodeKey::new(
            SymbolScope::scratch("test").expect("scope"),
            SymbolId::parse("hero").expect("node"),
        );
        let mut record = candidate_record(
            &project,
            &task,
            &node,
            SemanticTaskState::ResultUnknown,
            false,
            "candidate.mp4".to_owned(),
            "a".repeat(64),
            1,
        );
        record.error_code = Some("providers.rate_limited".to_owned());
        assert!(!record_has_acceptance(&record));
        let prepared = MediaCheckpoint::prepared("studio", "adapter", "revision");
        assert!(!checkpoint_has_acceptance(prepared.clone()));
        record.checkpoint = Some(prepared);
        assert!(!record_has_acceptance(&record));

        let mut accepted = MediaCheckpoint::prepared("studio", "adapter", "revision");
        accepted.stage = Some(SubmissionStage::Accepted);
        record.checkpoint = Some(accepted);
        assert!(record_has_acceptance(&record));

        let mut remote = MediaCheckpoint::prepared("studio", "adapter", "revision");
        remote.provider_data = Some(providers::ProviderTaskData::new("job-1"));
        record.checkpoint = Some(remote);
        assert!(record_has_acceptance(&record));
    }

    #[test]
    fn records_without_dismissed_deserialize_as_not_dismissed() {
        let value = json!({
            "version": SEMANTIC_RECORD_VERSION,
            "projectId": "project",
            "taskId": "00000000-0000-0000-0000-000000000001",
            "runId": "run",
            "node": "hero",
            "scope": "canvas:main",
            "fingerprint": "fingerprint",
            "provider": {
                "providerId": "studio",
                "adapterIdentity": "adapter",
                "connectionRevision": "revision"
            },
            "model": "image-1",
            "engine": "media",
            "request": {
                "compiledText": "a prompt",
                "parameters": {}
            },
            "state": "resultUnknown",
            "createdAtMilliseconds": 1,
            "updatedAtMilliseconds": 1
        });
        let record: SemanticTaskRecord =
            serde_json::from_value(value).expect("legacy record");
        assert!(!record.dismissed);
        let serialized = serde_json::to_value(&record).expect("record value");
        assert_eq!(serialized["dismissed"], Value::Bool(false));
}

    #[test]
    fn semantic_task_record_reads_candidates_without_discarded_field() {
        let project = ProjectId::new();
        let task_id = TaskId::new();
        let node = NodeKey::new(
            SymbolScope::scratch("test").expect("scope"),
            SymbolId::parse("shot01").expect("node"),
        );
        let record = candidate_record(
            &project,
            &task_id,
            &node,
            SemanticTaskState::Ready,
            false,
            ".openflow/tasks/candidates/shot01-task-0.mp4".to_owned(),
            "a".repeat(64),
            1,
        );
        let mut value = serde_json::to_value(&record).expect("encode record");
        value
            .get_mut("candidates")
            .and_then(Value::as_array_mut)
            .and_then(|candidates| candidates.first_mut())
            .and_then(Value::as_object_mut)
            .expect("candidate object")
            .remove("discarded");
        let decoded: SemanticTaskRecord =
            serde_json::from_value(value).expect("decode old record");
        assert!(
            decoded
                .candidates
                .first()
                .is_some_and(|candidate| !candidate.discarded)
        );
    }
}

#[cfg(test)]
mod parameter_tests {
    use super::*;
    use providers::{AudioRequest, MediaSelection, VideoRequest};

    #[test]
    fn stored_media_parameters_emit_whole_numbers_as_integers() {
        let selection = MediaSelection::new("google", "gemini-omni-1.2-flash");
        let mut video = VideoRequest::new(selection.clone(), "waves at sunset");
        video.duration = Some(8.0);
        video.frame_rate = Some(24.0);
        let parameters = media_request_parameters(&MediaRequest::Video(video));
        assert_eq!(parameters.get("duration"), Some(&Value::from(8)));
        assert_eq!(parameters.get("fps"), Some(&Value::from(24)));
        assert_eq!(parameters.get("media-type"), Some(&Value::from("video")));

        let mut audio =
            AudioRequest::new(selection, Some("hello".to_owned()), None).expect("audio request");
        audio.speed = Some(1.0);
        audio.volume = Some(2.0);
        audio.pitch = Some(-3.0);
        let parameters = media_request_parameters(&MediaRequest::Audio(audio));
        assert_eq!(parameters.get("speed"), Some(&Value::from(1)));
        assert_eq!(parameters.get("volume"), Some(&Value::from(2)));
        assert_eq!(parameters.get("pitch"), Some(&Value::from(-3)));
        assert_eq!(parameters.get("media-type"), Some(&Value::from("audio")));
    }
}

#[cfg(test)]
mod ffmpeg_resolution_tests {
    use super::*;

    #[test]
    fn audio_conversion_resolves_a_configured_ffmpeg_without_ffprobe() {
        let temp = tempfile::tempdir().expect("tempdir");
        let ffmpeg = temp.path().join("ffmpeg");
        std::fs::write(&ffmpeg, b"").expect("ffmpeg file");
        let settings = serde_json::json!({
            "settings": {
                "ffmpeg": {
                    "source": ffmpeg.to_str().expect("ffmpeg path")
                }
            }
        });
        let settings = settings.as_object().expect("settings object").clone();
        assert_eq!(resolve_ffmpeg(Some(&settings)), Some(ffmpeg));
    }
}

struct ValidatedImageBytes {
    bytes: Vec<u8>,
    extension: &'static str,
    default_name: String,
}

struct PreparedEntityImageMeta {
    entity: SymbolId,
    variant: SymbolId,
    media_id: SymbolId,
    media_path: WorkspacePath,
    became_primary: bool,
}

struct PreparedEntityImageSave {
    patches: Vec<ProjectPatch>,
    meta: PreparedEntityImageMeta,
}

fn detect_verified_image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

fn is_image_media_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
}

async fn allocate_unique_entity_media_slot(
    workspace: &Workspace,
    entity: &SymbolId,
    variant: &SymbolId,
    existing_media_ids: &std::collections::BTreeSet<String>,
    extension: &str,
    cancel: &CancellationToken,
) -> Result<(SymbolId, WorkspacePath), AppError> {
    for sequence in 1u32..=10_000u32 {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let candidate_id = format!("image-{sequence}");
        if existing_media_ids.contains(&candidate_id) {
            continue;
        }
        let media_id = SymbolId::parse(&candidate_id)
            .map_err(|_| app_error("project_model.invalid_schema"))?;
        let candidate_path_text = format!(
            "media/imports/{}-{}-{}.{extension}",
            entity.as_str(),
            variant.as_str(),
            media_id.as_str(),
        );
        let media_path = WorkspacePath::parse(&candidate_path_text)?;
        match workspace.stat(&media_path).await {
            Ok(None) => return Ok((media_id, media_path)),
            Ok(Some(_)) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(app_error("app.conflict"))
}

fn insert_entity_variant_xml(
    source_xml: &str,
    file_path: &str,
    variant_id: &str,
    variant_name: &str,
) -> Option<String> {
    let close_start = source_xml.rfind("</entity>")?;
    let close_line_start = source_xml
        .get(..close_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    let close_indent = source_xml.get(close_line_start..close_start)?;
    let variant_indent = source_xml
        .find("<variant")
        .and_then(|start| {
            let line_start = source_xml
                .get(..start)?
                .rfind('\n')
                .map(|offset| offset + 1)
                .unwrap_or(0);
            source_xml.get(line_start..start).map(str::to_owned)
        })
        .filter(|indent| indent.chars().all(|character| character.is_whitespace()))
        .unwrap_or_else(|| format!("{close_indent}  "));
    let desc_indent = format!("{variant_indent}  ");
    let element = format!(
        "<variant id=\"{}\" name=\"{}\">\n{desc_indent}<desc />\n{variant_indent}</variant>",
        project_model::escape_xml_attribute(variant_id),
        project_model::escape_xml_attribute(variant_name)
    );
    let replacement = if close_indent.chars().all(char::is_whitespace) {
        (close_line_start..close_line_start, format!("{variant_indent}{element}\n"))
    } else {
        (close_start..close_start, format!("\n{variant_indent}{element}"))
    };
    let mut updated = String::with_capacity(source_xml.len() + replacement.1.len());
    updated.push_str(source_xml.get(..replacement.0.start)?);
    updated.push_str(&replacement.1);
    updated.push_str(source_xml.get(replacement.0.end..)?);
    let parsed = project_model::parse_entity(&updated, file_path);
    let entity = parsed.value()?;
    entity
        .variants()
        .iter()
        .any(|variant| variant.id().as_str() == variant_id)
        .then_some(updated)
}

async fn build_entity_image_patches(
    workspace: &Workspace,
    snapshot: &project_model::SemanticSnapshot,
    image: &ValidatedImageBytes,
    target: &crate::contracts::EntityMediaTarget,
    cancel: &CancellationToken,
) -> Result<PreparedEntityImageSave, AppError> {
    let entity_row = snapshot
        .row(target.entity().as_str())
        .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
    if entity_row.category() != project_model::SymbolCategory::Entity {
        return Err(app_error("project_model.invalid_schema"));
    }
    if entity_row.entity_kind() == Some(project_model::EntityKind::Voice) {
        return Err(app_error("app.entity_media_incompatible_target"));
    }
    let variant_address = format!("{}/{}", target.entity().as_str(), target.variant().as_str());
    let variant_row = match snapshot.row(&variant_address) {
        Some(row) if row.category() == project_model::SymbolCategory::Variant => Some(row),
        Some(_) => return Err(app_error("project_model.invalid_schema")),
        None => None,
    };
    let new_variant_name = match (variant_row.is_some(), target.new_variant_name()) {
        (true, Some(_)) => return Err(app_error("app.conflict")),
        (true, None) => None,
        (false, None) => return Err(app_error("project_model.ref.member_missing")),
        (false, Some(name)) => {
            let name = name.trim();
            if name.is_empty() || name.chars().any(char::is_control) {
                return Err(app_error("project_model.invalid_schema"));
            }
            Some(name.to_owned())
        }
    };

    let media_prefix = format!("{variant_address}/");
    let existing_media_ids: std::collections::BTreeSet<String> = snapshot
        .symbols()
        .filter(|row| {
            row.category() == project_model::SymbolCategory::Media
                && row.address().starts_with(&media_prefix)
        })
        .filter_map(|row| row.members().last().map(|id| id.as_str().to_owned()))
        .collect();
    let first_media_source = variant_row.and_then(|row| row.media_source().map(str::to_owned));
    if let Some(primary_src) = first_media_source.as_deref()
        && !is_image_media_path(primary_src)
    {
        return Err(app_error("app.entity_media_incompatible_primary"));
    }

    let entity_path = WorkspacePath::parse(entity_row.file())?;
    let entity_content = workspace.read(&entity_path, cancel).await?;
    let (entity_bytes, current_revision) = entity_content.into_parts();
    if &current_revision != target.expected_entity_revision() {
        return Err(app_error("app.conflict"));
    }
    let source_xml =
        String::from_utf8(entity_bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
    let source_xml = match new_variant_name.as_deref() {
        Some(name) => insert_entity_variant_xml(
            &source_xml,
            entity_path.as_str(),
            target.variant().as_str(),
            name,
        )
        .ok_or_else(|| app_error("project_model.invalid_schema"))?,
        None => source_xml,
    };

    let (media_id, media_path) = allocate_unique_entity_media_slot(
        workspace,
        target.entity(),
        target.variant(),
        &existing_media_ids,
        image.extension,
        cancel,
    )
    .await?;

    let media_name = target
        .media_name()
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .unwrap_or(&image.default_name);

    let edit_result = project_model::insert_entity_variant_media(
        &source_xml,
        entity_path.as_str(),
        target.variant().as_str(),
        media_id.as_str(),
        media_path.as_str(),
        media_name,
        target.placement(),
    )
    .ok_or_else(|| app_error("project_model.invalid_schema"))?;

    let patches = vec![
        ProjectPatch::write(media_path.clone(), image.bytes.clone(), None),
        ProjectPatch::write(
            entity_path,
            edit_result.updated_xml().as_bytes().to_vec(),
            Some(current_revision),
        ),
    ];

    Ok(PreparedEntityImageSave {
        patches,
        meta: PreparedEntityImageMeta {
            entity: target.entity().clone(),
            variant: target.variant().clone(),
            media_id,
            media_path,
            became_primary: edit_result.became_primary(),
        },
    })
}
