use std::collections::BTreeMap;
use std::fmt;
use std::future::{Future, poll_fn};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::broadcast;

pub use agent::{
    AUTO_CONTEXT_LIMIT, AgentApprovalPolicy, AgentCommand, AgentError, AgentEvent, Attachment,
    CommandApproval, ContextLimit, EventStream, ForkPoint, ForkedSession, PatchApproval,
    PluginToolApproval, PromptDecision, PromptDecisionView, QuestionAnswer, QuestionRequest,
    ResourceSource, RunOptions, RunOutcome,
    SessionDelivery, SessionFile, SessionHandle, SessionSnapshot, ToolAccess, ToolScope,
    UserMessage, UserMessageDraft,
};
pub use agent::{
    AgentMention, AgentQueue, AgentStats, Automation, AutomationCommand, AutomationInput,
    AutomationRun, AutomationRunStatus, AutomationSchedule, AutomationSource, Checklist,
    ChecklistItem, ChecklistStatus, CommandStream, ContextUsage, DeliveryMode, GoalCommand,
    GoalState, GoalStatus, MIN_SESSION_CONTEXT_LIMIT, MentionSource, MessagePart, ModelSelection,
    PatchDiffLine, PatchDiffLineKind, PatchFileChange, PatchFileView, PatchPhase, PeerMessageView,
    PlanState, PluginContextView, PluginPromptDropView, PluginSessionParticipant,
    PluginSessionView, QuestionField, QuestionOption, QueueCommand, QueueOutcome, QueuedMessage,
    ReportView, RewriteInfo, SessionMessage, SessionMessageRole, SessionRevision, SessionSummary,
    SkillEntry, SubAgentStatus, SubAgentView, ToolCallView, ToolStatus, UserMessageView,
};
pub use canvas::{
    ArrangeScope, Arrangement, ArrangementInput, CanvasChange, CanvasDocument, CanvasNode,
    CanvasNodeData, CanvasNodeType, CanvasPatch, CanvasSessionV2, MediaContent, MediaNodeKind,
    NodeId, NodeLayoutHint, NoteContent, Point, PrevizContent,
    ProjectionLine as CanvasProjectionLine, ProjectionPurpose as CanvasProjectionPurpose,
    NodeLayout, SemanticNodeRole, Size, ViewPatch, Viewport,
};
pub use connectors::{
    A2aCardSummary, ApprovalDigest, BrowserEvent as ConnectorBrowserViewEvent, BrowserInput,
    BrowserInputTarget, BrowserSessionId, BrowserState, McpBundleDigest, McpBundlePreview,
    McpBundleRuntime, McpBundleRuntimeKind, McpServerId, McpTestReport, McpTool,
};
pub use logging::{FlushOutcome, LogConfig, LogHandle, Secret};
pub use plugins::{
    AssistantContribution, AssistantSurfaceSlot, ContentSelection, ContributionState, PackageDigest,
    PluginId, PolicyChange, PolicyKey, RunScope, RuntimeLimits, SurfaceRequest, UiAlignment,
    UiButtonVariant, UiContent, UiEvent, UiEventKind, UiEventValue, UiId, UiNode, UiSnapshot,
    UiSpacing, UiTone, UiTree,
};
pub use project_model::{
    AudioMode, CompileMode, CompilePlan, CompileResult, CreativeDefaults, Diagnostic, EntityKind,
    EntityMediaPlacement, FileTextEdits, GenerationKind, InputBinding, ManifestEdit,
    ManifestField, ManifestValue, MediaFactError, ModelDefaults, ModelSchema, ModelTask,
    NodeKey, NodeState, ProjectId, ProjectManifest, RenamePlan, RenameSubject, ResolvedTarget,
    RunLayers, SkipReason, SkippedNode, SlotSource, SymbolCategory, SymbolId, SymbolRow,
    SymbolScope, Target, TextEdit, Usage,
    code_actions, complete, compile_prompt_for_preview, definition, escape_xml_attribute,
    escape_xml_text, hover, rename_entity_variant_media,
};
pub use providers::{
    AudioReference, AudioRequest, DiscoveredModel, ExclusiveRolePair, GeneratedMedia, ImageRequest,
    InputRoleSpec, KeyBalance, MediaInput, MediaInputSource, MediaProviderConfig,
    MediaProviderPlugin, MediaRequest, MediaSelection, MediaSource, MediaTimeouts, MediaType,
    ModelConfig, PromptSlotSyntax, Protocol, ProviderBalance, ProviderConfig, ProviderDescriptor,
    ProviderModel, ProviderModelType, ProviderPrice, ReasoningEfforts, ReferenceMode,
    ReferenceRole, ReferenceSlot, SlotNumbering, ThinkingLevel, VideoMode, VideoRequest,
};
pub use types::{
    AppError, CancellationToken, ErrorCode, ErrorId, ExternalMessage, ParamValue, RunId, SessionId,
    StageCode, TaskId, TaskProgress,
};
pub use workspace::{
    BlobId, CheckpointSummary as CommitSummary, CommitId, EntryType, ExportSummary, FileIdentity,
    FileInfo, FileRevision, RepositoryAuthor, RepositoryCommit, SettingsRevision, WorkspacePath,
};

use crate::project_history::RepositoryStatus;

pub use crate::asset_library::AssetPath;
pub use crate::platform_entry::{
    SemanticModelParameter, SemanticModelParameterType, SemanticModelSchema,
};
pub use crate::project_library::{
    LegacyMigration, LegacyMigrationAdoption, LegacyMigrationDiagnostic, LegacyMigrationOutcome,
    LegacyMigrationOutput, LegacyMigrationValidation, LegacyProjectInspection,
};
pub use crate::project_overview::project_export_file_name;
pub use crate::semantic::{
    BrokenSemanticReference, SemanticEntityReceipt, SemanticEntityRequest,
    SemanticGenerationNodeReceipt, SemanticGenerationNodeRequest, SemanticNodeTarget,
    SemanticRelinkRequest, SemanticRelinkScope,
};
pub use crate::semantic_canvas::{
    MOUNT_ROW_STEP, SemanticCanvasCopyReceipt, auto_place_canvas_cards, SemanticCanvasCreation, SemanticCanvasEdit,
    SemanticCanvasMount, SemanticCanvasPaste, SemanticCanvasReceipt, SemanticCanvasView,
    SemanticImageDrop, SemanticImageDropReceipt,
    SemanticImagePlacement, SemanticInputBindingRequest, SemanticInputRemoval, SemanticMediaImport,
    SemanticMediaImportReceipt, SemanticMediaMount, SemanticScratchMove, SemanticSymbolDeleteImpact,
};
pub use crate::semantic_recipe::{
    SemanticGenerationModel, SemanticGenerationRecipeEdit, SemanticGenerationRecipeReceipt,
};
pub use crate::semantic_run::{CompiledPrompt, CompiledPromptPart, compiled_prompt};
pub use providers::FinishReason;

use crate::AppHandle;
use crate::project_transaction::{ProjectEpoch, TransactionReceipt};
use crate::project_trash::TrashId;
use crate::semantic_run::RunQuoteBinding;
use workspace::DirectoryEntry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoragePaths {
    data: PathBuf,
    installation: PathBuf,
    logs: PathBuf,
}

impl StoragePaths {
    pub fn resolve(data_directory: Option<PathBuf>) -> Result<Self, AppError> {
        let (data, installation, logs) = crate::directories::resolve_storage_paths(data_directory)?;
        Ok(Self {
            data,
            installation,
            logs,
        })
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    pub fn installation(&self) -> &Path {
        &self.installation
    }

    pub fn logs(&self) -> &Path {
        &self.logs
    }

    pub(crate) fn from_app_config(config: &AppConfig) -> Self {
        Self {
            data: config.data_directory.clone(),
            installation: config.installation_directory.clone(),
            logs: config.log_config.directory().to_path_buf(),
        }
    }
}

pub struct AppConfig {
    pub(crate) data_directory: PathBuf,
    pub(crate) installation_directory: PathBuf,
    pub(crate) user_directory: Option<PathBuf>,
    pub(crate) lock_directory: Option<PathBuf>,
    pub(crate) log_config: LogConfig,
    pub(crate) runtime: Option<tokio::runtime::Handle>,
    pub(crate) credential_store: Option<Arc<dyn CredentialStore>>,
    pub(crate) update_config: UpdateConfig,
    pub(crate) media_loopback_downloads: bool,
}

impl AppConfig {
    pub fn new(
        data_directory: PathBuf,
        installation_directory: PathBuf,
        log_config: LogConfig,
    ) -> Self {
        Self {
            data_directory,
            installation_directory,
            user_directory: None,
            lock_directory: None,
            log_config,
            runtime: None,
            credential_store: None,
            update_config: UpdateConfig::from_build(),
            media_loopback_downloads: false,
        }
    }

    pub fn with_user_directory(mut self, directory: PathBuf) -> Self {
        self.user_directory = Some(directory);
        self
    }

    pub fn with_lock_directory(mut self, directory: PathBuf) -> Self {
        self.lock_directory = Some(directory);
        self
    }

    pub fn with_runtime(mut self, runtime: tokio::runtime::Handle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    pub fn with_credential_store(mut self, store: Arc<dyn CredentialStore>) -> Self {
        self.credential_store = Some(store);
        self
    }

    pub fn with_update_config(mut self, config: UpdateConfig) -> Self {
        self.update_config = config;
        self
    }

    #[doc(hidden)]
    pub fn with_media_loopback_downloads_for_tests(mut self) -> Self {
        self.media_loopback_downloads = true;
        self
    }

    pub(crate) fn runtime(&self) -> Option<&tokio::runtime::Handle> {
        self.runtime.as_ref()
    }
}

#[derive(Clone, Debug, Default)]
pub struct UpdateConfig {
    channel: String,
    endpoint: Option<String>,
    public_key: Option<String>,
}

impl UpdateConfig {
    pub fn new(
        channel: impl Into<String>,
        endpoint: Option<String>,
        public_key: Option<String>,
    ) -> Self {
        Self {
            channel: channel.into(),
            endpoint: endpoint.filter(|value| !value.trim().is_empty()),
            public_key: public_key.filter(|value| !value.trim().is_empty()),
        }
    }

    pub fn from_build() -> Self {
        Self::new(
            option_env!("OPENFLOW_UPDATE_CHANNEL").unwrap_or("dev"),
            option_env!("OPENFLOW_UPDATE_ENDPOINT").map(str::to_owned),
            option_env!("OPENFLOW_UPDATE_PUBKEY").map(str::to_owned),
        )
    }

    pub fn development() -> Self {
        Self::new("dev", None, None)
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    pub fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    pub fn public_key(&self) -> Option<&str> {
        self.public_key.as_deref()
    }

    pub fn is_configured(&self) -> bool {
        self.endpoint.is_some() && self.public_key.is_some()
    }

    pub fn uses_package_manager(&self) -> bool {
        self.channel.eq_ignore_ascii_case("deb")
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum UpdateStatus {
    Unavailable {
        channel: String,
        reason: String,
    },
    PackageManager {
        channel: String,
    },
    Idle {
        channel: String,
        checked_at_ms: Option<u64>,
    },
    Checking {
        channel: String,
    },
    UpToDate {
        channel: String,
        version: String,
        checked_at_ms: u64,
    },
    Available {
        channel: String,
        version: String,
        notes: Option<String>,
    },
    Downloading {
        channel: String,
        version: String,
        received: u64,
        total: Option<u64>,
    },
    Downloaded {
        channel: String,
        version: String,
    },
    Installing {
        channel: String,
        version: String,
    },
    Failed {
        channel: String,
        error: AppError,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialKey(String);

impl CredentialKey {
    pub fn text_provider(provider: &str) -> Result<Self, AppError> {
        Self::provider("text-provider", provider)
    }

    pub fn media_provider(provider: &str) -> Result<Self, AppError> {
        Self::provider("media-provider", provider)
    }

    pub fn plugin(plugin: &str, purpose: &str, instance: &str) -> Result<Self, AppError> {
        if !valid_credential_segment(plugin)
            || !valid_credential_segment(purpose)
            || !valid_credential_segment(instance)
        {
            return Err(AppError::new(ErrorCode::from_static(
                "app.invalid_credential_reference",
            )));
        }
        Ok(Self(format!("plugin:{plugin}:{purpose}:{instance}")))
    }

    fn provider(prefix: &str, provider: &str) -> Result<Self, AppError> {
        if !valid_credential_segment(provider) {
            return Err(AppError::new(ErrorCode::from_static(
                "app.invalid_credential_reference",
            )));
        }
        Ok(Self(format!("{prefix}:{provider}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn reference(&self) -> String {
        format!("keyring:v1:{}", self.0)
    }

    pub(crate) fn parse_reference(value: &str) -> Option<Self> {
        let raw = value.strip_prefix("keyring:v1:")?;
        let (prefix, provider) = raw.split_once(':')?;
        match prefix {
            "text-provider" => Self::text_provider(provider).ok(),
            "media-provider" => Self::media_provider(provider).ok(),
            "plugin" => {
                let mut parts = provider.splitn(3, ':');
                let plugin = parts.next()?;
                let purpose = parts.next()?;
                let instance = parts.next()?;
                Self::plugin(plugin, purpose, instance).ok()
            }
            _ => None,
        }
    }
}

fn valid_credential_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub trait CredentialStore: Send + Sync {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError>;
    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError>;
    fn delete(&self, key: &CredentialKey) -> Result<(), AppError>;
}

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct ConfirmationRequest {
    pub(crate) code: String,
    pub(crate) params: Map<String, Value>,
}

impl ConfirmationRequest {
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            params: Map::new(),
        }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: Value) -> Self {
        self.params.insert(key.into(), value);
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn params(&self) -> &Map<String, Value> {
        &self.params
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Notification {
    pub(crate) code: String,
    pub(crate) params: Map<String, Value>,
}

impl Notification {
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            params: Map::new(),
        }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: Value) -> Self {
        self.params.insert(key.into(), value);
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn params(&self) -> &Map<String, Value> {
        &self.params
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub struct SaveTarget {
    pub(crate) path: PathBuf,
}

impl SaveTarget {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub trait Dialogs: Send + Sync {
    fn select_directory(&self) -> PortFuture<'_, Option<PathBuf>>;
    fn select_file(&self) -> PortFuture<'_, Option<PathBuf>>;
    fn select_files(&self) -> PortFuture<'_, Option<Vec<PathBuf>>> {
        Box::pin(async move { self.select_file().await.map(|path| vec![path]) })
    }
    fn select_save_file(&self, file_name: String) -> PortFuture<'_, Option<SaveTarget>>;
    fn confirm(&self, request: ConfirmationRequest) -> PortFuture<'_, bool>;
}

pub trait FileManager: Send + Sync {
    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>>;

    fn open(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>> {
        let _ = path;
        Box::pin(async { Err(crate::app_error("app.port_unavailable")) })
    }
}

pub trait UrlOpener: Send + Sync {
    fn open(&self, url: String) -> PortFuture<'_, Result<(), AppError>>;
}

pub trait Notifications: Send + Sync {
    fn notify(&self, notification: Notification) -> PortFuture<'_, Result<(), AppError>>;
}

pub trait ClipboardAccess: Send + Sync {
    fn read_text(&self) -> PortFuture<'_, Result<Option<String>, AppError>>;
    fn write_text(&self, text: String) -> PortFuture<'_, Result<(), AppError>>;
}

#[derive(Default)]
#[non_exhaustive]
pub struct PlatformPorts {
    dialogs: Option<Arc<dyn Dialogs>>,
    file_manager: Option<Arc<dyn FileManager>>,
    url_opener: Option<Arc<dyn UrlOpener>>,
    notifications: Option<Arc<dyn Notifications>>,
    clipboard: Option<Arc<dyn ClipboardAccess>>,
    semantic_media_facts: Option<Arc<dyn media::contracts::MediaFactsBackend>>,
    semantic_media_provider: Option<Arc<dyn MediaProviderPlugin>>,
    semantic_clip_materializer: Option<Arc<dyn media::contracts::ClipMaterializer>>,
}

impl PlatformPorts {
    pub fn with_dialogs(mut self, dialogs: Arc<dyn Dialogs>) -> Self {
        self.dialogs = Some(dialogs);
        self
    }

    pub fn with_file_manager(mut self, file_manager: Arc<dyn FileManager>) -> Self {
        self.file_manager = Some(file_manager);
        self
    }

    pub fn with_url_opener(mut self, url_opener: Arc<dyn UrlOpener>) -> Self {
        self.url_opener = Some(url_opener);
        self
    }

    pub fn with_notifications(mut self, notifications: Arc<dyn Notifications>) -> Self {
        self.notifications = Some(notifications);
        self
    }

    pub fn with_clipboard(mut self, clipboard: Arc<dyn ClipboardAccess>) -> Self {
        self.clipboard = Some(clipboard);
        self
    }

    pub fn with_semantic_media_facts(
        mut self,
        facts: Arc<dyn media::contracts::MediaFactsBackend>,
    ) -> Self {
        self.semantic_media_facts = Some(facts);
        self
    }

    pub fn with_semantic_media_provider(mut self, provider: Arc<dyn MediaProviderPlugin>) -> Self {
        self.semantic_media_provider = Some(provider);
        self
    }

    pub fn with_semantic_clip_materializer(
        mut self,
        materializer: Arc<dyn media::contracts::ClipMaterializer>,
    ) -> Self {
        self.semantic_clip_materializer = Some(materializer);
        self
    }

    pub fn dialogs(&self) -> Option<&Arc<dyn Dialogs>> {
        self.dialogs.as_ref()
    }

    pub fn file_manager(&self) -> Option<&Arc<dyn FileManager>> {
        self.file_manager.as_ref()
    }

    pub fn url_opener(&self) -> Option<&Arc<dyn UrlOpener>> {
        self.url_opener.as_ref()
    }

    pub fn notifications(&self) -> Option<&Arc<dyn Notifications>> {
        self.notifications.as_ref()
    }

    pub fn clipboard(&self) -> Option<&Arc<dyn ClipboardAccess>> {
        self.clipboard.as_ref()
    }

    pub fn semantic_media_facts(&self) -> Option<&Arc<dyn media::contracts::MediaFactsBackend>> {
        self.semantic_media_facts.as_ref()
    }

    pub fn semantic_media_provider(&self) -> Option<&Arc<dyn MediaProviderPlugin>> {
        self.semantic_media_provider.as_ref()
    }

    pub fn semantic_clip_materializer(
        &self,
    ) -> Option<&Arc<dyn media::contracts::ClipMaterializer>> {
        self.semantic_clip_materializer.as_ref()
    }
}

impl AppHandle {
    pub fn preview_compilation(
        &self,
        node: NodeKey,
    ) -> Result<TaskHandle<CompileResult>, AppError> {
        crate::semantic_run::spawn_preview_compilation(self, node)
    }

    pub fn plan_semantic_run(
        &self,
        targets: Vec<NodeKey>,
    ) -> Result<TaskHandle<RunQuote>, AppError> {
        crate::semantic_run::spawn_plan_semantic_run(self, targets, false)
    }

    pub fn plan_semantic_node(&self, node: NodeKey) -> Result<TaskHandle<RunQuote>, AppError> {
        crate::semantic_run::spawn_plan_semantic_run(self, vec![node], true)
    }

    pub fn run_semantic_plan(
        &self,
        quote: RunQuote,
        mode: CascadeMode,
    ) -> Result<TaskHandle<RunSummary>, AppError> {
        crate::semantic_run::spawn_run_semantic_plan(self, quote, mode)
    }

    pub fn semantic_candidate_takes(
        &self,
        node: NodeKey,
    ) -> Result<TaskHandle<Vec<CandidateTake>>, AppError> {
        let handle = self.clone();
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let future = async move {
            handle
                .semantic_candidate_takes_inner(node, task_cancel)
                .await
        };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    pub fn resume_semantic_generation(
        &self,
        task: TaskId,
    ) -> Result<TaskHandle<Vec<CandidateTake>>, AppError> {
        let handle = self.clone();
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let future = async move {
            handle
                .resume_semantic_generation_inner(task, task_cancel)
                .await
        };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    pub async fn adopt_semantic_take(
        &self,
        request: AdoptSemanticTake,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.adopt_semantic_take_inner(request, cancel).await })
            .await
    }

    pub async fn discard_semantic_takes(
        &self,
        request: DiscardSemanticTakes,
        cancel: CancellationToken,
    ) -> Result<DiscardReport, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .discard_semantic_takes_inner(request, cancel)
                .await
        })
        .await
    }

    pub async fn save_entity_image(
        &self,
        request: SaveEntityImageRequest,
        cancel: CancellationToken,
    ) -> Result<EntityImageReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.save_entity_image_inner(request, cancel).await })
            .await
    }

    pub async fn adopt_semantic_take_and_save(
        &self,
        adoption: AdoptSemanticTake,
        target: EntityMediaTarget,
        cancel: CancellationToken,
    ) -> Result<EntityImageReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .adopt_semantic_take_and_save_inner(adoption, target, cancel)
                .await
        })
        .await
    }
}

pub struct ProjectLocation(pub(crate) PathBuf);

impl ProjectLocation {
    pub fn new(directory: PathBuf) -> Self {
        Self(directory)
    }
}

#[derive(Clone, Debug)]
pub struct ProjectSummary {
    pub(crate) directory: PathBuf,
    pub(crate) name: String,
    pub(crate) project_id: Option<String>,
}

impl ProjectSummary {
    pub(crate) fn new(directory: PathBuf, name: String, project_id: Option<String>) -> Self {
        Self {
            directory,
            name,
            project_id,
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn project_id(&self) -> Option<&str> {
        self.project_id.as_deref()
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum SaveResolution {
    Reload {
        edit_revision: u64,
    },
    SaveCopy(WorkspacePath),
    Overwrite {
        observed_revision: Option<FileRevision>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExternalFileChange {
    Modified { revision: FileRevision },
    Removed,
}

pub struct AppSnapshot {
    pub(crate) sequence: u64,
    pub(crate) project: Option<ProjectSummary>,
    pub(crate) unavailable: Vec<AppError>,
    pub(crate) tasks: Vec<TaskSnapshot>,
    pub(crate) pending_questions: Vec<PendingQuestion>,
    pub(crate) pending_approvals: Vec<PendingApproval>,
    pub(crate) documents: Vec<DocumentSaveState>,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
}

impl AppSnapshot {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn can_undo(&self) -> bool {
        self.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.can_redo
    }

    pub fn project(&self) -> Option<&ProjectSummary> {
        self.project.as_ref()
    }

    pub fn unavailable_capabilities(&self) -> &[AppError] {
        &self.unavailable
    }

    pub fn tasks(&self) -> &[TaskSnapshot] {
        &self.tasks
    }

    pub fn pending_questions(&self) -> &[PendingQuestion] {
        &self.pending_questions
    }

    pub fn pending_approvals(&self) -> &[PendingApproval] {
        &self.pending_approvals
    }

    pub fn documents(&self) -> &[DocumentSaveState] {
        &self.documents
    }
}

pub struct AppEvents(pub(crate) Option<broadcast::Receiver<(u64, AppEvent)>>);

impl AppEvents {
    pub async fn next(&mut self) -> Option<AppEventDelivery> {
        match self.0.as_mut()?.recv().await {
            Ok((sequence, event)) => Some(AppEventDelivery::Event { sequence, event }),
            Err(broadcast::error::RecvError::Closed) => {
                self.0 = None;
                None
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                self.0 = None;
                Some(AppEventDelivery::ResyncRequired)
            }
        }
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum AppEventDelivery {
    Event { sequence: u64, event: AppEvent },
    ResyncRequired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPolicyConfirmChange {
    pub key: plugins::PolicyKey,
    pub old_value: u64,
    pub new_value: u64,
    pub hard_limit: u64,
}

impl PluginPolicyConfirmChange {
    pub fn key(&self) -> plugins::PolicyKey {
        self.key
    }

    pub fn old_value(&self) -> u64 {
        self.old_value
    }

    pub fn new_value(&self) -> u64 {
        self.new_value
    }

    pub fn hard_limit(&self) -> u64 {
        self.hard_limit
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AppEvent {
    ProjectChanged(Option<ProjectSummary>),
    SemanticCanvasChanged {
        path: WorkspacePath,
        revision: FileRevision,
        snapshot_version: u64,
    },
    ExternalChange {
        path: WorkspacePath,
        change: Option<ExternalFileChange>,
    },
    CapabilityUnavailable(AppError),
    UpdateChanged {
        status: UpdateStatus,
    },
    TaskChanged {
        task: TaskSnapshot,
    },
    TaskRemoved {
        task: TaskId,
    },
    TasksCleared,
    QuestionChanged {
        id: QuestionId,
    },
    ApprovalChanged {
        id: ApprovalId,
    },
    SettingsChanged {
        settings: Settings,
    },
    ProjectsChanged,
    DocumentSaved {
        document: DocumentId,
        revision: FileRevision,
    },
    DocumentSaveFailed {
        document: DocumentId,
        error: AppError,
    },
    DocumentReloaded {
        previous: DocumentId,
        document: DocumentId,
    },
    SemanticSnapshotChanged {
        project: ProjectId,
        version: u64,
        snapshot: Arc<crate::semantic::SemanticSnapshot>,
        paths: Vec<WorkspacePath>,
        symbols: Vec<SymbolId>,
    },
    SemanticCandidatesChanged {
        project: ProjectId,
        epoch: u64,
        version: u64,
        node: NodeKey,
        candidates: Vec<CandidateTake>,
    },
    ProjectHistoryChanged {
        project: ProjectId,
        version: u64,
        can_undo: bool,
        can_redo: bool,
    },
    ProjectEditConflict {
        project: ProjectId,
        transaction: String,
        paths: Vec<WorkspacePath>,
    },
    RepositoryChanged {
        project: ProjectId,
        head: Option<CommitId>,
        status: RepositoryStatus,
    },
    ProjectTrashChanged {
        project: ProjectId,
        version: u64,
    },
    PluginsChanged {
        generation: PluginGeneration,
    },
    PluginSettingsChanged {
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        revision: u64,
    },
    PluginActivityChanged {
        plugin: plugins::PluginId,
    },
    PluginAssistantChanged {
        plugin: plugins::PluginId,
    },
    PluginContributionConfirmRequested {
        request_id: String,
        plugin: plugins::PluginId,
        plugin_name: String,
        kinds: Vec<plugins::AssistantContribution>,
    },
    PluginPolicyConfirmRequested {
        confirmation_id: String,
        plugin_id: String,
        plugin_name: String,
        changes: Vec<PluginPolicyConfirmChange>,
    },
    PluginNodeStatusChanged {
        project: ProjectEpoch,
        canvas: WorkspacePath,
        node: SymbolId,
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        lease: PluginNodeLease,
        present: bool,
    },
    PluginCaptureConfirmationChanged {
        project: ProjectEpoch,
    },
}

type TaskCancel = Arc<dyn Fn() + Send + Sync>;
type TaskResultFuture<T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send>>;

pub struct TaskHandle<T> {
    pub(crate) id: TaskId,
    pub(crate) cancel: Option<TaskCancel>,
    pub(crate) result: Option<TaskResultFuture<T>>,
}

impl<T> TaskHandle<T> {
    pub fn id(&self) -> &TaskId {
        &self.id
    }

    pub fn cancel(&self) {
        if let Some(cancel) = &self.cancel {
            cancel();
        }
    }

    pub async fn result(self) -> Result<T, AppError> {
        match self.result {
            Some(result) => result.await,
            None => Err(unavailable()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct QuestionId(pub(crate) String);

impl QuestionId {
    pub fn from_host(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for QuestionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ApprovalId(pub(crate) String);

impl ApprovalId {
    pub fn from_host(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ApprovalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug)]
pub struct PendingQuestion {
    pub(crate) id: QuestionId,
    pub(crate) project: Option<ProjectSummary>,
    pub(crate) task: Option<TaskId>,
    pub(crate) request: QuestionRequest,
}

impl PendingQuestion {
    pub fn id(&self) -> &QuestionId {
        &self.id
    }

    pub fn project(&self) -> Option<&ProjectSummary> {
        self.project.as_ref()
    }

    pub fn task(&self) -> Option<&TaskId> {
        self.task.as_ref()
    }

    pub fn request(&self) -> &QuestionRequest {
        &self.request
    }

    #[doc(hidden)]
    pub fn for_snapshot(id: QuestionId, request: QuestionRequest) -> Self {
        Self {
            id,
            project: None,
            task: None,
            request,
        }
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub enum ApprovalRequest {
    ProcessLaunch {
        server: McpServerId,
        digest: ApprovalDigest,
    },
    NonLoopbackHttp {
        server: McpServerId,
        digest: ApprovalDigest,
    },
    BundleInstall {
        plan: McpBundleDigest,
    },
    BundleRemoval {
        bundle: uuid::Uuid,
    },
    RuntimeProbe {
        kind: McpBundleRuntimeKind,
        path: PathBuf,
    },
    AgentCommand {
        approval: CommandApproval,
    },
    AgentPatch {
        approval: PatchApproval,
    },
    AgentPluginTool {
        approval: PluginToolApproval,
    },
    SemanticGenerationGate {
        quote: TaskId,
        layer: usize,
        candidates: Vec<CandidateTake>,
    },
}

#[derive(Clone)]
pub struct PendingApproval {
    pub(crate) id: ApprovalId,
    pub(crate) project: Option<ProjectSummary>,
    pub(crate) task: Option<TaskId>,
    pub(crate) session: Option<SessionHandle>,
    pub(crate) request: ApprovalRequest,
}

impl PendingApproval {
    pub fn id(&self) -> &ApprovalId {
        &self.id
    }

    pub fn request(&self) -> &ApprovalRequest {
        &self.request
    }

    pub fn project(&self) -> Option<&ProjectSummary> {
        self.project.as_ref()
    }

    pub fn task(&self) -> Option<&TaskId> {
        self.task.as_ref()
    }

    pub fn session(&self) -> Option<&SessionHandle> {
        self.session.as_ref()
    }

    #[doc(hidden)]
    pub fn for_snapshot(id: ApprovalId, request: ApprovalRequest) -> Self {
        Self {
            id,
            project: None,
            task: None,
            session: None,
            request,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApprovalDecision {
    Approve,
    Deny,
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectorGrantScope {
    ProcessLaunch,
    NonLoopbackHttp,
}

#[derive(Clone)]
pub struct ConnectorGrant {
    pub(crate) server: McpServerId,
    pub(crate) scope: ConnectorGrantScope,
    pub(crate) digest: ApprovalDigest,
    pub(crate) granted_at_ms: u64,
}

impl ConnectorGrant {
    pub fn server(&self) -> &McpServerId {
        &self.server
    }

    pub fn scope(&self) -> ConnectorGrantScope {
        self.scope
    }

    pub fn digest(&self) -> &ApprovalDigest {
        &self.digest
    }

    pub fn granted_at_ms(&self) -> u64 {
        self.granted_at_ms
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TaskState {
    Queued,
    Running,
    Succeeded,
    Failed(AppError),
    Cancelled,
    Interrupted,
    ResultUnknown(AppError),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TaskType {
    ImageGeneration,
    VideoGeneration,
    AudioGeneration,
    CanvasRun,
    AgentRun,
    AssetImport,
    ProjectExport,
    ProjectClone,
    TextSearch,
    TextReplace,
    Quote,
    ProviderSetup,
    Update,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct TaskSource {
    pub(crate) project_id: Option<u64>,
    pub(crate) project_name: Option<String>,
    pub(crate) node: Option<NodeId>,
    pub(crate) node_label: Option<String>,
    pub(crate) asset: Option<AssetPath>,
}

impl TaskSource {
    pub fn project(project_id: u64, project_name: impl Into<String>) -> Self {
        Self {
            project_id: Some(project_id),
            project_name: Some(project_name.into()),
            ..Self::default()
        }
    }

    pub fn with_node(mut self, node: NodeId) -> Self {
        self.node = Some(node);
        self
    }

    pub fn with_node_label(mut self, label: impl Into<String>) -> Self {
        self.node_label = Some(label.into());
        self
    }

    pub fn with_asset(mut self, asset: AssetPath) -> Self {
        self.asset = Some(asset);
        self
    }

    pub fn project_name(&self) -> Option<&str> {
        self.project_name.as_deref()
    }

    pub fn project_id(&self) -> Option<u64> {
        self.project_id
    }

    pub fn node(&self) -> Option<&NodeId> {
        self.node.as_ref()
    }

    pub fn node_label(&self) -> Option<&str> {
        self.node_label.as_deref()
    }

    pub fn asset(&self) -> Option<&AssetPath> {
        self.asset.as_ref()
    }

    pub(crate) fn set_project_name(&mut self, name: impl Into<String>) {
        self.project_name = Some(name.into());
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.project_id.is_none()
            && self.project_name.is_none()
            && self.node.is_none()
            && self.node_label.is_none()
            && self.asset.is_none()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TaskResultPath {
    ProjectFile(WorkspacePath),
    Asset(AssetPath),
}

#[derive(Clone, Debug)]
pub struct TaskResultMedia {
    pub(crate) path: TaskResultPath,
    pub(crate) asset_type: AssetType,
}

impl TaskResultMedia {
    pub fn project_file(path: WorkspacePath, asset_type: AssetType) -> Self {
        Self {
            path: TaskResultPath::ProjectFile(path),
            asset_type,
        }
    }

    pub fn asset(path: AssetPath, asset_type: AssetType) -> Self {
        Self {
            path: TaskResultPath::Asset(path),
            asset_type,
        }
    }

    pub fn path(&self) -> &TaskResultPath {
        &self.path
    }

    pub fn asset_type(&self) -> AssetType {
        self.asset_type
    }
}

#[derive(Clone, Debug, Default)]
pub struct TaskResult {
    pub(crate) media: Vec<TaskResultMedia>,
}

impl TaskResult {
    pub fn media(media: Vec<TaskResultMedia>) -> Self {
        Self { media }
    }

    pub fn media_items(&self) -> &[TaskResultMedia] {
        &self.media
    }

    pub fn is_empty(&self) -> bool {
        self.media.is_empty()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TaskDisplay {
    pub(crate) name: String,
    pub(crate) task_type: TaskType,
    pub(crate) source: TaskSource,
    pub(crate) started_at: Instant,
    pub(crate) finished_at: Option<Instant>,
    pub(crate) retryable: bool,
    pub(crate) result: Option<TaskResult>,
}

impl TaskDisplay {
    pub(crate) fn new(name: String, task_type: TaskType, source: TaskSource) -> Self {
        Self {
            name,
            task_type,
            source,
            started_at: Instant::now(),
            finished_at: None,
            retryable: false,
            result: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TaskSnapshot {
    pub(crate) id: TaskId,
    pub(crate) display: Box<TaskDisplay>,
    pub(crate) progress: Option<TaskProgress>,
    pub(crate) cancellation_requested: bool,
    pub(crate) state: TaskState,
}

impl TaskSnapshot {
    pub fn id(&self) -> &TaskId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.display.name
    }

    pub fn task_type(&self) -> TaskType {
        self.display.task_type
    }

    pub fn source(&self) -> &TaskSource {
        &self.display.source
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        self.display
            .finished_at
            .unwrap_or(now)
            .saturating_duration_since(self.display.started_at)
    }

    pub fn retryable(&self) -> bool {
        self.display.retryable
    }

    pub fn result(&self) -> Option<&TaskResult> {
        self.display.result.as_ref()
    }

    pub fn progress(&self) -> Option<&TaskProgress> {
        self.progress.as_ref()
    }

    pub fn cancellation_requested(&self) -> bool {
        self.cancellation_requested
    }

    pub fn state(&self) -> &TaskState {
        &self.state
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub(crate) revision: SettingsRevision,
    pub(crate) values: Map<String, Value>,
}

impl Settings {
    pub fn revision(&self) -> &SettingsRevision {
        &self.revision
    }

    pub fn value(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn values(&self) -> &Map<String, Value> {
        &self.values
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct SettingsPatch {
    pub(crate) values: Map<String, Value>,
    pub(crate) paths: Vec<(Vec<String>, Value)>,
}

impl SettingsPatch {
    pub fn new(values: Map<String, Value>) -> Self {
        Self {
            values,
            paths: Vec::new(),
        }
    }

    pub fn with_value(mut self, key: impl Into<String>, value: Value) -> Self {
        self.values.insert(key.into(), value);
        self
    }

    pub fn with_path(mut self, path: Vec<String>, value: Value) -> Self {
        self.paths.push((path, value));
        self
    }

    pub fn values(&self) -> &Map<String, Value> {
        &self.values
    }

    pub fn paths(&self) -> &[(Vec<String>, Value)] {
        &self.paths
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PendingAgentMessage {
    pub(crate) content: String,
    pub(crate) attachments: Vec<Attachment>,
}

impl PendingAgentMessage {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            attachments: Vec::new(),
        }
    }

    pub fn with_attachments(mut self, attachments: Vec<Attachment>) -> Self {
        self.attachments = attachments;
        self
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn attachments(&self) -> &[Attachment] {
        &self.attachments
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct NewSemanticProject {
    pub(crate) directory: PathBuf,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) creative_defaults: CreativeDefaults,
    pub(crate) message: Option<PendingAgentMessage>,
}

impl Default for NewSemanticProject {
    fn default() -> Self {
        Self {
            directory: PathBuf::new(),
            name: String::new(),
            description: None,
            creative_defaults: CreativeDefaults::default(),
            message: None,
        }
    }
}

impl NewSemanticProject {
    pub fn new(directory: PathBuf, name: impl Into<String>) -> Self {
        Self {
            directory,
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    pub fn with_creative_defaults(mut self, creative_defaults: CreativeDefaults) -> Self {
        self.creative_defaults = creative_defaults;
        self
    }

    pub fn with_message(mut self, message: PendingAgentMessage) -> Self {
        self.message = Some(message);
        self
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn creative_defaults(&self) -> &CreativeDefaults {
        &self.creative_defaults
    }

    pub fn message(&self) -> Option<&PendingAgentMessage> {
        self.message.as_ref()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticProjectOverview {
    pub(crate) project_id: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) directory: PathBuf,
    pub(crate) cover: Option<WorkspacePath>,
}

impl SemanticProjectOverview {
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn cover(&self) -> Option<&WorkspacePath> {
        self.cover.as_ref()
    }

    pub fn cover_seed(&self) -> &str {
        &self.project_id
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct ProjectDirectoryStatus {
    pub(crate) exists: bool,
    pub(crate) empty: bool,
    pub(crate) writable: bool,
}

impl ProjectDirectoryStatus {
    pub fn new(exists: bool, empty: bool, writable: bool) -> Self {
        Self {
            exists,
            empty,
            writable,
        }
    }

    pub fn exists(&self) -> bool {
        self.exists
    }

    pub fn is_empty(&self) -> bool {
        self.empty
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct CloneProjectRequest {
    pub(crate) url: String,
    pub(crate) name: Option<String>,
}

impl CloneProjectRequest {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            name: None,
        }
    }

    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

pub struct ProjectExport {
    pub(crate) summary: ExportSummary,
}

impl ProjectExport {
    pub fn summary(&self) -> &ExportSummary {
        &self.summary
    }
}

#[derive(Clone, Debug)]
pub struct ProjectEntry {
    pub(crate) entry: DirectoryEntry,
}

impl ProjectEntry {
    pub fn path(&self) -> &WorkspacePath {
        self.entry.path()
    }

    pub fn entry_type(&self) -> EntryType {
        self.entry.entry_type()
    }

    pub fn is_directory(&self) -> bool {
        self.entry.entry_type() == EntryType::Directory
    }
}

#[derive(Clone, Debug)]
pub struct ProjectFileSource {
    pub(crate) path: WorkspacePath,
    pub(crate) absolute_path: PathBuf,
    pub(crate) info: FileInfo,
    pub(crate) mime_type: String,
    pub(crate) revision: Option<FileRevision>,
}

impl ProjectFileSource {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn absolute_path(&self) -> &Path {
        &self.absolute_path
    }

    pub fn info(&self) -> &FileInfo {
        &self.info
    }

    pub fn size(&self) -> u64 {
        self.info.size()
    }

    pub fn modified_ms(&self) -> u64 {
        self.info
            .modified()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or_default()
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    pub fn revision(&self) -> Option<&FileRevision> {
        self.revision.as_ref()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MediaFileInfo {
    revision: Option<FileRevision>,
    size_bytes: Option<u64>,
    modified_milliseconds: Option<u64>,
    dimensions: Option<(u32, u32)>,
    duration_milliseconds: Option<u64>,
    mime_type: Option<String>,
    error: Option<MediaFactError>,
}

impl MediaFileInfo {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_revision(mut self, revision: FileRevision) -> Self {
        self.revision = Some(revision);
        self
    }

    pub fn with_size_bytes(mut self, size: u64) -> Self {
        self.size_bytes = Some(size);
        self
    }

    pub fn with_modified_milliseconds(mut self, modified: u64) -> Self {
        self.modified_milliseconds = Some(modified);
        self
    }

    pub fn with_dimensions(mut self, width: u32, height: u32) -> Self {
        self.dimensions = Some((width, height));
        self
    }

    pub fn with_duration_milliseconds(mut self, duration: u64) -> Self {
        self.duration_milliseconds = Some(duration);
        self
    }

    pub fn with_mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = Some(mime_type.into());
        self
    }

    pub fn with_error(mut self, error: MediaFactError) -> Self {
        self.error = Some(error);
        self
    }

    pub fn revision(&self) -> Option<&FileRevision> {
        self.revision.as_ref()
    }

    pub fn size_bytes(&self) -> Option<u64> {
        self.size_bytes
    }

    pub fn modified_milliseconds(&self) -> Option<u64> {
        self.modified_milliseconds
    }

    pub fn dimensions(&self) -> Option<(u32, u32)> {
        self.dimensions
    }

    pub fn duration_milliseconds(&self) -> Option<u64> {
        self.duration_milliseconds
    }

    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }

    pub fn error(&self) -> Option<MediaFactError> {
        self.error
    }
}

#[derive(Clone, Debug)]
pub struct ImportedImage {
    pub(crate) path: WorkspacePath,
    pub(crate) size: u64,
    pub(crate) mime_type: String,
}

impl ImportedImage {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum CascadeMode {
    Single,
    #[default]
    Automatic,
    StepWithGate,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CandidateTakeId {
    task: TaskId,
    output_index: u32,
}

impl CandidateTakeId {
    pub fn new(task: TaskId, output_index: u32) -> Self {
        Self { task, output_index }
    }

    pub fn task(&self) -> &TaskId {
        &self.task
    }

    pub fn output_index(&self) -> u32 {
        self.output_index
    }
}

impl fmt::Display for CandidateTakeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.task, self.output_index)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct CandidateCost {
    total: Option<f64>,
    price: String,
}

impl CandidateCost {
    pub fn new(total: Option<f64>, price: impl Into<String>) -> Self {
        Self {
            total: total.filter(|total| total.is_finite() && *total >= 0.0),
            price: price.into(),
        }
    }

    pub fn total(&self) -> Option<f64> {
        self.total
    }

    pub fn price(&self) -> &str {
        &self.price
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CandidateTakePreview {
    Media {
        media_type: MediaType,
        mime_type: String,
        size_bytes: u64,
        width: Option<u32>,
        height: Option<u32>,
        duration_milliseconds: Option<u64>,
    },
    Text {
        characters: usize,
        excerpt: String,
    },
}

impl CandidateTakePreview {
    pub fn media(media_type: MediaType, mime_type: impl Into<String>, size_bytes: u64) -> Self {
        Self::Media {
            media_type,
            mime_type: mime_type.into(),
            size_bytes,
            width: None,
            height: None,
            duration_milliseconds: None,
        }
    }

    pub fn text(characters: usize, excerpt: impl Into<String>) -> Self {
        Self::Text {
            characters,
            excerpt: excerpt.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CandidateTake {
    id: CandidateTakeId,
    project: ProjectId,
    node: NodeKey,
    preview: CandidateTakePreview,
    media_path: Option<String>,
    created_at_milliseconds: u64,
    cost: Option<CandidateCost>,
    trash_expires_at_milliseconds: Option<i64>,
    adopted: bool,
}

impl CandidateTake {
    pub fn new(
        id: CandidateTakeId,
        project: ProjectId,
        node: NodeKey,
        preview: CandidateTakePreview,
        created_at_milliseconds: u64,
    ) -> Self {
        Self {
            id,
            project,
            node,
            preview,
            media_path: None,
            created_at_milliseconds,
            cost: None,
            trash_expires_at_milliseconds: None,
            adopted: false,
        }
    }

    pub fn with_media_path(mut self, path: impl Into<String>) -> Self {
        self.media_path = Some(path.into());
        self
    }

    pub fn with_cost(mut self, cost: CandidateCost) -> Self {
        self.cost = Some(cost);
        self
    }

    pub fn with_trash_expiry(mut self, expires_at_milliseconds: i64) -> Self {
        if !self.adopted {
            self.trash_expires_at_milliseconds = Some(expires_at_milliseconds);
        }
        self
    }

    pub fn with_adopted(mut self, adopted: bool) -> Self {
        self.adopted = adopted;
        if adopted {
            self.trash_expires_at_milliseconds = None;
        }
        self
    }

    pub fn id(&self) -> &CandidateTakeId {
        &self.id
    }

    pub fn project(&self) -> &ProjectId {
        &self.project
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn node_id(&self) -> &SymbolId {
        self.node.id()
    }

    pub fn preview(&self) -> &CandidateTakePreview {
        &self.preview
    }

    pub fn media_path(&self) -> Option<&str> {
        self.media_path.as_deref()
    }

    pub fn created_at_milliseconds(&self) -> u64 {
        self.created_at_milliseconds
    }

    pub fn cost(&self) -> Option<&CandidateCost> {
        self.cost.as_ref()
    }

    pub fn trash_expires_at_milliseconds(&self) -> Option<i64> {
        if self.adopted {
            None
        } else {
            self.trash_expires_at_milliseconds
        }
    }

    pub fn is_adopted(&self) -> bool {
        self.adopted
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AdoptSemanticTake {
    epoch: ProjectEpoch,
    node: NodeKey,
    take: CandidateTakeId,
}

impl AdoptSemanticTake {
    pub fn new(epoch: ProjectEpoch, node: NodeKey, take: CandidateTakeId) -> Self {
        Self { epoch, node, take }
    }

    pub fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn node_id(&self) -> &SymbolId {
        self.node.id()
    }

    pub fn take(&self) -> &CandidateTakeId {
        &self.take
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiscardSemanticTakes {
    epoch: ProjectEpoch,
    node: NodeKey,
    takes: Vec<CandidateTakeId>,
}

impl DiscardSemanticTakes {
    pub fn new(epoch: ProjectEpoch, node: NodeKey, takes: Vec<CandidateTakeId>) -> Self {
        Self { epoch, node, takes }
    }

    pub(crate) fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub(crate) fn node(&self) -> &NodeKey {
        &self.node
    }

    pub(crate) fn takes(&self) -> &[CandidateTakeId] {
        &self.takes
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DiscardReport {
    discarded: Vec<CandidateTakeId>,
    trash: Vec<TrashId>,
}

impl DiscardReport {
    pub(crate) fn new(discarded: Vec<CandidateTakeId>, trash: Vec<TrashId>) -> Self {
        Self { discarded, trash }
    }

    pub fn discarded(&self) -> &[CandidateTakeId] {
        &self.discarded
    }

    pub fn trash(&self) -> &[TrashId] {
        &self.trash
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EntityMediaTarget {
    entity: SymbolId,
    variant: SymbolId,
    expected_entity_revision: FileRevision,
    placement: EntityMediaPlacement,
    media_name: Option<String>,
    new_variant_name: Option<String>,
}

impl EntityMediaTarget {
    pub fn new(
        entity: SymbolId,
        variant: SymbolId,
        expected_entity_revision: FileRevision,
        placement: EntityMediaPlacement,
    ) -> Self {
        Self {
            entity,
            variant,
            expected_entity_revision,
            placement,
            media_name: None,
            new_variant_name: None,
        }
    }

    pub fn with_media_name(mut self, name: impl Into<String>) -> Self {
        self.media_name = Some(name.into());
        self
    }

    pub fn with_new_variant_name(mut self, name: impl Into<String>) -> Self {
        self.new_variant_name = Some(name.into());
        self
    }

    pub fn new_variant_name(&self) -> Option<&str> {
        self.new_variant_name.as_deref()
    }

    pub fn entity(&self) -> &SymbolId {
        &self.entity
    }

    pub fn variant(&self) -> &SymbolId {
        &self.variant
    }

    pub fn expected_entity_revision(&self) -> &FileRevision {
        &self.expected_entity_revision
    }

    pub fn placement(&self) -> EntityMediaPlacement {
        self.placement
    }

    pub fn media_name(&self) -> Option<&str> {
        self.media_name.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntityImageSource {
    Candidate {
        node: NodeKey,
        take: CandidateTakeId,
    },
    AdoptedOutput {
        node: NodeKey,
        expected_result_revision: FileRevision,
    },
}

impl EntityImageSource {
    pub fn candidate(node: NodeKey, take: CandidateTakeId) -> Self {
        Self::Candidate { node, take }
    }

    pub fn adopted_output(node: NodeKey, expected_result_revision: FileRevision) -> Self {
        Self::AdoptedOutput {
            node,
            expected_result_revision,
        }
    }

    pub fn node(&self) -> &NodeKey {
        match self {
            Self::Candidate { node, .. } | Self::AdoptedOutput { node, .. } => node,
        }
    }

    pub fn node_id(&self) -> &SymbolId {
        self.node().id()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SaveEntityImageRequest {
    epoch: ProjectEpoch,
    source: EntityImageSource,
    target: EntityMediaTarget,
}

impl SaveEntityImageRequest {
    pub fn new(epoch: ProjectEpoch, source: EntityImageSource, target: EntityMediaTarget) -> Self {
        Self {
            epoch,
            source,
            target,
        }
    }

    pub fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub fn source(&self) -> &EntityImageSource {
        &self.source
    }

    pub fn target(&self) -> &EntityMediaTarget {
        &self.target
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct EntityImageReceipt {
    transaction: TransactionReceipt,
    entity: SymbolId,
    variant: SymbolId,
    media_id: SymbolId,
    media_path: WorkspacePath,
    became_primary: bool,
}

impl EntityImageReceipt {
    pub(crate) fn new(
        transaction: TransactionReceipt,
        entity: SymbolId,
        variant: SymbolId,
        media_id: SymbolId,
        media_path: WorkspacePath,
        became_primary: bool,
    ) -> Self {
        Self {
            transaction,
            entity,
            variant,
            media_id,
            media_path,
            became_primary,
        }
    }

    pub fn transaction(&self) -> &TransactionReceipt {
        &self.transaction
    }

    pub fn entity(&self) -> &SymbolId {
        &self.entity
    }

    pub fn variant(&self) -> &SymbolId {
        &self.variant
    }

    pub fn media_id(&self) -> &SymbolId {
        &self.media_id
    }

    pub fn media_path(&self) -> &WorkspacePath {
        &self.media_path
    }

    pub fn became_primary(&self) -> bool {
        self.became_primary
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunQuoteReason {
    Scheduled { prerequisite: bool },
    Skipped { reason: SkipReason },
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RunQuoteState {
    PendingUpstream,
    Unknown,
    Known(ProviderPrice),
}

impl RunQuoteState {
    pub fn price(&self) -> Option<&ProviderPrice> {
        match self {
            Self::PendingUpstream | Self::Unknown => None,
            Self::Known(price) => Some(price),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RunQuoteEntry {
    node: NodeKey,
    reason: RunQuoteReason,
    version: u64,
    diagnostics: Vec<Diagnostic>,
    quote: RunQuoteState,
}

impl RunQuoteEntry {
    pub(crate) fn new(
        node: NodeKey,
        reason: RunQuoteReason,
        version: u64,
        quote: RunQuoteState,
    ) -> Self {
        Self {
            node,
            reason,
            version,
            diagnostics: Vec::new(),
            quote,
        }
    }

    pub(crate) fn with_diagnostics(mut self, diagnostics: Vec<Diagnostic>) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn node_id(&self) -> &SymbolId {
        self.node.id()
    }

    pub fn reason(&self) -> RunQuoteReason {
        self.reason
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn quote(&self) -> &RunQuoteState {
        &self.quote
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RunQuote {
    id: TaskId,
    epoch: ProjectEpoch,
    snapshot_version: u64,
    layers: Vec<Vec<NodeKey>>,
    entries: Vec<RunQuoteEntry>,
    binding: RunQuoteBinding,
}

impl RunQuote {
    pub(crate) fn new(
        id: TaskId,
        epoch: ProjectEpoch,
        snapshot_version: u64,
        layers: Vec<Vec<NodeKey>>,
        entries: Vec<RunQuoteEntry>,
        binding: RunQuoteBinding,
    ) -> Self {
        Self {
            id,
            epoch,
            snapshot_version,
            layers,
            entries,
            binding,
        }
    }

    pub fn id(&self) -> &TaskId {
        &self.id
    }

    pub fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub fn snapshot_version(&self) -> u64 {
        self.snapshot_version
    }

    pub fn layers(&self) -> &[Vec<NodeKey>] {
        &self.layers
    }

    pub fn entries(&self) -> &[RunQuoteEntry] {
        &self.entries
    }

    pub(crate) fn binding(&self) -> &RunQuoteBinding {
        &self.binding
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunDisposition {
    Locked,
    Blocked,
    Ready,
    Adopted,
    Failed,
    Cancelled,
    ResultUnknown,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SemanticRunOutcome {
    node: NodeKey,
    disposition: RunDisposition,
    candidates: Vec<CandidateTakeId>,
    adopted: Option<CandidateTakeId>,
    diagnostics: Vec<Diagnostic>,
}

impl SemanticRunOutcome {
    pub(crate) fn new(node: NodeKey, disposition: RunDisposition) -> Self {
        Self {
            node,
            disposition,
            candidates: Vec::new(),
            adopted: None,
            diagnostics: Vec::new(),
        }
    }

    pub(crate) fn with_candidates(mut self, candidates: Vec<CandidateTakeId>) -> Self {
        self.candidates = candidates;
        self
    }

    pub(crate) fn with_adopted(mut self, adopted: CandidateTakeId) -> Self {
        self.adopted = Some(adopted);
        self
    }

    pub(crate) fn with_diagnostics(mut self, diagnostics: Vec<Diagnostic>) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub fn node(&self) -> &NodeKey {
        &self.node
    }

    pub fn node_id(&self) -> &SymbolId {
        self.node.id()
    }

    pub fn disposition(&self) -> RunDisposition {
        self.disposition
    }

    pub fn candidates(&self) -> &[CandidateTakeId] {
        &self.candidates
    }

    pub fn adopted(&self) -> Option<&CandidateTakeId> {
        self.adopted.as_ref()
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct SemanticAgentFix {
    start: usize,
    end: usize,
    replacement: String,
}

impl SemanticAgentFix {
    pub fn new(start: usize, end: usize, replacement: impl Into<String>) -> Self {
        Self {
            start,
            end,
            replacement: replacement.into(),
        }
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn replacement(&self) -> &str {
        &self.replacement
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct SemanticAgentDiagnostic {
    path: String,
    revision: String,
    line: usize,
    column: usize,
    code: String,
    message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range_start: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range_end: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fix: Option<SemanticAgentFix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    severity: Option<String>,
    #[serde(default)]
    pending: bool,
}

impl SemanticAgentDiagnostic {
    pub fn new(
        path: String,
        revision: String,
        line: usize,
        column: usize,
        code: String,
        message: String,
    ) -> Self {
        Self {
            path,
            revision,
            line,
            column,
            code,
            message,
            range_start: None,
            range_end: None,
            fix: None,
            severity: None,
            pending: false,
        }
    }

    pub fn with_byte_range(mut self, start: usize, end: usize) -> Self {
        self.range_start = Some(start);
        self.range_end = Some(end);
        self
    }

    pub fn with_fix(mut self, fix: SemanticAgentFix) -> Self {
        self.fix = Some(fix);
        self
    }

    pub fn with_severity(mut self, severity: impl Into<String>) -> Self {
        self.severity = Some(severity.into());
        self
    }

    pub fn with_pending(mut self, pending: bool) -> Self {
        self.pending = pending;
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn line(&self) -> usize {
        self.line
    }

    pub fn column(&self) -> usize {
        self.column
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn byte_range(&self) -> Option<(usize, usize)> {
        self.range_start.zip(self.range_end)
    }

    pub fn fix(&self) -> Option<&SemanticAgentFix> {
        self.fix.as_ref()
    }

    pub fn severity(&self) -> Option<&str> {
        self.severity.as_deref()
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn summary_line(&self) -> String {
        format!(
            "{}:{}:{} [{}] {}",
            self.path, self.line, self.column, self.code, self.message
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RunSummary {
    outcomes: Vec<SemanticRunOutcome>,
}

impl RunSummary {
    pub(crate) fn new(outcomes: Vec<SemanticRunOutcome>) -> Self {
        Self { outcomes }
    }

    pub fn outcomes(&self) -> &[SemanticRunOutcome] {
        &self.outcomes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptHelpIntent {
    Refine,
    WriteFully,
    AddDetail,
    MoreCinematic,
    Shorter,
    ChangeScene,
    MatchNeighbors,
}

impl PromptHelpIntent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Refine => "refine",
            Self::WriteFully => "write_fully",
            Self::AddDetail => "add_detail",
            Self::MoreCinematic => "more_cinematic",
            Self::Shorter => "shorter",
            Self::ChangeScene => "change_scene",
            Self::MatchNeighbors => "match_neighbors",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptHelpTurn {
    node: SymbolId,
    live_prompt: String,
    intent: PromptHelpIntent,
}

impl PromptHelpTurn {
    pub fn new(node: SymbolId, live_prompt: impl Into<String>, intent: PromptHelpIntent) -> Self {
        Self {
            node,
            live_prompt: live_prompt.into(),
            intent,
        }
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn live_prompt(&self) -> &str {
        &self.live_prompt
    }

    pub fn intent(&self) -> PromptHelpIntent {
        self.intent
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PromptProposalStatus {
    Pending,
    Valid,
    Invalid,
    Accepted,
    Discarded,
    Superseded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptProposalDiagnostic {
    code: String,
    severity: String,
    message: String,
    field: Option<String>,
    expected: Option<String>,
    range: Option<Range<usize>>,
}

impl PromptProposalDiagnostic {
    pub(crate) fn new(
        code: impl Into<String>,
        severity: impl Into<String>,
        message: impl Into<String>,
        field: Option<String>,
        expected: Option<String>,
        range: Option<Range<usize>>,
    ) -> Self {
        Self {
            code: code.into(),
            severity: severity.into(),
            message: message.into(),
            field,
            expected,
            range,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn severity(&self) -> &str {
        &self.severity
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn field(&self) -> Option<&str> {
        self.field.as_deref()
    }

    pub fn expected(&self) -> Option<&str> {
        self.expected.as_deref()
    }

    pub fn range(&self) -> Option<&Range<usize>> {
        self.range.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptProposal {
    call_id: String,
    node: SymbolId,
    base_prompt: String,
    proposed_prompt: String,
    summary: Option<String>,
    diagnostics: Vec<PromptProposalDiagnostic>,
    status: PromptProposalStatus,
}

impl PromptProposal {
    pub(crate) fn new(
        call_id: String,
        node: SymbolId,
        base_prompt: String,
        proposed_prompt: String,
        summary: Option<String>,
        diagnostics: Vec<PromptProposalDiagnostic>,
        status: PromptProposalStatus,
    ) -> Self {
        Self {
            call_id,
            node,
            base_prompt,
            proposed_prompt,
            summary,
            diagnostics,
            status,
        }
    }

    pub fn call_id(&self) -> &str {
        &self.call_id
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn base_prompt(&self) -> &str {
        &self.base_prompt
    }

    pub fn proposed_prompt(&self) -> &str {
        &self.proposed_prompt
    }

    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub fn diagnostics(&self) -> &[PromptProposalDiagnostic] {
        &self.diagnostics
    }

    pub fn status(&self) -> PromptProposalStatus {
        self.status
    }
}

#[derive(Clone, Debug)]
pub struct AgentMessage {
    pub(crate) session: SessionHandle,
    pub(crate) message: UserMessage,
    pub(crate) options: RunOptions,
    pub(crate) prompt_help: Option<PromptHelpTurn>,
}

impl AgentMessage {
    pub fn new(session: SessionHandle, message: UserMessage, options: RunOptions) -> Self {
        Self {
            session,
            message,
            options,
            prompt_help: None,
        }
    }

    pub fn with_prompt_help(mut self, turn: PromptHelpTurn) -> Self {
        self.prompt_help = Some(turn);
        self
    }

    pub fn session(&self) -> &SessionHandle {
        &self.session
    }

    pub fn message(&self) -> &UserMessage {
        &self.message
    }

    pub fn options(&self) -> &RunOptions {
        &self.options
    }

    pub fn prompt_help(&self) -> Option<&PromptHelpTurn> {
        self.prompt_help.as_ref()
    }
}

#[derive(Clone, Debug)]
pub struct AgentOutput {
    pub(crate) run_id: RunId,
    pub(crate) session: SessionHandle,
    pub(crate) outcome: RunOutcome,
}

impl AgentOutput {
    pub fn run_id(&self) -> &RunId {
        &self.run_id
    }

    pub fn session(&self) -> &SessionHandle {
        &self.session
    }

    pub fn outcome(&self) -> &RunOutcome {
        &self.outcome
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "the public command result keeps session snapshots unboxed"
)]
#[non_exhaustive]
pub enum AgentCommandResult {
    SessionChanged(SessionSnapshot),
    Branched(SessionHandle),
    Started(TaskHandle<AgentOutput>),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ConnectorSettingsRevision(pub(crate) String);

impl ConnectorSettingsRevision {
    pub fn from_host(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConnectorSettingsRevision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

pub fn mcp_server_id_from_host(value: &str) -> Option<McpServerId> {
    uuid::Uuid::parse_str(value)
        .ok()
        .map(McpServerId::from_uuid)
}

#[derive(Clone, Debug)]
pub struct ConnectorSettingsSnapshot {
    pub(crate) revision: ConnectorSettingsRevision,
    pub(crate) settings: Value,
    pub(crate) view: ConnectorSettingsView,
}

impl ConnectorSettingsSnapshot {
    pub fn revision(&self) -> &ConnectorSettingsRevision {
        &self.revision
    }

    pub fn settings(&self) -> &Value {
        &self.settings
    }

    pub fn view(&self) -> &ConnectorSettingsView {
        &self.view
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ConnectorSettingsView {
    pub mcp_servers: Vec<McpServerView>,
    pub mcp_bundles: Vec<Value>,
    pub remote_teams: BTreeMap<String, RemoteTeamView>,
    pub browser: BrowserSettingsView,
    pub web_search: WebSearchSettingsView,
    pub web_fetch: WebFetchSettingsView,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: String,
    pub bundle_id: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, Value>,
    pub cwd: Option<PathBuf>,
    pub url: Option<String>,
    pub headers: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct RemoteTeamView {
    pub card_url: String,
    pub approved_service_origin: Option<String>,
    pub enabled: bool,
    pub token_configured: bool,
    pub installed_at_ms: i64,
    pub card: Value,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct BrowserSettingsView {
    pub executable_path: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct WebSearchSettingsView {
    pub provider: String,
    pub max_results: u8,
    pub timeout_ms: u64,
    pub deepseek_configured: bool,
    pub tavily_configured: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct WebFetchSettingsView {
    pub max_chars: usize,
    pub timeout_ms: u64,
    pub network: String,
}

#[derive(Clone)]
#[non_exhaustive]
pub enum ConnectorSettingsCommand {
    UpsertMcpServer {
        server: McpServerInput,
    },
    RemoveMcpServer {
        server: McpServerId,
    },
    SetMcpServerEnabled {
        server: McpServerId,
        enabled: bool,
    },
    ImportMcpServers {
        source: String,
    },
    RemoveRemoteTeam {
        name: String,
    },
    SetRemoteTeamEnabled {
        name: String,
        enabled: bool,
    },
    ReplaceBrowser {
        executable_path: Option<PathBuf>,
    },
    ReplaceWebSearch {
        provider: String,
        max_results: u8,
        timeout_ms: u64,
        deepseek_api_key: Option<String>,
        tavily_api_key: Option<String>,
    },
    ReplaceWebFetch {
        max_chars: usize,
        timeout_ms: u64,
        network: String,
    },
}

impl std::fmt::Debug for ConnectorSettingsCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UpsertMcpServer { server } => f
                .debug_struct("UpsertMcpServer")
                .field("server", server)
                .finish(),
            Self::RemoveMcpServer { server } => f
                .debug_struct("RemoveMcpServer")
                .field("server", server)
                .finish(),
            Self::SetMcpServerEnabled { server, enabled } => f
                .debug_struct("SetMcpServerEnabled")
                .field("server", server)
                .field("enabled", enabled)
                .finish(),
            Self::ImportMcpServers { .. } => f
                .debug_struct("ImportMcpServers")
                .field("source", &"<redacted>")
                .finish(),
            Self::RemoveRemoteTeam { name } => f
                .debug_struct("RemoveRemoteTeam")
                .field("name", name)
                .finish(),
            Self::SetRemoteTeamEnabled { name, enabled } => f
                .debug_struct("SetRemoteTeamEnabled")
                .field("name", name)
                .field("enabled", enabled)
                .finish(),
            Self::ReplaceBrowser { executable_path } => f
                .debug_struct("ReplaceBrowser")
                .field("executable_path", executable_path)
                .finish(),
            Self::ReplaceWebSearch {
                provider,
                max_results,
                timeout_ms,
                deepseek_api_key,
                tavily_api_key,
            } => f
                .debug_struct("ReplaceWebSearch")
                .field("provider", provider)
                .field("max_results", max_results)
                .field("timeout_ms", timeout_ms)
                .field(
                    "deepseek_api_key",
                    &deepseek_api_key.as_ref().map(|_| "<redacted>"),
                )
                .field(
                    "tavily_api_key",
                    &tavily_api_key.as_ref().map(|_| "<redacted>"),
                )
                .finish(),
            Self::ReplaceWebFetch {
                max_chars,
                timeout_ms,
                network,
            } => f
                .debug_struct("ReplaceWebFetch")
                .field("max_chars", max_chars)
                .field("timeout_ms", timeout_ms)
                .field("network", network)
                .finish(),
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct McpServerInput {
    pub id: Option<McpServerId>,
    pub name: String,
    pub enabled: bool,
    pub transport: McpTransportInput,
}

impl McpServerInput {
    pub fn new(name: impl Into<String>, transport: McpTransportInput) -> Self {
        Self {
            id: None,
            name: name.into(),
            enabled: true,
            transport,
        }
    }

    pub fn with_id(mut self, id: McpServerId) -> Self {
        self.id = Some(id);
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl McpTransportInput {
    pub fn stdio(
        command: impl Into<String>,
        args: Vec<String>,
        env: Vec<(String, Option<String>)>,
        cwd: Option<PathBuf>,
    ) -> Self {
        Self::Stdio {
            command: command.into(),
            args,
            env,
            cwd,
        }
    }

    pub fn streamable_http(url: impl Into<String>, headers: Vec<(String, Option<String>)>) -> Self {
        Self::StreamableHttp {
            url: url.into(),
            headers,
        }
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub enum McpTransportInput {
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, Option<String>)>,
        cwd: Option<PathBuf>,
    },
    StreamableHttp {
        url: String,
        headers: Vec<(String, Option<String>)>,
    },
}

impl std::fmt::Debug for McpTransportInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stdio {
                command,
                args,
                env,
                cwd,
            } => {
                let redacted_env: Vec<(&str, Option<&str>)> = env
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_ref().map(|_| "<redacted>")))
                    .collect();
                f.debug_struct("Stdio")
                    .field("command", command)
                    .field("args", args)
                    .field("env", &redacted_env)
                    .field("cwd", cwd)
                    .finish()
            }
            Self::StreamableHttp { url, headers } => {
                let redacted_headers: Vec<(&str, Option<&str>)> = headers
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_ref().map(|_| "<redacted>")))
                    .collect();
                f.debug_struct("StreamableHttp")
                    .field("url", url)
                    .field("headers", &redacted_headers)
                    .finish()
            }
        }
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct ConnectorSettingsChange {
    pub(crate) value: Value,
}

impl std::fmt::Debug for ConnectorSettingsChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectorSettingsChange")
            .field("value", &"<redacted>")
            .finish()
    }
}

impl ConnectorSettingsChange {
    pub fn new(value: Value) -> Self {
        Self { value }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub enum ConnectorOperation {
    McpTest {
        server: McpServerId,
    },
    BundleInspect {
        path: PathBuf,
    },
    BundleInstall {
        plan: McpBundleDigest,
    },
    BundleRemove {
        bundle: String,
    },
    RuntimeProbe {
        kind: McpBundleRuntimeKind,
        path: PathBuf,
    },
    A2aCard {
        team: String,
    },
    ImportLegacySettings,
}

#[non_exhaustive]
pub enum ConnectorOperationResult {
    McpTest(McpTestReport),
    McpBundlePreview(McpBundlePreview),
    McpRuntime(McpBundleRuntime),
    Settings(ConnectorSettingsSnapshot),
    A2aCard(A2aCardSummary),
    LegacyImport(LegacyImportReport),
}

#[derive(Clone, Debug, Default)]
pub struct LegacyImportReport {
    pub(crate) imported: Vec<String>,
    pub(crate) skipped: Vec<LegacyImportSkip>,
}

impl LegacyImportReport {
    pub fn imported(&self) -> &[String] {
        &self.imported
    }

    pub fn skipped(&self) -> &[LegacyImportSkip] {
        &self.skipped
    }
}

#[derive(Clone, Debug)]
pub struct LegacyImportSkip {
    pub(crate) name: String,
    pub(crate) code: String,
}

impl LegacyImportSkip {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn code(&self) -> &str {
        &self.code
    }
}

pub(crate) trait ConnectorBrowserSession: Send + Sync {
    fn next<'a>(&'a mut self) -> PortFuture<'a, Option<ConnectorBrowserViewEvent>>;
    fn input<'a>(
        &'a self,
        target: BrowserInputTarget,
        input: BrowserInput,
    ) -> PortFuture<'a, Result<BrowserState, AppError>>;
}

pub struct ConnectorBrowserView {
    pub(crate) session: Option<Box<dyn ConnectorBrowserSession>>,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl ConnectorBrowserView {
    pub async fn next(&mut self) -> Option<ConnectorBrowserViewEvent> {
        let session = self.session.as_mut()?;
        poll_in_runtime(&self.runtime, session.next()).await
    }

    pub async fn input(
        &self,
        target: BrowserInputTarget,
        input: BrowserInput,
    ) -> Result<BrowserState, AppError> {
        match &self.session {
            Some(session) => poll_in_runtime(&self.runtime, session.input(target, input)).await,
            None => Err(unavailable()),
        }
    }
}

async fn poll_in_runtime<T>(runtime: &tokio::runtime::Handle, mut future: PortFuture<'_, T>) -> T {
    poll_fn(|context| {
        let _guard = runtime.enter();
        future.as_mut().poll(context)
    })
    .await
}

#[derive(Clone, Default)]
pub struct LogsHandle {
    pub(crate) handle: Option<LogHandle>,
}

impl LogsHandle {
    pub fn handle(&self) -> Option<&LogHandle> {
        self.handle.as_ref()
    }

    pub fn export_diagnostics(
        &self,
        range: logging::ExportRange,
        should_cancel: &dyn Fn() -> bool,
        on_progress: &dyn Fn(f32),
    ) -> Result<logging::DiagnosticsReport, logging::LogError> {
        self.handle
            .as_ref()
            .ok_or(logging::LogError::Directory)?
            .export_diagnostics_with_progress(range, should_cancel, on_progress)
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct CostReminder {
    pub enabled: bool,
    pub amount: f64,
}

impl CostReminder {
    pub fn new(enabled: bool, amount: f64) -> Self {
        Self { enabled, amount }
    }
}

impl Default for CostReminder {
    fn default() -> Self {
        Self {
            enabled: true,
            amount: 30.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LegacyMediaProvider {
    pub(crate) file_name: String,
    pub(crate) provider: Option<String>,
    pub(crate) sha256: String,
    pub(crate) config_keys: Vec<String>,
}

impl LegacyMediaProvider {
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub fn provider(&self) -> Option<&str> {
        self.provider.as_deref()
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn config_keys(&self) -> &[String] {
        &self.config_keys
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub enum MediaProviderChange {
    Configure {
        provider: String,
        settings: Map<String, Value>,
        api_key: Option<String>,
        confirm_loopback: bool,
    },
    SelectPlugin {
        provider: String,
        plugin: plugins::PluginId,
        package_digest: String,
    },
    RebindPlugin {
        provider: String,
        plugin: plugins::PluginId,
        package_digest: String,
    },
    Clear {
        provider: String,
    },
    SetCostReminder {
        provider: String,
        reminder: CostReminder,
    },
    RemoveLegacy {
        file_name: String,
        confirmation: String,
    },
}

impl std::fmt::Debug for MediaProviderChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Configure {
                provider,
                settings,
                api_key,
                confirm_loopback,
            } => f
                .debug_struct("Configure")
                .field("provider", provider)
                .field("settings_keys", &settings.keys().collect::<Vec<_>>())
                .field("api_key", &api_key.as_ref().map(|_| "<redacted>"))
                .field("confirm_loopback", confirm_loopback)
                .finish(),
            Self::SelectPlugin {
                provider,
                plugin,
                package_digest,
            } => f
                .debug_struct("SelectPlugin")
                .field("provider", provider)
                .field("plugin", plugin)
                .field("package_digest", package_digest)
                .finish(),
            Self::RebindPlugin {
                provider,
                plugin,
                package_digest,
            } => f
                .debug_struct("RebindPlugin")
                .field("provider", provider)
                .field("plugin", plugin)
                .field("package_digest", package_digest)
                .finish(),
            Self::Clear { provider } => {
                f.debug_struct("Clear").field("provider", provider).finish()
            }
            Self::SetCostReminder { provider, reminder } => f
                .debug_struct("SetCostReminder")
                .field("provider", provider)
                .field("reminder", reminder)
                .finish(),
            Self::RemoveLegacy {
                file_name,
                confirmation,
            } => f
                .debug_struct("RemoveLegacy")
                .field("file_name", file_name)
                .field("confirmation", confirmation)
                .finish(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TextProviderSettings {
    pub(crate) revision: SettingsRevision,
    pub(crate) providers: Vec<TextProviderEntry>,
}

impl TextProviderSettings {
    pub fn revision(&self) -> &SettingsRevision {
        &self.revision
    }

    pub fn providers(&self) -> &[TextProviderEntry] {
        &self.providers
    }
}

#[derive(Clone, Debug)]
pub struct TextProviderEntry {
    pub(crate) config: ProviderConfig,
    pub(crate) has_api_key: bool,
}

impl TextProviderEntry {
    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    pub fn has_api_key(&self) -> bool {
        self.has_api_key
    }
}

#[derive(Clone, Debug)]
pub struct TextModelChoice {
    pub(crate) label: String,
    pub(crate) selection: ModelSelection,
    pub(crate) thinking_levels: Vec<ThinkingLevel>,
}

impl TextModelChoice {
    pub(crate) fn new(
        label: String,
        selection: ModelSelection,
        thinking_levels: Vec<ThinkingLevel>,
    ) -> Self {
        Self {
            label,
            selection,
            thinking_levels,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn selection(&self) -> &ModelSelection {
        &self.selection
    }

    pub fn thinking_levels(&self) -> &[ThinkingLevel] {
        &self.thinking_levels
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub enum TextProviderChange {
    Upsert {
        config: ProviderConfig,
        api_key: Option<String>,
    },
    Remove {
        provider: String,
    },
    UpdateModel {
        provider: String,
        model: ModelConfig,
    },
}

impl std::fmt::Debug for TextProviderChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Upsert { config, api_key } => f
                .debug_struct("Upsert")
                .field("config", config)
                .field("api_key", &api_key.as_ref().map(|_| "<redacted>"))
                .finish(),
            Self::Remove { provider } => f
                .debug_struct("Remove")
                .field("provider", provider)
                .finish(),
            Self::UpdateModel { provider, model } => f
                .debug_struct("UpdateModel")
                .field("provider", provider)
                .field("model", model)
                .finish(),
        }
    }
}

#[derive(Clone)]
pub struct TextProviderDraft {
    pub(crate) config: ProviderConfig,
    pub(crate) api_key: Option<String>,
}

impl std::fmt::Debug for TextProviderDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextProviderDraft")
            .field("config", &self.config)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl TextProviderDraft {
    pub fn new(config: ProviderConfig) -> Self {
        Self {
            config,
            api_key: None,
        }
    }

    pub fn with_api_key(mut self, api_key: String) -> Self {
        self.api_key = Some(api_key);
        self
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    pub fn api_key(&self) -> Option<&str> {
        self.api_key.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct MediaProviderSettings {
    pub(crate) revision: SettingsRevision,
    pub(crate) providers: Vec<MediaProviderEntry>,
    pub(crate) legacy_providers: Vec<LegacyMediaProvider>,
}

impl MediaProviderSettings {
    pub fn revision(&self) -> &SettingsRevision {
        &self.revision
    }

    pub fn providers(&self) -> &[MediaProviderEntry] {
        &self.providers
    }

    pub fn legacy_providers(&self) -> &[LegacyMediaProvider] {
        &self.legacy_providers
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum MediaProviderSource {
    Builtin,
    Template {
        digest: String,
    },
    Plugin {
        plugin: plugins::PluginId,
        name: String,
        version: semver::Version,
        digest: String,
    },
    Unavailable {
        reason: AppError,
    },
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginMediaProviderChoice {
    pub(crate) plugin: plugins::PluginId,
    pub(crate) plugin_name: String,
    pub(crate) version: semver::Version,
    pub(crate) provider_id: String,
    pub(crate) label: String,
    pub(crate) rules: Vec<Value>,
    pub(crate) requires_secret: bool,
    pub(crate) models: Vec<String>,
    pub(crate) configured: bool,
}

impl PluginMediaProviderChoice {
    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn plugin_name(&self) -> &str {
        &self.plugin_name
    }

    pub fn version(&self) -> &semver::Version {
        &self.version
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn rules(&self) -> &[Value] {
        &self.rules
    }

    pub fn requires_secret(&self) -> bool {
        self.requires_secret
    }

    pub fn models(&self) -> &[String] {
        &self.models
    }

    pub fn configured(&self) -> bool {
        self.configured
    }
}

#[derive(Clone, Debug)]
pub struct MediaProviderEntry {
    pub(crate) descriptor: ProviderDescriptor,
    pub(crate) settings: Map<String, Value>,
    pub(crate) has_api_key: bool,
    pub(crate) available_models: Vec<String>,
    pub(crate) cost_reminder: CostReminder,
    pub(crate) source: MediaProviderSource,
    pub(crate) plugin_sourced: bool,
    pub(crate) missing_fields: Vec<String>,
}

impl MediaProviderEntry {
    pub fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    pub fn settings(&self) -> &Map<String, Value> {
        &self.settings
    }

    pub fn has_api_key(&self) -> bool {
        self.has_api_key
    }

    pub fn available_models(&self) -> &[String] {
        &self.available_models
    }

    pub fn cost_reminder(&self) -> CostReminder {
        self.cost_reminder.clone()
    }

    pub fn source(&self) -> &MediaProviderSource {
        &self.source
    }

    pub fn is_plugin_sourced(&self) -> bool {
        self.plugin_sourced
    }

    pub fn missing_fields(&self) -> &[String] {
        &self.missing_fields
    }

    pub fn is_ready(&self) -> bool {
        self.missing_fields.is_empty()
            && !matches!(&self.source, MediaProviderSource::Unavailable { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(pub(crate) u64);

impl DocumentId {
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for DocumentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Clone, Debug)]
pub struct DocumentView {
    pub(crate) id: DocumentId,
    pub(crate) path: WorkspacePath,
    pub(crate) text: Arc<str>,
    pub(crate) encoding: TextEncoding,
    pub(crate) revision: FileRevision,
}

impl DocumentView {
    pub fn id(&self) -> &DocumentId {
        &self.id
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn text(&self) -> &Arc<str> {
        &self.text
    }

    pub fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

#[derive(Clone, Debug)]
pub struct DocumentSaveState {
    pub(crate) document: DocumentId,
    pub(crate) path: WorkspacePath,
    pub(crate) save_error: Option<AppError>,
    pub(crate) external_change: Option<ExternalFileChange>,
    pub(crate) saved_at: Option<Instant>,
}

impl DocumentSaveState {
    pub fn document(&self) -> &DocumentId {
        &self.document
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn save_error(&self) -> Option<&AppError> {
        self.save_error.as_ref()
    }

    pub fn external_change(&self) -> Option<&ExternalFileChange> {
        self.external_change.as_ref()
    }

    pub fn saved_at(&self) -> Option<Instant> {
        self.saved_at
    }
}

#[derive(Clone, Debug)]
pub struct ProjectOverview {
    pub(crate) cover: Option<PathBuf>,
    pub(crate) canvas_count: usize,
    pub(crate) last_opened_ms: Option<u64>,
    pub(crate) truncated: bool,
}

impl ProjectOverview {
    pub fn cover(&self) -> Option<&Path> {
        self.cover.as_deref()
    }

    pub fn canvas_count(&self) -> usize {
        self.canvas_count
    }

    pub fn last_opened_ms(&self) -> Option<u64> {
        self.last_opened_ms
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct AssetQuery {
    pub text: Option<String>,
    pub types: AssetTypeFilter,
    pub sort: AssetSort,
    pub cursor: Option<AssetCursor>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetTypeFilter {
    #[default]
    All,
    Only(AssetType),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetType {
    Directory,
    Image,
    Video,
    Audio,
    Document,
    Model3d,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetSort {
    #[default]
    Name,
    ModifiedNewest,
    Size,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetCursor(pub(crate) String);

impl AssetCursor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug)]
pub struct AssetPage {
    pub(crate) entries: Vec<AssetEntry>,
    pub(crate) next: Option<AssetCursor>,
    pub(crate) truncated: bool,
}

impl AssetPage {
    pub fn entries(&self) -> &[AssetEntry] {
        &self.entries
    }

    pub fn next(&self) -> Option<&AssetCursor> {
        self.next.as_ref()
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

#[derive(Clone, Debug)]
pub struct AssetEntry {
    pub(crate) path: AssetPath,
    pub(crate) name: String,
    pub(crate) asset_type: AssetType,
    pub(crate) size: Option<u64>,
    pub(crate) modified_ms: Option<u64>,
    pub(crate) mime_type: Option<String>,
}

impl AssetEntry {
    pub fn path(&self) -> &AssetPath {
        &self.path
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn asset_type(&self) -> AssetType {
        self.asset_type
    }

    pub fn size(&self) -> Option<u64> {
        self.size
    }

    pub fn modified_ms(&self) -> Option<u64> {
        self.modified_ms
    }

    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct AssetFileSource {
    pub(crate) path: AssetPath,
    pub(crate) absolute_path: PathBuf,
    pub(crate) size: u64,
    pub(crate) mime_type: String,
    pub(crate) modified_ms: u64,
}

impl AssetFileSource {
    pub fn path(&self) -> &AssetPath {
        &self.path
    }

    pub fn absolute_path(&self) -> &Path {
        &self.absolute_path
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    pub fn modified_ms(&self) -> u64 {
        self.modified_ms
    }
}

#[derive(Clone, Debug)]
pub struct AssetImportReport {
    pub(crate) imported: Vec<AssetPath>,
    pub(crate) failed: Vec<(PathBuf, AppError)>,
}

impl AssetImportReport {
    pub fn imported(&self) -> &[AssetPath] {
        &self.imported
    }

    pub fn failed(&self) -> &[(PathBuf, AppError)] {
        &self.failed
    }
}

#[derive(Clone, Debug)]
pub struct CanvasImportReport {
    pub(crate) nodes: Vec<NodeId>,
    pub(crate) failed: Vec<(String, AppError)>,
}

impl CanvasImportReport {
    pub fn nodes(&self) -> &[NodeId] {
        &self.nodes
    }

    pub fn failed(&self) -> &[(String, AppError)] {
        &self.failed
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MentionScope {
    ProjectCanvases,
    CanvasFile { path: WorkspacePath },
    Assets { directory: AssetPath },
    Templates,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MentionQuery {
    pub scope: MentionScope,
    pub text: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<MentionCursor>,
}

impl MentionQuery {
    pub fn new(scope: MentionScope) -> Self {
        Self {
            scope,
            text: None,
            limit: None,
            cursor: None,
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn with_cursor(mut self, cursor: MentionCursor) -> Self {
        self.cursor = Some(cursor);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCursor(pub(crate) String);

impl MentionCursor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MentionCandidateRef {
    CanvasOutput {
        canvas: WorkspacePath,
        node: NodeId,
        output_id: Option<String>,
    },
    CanvasFile {
        path: WorkspacePath,
    },
    AssetFile {
        path: AssetPath,
    },
    AssetDirectory {
        path: AssetPath,
    },
    Template {
        id: String,
        kind: crate::template_catalog::TemplateKind,
        scope: crate::template_catalog::TemplateScope,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionThumbnail {
    pub(crate) path: String,
    pub(crate) mime_type: String,
}

impl MentionThumbnail {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate {
    pub(crate) reference: MentionCandidateRef,
    pub(crate) label: String,
    pub(crate) detail: Option<String>,
    pub(crate) data_type: Option<String>,
    pub(crate) available: bool,
    pub(crate) thumbnail: Option<MentionThumbnail>,
}

impl MentionCandidate {
    pub fn reference(&self) -> &MentionCandidateRef {
        &self.reference
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    pub fn data_type(&self) -> Option<&str> {
        self.data_type.as_deref()
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn thumbnail(&self) -> Option<&MentionThumbnail> {
        self.thumbnail.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionPage {
    pub(crate) items: Vec<MentionCandidate>,
    pub(crate) next: Option<MentionCursor>,
}

impl MentionPage {
    pub fn items(&self) -> &[MentionCandidate] {
        &self.items
    }

    pub fn next(&self) -> Option<&MentionCursor> {
        self.next.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBalanceSnapshot {
    pub(crate) provider: String,
    pub(crate) balance: ProviderBalance,
    pub(crate) fetched_at_ms: u64,
    pub(crate) from_cache: bool,
}

impl ProviderBalanceSnapshot {
    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn balance(&self) -> &ProviderBalance {
        &self.balance
    }

    pub fn fetched_at_ms(&self) -> u64 {
        self.fetched_at_ms
    }

    pub fn from_cache(&self) -> bool {
        self.from_cache
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextSearchRequest {
    pub query: String,
    pub case_sensitive: bool,
}

impl TextSearchRequest {
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            case_sensitive: false,
        }
    }

    pub fn with_case_sensitive(mut self, case_sensitive: bool) -> Self {
        self.case_sensitive = case_sensitive;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextSearchLimit {
    DirectoryCap,
    FileCap,
    BytesCap,
    MatchCap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMatchSnippet {
    pub(crate) before: String,
    pub(crate) matched: String,
    pub(crate) after: String,
}

impl TextMatchSnippet {
    pub fn before(&self) -> &str {
        &self.before
    }

    pub fn matched(&self) -> &str {
        &self.matched
    }

    pub fn after(&self) -> &str {
        &self.after
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSearchMatch {
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) match_range: std::ops::Range<usize>,
    pub(crate) snippet: TextMatchSnippet,
}

impl TextSearchMatch {
    pub fn line(&self) -> usize {
        self.line
    }

    pub fn column(&self) -> usize {
        self.column
    }

    pub fn match_range(&self) -> std::ops::Range<usize> {
        self.match_range.clone()
    }

    pub fn snippet(&self) -> &TextMatchSnippet {
        &self.snippet
    }
}

#[derive(Clone, Debug)]
pub struct TextSearchFileResult {
    pub(crate) path: WorkspacePath,
    pub(crate) revision: FileRevision,
    pub(crate) encoding: TextEncoding,
    pub(crate) matches: Vec<TextSearchMatch>,
    pub(crate) exceeded_cap: bool,
}

impl TextSearchFileResult {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn encoding(&self) -> TextEncoding {
        self.encoding
    }

    pub fn matches(&self) -> &[TextSearchMatch] {
        &self.matches
    }

    pub fn exceeded_cap(&self) -> bool {
        self.exceeded_cap
    }
}

#[derive(Clone, Debug)]
pub struct TextSearchReadError {
    pub(crate) path: WorkspacePath,
    pub(crate) error: AppError,
}

impl TextSearchReadError {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn error(&self) -> &AppError {
        &self.error
    }
}

#[derive(Clone, Debug)]
pub struct TextSearchReport {
    pub(crate) files: Vec<TextSearchFileResult>,
    pub(crate) scanned_files: usize,
    pub(crate) total_matches: usize,
    pub(crate) skipped_binary: usize,
    pub(crate) skipped_large: usize,
    pub(crate) skipped_canvas: usize,
    pub(crate) read_failures: usize,
    pub(crate) read_errors: Vec<TextSearchReadError>,
    pub(crate) truncated: bool,
    pub(crate) limit_reached: Option<TextSearchLimit>,
    pub(crate) cancelled: bool,
    pub(crate) listed_directories: usize,
    pub(crate) inspected_files: usize,
}

impl TextSearchReport {
    pub fn files(&self) -> &[TextSearchFileResult] {
        &self.files
    }

    pub fn scanned_files(&self) -> usize {
        self.scanned_files
    }

    pub fn total_matches(&self) -> usize {
        self.total_matches
    }

    pub fn skipped_binary(&self) -> usize {
        self.skipped_binary
    }

    pub fn skipped_large(&self) -> usize {
        self.skipped_large
    }

    pub fn skipped_canvas(&self) -> usize {
        self.skipped_canvas
    }

    pub fn read_failures(&self) -> usize {
        self.read_failures
    }

    pub fn read_errors(&self) -> &[TextSearchReadError] {
        &self.read_errors
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn limit_reached(&self) -> Option<TextSearchLimit> {
        self.limit_reached
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextReplaceExpectedMatch {
    pub match_range: std::ops::Range<usize>,
    pub expected_text: String,
}

impl TextReplaceExpectedMatch {
    pub fn new(match_range: std::ops::Range<usize>, expected_text: impl Into<String>) -> Self {
        Self {
            match_range,
            expected_text: expected_text.into(),
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextReplaceFile {
    pub path: WorkspacePath,
    pub expected_revision: FileRevision,
    pub expected_matches: Vec<TextReplaceExpectedMatch>,
    pub exceeded_cap: bool,
}

impl TextReplaceFile {
    pub fn new(
        path: WorkspacePath,
        expected_revision: FileRevision,
        expected_matches: Vec<TextReplaceExpectedMatch>,
    ) -> Self {
        Self {
            path,
            expected_revision,
            expected_matches,
            exceeded_cap: false,
        }
    }

    pub fn with_exceeded_cap(mut self, exceeded_cap: bool) -> Self {
        self.exceeded_cap = exceeded_cap;
        self
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextReplaceRequest {
    pub query: String,
    pub case_sensitive: bool,
    pub replacement: String,
    pub files: Vec<TextReplaceFile>,
}

impl TextReplaceRequest {
    pub fn new(
        query: impl Into<String>,
        replacement: impl Into<String>,
        files: Vec<TextReplaceFile>,
    ) -> Self {
        Self {
            query: query.into(),
            case_sensitive: false,
            replacement: replacement.into(),
            files,
        }
    }

    pub fn with_case_sensitive(mut self, case_sensitive: bool) -> Self {
        self.case_sensitive = case_sensitive;
        self
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ReplaceFileOutcome {
    Replaced {
        count: usize,
        revision: FileRevision,
    },
    SkippedMismatch,
    SkippedConflict {
        current_revision: Option<FileRevision>,
    },
    Failed(AppError),
    NotProcessed,
}

#[derive(Clone, Debug)]
pub struct TextReplaceFileReport {
    pub(crate) path: WorkspacePath,
    pub(crate) outcome: ReplaceFileOutcome,
}

impl TextReplaceFileReport {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn outcome(&self) -> &ReplaceFileOutcome {
        &self.outcome
    }
}

#[derive(Clone, Debug)]
pub struct TextReplaceReport {
    pub(crate) files: Vec<TextReplaceFileReport>,
    pub(crate) replaced_files: usize,
    pub(crate) replaced_matches: usize,
    pub(crate) stopped: bool,
}

impl TextReplaceReport {
    pub fn files(&self) -> &[TextReplaceFileReport] {
        &self.files
    }

    pub fn replaced_files(&self) -> usize {
        self.replaced_files
    }

    pub fn replaced_matches(&self) -> usize {
        self.replaced_matches
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PersonalizationDocument {
    Agents,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalizationRevision {
    pub(crate) file: Option<FileRevision>,
}

impl PersonalizationRevision {
    pub fn missing() -> Self {
        Self { file: None }
    }

    pub fn file(&self) -> Option<&FileRevision> {
        self.file.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalizationSnapshot {
    pub(crate) target: PersonalizationDocument,
    pub(crate) content: String,
    pub(crate) revision: PersonalizationRevision,
    pub(crate) exists: bool,
}

impl PersonalizationSnapshot {
    pub fn target(&self) -> PersonalizationDocument {
        self.target
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn revision(&self) -> &PersonalizationRevision {
        &self.revision
    }

    pub fn exists(&self) -> bool {
        self.exists
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginGeneration(u64);

impl PluginGeneration {
    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInstallTicket {
    pub(crate) token: String,
    pub(crate) plugin: plugins::PluginId,
    pub(crate) digest: plugins::PackageDigest,
    pub(crate) version: semver::Version,
}

impl PluginInstallTicket {
    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn digest(&self) -> &plugins::PackageDigest {
        &self.digest
    }

    pub fn version(&self) -> &semver::Version {
        &self.version
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PluginNodeMediaType {
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeActionSummary {
    id: String,
    label: String,
    node_types: Vec<PluginNodeMediaType>,
}

impl PluginNodeActionSummary {
    pub(crate) fn new(id: String, label: String, node_types: Vec<PluginNodeMediaType>) -> Self {
        Self {
            id,
            label,
            node_types,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn node_types(&self) -> &[PluginNodeMediaType] {
        &self.node_types
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginInspection {
    plugin: plugins::PluginId,
    name: String,
    version: semver::Version,
    world: String,
    wit_version: String,
    digest: plugins::PackageDigest,
    permissions: Vec<String>,
    bundled_skills: Vec<String>,
    bundled_teams: Vec<String>,
    settings_page: bool,
    node_actions: Vec<PluginNodeActionSummary>,
    retained_config: bool,
    retained_packages: Vec<plugins::PackageDigest>,
    replaces: Option<semver::Version>,
    digest_changed: bool,
    ticket: PluginInstallTicket,
}

impl PluginInspection {
    #[expect(
        clippy::too_many_arguments,
        reason = "the inspection mirrors the plugin manifest and retained storage state"
    )]
    pub(crate) fn new(
        plugin: plugins::PluginId,
        name: String,
        version: semver::Version,
        world: String,
        wit_version: String,
        digest: plugins::PackageDigest,
        permissions: Vec<String>,
        bundled_skills: Vec<String>,
        bundled_teams: Vec<String>,
        settings_page: bool,
        node_actions: Vec<PluginNodeActionSummary>,
        retained_config: bool,
        retained_packages: Vec<plugins::PackageDigest>,
        replaces: Option<semver::Version>,
        digest_changed: bool,
        ticket: PluginInstallTicket,
    ) -> Self {
        Self {
            plugin,
            name,
            version,
            world,
            wit_version,
            digest,
            permissions,
            bundled_skills,
            bundled_teams,
            settings_page,
            node_actions,
            retained_config,
            retained_packages,
            replaces,
            digest_changed,
            ticket,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &semver::Version {
        &self.version
    }

    pub fn world(&self) -> &str {
        &self.world
    }

    pub fn wit_version(&self) -> &str {
        &self.wit_version
    }

    pub fn digest(&self) -> &plugins::PackageDigest {
        &self.digest
    }

    pub fn permissions(&self) -> &[String] {
        &self.permissions
    }

    pub fn bundled_skills(&self) -> &[String] {
        &self.bundled_skills
    }

    pub fn bundled_teams(&self) -> &[String] {
        &self.bundled_teams
    }

    pub fn settings_page(&self) -> bool {
        self.settings_page
    }

    pub fn node_actions(&self) -> &[PluginNodeActionSummary] {
        &self.node_actions
    }

    pub fn retained_config(&self) -> bool {
        self.retained_config
    }

    pub fn retained_packages(&self) -> &[plugins::PackageDigest] {
        &self.retained_packages
    }

    pub fn replaces(&self) -> Option<&semver::Version> {
        self.replaces.as_ref()
    }

    pub fn digest_changed(&self) -> bool {
        self.digest_changed
    }

    pub fn ticket(&self) -> &PluginInstallTicket {
        &self.ticket
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginInstallRequest {
    ticket: PluginInstallTicket,
    approve_permissions: bool,
    rebind_retained_config: bool,
}

impl PluginInstallRequest {
    pub fn new(ticket: PluginInstallTicket) -> Self {
        Self {
            ticket,
            approve_permissions: false,
            rebind_retained_config: false,
        }
    }

    pub fn approve_permissions(mut self) -> Self {
        self.approve_permissions = true;
        self
    }

    pub fn rebind_retained_config(mut self, rebind: bool) -> Self {
        self.rebind_retained_config = rebind;
        self
    }

    pub(crate) fn ticket(&self) -> &PluginInstallTicket {
        &self.ticket
    }

    pub(crate) fn permissions_approved(&self) -> bool {
        self.approve_permissions
    }

    pub(crate) fn rebinds_retained_config(&self) -> bool {
        self.rebind_retained_config
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PluginRuntimeStatus {
    Active,
    Inactive,
    Faulted { error: AppError },
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct InstalledPlugin {
    plugin: plugins::PluginId,
    name: String,
    version: semver::Version,
    world: String,
    digest: plugins::PackageDigest,
    enabled: bool,
    generation: PluginGeneration,
    installed_at_ms: u64,
    permissions: Vec<String>,
    settings_page: bool,
    node_action_count: usize,
    status: PluginRuntimeStatus,
}

impl InstalledPlugin {
    #[expect(
        clippy::too_many_arguments,
        reason = "the summary mirrors the registry entry and active generation"
    )]
    pub(crate) fn new(
        plugin: plugins::PluginId,
        name: String,
        version: semver::Version,
        world: String,
        digest: plugins::PackageDigest,
        enabled: bool,
        generation: PluginGeneration,
        installed_at_ms: u64,
        permissions: Vec<String>,
        settings_page: bool,
        node_action_count: usize,
        status: PluginRuntimeStatus,
    ) -> Self {
        Self {
            plugin,
            name,
            version,
            world,
            digest,
            enabled,
            generation,
            installed_at_ms,
            permissions,
            settings_page,
            node_action_count,
            status,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &semver::Version {
        &self.version
    }

    pub fn world(&self) -> &str {
        &self.world
    }

    pub fn digest(&self) -> &plugins::PackageDigest {
        &self.digest
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn installed_at_ms(&self) -> u64 {
        self.installed_at_ms
    }

    pub fn permissions(&self) -> &[String] {
        &self.permissions
    }

    pub fn settings_page(&self) -> bool {
        self.settings_page
    }

    pub fn node_action_count(&self) -> usize {
        self.node_action_count
    }

    pub fn status(&self) -> &PluginRuntimeStatus {
        &self.status
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginInventory {
    generation: PluginGeneration,
    plugins: Vec<InstalledPlugin>,
}

impl PluginInventory {
    pub(crate) fn new(generation: PluginGeneration, plugins: Vec<InstalledPlugin>) -> Self {
        Self {
            generation,
            plugins,
        }
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn plugins(&self) -> &[InstalledPlugin] {
        &self.plugins
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PluginAssistantHookStatus {
    Inactive,
    Active,
    Faulted { at_ms: u64, reason: AppError },
    ResourceLimited,
}

impl PluginAssistantHookStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active)
    }

    pub fn is_faulted(&self) -> bool {
        matches!(self, Self::Faulted { .. })
    }

    pub fn is_resource_limited(&self) -> bool {
        matches!(self, Self::ResourceLimited)
    }

    pub fn faulted_at_ms(&self) -> Option<u64> {
        match self {
            Self::Faulted { at_ms, .. } => Some(*at_ms),
            Self::Inactive | Self::Active | Self::ResourceLimited => None,
        }
    }

    pub fn fault_reason(&self) -> Option<&AppError> {
        match self {
            Self::Faulted { reason, .. } => Some(reason),
            Self::Inactive | Self::Active | Self::ResourceLimited => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PluginAssistantPolicyView {
    retry_enabled: bool,
    policy_enabled: bool,
    policy_limits: Option<plugins::RuntimeLimits>,
    content_selection: Option<plugins::ContentSelection>,
}

impl PluginAssistantPolicyView {
    pub(crate) fn new(
        retry_enabled: bool,
        policy_enabled: bool,
        policy_limits: Option<plugins::RuntimeLimits>,
        content_selection: Option<plugins::ContentSelection>,
    ) -> Self {
        Self {
            retry_enabled,
            policy_enabled,
            policy_limits,
            content_selection,
        }
    }

    pub fn retry_enabled(&self) -> bool {
        self.retry_enabled
    }

    pub fn policy_enabled(&self) -> bool {
        self.policy_enabled
    }

    pub fn policy_limits(&self) -> Option<&plugins::RuntimeLimits> {
        self.policy_limits.as_ref()
    }

    pub fn content_selection(&self) -> Option<&plugins::ContentSelection> {
        self.content_selection.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PluginAssistantSurfaceSummary {
    surface_id: String,
    slot: plugins::AssistantSurfaceSlot,
    title_key: String,
    title: String,
    scopes: Vec<plugins::RunScope>,
    authorized: bool,
    enabled: bool,
}

impl PluginAssistantSurfaceSummary {
    pub(crate) fn new(
        surface_id: String,
        slot: plugins::AssistantSurfaceSlot,
        title_key: String,
        title: String,
        scopes: Vec<plugins::RunScope>,
        authorized: bool,
        enabled: bool,
    ) -> Self {
        Self {
            surface_id,
            slot,
            title_key,
            title,
            scopes,
            authorized,
            enabled,
        }
    }

    pub fn surface_id(&self) -> &str {
        &self.surface_id
    }

    pub fn id(&self) -> &str {
        &self.surface_id
    }

    pub fn slot(&self) -> plugins::AssistantSurfaceSlot {
        self.slot
    }

    pub fn title_key(&self) -> &str {
        &self.title_key
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn scopes(&self) -> &[plugins::RunScope] {
        &self.scopes
    }

    pub fn authorized(&self) -> bool {
        self.authorized
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginAssistantView {
    plugin: plugins::PluginId,
    contributions: Vec<plugins::ContributionState>,
    hook_status: PluginAssistantHookStatus,
    replace_all_conflicts: bool,
    runtime_status: PluginAssistantHookStatus,
    retry_enabled: bool,
    policy_enabled: bool,
    policy_limits: Option<plugins::RuntimeLimits>,
    content_selection: Option<plugins::ContentSelection>,
    surfaces: Vec<PluginAssistantSurfaceSummary>,
}

impl PluginAssistantView {
    #[expect(
        clippy::too_many_arguments,
        reason = "the view projects one plugin's assistant state"
    )]
    pub(crate) fn new(
        plugin: plugins::PluginId,
        contributions: Vec<plugins::ContributionState>,
        hook_status: PluginAssistantHookStatus,
        runtime_status: PluginAssistantHookStatus,
        replace_all_conflicts: bool,
        retry_enabled: bool,
        policy_enabled: bool,
        policy_limits: Option<plugins::RuntimeLimits>,
        content_selection: Option<plugins::ContentSelection>,
        surfaces: Vec<PluginAssistantSurfaceSummary>,
    ) -> Self {
        Self {
            plugin,
            contributions,
            hook_status,
            replace_all_conflicts,
            runtime_status,
            retry_enabled,
            policy_enabled,
            policy_limits,
            content_selection,
            surfaces,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn contributions(&self) -> &[plugins::ContributionState] {
        &self.contributions
    }

    pub fn hook_status(&self) -> &PluginAssistantHookStatus {
        &self.hook_status
    }

    pub fn runtime_status(&self) -> &PluginAssistantHookStatus {
        &self.runtime_status
    }

    pub fn replace_all_conflicts(&self) -> bool {
        self.replace_all_conflicts
    }

    pub fn retry_enabled(&self) -> bool {
        self.retry_enabled
    }

    pub fn policy_enabled(&self) -> bool {
        self.policy_enabled
    }

    pub fn policy_limits(&self) -> Option<&plugins::RuntimeLimits> {
        self.policy_limits.as_ref()
    }

    pub fn content_selection(&self) -> Option<&plugins::ContentSelection> {
        self.content_selection.as_ref()
    }

    pub fn surfaces(&self) -> &[PluginAssistantSurfaceSummary] {
        &self.surfaces
    }

    pub fn policy_view(&self) -> PluginAssistantPolicyView {
        PluginAssistantPolicyView::new(
            self.retry_enabled,
            self.policy_enabled,
            self.policy_limits,
            self.content_selection.clone(),
        )
    }

    pub fn policy(&self) -> PluginAssistantPolicyView {
        self.policy_view()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantSurfaceDescriptor {
    pub plugin_id: String,
    pub plugin_name: String,
    pub surface_id: String,
    pub slot: plugins::AssistantSurfaceSlot,
    pub title: String,
    pub scopes: Vec<plugins::RunScope>,
}

impl AssistantSurfaceDescriptor {
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn plugin_name(&self) -> &str {
        &self.plugin_name
    }

    pub fn surface_id(&self) -> &str {
        &self.surface_id
    }

    pub fn id(&self) -> &str {
        &self.surface_id
    }

    pub fn slot(&self) -> plugins::AssistantSurfaceSlot {
        self.slot
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn scopes(&self) -> &[plugins::RunScope] {
        &self.scopes
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssistantSurfaceView {
    pub plugin_id: String,
    pub surface_id: String,
    pub revision: u64,
    pub tree: Option<plugins::UiTree>,
    pub busy: bool,
    pub error: Option<String>,
}

impl AssistantSurfaceView {
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn surface_id(&self) -> &str {
        &self.surface_id
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn tree(&self) -> Option<&plugins::UiTree> {
        self.tree.as_ref()
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AssistantCommandView {
    plugin: plugins::PluginId,
    plugin_name: String,
    short_name: String,
    name: String,
    command: String,
    label: String,
    description: String,
}

impl AssistantCommandView {
    pub(crate) fn new(
        plugin: plugins::PluginId,
        plugin_name: String,
        short_name: String,
        name: String,
        command: String,
        label: String,
        description: String,
    ) -> Self {
        Self {
            plugin,
            plugin_name,
            short_name,
            name,
            command,
            label,
            description,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn plugin_name(&self) -> &str {
        &self.plugin_name
    }

    pub fn short_name(&self) -> &str {
        &self.short_name
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn description(&self) -> &str {
        &self.description
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssistantCommandResult {
    None,
    InsertText(String),
    Toast(String),
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AssistantCommandError {
    Busy,
    Unavailable,
    ArgsTooLong,
    Failed(AppError),
}

impl AssistantCommandError {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Busy)
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginEnableRequest {
    plugin: plugins::PluginId,
    expected: PluginGeneration,
    enabled: bool,
}

impl PluginEnableRequest {
    pub fn new(plugin: plugins::PluginId, expected: PluginGeneration, enabled: bool) -> Self {
        Self {
            plugin,
            expected,
            enabled,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn expected(&self) -> PluginGeneration {
        self.expected
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginRevokeRequest {
    plugin: plugins::PluginId,
    expected: PluginGeneration,
}

impl PluginRevokeRequest {
    pub fn new(plugin: plugins::PluginId, expected: PluginGeneration) -> Self {
        Self { plugin, expected }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn expected(&self) -> PluginGeneration {
        self.expected
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginUninstallRequest {
    plugin: plugins::PluginId,
    expected: PluginGeneration,
}

impl PluginUninstallRequest {
    pub fn new(plugin: plugins::PluginId, expected: PluginGeneration) -> Self {
        Self { plugin, expected }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn expected(&self) -> PluginGeneration {
        self.expected
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginUninstallReport {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    retained_config: bool,
    retained_packages: Vec<plugins::PackageDigest>,
    credentials_retained: bool,
}

impl PluginUninstallReport {
    pub(crate) fn new(
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        retained_config: bool,
        retained_packages: Vec<plugins::PackageDigest>,
        credentials_retained: bool,
    ) -> Self {
        Self {
            plugin,
            generation,
            retained_config,
            retained_packages,
            credentials_retained,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn retained_config(&self) -> bool {
        self.retained_config
    }

    pub fn retained_packages(&self) -> &[plugins::PackageDigest] {
        &self.retained_packages
    }

    pub fn credentials_retained(&self) -> bool {
        self.credentials_retained
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginDeletionTarget {
    plugin: plugins::PluginId,
    packages: Vec<plugins::PackageDigest>,
    config_revision: Option<String>,
}

impl PluginDeletionTarget {
    pub(crate) fn new(
        plugin: plugins::PluginId,
        packages: Vec<plugins::PackageDigest>,
        config_revision: Option<String>,
    ) -> Self {
        Self {
            plugin,
            packages,
            config_revision,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn packages(&self) -> &[plugins::PackageDigest] {
        &self.packages
    }

    pub fn config_revision(&self) -> Option<&str> {
        self.config_revision.as_deref()
    }

    pub fn confirmed_by_user(self) -> PluginDeletionApproval {
        PluginDeletionApproval {
            plugin: self.plugin,
            packages: self.packages,
            config_revision: self.config_revision,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginDeletionApproval {
    pub(crate) plugin: plugins::PluginId,
    pub(crate) packages: Vec<plugins::PackageDigest>,
    pub(crate) config_revision: Option<String>,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginSettingsQuery {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    locale: String,
}

impl PluginSettingsQuery {
    pub fn new(plugin: plugins::PluginId, generation: PluginGeneration, locale: String) -> Self {
        Self {
            plugin,
            generation,
            locale,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginSettingsView {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    revision: u64,
    locale: String,
    localization: Arc<plugins::Localization>,
    tree: Option<Arc<plugins::UiTree>>,
    busy: bool,
}

impl PluginSettingsView {
    pub(crate) fn new(
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        revision: u64,
        locale: String,
        localization: Arc<plugins::Localization>,
        tree: Option<Arc<plugins::UiTree>>,
        busy: bool,
    ) -> Self {
        Self {
            plugin,
            generation,
            revision,
            locale,
            localization,
            tree,
            busy,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.localization.translate(&self.locale, key)
    }

    pub fn tree(&self) -> Option<&Arc<plugins::UiTree>> {
        self.tree.as_ref()
    }

    pub fn busy(&self) -> bool {
        self.busy
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginSettingsEvent {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    revision: u64,
    event: plugins::UiEvent,
}

impl PluginSettingsEvent {
    pub fn new(
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        revision: u64,
        event: plugins::UiEvent,
    ) -> Self {
        Self {
            plugin,
            generation,
            revision,
            event,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn event(&self) -> &plugins::UiEvent {
        &self.event
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeAction {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    action: String,
    label: String,
    accessibility_label: String,
    destinations: Vec<String>,
    disabled: bool,
}

impl PluginNodeAction {
    pub(crate) fn new(
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        action: String,
        label: String,
        accessibility_label: String,
        destinations: Vec<String>,
        disabled: bool,
    ) -> Self {
        Self {
            plugin,
            generation,
            action,
            label,
            accessibility_label,
            destinations,
            disabled,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn action(&self) -> &str {
        &self.action
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn accessibility_label(&self) -> &str {
        &self.accessibility_label
    }

    pub fn destinations(&self) -> &[String] {
        &self.destinations
    }

    pub fn disabled(&self) -> bool {
        self.disabled
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginNodeLease(String);

impl PluginNodeLease {
    pub(crate) fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeActionRequest {
    plugin: plugins::PluginId,
    generation: PluginGeneration,
    action: String,
    canvas: WorkspacePath,
    canvas_revision: FileRevision,
    node: SymbolId,
}

impl PluginNodeActionRequest {
    pub fn new(
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        action: String,
        canvas: WorkspacePath,
        canvas_revision: FileRevision,
        node: SymbolId,
    ) -> Self {
        Self {
            plugin,
            generation,
            action,
            canvas,
            canvas_revision,
            node,
        }
    }

    pub(crate) fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub(crate) fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub(crate) fn action(&self) -> &str {
        &self.action
    }

    pub(crate) fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub(crate) fn canvas_revision(&self) -> &FileRevision {
        &self.canvas_revision
    }

    pub(crate) fn node(&self) -> &SymbolId {
        &self.node
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PluginCaptureConfirmation {
    id: String,
    project: ProjectEpoch,
    canvas: WorkspacePath,
    node: SymbolId,
    plugin: plugins::PluginId,
    media_type: PluginNodeMediaType,
    size_bytes: u64,
    ambiguous: bool,
    overwrite_existing: bool,
}

impl PluginCaptureConfirmation {
    #[expect(
        clippy::too_many_arguments,
        reason = "the confirmation projects one pending capture delivery"
    )]
    pub(crate) fn new(
        id: String,
        project: ProjectEpoch,
        canvas: WorkspacePath,
        node: SymbolId,
        plugin: plugins::PluginId,
        media_type: PluginNodeMediaType,
        size_bytes: u64,
        ambiguous: bool,
        overwrite_existing: bool,
    ) -> Self {
        Self {
            id,
            project,
            canvas,
            node,
            plugin,
            media_type,
            size_bytes,
            ambiguous,
            overwrite_existing,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn project(&self) -> &ProjectEpoch {
        &self.project
    }

    pub fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn media_type(&self) -> PluginNodeMediaType {
        self.media_type
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn ambiguous(&self) -> bool {
        self.ambiguous
    }

    pub fn overwrite_existing(&self) -> bool {
        self.overwrite_existing
    }

    pub(crate) fn with_overwrite_existing(mut self) -> Self {
        self.overwrite_existing = true;
        self
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct PluginNodeStatus {
    plugin: plugins::PluginId,
    plugin_name: String,
    generation: PluginGeneration,
    project: ProjectEpoch,
    canvas: WorkspacePath,
    node: SymbolId,
    lease: PluginNodeLease,
    label: String,
    cancellable: bool,
}

impl PluginNodeStatus {
    #[expect(
        clippy::too_many_arguments,
        reason = "the status projects one lease under one project and canvas"
    )]
    pub(crate) fn new(
        plugin: plugins::PluginId,
        plugin_name: String,
        generation: PluginGeneration,
        project: ProjectEpoch,
        canvas: WorkspacePath,
        node: SymbolId,
        lease: PluginNodeLease,
        label: String,
        cancellable: bool,
    ) -> Self {
        Self {
            plugin,
            plugin_name,
            generation,
            project,
            canvas,
            node,
            lease,
            label,
            cancellable,
        }
    }

    pub fn plugin(&self) -> &plugins::PluginId {
        &self.plugin
    }

    pub fn plugin_name(&self) -> &str {
        &self.plugin_name
    }

    pub fn generation(&self) -> PluginGeneration {
        self.generation
    }

    pub fn project(&self) -> &ProjectEpoch {
        &self.project
    }

    pub fn canvas(&self) -> &WorkspacePath {
        &self.canvas
    }

    pub fn node(&self) -> &SymbolId {
        &self.node
    }

    pub fn lease(&self) -> &PluginNodeLease {
        &self.lease
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn cancellable(&self) -> bool {
        self.cancellable
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LegacyPluginType {
    Node,
    Tool,
    Extension,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LegacyPluginEntry {
    name: String,
    plugin_type: LegacyPluginType,
    enabled: bool,
    installed_at_ms: Option<u64>,
    error_code: &'static str,
}

impl LegacyPluginEntry {
    pub(crate) fn new(
        name: String,
        plugin_type: LegacyPluginType,
        enabled: bool,
        installed_at_ms: Option<u64>,
    ) -> Self {
        Self {
            name,
            plugin_type,
            enabled,
            installed_at_ms,
            error_code: "plugins.legacy_unsupported",
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn plugin_type(&self) -> LegacyPluginType {
        self.plugin_type
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn installed_at_ms(&self) -> Option<u64> {
        self.installed_at_ms
    }

    pub fn error_code(&self) -> &'static str {
        self.error_code
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginOverlayBadgeView {
    pub request_id: String,
    pub build: String,
    pub attempt: u32,
    pub plugin_id: String,
    pub applied: bool,
    pub edits_count: usize,
    pub inserted_count: usize,
    pub tools_before: Vec<String>,
    pub tools_after: Vec<String>,
    pub drop_tool_messages: bool,
    pub repairs: Vec<String>,
    pub base_sha256: Option<String>,
    pub effective_sha256: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginParamAdjustmentView {
    pub request_id: String,
    pub plugin_id: String,
    pub id: String,
    pub requested_value: Value,
    pub effective_value: Value,
    pub clamped: bool,
    pub applied: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginToolRewriteView {
    pub tool_call_id: String,
    pub plugin_id: String,
    pub turn: u32,
    pub original_sha256: String,
    pub rewritten_sha256: String,
    pub original_text: Option<String>,
    pub rewritten_text: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginRetrySummaryView {
    pub request_id: String,
    pub attempt: u32,
    pub plugin_id: String,
    pub reason: String,
    pub extra_input_tokens: u64,
    pub extra_output_tokens: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginReplayBadgeView {
    pub request_id: String,
    pub attempt: u32,
    pub plugin_id: String,
    pub source_attempt: u32,
    pub outcome: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionPluginAuditSummary {
    pub overlays: Vec<PluginOverlayBadgeView>,
    pub param_adjustments: Vec<PluginParamAdjustmentView>,
    pub tool_rewrites: Vec<PluginToolRewriteView>,
    pub retries: Vec<PluginRetrySummaryView>,
    pub replays: Vec<PluginReplayBadgeView>,
    pub extra_input_tokens: u64,
    pub extra_output_tokens: u64,
    pub truncated: bool,
}

pub(crate) fn unavailable() -> AppError {
    AppError::new(types::ErrorCode::from_static("app.unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TimerBrowserSession;

    impl ConnectorBrowserSession for TimerBrowserSession {
        fn next(&mut self) -> PortFuture<'_, Option<ConnectorBrowserViewEvent>> {
            Box::pin(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                Some(ConnectorBrowserViewEvent::Closed(BrowserSessionId::new()))
            })
        }

        fn input(
            &self,
            _target: BrowserInputTarget,
            _input: BrowserInput,
        ) -> PortFuture<'_, Result<BrowserState, AppError>> {
            Box::pin(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                Err(unavailable())
            })
        }
    }

    #[test]
    fn browser_view_methods_work_outside_tokio() -> Result<(), std::io::Error> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let mut view = ConnectorBrowserView {
            session: Some(Box::new(TimerBrowserSession)),
            runtime: runtime.handle().clone(),
        };
        let event = futures::executor::block_on(view.next());
        assert!(matches!(event, Some(ConnectorBrowserViewEvent::Closed(_))));
        let target =
            BrowserInputTarget::new(BrowserSessionId::new(), connectors::BrowserTabId::new(), 0);
        let result = futures::executor::block_on(view.input(target, BrowserInput::Release));
        assert!(result.is_err_and(|error| error.code() == unavailable().code()));
        assert!(tokio::runtime::Handle::try_current().is_err());
        Ok(())
    }

    #[test]
    fn task_elapsed_freezes_at_the_finished_instant() {
        let started_at = Instant::now();
        let mut display = TaskDisplay::new(String::new(), TaskType::Other, TaskSource::default());
        display.started_at = started_at;
        let mut snapshot = TaskSnapshot {
            id: TaskId::new(),
            display: Box::new(display),
            progress: None,
            cancellation_requested: false,
            state: TaskState::Running,
        };
        assert_eq!(
            snapshot.elapsed(started_at + Duration::from_secs(5)),
            Duration::from_secs(5)
        );
        snapshot.display.finished_at = Some(started_at + Duration::from_secs(3));
        assert_eq!(
            snapshot.elapsed(started_at + Duration::from_secs(30)),
            Duration::from_secs(3)
        );
    }

    #[test]
    fn contracts_compile() {
        fn assert_send_sync<T: Send + Sync>() {}
        fn contract_size<T>() -> usize {
            std::mem::size_of::<T>()
        }
        assert_send_sync::<crate::AppHandle>();
        assert_send_sync::<PlatformPorts>();
        assert_send_sync::<AppSnapshot>();
        assert_send_sync::<PendingApproval>();
        assert_send_sync::<TaskSnapshot>();
        assert_send_sync::<Settings>();
        assert_send_sync::<ConnectorSettingsSnapshot>();
        let _ = contract_size::<AppConfig>();
        let _ = contract_size::<ConfirmationRequest>();
        let _ = contract_size::<Notification>();
        let _ = contract_size::<SaveTarget>();
        let _ = contract_size::<ProjectLocation>();
        let _ = contract_size::<ProjectSummary>();
        let _ = contract_size::<SaveResolution>();
        let _ = contract_size::<ExternalFileChange>();
        let _ = contract_size::<AppEvents>();
        let _ = contract_size::<AppEventDelivery>();
        let _ = contract_size::<AppEvent>();
        let _ = contract_size::<QuestionId>();
        let _ = contract_size::<ApprovalId>();
        let _ = contract_size::<PendingQuestion>();
        let _ = contract_size::<ApprovalRequest>();
        let _ = contract_size::<CascadeMode>();
        let _ = contract_size::<CandidateTakeId>();
        let _ = contract_size::<CandidateCost>();
        let _ = contract_size::<CandidateTakePreview>();
        let _ = contract_size::<CandidateTake>();
        let _ = contract_size::<AdoptSemanticTake>();
        let _ = contract_size::<RunQuoteReason>();
        let _ = contract_size::<RunQuoteState>();
        let _ = contract_size::<RunQuoteEntry>();
        let _ = contract_size::<RunQuote>();
        let _ = contract_size::<RunDisposition>();
        let _ = contract_size::<SemanticRunOutcome>();
        let _ = contract_size::<RunSummary>();
        assert_send_sync::<CandidateTakeId>();
        assert_send_sync::<CandidateTake>();
        assert_send_sync::<AdoptSemanticTake>();
        assert_send_sync::<RunQuote>();
        assert_send_sync::<RunQuoteEntry>();
        assert_send_sync::<RunSummary>();
        let _ = contract_size::<ApprovalDecision>();
        let _ = contract_size::<ConnectorGrantScope>();
        let _ = contract_size::<ConnectorGrant>();
        let _ = contract_size::<TaskState>();
        let _ = contract_size::<SettingsPatch>();
        let _ = contract_size::<PendingAgentMessage>();
        let _ = contract_size::<ProjectDirectoryStatus>();
        let _ = contract_size::<CloneProjectRequest>();
        let _ = contract_size::<ProjectExport>();
        let _ = contract_size::<ProjectEntry>();
        let _ = contract_size::<ProjectFileSource>();
        let _ = contract_size::<ImportedImage>();
        let _ = contract_size::<AgentMessage>();
        let _ = contract_size::<AgentOutput>();
        let _ = contract_size::<AgentCommandResult>();
        let _ = contract_size::<ConnectorSettingsRevision>();
        let _ = contract_size::<ConnectorSettingsChange>();
        let _ = contract_size::<ConnectorOperation>();
        let _ = contract_size::<ConnectorOperationResult>();
        let _ = contract_size::<LegacyImportReport>();
        let _ = contract_size::<LegacyImportSkip>();
        let _ = contract_size::<ConnectorBrowserView>();
        let _ = contract_size::<LogsHandle>();
        let _ = contract_size::<CostReminder>();
        let _ = contract_size::<LegacyMediaProvider>();
        let _ = contract_size::<MediaProviderChange>();
        let _ = contract_size::<TextProviderSettings>();
        let _ = contract_size::<TextProviderEntry>();
        let _ = contract_size::<TextProviderChange>();
        let _ = contract_size::<TextProviderDraft>();
        let _ = contract_size::<MediaProviderSettings>();
        let _ = contract_size::<MediaProviderEntry>();
        let _ = contract_size::<MediaProviderSource>();
        let _ = contract_size::<PluginMediaProviderChoice>();
        let _ = contract_size::<DocumentId>();
        let _ = contract_size::<DocumentView>();
        let _ = contract_size::<TextEncoding>();
        let _ = contract_size::<DocumentSaveState>();
        let _ = contract_size::<ProjectOverview>();
        let _ = contract_size::<AssetQuery>();
        let _ = contract_size::<AssetTypeFilter>();
        let _ = contract_size::<AssetType>();
        let _ = contract_size::<AssetSort>();
        let _ = contract_size::<AssetCursor>();
        let _ = contract_size::<AssetPage>();
        let _ = contract_size::<AssetEntry>();
        let _ = contract_size::<AssetFileSource>();
        let _ = contract_size::<AssetImportReport>();
        let _ = contract_size::<CanvasImportReport>();
        let _ = contract_size::<MentionScope>();
        let _ = contract_size::<MentionQuery>();
        let _ = contract_size::<MentionCursor>();
        let _ = contract_size::<MentionCandidateRef>();
        let _ = contract_size::<MentionThumbnail>();
        let _ = contract_size::<MentionCandidate>();
        let _ = contract_size::<MentionPage>();
        let _ = contract_size::<ProviderBalanceSnapshot>();
        let _ = contract_size::<TextSearchRequest>();
        let _ = contract_size::<TextSearchLimit>();
        let _ = contract_size::<TextMatchSnippet>();
        let _ = contract_size::<TextSearchMatch>();
        let _ = contract_size::<TextSearchFileResult>();
        let _ = contract_size::<TextSearchReadError>();
        let _ = contract_size::<TextSearchReport>();
        let _ = contract_size::<TextReplaceExpectedMatch>();
        let _ = contract_size::<TextReplaceFile>();
        let _ = contract_size::<TextReplaceRequest>();
        let _ = contract_size::<ReplaceFileOutcome>();
        let _ = contract_size::<TextReplaceFileReport>();
        let _ = contract_size::<TextReplaceReport>();
        let _ = contract_size::<TaskType>();
        let _ = contract_size::<TaskSource>();
        let _ = contract_size::<TaskResultPath>();
        let _ = contract_size::<TaskResultMedia>();
        let _ = contract_size::<TaskResult>();
        let _ = contract_size::<PersonalizationDocument>();
        let _ = contract_size::<PersonalizationRevision>();
        let _ = contract_size::<PersonalizationSnapshot>();
        assert_send_sync::<CostReminder>();
        assert_send_sync::<TextProviderSettings>();
        assert_send_sync::<MediaProviderSettings>();
        assert_send_sync::<DocumentView>();
        assert_send_sync::<AssetPage>();
        assert_send_sync::<MentionPage>();
        assert_send_sync::<TextSearchReport>();
        assert_send_sync::<TextReplaceReport>();
        assert_send_sync::<PersonalizationSnapshot>();
        assert_eq!(CostReminder::default().amount, 30.0);
        assert!(CostReminder::default().enabled);
        assert!(PersonalizationRevision::missing().file().is_none());
        let patch = SettingsPatch::default().with_path(
            vec!["settings".into(), "ui".into(), "theme".into()],
            Value::String("dark".into()),
        );
        assert_eq!(patch.paths().len(), 1);
        assert_eq!(AssetSort::Size, AssetSort::Size);
        let document = DocumentId(7);
        assert_eq!(document.as_u64(), 7);
        assert_eq!(document.to_string(), "7");
        let name = project_export_file_name("CON.txt");
        assert_eq!(name, "Openflow.zip");
        let _ = TaskState::Queued;
        let _ = ApprovalDecision::Approve;
        let _ = ConnectorGrantScope::ProcessLaunch;
        assert_eq!(unavailable().code().as_str(), "app.unavailable");
        let request = ConfirmationRequest::new("app.confirm.test");
        assert_eq!(request.code(), "app.confirm.test");
    }
}
