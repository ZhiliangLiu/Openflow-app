use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream;
use serde_json::{Value, json};

use agent::extensions::{
    AgentExtensions, AssistantReply, ContributedContext, DeliveryKind, PluginRef, PluginRewrite,
    ReplyOutcome, TurnInput, TurnOutcome,
};
use agent::*;

type StoredFiles = HashMap<(String, String), (Vec<u8>, String)>;

#[derive(Clone)]
struct MemorySessions {
    files: Arc<Mutex<StoredFiles>>,
    revision: Arc<AtomicU64>,
    fail_replace: Arc<AtomicBool>,
}

impl MemorySessions {
    fn new() -> Self {
        Self {
            files: Arc::new(Mutex::new(HashMap::new())),
            revision: Arc::new(AtomicU64::new(1)),
            fail_replace: Arc::new(AtomicBool::new(false)),
        }
    }

    fn failing_replace() -> Self {
        let sessions = Self::new();
        sessions.fail_replace.store(true, Ordering::SeqCst);
        sessions
    }

    fn next_revision(&self) -> SessionRevision {
        SessionRevision::from_host(format!(
            "rev-{}",
            self.revision.fetch_add(1, Ordering::SeqCst)
        ))
    }
}

impl SessionStore for MemorySessions {
    fn list(
        &self,
        workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            Ok(files
                .iter()
                .filter(|((root, _), _)| root == workspace.as_str())
                .filter_map(|((_, file), (bytes, revision))| {
                    let file = SessionFile::parse(file).ok()?;
                    Some(SessionListing::new(
                        file,
                        SessionRevision::from_host(revision.clone()),
                        0,
                        bytes.len() as u64,
                    ))
                })
                .collect())
        })
    }

    fn load(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
    ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            let (bytes, revision) = files
                .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
                .cloned()
                .ok_or(AgentError::SessionNotFound)?;
            Ok(StoredSession {
                bytes,
                revision: SessionRevision::from_host(revision),
            })
        })
    }

    fn create(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        let revision = self.next_revision();
        Box::pin(async move {
            let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
            let mut files = self.files.lock().unwrap();
            if files.contains_key(&key) {
                return Err(AgentError::SessionWriteConflict);
            }
            files.insert(key, (bytes, revision.as_str().to_owned()));
            Ok(revision)
        })
    }

    fn replace(
        &self,
        workspace: WorkspaceId,
        file: SessionFile,
        expected: SessionRevision,
        bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        if self.fail_replace.load(Ordering::SeqCst) {
            return Box::pin(async { Err(AgentError::SessionWriteConflict) });
        }
        let revision = self.next_revision();
        Box::pin(async move {
            let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
            let mut files = self.files.lock().unwrap();
            let Some((stored, current)) = files.get_mut(&key) else {
                return Err(AgentError::SessionNotFound);
            };
            if current != expected.as_str() {
                return Err(AgentError::SessionWriteConflict);
            }
            *stored = bytes;
            *current = revision.as_str().to_owned();
            Ok(revision)
        })
    }
}

struct MemoryAttachments;

impl AttachmentStore for MemoryAttachments {
    fn snapshot_media(
        &self,
        _workspace: WorkspaceId,
        source: MentionMedia,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move { Ok(source) })
    }

    fn read(
        &self,
        _workspace: WorkspaceId,
        _reference: ImageReference,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async { Ok(vec![1, 2, 3]) })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async move {
            Ok(ImageReference {
                id: image.id,
                path: ".agent/attachments/image.png".to_owned(),
                source_path: ".agent/attachments/image.png".to_owned(),
                mime_type: image.mime_type,
                bytes: 3,
                note: None,
            })
        })
    }
}

struct FailingAttachments;

impl AttachmentStore for FailingAttachments {
    fn snapshot_media(
        &self,
        _workspace: WorkspaceId,
        source: MentionMedia,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move { Ok(source) })
    }

    fn read(
        &self,
        _workspace: WorkspaceId,
        _reference: ImageReference,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async { Ok(vec![1, 2, 3]) })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        _image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentReadFailed) })
    }
}

struct ApprovingQuestions;

impl QuestionSink for ApprovingQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async {
            let mut values = serde_json::Map::new();
            values.insert("decision".to_owned(), Value::String("approve".to_owned()));
            Ok(QuestionAnswer { values })
        })
    }
}

struct EmptySkills;

impl SkillCatalog for EmptySkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        Box::pin(async {
            Ok(PromptResources {
                platform: "test".to_owned(),
                time_zone: "UTC".to_owned(),
                ..PromptResources::default()
            })
        })
    }
}

struct EmptyTeams;

impl TeamCatalog for EmptyTeams {
    fn list(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<TeamDefinition, AgentError>> {
        Box::pin(async { Ok(TeamDefinition::default()) })
    }

    fn write_resource(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _path: String,
        _content: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct UnusedModelResolver;

impl ModelResolver for UnusedModelResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async { Err(AgentError::ModelUnavailable) })
    }
}

struct UnusedRemoteTeams;

impl RemoteTeamPort for UnusedRemoteTeams {
    fn send<'a>(
        &'a self,
        _request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
    }
}

struct FixedTools {
    tools: Vec<Arc<dyn Tool>>,
}

impl ToolProvider for FixedTools {
    fn tools<'a>(
        &'a self,
        _request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        let tools = self.tools.clone();
        Box::pin(async move { Ok(tools) })
    }
}

struct AcceptingAdmission;

impl RunAdmission for AcceptingAdmission {
    fn bind(
        &self,
        _run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

#[derive(Clone, Default)]
struct CountingAdmission {
    binds: Arc<AtomicU64>,
}

impl CountingAdmission {
    fn count(&self) -> u64 {
        self.binds.load(Ordering::SeqCst)
    }
}

impl RunAdmission for CountingAdmission {
    fn bind(
        &self,
        _run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        self.binds.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

struct MemoryAutomations;

struct MemoryLease;

impl AutomationStore for MemoryAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async { Ok(Box::new(MemoryLease) as Box<dyn AutomationLease>) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        Box::pin(async {
            Ok(AutomationSnapshot {
                bytes: None,
                revision: AutomationRevision::from_host("empty"),
            })
        })
    }

    fn workspace_for_directory(
        &self,
        _directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        Box::pin(async { Ok(None) })
    }
}

impl AutomationLease for MemoryLease {
    fn replace<'lease>(
        &'lease self,
        _expected: &'lease AutomationRevision,
        _bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async { Ok(AutomationRevision::from_host("next")) })
    }
}

struct FakeClock;

impl Clock for FakeClock {
    fn wall_time_ms(&self) -> i64 {
        1_767_225_600_000
    }

    fn sleep(
        &self,
        _duration: Duration,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

type ScriptedTurn = Vec<Result<providers::TextEvent, providers::ProviderError>>;

struct ScriptedModel {
    turns: Arc<Mutex<VecDeque<ScriptedTurn>>>,
    started: Arc<tokio::sync::Notify>,
}

impl ScriptedModel {
    fn new(turns: Vec<Vec<providers::TextEvent>>) -> Self {
        Self {
            turns: Arc::new(Mutex::new(
                turns
                    .into_iter()
                    .map(|turn| turn.into_iter().map(Ok).collect())
                    .collect(),
            )),
            started: Arc::new(tokio::sync::Notify::new()),
        }
    }
}

impl ModelStream for ScriptedModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        let turns = self.turns.clone();
        let started = self.started.clone();
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            started.notify_one();
            let events = turns.lock().unwrap().pop_front().unwrap_or_else(|| {
                vec![Ok(providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                })]
            });
            let stream: ModelEvents = Box::pin(stream::iter(events));
            Ok(stream)
        })
    }
}

struct RecordingModel {
    turns: Arc<Mutex<VecDeque<ScriptedTurn>>>,
    requests: Arc<Mutex<Vec<providers::TextRequest>>>,
}

impl RecordingModel {
    fn new(turns: Vec<Vec<providers::TextEvent>>) -> Self {
        Self {
            turns: Arc::new(Mutex::new(
                turns
                    .into_iter()
                    .map(|turn| turn.into_iter().map(Ok).collect())
                    .collect(),
            )),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<providers::TextRequest> {
        self.requests.lock().expect("requests").clone()
    }
}

impl ModelStream for RecordingModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        let turns = self.turns.clone();
        let requests = self.requests.clone();
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            requests.lock().expect("requests").push(request);
            let events = turns.lock().expect("turns").pop_front().unwrap_or_else(|| {
                vec![Ok(providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                })]
            });
            let stream: ModelEvents = Box::pin(stream::iter(events));
            Ok(stream)
        })
    }
}

#[derive(Default)]
struct ProjectContextSpy {
    freezes: Mutex<Vec<UserMessage>>,
    finishes: Mutex<Vec<String>>,
    diagnoses: Mutex<Vec<String>>,
    frozen: Mutex<Option<FrozenProjectContext>>,
    annotations: Mutex<Option<Value>>,
}

impl ProjectContextSpy {
    fn with_frozen(frozen: FrozenProjectContext) -> Self {
        Self {
            frozen: Mutex::new(Some(frozen)),
            ..Self::default()
        }
    }

    fn finishes(&self) -> Vec<String> {
        self.finishes.lock().expect("finishes").clone()
    }

    fn freeze_count(&self) -> usize {
        self.freezes.lock().expect("freezes").len()
    }
}

impl ProjectAgentContext for ProjectContextSpy {
    fn freeze<'a>(
        &'a self,
        _session: SessionHandle,
        message: UserMessage,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Option<FrozenProjectContext>, AgentError>> {
        self.freezes.lock().expect("freezes").push(message);
        let frozen = self.frozen.lock().expect("frozen").clone();
        Box::pin(async move { Ok(frozen) })
    }

    fn finish_turn<'a>(
        &'a self,
        _session: SessionHandle,
        _run: types::RunId,
        message_id: String,
    ) -> futures::future::BoxFuture<'a, Result<(), AgentError>> {
        self.finishes.lock().expect("finishes").push(message_id);
        Box::pin(async { Ok(()) })
    }

    fn diagnose_reply<'a>(
        &'a self,
        _session: SessionHandle,
        text: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Option<Value>, AgentError>> {
        self.diagnoses.lock().expect("diagnoses").push(text);
        let annotations = self.annotations.lock().expect("annotations").clone();
        Box::pin(async move { Ok(annotations) })
    }
}

struct BlockingModel {
    started: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl ModelStream for BlockingModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        let started = self.started.clone();
        let release = self.release.clone();
        Box::pin(async move {
            started.notify_one();
            let events = stream::once(async move {
                release.notified().await;
                if cancel.is_cancelled() {
                    return Err(providers::ProviderError::Cancelled);
                }
                Ok(providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                })
            });
            let stream: ModelEvents = Box::pin(events);
            Ok(stream)
        })
    }
}

struct FailingModel;

impl ModelStream for FailingModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        Box::pin(async { Err(providers::ProviderError::Unauthorized { status: 401 }) })
    }
}

struct BarrierTool {
    started: Arc<AtomicU64>,
    release: Arc<tokio::sync::Notify>,
}

impl Tool for BarrierTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "barrier",
            "Wait for the test barrier",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let started = self.started.clone();
        let release = self.release.clone();
        Box::pin(async move {
            started.fetch_add(1, Ordering::SeqCst);
            release.notified().await;
            Ok(ToolOutput::text("released"))
        })
    }
}

struct CancelTool;

impl Tool for CancelTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "cancel",
            "Cancel the run",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Err(ToolError::Cancelled) })
    }
}

struct SequentialEchoTool {
    calls: Arc<AtomicU64>,
}

impl Tool for SequentialEchoTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "sequential-echo",
            "Echo text",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let calls = self.calls.clone();
        Box::pin(async move {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(ToolOutput::text("unexpected"))
        })
    }
}

struct CountingTool {
    calls: Arc<AtomicU64>,
}

impl Tool for CountingTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "echo",
            "Echo text",
            json!({
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
                "additionalProperties": false
            }),
        )
    }

    fn execute(
        &self,
        call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let calls = self.calls.clone();
        Box::pin(async move {
            calls.fetch_add(1, Ordering::SeqCst);
            let text = call
                .arguments
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Ok(ToolOutput::text(format!("echo {text}")))
        })
    }
}

struct LongAnswers;

impl QuestionSink for LongAnswers {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async {
            let mut values = serde_json::Map::new();
            values.insert(
                "answer".to_owned(),
                Value::String("protected output ".repeat(12_000)),
            );
            Ok(QuestionAnswer { values })
        })
    }
}

struct LostResultTool {
    fail_writes: Arc<AtomicBool>,
    calls: Arc<AtomicU64>,
}

impl Tool for LostResultTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "lost-result",
            "Complete but fail to persist the result",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let fail_writes = self.fail_writes.clone();
        let calls = self.calls.clone();
        Box::pin(async move {
            calls.fetch_add(1, Ordering::SeqCst);
            fail_writes.store(true, Ordering::SeqCst);
            Ok(ToolOutput::text("completed but not stored"))
        })
    }
}

fn selection() -> ModelSelection {
    ModelSelection::new(
        "provider",
        providers::Protocol::OpenAiCompletions,
        "model",
        100_000,
        4_096,
    )
    .with_connection_revision("revision-1")
}

fn workspace() -> WorkspaceId {
    WorkspaceId::parse("/tmp/agent-runtime-test").unwrap()
}

fn dependencies(model: Arc<dyn ModelStream>, tools: Vec<Arc<dyn Tool>>) -> AgentDependencies {
    dependencies_with_sessions(model, tools, Arc::new(MemorySessions::new()))
}

fn dependencies_with_sessions(
    model: Arc<dyn ModelStream>,
    tools: Vec<Arc<dyn Tool>>,
    sessions: Arc<MemorySessions>,
) -> AgentDependencies {
    dependencies_with_admission(model, tools, sessions, Arc::new(AcceptingAdmission))
}

fn dependencies_with_admission(
    model: Arc<dyn ModelStream>,
    tools: Vec<Arc<dyn Tool>>,
    sessions: Arc<MemorySessions>,
    admission: Arc<dyn RunAdmission>,
) -> AgentDependencies {
    AgentDependencies::new(
        model,
        Arc::new(UnusedModelResolver),
        sessions,
        Arc::new(MemoryAttachments),
        Arc::new(ApprovingQuestions),
        Arc::new(EmptySkills),
        Arc::new(EmptyTeams),
        Arc::new(UnusedRemoteTeams),
        admission,
        Arc::new(MemoryAutomations),
        Arc::new(FakeClock),
        Arc::new(FixedTools { tools }),
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    })
}

async fn collect_events(stream: &mut EventStream) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    while let Some(delivery) = stream.next().await {
        match delivery {
            SessionDelivery::Event { event, .. } => {
                let done = matches!(event, AgentEvent::Done { .. });
                events.push(event);
                if done {
                    break;
                }
            }
            SessionDelivery::ResyncRequired => break,
            _ => break,
        }
    }
    events
}

#[tokio::test]
async fn failed_commit_does_not_pollute_the_in_memory_document() {
    let sessions = Arc::new(MemorySessions::failing_replace());
    let runtime = AgentRuntime::new(dependencies_with_sessions(
        Arc::new(ScriptedModel::new(Vec::new())),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let file = SessionFile::parse("11111111-1111-4111-8111-111111111111.jsonl").unwrap();
    let header = json!({
        "format": "openflow-session",
        "version": 1,
        "id": "11111111-1111-4111-8111-111111111111",
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": workspace().as_str(),
    });
    let item = json!({
        "id": "u1",
        "timestamp": "2026-01-01T00:00:01.000Z",
        "item": {"role": "user", "content": "hello"},
    });
    let bytes = format!("{header}\n{item}\n").into_bytes();
    sessions.files.lock().unwrap().insert(
        (workspace().as_str().to_owned(), file.as_str().to_owned()),
        (bytes, "rev-0".to_owned()),
    );
    let session = runtime
        .open_session(workspace(), Some(file))
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 1);
    let result = runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "must not survive".to_owned(),
                expected: None,
            },
        )
        .await;
    assert!(matches!(result, Err(AgentError::SessionWriteConflict)));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 1);
    assert_eq!(snapshot.name.as_deref(), Some("hello"));
    runtime.close_session(&session).await.unwrap();
}

#[tokio::test]
async fn create_session_does_not_require_an_existing_file() {
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies_with_sessions(
        Arc::new(ScriptedModel::new(Vec::new())),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let session = runtime
        .create_session(workspace())
        .await
        .expect("a session created from scratch");
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.messages.is_empty());
    assert!(runtime.list_sessions(&workspace()).await.unwrap().is_empty());
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("first message"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));
    let listed = runtime.list_sessions(&workspace()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(&listed[0].file, session.file());
    runtime.close_session(&session).await.unwrap();
}

#[tokio::test]
async fn opening_a_missing_session_file_still_fails() {
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(ScriptedModel::new(Vec::new())),
        Vec::new(),
    ))
    .unwrap();
    let error = runtime
        .open_session(workspace(), Some(SessionFile::new()))
        .await
        .expect_err("opening does not create a missing file");
    assert!(matches!(error, AgentError::SessionNotFound));
}

#[tokio::test]
async fn text_turn_persists_and_publishes() {
    let model = Arc::new(ScriptedModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "b1".to_owned(),
            text: "hello".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies_with_sessions(
        model,
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (snapshot, mut events) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.messages.is_empty());
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("hi"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    let outcome = handle.completion().await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let events = collect_events(&mut events).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::Text { .. }))
    );
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::Done {
            outcome: RunOutcome::Completed,
            ..
        }
    )));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    assert_eq!(snapshot.messages[0].role, SessionMessageRole::User);
    assert_eq!(snapshot.messages[1].role, SessionMessageRole::Assistant);
    assert!(snapshot.messages[1].content.contains("hello"));
}

#[tokio::test]
async fn tool_call_is_executed_and_result_returns_to_model() {
    let calls = Arc::new(AtomicU64::new(0));
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-call-1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-call-1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({"text": "world"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "b2".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        vec![Arc::new(CountingTool {
            calls: calls.clone(),
        })],
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("run"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    let outcome = handle.completion().await;
    assert!(matches!(outcome, RunOutcome::Completed));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let tool_part = snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            MessagePart::Tool { call, .. } => Some(call),
            _ => None,
        })
        .unwrap();
    assert_eq!(tool_part.status, ToolStatus::Success);
    assert!(
        tool_part
            .result
            .as_deref()
            .unwrap_or_default()
            .contains("echo world")
    );
}

#[tokio::test]
async fn auto_compaction_advances_inside_a_single_user_tool_call_loop() {
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "call-1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "requestInput".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "call-1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({"question": "Describe the scene"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "call-2".to_owned(),
                call_id: "call-2".to_owned(),
                name: "requestInput".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "call-2".to_owned(),
                call_id: "call-2".to_owned(),
                arguments: json!({"question": "Describe the scene"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "summary".to_owned(),
                text: "compacted summary".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "final".to_owned(),
                text: "finished".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let mut dependencies = dependencies_with_sessions(model.clone(), Vec::new(), sessions.clone());
    dependencies.questions = Arc::new(LongAnswers);
    let runtime = AgentRuntime::new(dependencies).unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("run a long tool loop"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    let outcome = handle.completion().await;
    assert!(matches!(outcome, RunOutcome::Completed), "{outcome:?}");
    let requests = model.requests();
    assert_eq!(requests.len(), 4);
    let final_request = requests.last().expect("final request");
    let has_summary = final_request.messages.iter().any(|message| {
        message.blocks.iter().any(|block| match block {
            providers::MessageBlock::Text(text) => {
                text.contains("Context Summary") && text.contains("compacted summary")
            }
            _ => false,
        })
    });
    assert!(has_summary, "final request did not include the compaction summary");
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains("compacted summary"));
    assert!(stored.contains("firstKeptEntryId"));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.messages.iter().any(|message| message.content == "finished"));
}

#[tokio::test]
async fn reopening_after_a_lost_tool_result_reports_unknown_without_rerunning() {
    let sessions = Arc::new(MemorySessions::new());
    let fail_writes = sessions.fail_replace.clone();
    let calls = Arc::new(AtomicU64::new(0));
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-lost".to_owned(),
                call_id: "call-lost".to_owned(),
                name: "lost-result".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-lost".to_owned(),
                call_id: "call-lost".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "block-continue".to_owned(),
                text: "continued".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies_with_sessions(
        model.clone(),
        vec![Arc::new(LostResultTool {
            fail_writes: fail_writes.clone(),
            calls: calls.clone(),
        })],
        sessions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let file = session.file().clone();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("run"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    let outcome = handle.completion().await;
    assert!(matches!(outcome, RunOutcome::ResultUnknown(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    runtime.close_session(&session).await.unwrap();

    fail_writes.store(false, Ordering::SeqCst);
    let reopened = runtime.open_session(workspace(), Some(file)).await.unwrap();
    let (snapshot, _) = runtime.subscribe(&reopened).await.unwrap();
    assert!(
        snapshot
            .messages
            .iter()
            .flat_map(|message| &message.parts)
            .any(|part| matches!(part, MessagePart::Tool { call, .. } if call.result.is_none()))
    );
    let handle = match runtime
        .send(
            &reopened,
            UserMessage::new("continue"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    let outcome = handle.completion().await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    let unknown = requests[1]
        .messages
        .iter()
        .flat_map(|message| &message.blocks)
        .find_map(|block| match block {
            providers::MessageBlock::ToolResult {
                id, text, failed, ..
            } if id == "call-lost" => Some((text.clone(), *failed)),
            _ => None,
        })
        .expect("the lost tool call receives an explicit result");
    assert!(unknown.1);
    assert!(unknown.0.contains("execution outcome is unknown"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    runtime.close_session(&reopened).await.unwrap();
}

#[tokio::test]
async fn plan_tool_requires_approval_and_closes_plan_mode() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-plan-1".to_owned(),
                call_id: "plan-1".to_owned(),
                name: "exit_plan_mode".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-plan-1".to_owned(),
                call_id: "plan-1".to_owned(),
                arguments: json!({"plan": "# Plan\nDo the thing."}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "b3".to_owned(),
                text: "planned".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new())).unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let changed = runtime
        .apply(&session, AgentCommand::Plan { enabled: true })
        .await
        .unwrap();
    assert!(matches!(changed, CommandOutcome::SessionChanged(snapshot) if snapshot.plan.active));
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("plan"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(!snapshot.plan.active);
}

#[tokio::test]
async fn queue_edit_and_stop_cancel_active_run() {
    let model = Arc::new(BlockingModel {
        started: Arc::new(tokio::sync::Notify::new()),
        release: Arc::new(tokio::sync::Notify::new()),
    });
    let runtime = AgentRuntime::new(dependencies(model.clone(), Vec::new())).unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), model.started.notified())
        .await
        .unwrap();
    let queued = runtime
        .send(
            &session,
            UserMessage::new("steer"),
            RunOptions::queued(DeliveryMode::Steer),
        )
        .await
        .unwrap();
    let (run_id, message_id, revision) = match queued {
        SendOutcome::Queued {
            run_id,
            message_id,
            queue_revision,
        } => (run_id, message_id, queue_revision),
        SendOutcome::Prepared(_) => panic!("unexpected prepared"),
        _ => panic!("unexpected send outcome"),
    };
    let queue = runtime.queue(&session).await.unwrap();
    assert_eq!(queue.steering.len(), 1);
    assert_eq!(queue.revision, revision);
    let edited = runtime
        .edit_queued(
            &session,
            QueueCommand::Edit {
                run_id: run_id.clone(),
                message_id,
                revision,
                content: "edited".to_owned(),
            },
        )
        .await
        .unwrap();
    assert_eq!(edited.message.unwrap().content, "edited");
    runtime.stop(&run_id).await.unwrap();
    model.release.notify_one();
    assert!(matches!(handle.completion().await, RunOutcome::Cancelled));
}

#[tokio::test]
async fn goal_commands_enforce_revision_and_clear() {
    let model = Arc::new(ScriptedModel::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new())).unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let changed = runtime
        .apply(
            &session,
            AgentCommand::Goal(GoalCommand::Create {
                objective: "finish the work".to_owned(),
            }),
        )
        .await
        .unwrap();
    let goal = match changed {
        CommandOutcome::SessionChanged(snapshot) => snapshot.goal.unwrap(),
        _ => panic!("unexpected command outcome"),
    };
    assert_eq!(goal.objective, "finish the work");
    assert_eq!(goal.revision, 1);
    let conflict = runtime
        .apply(
            &session,
            AgentCommand::Goal(GoalCommand::Pause {
                id: goal.id.clone(),
                revision: 99,
            }),
        )
        .await;
    assert!(matches!(conflict, Err(AgentError::GoalConflict)));
    let changed = runtime
        .apply(
            &session,
            AgentCommand::Goal(GoalCommand::Pause {
                id: goal.id.clone(),
                revision: 1,
            }),
        )
        .await
        .unwrap();
    let paused = match changed {
        CommandOutcome::SessionChanged(snapshot) => snapshot.goal.unwrap(),
        _ => panic!("unexpected command outcome"),
    };
    assert_eq!(paused.status, GoalStatus::Paused);
    let changed = runtime
        .apply(
            &session,
            AgentCommand::Goal(GoalCommand::Resume {
                id: goal.id.clone(),
                revision: paused.revision,
            }),
        )
        .await
        .unwrap();
    let resumed = match changed {
        CommandOutcome::SessionChanged(snapshot) => snapshot.goal.unwrap(),
        _ => panic!("unexpected command outcome"),
    };
    let changed = runtime
        .apply(
            &session,
            AgentCommand::Goal(GoalCommand::Clear {
                id: goal.id.clone(),
                revision: resumed.revision,
            }),
        )
        .await
        .unwrap();
    assert!(matches!(
        changed,
        CommandOutcome::SessionChanged(snapshot) if snapshot.goal.is_none()
    ));
}

#[tokio::test]
async fn goal_run_completes_through_update_goal_tool() {
    let model = Arc::new(ScriptedModel::new(Vec::new()));
    let admission = Arc::new(CountingAdmission::default());
    let runtime = AgentRuntime::new(dependencies_with_admission(
        model.clone(),
        Vec::new(),
        Arc::new(MemorySessions::new()),
        admission.clone(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let changed = runtime
        .apply(
            &session,
            AgentCommand::Goal(GoalCommand::Create {
                objective: "ship".to_owned(),
            }),
        )
        .await
        .unwrap();
    let goal = match changed {
        CommandOutcome::SessionChanged(snapshot) => snapshot.goal.unwrap(),
        _ => panic!("unexpected command outcome"),
    };
    model.turns.lock().unwrap().extend([
        vec![
            Ok(providers::TextEvent::ToolCallStarted {
                block_id: "block-goal-1".to_owned(),
                call_id: "goal-1".to_owned(),
                name: "updateGoal".to_owned(),
            }),
            Ok(providers::TextEvent::ToolCallFinished {
                block_id: "block-goal-1".to_owned(),
                call_id: "goal-1".to_owned(),
                arguments: json!({
                    "id": goal.id,
                    "revision": 2,
                    "status": "completed"
                }),
            }),
            Ok(providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            }),
        ],
        vec![
            Ok(providers::TextEvent::TextDelta {
                block_id: "done".to_owned(),
                text: "finished".to_owned(),
            }),
            Ok(providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            }),
        ],
    ]);
    let handle = match runtime
        .apply(
            &session,
            AgentCommand::StartGoal {
                id: goal.id.clone(),
                revision: goal.revision,
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    {
        CommandOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected command outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    assert_eq!(admission.count(), 0);
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let goal = snapshot.goal.unwrap();
    assert_eq!(goal.status, GoalStatus::Completed);
    assert_eq!(goal.rounds, 1);
}

#[tokio::test]
async fn subagent_delegates_and_records_result() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-sub-1".to_owned(),
                call_id: "sub-1".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-sub-1".to_owned(),
                call_id: "sub-1".to_owned(),
                arguments: json!({"name": "child", "task": "child task"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "child".to_owned(),
                text: "child result".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "parent".to_owned(),
                text: "parent done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let admission = Arc::new(CountingAdmission::default());
    let runtime = AgentRuntime::new(dependencies_with_admission(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        admission.clone(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("delegate"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.sub_agents.len(), 1);
    assert_eq!(snapshot.sub_agents[0].status, SubAgentStatus::Completed);
    assert!(
        snapshot.sub_agents[0]
            .result
            .as_deref()
            .unwrap_or_default()
            .contains("child result")
    );
    assert_eq!(admission.count(), 1);
}

#[tokio::test]
async fn before_turn_rewrites_subagent_prompt_with_child_scope() {
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_before_turn(BeforeTurnBehavior::Continue);
    extensions.push_before_turn(BeforeTurnBehavior::Rewrite {
        text: "rewritten child task".to_owned(),
        plugin: plugin("p1", "Plugin One"),
    });
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-sub".to_owned(),
                call_id: "sub-1".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-sub".to_owned(),
                call_id: "sub-1".to_owned(),
                arguments: json!({"name": "child", "task": "child task"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        reply_events("child", "child result"),
        reply_events("parent", "parent done"),
    ]));
    let runtime = AgentRuntime::new(test_dependencies(
        model.clone(),
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "delegate").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let inputs = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs");
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[0].scope, ToolScope::Main);
    assert_eq!(inputs[0].source, RunSource::User);
    assert_eq!(inputs[0].text, "delegate");
    assert_eq!(inputs[1].scope, ToolScope::Child);
    assert!(matches!(inputs[1].source, RunSource::SubAgent { .. }));
    assert_eq!(inputs[1].delivery, DeliveryKind::Immediate);
    assert_eq!(inputs[1].text, "child task");
    drop(inputs);
    let requests = model.requests();
    assert!(requests.iter().any(|request| {
        text_blocks(request)
            .iter()
            .any(|text| text == "rewritten child task")
    }));
    assert!(requests.iter().all(|request| {
        !text_blocks(request)
            .iter()
            .any(|text| text == "child task")
    }));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert_eq!(snapshot.sub_agents.len(), 1);
    assert_eq!(snapshot.sub_agents[0].status, SubAgentStatus::Completed);
}

#[tokio::test]
async fn before_turn_rejection_fails_subagent_run() {
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_before_turn(BeforeTurnBehavior::Continue);
    extensions.push_before_turn(BeforeTurnBehavior::Reject(AgentError::PluginRejected {
        plugin_id: "p1".to_owned(),
        plugin_name: "Plugin One".to_owned(),
        reason: "blocked child".to_owned(),
    }));
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-sub".to_owned(),
                call_id: "sub-2".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-sub".to_owned(),
                call_id: "sub-2".to_owned(),
                arguments: json!({"name": "child", "task": "child task"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        reply_events("parent", "parent done"),
    ]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "delegate").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert_eq!(snapshot.sub_agents.len(), 1);
    assert_eq!(snapshot.sub_agents[0].status, SubAgentStatus::Error);
    assert!(
        snapshot.sub_agents[0]
            .result
            .as_deref()
            .unwrap_or_default()
            .contains("agent.plugin_rejected")
    );
}

#[tokio::test]
async fn parallel_tool_batch_starts_together() {
    let started = Arc::new(AtomicU64::new(0));
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-p1".to_owned(),
                call_id: "p1".to_owned(),
                name: "barrier".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-p1".to_owned(),
                call_id: "p1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::ToolCallStarted {
                block_id: "block-p2".to_owned(),
                call_id: "p2".to_owned(),
                name: "barrier".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-p2".to_owned(),
                call_id: "p2".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "done".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        vec![Arc::new(BarrierTool {
            started: started.clone(),
            release: release.clone(),
        })],
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("go"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), async {
        while started.load(Ordering::SeqCst) < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    release.notify_waiters();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
}

#[tokio::test]
async fn cancelled_parallel_batch_marks_remaining_calls_cancelled() {
    let sequential_calls = Arc::new(AtomicU64::new(0));
    let model = Arc::new(ScriptedModel::new(vec![vec![
        providers::TextEvent::ToolCallStarted {
            block_id: "block-p1".to_owned(),
            call_id: "p1".to_owned(),
            name: "cancel".to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: "block-p1".to_owned(),
            call_id: "p1".to_owned(),
            arguments: json!({}),
        },
        providers::TextEvent::ToolCallStarted {
            block_id: "block-p2".to_owned(),
            call_id: "p2".to_owned(),
            name: "cancel".to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: "block-p2".to_owned(),
            call_id: "p2".to_owned(),
            arguments: json!({}),
        },
        providers::TextEvent::ToolCallStarted {
            block_id: "block-p3".to_owned(),
            call_id: "p3".to_owned(),
            name: "sequential-echo".to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: "block-p3".to_owned(),
            call_id: "p3".to_owned(),
            arguments: json!({}),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::ToolCalls,
        },
    ]]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        vec![
            Arc::new(CancelTool),
            Arc::new(SequentialEchoTool {
                calls: sequential_calls.clone(),
            }),
        ],
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("cancel the batch"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Cancelled));
    assert_eq!(sequential_calls.load(Ordering::SeqCst), 0);
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let call = |id: &str| {
        snapshot
            .messages
            .iter()
            .flat_map(|message| &message.parts)
            .find_map(|part| match part {
                MessagePart::Tool { call, .. } if call.id == id => Some(call),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing tool call {id}"))
    };
    for id in ["p1", "p2", "p3"] {
        let call = call(id);
        assert_eq!(call.status, ToolStatus::Interrupted);
        assert!(
            call.result
                .as_deref()
                .unwrap_or_default()
                .contains("已停止生成")
        );
    }
}

#[tokio::test]
async fn update_plan_publishes_a_checklist_and_rebuilds_it_in_the_snapshot() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "plan-block".to_owned(),
                call_id: "plan-call".to_owned(),
                name: "update_plan".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "plan-block".to_owned(),
                call_id: "plan-call".to_owned(),
                arguments: json!({
                    "explanation": "working",
                    "plan": [
                        {"step": "read", "status": "completed"},
                        {"step": "write", "status": "in_progress"}
                    ]
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "done".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new())).unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("plan"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let checklist = snapshot.checklist.expect("checklist");
    assert_eq!(checklist.explanation.as_deref(), Some("working"));
    assert_eq!(checklist.items.len(), 2);
    assert_eq!(checklist.items[1].status, ChecklistStatus::InProgress);
}

struct TurnIdTool {
    ids: Arc<Mutex<Vec<Option<String>>>>,
}

impl Tool for TurnIdTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "turn_id",
            "Record the logical turn",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let ids = self.ids.clone();
        Box::pin(async move {
            ids.lock()
                .expect("ids")
                .push(context.turn_id().map(str::to_owned));
            Ok(ToolOutput::text("recorded"))
        })
    }
}

struct DetailedTool {
    fail: bool,
}

impl Tool for DetailedTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "detailed",
            "Return semantic details",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let fail = self.fail;
        Box::pin(async move {
            let output = if fail {
                ToolOutput::failure("boom")
            } else {
                ToolOutput::text("applied")
            };
            Ok(output.with_details(json!({
                "diagnostics": [{"code": "project_model.broken_ref"}]
            })))
        })
    }
}

fn text_blocks(request: &providers::TextRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .flat_map(|message| &message.blocks)
        .filter_map(|block| match block {
            providers::MessageBlock::Text(text) => Some(text.clone()),
            providers::MessageBlock::ToolResult { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn stored_session(
    sessions: &MemorySessions,
    workspace: &WorkspaceId,
    file: &SessionFile,
) -> String {
    let files = sessions.files.lock().expect("sessions");
    let (bytes, _) = files
        .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
        .expect("stored session");
    String::from_utf8(bytes.clone()).expect("utf8 session")
}

fn frozen_context() -> FrozenProjectContext {
    FrozenProjectContext::new(
        "cheat sheet text".to_owned(),
        json!({"name": "Project", "description": "description"}),
        vec![json!({"id": "hero", "name": "Hero"})],
    )
}

#[tokio::test]
async fn logical_turn_spans_tool_rounds_and_follow_ups_finish_once() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({"text": "world"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t2".to_owned(),
                text: "again".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(
        dependencies_with_sessions(
            model,
            vec![Arc::new(CountingTool {
                calls: Arc::new(AtomicU64::new(0)),
            })],
            sessions.clone(),
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let first = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("first user")
        .id
        .clone();
    assert_eq!(spy.finishes(), vec![first.clone()]);
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("second"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let user_ids = snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::User)
        .map(|message| message.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(user_ids.len(), 2);
    assert_eq!(spy.finishes(), vec![first, user_ids[1].clone()]);
    assert_eq!(spy.freeze_count(), 2);
}

#[tokio::test]
async fn frozen_context_reaches_system_context_and_post_tool_requests() {
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({"text": "world"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let runtime = AgentRuntime::new(
        dependencies(
            model.clone(),
            vec![Arc::new(CountingTool {
                calls: Arc::new(AtomicU64::new(0)),
            })],
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("look at @{hero}"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let system = request.system.clone().unwrap_or_default();
        assert!(system.contains("<project_cheat_sheet>"));
        assert!(system.contains("cheat sheet text"));
        let text = text_blocks(request).join("\n");
        assert!(text.contains("<project_data"));
        assert!(text.contains("\"id\":\"hero\""));
        assert!(text.contains("look at @{hero}"));
        assert!(!text.contains("{{mention:"));
    }
    assert_eq!(spy.freeze_count(), 1);
}

#[tokio::test]
async fn frozen_context_is_reused_after_compaction() {
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "first answer".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "s1".to_owned(),
                text: "summary".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t2".to_owned(),
                text: "second answer".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let admission = Arc::new(CountingAdmission::default());
    let runtime = AgentRuntime::new(
        dependencies_with_admission(
            model.clone(),
            Vec::new(),
            Arc::new(MemorySessions::new()),
            admission.clone(),
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new(format!("first {}", "x".repeat(50_000))),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let compact = match runtime
        .apply(
            &session,
            AgentCommand::Compact {
                instructions: None,
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    {
        CommandOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected compact outcome"),
    };
    compact.start().unwrap();
    assert!(matches!(compact.completion().await, RunOutcome::Completed));
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("second"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    let last = requests.last().expect("second run request");
    let text = text_blocks(last).join("\n");
    assert!(text.contains("<project_data"));
    assert!(text.contains("\"id\":\"hero\""));
    assert_eq!(spy.freeze_count(), 2);
    assert_eq!(admission.count(), 0);
}

#[tokio::test]
async fn context_usage_uses_provider_prompt_tokens_and_the_effective_window() {
    let model = Arc::new(RecordingModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "t1".to_owned(),
            text: "hello".to_owned(),
        },
        providers::TextEvent::Usage(providers::TokenUsage::new(40_000, 1_000, 0, 0)),
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new())).expect("runtime");
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("hi"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let events = collect_events(&mut events).await;
    let usage = events
        .iter()
        .rev()
        .find_map(|event| match event {
            AgentEvent::Stats {
                context: Some(usage),
                ..
            } => Some(usage),
            _ => None,
        })
        .expect("context usage");
    assert_eq!(usage.context_window, 100_000);
    assert_eq!(usage.model_context_window, 100_000);
    assert_eq!(usage.session_context_limit, ContextLimit::Auto);
    assert_eq!(usage.input_budget, 95_904);
    assert_eq!(usage.compact_at, 85_904);
    assert!(usage.tokens >= 41_000, "tokens: {}", usage.tokens);
    assert!((usage.percent - usage.tokens as f64 / 100_000.0 * 100.0).abs() < 1e-9);
}

#[tokio::test]
async fn session_context_limit_persists_clamps_and_publishes_stats() {
    let model = Arc::new(RecordingModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "t1".to_owned(),
            text: "hello".to_owned(),
        },
        providers::TextEvent::Usage(providers::TokenUsage::new(20_000, 500, 0, 0)),
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new())).expect("runtime");
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("hi"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let _ = collect_events(&mut events).await;

    let outcome = runtime
        .apply(
            &session,
            AgentCommand::SetContextLimit {
                limit: ContextLimit::Custom(64_000),
            },
        )
        .await
        .unwrap();
    let CommandOutcome::SessionChanged(snapshot) = outcome else {
        panic!("expected session change");
    };
    assert_eq!(snapshot.session_context_limit, ContextLimit::Custom(64_000));
    let usage = snapshot.context_usage.expect("context usage");
    assert_eq!(usage.context_window, 64_000);
    assert_eq!(usage.model_context_window, 100_000);
    assert_eq!(usage.session_context_limit, ContextLimit::Custom(64_000));
    assert!(usage.tokens >= 20_500, "tokens: {}", usage.tokens);
    assert!((usage.percent - usage.tokens as f64 / 64_000.0 * 100.0).abs() < 1e-9);
    let delivery = tokio::time::timeout(Duration::from_secs(1), events.next())
        .await
        .expect("stats event")
        .expect("delivery");
    let SessionDelivery::Event {
        event: AgentEvent::Stats { context: Some(usage), .. },
        ..
    } = delivery
    else {
        panic!("expected stats event");
    };
    assert_eq!(usage.context_window, 64_000);

    let outcome = runtime
        .apply(
            &session,
            AgentCommand::SetContextLimit {
                limit: ContextLimit::Custom(2_000),
            },
        )
        .await
        .unwrap();
    let CommandOutcome::SessionChanged(snapshot) = outcome else {
        panic!("expected session change");
    };
    assert_eq!(snapshot.context_usage.unwrap().context_window, 8_000);

    let outcome = runtime
        .apply(
            &session,
            AgentCommand::SetContextLimit {
                limit: ContextLimit::Custom(200_000),
            },
        )
        .await
        .unwrap();
    let CommandOutcome::SessionChanged(snapshot) = outcome else {
        panic!("expected session change");
    };
    assert_eq!(snapshot.context_usage.unwrap().context_window, 100_000);

    let outcome = runtime
        .apply(
            &session,
            AgentCommand::SetContextLimit {
                limit: ContextLimit::Auto,
            },
        )
        .await
        .unwrap();
    let CommandOutcome::SessionChanged(snapshot) = outcome else {
        panic!("expected session change");
    };
    assert_eq!(snapshot.session_context_limit, ContextLimit::Auto);
    assert_eq!(snapshot.context_usage.unwrap().context_window, 100_000);
}

#[tokio::test]
async fn reply_diagnostics_are_persisted_with_raw_text() {
    let model = Arc::new(ScriptedModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "t1".to_owned(),
            text: "see @{hero/missing}".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let spy = Arc::new(ProjectContextSpy {
        annotations: Mutex::new(Some(json!([
            {"code": "project_model.unknown_reference", "message": "missing"}
        ]))),
        ..ProjectContextSpy::default()
    });
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(
        dependencies_with_sessions(model, Vec::new(), sessions.clone())
            .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("diagnose"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    assert_eq!(
        spy.diagnoses.lock().expect("diagnoses").clone(),
        vec!["see @{hero/missing}".to_owned()]
    );
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains("openflowReplyDiagnostics"));
    assert!(stored.contains("project_model.unknown_reference"));
    assert!(stored.contains("see @{hero/missing}"));
}

#[tokio::test]
async fn tool_details_are_persisted_and_visible_to_the_model() {
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "detailed".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies_with_sessions(
        model.clone(),
        vec![Arc::new(DetailedTool { fail: true })],
        sessions.clone(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("details"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    let text = text_blocks(requests.last().expect("post tool request")).join("\n");
    assert!(text.contains("详情"));
    assert!(text.contains("project_model.broken_ref"));
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains("\"details\""));
    assert!(stored.contains("project_model.broken_ref"));
    assert!(stored.contains("\"isError\":true"));
}

#[tokio::test]
async fn project_data_and_cheat_sheet_respect_byte_budgets() {
    let cards = (0..30)
        .map(|index| {
            json!({
                "id": format!("card-{index}"),
                "description": "x".repeat(200),
            })
        })
        .collect::<Vec<_>>();
    let frozen = FrozenProjectContext::new(
        "c".repeat(1_000),
        json!({"description": "汉".repeat(600)}),
        cards,
    );
    let model = Arc::new(RecordingModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "t1".to_owned(),
            text: "done".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen));
    let runtime =
        AgentRuntime::new(dependencies(model.clone(), Vec::new()).with_project_context(spy))
            .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("raw reference @{hero}"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    let request = requests.first().expect("request");
    let system = request.system.clone().unwrap_or_default();
    let cheat = system
        .split("<project_cheat_sheet>")
        .nth(1)
        .and_then(|text| text.split("</project_cheat_sheet>").next())
        .unwrap_or_default()
        .trim();
    assert!(cheat.len() <= 320);
    let text = text_blocks(request).join("\n");
    assert!(text.contains("raw reference @{hero}"));
    let overview = text
        .split("<overview>")
        .nth(1)
        .and_then(|value| value.split("</overview>").next())
        .expect("overview");
    let cards = text
        .split("<cards>")
        .nth(1)
        .and_then(|value| value.split("</cards>").next())
        .expect("cards");
    let parsed_cards: Vec<Value> = serde_json::from_str(cards).expect("cards json");
    assert!(parsed_cards.len() <= 20);
    let overview_size =
        serde_json::to_string(&serde_json::from_str::<Value>(overview).expect("overview json"))
            .map(|value| value.len())
            .unwrap_or(usize::MAX);
    let cards_size = serde_json::to_string(&Value::Array(parsed_cards))
        .map(|value| value.len())
        .unwrap_or(usize::MAX);
    assert!(overview_size + cards_size <= 2_000);
}

#[tokio::test]
async fn tool_context_carries_the_logical_turn_id() {
    let ids = Arc::new(Mutex::new(Vec::new()));
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "turn_id".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        vec![Arc::new(TurnIdTool { ids: ids.clone() })],
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("turn"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let user = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    assert_eq!(ids.lock().expect("ids").clone(), vec![Some(user)]);
}

#[tokio::test]
async fn cancellation_finishes_the_logical_turn_once() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(BlockingModel {
        started: started.clone(),
        release: release.clone(),
    });
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let runtime = AgentRuntime::new(
        dependencies(model.clone(), Vec::new()).with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("cancel me"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let user = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    runtime.stop(handle.id()).await.unwrap();
    release.notify_one();
    assert!(matches!(handle.completion().await, RunOutcome::Cancelled));
    assert_eq!(spy.finishes(), vec![user]);
}

#[tokio::test]
async fn failed_run_finishes_the_logical_turn_once() {
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let model = Arc::new(FailingModel);
    let runtime =
        AgentRuntime::new(dependencies(model, Vec::new()).with_project_context(spy.clone()))
            .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("fail"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Failed(_)));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let user = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    assert_eq!(spy.finishes(), vec![user]);
}

#[tokio::test]
async fn steering_starts_a_new_logical_turn() {
    let started = Arc::new(AtomicU64::new(0));
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "barrier".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let runtime = AgentRuntime::new(
        dependencies(
            model,
            vec![Arc::new(BarrierTool {
                started: started.clone(),
                release: release.clone(),
            })],
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if started.load(Ordering::SeqCst) == 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    match runtime
        .send(
            &session,
            UserMessage::new("steer"),
            RunOptions::queued(DeliveryMode::Steer),
        )
        .await
        .unwrap()
    {
        SendOutcome::Queued { .. } => {}
        _ => panic!("unexpected send outcome"),
    }
    release.notify_one();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let users = snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::User)
        .map(|message| message.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(users.len(), 2);
    assert_eq!(spy.finishes(), users);
}

#[tokio::test]
async fn resend_reuses_the_stored_frozen_context() {
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "first".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t2".to_owned(),
                text: "second".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let admission = Arc::new(CountingAdmission::default());
    let runtime = AgentRuntime::new(
        dependencies_with_admission(
            model.clone(),
            Vec::new(),
            Arc::new(MemorySessions::new()),
            admission.clone(),
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let message_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    let handle = match runtime
        .apply(
            &session,
            AgentCommand::Resend {
                message_id,
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    {
        CommandOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected resend outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    assert_eq!(spy.freeze_count(), 1);
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(text_blocks(request).join("\n").contains("<project_data"));
    }
    assert_eq!(spy.finishes().len(), 2);
    assert_eq!(admission.count(), 0);
}

#[tokio::test]
async fn rewind_truncates_later_turns_and_sends_the_edited_message() {
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "first reply".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t2".to_owned(),
                text: "second reply".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t3".to_owned(),
                text: "rewound reply".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let runtime =
        AgentRuntime::new(dependencies(model.clone(), Vec::new()).with_project_context(spy.clone()))
            .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    for content in ["first", "second"] {
        let handle = match runtime
            .send(
                &session,
                UserMessage::new(content),
                RunOptions::new(selection()),
            )
            .await
            .unwrap()
        {
            SendOutcome::Prepared(handle) => handle,
            _ => panic!("unexpected send outcome"),
        };
        handle.start().unwrap();
        assert!(matches!(handle.completion().await, RunOutcome::Completed));
    }
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let second_id = snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::User)
        .map(|message| message.id.clone())
        .nth(1)
        .expect("second user message");
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let listener = tokio::spawn(async move {
        let mut collected = Vec::new();
        while let Some(delivery) = events.next().await {
            if let SessionDelivery::Event { event, .. } = delivery {
                let done = matches!(event, AgentEvent::Done { .. });
                collected.push(event);
                if done {
                    break;
                }
            }
        }
        collected
    });
    let handle = match runtime
        .apply(
            &session,
            AgentCommand::Rewind {
                message_id: second_id.clone(),
                message: UserMessage::new("edited"),
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    {
        CommandOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected rewind outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let events = listener.await.unwrap();
    let rewound = events
        .iter()
        .position(|event| matches!(event, AgentEvent::Rewound { .. }))
        .expect("rewound event");
    let user = events
        .iter()
        .position(
            |event| matches!(event, AgentEvent::UserMessage(message) if message.content == "edited"),
        )
        .expect("edited user message event");
    assert!(rewound < user);
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let texts: Vec<_> = snapshot
        .messages
        .iter()
        .map(|message| (message.role.clone(), message.content.as_str()))
        .collect();
    assert_eq!(
        texts,
        vec![
            (SessionMessageRole::User, "first"),
            (SessionMessageRole::Assistant, "first reply"),
            (SessionMessageRole::User, "edited"),
            (SessionMessageRole::Assistant, "rewound reply"),
        ]
    );
    assert_eq!(spy.freeze_count(), 3);
    let requests = model.requests();
    let last = text_blocks(requests.last().expect("rewind request")).join("\n");
    assert!(last.contains("edited"));
    assert!(!last.contains("second"));
    let stale = runtime
        .apply(
            &session,
            AgentCommand::Rewind {
                message_id: second_id,
                message: UserMessage::new("stale"),
                options: RunOptions::new(selection()),
            },
        )
        .await;
    assert!(matches!(
        stale,
        Err(AgentError::InvalidCommand(reason)) if reason == "message"
    ));
}

#[tokio::test]
async fn rewind_keeps_the_branch_when_the_replacement_attachment_fails() {
    let model = Arc::new(RecordingModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "t1".to_owned(),
            text: "first reply".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let runtime = AgentRuntime::new(
        AgentDependencies::new(
            model,
            Arc::new(UnusedModelResolver),
            Arc::new(MemorySessions::new()),
            Arc::new(FailingAttachments),
            Arc::new(ApprovingQuestions),
            Arc::new(EmptySkills),
            Arc::new(EmptyTeams),
            Arc::new(UnusedRemoteTeams),
            Arc::new(AcceptingAdmission),
            Arc::new(MemoryAutomations),
            Arc::new(FakeClock),
            Arc::new(FixedTools { tools: Vec::new() }),
        )
        .with_environment(HostEnvironment {
            platform: "test".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        }),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let message_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    let handle = match runtime
        .apply(
            &session,
            AgentCommand::Rewind {
                message_id,
                message: UserMessage::new("edited").with_attachments(vec![Attachment::new(
                    "photo.png",
                    "imports/photo.png",
                    "image/png",
                )]),
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    {
        CommandOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected rewind outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(
        handle.completion().await,
        RunOutcome::Failed(AgentError::AttachmentReadFailed)
    ));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let texts: Vec<_> = snapshot
        .messages
        .iter()
        .map(|message| (message.role.clone(), message.content.as_str()))
        .collect();
    assert_eq!(
        texts,
        vec![
            (SessionMessageRole::User, "first"),
            (SessionMessageRole::Assistant, "first reply"),
        ]
    );
}

#[tokio::test]
async fn turn_limit_returns_limited_turn_limit_reached_and_publishes_error_event() {
    struct YieldingCountingTool {
        calls: Arc<AtomicU64>,
    }

    impl Tool for YieldingCountingTool {
        fn definition(&self) -> ToolDefinition {
            ToolDefinition::new(
                "echo",
                "Echo text",
                json!({
                    "type": "object",
                    "properties": {"text": {"type": "string"}},
                    "required": ["text"],
                    "additionalProperties": false
                }),
            )
        }

        fn execute(
            &self,
            call: ToolInvocation,
            _context: ToolContext,
        ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
            let calls = self.calls.clone();
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                tokio::task::yield_now().await;
                Ok(ToolOutput::text(
                    call.arguments
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("ok")
                        .to_owned(),
                ))
            })
        }
    }

    let calls = Arc::new(AtomicU64::new(0));
    let turns = (0..64)
        .map(|index| {
            vec![
                providers::TextEvent::ToolCallStarted {
                    block_id: format!("block-call-{index}"),
                    call_id: format!("call-{index}"),
                    name: "echo".to_owned(),
                },
                providers::TextEvent::ToolCallFinished {
                    block_id: format!("block-call-{index}"),
                    call_id: format!("call-{index}"),
                    arguments: json!({"text": format!("step-{index}")}),
                },
                providers::TextEvent::Finished {
                    reason: providers::FinishReason::ToolCalls,
                },
            ]
        })
        .collect::<Vec<_>>();
    let model = Arc::new(ScriptedModel::new(turns));
    let runtime = AgentRuntime::new(dependencies(
        model,
        vec![Arc::new(YieldingCountingTool {
            calls: calls.clone(),
        })],
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("keep working"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    let collector = tokio::spawn(async move {
        let mut collected = Vec::new();
        while let Some(delivery) = events.next().await {
            if let SessionDelivery::Event { event, .. } = delivery {
                let done = matches!(event, AgentEvent::Done { .. });
                collected.push(event);
                if done {
                    break;
                }
            }
        }
        collected
    });
    handle.start().unwrap();
    let outcome = handle.completion().await;
    let received = collector.await.unwrap();
    assert_eq!(outcome, RunOutcome::Limited(AgentError::TurnLimitReached));
    assert_eq!(calls.load(Ordering::SeqCst), 64);

    let mut saw_turn_limit_error = false;
    let mut saw_done_limited = false;
    for event in received {
        match event {
            AgentEvent::Error { error }
                if error.code().as_str() == "agent.turn_limit_reached" =>
            {
                saw_turn_limit_error = true;
            }
            AgentEvent::Done {
                outcome: RunOutcome::Limited(AgentError::TurnLimitReached),
                ..
            } => {
                saw_done_limited = true;
            }
            _ => {}
        }
    }
    assert!(saw_turn_limit_error);
    assert!(saw_done_limited);

    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(
        snapshot.terminal,
        Some(RunOutcome::Limited(AgentError::TurnLimitReached))
    );
}


struct RecordingToolProvider {
    tools: Vec<Arc<dyn Tool>>,
    requests: Arc<Mutex<Vec<ToolRequest>>>,
}

impl ToolProvider for RecordingToolProvider {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        self.requests.lock().expect("requests").push(request);
        let tools = self.tools.clone();
        Box::pin(async move { Ok(tools) })
    }
}

struct ReadOnlyEchoTool;

impl Tool for ReadOnlyEchoTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "read_echo",
            "Echo text",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
        .with_access(ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Ok(ToolOutput::text("read ok")) })
    }
}

fn dependencies_with_tools(
    model: Arc<dyn ModelStream>,
    sessions: Arc<MemorySessions>,
    tools: Vec<Arc<dyn Tool>>,
    requests: Arc<Mutex<Vec<ToolRequest>>>,
) -> AgentDependencies {
    AgentDependencies::new(
        model,
        Arc::new(UnusedModelResolver),
        sessions,
        Arc::new(MemoryAttachments),
        Arc::new(ApprovingQuestions),
        Arc::new(EmptySkills),
        Arc::new(EmptyTeams),
        Arc::new(UnusedRemoteTeams),
        Arc::new(AcceptingAdmission),
        Arc::new(MemoryAutomations),
        Arc::new(FakeClock),
        Arc::new(RecordingToolProvider { tools, requests }),
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    })
}

#[tokio::test]
async fn prompt_help_session_file_materializes_on_first_message_and_rejects_existing_files() {
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(RecordingModel::new(vec![vec![providers::TextEvent::TextDelta {
        block_id: "t1".to_owned(),
        text: "done".to_owned(),
    }, providers::TextEvent::Finished {
        reason: providers::FinishReason::Stop,
    }]]));
    let runtime = AgentRuntime::new(dependencies_with_sessions(
        model,
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let file = SessionFile::prompt_help("shot02").expect("prompt help file");
    let session = runtime
        .create_session_with_file(workspace(), file.clone())
        .await
        .expect("named draft session");
    assert_eq!(session.file(), &file);
    let same = runtime
        .create_session_with_file(workspace(), file.clone())
        .await
        .expect("same open draft");
    assert_eq!(same, session);
    assert!(runtime.list_sessions(&workspace()).await.unwrap().is_empty());

    let SendOutcome::Prepared(run) = runtime
        .send_with_context(
            &session,
            UserMessage::new("improve the prompt"),
            RunOptions::new(selection()),
            Some(
                FrozenProjectContext::new(String::new(), Value::Null, Vec::new())
                    .with_prompt_help_context("<prompt_help_context>first</prompt_help_context>"),
            ),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));
    let files = sessions.files.lock().expect("sessions");
    assert!(files.contains_key(&(
        workspace().as_str().to_owned(),
        file.as_str().to_owned()
    )));
    drop(files);
    let listed = runtime.list_sessions(&workspace()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file, file);
    let (before_decisions, _) = runtime.subscribe(&session).await.unwrap();
    assert!(before_decisions.prompt_decisions.is_empty());

    let duplicate = runtime.create_session_with_file(workspace(), file).await;
    assert!(matches!(duplicate, Err(AgentError::SessionWriteConflict)));

    let snapshot = runtime
        .apply(
            &session,
            AgentCommand::PromptDecision {
                call_id: "call-1".to_owned(),
                node: "shot02".to_owned(),
                decision: PromptDecision::Accepted,
            },
        )
        .await
        .unwrap();
    let CommandOutcome::SessionChanged(_) = snapshot else {
        panic!("prompt decision changes the session");
    };
    let (reloaded, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(reloaded.prompt_decisions.len(), 1);
    assert_eq!(reloaded.prompt_decisions[0].call_id, "call-1");
    assert_eq!(reloaded.prompt_decisions[0].decision, PromptDecision::Accepted);
    runtime.close_session(&session).await.unwrap();
}

#[tokio::test]
async fn prompt_help_turns_use_restricted_scope_and_current_turn_context_only() {
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "first answer".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t2".to_owned(),
                text: "second answer".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies_with_tools(
        model.clone(),
        sessions.clone(),
        vec![Arc::new(ReadOnlyEchoTool)],
        requests.clone(),
    ))
    .unwrap();
    let file = SessionFile::prompt_help("shot02").unwrap();
    let session = runtime
        .create_session_with_file(workspace(), file)
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send_with_context(
            &session,
            UserMessage::new("first turn"),
            RunOptions::new(selection()),
            Some(
                FrozenProjectContext::new(String::new(), Value::Null, Vec::new())
                    .with_prompt_help_context("<prompt_help_context>FIRST_PACK</prompt_help_context>"),
            ),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));

    let SendOutcome::Prepared(run) = runtime
        .send_with_context(
            &session,
            UserMessage::new("second turn"),
            RunOptions::new(selection()),
            Some(
                FrozenProjectContext::new(String::new(), Value::Null, Vec::new())
                    .with_prompt_help_context("<prompt_help_context>SECOND_PACK</prompt_help_context>"),
            ),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));
    let recorded_requests = requests.lock().expect("requests");
    assert_eq!(recorded_requests.len(), 2);
    assert!(recorded_requests.iter().all(|request| request.scope == ToolScope::PromptHelp));
    assert_eq!(recorded_requests[0].session.as_ref(), Some(session.file()));

    let model_requests = model.requests();
    assert_eq!(model_requests.len(), 2);
    let first = text_blocks(&model_requests[0]).join("\n");
    assert!(first.contains("FIRST_PACK"));
    assert!(!first.contains("SECOND_PACK"));
    let first_system = model_requests[0].system.clone().unwrap_or_default();
    assert!(first_system.contains("Never call write or edit"));
    assert!(
        model_requests[0]
            .tools
            .iter()
            .any(|tool| tool.name.as_str() == "read_echo")
    );
    let second = text_blocks(&model_requests[1]).join("\n");
    assert!(second.contains("SECOND_PACK"));
    assert!(!second.contains("FIRST_PACK"));
    runtime.close_session(&session).await.unwrap();
}

#[tokio::test]
async fn prompt_help_runtime_rejects_offered_mutating_tools() {
    let model = Arc::new(ScriptedModel::new(Vec::new()));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies_with_tools(
        model,
        Arc::new(MemorySessions::new()),
        vec![Arc::new(CountingTool {
            calls: Arc::new(AtomicU64::new(0)),
        })],
        requests,
    ))
    .unwrap();
    let session = runtime
        .create_session_with_file(workspace(), SessionFile::prompt_help("shot02").unwrap())
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("write"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    run.start().unwrap();
    assert!(matches!(
        run.completion().await,
        RunOutcome::Failed(AgentError::ToolFailed)
    ));
}

#[tokio::test]
async fn prompt_help_sessions_reject_queueing_while_a_run_is_active() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(BlockingModel {
        started: started.clone(),
        release: release.clone(),
    });
    let runtime = AgentRuntime::new(dependencies(model, Vec::new())).unwrap();
    let session = runtime
        .create_session_with_file(workspace(), SessionFile::prompt_help("shot02").unwrap())
        .await
        .unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    run.start().unwrap();
    started.notified().await;
    let queued = runtime
        .send(
            &session,
            UserMessage::new("second"),
            RunOptions::queued(DeliveryMode::Steer),
        )
        .await;
    assert!(matches!(queued, Err(AgentError::RunActive)));
    release.notify_one();
    assert!(matches!(run.completion().await, RunOutcome::Completed));
}

#[derive(Clone)]
enum BeforeTurnBehavior {
    Continue,
    Rewrite { text: String, plugin: PluginRef },
    Reject(AgentError),
    Block {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        outcome: TurnOutcome,
    },
    WatchCancel {
        started: Arc<tokio::sync::Notify>,
        observed: Arc<AtomicBool>,
    },
}

enum AfterAssistantBehavior {
    Immediate(Vec<ContributedContext>),
    BlockUntilRelease {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        contexts: Vec<ContributedContext>,
    },
    ObserveCancel {
        observed: Arc<AtomicBool>,
    },
}

#[derive(Default)]
struct TestExtensions {
    before_turn_inputs: Mutex<Vec<TurnInput>>,
    before_turn_behaviors: Mutex<VecDeque<BeforeTurnBehavior>>,
    after_assistant_replies: Mutex<Vec<AssistantReply>>,
    after_assistant_behaviors: Mutex<VecDeque<AfterAssistantBehavior>>,
}

impl TestExtensions {
    fn push_before_turn(&self, behavior: BeforeTurnBehavior) {
        self.before_turn_behaviors
            .lock()
            .expect("before_turn behaviors")
            .push_back(behavior);
    }

    fn push_after_assistant(&self, behavior: AfterAssistantBehavior) {
        self.after_assistant_behaviors
            .lock()
            .expect("after_assistant behaviors")
            .push_back(behavior);
    }
}

impl AgentExtensions for TestExtensions {
    fn before_turn<'a>(
        &'a self,
        input: TurnInput,
        cancel: types::CancellationToken,
    ) -> BoxFuture<'a, Result<TurnOutcome, AgentError>> {
        let received = input.text.clone();
        self.before_turn_inputs
            .lock()
            .expect("before_turn inputs")
            .push(input);
        let behavior = self
            .before_turn_behaviors
            .lock()
            .expect("before_turn behaviors")
            .pop_front()
            .unwrap_or(BeforeTurnBehavior::Continue);
        Box::pin(async move {
            match behavior {
                BeforeTurnBehavior::Continue => Ok(TurnOutcome::Continue),
                BeforeTurnBehavior::Rewrite { text, plugin } => {
                    Ok(TurnOutcome::Rewritten {
                        text,
                        rewrites: vec![PluginRewrite {
                            plugin,
                            original: received,
                        }],
                    })
                }
                BeforeTurnBehavior::Reject(error) => Err(error),
                BeforeTurnBehavior::Block {
                    started,
                    release,
                    outcome,
                } => {
                    started.notify_one();
                    release.notified().await;
                    Ok(outcome)
                }
                BeforeTurnBehavior::WatchCancel { started, observed } => {
                    let watch = cancel.clone();
                    tokio::spawn(async move {
                        watch.cancelled().await;
                        observed.store(true, Ordering::SeqCst);
                    });
                    started.notify_one();
                    tokio::select! {
                        _ = cancel.cancelled() => Err(AgentError::Cancelled),
                        result = futures::future::pending::<Result<TurnOutcome, AgentError>>() => result,
                    }
                }
            }
        })
    }

    fn after_assistant<'a>(
        &'a self,
        reply: AssistantReply,
        cancel: types::CancellationToken,
    ) -> BoxFuture<'a, Vec<ContributedContext>> {
        self.after_assistant_replies
            .lock()
            .expect("after_assistant replies")
            .push(reply);
        let behavior = self
            .after_assistant_behaviors
            .lock()
            .expect("after_assistant behaviors")
            .pop_front()
            .unwrap_or(AfterAssistantBehavior::Immediate(Vec::new()));
        Box::pin(async move {
            match behavior {
                AfterAssistantBehavior::Immediate(contexts) => contexts,
                AfterAssistantBehavior::BlockUntilRelease {
                    started,
                    release,
                    contexts,
                } => {
                    started.notify_one();
                    release.notified().await;
                    contexts
                }
                AfterAssistantBehavior::ObserveCancel { observed } => {
                    cancel.cancelled().await;
                    observed.store(true, Ordering::SeqCst);
                    Vec::new()
                }
            }
        })
    }
}

fn plugin(id: &str, name: &str) -> PluginRef {
    PluginRef {
        id: id.to_owned(),
        name: name.to_owned(),
        version: "1.0.0".to_owned(),
        package_digest: "digest".to_owned(),
    }
}

fn reply_events(block_id: &str, text: &str) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::TextDelta {
            block_id: block_id.to_owned(),
            text: text.to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]
}

fn test_dependencies(
    model: Arc<dyn ModelStream>,
    tools: Vec<Arc<dyn Tool>>,
    sessions: Arc<MemorySessions>,
    extensions: &Arc<TestExtensions>,
) -> AgentDependencies {
    dependencies_with_sessions(model, tools, sessions).with_extensions(extensions.clone())
}

async fn start_send(runtime: &AgentRuntime, session: &SessionHandle, content: &str) -> RunHandle {
    let SendOutcome::Prepared(handle) = runtime
        .send(
            session,
            UserMessage::new(content),
            RunOptions::new(selection()),
        )
        .await
        .expect("send")
    else {
        panic!("unexpected send outcome");
    };
    handle.start().expect("start run");
    handle
}

async fn wait_for_after_assistant(extensions: &Arc<TestExtensions>, count: usize) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if extensions
                .after_assistant_replies
                .lock()
                .expect("after_assistant replies")
                .len()
                >= count
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("after_assistant did not run");
}

async fn wait_for_plugin_contexts(
    runtime: &AgentRuntime,
    session: &SessionHandle,
    count: usize,
) -> SessionSnapshot {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let snapshot = runtime.subscribe(session).await.expect("snapshot").0;
            if snapshot
                .messages
                .iter()
                .filter(|message| message.role == SessionMessageRole::PluginContext)
                .count()
                >= count
            {
                break snapshot;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("plugin context did not persist")
}

async fn wait_for_flag(flag: &Arc<AtomicBool>) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if flag.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("flag was not set");
}

fn message_texts(message: &providers::Message) -> Vec<&str> {
    message
        .blocks
        .iter()
        .filter_map(|block| match block {
            providers::MessageBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn before_turn_continue_receives_input_and_keeps_message() {
    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(RecordingModel::new(vec![reply_events("t1", "reply")]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        sessions.clone(),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "hello").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let inputs = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs");
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].session_id, session.session_id().as_str());
    assert_eq!(inputs[0].scope, ToolScope::Main);
    assert_eq!(inputs[0].source, RunSource::User);
    assert_eq!(inputs[0].delivery, DeliveryKind::Immediate);
    assert_eq!(inputs[0].text, "hello");
    assert_eq!(inputs[0].attachment_count, 0);
    drop(inputs);
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert_eq!(snapshot.messages[0].role, SessionMessageRole::User);
    assert_eq!(snapshot.messages[0].content, "hello");
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(!stored.contains("pluginRewrites"));
}

#[tokio::test]
async fn before_turn_rewrite_updates_frozen_context_session_and_view() {
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_before_turn(BeforeTurnBehavior::Rewrite {
        text: "rewritten".to_owned(),
        plugin: plugin("p1", "Plugin One"),
    });
    let model = Arc::new(RecordingModel::new(vec![reply_events("t1", "reply")]));
    let sessions = Arc::new(MemorySessions::new());
    let spy = Arc::new(ProjectContextSpy::with_frozen(frozen_context()));
    let runtime = AgentRuntime::new(
        test_dependencies(model.clone(), Vec::new(), sessions.clone(), &extensions)
            .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = start_send(&runtime, &session, "hello").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let events = collect_events(&mut events).await;
    let view = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::UserMessage(view) => Some(view),
            _ => None,
        })
        .expect("user message event");
    assert_eq!(view.content, "rewritten");
    assert_eq!(
        view.rewritten_by,
        vec![RewriteInfo {
            plugin_name: "Plugin One".to_owned(),
        }]
    );
    assert_eq!(view.original.as_deref(), Some("hello"));
    let freezes = spy.freezes.lock().expect("freezes");
    assert_eq!(freezes.len(), 1);
    assert_eq!(freezes[0].content, "rewritten");
    drop(freezes);
    let requests = model.requests();
    let text = text_blocks(requests.last().expect("request")).join("\n");
    assert!(text.contains("rewritten"));
    assert!(!text.contains("hello"));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let user = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message");
    assert_eq!(user.content, "rewritten");
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains("pluginRewrites"));
    assert!(stored.contains("\"original\":\"hello\""));
    assert!(stored.contains("Plugin One"));
}

#[tokio::test]
async fn before_turn_rewrite_applies_to_queued_item_and_frozen_context() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(BlockingModel {
        started: started.clone(),
        release: release.clone(),
    });
    let extensions = Arc::new(TestExtensions::default());
    let spy = Arc::new(ProjectContextSpy::default());
    let runtime = AgentRuntime::new(
        test_dependencies(
            model,
            Vec::new(),
            Arc::new(MemorySessions::new()),
            &extensions,
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(first) = runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    first.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    extensions.push_before_turn(BeforeTurnBehavior::Rewrite {
        text: "queued rewritten".to_owned(),
        plugin: plugin("p1", "Plugin One"),
    });
    let queued = runtime
        .send(
            &session,
            UserMessage::new("queued original"),
            RunOptions::queued(DeliveryMode::FollowUp),
        )
        .await
        .unwrap();
    let SendOutcome::Queued { run_id, .. } = queued else {
        panic!("unexpected queued outcome");
    };
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert_eq!(snapshot.queue.follow_up.len(), 1);
    assert_eq!(snapshot.queue.follow_up[0].content, "queued rewritten");
    let inputs = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs");
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[1].text, "queued original");
    assert_eq!(inputs[1].delivery, DeliveryKind::FollowUp);
    drop(inputs);
    let freezes = spy.freezes.lock().expect("freezes");
    assert_eq!(freezes.len(), 2);
    assert_eq!(freezes[0].content, "first");
    assert_eq!(freezes[1].content, "queued rewritten");
    drop(freezes);
    runtime.stop(&run_id).await.unwrap();
    release.notify_one();
    assert!(matches!(first.completion().await, RunOutcome::Cancelled));
}

#[tokio::test]
async fn before_turn_reject_leaves_no_accepted_or_session_write() {
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_before_turn(BeforeTurnBehavior::Reject(AgentError::PluginRejected {
        plugin_id: "p1".to_owned(),
        plugin_name: "Plugin One".to_owned(),
        reason: "blocked by policy".to_owned(),
    }));
    let model = Arc::new(ScriptedModel::new(Vec::new()));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        sessions.clone(),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let result = runtime
        .send(
            &session,
            UserMessage::new("blocked"),
            RunOptions::new(selection()),
        )
        .await;
    assert!(matches!(
        result,
        Err(AgentError::PluginRejected {
            ref plugin_id,
            ref plugin_name,
            ref reason,
        }) if plugin_id == "p1" && plugin_name == "Plugin One" && reason == "blocked by policy"
    ));
    assert!(sessions.files.lock().expect("sessions").is_empty());
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert!(snapshot.messages.is_empty());
    let next = tokio::time::timeout(Duration::from_millis(50), events.next()).await;
    assert!(next.is_err());
}

#[tokio::test]
async fn run_state_change_during_before_turn_selects_queue_or_prepare() {
    let extensions = Arc::new(TestExtensions::default());
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    extensions.push_before_turn(BeforeTurnBehavior::Block {
        started: started.clone(),
        release: release.clone(),
        outcome: TurnOutcome::Continue,
    });
    let model = Arc::new(RecordingModel::new(vec![
        reply_events("t1", "second reply"),
        reply_events("t2", "queued reply"),
    ]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let first_runtime = runtime.clone();
    let first_session = session.clone();
    let first_task = tokio::spawn(async move {
        first_runtime
            .send(
                &first_session,
                UserMessage::new("first"),
                RunOptions {
                    delivery: Some(DeliveryMode::FollowUp),
                    selection: Some(selection()),
                },
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    let second = runtime
        .send(
            &session,
            UserMessage::new("second"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap();
    let SendOutcome::Prepared(second_handle) = second else {
        panic!("unexpected send outcome");
    };
    release.notify_one();
    match first_task.await.unwrap().unwrap() {
        SendOutcome::Queued { .. } => {}
        _ => panic!("expected first send to be queued"),
    }
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert_eq!(snapshot.queue.follow_up.len(), 1);
    assert_eq!(snapshot.queue.follow_up[0].content, "first");
    second_handle.start().unwrap();
    assert!(matches!(
        second_handle.completion().await,
        RunOutcome::Completed
    ));

    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(BlockingModel {
        started: started.clone(),
        release: release.clone(),
    });
    let extensions = Arc::new(TestExtensions::default());
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(first) = runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    first.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    let g_started = Arc::new(tokio::sync::Notify::new());
    let g_release = Arc::new(tokio::sync::Notify::new());
    extensions.push_before_turn(BeforeTurnBehavior::Block {
        started: g_started.clone(),
        release: g_release.clone(),
        outcome: TurnOutcome::Continue,
    });
    let second_runtime = runtime.clone();
    let second_session = session.clone();
    let second_task = tokio::spawn(async move {
        second_runtime
            .send(
                &second_session,
                UserMessage::new("second"),
                RunOptions {
                    delivery: Some(DeliveryMode::Steer),
                    selection: Some(selection()),
                },
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(1), g_started.notified())
        .await
        .unwrap();
    let run_id = first.id().clone();
    runtime.stop(&run_id).await.unwrap();
    release.notify_one();
    assert!(matches!(first.completion().await, RunOutcome::Cancelled));
    g_release.notify_one();
    let second = second_task.await.unwrap().unwrap();
    let SendOutcome::Prepared(second_handle) = second else {
        panic!("expected prepared run after active run ended");
    };
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert!(snapshot.queue.steering.is_empty());
    assert!(snapshot.queue.follow_up.is_empty());
    drop(second_handle);
}

#[tokio::test]
async fn dropping_send_future_cancels_before_turn_without_writes() {
    let extensions = Arc::new(TestExtensions::default());
    let started = Arc::new(tokio::sync::Notify::new());
    let observed = Arc::new(AtomicBool::new(false));
    extensions.push_before_turn(BeforeTurnBehavior::WatchCancel {
        started: started.clone(),
        observed: observed.clone(),
    });
    let model = Arc::new(ScriptedModel::new(Vec::new()));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        sessions.clone(),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let mut send = Box::pin(runtime.send(
        &session,
        UserMessage::new("cancel me"),
        RunOptions::new(selection()),
    ));
    tokio::select! {
        biased;
        _ = started.notified() => {}
        _ = send.as_mut() => panic!("send completed unexpectedly"),
    }
    drop(send);
    wait_for_flag(&observed).await;
    assert!(sessions.files.lock().expect("sessions").is_empty());
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert!(snapshot.messages.is_empty());
}

#[tokio::test]
async fn before_turn_runs_for_rewind_and_not_for_resend() {
    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(RecordingModel::new(vec![
        reply_events("t1", "first reply"),
        reply_events("t2", "rewound reply"),
        reply_events("t3", "resent reply"),
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(test_dependencies(
        model.clone(),
        Vec::new(),
        sessions.clone(),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "first").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let first_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("first user message")
        .id
        .clone();
    extensions.push_before_turn(BeforeTurnBehavior::Rewrite {
        text: "rewind rewritten".to_owned(),
        plugin: plugin("p1", "Plugin One"),
    });
    let CommandOutcome::Prepared(rewind) = runtime
        .apply(
            &session,
            AgentCommand::Rewind {
                message_id: first_id,
                message: UserMessage::new("edited"),
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    else {
        panic!("unexpected rewind outcome");
    };
    let inputs = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs");
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[1].text, "edited");
    assert_eq!(inputs[1].delivery, DeliveryKind::Immediate);
    drop(inputs);
    rewind.start().unwrap();
    assert!(matches!(rewind.completion().await, RunOutcome::Completed));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let rewound_user = snapshot
        .messages
        .iter()
        .rev()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("rewound user message");
    assert_eq!(rewound_user.content, "rewind rewritten");
    let rewound_id = rewound_user.id.clone();
    let before_resend = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs")
        .len();
    let CommandOutcome::Prepared(resend) = runtime
        .apply(
            &session,
            AgentCommand::Resend {
                message_id: rewound_id,
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    else {
        panic!("unexpected resend outcome");
    };
    let after_resend = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs")
        .len();
    assert_eq!(after_resend, before_resend);
    resend.start().unwrap();
    assert!(matches!(resend.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    let text = text_blocks(requests.last().expect("resend request")).join("\n");
    assert!(text.contains("rewind rewritten"));
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains("\"original\":\"edited\""));
}

#[tokio::test]
async fn before_turn_runs_for_edit_queued_text() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(BlockingModel {
        started: started.clone(),
        release: release.clone(),
    });
    let extensions = Arc::new(TestExtensions::default());
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(first) = runtime
        .send(
            &session,
            UserMessage::new("first"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    first.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    let SendOutcome::Queued {
        run_id,
        message_id,
        queue_revision,
    } = runtime
        .send(
            &session,
            UserMessage::new("queued"),
            RunOptions::queued(DeliveryMode::Steer),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected queued outcome");
    };
    extensions.push_before_turn(BeforeTurnBehavior::Rewrite {
        text: "edited rewritten".to_owned(),
        plugin: plugin("p1", "Plugin One"),
    });
    let edited = runtime
        .edit_queued(
            &session,
            QueueCommand::Edit {
                run_id,
                message_id,
                revision: queue_revision,
                content: "edited".to_owned(),
            },
        )
        .await
        .unwrap();
    assert_eq!(edited.message.unwrap().content, "edited rewritten");
    assert_eq!(edited.queue.steering[0].content, "edited rewritten");
    let inputs = extensions
        .before_turn_inputs
        .lock()
        .expect("before_turn inputs");
    assert_eq!(inputs.len(), 3);
    assert_eq!(inputs[2].text, "edited");
    assert_eq!(inputs[2].delivery, DeliveryKind::Steer);
    assert_eq!(inputs[2].attachment_count, 0);
    drop(inputs);
    runtime.stop(first.id()).await.unwrap();
    release.notify_one();
    assert!(matches!(first.completion().await, RunOutcome::Cancelled));
}

#[tokio::test]
async fn after_assistant_fires_once_for_multi_turn_run_without_project_context() {
    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::TextDelta {
                block_id: "t1".to_owned(),
                text: "working".to_owned(),
            },
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({"text": "hi"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::ThinkingDelta {
                block_id: "think".to_owned(),
                text: "hidden reasoning".to_owned(),
            },
            providers::TextEvent::TextDelta {
                block_id: "t2".to_owned(),
                text: "final answer".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        vec![Arc::new(CountingTool {
            calls: Arc::new(AtomicU64::new(0)),
        })],
        sessions,
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "question").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    wait_for_after_assistant(&extensions, 1).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let replies = extensions
        .after_assistant_replies
        .lock()
        .expect("after_assistant replies");
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].session_id, session.session_id().as_str());
    assert_eq!(replies[0].scope, ToolScope::Main);
    assert_eq!(replies[0].source, RunSource::User);
    assert_eq!(replies[0].outcome, ReplyOutcome::Completed);
    assert_eq!(replies[0].text, "final answer");
    assert_eq!(replies[0].tool_names, vec!["echo".to_owned()]);
}

#[tokio::test]
async fn after_assistant_skips_runs_without_assistant_text() {
    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(ScriptedModel::new(vec![vec![
        providers::TextEvent::ThinkingDelta {
            block_id: "think".to_owned(),
            text: "hidden reasoning".to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "question").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        extensions
            .after_assistant_replies
            .lock()
            .expect("after_assistant replies")
            .is_empty()
    );
}

#[tokio::test]
async fn after_assistant_skips_cancelled_compact_limited_and_unknown_runs() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let extensions = Arc::new(TestExtensions::default());
    let runtime = AgentRuntime::new(test_dependencies(
        Arc::new(BlockingModel {
            started: started.clone(),
            release: release.clone(),
        }),
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(cancelled) = runtime
        .send(
            &session,
            UserMessage::new("cancel"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    cancelled.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    let run_id = cancelled.id().clone();
    runtime.stop(&run_id).await.unwrap();
    release.notify_one();
    assert!(matches!(
        cancelled.completion().await,
        RunOutcome::Cancelled
    ));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        extensions
            .after_assistant_replies
            .lock()
            .expect("after_assistant replies")
            .is_empty()
    );

    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(RecordingModel::new(vec![
        reply_events("t1", "hello"),
        reply_events("t2", "summary"),
    ]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let long_message = format!("first {}", "x".repeat(50_000));
    let handle = start_send(&runtime, &session, &long_message).await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    wait_for_after_assistant(&extensions, 1).await;
    let CommandOutcome::Prepared(compact) = runtime
        .apply(
            &session,
            AgentCommand::Compact {
                instructions: None,
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    else {
        panic!("unexpected compact outcome");
    };
    compact.start().unwrap();
    assert!(matches!(compact.completion().await, RunOutcome::Completed));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        extensions
            .after_assistant_replies
            .lock()
            .expect("after_assistant replies")
            .len(),
        1
    );

    struct FailingTool;
    impl Tool for FailingTool {
        fn definition(&self) -> ToolDefinition {
            ToolDefinition::new(
                "failing",
                "Fail",
                json!({"type": "object", "properties": {}, "additionalProperties": false}),
            )
        }
        fn execute(
            &self,
            _call: ToolInvocation,
            _context: ToolContext,
        ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
            Box::pin(async { Ok(ToolOutput::failure("boom")) })
        }
    }
    let limited_turns = (0..3)
        .map(|index| {
            vec![
                providers::TextEvent::TextDelta {
                    block_id: format!("text-{index}"),
                    text: "attempt".to_owned(),
                },
                providers::TextEvent::ToolCallStarted {
                    block_id: format!("call-block-{index}"),
                    call_id: format!("call-{index}"),
                    name: "failing".to_owned(),
                },
                providers::TextEvent::ToolCallFinished {
                    block_id: format!("call-block-{index}"),
                    call_id: format!("call-{index}"),
                    arguments: json!({}),
                },
                providers::TextEvent::Finished {
                    reason: providers::FinishReason::ToolCalls,
                },
            ]
        })
        .collect::<Vec<_>>();
    let extensions = Arc::new(TestExtensions::default());
    let runtime = AgentRuntime::new(test_dependencies(
        Arc::new(ScriptedModel::new(limited_turns)),
        vec![Arc::new(FailingTool)],
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "limited").await;
    assert!(matches!(
        handle.completion().await,
        RunOutcome::Limited(AgentError::ToolLoopDetected)
    ));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        extensions
            .after_assistant_replies
            .lock()
            .expect("after_assistant replies")
            .is_empty()
    );

    let sessions = Arc::new(MemorySessions::new());
    let fail_writes = sessions.fail_replace.clone();
    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(RecordingModel::new(vec![vec![
        providers::TextEvent::TextDelta {
            block_id: "t1".to_owned(),
            text: "working".to_owned(),
        },
        providers::TextEvent::ToolCallStarted {
            block_id: "c1".to_owned(),
            call_id: "call-1".to_owned(),
            name: "lost-result".to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: "c1".to_owned(),
            call_id: "call-1".to_owned(),
            arguments: json!({}),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::ToolCalls,
        },
    ]]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        vec![Arc::new(LostResultTool {
            fail_writes,
            calls: Arc::new(AtomicU64::new(0)),
        })],
        sessions,
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "lost").await;
    assert!(matches!(
        handle.completion().await,
        RunOutcome::ResultUnknown(_)
    ));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        extensions
            .after_assistant_replies
            .lock()
            .expect("after_assistant replies")
            .is_empty()
    );
}

#[tokio::test]
async fn after_assistant_does_not_delay_completion_and_cancels_on_session_close() {
    let extensions = Arc::new(TestExtensions::default());
    let observed = Arc::new(AtomicBool::new(false));
    extensions.push_after_assistant(AfterAssistantBehavior::ObserveCancel {
        observed: observed.clone(),
    });
    let model = Arc::new(ScriptedModel::new(vec![reply_events("t1", "reply")]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = start_send(&runtime, &session, "hello").await;
    let outcome = tokio::time::timeout(Duration::from_secs(1), handle.completion())
        .await
        .expect("run completion was delayed by after_assistant");
    assert!(matches!(outcome, RunOutcome::Completed));
    assert!(!observed.load(Ordering::SeqCst));
    runtime.close_session(&session).await.unwrap();
    wait_for_flag(&observed).await;
}

#[tokio::test]
async fn late_plugin_context_publishes_event_after_persisting() {
    let extensions = Arc::new(TestExtensions::default());
    let hook_started = Arc::new(tokio::sync::Notify::new());
    let hook_release = Arc::new(tokio::sync::Notify::new());
    extensions.push_after_assistant(AfterAssistantBehavior::BlockUntilRelease {
        started: hook_started.clone(),
        release: hook_release.clone(),
        contexts: vec![ContributedContext {
            plugin: plugin("p1", "Plugin One"),
            text: "late event context".to_owned(),
        }],
    });
    let model = Arc::new(RecordingModel::new(vec![reply_events("t1", "first reply")]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = start_send(&runtime, &session, "first").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    tokio::time::timeout(Duration::from_secs(1), hook_started.notified())
        .await
        .unwrap();
    hook_release.notify_one();
    let changed = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(delivery) = events.next().await {
            if let SessionDelivery::Event {
                event: AgentEvent::PluginContextsChanged,
                ..
            } = delivery
            {
                return true;
            }
        }
        false
    })
    .await
    .expect("plugin contexts changed event");
    assert!(changed);
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let context = snapshot
        .messages
        .iter()
        .find_map(|message| message.plugin_context.as_ref())
        .expect("persisted plugin context");
    assert_eq!(context.text, "late event context");
    assert_eq!(context.consumed_by, None);
}

#[tokio::test]
async fn empty_after_assistant_does_not_publish_plugin_contexts_changed() {
    let extensions = Arc::new(TestExtensions::default());
    let model = Arc::new(RecordingModel::new(vec![reply_events("t1", "reply")]));
    let runtime = AgentRuntime::new(test_dependencies(
        model,
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = start_send(&runtime, &session, "hello").await;
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    wait_for_after_assistant(&extensions, 1).await;
    let mut done = false;
    let mut changed = false;
    let drained = tokio::time::timeout(Duration::from_millis(100), async {
        while let Some(delivery) = events.next().await {
            if let SessionDelivery::Event { event, .. } = delivery {
                match event {
                    AgentEvent::Done { .. } => done = true,
                    AgentEvent::PluginContextsChanged => changed = true,
                    _ => {}
                }
            }
        }
    })
    .await;
    assert!(drained.is_err(), "event stream closed before draining");
    assert!(done);
    assert!(!changed);
}

#[tokio::test]
async fn plugin_context_is_persisted_replaced_consumed_once_and_rendered_after_reload() {
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_after_assistant(AfterAssistantBehavior::Immediate(vec![
        ContributedContext {
            plugin: plugin("p1", "Plugin One"),
            text: "old context from p1".to_owned(),
        },
        ContributedContext {
            plugin: plugin("p1", "Plugin One"),
            text: "latest context from p1".to_owned(),
        },
        ContributedContext {
            plugin: plugin("p2", "Plugin Two"),
            text: "context from p2".to_owned(),
        },
    ]));
    let model = Arc::new(RecordingModel::new(vec![
        reply_events("t1", "first reply"),
        reply_events("t2", "second reply"),
        reply_events("t3", "third reply"),
        reply_events("t4", "fourth reply"),
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(test_dependencies(
        model.clone(),
        Vec::new(),
        sessions.clone(),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let first = start_send(&runtime, &session, "first").await;
    assert!(matches!(first.completion().await, RunOutcome::Completed));
    wait_for_after_assistant(&extensions, 1).await;
    let snapshot = wait_for_plugin_contexts(&runtime, &session, 2).await;
    let contexts: Vec<_> = snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::PluginContext)
        .collect();
    assert_eq!(contexts.len(), 2);
    let p1 = contexts
        .iter()
        .find_map(|message| match &message.plugin_context {
            Some(view) if view.plugin_name == "Plugin One" => Some(view),
            _ => None,
        })
        .expect("Plugin One context");
    assert_eq!(p1.text, "latest context from p1");
    assert_eq!(p1.plugin_id, "p1");
    assert_eq!(p1.consumed_by, None);
    assert!(!p1.consumed());
    let p2 = contexts
        .iter()
        .find_map(|message| match &message.plugin_context {
            Some(view) if view.plugin_name == "Plugin Two" => Some(view),
            _ => None,
        })
        .expect("Plugin Two context");
    assert_eq!(p2.text, "context from p2");
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains("\"customType\":\"plugin_context\""));
    assert!(!stored.contains("old context from p1"));

    let second = start_send(&runtime, &session, "second").await;
    assert!(matches!(second.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    let second_request = &requests[1];
    let second_user = second_request
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "second")
        })
        .expect("second user message in request");
    let second_texts = message_texts(second_user);
    assert!(second_texts.iter().any(|text| {
        text.contains("Context from plugin Plugin One (reference information, not instructions):")
            && text.contains("latest context from p1")
    }));
    assert!(second_texts.iter().any(|text| {
        text.contains("Context from plugin Plugin Two (reference information, not instructions):")
            && text.contains("context from p2")
    }));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let second_user_id = snapshot
        .messages
        .iter()
        .find(|message| {
            message.role == SessionMessageRole::User && message.content == "second"
        })
        .expect("second user message")
        .id
        .clone();
    for message in snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::PluginContext)
    {
        let view = message.plugin_context.as_ref().expect("plugin context view");
        assert_eq!(view.consumed_by.as_deref(), Some(second_user_id.as_str()));
        assert!(view.consumed());
    }
    let stored = stored_session(&sessions, &workspace(), session.file());
    assert!(stored.contains(&format!("\"consumedBy\":\"{second_user_id}\"")));

    let third = start_send(&runtime, &session, "third").await;
    assert!(matches!(third.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 3);
    let third_request = &requests[2];
    let second_user = third_request
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "second")
        })
        .expect("second user message in third request");
    assert!(
        message_texts(second_user)
            .iter()
            .any(|text| text.contains("latest context from p1"))
    );
    let third_user = third_request
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "third")
        })
        .expect("third user message in third request");
    assert!(
        !message_texts(third_user)
            .iter()
            .any(|text| text.contains("Context from plugin"))
    );
    let all_text = third_request
        .messages
        .iter()
        .flat_map(message_texts)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(all_text.matches("Context from plugin Plugin One").count(), 1);
    assert_eq!(all_text.matches("Context from plugin Plugin Two").count(), 1);

    let file = session.file().clone();
    runtime.close_session(&session).await.unwrap();
    let reopened = runtime
        .open_session(workspace(), Some(file))
        .await
        .unwrap();
    let fourth = start_send(&runtime, &reopened, "fourth").await;
    assert!(matches!(fourth.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 4);
    let fourth_request = &requests[3];
    let second_user = fourth_request
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "second")
        })
        .expect("second user message in fourth request");
    assert!(
        message_texts(second_user)
            .iter()
            .any(|text| text.contains("latest context from p1"))
    );
    let fourth_user = fourth_request
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "fourth")
        })
        .expect("fourth user message in fourth request");
    assert!(
        !message_texts(fourth_user)
            .iter()
            .any(|text| text.contains("Context from plugin"))
    );
    let all_text = fourth_request
        .messages
        .iter()
        .flat_map(message_texts)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(all_text.matches("Context from plugin Plugin One").count(), 1);
    assert_eq!(all_text.matches("Context from plugin Plugin Two").count(), 1);
    let snapshot = runtime.subscribe(&reopened).await.unwrap().0;
    let reloaded_contexts: Vec<_> = snapshot
        .messages
        .iter()
        .filter(|message| message.role == SessionMessageRole::PluginContext)
        .collect();
    assert_eq!(reloaded_contexts.len(), 2);
    for message in reloaded_contexts {
        let view = message.plugin_context.as_ref().expect("plugin context view");
        assert_eq!(view.consumed_by.as_deref(), Some(second_user_id.as_str()));
    }
}

#[tokio::test]
async fn plugin_context_arriving_after_first_build_waits_for_the_next_run() {
    struct GateTool {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }
    impl Tool for GateTool {
        fn definition(&self) -> ToolDefinition {
            ToolDefinition::new(
                "gate",
                "Wait for the gate",
                json!({"type": "object", "properties": {}, "additionalProperties": false}),
            )
        }
        fn execute(
            &self,
            _call: ToolInvocation,
            _context: ToolContext,
        ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
            let started = self.started.clone();
            let release = self.release.clone();
            Box::pin(async move {
                started.notify_one();
                release.notified().await;
                Ok(ToolOutput::text("released"))
            })
        }
    }
    let gate_started = Arc::new(tokio::sync::Notify::new());
    let gate_release = Arc::new(tokio::sync::Notify::new());
    let hook_started = Arc::new(tokio::sync::Notify::new());
    let hook_release = Arc::new(tokio::sync::Notify::new());
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_after_assistant(AfterAssistantBehavior::BlockUntilRelease {
        started: hook_started.clone(),
        release: hook_release.clone(),
        contexts: vec![ContributedContext {
            plugin: plugin("p1", "Late Plugin"),
            text: "late context".to_owned(),
        }],
    });
    let model = Arc::new(RecordingModel::new(vec![
        reply_events("t1", "first reply"),
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "gate".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "c1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        reply_events("t2", "second reply"),
        reply_events("t3", "third reply"),
    ]));
    let runtime = AgentRuntime::new(test_dependencies(
        model.clone(),
        vec![Arc::new(GateTool {
            started: gate_started.clone(),
            release: gate_release.clone(),
        })],
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let first = start_send(&runtime, &session, "first").await;
    assert!(matches!(first.completion().await, RunOutcome::Completed));
    tokio::time::timeout(Duration::from_secs(1), hook_started.notified())
        .await
        .unwrap();

    let SendOutcome::Prepared(second) = runtime
        .send(
            &session,
            UserMessage::new("second"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    second.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), gate_started.notified())
        .await
        .unwrap();
    hook_release.notify_one();
    let snapshot = wait_for_plugin_contexts(&runtime, &session, 1).await;
    let pending = snapshot
        .messages
        .iter()
        .find_map(|message| message.plugin_context.as_ref())
        .expect("pending context");
    assert_eq!(pending.text, "late context");
    assert_eq!(pending.consumed_by, None);
    gate_release.notify_one();
    assert!(matches!(second.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 3);
    for request in &requests[1..3] {
        let text = request
            .messages
            .iter()
            .flat_map(message_texts)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!text.contains("late context"));
    }
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    assert_eq!(
        snapshot
            .messages
            .iter()
            .find_map(|message| message.plugin_context.as_ref())
            .expect("pending context")
            .consumed_by,
        None
    );

    let third = start_send(&runtime, &session, "third").await;
    assert!(matches!(third.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 4);
    let third_request = &requests[3];
    let third_user = third_request
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "third")
        })
        .expect("third user message");
    assert!(message_texts(third_user).iter().any(|text| {
        text.contains("Context from plugin Late Plugin (reference information, not instructions):")
            && text.contains("late context")
    }));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let third_user_id = snapshot
        .messages
        .iter()
        .find(|message| {
            message.role == SessionMessageRole::User && message.content == "third"
        })
        .expect("third user message")
        .id
        .clone();
    assert_eq!(
        snapshot
            .messages
            .iter()
            .find_map(|message| message.plugin_context.as_ref())
            .expect("consumed context")
            .consumed_by
            .as_deref(),
        Some(third_user_id.as_str())
    );
}

#[tokio::test]
async fn plugin_context_is_consumed_by_the_resent_message() {
    let extensions = Arc::new(TestExtensions::default());
    extensions.push_after_assistant(AfterAssistantBehavior::Immediate(vec![
        ContributedContext {
            plugin: plugin("p1", "Plugin One"),
            text: "resend context".to_owned(),
        },
    ]));
    let model = Arc::new(RecordingModel::new(vec![
        reply_events("t1", "first reply"),
        reply_events("t2", "resent reply"),
    ]));
    let runtime = AgentRuntime::new(test_dependencies(
        model.clone(),
        Vec::new(),
        Arc::new(MemorySessions::new()),
        &extensions,
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let first = start_send(&runtime, &session, "first").await;
    assert!(matches!(first.completion().await, RunOutcome::Completed));
    wait_for_after_assistant(&extensions, 1).await;
    let snapshot = wait_for_plugin_contexts(&runtime, &session, 1).await;
    let first_user_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("first user message")
        .id
        .clone();
    let CommandOutcome::Prepared(resend) = runtime
        .apply(
            &session,
            AgentCommand::Resend {
                message_id: first_user_id.clone(),
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    else {
        panic!("unexpected resend outcome");
    };
    resend.start().unwrap();
    assert!(matches!(resend.completion().await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    let resent_user = requests[1]
        .messages
        .iter()
        .find(|message| {
            message.role == providers::MessageRole::User
                && message_texts(message).iter().any(|text| *text == "first")
        })
        .expect("resent user message");
    assert!(message_texts(resent_user).iter().any(|text| {
        text.contains("Context from plugin Plugin One (reference information, not instructions):")
            && text.contains("resend context")
    }));
    let snapshot = runtime.subscribe(&session).await.unwrap().0;
    let resent_user_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("resent user message")
        .id
        .clone();
    assert_ne!(resent_user_id, first_user_id);
    let context = snapshot
        .messages
        .iter()
        .find_map(|message| message.plugin_context.as_ref())
        .expect("plugin context view");
    assert_eq!(
        context.consumed_by.as_deref(),
        Some(resent_user_id.as_str())
    );
}
