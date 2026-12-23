use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use serde_json::Value;

use agent::*;

type StoredFiles = HashMap<(String, String), (Vec<u8>, String)>;

#[derive(Clone)]
struct MemorySessions {
    files: Arc<Mutex<StoredFiles>>,
    revision: Arc<AtomicU64>,
}

impl MemorySessions {
    fn new() -> Self {
        Self {
            files: Arc::new(Mutex::new(HashMap::new())),
            revision: Arc::new(AtomicU64::new(1)),
        }
    }

    fn next_revision(&self) -> SessionRevision {
        SessionRevision::from_host(format!(
            "rev-{}",
            self.revision.fetch_add(1, Ordering::SeqCst)
        ))
    }

    fn bytes(&self, workspace: &WorkspaceId, file: &SessionFile) -> Vec<u8> {
        self.files
            .lock()
            .unwrap()
            .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
            .map(|(bytes, _)| bytes.clone())
            .unwrap_or_default()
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

struct ImmediateClock {
    sleeps: Arc<Mutex<Vec<Duration>>>,
}

impl ImmediateClock {
    fn new() -> (Self, Arc<Mutex<Vec<Duration>>>) {
        let sleeps = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                sleeps: sleeps.clone(),
            },
            sleeps,
        )
    }
}

impl Clock for ImmediateClock {
    fn wall_time_ms(&self) -> i64 {
        1_767_225_600_000
    }

    fn sleep(
        &self,
        duration: Duration,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        self.sleeps.lock().unwrap().push(duration);
        Box::pin(async {})
    }
}

struct GatedClock {
    sleeps: Arc<Mutex<Vec<Duration>>>,
    waiting: tokio::sync::mpsc::UnboundedSender<Duration>,
    release: Arc<tokio::sync::Notify>,
}

type GatedClockParts = (
    GatedClock,
    Arc<Mutex<Vec<Duration>>>,
    tokio::sync::mpsc::UnboundedReceiver<Duration>,
    Arc<tokio::sync::Notify>,
);

impl GatedClock {
    fn new() -> GatedClockParts {
        let sleeps = Arc::new(Mutex::new(Vec::new()));
        let (waiting, receiver) = tokio::sync::mpsc::unbounded_channel();
        let release = Arc::new(tokio::sync::Notify::new());
        (
            Self {
                sleeps: sleeps.clone(),
                waiting,
                release: release.clone(),
            },
            sleeps,
            receiver,
            release,
        )
    }
}

impl Clock for GatedClock {
    fn wall_time_ms(&self) -> i64 {
        1_767_225_600_000
    }

    fn sleep(
        &self,
        duration: Duration,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        self.sleeps.lock().unwrap().push(duration);
        let waiting = self.waiting.clone();
        let release = self.release.clone();
        Box::pin(async move {
            if waiting.send(duration).is_err() {
                return;
            }
            release.notified().await;
        })
    }
}

enum Step {
    Event(providers::TextEvent),
    Error(providers::ProviderError),
    Delay(Duration),
    Wait(Arc<tokio::sync::Notify>),
}

struct ScriptedModel {
    turns: Arc<Mutex<VecDeque<Vec<Step>>>>,
    requests: Arc<Mutex<Vec<providers::TextRequest>>>,
    calls: Arc<AtomicU64>,
}

impl ScriptedModel {
    fn new(turns: Vec<Vec<Step>>) -> Self {
        Self {
            turns: Arc::new(Mutex::new(turns.into_iter().collect())),
            requests: Arc::new(Mutex::new(Vec::new())),
            calls: Arc::new(AtomicU64::new(0)),
        }
    }

    fn calls(&self) -> u64 {
        self.calls.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<providers::TextRequest> {
        self.requests.lock().unwrap().clone()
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
        self.requests.lock().unwrap().push(request);
        let turns = self.turns.clone();
        let calls = self.calls.clone();
        Box::pin(async move {
            calls.fetch_add(1, Ordering::SeqCst);
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            let steps = turns.lock().unwrap().pop_front().unwrap_or_else(|| {
                vec![Step::Event(providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                })]
            });
            let events = stream::unfold(
                steps.into_iter().collect::<VecDeque<_>>(),
                |mut steps| async move {
                    loop {
                        let step = steps.pop_front()?;
                        match step {
                            Step::Delay(duration) => tokio::time::sleep(duration).await,
                            Step::Wait(notify) => notify.notified().await,
                            Step::Event(event) => return Some((Ok(event), steps)),
                            Step::Error(error) => return Some((Err(error), steps)),
                        }
                    }
                },
            );
            let stream: ModelEvents = Box::pin(events);
            Ok(stream)
        })
    }
}

struct StreamErrorModel {
    error_on_call: u64,
    calls: AtomicU64,
    error: providers::ProviderError,
    inner: ScriptedModel,
}

impl StreamErrorModel {
    fn new(error_on_call: u64, error: providers::ProviderError, turns: Vec<Vec<Step>>) -> Self {
        Self {
            error_on_call,
            calls: AtomicU64::new(0),
            error,
            inner: ScriptedModel::new(turns),
        }
    }

    fn requests(&self) -> Vec<providers::TextRequest> {
        self.inner.requests()
    }
}

impl ModelStream for StreamErrorModel {
    fn stream(
        &self,
        selection: ModelSelection,
        request: providers::TextRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if agent::test_support::session_title_stream(&request).is_some() {
            return self.inner.stream(selection, request, cancel);
        }
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call == self.error_on_call {
            let error = self.error.clone();
            return Box::pin(async move { Err(error) });
        }
        self.inner.stream(selection, request, cancel)
    }
}

struct ProjectContextSpy {
    finishes: Mutex<Vec<String>>,
}

impl ProjectContextSpy {
    fn new() -> Self {
        Self {
            finishes: Mutex::new(Vec::new()),
        }
    }
}

impl ProjectAgentContext for ProjectContextSpy {
    fn freeze<'a>(
        &'a self,
        _session: SessionHandle,
        _message: UserMessage,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Option<FrozenProjectContext>, AgentError>> {
        Box::pin(async {
            Ok(Some(FrozenProjectContext::new(
                "cheat".to_owned(),
                serde_json::json!({"name": "Project"}),
                vec![serde_json::json!({"id": "hero"})],
            )))
        })
    }

    fn finish_turn<'a>(
        &'a self,
        _session: SessionHandle,
        _run: types::RunId,
        message_id: String,
    ) -> futures::future::BoxFuture<'a, Result<(), AgentError>> {
        self.finishes.lock().unwrap().push(message_id);
        Box::pin(async { Ok(()) })
    }
}

struct EchoTool;

impl Tool for EchoTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "echo",
            "Echo text",
            serde_json::json!({
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
                "additionalProperties": false
            }),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Ok(ToolOutput::text("ok")) })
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
    WorkspaceId::parse("/tmp/agent-retry-test").unwrap()
}

fn dependencies(
    model: Arc<dyn ModelStream>,
    clock: Arc<dyn Clock>,
    tools: Vec<Arc<dyn Tool>>,
    sessions: Arc<MemorySessions>,
) -> AgentDependencies {
    AgentDependencies::new(
        model,
        Arc::new(UnusedModelResolver),
        sessions,
        Arc::new(MemoryAttachments),
        Arc::new(ApprovingQuestions),
        Arc::new(EmptySkills),
        Arc::new(EmptyTeams),
        Arc::new(AcceptingAdmission),
        Arc::new(MemoryAutomations),
        clock,
        Arc::new(FixedTools { tools }),
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    })
}

fn text(block_id: &str, content: &str) -> Step {
    Step::Event(providers::TextEvent::TextDelta {
        block_id: block_id.to_owned(),
        text: content.to_owned(),
    })
}

fn output_tokens(output: u64) -> Step {
    Step::Event(providers::TextEvent::Usage(providers::TokenUsage::new(
        10, output, 0, 0,
    )))
}

fn stop() -> Step {
    Step::Event(providers::TextEvent::Finished {
        reason: providers::FinishReason::Stop,
    })
}

fn network_error() -> Step {
    Step::Error(providers::ProviderError::Network {
        message: "connection lost".to_owned(),
    })
}

fn rate_limited(seconds: u64) -> Step {
    Step::Error(providers::ProviderError::RateLimited {
        retry_after_seconds: Some(seconds),
    })
}

fn long_prompt(content: &str) -> String {
    format!("{content} {}", "x".repeat(50_000))
}

async fn prepared(runtime: &AgentRuntime, session: &SessionHandle, content: &str) -> RunHandle {
    match runtime
        .send(
            session,
            UserMessage::new(content),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    }
}

async fn completed(handle: &RunHandle) -> RunOutcome {
    tokio::time::timeout(Duration::from_secs(10), handle.completion())
        .await
        .expect("run completion timed out")
}

async fn wait_until(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(1), async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn next_wait(receiver: &mut tokio::sync::mpsc::UnboundedReceiver<Duration>) -> Duration {
    tokio::time::timeout(Duration::from_secs(1), receiver.recv())
        .await
        .unwrap()
        .unwrap()
}

fn session_entries(bytes: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn custom_entries(entries: &[Value], custom_type: &str) -> Vec<Value> {
    entries
        .iter()
        .filter(|entry| entry.get("customType").and_then(Value::as_str) == Some(custom_type))
        .cloned()
        .collect()
}

fn assistant_entries(entries: &[Value]) -> Vec<Value> {
    entries
        .iter()
        .filter(|entry| {
            entry
                .get("item")
                .and_then(|message| message.get("role"))
                .and_then(Value::as_str)
                == Some("assistant")
        })
        .cloned()
        .collect()
}

fn request_contains(request: &providers::TextRequest, needle: &str) -> bool {
    request
        .messages
        .iter()
        .flat_map(|message| &message.blocks)
        .any(|block| match block {
            providers::MessageBlock::Text(text) => text.contains(needle),
            _ => false,
        })
}

fn request_image_count(request: &providers::TextRequest) -> usize {
    request
        .messages
        .iter()
        .flat_map(|message| &message.blocks)
        .map(|block| match block {
            providers::MessageBlock::Image { .. } => 1,
            providers::MessageBlock::ToolResult { images, .. } => images.len(),
            _ => 0,
        })
        .sum()
}

#[tokio::test]
async fn retry_after_within_deadline_waits() {
    for seconds in [59u64, 60] {
        let (clock, sleeps) = ImmediateClock::new();
        let model = Arc::new(ScriptedModel::new(vec![
            vec![rate_limited(seconds)],
            vec![text("b1", "recovered"), stop()],
        ]));
        let runtime = AgentRuntime::new(dependencies(
            model.clone(),
            Arc::new(clock),
            Vec::new(),
            Arc::new(MemorySessions::new()),
        ))
        .unwrap();
        let session = runtime.open_session(workspace(), None).await.unwrap();
        let handle = prepared(&runtime, &session, "hi").await;
        handle.start().unwrap();
        assert!(matches!(completed(&handle).await, RunOutcome::Completed));
        assert_eq!(model.calls(), 2);
        let recorded = sleeps.lock().unwrap().clone();
        assert_eq!(recorded.len(), 1);
        let expected = Duration::from_secs(seconds);
        assert!(
            recorded[0] <= expected
                && recorded[0] >= expected.saturating_sub(Duration::from_secs(1)),
            "{recorded:?}"
        );
    }
}

#[tokio::test]
async fn retry_scheduled_event_reports_attempt_and_wait() {
    let (clock, _sleeps) = ImmediateClock::new();
    let model = Arc::new(ScriptedModel::new(vec![
        vec![rate_limited(1)],
        vec![text("b1", "recovered"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        Vec::new(),
        Arc::new(MemorySessions::new()),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let listener = tokio::spawn(async move {
        while let Some(delivery) = events.next().await {
            if let SessionDelivery::Event {
                event:
                    AgentEvent::RetryScheduled {
                        attempt,
                        attempts,
                        wait_ms,
                        error_code,
                    },
                ..
            } = delivery
            {
                return Some((attempt, attempts, wait_ms, error_code));
            }
        }
        None
    });
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let scheduled = tokio::time::timeout(Duration::from_secs(1), listener)
        .await
        .unwrap()
        .unwrap()
        .expect("retry scheduled event");
    assert_eq!(scheduled.0, 1);
    assert_eq!(scheduled.1, 3);
    assert_eq!(scheduled.2, 1_000);
    assert_eq!(scheduled.3, "providers.rate_limited");
}

#[tokio::test]
async fn retry_after_beyond_deadline_fails_without_waiting() {
    let (clock, sleeps) = ImmediateClock::new();
    let model = Arc::new(ScriptedModel::new(vec![vec![rate_limited(61)]]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        Arc::new(MemorySessions::new()),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    let outcome = completed(&handle).await;
    assert!(matches!(
        outcome,
        RunOutcome::Failed(error) if error.code() == "agent.provider_error"
    ));
    assert_eq!(model.calls(), 1);
    assert!(sleeps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn steering_wakes_the_backoff_and_rebuilds_the_request() {
    let (clock, sleeps, mut waiting, release) = GatedClock::new();
    let model = Arc::new(ScriptedModel::new(vec![
        vec![network_error()],
        vec![text("b1", "recovered"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        Arc::new(MemorySessions::new()),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "start").await;
    handle.start().unwrap();
    next_wait(&mut waiting).await;
    runtime
        .send(
            &session,
            UserMessage::new("steer now"),
            RunOptions::queued(DeliveryMode::Steer),
        )
        .await
        .unwrap();
    wait_until(|| model.calls() >= 2).await;
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    assert!(!request_contains(&requests[0], "steer now"));
    assert!(request_contains(&requests[1], "steer now"));
    assert_eq!(sleeps.lock().unwrap().len(), 1);
    release.notify_one();
}

#[tokio::test]
async fn follow_up_does_not_wake_the_backoff() {
    let (clock, _sleeps, mut waiting, release) = GatedClock::new();
    let model = Arc::new(ScriptedModel::new(vec![
        vec![network_error()],
        vec![text("b1", "reply"), stop()],
        vec![text("b2", "after follow up"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        Arc::new(MemorySessions::new()),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "start").await;
    handle.start().unwrap();
    next_wait(&mut waiting).await;
    runtime
        .send(
            &session,
            UserMessage::new("follow up"),
            RunOptions::queued(DeliveryMode::FollowUp),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(model.calls(), 1);
    release.notify_one();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 3);
    assert!(!request_contains(&requests[1], "follow up"));
    assert!(request_contains(&requests[2], "follow up"));
}

#[tokio::test]
async fn failed_fragment_is_persisted_and_suppressed_after_retry() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            text("b1", "partial"),
            Step::Delay(Duration::from_millis(5)),
            output_tokens(7),
            network_error(),
        ],
        vec![
            text("b2", "final"),
            Step::Delay(Duration::from_millis(5)),
            output_tokens(3),
            stop(),
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    assert_eq!(snapshot.messages[1].content, "final");
    assert_eq!(snapshot.stats.output, 10);
    assert!(snapshot.stats.tokens_per_second.is_some());

    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    let failed = assistant_entries(&entries)
        .into_iter()
        .find(|entry| {
            entry
                .get("item")
                .and_then(|message| message.get("stopReason"))
                .and_then(Value::as_str)
                == Some("error")
        })
        .expect("failed fragment is persisted");
    let failed_id = failed.get("id").and_then(Value::as_str).unwrap();
    assert_eq!(
        failed
            .get("item")
            .and_then(|message| message.get("usage"))
            .and_then(|usage| usage.get("output"))
            .and_then(Value::as_u64),
        Some(7)
    );
    let retried = custom_entries(&entries, "openflowRetriedMessage");
    assert_eq!(retried.len(), 1);
    assert_eq!(
        retried[0]
            .get("data")
            .and_then(|data| data.get("messageId"))
            .and_then(Value::as_str),
        Some(failed_id)
    );

    let reopened_model = Arc::new(ScriptedModel::new(Vec::new()));
    let reopened_runtime = AgentRuntime::new(dependencies(
        reopened_model,
        Arc::new(ImmediateClock::new().0),
        Vec::new(),
        sessions,
    ))
    .unwrap();
    let reopened = reopened_runtime
        .open_session(workspace, Some(session.file().clone()))
        .await
        .unwrap();
    let (snapshot, _) = reopened_runtime.subscribe(&reopened).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    assert_eq!(snapshot.messages[0].role, SessionMessageRole::User);
    assert_eq!(snapshot.messages[1].content, "final");
    assert_eq!(snapshot.stats.output, 10);
    assert!(snapshot.stats.tokens_per_second.is_some());
}

#[tokio::test]
async fn context_overflow_compacts_and_retries_without_a_duplicate_assistant() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![text("a1", "first"), stop()],
        vec![text("a2", "second"), stop()],
        vec![
            text("b1", "partial"),
            Step::Error(providers::ProviderError::request_too_large(
                providers::RequestBudget::Upstream,
                100_000,
                None,
                None,
            )),
        ],
        vec![text("c1", "summary"), stop()],
        vec![text("b2", "final"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    for content in ["first", "second"] {
        let handle = prepared(&runtime, &session, &long_prompt(content)).await;
        handle.start().unwrap();
        assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    }
    let handle = prepared(&runtime, &session, &long_prompt("third")).await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    assert_eq!(model.calls(), 5);

    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 6);
    assert_eq!(
        snapshot
            .messages
            .last()
            .map(|message| message.content.as_str()),
        Some("final")
    );
    assert_eq!(
        snapshot
            .messages
            .iter()
            .filter(|message| message.content == "final")
            .count(),
        1
    );
    assert!(
        !snapshot
            .messages
            .iter()
            .any(|message| message.content.contains("partial"))
    );

    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.get("replacement").is_some_and(Value::is_array))
            .count(),
        1
    );
    assert_eq!(custom_entries(&entries, "openflowRetriedMessage").len(), 1);
}

#[tokio::test]
async fn compaction_retries_transient_provider_errors() {
    let (clock, sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![text("a1", "first"), stop()],
        vec![text("a2", "second"), stop()],
        vec![Step::Error(providers::ProviderError::request_too_large(
            providers::RequestBudget::Upstream,
            100_000,
            None,
            None,
        ))],
        vec![network_error()],
        vec![text("c1", "discarded"), rate_limited(7)],
        vec![text("c2", "summary"), stop()],
        vec![text("b2", "final"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    for content in ["first", "second", "third"] {
        let handle = prepared(&runtime, &session, &long_prompt(content)).await;
        handle.start().unwrap();
        assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    }
    assert_eq!(model.calls(), 7);
    assert_eq!(
        *sleeps.lock().unwrap(),
        [Duration::from_secs(2), Duration::from_secs(7)]
    );
    let stored = sessions.bytes(&workspace, session.file());
    assert!(!String::from_utf8_lossy(&stored).contains("discarded"));
}

#[tokio::test]
async fn malformed_tool_call_events_fail_the_run_without_another_request() {
    let started = |call_id: &str| {
        Step::Event(providers::TextEvent::ToolCallStarted {
            block_id: "block".to_owned(),
            call_id: call_id.to_owned(),
            name: "echo".to_owned(),
        })
    };
    let finished = |call_id: &str| {
        Step::Event(providers::TextEvent::ToolCallFinished {
            block_id: "block".to_owned(),
            call_id: call_id.to_owned(),
            arguments: serde_json::json!({"text": "world"}),
        })
    };
    for steps in [
        vec![finished("call-1")],
        vec![started("call-1"), finished("call-1"), started("call-2")],
        vec![started("call-1"), finished("call-2")],
    ] {
        let (clock, _sleeps) = ImmediateClock::new();
        let model = Arc::new(ScriptedModel::new(vec![steps]));
        let runtime = AgentRuntime::new(dependencies(
            model.clone(),
            Arc::new(clock),
            vec![Arc::new(EchoTool)],
            Arc::new(MemorySessions::new()),
        ))
        .unwrap();
        let session = runtime.open_session(workspace(), None).await.unwrap();
        let handle = prepared(&runtime, &session, "hi").await;
        handle.start().unwrap();
        assert!(matches!(
            completed(&handle).await,
            RunOutcome::Failed(AgentError::Provider(
                providers::ProviderError::BadResponse { .. }
            ))
        ));
        assert_eq!(model.calls(), 1);
    }
}

#[tokio::test]
async fn local_request_too_large_compacts_and_retries_after_stream_error() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![text("a1", "first"), stop()],
        vec![text("a2", "second"), stop()],
        vec![Step::Error(providers::ProviderError::request_too_large(
            providers::RequestBudget::Request,
            10,
            Some(20),
            None,
        ))],
        vec![text("c1", "summary"), stop()],
        vec![text("b2", "final"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    for content in ["first", "second"] {
        let handle = prepared(&runtime, &session, &long_prompt(content)).await;
        handle.start().unwrap();
        assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    }
    let handle = prepared(&runtime, &session, &long_prompt("third")).await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.get("replacement").is_some_and(Value::is_array))
            .count(),
        1
    );
    let requests = model.requests();
    let last = requests.last().expect("retried request");
    assert!(request_contains(last, "summary"));
}

#[tokio::test]
async fn local_request_too_large_compacts_and_retries_when_stream_start_fails() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(StreamErrorModel::new(
        3,
        providers::ProviderError::request_too_large(
            providers::RequestBudget::Request,
            10,
            Some(20),
            None,
        ),
        vec![
            vec![text("a1", "first"), stop()],
            vec![text("a2", "second"), stop()],
            vec![text("c1", "summary"), stop()],
            vec![text("b2", "final"), stop()],
        ],
    ));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    for content in ["first", "second"] {
        let handle = prepared(&runtime, &session, &long_prompt(content)).await;
        handle.start().unwrap();
        assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    }
    let handle = prepared(&runtime, &session, &long_prompt("third")).await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.get("replacement").is_some_and(Value::is_array))
            .count(),
        1
    );
    let requests = model.requests();
    let last = requests.last().expect("retried request");
    assert!(request_contains(last, "summary"));
}

#[tokio::test]
async fn local_request_too_large_does_not_compact() {
    let (clock, _sleeps) = ImmediateClock::new();
    let model = Arc::new(ScriptedModel::new(vec![vec![Step::Error(
        providers::ProviderError::request_too_large(
            providers::RequestBudget::Request,
            10,
            Some(20),
            None,
        ),
    )]]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        Arc::new(MemorySessions::new()),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(
        completed(&handle).await,
        RunOutcome::Failed(error) if error.code() == "agent.context_overflow"
    ));
    assert_eq!(model.calls(), 1);
}

#[tokio::test]
async fn images_request_too_large_batch_offloads_excess_images_in_one_commit() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(StreamErrorModel::new(
        1,
        providers::ProviderError::request_too_large(
            providers::RequestBudget::Images,
            8,
            Some(40),
            Some(8),
        ),
        vec![vec![text("b1", "final"), stop()]],
    ));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let mut message = UserMessage::new("many images");
    message.attachments = (0..10)
        .map(|index| {
            Attachment::new(
                format!("{index}.png"),
                format!("{index}.png"),
                "image/png",
            )
        })
        .collect();
    let SendOutcome::Prepared(handle) = runtime
        .send(&session, message, RunOptions::new(selection()))
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    assert_eq!(model.calls.load(Ordering::SeqCst), 2);
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(request_image_count(&requests[0]), 2);
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    let offloads = custom_entries(&entries, "openflowImageOffload");
    assert_eq!(offloads.len(), 1);
    assert_eq!(
        offloads[0]
            .get("data")
            .and_then(|data| data.get("images"))
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(8)
    );
}

#[tokio::test]
async fn images_request_too_large_without_size_offloads_half_of_active_images() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(StreamErrorModel::new(
        1,
        providers::ProviderError::request_too_large(
            providers::RequestBudget::Images,
            8,
            None,
            None,
        ),
        vec![vec![text("b1", "final"), stop()]],
    ));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let mut message = UserMessage::new("many images");
    message.attachments = (0..8)
        .map(|index| {
            Attachment::new(
                format!("{index}.png"),
                format!("{index}.png"),
                "image/png",
            )
        })
        .collect();
    let SendOutcome::Prepared(handle) = runtime
        .send(&session, message, RunOptions::new(selection()))
        .await
        .unwrap()
    else {
        panic!("unexpected send outcome");
    };
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    assert_eq!(model.calls.load(Ordering::SeqCst), 2);
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(request_image_count(&requests[0]), 4);
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    let offloads = custom_entries(&entries, "openflowImageOffload");
    assert_eq!(offloads.len(), 1);
    assert_eq!(
        offloads[0]
            .get("data")
            .and_then(|data| data.get("images"))
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(4)
    );
}

#[tokio::test]
async fn images_request_too_large_after_all_images_offloaded_compacts_and_retries() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(StreamErrorModel::new(
        3,
        providers::ProviderError::request_too_large(
            providers::RequestBudget::Images,
            10,
            Some(4),
            Some(0),
        ),
        vec![
            vec![text("a1", "first"), stop()],
            vec![text("a2", "second"), stop()],
            vec![text("c1", "summary"), stop()],
            vec![text("b2", "final"), stop()],
        ],
    ));
    let runtime = AgentRuntime::new(
        dependencies(
            model.clone(),
            Arc::new(clock),
            Vec::new(),
            sessions.clone(),
        )
        .with_max_request_image_bytes(1),
    )
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let mut first = UserMessage::new(long_prompt("first"));
    first.attachments = vec![Attachment::new("image.png", "image.png", "image/png")];
    let handle = match runtime
        .send(&session, first, RunOptions::new(selection()))
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    for content in ["second", "third"] {
        let handle = prepared(&runtime, &session, &long_prompt(content)).await;
        handle.start().unwrap();
        assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    }
    assert_eq!(model.calls.load(Ordering::SeqCst), 5);
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.get("replacement").is_some_and(Value::is_array))
            .count(),
        1
    );
    assert_eq!(custom_entries(&entries, "openflowImageOffload").len(), 1);
    let requests = model.requests();
    let last = requests.last().expect("retried request");
    assert!(request_contains(last, "summary"));
}

#[tokio::test]
async fn truncated_stream_retries_without_a_duplicate_assistant() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            text("b1", "partial"),
            Step::Error(providers::ProviderError::Network {
                message: "stream ended before a finish reason".to_owned(),
            }),
        ],
        vec![text("b2", "final"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    assert_eq!(model.calls(), 2);

    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    assert_eq!(snapshot.messages[1].content, "final");
    assert!(
        !snapshot
            .messages
            .iter()
            .any(|message| message.content.contains("partial"))
    );
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert_eq!(custom_entries(&entries, "openflowRetriedMessage").len(), 1);
}

#[tokio::test]
async fn first_event_failure_retries_without_a_suppression_marker() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![network_error()],
        vec![text("b1", "ok"), stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert!(custom_entries(&entries, "openflowRetriedMessage").is_empty());
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    assert_eq!(snapshot.messages[1].content, "ok");
}

#[tokio::test]
async fn cancel_during_backoff_keeps_the_fragment_without_suppression() {
    let (clock, _sleeps, mut waiting, _release) = GatedClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![vec![
        text("b1", "partial"),
        Step::Delay(Duration::from_millis(5)),
        output_tokens(7),
        network_error(),
    ]]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    let run_id = handle.id().clone();
    handle.start().unwrap();
    next_wait(&mut waiting).await;
    runtime.stop(&run_id).await.unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Cancelled));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert!(custom_entries(&entries, "openflowRetriedMessage").is_empty());
    let failed = assistant_entries(&entries);
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0]
            .get("item")
            .and_then(|message| message.get("stopReason"))
            .and_then(Value::as_str),
        Some("error")
    );
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.messages.len(), 2);
    assert!(snapshot.messages[1].error.is_some());
    assert_eq!(snapshot.stats.output, 7);
}

#[tokio::test]
async fn decode_time_is_recorded_from_the_first_content_delta() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![vec![
        Step::Delay(Duration::from_millis(5)),
        text("b1", "hello"),
        Step::Delay(Duration::from_millis(5)),
        output_tokens(5),
        stop(),
    ]]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    let timings = custom_entries(&entries, "openflowTiming");
    assert_eq!(timings.len(), 1);
    let data = timings[0].get("data").unwrap();
    assert_eq!(data.get("outputTokens").and_then(Value::as_u64), Some(5));
    assert!(data.get("decodeMs").and_then(Value::as_u64).unwrap() > 0);
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.stats.output, 5);
    assert!(snapshot.stats.tokens_per_second.is_some());
}

#[tokio::test]
async fn turns_without_a_content_delta_record_no_timing() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![vec![output_tokens(5), stop()]]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert!(custom_entries(&entries, "openflowTiming").is_empty());
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.stats.tokens_per_second.is_none());
}

#[tokio::test]
async fn tool_call_only_turns_record_no_timing() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            Step::Event(providers::TextEvent::ToolCallStarted {
                block_id: "block-call".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            }),
            Step::Event(providers::TextEvent::ToolCallFinished {
                block_id: "block-call".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: serde_json::json!({"text": "world"}),
            }),
            output_tokens(5),
            Step::Event(providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            }),
        ],
        vec![stop()],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(clock),
        vec![Arc::new(EchoTool)],
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert!(custom_entries(&entries, "openflowTiming").is_empty());
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.stats.tokens_per_second.is_none());
}

#[tokio::test]
async fn cancelled_stream_records_no_timing() {
    let (clock, _sleeps) = ImmediateClock::new();
    let sessions = Arc::new(MemorySessions::new());
    let blocker = Arc::new(tokio::sync::Notify::new());
    let model = Arc::new(ScriptedModel::new(vec![vec![
        text("b1", "partial"),
        Step::Wait(blocker.clone()),
        stop(),
    ]]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(clock),
        Vec::new(),
        sessions.clone(),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    let run_id = handle.id().clone();
    handle.start().unwrap();
    wait_until(|| model.calls() >= 1).await;
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
            if snapshot.messages.iter().any(|message| message.streaming) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    runtime.stop(&run_id).await.unwrap();
    blocker.notify_one();
    assert!(matches!(completed(&handle).await, RunOutcome::Cancelled));
    let entries = session_entries(&sessions.bytes(&workspace, session.file()));
    assert!(custom_entries(&entries, "openflowTiming").is_empty());
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.stats.tokens_per_second.is_none());
}

#[tokio::test]
async fn frozen_project_context_is_reused_across_retries() {
    let (clock, _sleeps) = ImmediateClock::new();
    let model = Arc::new(ScriptedModel::new(vec![
        vec![network_error()],
        vec![text("b1", "recovered"), stop()],
    ]));
    let spy = Arc::new(ProjectContextSpy::new());
    let runtime = AgentRuntime::new(
        dependencies(
            model.clone(),
            Arc::new(clock),
            Vec::new(),
            Arc::new(MemorySessions::new()),
        )
        .with_project_context(spy.clone()),
    )
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, "hi").await;
    handle.start().unwrap();
    assert!(matches!(completed(&handle).await, RunOutcome::Completed));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(
            request
                .system
                .as_deref()
                .unwrap_or_default()
                .contains("project_cheat_sheet")
        );
        assert!(request_contains(request, "<project_data"));
    }
    assert_eq!(spy.finishes.lock().unwrap().len(), 1);
}
