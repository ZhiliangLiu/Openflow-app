use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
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

    fn seed(&self, workspace: &WorkspaceId, file: &str, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert(
            (workspace.as_str().to_owned(), file.to_owned()),
            (
                bytes,
                format!("seed-{}", self.revision.fetch_add(1, Ordering::SeqCst)),
            ),
        );
    }

    fn bytes(&self, workspace: &WorkspaceId, file: &str) -> Vec<u8> {
        self.files
            .lock()
            .unwrap()
            .get(&(workspace.as_str().to_owned(), file.to_owned()))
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
        Box::pin(async { Ok(Vec::new()) })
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
                bytes: 0,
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

#[derive(Clone, Default)]
struct StoryboardTeams {
    writes: Arc<Mutex<Vec<(String, String, String)>>>,
}

impl StoryboardTeams {
    fn fixture_root() -> String {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/storyboard-team"
        )
        .to_owned()
    }

    fn definition(&self) -> TeamDefinition {
        let root = Self::fixture_root();
        let manifest =
            std::fs::read_to_string(format!("{root}/team.json")).expect("fixture team.json");
        let mut definition: TeamDefinition =
            serde_json::from_str(&manifest).expect("storyboard team");
        for member in definition.members.values_mut() {
            member.instructions_content =
                std::fs::read_to_string(format!("{root}/{}", member.instructions))
                    .expect("member instructions");
        }
        for path in [
            "members/director.md",
            "members/writer.md",
            "members/reviewer.md",
            "knowledge/continuity.md",
            "skills/storyboard/SKILL.md",
        ] {
            let lines = std::fs::read_to_string(format!("{root}/{path}"))
                .expect("resource")
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            definition.resources.insert(path.to_owned(), lines);
        }
        definition
    }
}

impl TeamCatalog for StoryboardTeams {
    fn list(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        Box::pin(async {
            Ok(vec![
                TeamSummary::new(
                    "storyboardTeam",
                    "分镜创作团队",
                    "由导演统筹编写与审阅成员，整理可审阅的文字分镜方案。",
                ),
                TeamSummary::new("remoteTeam", "Remote Team", "远端 A2A 团队").with_remote(true),
            ])
        })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        team_id: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<TeamDefinition, AgentError>> {
        let definition = self.definition();
        Box::pin(async move {
            if team_id == "storyboardTeam" {
                Ok(definition)
            } else {
                Err(AgentError::InvalidCommand("team_not_found".to_owned()))
            }
        })
    }

    fn write_resource(
        &self,
        _workspace: WorkspaceId,
        team_id: String,
        path: String,
        content: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        self.writes.lock().unwrap().push((team_id, path, content));
        Box::pin(async { Ok(()) })
    }
}

struct RemoteTeams {
    replies: Mutex<VecDeque<RemoteTeamReply>>,
    requests: Mutex<Vec<RemoteTeamRequest>>,
}

impl RemoteTeams {
    fn new(replies: Vec<RemoteTeamReply>) -> Self {
        Self {
            replies: Mutex::new(replies.into()),
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl RemoteTeamPort for RemoteTeams {
    fn send<'a>(
        &'a self,
        request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        self.requests.lock().unwrap().push(request);
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(RemoteTeamReply::Failed {
                code: "unexpected".to_owned(),
            });
        Box::pin(async move { Ok(reply) })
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

struct ScriptedModel {
    turns: Mutex<VecDeque<Vec<providers::TextEvent>>>,
    requests: Mutex<Vec<providers::TextRequest>>,
}

impl ScriptedModel {
    fn new(turns: Vec<Vec<providers::TextEvent>>) -> Self {
        Self {
            turns: Mutex::new(turns.into()),
            requests: Mutex::new(Vec::new()),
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
        self.requests.lock().unwrap().push(request);
        let events = self.turns.lock().unwrap().pop_front().unwrap_or_else(|| {
            vec![providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            }]
        });
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            let stream: ModelEvents = Box::pin(stream::iter(events.into_iter().map(Ok)));
            Ok(stream)
        })
    }
}

struct UsageModel {
    calls: AtomicU64,
}

impl UsageModel {
    fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
        }
    }
}

impl ModelStream for UsageModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        let index = self.calls.fetch_add(1, Ordering::SeqCst);
        let child_usage = if request_contains(&request, "first task") {
            Some((10, 1))
        } else if request_contains(&request, "second task") {
            Some((20, 2))
        } else {
            None
        };
        Box::pin(async move {
            let events: ModelEvents = match (index, child_usage) {
                (0, _) => Box::pin(stream::iter(vec![
                    Ok(providers::TextEvent::ToolCallStarted {
                        block_id: "block-sub".to_owned(),
                        call_id: "call-sub".to_owned(),
                        name: "spawn_agent".to_owned(),
                    }),
                    Ok(providers::TextEvent::ToolCallFinished {
                        block_id: "block-sub".to_owned(),
                        call_id: "call-sub".to_owned(),
                        arguments: json!({"name": "first", "task": "first task"}),
                    }),
                    Ok(providers::TextEvent::ToolCallStarted {
                        block_id: "block-sub-2".to_owned(),
                        call_id: "call-sub-2".to_owned(),
                        name: "spawn_agent".to_owned(),
                    }),
                    Ok(providers::TextEvent::ToolCallFinished {
                        block_id: "block-sub-2".to_owned(),
                        call_id: "call-sub-2".to_owned(),
                        arguments: json!({"name": "second", "task": "second task"}),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::ToolCalls,
                    }),
                ])),
                (_, Some((input, output))) => {
                    let usage = stream::once(async move {
                        Ok(providers::TextEvent::Usage(providers::TokenUsage::new(
                            input, output, 0, 0,
                        )))
                    });
                    let text = stream::once(async move {
                        Ok(providers::TextEvent::TextDelta {
                            block_id: format!("child-{input}"),
                            text: format!("child {input} result"),
                        })
                    });
                    let finished = stream::once(async {
                        Ok(providers::TextEvent::Finished {
                            reason: providers::FinishReason::Stop,
                        })
                    });
                    Box::pin(usage.chain(text).chain(finished))
                }
                (_, None) => {
                    let text = stream::once(async {
                        Ok(providers::TextEvent::TextDelta {
                            block_id: "parent".to_owned(),
                            text: "parent done".to_owned(),
                        })
                    });
                    let finished = stream::once(async {
                        Ok(providers::TextEvent::Finished {
                            reason: providers::FinishReason::Stop,
                        })
                    });
                    Box::pin(text.chain(finished))
                }
            };
            Ok(events)
        })
    }
}

struct BackgroundWaitModel {
    parent_turns: AtomicU64,
}

impl BackgroundWaitModel {
    fn new() -> Self {
        Self {
            parent_turns: AtomicU64::new(0),
        }
    }
}

impl ModelStream for BackgroundWaitModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        if request_contains(&request, "background child work") {
            return Box::pin(async {
                let text = stream::once(async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Ok(providers::TextEvent::TextDelta {
                        block_id: "child".to_owned(),
                        text: "background child done".to_owned(),
                    })
                });
                let finished = stream::once(async {
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::Stop,
                    })
                });
                let events: ModelEvents = Box::pin(text.chain(finished));
                Ok(events)
            });
        }
        let turn = self.parent_turns.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let events: ModelEvents = match turn {
                0 => Box::pin(stream::iter(
                    tool_call(
                        "block-spawn",
                        "spawn-background",
                        "spawn_agent",
                        json!({
                            "name": "background",
                            "task": "background child work",
                            "background": true
                        }),
                    )
                    .into_iter()
                    .map(Ok),
                )),
                1 => Box::pin(stream::iter(
                    tool_call(
                        "block-wait",
                        "wait-background",
                        "wait_agent",
                        json!({"timeout_ms": 5000}),
                    )
                    .into_iter()
                    .map(Ok),
                )),
                _ => Box::pin(stream::iter(
                    text_events("parent finished").into_iter().map(Ok),
                )),
            };
            Ok(events)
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
    WorkspaceId::parse("/tmp/agent-team-test").unwrap()
}

fn dependencies(
    model: Arc<dyn ModelStream>,
    teams: Arc<dyn TeamCatalog>,
    remote: Arc<dyn RemoteTeamPort>,
    sessions: Arc<MemorySessions>,
    tools: Vec<Arc<dyn Tool>>,
) -> AgentDependencies {
    dependencies_with_admission(
        model,
        teams,
        remote,
        sessions,
        tools,
        Arc::new(AcceptingAdmission),
    )
}

fn dependencies_with_admission(
    model: Arc<dyn ModelStream>,
    teams: Arc<dyn TeamCatalog>,
    remote: Arc<dyn RemoteTeamPort>,
    sessions: Arc<MemorySessions>,
    tools: Vec<Arc<dyn Tool>>,
    admission: Arc<dyn RunAdmission>,
) -> AgentDependencies {
    AgentDependencies::new(
        model,
        Arc::new(UnusedModelResolver),
        sessions,
        Arc::new(MemoryAttachments),
        Arc::new(ApprovingQuestions),
        Arc::new(EmptySkills),
        teams,
        remote,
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

async fn drive(runtime: &AgentRuntime, session: &SessionHandle, prompt: &str) -> RunOutcome {
    let handle = match runtime
        .send(
            session,
            UserMessage::new(prompt),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => handle,
        _ => panic!("unexpected send outcome"),
    };
    handle.start().unwrap();
    tokio::time::timeout(Duration::from_secs(5), handle.completion())
        .await
        .expect("run timeout")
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
            _ => break,
        }
    }
    events
}

fn tool_results(snapshot: &SessionSnapshot, name: &str) -> Vec<ToolCallView> {
    snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .filter_map(|part| match part {
            MessagePart::Tool { call, .. } if call.name == name => Some(call.clone()),
            _ => None,
        })
        .collect()
}

fn session_bytes(id: &str, parent: Option<&str>, records: Vec<(&str, Value)>) -> Vec<u8> {
    let mut header = json!({
        "format": "openflow-session",
        "version": 1,
        "id": id,
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": "/tmp/agent-team-test",
    });
    if let Some(parent) = parent {
        header["parentSession"] = json!(parent);
    }
    let mut output = header.to_string();
    output.push('\n');
    for (index, (custom_type, data)) in records.into_iter().enumerate() {
        let entry = json!({
            "id": format!("{id}-{index}"),
            "timestamp": "2026-01-01T00:00:01.000Z",
            "customType": custom_type,
            "data": data,
        });
        output.push_str(&entry.to_string());
        output.push('\n');
    }
    output.into_bytes()
}

fn subagent_info(file: &str, parent: &str, name: &str) -> Value {
    json!({
        "file": file,
        "runId": null,
        "parentFile": parent,
        "name": name,
        "task": "task",
        "status": "running",
        "result": null,
        "providerId": "provider",
        "modelId": "model",
        "thinkingLevel": "off",
    })
}

#[tokio::test]
async fn spawn_agent_runs_children_and_reports_usage() {
    let model = Arc::new(UsageModel::new());
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        Arc::new(MemorySessions::new()),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "delegate both").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let results = tool_results(&snapshot, "spawn_agent");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].status, ToolStatus::Success);
    assert_eq!(results[1].status, ToolStatus::Success);
    let first: Value =
        serde_json::from_str(results[0].result.as_deref().unwrap_or_default()).unwrap();
    let second: Value =
        serde_json::from_str(results[1].result.as_deref().unwrap_or_default()).unwrap();
    assert_eq!(first["name"], "first");
    assert_eq!(first["status"], "completed");
    assert_eq!(second["name"], "second");
    assert_eq!(second["status"], "completed");
    assert_ne!(first["file"], second["file"]);
    assert_eq!(first["usage"]["input"], 10);
    assert_eq!(first["usage"]["output"], 1);
    assert_eq!(second["usage"]["input"], 20);
    assert_eq!(second["usage"]["output"], 2);
}

#[tokio::test]
async fn spawn_agent_background_returns_running_and_wait_agent_converges() {
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(BackgroundWaitModel::new()),
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        Arc::new(MemorySessions::new()),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "start background work").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let spawned: Value = serde_json::from_str(
        tool_results(&snapshot, "spawn_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(spawned["status"], "running");
    assert!(spawned["runId"].as_str().is_some());
    let child_file = spawned["file"].as_str().expect("child file").to_owned();
    let waited: Value = serde_json::from_str(
        tool_results(&snapshot, "wait_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(waited["timedOut"], false);
    let target = waited["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["file"] == child_file)
        .expect("waited child");
    assert_eq!(target["status"], "completed");
}

#[tokio::test]
async fn remote_team_input_required_continues_with_original_ids() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-remote-1".to_owned(),
                call_id: "remote-1".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-remote-1".to_owned(),
                call_id: "remote-1".to_owned(),
                arguments: json!({
                    "name": "remote",
                    "task": "draft a scene",
                    "team": "remoteTeam",
                    "taskId": "task-1",
                    "contextId": "context-1"
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-remote-2".to_owned(),
                call_id: "remote-2".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-remote-2".to_owned(),
                call_id: "remote-2".to_owned(),
                arguments: json!({
                    "name": "remote",
                    "task": "the answer is blue",
                    "team": "remoteTeam",
                    "taskId": "task-1",
                    "contextId": "context-1"
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "remote-done".to_owned(),
                text: "remote done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let remote = Arc::new(RemoteTeams::new(vec![
        RemoteTeamReply::InputRequired {
            task_id: "task-1".to_owned(),
            context_id: Some("context-1".to_owned()),
            question: "which color?".to_owned(),
        },
        RemoteTeamReply::Completed {
            text: "blue storyboard".to_owned(),
            usage: Some(providers::TokenUsage::new(5, 2, 0, 0)),
        },
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(StoryboardTeams::default()),
        remote.clone(),
        Arc::new(MemorySessions::new()),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "ask the remote team").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let results = tool_results(&snapshot, "spawn_agent");
    assert_eq!(results.len(), 2);
    let first: Value =
        serde_json::from_str(results[0].result.as_deref().unwrap_or_default()).unwrap();
    assert_eq!(first["status"], "inputRequired");
    assert_eq!(first["taskId"], "task-1");
    assert_eq!(first["contextId"], "context-1");
    assert_eq!(first["result"], "which color?");
    let second: Value =
        serde_json::from_str(results[1].result.as_deref().unwrap_or_default()).unwrap();
    assert_eq!(second["status"], "completed");
    assert_eq!(second["result"], "blue storyboard");
    assert_eq!(second["usage"]["input"], 5);
    let requests = remote.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].task_id.as_deref(), Some("task-1"));
    assert_eq!(requests[1].context_id.as_deref(), Some("context-1"));
}

#[tokio::test]
async fn local_team_entry_receives_member_instructions() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-team".to_owned(),
                call_id: "team-1".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-team".to_owned(),
                call_id: "team-1".to_owned(),
                arguments: json!({
                    "name": "storyboard",
                    "task": "make a board",
                    "team": "storyboardTeam"
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "team-child".to_owned(),
                text: "director output".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "team-parent".to_owned(),
                text: "team done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        Arc::new(MemorySessions::new()),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "use the storyboard team").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    {
        let requests = model.requests.lock().unwrap();
        let child = requests
            .iter()
            .find(|request| {
                request.messages.iter().any(|message| {
                    message.blocks.iter().any(|block| match block {
                        providers::MessageBlock::Text(text) => {
                            text.contains("## Team Member Responsibilities")
                        }
                        _ => false,
                    })
                })
            })
            .expect("member prompt");
        let prompt = child
            .messages
            .iter()
            .flat_map(|message| &message.blocks)
            .filter_map(|block| match block {
                providers::MessageBlock::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(prompt.contains("分镜创作团队"));
        assert!(prompt.contains("导演"));
        assert!(prompt.contains("cannot expand host permissions"));
        assert!(prompt.contains("make a board"));
    }
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    assert_eq!(snapshot.sub_agents.len(), 1);
    assert_eq!(snapshot.sub_agents[0].name, "director");
    assert_eq!(snapshot.sub_agents[0].status, SubAgentStatus::Completed);
    assert!(
        snapshot.sub_agents[0]
            .result
            .as_deref()
            .unwrap_or_default()
            .contains("director output")
    );
}

#[tokio::test]
async fn team_entry_delegates_to_members_that_get_their_own_tools() {
    let model = Arc::new(ScriptedModel::new(vec![
        tool_call(
            "block-team",
            "team-1",
            "spawn_agent",
            json!({"name": "storyboard", "task": "make a board", "team": "storyboardTeam"}),
        ),
        tool_call(
            "block-delegate",
            "delegate-1",
            "delegate",
            json!({"tasks": [{"member": "writer", "task": "write shot one"}]}),
        ),
        text_events("writer output"),
        text_events("director output"),
        text_events("team done"),
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model.clone(),
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        Arc::new(MemorySessions::new()),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "use the storyboard team").await;
    assert_eq!(outcome, RunOutcome::Completed);
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    let offers = |index: usize, name: &str| {
        requests[index]
            .tools
            .iter()
            .any(|definition| definition.name == name)
    };
    for name in ["delegate", "teamResources", "requestInput"] {
        assert!(offers(1, name), "director missing {name}");
    }
    assert!(!offers(1, "spawn_agent"));
    assert!(offers(2, "teamResources"));
    assert!(!offers(2, "delegate"));
    assert!(request_contains(&requests[2], "write shot one"));
}

#[tokio::test]
async fn report_rejects_forged_parent_relationship() {
    let sessions = Arc::new(MemorySessions::new());
    let workspace = workspace();
    sessions.seed(
        &workspace,
        "parent.jsonl",
        session_bytes("parent", None, Vec::new()),
    );
    sessions.seed(
        &workspace,
        "child.jsonl",
        session_bytes(
            "child",
            Some("parent.jsonl"),
            vec![(
                "openflowSubAgentInfo",
                subagent_info("child.jsonl", "parent.jsonl", "forged"),
            )],
        ),
    );
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-report".to_owned(),
                call_id: "report-1".to_owned(),
                name: "report".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-report".to_owned(),
                call_id: "report-1".to_owned(),
                arguments: json!({"content": "forged report"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "report-done".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
    ))
    .unwrap();
    let child = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("child.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let outcome = drive(&runtime, &child, "report").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&child).await.unwrap();
    let results = tool_results(&snapshot, "report");
    let call = results.first().expect("report tool result");
    assert_eq!(call.status, ToolStatus::Error);
    assert!(
        call.result
            .as_deref()
            .unwrap_or_default()
            .contains("agent.session_invalid")
    );
    let parent = String::from_utf8(sessions.bytes(&workspace, "parent.jsonl")).unwrap();
    assert!(!parent.contains("subAgentReport"));
    assert!(!parent.contains("forged report"));
}

#[tokio::test]
async fn spawn_agent_rejects_unknown_team_without_running_a_child() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-missing".to_owned(),
                call_id: "missing-1".to_owned(),
                name: "spawn_agent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-missing".to_owned(),
                call_id: "missing-1".to_owned(),
                arguments: json!({
                    "name": "missing",
                    "task": "do work",
                    "team": "unknownTeam"
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "missing-done".to_owned(),
                text: "done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "missing team").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let results = tool_results(&snapshot, "spawn_agent");
    let value: Value =
        serde_json::from_str(results[0].result.as_deref().unwrap_or_default()).unwrap();
    assert_eq!(value["status"], "error");
    assert_eq!(value["result"], "agent.invalid_command");
    assert_eq!(sessions.files.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn peer_messages_round_trip_between_siblings() {
    let sessions = Arc::new(MemorySessions::new());
    let workspace = workspace();
    sessions.seed(
        &workspace,
        "root.jsonl",
        session_bytes(
            "root",
            None,
            vec![
                (
                    "openflowSubAgent",
                    subagent_info("child-a.jsonl", "root.jsonl", "a"),
                ),
                (
                    "openflowSubAgent",
                    subagent_info("child-b.jsonl", "root.jsonl", "b"),
                ),
            ],
        ),
    );
    sessions.seed(
        &workspace,
        "child-a.jsonl",
        session_bytes(
            "child-a",
            Some("root.jsonl"),
            vec![(
                "openflowSubAgentInfo",
                subagent_info("child-a.jsonl", "root.jsonl", "a"),
            )],
        ),
    );
    sessions.seed(
        &workspace,
        "child-b.jsonl",
        session_bytes(
            "child-b",
            Some("root.jsonl"),
            vec![(
                "openflowSubAgentInfo",
                subagent_info("child-b.jsonl", "root.jsonl", "b"),
            )],
        ),
    );
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-list".to_owned(),
                call_id: "list-1".to_owned(),
                name: "list_agents".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-list".to_owned(),
                call_id: "list-1".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-send".to_owned(),
                call_id: "send-1".to_owned(),
                name: "send_message".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-send".to_owned(),
                call_id: "send-1".to_owned(),
                arguments: json!({
                    "target": "child-b.jsonl",
                    "content": "need the board"
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-reply".to_owned(),
                call_id: "reply-1".to_owned(),
                name: "followup_task".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-reply".to_owned(),
                call_id: "reply-1".to_owned(),
                arguments: json!({
                    "target": "child-a.jsonl",
                    "content": "answer: blue"
                }),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "b-text".to_owned(),
                text: "board is blue".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
        vec![
            providers::TextEvent::TextDelta {
                block_id: "a-text".to_owned(),
                text: "a done".to_owned(),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
        ],
    ]));
    let admission = Arc::new(CountingAdmission::default());
    let runtime = AgentRuntime::new(dependencies_with_admission(
        model,
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
        admission.clone(),
    ))
    .unwrap();
    let child = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("child-a.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let (_, mut events) = runtime.subscribe(&child).await.unwrap();
    let outcome = drive(&runtime, &child, "coordinate").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let events = collect_events(&mut events).await;
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::PeerMessage(peer)
            if peer.from_file.as_str() == "child-b.jsonl" && peer.content == "answer: blue"
    )));
    let (snapshot, _) = runtime.subscribe(&child).await.unwrap();
    let listed: Value = serde_json::from_str(
        tool_results(&snapshot, "list_agents")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(listed["selfFile"], "child-a.jsonl");
    assert_eq!(listed["rootFile"], "root.jsonl");
    assert_eq!(listed["members"].as_array().unwrap().len(), 3);
    let sent: Value = serde_json::from_str(
        tool_results(&snapshot, "send_message")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(sent["delivery"], "finished");
    assert_eq!(sent["status"], "completed");
    assert_eq!(sent["result"], "board is blue");
    assert!(snapshot.messages.iter().any(|message| {
        message.peer_message.as_ref().is_some_and(|peer| {
            peer.from_file.as_str() == "child-b.jsonl" && peer.to_file.as_str() == "child-a.jsonl"
        })
    }));
    let sibling = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("child-b.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let (sibling_snapshot, _) = runtime.subscribe(&sibling).await.unwrap();
    let followup: Value = serde_json::from_str(
        tool_results(&sibling_snapshot, "followup_task")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(followup["delivery"], "queued");
    assert!(sibling_snapshot.messages.iter().any(|message| {
        message.peer_message.as_ref().is_some_and(|peer| {
            peer.from_file.as_str() == "child-a.jsonl" && peer.to_file.as_str() == "child-b.jsonl"
        })
    }));
    assert!(sibling_snapshot.messages.iter().any(|message| {
        message.role == SessionMessageRole::Assistant && message.content == "board is blue"
    }));
    assert_eq!(admission.count(), 1);
}

fn tool_call(block: &str, call: &str, name: &str, arguments: Value) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::ToolCallStarted {
            block_id: block.to_owned(),
            call_id: call.to_owned(),
            name: name.to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: block.to_owned(),
            call_id: call.to_owned(),
            arguments,
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::ToolCalls,
        },
    ]
}

fn text_events(text: &str) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::TextDelta {
            block_id: "text".to_owned(),
            text: text.to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]
}

fn request_contains(request: &providers::TextRequest, needle: &str) -> bool {
    request.messages.iter().any(|message| {
        message.blocks.iter().any(|block| match block {
            providers::MessageBlock::Text(text) => text.contains(needle),
            _ => false,
        })
    })
}

fn assistant_messages(request: &providers::TextRequest) -> usize {
    request
        .messages
        .iter()
        .filter(|message| message.role == providers::MessageRole::Assistant)
        .count()
}

struct WaitModel;

impl ModelStream for WaitModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        Box::pin(async move {
            let events = if request_contains(&request, "child work") {
                tokio::time::sleep(Duration::from_millis(300)).await;
                text_events("child done")
            } else if assistant_messages(&request) == 0 {
                tool_call(
                    "block-wait",
                    "wait-1",
                    "wait_agent",
                    json!({"targets": ["child.jsonl"], "timeout_ms": 5000}),
                )
            } else {
                text_events("root done")
            };
            Ok(Box::pin(stream::iter(events.into_iter().map(Ok))) as ModelEvents)
        })
    }
}

struct ControlModel;

impl ModelStream for ControlModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        Box::pin(async move {
            let events = if request_contains(&request, "child work") {
                tokio::time::sleep(Duration::from_millis(300)).await;
                text_events("child done")
            } else {
                match assistant_messages(&request) {
                    0 => tool_call(
                        "block-interrupt",
                        "interrupt-1",
                        "interrupt_agent",
                        json!({"target": "child-a.jsonl"}),
                    ),
                    1 => tool_call(
                        "block-stop",
                        "stop-1",
                        "stop_agent",
                        json!({"target": "child-b.jsonl"}),
                    ),
                    _ => text_events("root done"),
                }
            };
            Ok(Box::pin(stream::iter(events.into_iter().map(Ok))) as ModelEvents)
        })
    }
}

async fn start_run(
    runtime: &AgentRuntime,
    session: &SessionHandle,
    prompt: &str,
) -> agent::RunHandle {
    match runtime
        .send(
            session,
            UserMessage::new(prompt),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    {
        SendOutcome::Prepared(handle) => {
            handle.start().unwrap();
            handle
        }
        _ => panic!("unexpected send outcome"),
    }
}

fn seed_tree(sessions: &MemorySessions, workspace: &WorkspaceId, children: &[&str]) {
    sessions.seed(
        workspace,
        "root.jsonl",
        session_bytes(
            "root",
            None,
            children
                .iter()
                .map(|child| {
                    (
                        "openflowSubAgent",
                        subagent_info(child, "root.jsonl", child.trim_end_matches(".jsonl")),
                    )
                })
                .collect(),
        ),
    );
    for child in children {
        sessions.seed(
            workspace,
            child,
            session_bytes(
                child.trim_end_matches(".jsonl"),
                Some("root.jsonl"),
                vec![(
                    "openflowSubAgentInfo",
                    subagent_info(child, "root.jsonl", child.trim_end_matches(".jsonl")),
                )],
            ),
        );
    }
}

#[tokio::test]
async fn spawn_agent_creates_child_listed_by_list_agents() {
    let model = Arc::new(ScriptedModel::new(vec![
        tool_call(
            "block-spawn",
            "spawn-1",
            "spawn_agent",
            json!({"name": "writer", "task": "write a line"}),
        ),
        text_events("line"),
        tool_call("block-list", "list-1", "list_agents", json!({})),
        text_events("done"),
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "spawn a writer").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let spawned: Value = serde_json::from_str(
        tool_results(&snapshot, "spawn_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(spawned["status"], "completed");
    assert_eq!(spawned["result"], "line");
    let file = spawned["file"].as_str().expect("child file").to_owned();
    let listed: Value = serde_json::from_str(
        tool_results(&snapshot, "list_agents")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    let member = listed["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["file"] == file)
        .expect("listed child");
    assert_eq!(member["name"], "writer");
    assert_eq!(member["status"], "completed");
    assert_eq!(member["task"], "write a line");
    assert_eq!(sessions.files.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn wait_agent_returns_when_child_is_idle() {
    let sessions = Arc::new(MemorySessions::new());
    let workspace = workspace();
    seed_tree(&sessions, &workspace, &["child.jsonl"]);
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(WaitModel),
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
    ))
    .unwrap();
    let root = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("root.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let child = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("child.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let child_run = start_run(&runtime, &child, "child work").await;
    let outcome = drive(&runtime, &root, "wait for child").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let child_outcome = tokio::time::timeout(Duration::from_secs(5), child_run.completion())
        .await
        .expect("child timeout");
    assert!(matches!(child_outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&root).await.unwrap();
    let waited: Value = serde_json::from_str(
        tool_results(&snapshot, "wait_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(waited["timedOut"], false);
    assert_eq!(waited["targets"][0]["file"], "child.jsonl");
    assert_eq!(waited["targets"][0]["status"], "idle");
}

#[tokio::test]
async fn interrupt_agent_and_stop_agent_stop_running_children() {
    let sessions = Arc::new(MemorySessions::new());
    let workspace = workspace();
    seed_tree(&sessions, &workspace, &["child-a.jsonl", "child-b.jsonl"]);
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(ControlModel),
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
    ))
    .unwrap();
    let root = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("root.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let child_a = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("child-a.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let child_b = runtime
        .open_session(
            workspace.clone(),
            Some(SessionFile::parse("child-b.jsonl").unwrap()),
        )
        .await
        .unwrap();
    let run_a = start_run(&runtime, &child_a, "child work").await;
    let run_b = start_run(&runtime, &child_b, "child work").await;
    let outcome = drive(&runtime, &root, "stop the children").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let stopped_a = tokio::time::timeout(Duration::from_secs(5), run_a.completion())
        .await
        .expect("child a timeout");
    let stopped_b = tokio::time::timeout(Duration::from_secs(5), run_b.completion())
        .await
        .expect("child b timeout");
    assert!(matches!(stopped_a, RunOutcome::Cancelled));
    assert!(matches!(stopped_b, RunOutcome::Cancelled));
    let (snapshot, _) = runtime.subscribe(&root).await.unwrap();
    let interrupted: Value = serde_json::from_str(
        tool_results(&snapshot, "interrupt_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(interrupted["file"], "child-a.jsonl");
    assert_eq!(interrupted["status"], "cancelled");
    let stopped: Value = serde_json::from_str(
        tool_results(&snapshot, "stop_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(stopped["file"], "child-b.jsonl");
    assert_eq!(stopped["status"], "cancelled");
    assert!(snapshot.sub_agents.iter().any(|agent| {
        agent.file.as_str() == "child-b.jsonl" && agent.status == SubAgentStatus::Cancelled
    }));
}

#[tokio::test]
async fn old_agent_tool_names_are_not_registered() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-old-sub".to_owned(),
                call_id: "old-sub".to_owned(),
                name: "subAgent".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-old-sub".to_owned(),
                call_id: "old-sub".to_owned(),
                arguments: json!({"name": "child", "task": "child task"}),
            },
            providers::TextEvent::ToolCallStarted {
                block_id: "block-old-list".to_owned(),
                call_id: "old-list".to_owned(),
                name: "listAgents".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-old-list".to_owned(),
                call_id: "old-list".to_owned(),
                arguments: json!({}),
            },
            providers::TextEvent::ToolCallStarted {
                block_id: "block-old-send".to_owned(),
                call_id: "old-send".to_owned(),
                name: "sendAgentMessage".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-old-send".to_owned(),
                call_id: "old-send".to_owned(),
                arguments: json!({"target": "other.jsonl", "content": "hello"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        text_events("done"),
    ]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = AgentRuntime::new(dependencies(
        model,
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        sessions.clone(),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "use old tools").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    for name in ["subAgent", "listAgents", "sendAgentMessage"] {
        let results = tool_results(&snapshot, name);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, ToolStatus::Error);
        assert!(
            results[0]
                .result
                .as_deref()
                .unwrap_or_default()
                .contains("未知工具")
        );
    }
    assert_eq!(sessions.files.lock().unwrap().len(), 1);
}

struct ConcurrentChildrenModel {
    barrier: Arc<tokio::sync::Barrier>,
    started_children: Arc<AtomicU64>,
    parent_turns: AtomicU64,
}

impl ConcurrentChildrenModel {
    fn new(started_children: Arc<AtomicU64>) -> Self {
        Self {
            barrier: Arc::new(tokio::sync::Barrier::new(2)),
            started_children,
            parent_turns: AtomicU64::new(0),
        }
    }
}

impl ModelStream for ConcurrentChildrenModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        let child_spec = if request_contains(&request, "concurrent child alpha") {
            Some(("alpha", "alpha answer", 12u64, 3u64))
        } else if request_contains(&request, "concurrent child beta") {
            Some(("beta", "beta answer", 18u64, 4u64))
        } else {
            None
        };
        if let Some((label, answer, input, output)) = child_spec {
            self.started_children.fetch_add(1, Ordering::SeqCst);
            let barrier = self.barrier.clone();
            return Box::pin(async move {
                tokio::time::timeout(Duration::from_secs(3), barrier.wait())
                    .await
                    .expect("both child model requests must start concurrently");
                let events: ModelEvents = Box::pin(stream::iter(vec![
                    Ok(providers::TextEvent::Usage(providers::TokenUsage::new(
                        input, output, 0, 0,
                    ))),
                    Ok(providers::TextEvent::TextDelta {
                        block_id: format!("child-{label}"),
                        text: answer.to_owned(),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::Stop,
                    }),
                ]));
                Ok(events)
            });
        }
        let turn = self.parent_turns.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let events: ModelEvents = match turn {
                0 => Box::pin(stream::iter(vec![
                    Ok(providers::TextEvent::ToolCallStarted {
                        block_id: "block-spawn-alpha".to_owned(),
                        call_id: "spawn-alpha".to_owned(),
                        name: "spawn_agent".to_owned(),
                    }),
                    Ok(providers::TextEvent::ToolCallFinished {
                        block_id: "block-spawn-alpha".to_owned(),
                        call_id: "spawn-alpha".to_owned(),
                        arguments: json!({
                            "name": "alpha",
                            "task": "concurrent child alpha",
                            "background": true
                        }),
                    }),
                    Ok(providers::TextEvent::ToolCallStarted {
                        block_id: "block-spawn-beta".to_owned(),
                        call_id: "spawn-beta".to_owned(),
                        name: "spawn_agent".to_owned(),
                    }),
                    Ok(providers::TextEvent::ToolCallFinished {
                        block_id: "block-spawn-beta".to_owned(),
                        call_id: "spawn-beta".to_owned(),
                        arguments: json!({
                            "name": "beta",
                            "task": "concurrent child beta",
                            "background": true
                        }),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::ToolCalls,
                    }),
                ])),
                1 => Box::pin(stream::iter(
                    tool_call(
                        "block-wait-both",
                        "wait-both",
                        "wait_agent",
                        json!({"timeout_ms": 5000}),
                    )
                    .into_iter()
                    .map(Ok),
                )),
                _ => Box::pin(stream::iter(
                    text_events("concurrent parent done").into_iter().map(Ok),
                )),
            };
            Ok(events)
        })
    }
}

#[tokio::test]
async fn spawn_agent_background_runs_children_concurrently_and_wait_agent_converges() {
    let started_children = Arc::new(AtomicU64::new(0));
    let runtime = AgentRuntime::new(dependencies(
        Arc::new(ConcurrentChildrenModel::new(started_children.clone())),
        Arc::new(StoryboardTeams::default()),
        Arc::new(RemoteTeams::new(Vec::new())),
        Arc::new(MemorySessions::new()),
        Vec::new(),
    ))
    .unwrap();
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let outcome = drive(&runtime, &session, "run two children in parallel").await;
    assert!(matches!(outcome, RunOutcome::Completed));
    assert_eq!(started_children.load(Ordering::SeqCst), 2);
    let (snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let spawned = tool_results(&snapshot, "spawn_agent");
    assert_eq!(spawned.len(), 2);
    let first_spawn: Value =
        serde_json::from_str(spawned[0].result.as_deref().unwrap_or_default()).unwrap();
    let second_spawn: Value =
        serde_json::from_str(spawned[1].result.as_deref().unwrap_or_default()).unwrap();
    assert_eq!(first_spawn["status"], "running");
    assert_eq!(second_spawn["status"], "running");
    assert_ne!(first_spawn["file"], second_spawn["file"]);
    let spawned_values = [first_spawn, second_spawn];
    let alpha_file = spawned_values
        .iter()
        .find(|entry| entry["name"] == "alpha")
        .and_then(|entry| entry["file"].as_str())
        .expect("alpha file")
        .to_owned();
    let beta_file = spawned_values
        .iter()
        .find(|entry| entry["name"] == "beta")
        .and_then(|entry| entry["file"].as_str())
        .expect("beta file")
        .to_owned();
    let waited: Value = serde_json::from_str(
        tool_results(&snapshot, "wait_agent")[0]
            .result
            .as_deref()
            .unwrap_or_default(),
    )
    .unwrap();
    assert_eq!(waited["timedOut"], false);
    assert_eq!(waited["usage"]["input"], 30);
    assert_eq!(waited["usage"]["output"], 7);
    let targets = waited["targets"].as_array().expect("targets array");
    assert_eq!(targets.len(), 2);
    let alpha = targets
        .iter()
        .find(|target| target["file"] == alpha_file)
        .expect("alpha target");
    assert_eq!(alpha["status"], "completed");
    assert_eq!(alpha["result"], "alpha answer");
    assert_eq!(alpha["usage"]["input"], 12);
    assert_eq!(alpha["usage"]["output"], 3);
    let beta = targets
        .iter()
        .find(|target| target["file"] == beta_file)
        .expect("beta target");
    assert_eq!(beta["status"], "completed");
    assert_eq!(beta["result"], "beta answer");
    assert_eq!(beta["usage"]["input"], 18);
    assert_eq!(beta["usage"]["output"], 4);
}
