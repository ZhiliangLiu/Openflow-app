use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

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

#[derive(Clone, Default)]
struct StoreCounters {
    loads: Arc<AtomicUsize>,
    replaces: Arc<AtomicUsize>,
}

#[derive(Clone)]
struct MemoryAutomations {
    stored: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
    workspace: WorkspaceId,
    legacy_directories: Arc<Vec<String>>,
    fail_workspace: Arc<AtomicUsize>,
    counters: StoreCounters,
}

impl MemoryAutomations {
    fn new(workspace: WorkspaceId) -> Self {
        Self {
            stored: Arc::new(Mutex::new((None, 0))),
            workspace,
            legacy_directories: Arc::new(Vec::new()),
            fail_workspace: Arc::new(AtomicUsize::new(0)),
            counters: StoreCounters::default(),
        }
    }

    fn with_legacy(mut self, directory: &str) -> Self {
        Arc::make_mut(&mut self.legacy_directories).push(directory.to_owned());
        self
    }

    fn with_workspace_failures(mut self, failures: usize) -> Self {
        self.fail_workspace = Arc::new(AtomicUsize::new(failures));
        self
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        self.stored.lock().unwrap().0.clone()
    }

    fn value(&self) -> Value {
        serde_json::from_slice(&self.bytes().unwrap_or_default()).unwrap_or(Value::Null)
    }
}

struct MemoryLease {
    stored: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
    counters: StoreCounters,
}

impl AutomationStore for MemoryAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        let stored = self.stored.clone();
        let counters = self.counters.clone();
        Box::pin(async move {
            Ok(Box::new(MemoryLease { stored, counters }) as Box<dyn AutomationLease>)
        })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        self.counters.loads.fetch_add(1, Ordering::SeqCst);
        let stored = self.stored.clone();
        Box::pin(async move {
            let (bytes, revision) = stored.lock().unwrap().clone();
            Ok(AutomationSnapshot {
                bytes,
                revision: AutomationRevision::from_host(revision.to_string()),
            })
        })
    }

    fn workspace_for_directory(
        &self,
        directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        let remaining = self.fail_workspace.load(Ordering::SeqCst);
        if remaining > 0 {
            self.fail_workspace.fetch_sub(1, Ordering::SeqCst);
            return Box::pin(async { Err(AgentError::AutomationStoreIo) });
        }
        let matches = directory == self.workspace.as_str()
            || self
                .legacy_directories
                .iter()
                .any(|legacy| legacy == directory);
        let workspace = self.workspace.clone();
        Box::pin(async move { Ok(matches.then_some(workspace)) })
    }
}

impl AutomationLease for MemoryLease {
    fn replace<'lease>(
        &'lease self,
        expected: &'lease AutomationRevision,
        bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        self.counters.replaces.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let mut stored = self.stored.lock().unwrap();
            if stored.1.to_string() != expected.as_str() {
                return Err(AgentError::AutomationConflict);
            }
            stored.0 = Some(bytes.to_vec());
            stored.1 += 1;
            Ok(AutomationRevision::from_host(stored.1.to_string()))
        })
    }
}

struct EmptyAttachments;

impl AttachmentStore for EmptyAttachments {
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
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        _image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }
}

struct EmptyQuestions;

impl QuestionSink for EmptyQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async { Err(AgentError::QuestionInvalid) })
    }
}

struct EmptySkills;

impl SkillCatalog for EmptySkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        Box::pin(async { Ok(PromptResources::default()) })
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

struct FixedResolver {
    selection: ModelSelection,
    failure: Option<AgentError>,
    requests: Arc<Mutex<Vec<ModelResolveRequest>>>,
}

impl ModelResolver for FixedResolver {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        self.requests.lock().unwrap().push(request);
        let selection = self.selection.clone();
        let failure = self.failure.clone();
        Box::pin(async move {
            if let Some(error) = failure {
                Err(error)
            } else {
                Ok(selection)
            }
        })
    }
}

struct ProtocolResolver {
    selection: ModelSelection,
    requests: Arc<Mutex<Vec<ModelResolveRequest>>>,
}

impl ModelResolver for ProtocolResolver {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        self.requests.lock().unwrap().push(request.clone());
        let selection = ModelSelection {
            protocol: request.protocol.unwrap_or(self.selection.protocol),
            ..self.selection.clone()
        };
        Box::pin(async move { Ok(selection) })
    }
}

struct EmptyRemoteTeams;

impl RemoteTeamPort for EmptyRemoteTeams {
    fn send<'a>(
        &'a self,
        _request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
    }
}

struct EmptyTools;

impl ToolProvider for EmptyTools {
    fn tools<'a>(
        &'a self,
        _request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct EmptyAdmission;

impl RunAdmission for EmptyAdmission {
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

struct BlockingModel {
    started: AtomicUsize,
    started_notify: tokio::sync::Notify,
    release: tokio::sync::watch::Sender<bool>,
    selections: Mutex<Vec<ModelSelection>>,
}

impl BlockingModel {
    fn new() -> Self {
        let (release, _) = tokio::sync::watch::channel(false);
        Self {
            started: AtomicUsize::new(0),
            started_notify: tokio::sync::Notify::new(),
            release,
            selections: Mutex::new(Vec::new()),
        }
    }

    fn start_count(&self) -> usize {
        self.started.load(Ordering::SeqCst)
    }

    fn selections(&self) -> Vec<ModelSelection> {
        self.selections.lock().unwrap().clone()
    }

    fn release(&self) {
        self.release.send(true).unwrap();
    }

    async fn wait_started(&self, count: usize) {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let notified = self.started_notify.notified();
                if self.start_count() >= count {
                    return;
                }
                notified.await;
            }
        })
        .await
        .unwrap();
    }
}

impl ModelStream for BlockingModel {
    fn stream(
        &self,
        selection: ModelSelection,
        request: providers::TextRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        self.started.fetch_add(1, Ordering::SeqCst);
        self.started_notify.notify_waiters();
        self.selections.lock().unwrap().push(selection);
        let mut release = self.release.subscribe();
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            if !*release.borrow() {
                tokio::select! {
                    result = release.changed() => {
                        if result.is_err() {
                            return Err(providers::ProviderError::Cancelled);
                        }
                    }
                    _ = cancel.cancelled() => return Err(providers::ProviderError::Cancelled),
                }
            }
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            let events: ModelEvents = Box::pin(futures::stream::iter(vec![Ok(
                providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                },
            )]));
            Ok(events)
        })
    }
}

struct StubbornModel {
    started: Arc<tokio::sync::Notify>,
    count: AtomicUsize,
    release: tokio::sync::watch::Sender<bool>,
}

impl StubbornModel {
    fn new() -> Self {
        let (release, _) = tokio::sync::watch::channel(false);
        Self {
            started: Arc::new(tokio::sync::Notify::new()),
            count: AtomicUsize::new(0),
            release,
        }
    }

    async fn wait_started(&self) {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let notified = self.started.notified();
                if self.count.load(Ordering::SeqCst) > 0 {
                    return;
                }
                notified.await;
            }
        })
        .await
        .unwrap();
    }

    fn release(&self) {
        self.release.send(true).unwrap();
    }
}

impl ModelStream for StubbornModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        self.count.fetch_add(1, Ordering::SeqCst);
        self.started.notify_waiters();
        let mut release = self.release.subscribe();
        Box::pin(async move {
            while !*release.borrow() {
                if release.changed().await.is_err() {
                    return Err(providers::ProviderError::Cancelled);
                }
            }
            let events: ModelEvents = Box::pin(futures::stream::iter(vec![Ok(
                providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                },
            )]));
            Ok(events)
        })
    }
}

#[derive(Clone)]
struct ManualClock {
    now: Arc<AtomicI64>,
    sleeps: Arc<Mutex<Vec<i64>>>,
    sleep_notify: Arc<tokio::sync::Notify>,
    wake: Arc<tokio::sync::Notify>,
}

impl ManualClock {
    fn new(now: i64) -> Self {
        Self {
            now: Arc::new(AtomicI64::new(now)),
            sleeps: Arc::new(Mutex::new(Vec::new())),
            sleep_notify: Arc::new(tokio::sync::Notify::new()),
            wake: Arc::new(tokio::sync::Notify::new()),
        }
    }

    async fn next_sleep(&self) -> i64 {
        let seen = self.sleeps.lock().unwrap().len();
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let notified = self.sleep_notify.notified();
                let last = {
                    let sleeps = self.sleeps.lock().unwrap();
                    if sleeps.len() > seen {
                        sleeps.last().copied()
                    } else {
                        None
                    }
                };
                if let Some(last) = last {
                    return last;
                }
                notified.await;
            }
        })
        .await
        .unwrap()
    }

    fn advance(&self, millis: i64) {
        self.now.fetch_add(millis, Ordering::SeqCst);
        self.wake.notify_one();
    }
}

impl Clock for ManualClock {
    fn wall_time_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    fn sleep(
        &self,
        duration: Duration,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        self.sleeps
            .lock()
            .unwrap()
            .push(duration.as_millis() as i64);
        self.sleep_notify.notify_one();
        let wake = self.wake.clone();
        Box::pin(async move {
            tokio::select! {
                _ = wake.notified() => {}
                _ = cancel.cancelled() => {}
            }
        })
    }
}

fn selection() -> ModelSelection {
    ModelSelection::new(
        "provider",
        providers::Protocol::AnthropicMessages,
        "model",
        200_000,
        8_192,
    )
    .with_thinking(providers::ThinkingLevel::High)
    .with_connection_revision("connection-7")
}

fn dependencies(
    model: Arc<dyn ModelStream>,
    resolver: Arc<dyn ModelResolver>,
    sessions: Arc<MemorySessions>,
    automations: Arc<MemoryAutomations>,
    clock: Arc<ManualClock>,
) -> AgentDependencies {
    dependencies_with_admission(
        model,
        resolver,
        sessions,
        automations,
        clock,
        Arc::new(EmptyAdmission),
    )
}

fn dependencies_with_admission(
    model: Arc<dyn ModelStream>,
    resolver: Arc<dyn ModelResolver>,
    sessions: Arc<MemorySessions>,
    automations: Arc<MemoryAutomations>,
    clock: Arc<ManualClock>,
    admission: Arc<dyn RunAdmission>,
) -> AgentDependencies {
    AgentDependencies::new(
        model,
        resolver,
        sessions,
        Arc::new(EmptyAttachments),
        Arc::new(EmptyQuestions),
        Arc::new(EmptySkills),
        Arc::new(EmptyTeams),
        Arc::new(EmptyRemoteTeams),
        admission,
        automations,
        clock,
        Arc::new(EmptyTools),
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    })
}

fn input(schedule: AutomationSchedule, session_file: Option<SessionFile>) -> AutomationInput {
    AutomationInput {
        name: "Daily".to_owned(),
        prompt: "make".to_owned(),
        schedule,
        session_file,
        provider_id: "provider".to_owned(),
        model_id: "model".to_owned(),
        thinking_level: Some(providers::ThinkingLevel::Low),
        protocol: Some(providers::Protocol::AnthropicMessages),
    }
}

fn input_with_protocol(
    schedule: AutomationSchedule,
    protocol: providers::Protocol,
) -> AutomationInput {
    let mut input = input(schedule, None);
    input.protocol = Some(protocol);
    input
}

fn interval() -> AutomationSchedule {
    AutomationSchedule::Interval { every_seconds: 300 }
}

fn future_once(now: i64) -> AutomationSchedule {
    AutomationSchedule::Once {
        at: now + 3_600_000,
    }
}

async fn queued_run(
    runtime: &AgentRuntime,
    workspace: &WorkspaceId,
    id: &str,
    revision: u64,
) -> Vec<Automation> {
    runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Run {
                id: id.to_owned(),
                revision,
                retry_run_id: None,
            },
        )
        .await
        .unwrap()
}

async fn wait_for<F>(runtime: &AgentRuntime, workspace: &WorkspaceId, condition: F)
where
    F: Fn(&[Automation]) -> bool,
{
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let tasks = runtime.automations(workspace.clone()).await.unwrap();
            if condition(&tasks) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

fn stored_task(directory: &str, id: &str, runs: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!([
        {
            "directory": directory,
            "manual": true,
            "task": {
                "id": id,
                "revision": 1,
                "name": "Preloaded",
                "prompt": "preloaded",
                "schedule": {"kind": "interval", "everySeconds": 300},
                "providerId": "provider",
                "modelId": "model",
                "enabled": true,
                "createdAt": 1,
                "nextRunAt": null,
                "runs": runs
            }
        }
    ]))
    .unwrap()
}

fn completed_run(index: usize) -> Value {
    json!({
        "id": format!("00000000-0000-4000-8000-{index:012}"),
        "startedAt": index as i64,
        "finishedAt": index as i64 + 1,
        "status": "completed"
    })
}

#[tokio::test]
async fn due_records_run_concurrently_with_resolved_selection() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-concurrent").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let resolver = Arc::new(FixedResolver {
        selection: selection(),
        failure: None,
        requests: Arc::new(Mutex::new(Vec::new())),
    });
    let admission = Arc::new(CountingAdmission::default());
    let runtime = AgentRuntime::new(dependencies_with_admission(
        model.clone(),
        resolver.clone(),
        Arc::new(MemorySessions::new()),
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
        admission.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let first = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let second = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let first = first[0].clone();
    let second = second
        .iter()
        .find(|task| task.id != first.id)
        .cloned()
        .unwrap();
    queued_run(&runtime, &workspace, &first.id, first.revision).await;
    queued_run(&runtime, &workspace, &second.id, second.revision).await;

    model.wait_started(2).await;
    assert_eq!(admission.count(), 2);
    let selections = model.selections();
    assert_eq!(selections.len(), 2);
    for recorded in selections {
        assert_eq!(recorded.protocol, providers::Protocol::AnthropicMessages);
        assert_eq!(recorded.context_window, 200_000);
        assert_eq!(recorded.max_output_tokens, 8_192);
        assert_eq!(recorded.connection_revision, "connection-7");
    }

    model.release();
    wait_for(&runtime, &workspace, |tasks| {
        tasks.iter().all(|task| {
            task.runs
                .first()
                .is_some_and(|run| run.status == AutomationRunStatus::Completed)
        })
    })
    .await;
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn each_protocol_resolves_through_the_model_resolver() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-protocols").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(ProtocolResolver {
            selection: selection(),
            requests: requests.clone(),
        }),
        Arc::new(MemorySessions::new()),
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let protocols = [
        providers::Protocol::OpenAiCompletions,
        providers::Protocol::OpenAiResponses,
        providers::Protocol::AnthropicMessages,
    ];
    for protocol in protocols {
        runtime
            .update_automation(
                workspace.clone(),
                AutomationCommand::Save {
                    id: None,
                    revision: None,
                    input: input_with_protocol(interval(), protocol),
                },
            )
            .await
            .unwrap();
    }
    let tasks = runtime.automations(workspace.clone()).await.unwrap();
    for task in &tasks {
        queued_run(&runtime, &workspace, &task.id, task.revision).await;
    }
    model.wait_started(3).await;
    let mut resolved: Vec<&str> = requests
        .lock()
        .unwrap()
        .iter()
        .filter_map(|request| request.protocol)
        .map(|protocol| protocol.as_str())
        .collect();
    resolved.sort_unstable();
    let mut expected: Vec<&str> = protocols.iter().map(|protocol| protocol.as_str()).collect();
    expected.sort_unstable();
    assert_eq!(resolved, expected);
    for recorded in model.selections() {
        assert_eq!(recorded.context_window, 200_000);
        assert_eq!(recorded.max_output_tokens, 8_192);
    }
    model.release();
    wait_for(&runtime, &workspace, |tasks| {
        tasks.iter().all(|task| {
            task.runs
                .first()
                .is_some_and(|run| run.status == AutomationRunStatus::Completed)
        })
    })
    .await;
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn updates_and_cancel_apply_while_a_run_is_active() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-update-cancel").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: None,
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(MemorySessions::new()),
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let tasks = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let task = tasks[0].clone();
    queued_run(&runtime, &workspace, &task.id, task.revision).await;
    model.wait_started(1).await;

    let tasks = runtime.automations(workspace.clone()).await.unwrap();
    let current = tasks.iter().find(|item| item.id == task.id).unwrap();
    let mut edited = input(interval(), None);
    edited.name = "Edited".to_owned();
    let tasks = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: Some(current.id.clone()),
                revision: Some(current.revision),
                input: edited,
            },
        )
        .await
        .unwrap();
    assert_eq!(tasks[0].input.name, "Edited");
    let current = tasks[0].clone();

    let tasks = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Cancel {
                id: current.id.clone(),
                revision: current.revision,
            },
        )
        .await
        .unwrap();
    assert!(tasks[0].cancelled_at.is_some());
    assert!(!tasks[0].queued);
    wait_for(&runtime, &workspace, |tasks| {
        tasks[0]
            .runs
            .first()
            .is_some_and(|run| run.status == AutomationRunStatus::Cancelled)
    })
    .await;
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn busy_sessions_are_retried_before_the_claim() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-busy").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: None,
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        sessions,
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("busy"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send"),
    };
    handle.start().unwrap();
    model.wait_started(1).await;

    let tasks = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(
                    future_once(clock.wall_time_ms()),
                    Some(session.file().clone()),
                ),
            },
        )
        .await
        .unwrap();
    let task = tasks[0].clone();
    let tasks = queued_run(&runtime, &workspace, &task.id, task.revision).await;
    let revision = tasks[0].revision;

    let first_wait = clock.next_sleep().await;
    assert!(first_wait > 0);
    let retry_wait = if first_wait == 3_000 {
        first_wait
    } else {
        clock.advance(first_wait);
        clock.next_sleep().await
    };
    assert_eq!(retry_wait, 3_000);
    assert_eq!(model.start_count(), 1);
    clock.advance(retry_wait);
    let retry_wait = clock.next_sleep().await;
    assert_eq!(retry_wait, 3_000);
    assert_eq!(model.start_count(), 1);

    model.release();
    handle.completion().await;
    clock.advance(retry_wait);
    model.wait_started(2).await;
    let tasks = runtime.automations(workspace.clone()).await.unwrap();
    assert_eq!(tasks[0].revision, revision);
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn storage_errors_back_off_and_resume() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-backoff").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let automations =
        Arc::new(MemoryAutomations::new(workspace.clone()).with_workspace_failures(3));
    automations.stored.lock().unwrap().0 =
        Some(stored_task(workspace.as_str(), &new_id(), Vec::new()));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: None,
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(MemorySessions::new()),
        automations,
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    for expected in [1_000, 2_000, 4_000] {
        let sleep = clock.next_sleep().await;
        assert_eq!(sleep, expected);
        clock.advance(sleep);
    }
    model.wait_started(1).await;
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn claims_keep_only_the_latest_thirty_runs() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-runs").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let automations =
        Arc::new(MemoryAutomations::new(workspace.clone()).with_legacy("/legacy/workspace"));
    let id = new_id();
    let runs = (0..40).map(completed_run).collect();
    automations.stored.lock().unwrap().0 = Some(stored_task("/legacy/workspace", &id, runs));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: None,
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(MemorySessions::new()),
        automations.clone(),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    model.wait_started(1).await;
    let stored = automations.value();
    let runs = stored[0]["task"]["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 30);
    assert_eq!(runs[0]["status"], "running");
    model.release();
    wait_for(&runtime, &workspace, |tasks| {
        tasks[0]
            .runs
            .first()
            .is_some_and(|run| run.status == AutomationRunStatus::Completed)
    })
    .await;
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

#[tokio::test]
async fn stop_cancels_every_active_run() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-stop").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: None,
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(MemorySessions::new()),
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let first = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let second = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let first = first[0].clone();
    let second = second
        .iter()
        .find(|task| task.id != first.id)
        .cloned()
        .unwrap();
    queued_run(&runtime, &workspace, &first.id, first.revision).await;
    queued_run(&runtime, &workspace, &second.id, second.revision).await;
    model.wait_started(2).await;
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
    wait_for(&runtime, &workspace, |tasks| {
        tasks.iter().all(|task| {
            task.runs
                .first()
                .is_some_and(|run| run.status == AutomationRunStatus::Cancelled)
        })
    })
    .await;
}

#[tokio::test]
async fn stop_times_out_when_a_run_ignores_cancellation() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-stop-timeout").unwrap();
    let model = Arc::new(StubbornModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: None,
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(MemorySessions::new()),
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let tasks = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let task = tasks[0].clone();
    queued_run(&runtime, &workspace, &task.id, task.revision).await;
    model.wait_started().await;
    let stopped = runtime.stop_automations(Duration::from_millis(50)).await;
    assert!(matches!(stopped, Err(AgentError::ShutdownTimeout)));
    model.release();
    wait_for(&runtime, &workspace, |tasks| {
        tasks[0]
            .runs
            .first()
            .is_some_and(|run| run.status != AutomationRunStatus::Running)
    })
    .await;
}

#[tokio::test]
async fn resolver_failure_keeps_the_task_and_reports_the_code() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-resolver").unwrap();
    let model = Arc::new(BlockingModel::new());
    let clock = Arc::new(ManualClock::new(1_767_225_600_000));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
            failure: Some(AgentError::ModelUnavailable),
            requests: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(MemorySessions::new()),
        Arc::new(MemoryAutomations::new(workspace.clone())),
        clock.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    let tasks = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(interval(), None),
            },
        )
        .await
        .unwrap();
    let task = tasks[0].clone();
    queued_run(&runtime, &workspace, &task.id, task.revision).await;
    wait_for(&runtime, &workspace, |tasks| {
        tasks[0].runs.first().is_some_and(|run| {
            run.status == AutomationRunStatus::Failed
                && run.error.as_deref() == Some("agent.model_unavailable")
        })
    })
    .await;
    assert_eq!(
        runtime.automations(workspace.clone()).await.unwrap().len(),
        1
    );
    assert_eq!(model.start_count(), 0);
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
