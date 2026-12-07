use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Map, Value};
use tokio::sync::broadcast;

pub use agent::{
    AgentCommand, AgentEvent, Attachment, CommandApproval, EventStream, PatchApproval,
    QuestionAnswer, QuestionRequest, RunOptions, RunOutcome, SessionDelivery, SessionFile,
    SessionHandle, SessionSnapshot, UserMessage,
};
pub use canvas::{CanvasChange, CanvasCommand, CanvasDocument, NodeId, Point, Viewport};
pub use connectors::{
    A2aCardSummary, ApprovalDigest, BrowserEvent as ConnectorBrowserViewEvent, BrowserInput,
    BrowserInputTarget, BrowserSessionId, BrowserState, McpBundleDigest, McpBundlePreview,
    McpBundleRuntime, McpBundleRuntimeKind, McpServerId, McpTestReport, McpTool,
};
pub use logging::{FlushOutcome, LogConfig, LogHandle};
pub use providers::{GeneratedMedia, MediaRequest};
pub use types::{AppError, RunId, SessionId, TaskId, TaskProgress};
pub use workspace::{EntryType, ExportSummary, FileRevision, SettingsRevision, WorkspacePath};

use workspace::DirectoryEntry;

pub struct AppConfig {
    pub(crate) data_directory: PathBuf,
    pub(crate) installation_directory: PathBuf,
    pub(crate) log_config: LogConfig,
    pub(crate) runtime: Option<tokio::runtime::Handle>,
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
            log_config,
            runtime: None,
        }
    }

    pub fn with_runtime(mut self, runtime: tokio::runtime::Handle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    pub(crate) fn runtime(&self) -> Option<&tokio::runtime::Handle> {
        self.runtime.as_ref()
    }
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
    fn select_save_file(&self, file_name: String) -> PortFuture<'_, Option<SaveTarget>>;
    fn confirm(&self, request: ConfirmationRequest) -> PortFuture<'_, bool>;
}

pub trait FileManager: Send + Sync {
    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>>;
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
}

impl ProjectSummary {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CanvasId(pub(crate) u64);

#[derive(Clone, Debug)]
pub struct CanvasView {
    pub(crate) id: CanvasId,
    pub(crate) path: WorkspacePath,
    pub(crate) document: Arc<CanvasDocument>,
    pub(crate) edit_revision: u64,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
}

impl CanvasView {
    pub fn id(&self) -> &CanvasId {
        &self.id
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn document(&self) -> &CanvasDocument {
        self.document.as_ref()
    }

    pub fn shared_document(&self) -> Arc<CanvasDocument> {
        Arc::clone(&self.document)
    }

    pub fn edit_revision(&self) -> u64 {
        self.edit_revision
    }

    pub fn can_undo(&self) -> bool {
        self.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.can_redo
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

#[derive(Clone, Debug)]
pub struct CanvasSaveState {
    pub(crate) canvas: CanvasId,
    pub(crate) modified: bool,
    pub(crate) save_error: Option<AppError>,
    pub(crate) external_change: Option<ExternalFileChange>,
}

impl CanvasSaveState {
    pub fn canvas(&self) -> &CanvasId {
        &self.canvas
    }

    pub fn is_modified(&self) -> bool {
        self.modified
    }

    pub fn save_error(&self) -> Option<&AppError> {
        self.save_error.as_ref()
    }

    pub fn external_change(&self) -> Option<&ExternalFileChange> {
        self.external_change.as_ref()
    }
}

pub struct AppSnapshot {
    pub(crate) sequence: u64,
    pub(crate) project: Option<ProjectSummary>,
    pub(crate) canvases: Vec<CanvasSaveState>,
    pub(crate) unavailable: Vec<AppError>,
    pub(crate) tasks: Vec<TaskSnapshot>,
    pub(crate) pending_questions: Vec<PendingQuestion>,
    pub(crate) pending_approvals: Vec<PendingApproval>,
}

impl AppSnapshot {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn project(&self) -> Option<&ProjectSummary> {
        self.project.as_ref()
    }

    pub fn canvases(&self) -> &[CanvasSaveState] {
        &self.canvases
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

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AppEvent {
    ProjectChanged(Option<ProjectSummary>),
    CanvasOpened {
        canvas: CanvasId,
    },
    CanvasChanged {
        canvas: CanvasId,
        change: CanvasChange,
    },
    CanvasDirty {
        canvas: CanvasId,
        dirty: bool,
    },
    CanvasReloaded {
        previous: CanvasId,
        canvas: CanvasId,
    },
    SaveFailed {
        canvas: CanvasId,
        error: AppError,
    },
    SaveSucceeded {
        canvas: CanvasId,
    },
    CanvasCheckFailed {
        canvas: CanvasId,
        error: AppError,
    },
    ExternalChange {
        path: WorkspacePath,
        change: Option<ExternalFileChange>,
    },
    CapabilityUnavailable(AppError),
    TaskChanged {
        task: TaskSnapshot,
    },
    QuestionChanged {
        id: QuestionId,
    },
    ApprovalChanged {
        id: ApprovalId,
    },
    SettingsChanged {
        settings: Settings,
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

#[derive(Clone, Debug)]
pub struct TaskSnapshot {
    pub(crate) id: TaskId,
    pub(crate) progress: Option<TaskProgress>,
    pub(crate) cancellation_requested: bool,
    pub(crate) state: TaskState,
}

impl TaskSnapshot {
    pub fn id(&self) -> &TaskId {
        &self.id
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
}

impl SettingsPatch {
    pub fn new(values: Map<String, Value>) -> Self {
        Self { values }
    }

    pub fn with_value(mut self, key: impl Into<String>, value: Value) -> Self {
        self.values.insert(key.into(), value);
        self
    }

    pub fn values(&self) -> &Map<String, Value> {
        &self.values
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

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct NewProject {
    pub(crate) directory: PathBuf,
    pub(crate) message: Option<PendingAgentMessage>,
}

impl NewProject {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            message: None,
        }
    }

    pub fn with_message(mut self, message: PendingAgentMessage) -> Self {
        self.message = Some(message);
        self
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn message(&self) -> Option<&PendingAgentMessage> {
        self.message.as_ref()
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
    pub(crate) size: u64,
    pub(crate) mime_type: String,
}

impl ProjectFileSource {
    pub fn path(&self) -> &WorkspacePath {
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

#[derive(Clone, Debug)]
pub struct GenerationRequest {
    pub(crate) request: MediaRequest,
}

impl GenerationRequest {
    pub fn new(request: MediaRequest) -> Self {
        Self { request }
    }

    pub fn request(&self) -> &MediaRequest {
        &self.request
    }
}

#[derive(Clone, Debug)]
pub struct GenerationOutput {
    pub(crate) media: Vec<GeneratedMedia>,
}

impl GenerationOutput {
    pub fn media(&self) -> &[GeneratedMedia] {
        &self.media
    }
}

#[derive(Clone, Debug)]
pub struct AgentMessage {
    pub(crate) session: SessionHandle,
    pub(crate) canvas: Option<CanvasId>,
    pub(crate) message: UserMessage,
    pub(crate) options: RunOptions,
}

impl AgentMessage {
    pub fn new(session: SessionHandle, message: UserMessage, options: RunOptions) -> Self {
        Self {
            session,
            canvas: None,
            message,
            options,
        }
    }

    pub fn with_canvas(mut self, canvas: CanvasId) -> Self {
        self.canvas = Some(canvas);
        self
    }

    pub fn session(&self) -> &SessionHandle {
        &self.session
    }

    pub fn canvas(&self) -> Option<&CanvasId> {
        self.canvas.as_ref()
    }

    pub fn message(&self) -> &UserMessage {
        &self.message
    }

    pub fn options(&self) -> &RunOptions {
        &self.options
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

#[derive(Clone, Debug)]
pub struct ConnectorSettingsSnapshot {
    pub(crate) revision: ConnectorSettingsRevision,
    pub(crate) settings: Value,
}

impl ConnectorSettingsSnapshot {
    pub fn revision(&self) -> &ConnectorSettingsRevision {
        &self.revision
    }

    pub fn settings(&self) -> &Value {
        &self.settings
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ConnectorSettingsChange {
    pub(crate) value: Value,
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

#[expect(
    clippy::large_enum_variant,
    reason = "the public operation result keeps connector reports unboxed"
)]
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
}

impl ConnectorBrowserView {
    pub async fn next(&mut self) -> Option<ConnectorBrowserViewEvent> {
        match self.session.as_mut() {
            Some(session) => session.next().await,
            None => None,
        }
    }

    pub async fn input(
        &self,
        target: BrowserInputTarget,
        input: BrowserInput,
    ) -> Result<BrowserState, AppError> {
        match &self.session {
            Some(session) => session.input(target, input).await,
            None => Err(unavailable()),
        }
    }
}

#[derive(Clone, Default)]
pub struct LogsHandle {
    pub(crate) handle: Option<LogHandle>,
}

impl LogsHandle {
    pub fn handle(&self) -> Option<&LogHandle> {
        self.handle.as_ref()
    }
}

pub(crate) fn unavailable() -> AppError {
    AppError::new(types::ErrorCode::from_static("app.unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let _ = contract_size::<CanvasId>();
        let _ = contract_size::<CanvasView>();
        let _ = contract_size::<SaveResolution>();
        let _ = contract_size::<ExternalFileChange>();
        let _ = contract_size::<CanvasSaveState>();
        let _ = contract_size::<AppEvents>();
        let _ = contract_size::<AppEventDelivery>();
        let _ = contract_size::<AppEvent>();
        let _ = contract_size::<TaskHandle<GenerationOutput>>();
        let _ = contract_size::<QuestionId>();
        let _ = contract_size::<ApprovalId>();
        let _ = contract_size::<PendingQuestion>();
        let _ = contract_size::<ApprovalRequest>();
        let _ = contract_size::<ApprovalDecision>();
        let _ = contract_size::<ConnectorGrantScope>();
        let _ = contract_size::<ConnectorGrant>();
        let _ = contract_size::<TaskState>();
        let _ = contract_size::<SettingsPatch>();
        let _ = contract_size::<PendingAgentMessage>();
        let _ = contract_size::<NewProject>();
        let _ = contract_size::<ProjectDirectoryStatus>();
        let _ = contract_size::<CloneProjectRequest>();
        let _ = contract_size::<ProjectExport>();
        let _ = contract_size::<ProjectEntry>();
        let _ = contract_size::<ProjectFileSource>();
        let _ = contract_size::<ImportedImage>();
        let _ = contract_size::<GenerationRequest>();
        let _ = contract_size::<GenerationOutput>();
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
        let _ = TaskState::Queued;
        let _ = ApprovalDecision::Approve;
        let _ = ConnectorGrantScope::ProcessLaunch;
        assert_eq!(unavailable().code().as_str(), "app.unavailable");
        let request = ConfirmationRequest::new("app.confirm.test");
        assert_eq!(request.code(), "app.confirm.test");
    }
}
