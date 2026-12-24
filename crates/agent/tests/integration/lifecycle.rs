use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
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

    fn insert(&self, workspace: &WorkspaceId, file: &str, bytes: Vec<u8>) {
        let key = (workspace.as_str().to_owned(), file.to_owned());
        self.files
            .lock()
            .unwrap()
            .insert(key, (bytes, "rev-0".to_owned()));
    }

    fn bytes(&self, workspace: &WorkspaceId, file: &SessionFile) -> Vec<u8> {
        let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
        self.files.lock().unwrap()[&key].0.clone()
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

struct FixedResolver {
    selection: ModelSelection,
}

impl ModelResolver for FixedResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async move { Ok(self.selection.clone()) })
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

#[derive(Default)]
struct RecordingAdmission {
    runs: Mutex<Vec<InternalRun>>,
}

impl RunAdmission for RecordingAdmission {
    fn bind(
        &self,
        run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        self.runs.lock().unwrap().push(run);
        Box::pin(async { Ok(()) })
    }
}

struct EmptyAutomations;

struct EmptyLease;

impl AutomationStore for EmptyAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async { Ok(Box::new(EmptyLease) as Box<dyn AutomationLease>) })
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

impl AutomationLease for EmptyLease {
    fn replace<'lease>(
        &'lease self,
        _expected: &'lease AutomationRevision,
        _bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async { Ok(AutomationRevision::from_host("next")) })
    }
}

#[derive(Clone)]
struct DueAutomations {
    state: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
    workspace: WorkspaceId,
}

struct DueLease {
    state: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
}

impl AutomationStore for DueAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(Box::new(DueLease { state }) as Box<dyn AutomationLease>) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        let state = self.state.lock().unwrap().clone();
        Box::pin(async move {
            Ok(AutomationSnapshot {
                bytes: state.0,
                revision: AutomationRevision::from_host(state.1.to_string()),
            })
        })
    }

    fn workspace_for_directory(
        &self,
        directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        let workspace = self.workspace.clone();
        let matches = directory == workspace.as_str();
        Box::pin(async move { Ok(matches.then_some(workspace)) })
    }
}

impl AutomationLease for DueLease {
    fn replace<'lease>(
        &'lease self,
        expected: &'lease AutomationRevision,
        bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            if state.1.to_string() != expected.as_str() {
                return Err(AgentError::AutomationConflict);
            }
            state.0 = Some(bytes.to_vec());
            state.1 += 1;
            Ok(AutomationRevision::from_host(state.1.to_string()))
        })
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

#[derive(Clone)]
struct RecordingTools {
    requests: Arc<Mutex<Vec<ToolRequest>>>,
    tools: Vec<Arc<dyn Tool>>,
}

impl RecordingTools {
    fn new(tools: Vec<Arc<dyn Tool>>) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            tools,
        }
    }

    fn scopes(&self) -> Vec<ToolScope> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| request.scope)
            .collect()
    }
}

impl ToolProvider for RecordingTools {
    fn tools<'a>(
        &'a self,
        request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        self.requests.lock().unwrap().push(request);
        let tools = self.tools.clone();
        Box::pin(async move { Ok(tools) })
    }
}

struct ProbeTool {
    name: &'static str,
    access: ToolAccess,
}

impl Tool for ProbeTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            self.name,
            "Test probe",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
        .with_access(self.access)
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            Ok(ToolOutput::text(if context.plan_active() {
                "true"
            } else {
                "false"
            }))
        })
    }
}

struct RecordingModel {
    turns: Arc<Mutex<VecDeque<Vec<providers::TextEvent>>>>,
    requests: Arc<Mutex<Vec<providers::TextRequest>>>,
}

impl RecordingModel {
    fn new(turns: Vec<Vec<providers::TextEvent>>) -> Self {
        Self {
            turns: Arc::new(Mutex::new(turns.into_iter().collect())),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn last_request(&self) -> providers::TextRequest {
        self.requests.lock().unwrap().last().cloned().unwrap()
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
        self.requests.lock().unwrap().push(request);
        let turns = self.turns.clone();
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            let events = turns.lock().unwrap().pop_front().unwrap_or_else(|| {
                vec![providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                }]
            });
            let stream: ModelEvents = Box::pin(stream::iter(events.into_iter().map(Ok)));
            Ok(stream)
        })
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
    WorkspaceId::parse("/tmp/agent-lifecycle-test").unwrap()
}

fn dependencies(
    model: Arc<dyn ModelStream>,
    resolver: Arc<dyn ModelResolver>,
    sessions: Arc<MemorySessions>,
    automations: Arc<dyn AutomationStore>,
    tools: Arc<dyn ToolProvider>,
) -> AgentDependencies {
    AgentDependencies::new(
        model,
        resolver,
        sessions,
        Arc::new(MemoryAttachments),
        Arc::new(ApprovingQuestions),
        Arc::new(EmptySkills),
        Arc::new(EmptyTeams),
        Arc::new(AcceptingAdmission),
        automations,
        Arc::new(FakeClock),
        tools,
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    })
}

fn default_dependencies(
    model: Arc<dyn ModelStream>,
    tools: Arc<dyn ToolProvider>,
) -> AgentDependencies {
    dependencies(
        model,
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        Arc::new(MemorySessions::new()),
        Arc::new(EmptyAutomations),
        tools,
    )
}

async fn prepared(
    runtime: &AgentRuntime,
    session: &SessionHandle,
    message: UserMessage,
) -> RunHandle {
    match runtime
        .send(session, message, RunOptions::new(selection()))
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        SendOutcome::Queued { .. } => panic!("unexpected queue"),
        _ => panic!("unexpected send outcome"),
    }
}

async fn run_message(
    runtime: &AgentRuntime,
    session: &SessionHandle,
    message: UserMessage,
) -> RunOutcome {
    let handle = prepared(runtime, session, message).await;
    handle.start().unwrap();
    handle.completion().await
}

fn tool_names(request: &providers::TextRequest) -> BTreeSet<String> {
    request.tools.iter().map(|tool| tool.name.clone()).collect()
}

fn session_lines(
    store: &MemorySessions,
    workspace: &WorkspaceId,
    file: &SessionFile,
) -> Vec<Value> {
    String::from_utf8(store.bytes(workspace, file))
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn stored_names(
    store: &MemorySessions,
    workspace: &WorkspaceId,
    file: &SessionFile,
) -> Vec<String> {
    session_lines(store, workspace, file)
        .into_iter()
        .filter(|line| line["customType"] == json!("session_info"))
        .filter_map(|line| line["data"]["name"].as_str().map(str::to_owned))
        .collect()
}

fn custom_entries<'a>(lines: &'a [Value], custom_type: &str) -> Vec<&'a Value> {
    lines
        .iter()
        .filter(|line| line["customType"] == json!(custom_type))
        .collect()
}

fn header(id: &str, parent: Option<&SessionFile>) -> String {
    let mut value = json!({
        "format": "openflow-session",
        "version": 1,
        "id": id,
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": workspace().as_str()
    });
    if let Some(parent) = parent {
        value["parentSession"] = json!(parent.as_str());
    }
    format!("{value}\n")
}

fn message(id: &str, _parent: Option<&str>, role: &str, content: &str) -> String {
    json!({
        "id": id,
        "timestamp": "2026-01-01T00:00:01.000Z",
        "item": {"role": role, "content": content}
    })
    .to_string()
        + "\n"
}

fn child_session(file: &SessionFile, parent: &SessionFile) -> Vec<u8> {
    let info = json!({
        "id": "info",
        "timestamp": "2026-01-01T00:00:01.000Z",
        "customType": "openflowSubAgentInfo",
        "data": {
            "file": file.as_str(),
            "runId": null,
            "parentFile": parent.as_str(),
            "name": "child",
            "task": "child task",
            "status": "running",
            "result": null,
            "providerId": null,
            "modelId": null,
            "thinkingLevel": null
        }
    });
    format!("{}{}\n", header("child-session", Some(parent)), info).into_bytes()
}

fn mention(id: &str, label: &str) -> AgentMention {
    AgentMention {
        id: id.to_owned(),
        label: label.to_owned(),
        source: MentionSource::Asset {
            path: format!("assets/{id}.png"),
        },
        data_type: "STRING".to_owned(),
        value: json!("value"),
    }
}

#[tokio::test]
async fn tool_scope_registers_builtins_per_run() {
    let workspace = workspace();
    let tools = Arc::new(RecordingTools::new(vec![Arc::new(ProbeTool {
        name: "hostProbe",
        access: ToolAccess::ReadOnly,
    })]));
    let store = Arc::new(MemorySessions::new());
    let model = Arc::new(RecordingModel::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        Arc::new(EmptyAutomations),
        tools.clone(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    assert!(matches!(
        run_message(&runtime, &session, UserMessage::new("main")).await,
        RunOutcome::Completed
    ));
    let main_names = tool_names(&model.last_request());
    for name in [
        "hostProbe",
        "exit_plan_mode",
        "getGoal",
        "updateGoal",
        "spawn_agent",
        "send_message",
        "wait_agent",
        "stop_agent",
        "list_agents",
        "requestInput",
        "manageAutomation",
        "update_plan",
    ] {
        assert!(main_names.contains(name), "main missing {name}");
    }
    assert!(!main_names.contains("exec_command"));
    assert!(!main_names.contains("apply_patch"));
    assert!(!main_names.contains("report"));
    assert_eq!(tools.scopes().last(), Some(&ToolScope::Main));

    let parent_file = session.file().clone();
    let child_file = SessionFile::parse("child-scope.jsonl").unwrap();
    store.insert(
        &workspace,
        child_file.as_str(),
        child_session(&child_file, &parent_file),
    );
    let child = runtime
        .open_session(workspace.clone(), Some(child_file))
        .await
        .unwrap();
    assert!(matches!(
        run_message(&runtime, &child, UserMessage::new("child")).await,
        RunOutcome::Completed
    ));
    let child_names = tool_names(&model.last_request());
    for name in [
        "hostProbe",
        "send_message",
        "wait_agent",
        "stop_agent",
        "list_agents",
        "report",
        "update_plan",
    ] {
        assert!(child_names.contains(name), "child missing {name}");
    }
    for name in [
        "exit_plan_mode",
        "getGoal",
        "updateGoal",
        "spawn_agent",
        "manageAutomation",
    ] {
        assert!(!child_names.contains(name), "child has {name}");
    }
    assert_eq!(tools.scopes().last(), Some(&ToolScope::Child));

    let compact = runtime
        .apply(
            &child,
            AgentCommand::Compact {
                instructions: None,
                options: RunOptions::new(selection()),
            },
        )
        .await;
    assert!(matches!(compact, Err(AgentError::InvalidCommand(_))));
    let start_goal = runtime
        .apply(
            &child,
            AgentCommand::StartGoal {
                id: "goal".to_owned(),
                revision: 1,
                options: RunOptions::new(selection()),
            },
        )
        .await;
    assert!(matches!(start_goal, Err(AgentError::InvalidCommand(_))));
}

#[tokio::test]
async fn duplicate_tool_names_fail_the_run() {
    for duplicate in [
        vec![Arc::new(ProbeTool {
            name: "spawn_agent",
            access: ToolAccess::ReadOnly,
        }) as Arc<dyn Tool>],
        vec![
            Arc::new(ProbeTool {
                name: "echo",
                access: ToolAccess::ReadOnly,
            }) as Arc<dyn Tool>,
            Arc::new(ProbeTool {
                name: "echo",
                access: ToolAccess::ReadOnly,
            }) as Arc<dyn Tool>,
        ],
    ] {
        let runtime = AgentRuntime::new(default_dependencies(
            Arc::new(RecordingModel::new(Vec::new())),
            Arc::new(RecordingTools::new(duplicate)),
        ))
        .unwrap();
        let session = runtime.open_session(workspace(), None).await.unwrap();
        let handle = prepared(&runtime, &session, UserMessage::new("run")).await;
        handle.start().unwrap();
        let outcome = handle.completion().await;
        match outcome {
            RunOutcome::Failed(error) => {
                assert_eq!(error.code(), "agent.tool_duplicate");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[tokio::test]
async fn plan_mode_is_inherited_by_child_run() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let parent_file = SessionFile::parse("parent.jsonl").unwrap();
    store.insert(
        &workspace,
        parent_file.as_str(),
        header("parent-session", None).into_bytes(),
    );
    let model = Arc::new(RecordingModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-probe".to_owned(),
                call_id: "probe-1".to_owned(),
                name: "hostProbe".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-probe".to_owned(),
                call_id: "probe-1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        }],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        Arc::new(EmptyAutomations),
        Arc::new(RecordingTools::new(vec![Arc::new(ProbeTool {
            name: "hostProbe",
            access: ToolAccess::ReadOnly,
        })])),
    ))
    .unwrap();
    let parent = runtime
        .open_session(workspace.clone(), Some(parent_file.clone()))
        .await
        .unwrap();
    runtime
        .apply(&parent, AgentCommand::Plan { enabled: true })
        .await
        .unwrap();
    let child_file = SessionFile::parse("child-plan.jsonl").unwrap();
    store.insert(
        &workspace,
        child_file.as_str(),
        child_session(&child_file, &parent_file),
    );
    let child = runtime
        .open_session(workspace.clone(), Some(child_file))
        .await
        .unwrap();
    assert!(matches!(
        run_message(&runtime, &child, UserMessage::new("child")).await,
        RunOutcome::Completed
    ));
    let (snapshot, _) = runtime.subscribe(&child).await.unwrap();
    let result = snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            MessagePart::Tool { call, .. } if call.name == "hostProbe" => call.result.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(result, "true");
}

#[tokio::test]
async fn naming_follows_triggers_and_truncates() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        Arc::new(EmptyAutomations),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let long_label = "y".repeat(70);
    let mention_one = "11111111-1111-4111-8111-111111111111";
    let mention_two = "22222222-2222-4222-8222-222222222222";
    let mention_three = "33333333-3333-4333-8333-333333333333";
    let cases = vec![
        (
            UserMessage::new("hello").with_automation(AutomationSource {
                task_id: "task".to_owned(),
                run_id: "run".to_owned(),
                name: "Nightly".to_owned(),
            }),
            Some("Nightly".to_owned()),
        ),
        (
            UserMessage::new("").with_attachments(vec![Attachment {
                name: "board.png".to_owned(),
                path: "assets/board.png".to_owned(),
                mime_type: "image/png".to_owned(),
            }]),
            Some("board.png".to_owned()),
        ),
        (
            UserMessage::new(format!("see {{{{mention:{mention_one}}}}}"))
                .with_mentions(vec![mention(mention_one, "主视觉")]),
            Some("see @主视觉".to_owned()),
        ),
        (
            UserMessage::new("/skill:workflow draw a cat"),
            Some("/skill:workflow draw a cat".to_owned()),
        ),
        (
            UserMessage::new(format!("{{{{mention:{mention_three}}}}}"))
                .with_mentions(vec![mention(mention_three, &long_label)]),
            Some(format!("@{}", "y".repeat(59))),
        ),
        (
            UserMessage::new("").with_mentions(vec![mention(
                "44444444-4444-4444-8444-444444444444",
                "画布引用",
            )]),
            Some("画布引用".to_owned()),
        ),
        (UserMessage::new("plain hello"), None),
    ];
    for (message, expected) in cases {
        let session = runtime.open_session(workspace.clone(), None).await.unwrap();
        assert!(matches!(
            run_message(&runtime, &session, message).await,
            RunOutcome::Completed
        ));
        let names = stored_names(&store, &workspace, session.file());
        match expected {
            Some(expected) => assert_eq!(names, vec![expected]),
            None => assert!(names.is_empty()),
        }
    }
    let plain = runtime.open_session(workspace.clone(), None).await.unwrap();
    run_message(&runtime, &plain, UserMessage::new("first")).await;
    run_message(
        &runtime,
        &plain,
        UserMessage::new(format!("see {{{{mention:{mention_two}}}}}"))
            .with_mentions(vec![mention(mention_two, "later")]),
    )
    .await;
    assert!(stored_names(&store, &workspace, plain.file()).is_empty());
}

#[tokio::test]
async fn thinking_effort_records_model_default_and_explicit_off() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let model = Arc::new(RecordingModel::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        Arc::new(EmptyAutomations),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let handle = match runtime
        .send(
            &session,
            UserMessage::new("default"),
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
    let lines = session_lines(&store, &workspace, session.file());
    let reasoning = custom_entries(&lines, "openflowReasoning");
    assert_eq!(reasoning.len(), 1);
    assert!(reasoning[0]["data"]["thinkingLevel"].is_null());
    let changes = custom_entries(&lines, "thinking_level_change");
    assert_eq!(changes[0]["data"]["thinkingLevel"], json!("default"));
    assert_eq!(model.last_request().thinking, None);

    let off = runtime.open_session(workspace.clone(), None).await.unwrap();
    let mut off_selection = selection();
    off_selection.thinking_level = Some(providers::ThinkingLevel::Off);
    let handle = match runtime
        .send(
            &off,
            UserMessage::new("off"),
            RunOptions::new(off_selection),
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
    let lines = session_lines(&store, &workspace, off.file());
    let reasoning = custom_entries(&lines, "openflowReasoning");
    assert_eq!(reasoning[0]["data"]["thinkingLevel"], json!("off"));
    let changes = custom_entries(&lines, "thinking_level_change");
    assert_eq!(changes[0]["data"]["thinkingLevel"], json!("off"));
    assert_eq!(
        model.last_request().thinking,
        Some(providers::ThinkingLevel::Off)
    );

    let low = runtime.open_session(workspace.clone(), None).await.unwrap();
    let mut low_selection = selection();
    low_selection.thinking_level = Some(providers::ThinkingLevel::Low);
    let handle = match runtime
        .send(
            &low,
            UserMessage::new("low"),
            RunOptions::new(low_selection),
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
    let lines = session_lines(&store, &workspace, low.file());
    let reasoning = custom_entries(&lines, "openflowReasoning");
    assert_eq!(reasoning[0]["data"]["thinkingLevel"], json!("low"));
}

#[tokio::test]
async fn explicit_compaction_on_empty_branch_is_rejected() {
    let runtime = AgentRuntime::new(default_dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = runtime
        .apply(
            &session,
            AgentCommand::Compact {
                instructions: None,
                options: RunOptions::new(selection()),
            },
        )
        .await;
    assert!(matches!(outcome, Err(AgentError::NothingToCompact)));
}

#[tokio::test]
async fn closed_sessions_reopen_and_reject_new_runs() {
    let runtime = AgentRuntime::new(default_dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let workspace = workspace();
    let session = runtime.open_session(workspace.clone(), None).await.unwrap();
    let file = session.file().clone();
    assert!(matches!(
        run_message(&runtime, &session, UserMessage::new("before close")).await,
        RunOutcome::Completed
    ));
    runtime.close_session(&session).await.unwrap();
    assert!(matches!(
        runtime
            .send(
                &session,
                UserMessage::new("after close"),
                RunOptions::new(selection())
            )
            .await,
        Err(AgentError::SessionNotFound)
    ));
    assert!(matches!(
        runtime.subscribe(&session).await,
        Err(AgentError::SessionNotFound)
    ));
    assert!(matches!(
        runtime.close_session(&session).await,
        Err(AgentError::SessionNotFound)
    ));
    let reopened = runtime.open_session(workspace, Some(file)).await.unwrap();
    let (snapshot, _) = runtime.subscribe(&reopened).await.unwrap();
    assert_eq!(snapshot.messages.len(), 1);
    assert!(!snapshot.readonly);
}

#[tokio::test]
async fn terminal_runs_are_released_after_handles_drop() {
    let runtime = AgentRuntime::new(default_dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, UserMessage::new("run")).await;
    let run_id = handle.id().clone();
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    assert!(runtime.stop(&run_id).await.is_ok());
    drop(handle);
    assert!(matches!(
        runtime.stop(&run_id).await,
        Err(AgentError::RunNotFound)
    ));
    runtime.close_session(&session).await.unwrap();
    assert!(matches!(
        runtime.stop(&run_id).await,
        Err(AgentError::RunNotFound)
    ));
}

#[tokio::test]
async fn many_runs_are_pruned() {
    let runtime = AgentRuntime::new(default_dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let mut run_ids = Vec::new();
    for index in 0..8 {
        let handle = prepared(&runtime, &session, UserMessage::new(format!("run {index}"))).await;
        run_ids.push(handle.id().clone());
        handle.start().unwrap();
        assert!(matches!(handle.completion().await, RunOutcome::Completed));
        drop(handle);
    }
    for run_id in run_ids {
        assert!(matches!(
            runtime.stop(&run_id).await,
            Err(AgentError::RunNotFound)
        ));
    }
}

#[tokio::test]
async fn close_session_waits_for_the_active_run() {
    let model = Arc::new(BlockingModel {
        started: Arc::new(tokio::sync::Notify::new()),
        release: Arc::new(tokio::sync::Notify::new()),
    });
    let runtime = AgentRuntime::new(default_dependencies(
        model.clone(),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let (_, mut events) = runtime.subscribe(&session).await.unwrap();
    let handle = prepared(&runtime, &session, UserMessage::new("block")).await;
    let run_id = handle.id().clone();
    handle.start().unwrap();
    tokio::time::timeout(Duration::from_secs(1), model.started.notified())
        .await
        .unwrap();
    let closing = {
        let runtime = runtime.clone();
        let session = session.clone();
        tokio::spawn(async move { runtime.close_session(&session).await })
    };
    tokio::task::yield_now().await;
    assert!(!closing.is_finished());
    model.release.notify_one();
    closing.await.unwrap().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    assert!(matches!(
        runtime.stop(&run_id).await,
        Err(AgentError::RunNotFound)
    ));
    let mut done = false;
    while let Some(delivery) = events.next().await {
        if matches!(
            delivery,
            SessionDelivery::Event {
                event: AgentEvent::Done {
                    outcome: RunOutcome::Completed,
                    ..
                },
                ..
            }
        ) {
            done = true;
            break;
        }
    }
    assert!(done);
}

#[tokio::test]
async fn close_session_cancels_a_prepared_run() {
    let runtime = AgentRuntime::new(default_dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let handle = prepared(&runtime, &session, UserMessage::new("prepared")).await;
    let run_id = handle.id().clone();
    runtime.close_session(&session).await.unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Cancelled));
    assert!(matches!(
        runtime.stop(&run_id).await,
        Err(AgentError::RunNotFound)
    ));
}

#[tokio::test]
async fn corrupted_sessions_open_read_only() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let file = SessionFile::parse("broken.jsonl").unwrap();
    let mut bytes = header("broken-session", None).into_bytes();
    bytes.extend(message("u", None, "user", "kept").into_bytes());
    bytes.extend(b"{\"id\":\"v\",\"timestamp\":\"2026-01-01T00:00:02.000Z\",\"item\":\n");
    store.insert(&workspace, file.as_str(), bytes.clone());
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        Arc::new(EmptyAutomations),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime
        .open_session(workspace.clone(), Some(file.clone()))
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(snapshot.readonly);
    assert_eq!(snapshot.messages.len(), 1);
    let outcome = runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "renamed".to_owned(),
                expected: None,
            },
        )
        .await;
    assert!(matches!(outcome, Err(AgentError::SessionInvalid)));
    assert_eq!(store.bytes(&workspace, &file), bytes);
}

#[tokio::test]
async fn sessions_with_a_torn_final_line_stay_writable() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let file = SessionFile::parse("torn.jsonl").unwrap();
    let mut confirmed = header("torn-session", None).into_bytes();
    confirmed.extend(message("u", None, "user", "kept").into_bytes());
    let mut bytes = confirmed.clone();
    bytes.extend(b"{\"id\":\"v\",\"timestamp\":\"2026-01-01T00:00:02.000Z\",\"item\":");
    store.insert(&workspace, file.as_str(), bytes);
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(RecordingModel::new(Vec::new())),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        Arc::new(EmptyAutomations),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime
        .open_session(workspace.clone(), Some(file.clone()))
        .await
        .unwrap();
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert!(!snapshot.readonly);
    assert_eq!(snapshot.messages.len(), 1);
    runtime
        .apply(
            &session,
            AgentCommand::Rename {
                name: "renamed".to_owned(),
                expected: None,
            },
        )
        .await
        .unwrap();
    let stored = store.bytes(&workspace, &file);
    let appended = stored.strip_prefix(confirmed.as_slice()).unwrap();
    let record: Value = serde_json::from_slice(appended).unwrap();
    assert_eq!(record["customType"], "session_info");
}

fn due_automations(workspace: &WorkspaceId) -> Arc<DueAutomations> {
    let record = json!([
        {
            "directory": workspace.as_str(),
            "manual": true,
            "task": {
                "id": "00000000-0000-4000-8000-000000000001",
                "revision": 1,
                "name": "Scheduled",
                "prompt": "run",
                "schedule": {"kind": "interval", "everySeconds": 300},
                "providerId": "provider",
                "modelId": "model",
                "thinkingLevel": "low",
                "enabled": true,
                "createdAt": 1,
                "nextRunAt": null,
                "runs": []
            }
        }
    ]);
    Arc::new(DueAutomations {
        state: Arc::new(Mutex::new((Some(serde_json::to_vec(&record).unwrap()), 0))),
        workspace: workspace.clone(),
    })
}

fn tool_turn(name: &str, arguments: Value) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::ToolCallStarted {
            block_id: format!("block-{name}"),
            call_id: format!("call-{name}"),
            name: name.to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: format!("block-{name}"),
            call_id: format!("call-{name}"),
            arguments,
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::ToolCalls,
        },
    ]
}

struct AskTool;

impl Tool for AskTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "hostAsk",
            "Asks the user",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
        )
        .with_access(ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let request = QuestionRequest::new(
                context.run_id.clone(),
                context.session.clone(),
                "title",
                "question",
            );
            context
                .questions
                .ask(request, context.cancel.clone())
                .await?;
            Ok(ToolOutput::text("answered"))
        })
    }
}

#[derive(Default)]
struct ScopeRecordingHost {
    scopes: Mutex<Vec<ToolScope>>,
}

impl ExecutionHost for ScopeRecordingHost {
    fn environment<'a>(
        &'a self,
        request: ExecutionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ExecutionEnvironment, AgentError>> {
        self.scopes.lock().unwrap().push(request.scope);
        Box::pin(async { Err(AgentError::SandboxUnavailable) })
    }

    fn files<'a>(
        &'a self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>> {
        Box::pin(async { Err(AgentError::SandboxUnavailable) })
    }

    fn supports_managed_patch(&self) -> bool {
        true
    }

    fn check_managed_paths<'a>(
        &'a self,
        request: ExecutionRequest,
        _paths: Vec<String>,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<(), AgentError>> {
        self.scopes.lock().unwrap().push(request.scope);
        Box::pin(async { Err(AgentError::SandboxUnavailable) })
    }
}

async fn tool_status(runtime: &AgentRuntime, session: &SessionHandle, name: &str) -> ToolStatus {
    let (snapshot, _) = runtime.subscribe(session).await.unwrap();
    snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            MessagePart::Tool { call, .. } if call.name == name => Some(call.status),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn scheduled_run_children_stay_unattended() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let model = Arc::new(RecordingModel::new(vec![
        tool_turn("spawn_agent", json!({"name": "child", "task": "child task"})),
        tool_turn("hostAsk", json!({})),
        tool_turn(
            "apply_patch",
            json!({"patch": "*** Begin Patch\n*** Add File: note.txt\n+text\n*** End Patch"}),
        ),
    ]));
    let tools = Arc::new(RecordingTools::new(vec![Arc::new(AskTool)]));
    let host = Arc::new(ScopeRecordingHost::default());
    let admission = Arc::new(RecordingAdmission::default());
    let mut dependencies = dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store.clone(),
        due_automations(&workspace),
        tools.clone(),
    )
    .with_execution_host(host.clone());
    dependencies.admission = admission.clone();
    let runtime = AgentRuntime::new(dependencies).unwrap();
    runtime.start_automations().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while model.requests.lock().unwrap().len() < 5 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    runtime
        .stop_automations(Duration::from_secs(5))
        .await
        .unwrap();

    let runs = admission.runs.lock().unwrap().clone();
    assert_eq!(runs.len(), 2);
    assert!(matches!(runs[1].source, RunSource::SubAgent { .. }));
    assert!(runs.iter().all(|run| run.scheduled));

    let child_file = store
        .list(workspace.clone())
        .await
        .unwrap()
        .into_iter()
        .map(|listing| listing.file)
        .find(|file| {
            let lines = session_lines(&store, &workspace, file);
            custom_entries(&lines, "openflowSubAgentInfo")
                .iter()
                .any(|entry| entry["data"]["scheduled"] == json!(true))
        })
        .expect("scheduled child session");
    let child = runtime
        .open_session(workspace.clone(), Some(child_file))
        .await
        .unwrap();
    assert_eq!(
        tool_status(&runtime, &child, "hostAsk").await,
        ToolStatus::Error
    );
    assert!(tools.scopes().contains(&ToolScope::Child));
    let scopes = host.scopes.lock().unwrap().clone();
    assert!(!scopes.is_empty());
    assert!(scopes.iter().all(|scope| *scope == ToolScope::Scheduled));
}

#[tokio::test]
async fn unattended_child_wakes_its_parent_as_unattended() {
    let workspace = workspace();
    let store = Arc::new(MemorySessions::new());
    let parent_file = SessionFile::parse("unattended-parent.jsonl").unwrap();
    let child_file = SessionFile::parse("unattended-child.jsonl").unwrap();
    let mut child_info: Value =
        serde_json::from_slice::<Value>(
            child_session(&child_file, &parent_file)
                .split(|byte| *byte == b'\n')
                .nth(1)
                .unwrap(),
        )
        .unwrap();
    let mut parent_record = child_info.clone();
    parent_record["customType"] = json!("openflowSubAgent");
    child_info["data"]["scheduled"] = json!(true);
    store.insert(
        &workspace,
        parent_file.as_str(),
        format!("{}{parent_record}\n", header("parent-session", None)).into_bytes(),
    );
    store.insert(
        &workspace,
        child_file.as_str(),
        format!(
            "{}{child_info}\n",
            header("child-session", Some(&parent_file))
        )
        .into_bytes(),
    );
    let model = Arc::new(RecordingModel::new(vec![
        tool_turn(
            "send_message",
            json!({"target": parent_file.as_str(), "content": "continue"}),
        ),
        tool_turn("hostAsk", json!({})),
    ]));
    let tools = Arc::new(RecordingTools::new(vec![Arc::new(AskTool)]));
    let admission = Arc::new(RecordingAdmission::default());
    let mut dependencies = dependencies(
        model,
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        store,
        Arc::new(EmptyAutomations),
        tools.clone(),
    );
    dependencies.admission = admission.clone();
    let runtime = AgentRuntime::new(dependencies).unwrap();
    let child = runtime
        .open_session(workspace.clone(), Some(child_file))
        .await
        .unwrap();
    let handle = prepared(&runtime, &child, UserMessage::new("child")).await;
    assert_eq!(handle.scope(), ToolScope::Scheduled);
    handle.start().unwrap();
    assert!(matches!(handle.completion().await, RunOutcome::Completed));
    let runs = admission.runs.lock().unwrap().clone();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].source, RunSource::User);
    assert!(runs[0].scheduled);
    let parent = runtime
        .open_session(workspace, Some(parent_file))
        .await
        .unwrap();
    assert_eq!(
        tool_status(&runtime, &parent, "hostAsk").await,
        ToolStatus::Error
    );
    assert!(tools.scopes().contains(&ToolScope::Scheduled));
    assert!(!tools.scopes().contains(&ToolScope::Main));
}

#[tokio::test]
async fn scheduled_runs_request_scheduled_tools() {
    let workspace = workspace();
    let automations = due_automations(&workspace);
    let tools = Arc::new(RecordingTools::new(vec![Arc::new(ProbeTool {
        name: "hostProbe",
        access: ToolAccess::ReadOnly,
    })]));
    let model = Arc::new(RecordingModel::new(Vec::new()));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(FixedResolver {
            selection: selection(),
        }),
        Arc::new(MemorySessions::new()),
        automations,
        tools.clone(),
    ))
    .unwrap();
    runtime.start_automations().await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if tools.scopes().contains(&ToolScope::Scheduled)
                && !model.requests.lock().unwrap().is_empty()
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    runtime
        .stop_automations(Duration::from_secs(5))
        .await
        .unwrap();
    let names = tool_names(&model.last_request());
    for name in [
        "hostProbe",
        "getGoal",
        "updateGoal",
        "spawn_agent",
        "send_message",
        "wait_agent",
        "stop_agent",
        "list_agents",
    ] {
        assert!(names.contains(name), "scheduled missing {name}");
    }
    for name in ["exit_plan_mode", "followup_task", "interrupt_agent"] {
        assert!(!names.contains(name), "scheduled has {name}");
    }
    assert!(!names.contains("report"));
    assert!(!names.contains("manageAutomation"));
}

#[tokio::test]
async fn main_requests_carry_the_conversation_session_id() {
    let model = Arc::new(RecordingModel::new(Vec::new()));
    let runtime = AgentRuntime::new(default_dependencies(
        model.clone(),
        Arc::new(RecordingTools::new(Vec::new())),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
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
    let requests = model.requests.lock().unwrap();
    assert!(!requests.is_empty());
    assert!(requests.iter().all(|request| {
        request.session_id.as_deref() == Some(session.session_id().as_str())
    }));
}
