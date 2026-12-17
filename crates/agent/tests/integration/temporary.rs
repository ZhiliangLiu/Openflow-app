use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use serde_json::{Value, json};

use agent::*;

struct FixedResolver;

impl ModelResolver for FixedResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async { Ok(selection()) })
    }
}

struct UnusedSessions;

impl SessionStore for UnusedSessions {
    fn list(
        &self,
        _workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async { Err(AgentError::SessionNotFound) })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
    ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async { Err(AgentError::SessionNotFound) })
    }

    fn create(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
        _bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async { Err(AgentError::SessionStoreIo) })
    }

    fn replace(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
        _expected: SessionRevision,
        _bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async { Err(AgentError::SessionStoreIo) })
    }
}

struct UnusedAttachments;

impl AttachmentStore for UnusedAttachments {
    fn snapshot_media(
        &self,
        _workspace: WorkspaceId,
        _source: MentionMedia,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }

    fn read(
        &self,
        _workspace: WorkspaceId,
        _reference: ImageReference,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentReadFailed) })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        _image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentPublishFailed) })
    }
}

struct UnusedQuestions;

impl QuestionSink for UnusedQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async { Err(AgentError::QuestionInvalid) })
    }
}

struct UnusedSkills;

impl SkillCatalog for UnusedSkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("skills".to_owned())) })
    }
}

struct UnusedTeams;

impl TeamCatalog for UnusedTeams {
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
        Box::pin(async { Err(AgentError::InvalidCommand("team".to_owned())) })
    }

    fn write_resource(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _path: String,
        _content: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("team".to_owned())) })
    }
}

struct UnusedRemoteTeams;

impl RemoteTeamPort for UnusedRemoteTeams {
    fn send<'a>(
        &'a self,
        _request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("remote".to_owned())) })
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

struct UnusedAutomations;

impl AutomationStore for UnusedAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        Box::pin(async { Err(AgentError::AutomationUnavailable) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        Box::pin(async { Err(AgentError::AutomationUnavailable) })
    }

    fn workspace_for_directory(
        &self,
        _directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        Box::pin(async { Ok(None) })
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

struct FakeTools {
    tools: Vec<Arc<dyn Tool>>,
    requests: Arc<Mutex<Vec<ToolRequest>>>,
}

impl ToolProvider for FakeTools {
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

struct EchoTool;

impl Tool for EchoTool {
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
        Box::pin(async move {
            let text = call
                .arguments
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Ok(ToolOutput::text(format!("echo {text}")))
        })
    }
}

type ScriptedTurn = Vec<Result<providers::TextEvent, providers::ProviderError>>;

struct ScriptedModel {
    turns: Arc<Mutex<VecDeque<ScriptedTurn>>>,
    requests: Arc<Mutex<Vec<providers::TextRequest>>>,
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
            requests: Arc::new(Mutex::new(Vec::new())),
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
        self.requests.lock().unwrap().push(request);
        let turn = self.turns.lock().unwrap().pop_front().unwrap_or_else(|| {
            vec![Ok(providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            })]
        });
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            let events: ModelEvents = Box::pin(stream::iter(turn));
            Ok(events)
        })
    }
}

struct BlockingModel {
    started: Arc<tokio::sync::Notify>,
    requests: Arc<Mutex<Vec<providers::TextRequest>>>,
}

impl ModelStream for BlockingModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        self.requests.lock().unwrap().push(request);
        self.started.notify_one();
        Box::pin(async {
            let events = stream::once(async {
                std::future::pending::<()>().await;
                Err(providers::ProviderError::Cancelled)
            });
            let events: ModelEvents = Box::pin(events);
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

fn dependencies(
    model: Arc<dyn ModelStream>,
    tools: Vec<Arc<dyn Tool>>,
) -> (AgentDependencies, Arc<Mutex<Vec<ToolRequest>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let dependencies = AgentDependencies::new(
        model,
        Arc::new(FixedResolver),
        Arc::new(UnusedSessions),
        Arc::new(UnusedAttachments),
        Arc::new(UnusedQuestions),
        Arc::new(UnusedSkills),
        Arc::new(UnusedTeams),
        Arc::new(UnusedRemoteTeams),
        Arc::new(AcceptingAdmission),
        Arc::new(UnusedAutomations),
        Arc::new(FakeClock),
        Arc::new(FakeTools {
            tools,
            requests: requests.clone(),
        }),
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    });
    (dependencies, requests)
}

fn client_tool(name: &str) -> ToolDefinition {
    ToolDefinition::new(
        name,
        "Client tool",
        json!({
            "type": "object",
            "properties": {"query": {"type": "string"}},
            "required": ["query"],
            "additionalProperties": false
        }),
    )
}

fn client_tool_turn(name: &str) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::ToolCallStarted {
            block_id: "block-1".to_owned(),
            call_id: "call-1".to_owned(),
            name: name.to_owned(),
        },
        providers::TextEvent::ToolCallFinished {
            block_id: "block-1".to_owned(),
            call_id: "call-1".to_owned(),
            arguments: json!({"query": "x"}),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::ToolCalls,
        },
    ]
}

fn text_turn(text: &str) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::TextDelta {
            block_id: "block-2".to_owned(),
            text: text.to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]
}

async fn next_event(events: &mut TemporaryEvents) -> TemporaryEvent {
    tokio::time::timeout(Duration::from_secs(2), events.next())
        .await
        .expect("temporary event timeout")
        .expect("temporary event stream ended")
}

fn code(error: &AppError) -> String {
    error.code().as_str().to_owned()
}

#[tokio::test]
async fn client_tool_round_trip_returns_partial_and_final_results() {
    let model = Arc::new(ScriptedModel::new(vec![
        client_tool_turn("lookup"),
        text_turn("answer"),
    ]));
    let runtime = AgentRuntime::new(dependencies(model.clone(), Vec::new()).0).expect("runtime");
    let handle = runtime
        .create_temporary(
            TemporaryOptions::new()
                .with_workspace(WorkspaceId::parse("/tmp/temporary").unwrap())
                .with_client_tools(vec![client_tool("lookup")]),
        )
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(&handle, TemporaryRun::new("find", "provider", "model"))
        .await
        .expect("temporary run");
    run.start().expect("start");
    let mut partial_seen = false;
    let mut final_seen = false;
    let completed = loop {
        match next_event(&mut events).await {
            TemporaryEvent::ClientTool {
                call_id,
                tool_call_id,
                name,
                arguments,
            } => {
                assert_eq!(tool_call_id, "call-1");
                assert_eq!(name, "lookup");
                assert_eq!(arguments, json!({"query": "x"}));
                runtime
                    .submit_client_tool_result(
                        &handle,
                        call_id.clone(),
                        ClientToolResult::Partial(ToolOutput::text("partial")),
                    )
                    .await
                    .expect("partial");
                runtime
                    .submit_client_tool_result(
                        &handle,
                        call_id,
                        ClientToolResult::Completed(ToolOutput::text("result")),
                    )
                    .await
                    .expect("result");
            }
            TemporaryEvent::ToolResult(result) => {
                if result.output.text_content() == "partial" {
                    partial_seen = true;
                }
                if result.output.text_content() == "result" {
                    final_seen = true;
                }
            }
            TemporaryEvent::Completed { text, tool_results } => break (text, tool_results),
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::Status(_) => {}
            _ => {}
        }
    };
    assert!(partial_seen);
    assert!(final_seen);
    assert_eq!(completed.0, "answer");
    assert_eq!(completed.1.len(), 1);
    assert_eq!(completed.1[0].id, "call-1");
    assert!(matches!(run.completion().await, RunOutcome::Completed));
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let session_id = requests[0].session_id.clone();
    assert!(session_id.as_deref().is_some_and(|id| !id.is_empty()));
    assert!(
        requests
            .iter()
            .all(|request| request.session_id == session_id)
    );
    assert!(requests[1].messages.iter().any(|message| {
        message.role == providers::MessageRole::Tool
            && message.blocks.iter().any(|block| {
                matches!(
                    block,
                    providers::MessageBlock::ToolResult { id, text, failed, .. }
                        if id == "call-1" && text == "result" && !failed
                )
            })
    }));
}

#[tokio::test]
async fn host_tool_runs_with_temporary_scope() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-host".to_owned(),
                call_id: "call-host".to_owned(),
                name: "echo".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-host".to_owned(),
                call_id: "call-host".to_owned(),
                arguments: json!({"text": "world"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        text_turn("done"),
    ]));
    let (dependencies, tool_requests) = dependencies(model, vec![Arc::new(EchoTool)]);
    let runtime = AgentRuntime::new(dependencies).expect("runtime");
    let handle = runtime
        .create_temporary(
            TemporaryOptions::new()
                .with_workspace(WorkspaceId::parse("/tmp/temporary").unwrap())
                .with_tools(vec!["echo".to_owned()]),
        )
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(&handle, TemporaryRun::new("run", "provider", "model"))
        .await
        .expect("temporary run");
    run.start().expect("start");
    let mut tool_result = None;
    let completed = loop {
        match next_event(&mut events).await {
            TemporaryEvent::ToolResult(result) => tool_result = Some(result),
            TemporaryEvent::Completed { text, tool_results } => break (text, tool_results),
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ClientTool { .. } | TemporaryEvent::Status(_) => {}
            _ => {}
        }
    };
    let tool_result = tool_result.expect("tool result event");
    assert_eq!(tool_result.name, "echo");
    assert_eq!(tool_result.output.text_content(), "echo world");
    assert_eq!(completed.0, "done");
    assert_eq!(completed.1.len(), 1);
    assert!(matches!(run.completion().await, RunOutcome::Completed));
    let requests = tool_requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].scope, ToolScope::Temporary);
    assert_eq!(&requests[0].run_id, run.id());
}

#[tokio::test]
async fn pause_and_resume_stop_at_the_next_model_request() {
    let model = Arc::new(ScriptedModel::new(vec![
        client_tool_turn("lookup"),
        text_turn("resumed"),
    ]));
    let runtime = AgentRuntime::new(dependencies(model.clone(), Vec::new()).0).expect("runtime");
    let handle = runtime
        .create_temporary(TemporaryOptions::new().with_client_tools(vec![client_tool("lookup")]))
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(&handle, TemporaryRun::new("pause", "provider", "model"))
        .await
        .expect("temporary run");
    run.start().expect("start");
    let call_id = loop {
        match next_event(&mut events).await {
            TemporaryEvent::ClientTool { call_id, .. } => break call_id,
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::Completed { .. } => {}
            _ => {}
        }
    };
    let status = runtime
        .control_temporary(&handle, Some(run.id().clone()), TemporaryControl::Pause)
        .await
        .expect("pause");
    assert!(matches!(
        status,
        TemporaryStatus::Pausing | TemporaryStatus::Paused
    ));
    runtime
        .submit_client_tool_result(
            &handle,
            call_id,
            ClientToolResult::Completed(ToolOutput::text("ok")),
        )
        .await
        .expect("result");
    loop {
        match next_event(&mut events).await {
            TemporaryEvent::Status(TemporaryStatus::Paused) => break,
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::ClientTool { .. }
            | TemporaryEvent::Completed { .. }
            | TemporaryEvent::Status(_) => {}
            _ => {}
        }
    }
    assert_eq!(model.requests.lock().unwrap().len(), 1);
    let status = runtime
        .control_temporary(&handle, Some(run.id().clone()), TemporaryControl::Resume)
        .await
        .expect("resume");
    assert_eq!(status, TemporaryStatus::Running);
    loop {
        match next_event(&mut events).await {
            TemporaryEvent::Completed { text, .. } => {
                assert_eq!(text, "resumed");
                break;
            }
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::Status(_)
            | TemporaryEvent::ToolResult(_)
            | TemporaryEvent::ClientTool { .. } => {}
            _ => {}
        }
    }
    assert_eq!(model.requests.lock().unwrap().len(), 2);
    assert!(matches!(run.completion().await, RunOutcome::Completed));
}

#[tokio::test]
async fn pause_holds_the_next_tool_call_until_resume() {
    let model = Arc::new(ScriptedModel::new(vec![
        vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-1".to_owned(),
                call_id: "call-1".to_owned(),
                name: "lookup".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-1".to_owned(),
                call_id: "call-1".to_owned(),
                arguments: json!({"query": "one"}),
            },
            providers::TextEvent::ToolCallStarted {
                block_id: "block-2".to_owned(),
                call_id: "call-2".to_owned(),
                name: "lookup".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-2".to_owned(),
                call_id: "call-2".to_owned(),
                arguments: json!({"query": "two"}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ],
        text_turn("finished"),
    ]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new()).0).expect("runtime");
    let tool = client_tool("lookup").with_execution_mode(ExecutionMode::Sequential);
    let handle = runtime
        .create_temporary(TemporaryOptions::new().with_client_tools(vec![tool]))
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(&handle, TemporaryRun::new("tools", "provider", "model"))
        .await
        .expect("temporary run");
    run.start().expect("start");
    let first = loop {
        match next_event(&mut events).await {
            TemporaryEvent::ClientTool { call_id, .. } => break call_id,
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::Completed { .. } => {}
            _ => {}
        }
    };
    runtime
        .control_temporary(&handle, Some(run.id().clone()), TemporaryControl::Pause)
        .await
        .expect("pause");
    runtime
        .submit_client_tool_result(
            &handle,
            first,
            ClientToolResult::Completed(ToolOutput::text("one")),
        )
        .await
        .expect("first result");
    loop {
        match next_event(&mut events).await {
            TemporaryEvent::Status(TemporaryStatus::Paused) => break,
            TemporaryEvent::ClientTool { .. } => panic!("second tool ran while paused"),
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::Completed { .. } => {}
            _ => {}
        }
    }
    runtime
        .control_temporary(&handle, Some(run.id().clone()), TemporaryControl::Resume)
        .await
        .expect("resume");
    let second = loop {
        match next_event(&mut events).await {
            TemporaryEvent::ClientTool {
                call_id, arguments, ..
            } => {
                assert_eq!(arguments, json!({"query": "two"}));
                break call_id;
            }
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::Completed { .. } => {}
            _ => {}
        }
    };
    runtime
        .submit_client_tool_result(
            &handle,
            second,
            ClientToolResult::Completed(ToolOutput::text("two")),
        )
        .await
        .expect("second result");
    loop {
        match next_event(&mut events).await {
            TemporaryEvent::Completed { text, tool_results } => {
                assert_eq!(text, "finished");
                assert_eq!(tool_results.len(), 2);
                break;
            }
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::ClientTool { .. } => {}
            _ => {}
        }
    }
    assert!(matches!(run.completion().await, RunOutcome::Completed));
}

#[tokio::test]
async fn duplicate_run_is_rejected_and_mismatched_run_id_fails() {
    let model = Arc::new(BlockingModel {
        started: Arc::new(tokio::sync::Notify::new()),
        requests: Arc::new(Mutex::new(Vec::new())),
    });
    let runtime = AgentRuntime::new(dependencies(model.clone(), Vec::new()).0).expect("runtime");
    let handle = runtime
        .create_temporary(TemporaryOptions::new())
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(&handle, TemporaryRun::new("block", "provider", "model"))
        .await
        .expect("temporary run");
    run.start().expect("start");
    tokio::time::timeout(Duration::from_secs(1), wait_started(&model))
        .await
        .expect("model started");
    let duplicate = runtime
        .run_temporary(&handle, TemporaryRun::new("again", "provider", "model"))
        .await;
    assert!(matches!(duplicate, Err(AgentError::RunActive)));
    let other = types::RunId::new();
    let mismatch = runtime
        .control_temporary(&handle, Some(other), TemporaryControl::Pause)
        .await;
    assert!(matches!(
        mismatch,
        Err(AgentError::InvalidCommand(ref value)) if value == "run_id"
    ));
    runtime
        .control_temporary(&handle, Some(run.id().clone()), TemporaryControl::Stop)
        .await
        .expect("stop");
    assert!(matches!(run.completion().await, RunOutcome::Cancelled));
    let mut saw_error = false;
    while let Some(event) = events.next().await {
        match event {
            TemporaryEvent::Error { error } => {
                if code(&error) == "agent.cancelled" {
                    saw_error = true;
                }
            }
            TemporaryEvent::Status(TemporaryStatus::Idle) => break,
            TemporaryEvent::ClientTool { .. }
            | TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::Completed { .. } => {}
            _ => {}
        }
    }
    assert!(saw_error);
}

async fn wait_started(model: &BlockingModel) {
    model.started.notified().await;
}

#[tokio::test]
async fn close_cancels_the_run_and_ends_pending_client_calls() {
    let model = Arc::new(ScriptedModel::new(vec![client_tool_turn("lookup")]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new()).0).expect("runtime");
    let handle = runtime
        .create_temporary(TemporaryOptions::new().with_client_tools(vec![client_tool("lookup")]))
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(&handle, TemporaryRun::new("close", "provider", "model"))
        .await
        .expect("temporary run");
    run.start().expect("start");
    loop {
        match next_event(&mut events).await {
            TemporaryEvent::ClientTool { call_id, .. } => {
                let status = runtime
                    .control_temporary(&handle, Some(run.id().clone()), TemporaryControl::Close)
                    .await
                    .expect("close");
                assert_eq!(status, TemporaryStatus::Idle);
                let late = runtime
                    .submit_client_tool_result(
                        &handle,
                        call_id,
                        ClientToolResult::Completed(ToolOutput::text("late")),
                    )
                    .await;
                assert!(matches!(late, Err(AgentError::SessionNotFound)));
                break;
            }
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::ToolResult(_)
            | TemporaryEvent::Status(_)
            | TemporaryEvent::Completed { .. } => {}
            _ => {}
        }
    }
    assert!(matches!(run.completion().await, RunOutcome::Cancelled));
    let next = runtime
        .run_temporary(&handle, TemporaryRun::new("gone", "provider", "model"))
        .await;
    assert!(matches!(next, Err(AgentError::SessionNotFound)));
}

#[tokio::test]
async fn duplicate_tool_names_are_rejected_across_client_and_host_tools() {
    let runtime = AgentRuntime::new(
        dependencies(
            Arc::new(ScriptedModel::new(Vec::new())),
            vec![Arc::new(EchoTool)],
        )
        .0,
    )
    .expect("runtime");
    let duplicated = runtime
        .create_temporary(
            TemporaryOptions::new()
                .with_client_tools(vec![client_tool("lookup"), client_tool("lookup")]),
        )
        .await;
    assert!(matches!(duplicated, Err(AgentError::ToolDuplicate(name)) if name == "lookup"));
    let handle = runtime
        .create_temporary(
            TemporaryOptions::new()
                .with_tools(vec!["echo".to_owned()])
                .with_client_tools(vec![client_tool("echo")]),
        )
        .await
        .expect("temporary session");
    let duplicate = runtime
        .run_temporary(&handle, TemporaryRun::new("run", "provider", "model"))
        .await;
    assert!(matches!(duplicate, Err(AgentError::ToolDuplicate(name)) if name == "echo"));
    let repeated = runtime
        .create_temporary(
            TemporaryOptions::new().with_tools(vec!["echo".to_owned(), "echo".to_owned()]),
        )
        .await
        .expect("temporary session");
    let duplicate = runtime
        .run_temporary(&repeated, TemporaryRun::new("run", "provider", "model"))
        .await;
    assert!(matches!(duplicate, Err(AgentError::ToolDuplicate(name)) if name == "echo"));
}

#[tokio::test]
async fn image_limits_are_enforced_before_a_run_starts() {
    let runtime =
        AgentRuntime::new(dependencies(Arc::new(ScriptedModel::new(Vec::new())), Vec::new()).0)
            .expect("runtime");
    let handle = runtime
        .create_temporary(TemporaryOptions::new())
        .await
        .expect("temporary session");
    let too_many = vec![providers::MediaInput::bytes("image/png", vec![1, 2, 3]); 17];
    let error = runtime
        .run_temporary(
            &handle,
            TemporaryRun::new("images", "provider", "model").with_images(too_many),
        )
        .await;
    assert!(matches!(error, Err(AgentError::AttachmentInvalid)));
    let too_large = vec![providers::MediaInput::bytes(
        "image/png",
        vec![0; 10 * 1024 * 1024 + 1],
    )];
    let error = runtime
        .run_temporary(
            &handle,
            TemporaryRun::new("images", "provider", "model").with_images(too_large),
        )
        .await;
    assert!(matches!(error, Err(AgentError::AttachmentInvalid)));
    let too_heavy =
        vec![providers::MediaInput::bytes("image/png", vec![0; 4 * 1024 * 1024 + 128 * 1024]); 16];
    let error = runtime
        .run_temporary(
            &handle,
            TemporaryRun::new("images", "provider", "model").with_images(too_heavy),
        )
        .await;
    assert!(matches!(error, Err(AgentError::AttachmentInvalid)));
}

#[tokio::test]
async fn create_rejects_oversized_prompts_and_client_tool_schemas() {
    let runtime =
        AgentRuntime::new(dependencies(Arc::new(ScriptedModel::new(Vec::new())), Vec::new()).0)
            .expect("runtime");
    let prompt = "x".repeat(100_001);
    let error = runtime
        .create_temporary(TemporaryOptions::new().with_system_prompt(prompt))
        .await;
    assert!(
        matches!(error, Err(AgentError::InvalidCommand(ref value)) if value == "system_prompt")
    );
    let oversized = ToolDefinition::new(
        "huge",
        "Huge schema",
        json!({"type": "string", "description": "x".repeat(100 * 1024)}),
    );
    let error = runtime
        .create_temporary(TemporaryOptions::new().with_client_tools(vec![oversized]))
        .await;
    assert!(matches!(
        error,
        Err(AgentError::InvalidCommand(ref value)) if value == "client_tool_parameters"
    ));
    let many = (0..129)
        .map(|index| {
            ToolDefinition::new(format!("tool-{index}"), "Tool", json!({"type": "object"}))
        })
        .collect();
    let error = runtime
        .create_temporary(TemporaryOptions::new().with_client_tools(many))
        .await;
    assert!(matches!(
        error,
        Err(AgentError::InvalidCommand(ref value)) if value == "tool_limit"
    ));
}

#[tokio::test]
async fn include_tool_results_false_keeps_tool_events_but_empties_the_result_list() {
    let model = Arc::new(ScriptedModel::new(vec![
        client_tool_turn("lookup"),
        text_turn("done"),
    ]));
    let runtime = AgentRuntime::new(dependencies(model, Vec::new()).0).expect("runtime");
    let handle = runtime
        .create_temporary(TemporaryOptions::new().with_client_tools(vec![client_tool("lookup")]))
        .await
        .expect("temporary session");
    let (run, mut events) = runtime
        .run_temporary(
            &handle,
            TemporaryRun::new("run", "provider", "model").with_include_tool_results(false),
        )
        .await
        .expect("temporary run");
    run.start().expect("start");
    let mut saw_tool_result = false;
    let completed = loop {
        match next_event(&mut events).await {
            TemporaryEvent::ClientTool { call_id, .. } => {
                runtime
                    .submit_client_tool_result(
                        &handle,
                        call_id,
                        ClientToolResult::Completed(ToolOutput::text("result")),
                    )
                    .await
                    .expect("result");
            }
            TemporaryEvent::ToolResult(_) => saw_tool_result = true,
            TemporaryEvent::Completed { text, tool_results } => break (text, tool_results),
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            TemporaryEvent::Status(_) => {}
            _ => {}
        }
    };
    assert!(saw_tool_result);
    assert_eq!(completed.0, "done");
    assert!(completed.1.is_empty());
}

fn request_text(request: &providers::TextRequest) -> String {
    request
        .messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .filter_map(|block| match block {
            providers::MessageBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn compaction_summarizes_older_turns_and_keeps_the_current_prompt() {
    let huge = format!("HUGE_MARKER {}", "x".repeat(400_000));
    let model = Arc::new(ScriptedModel::new(vec![
        text_turn("first answer"),
        text_turn("summary text"),
        text_turn("updated summary"),
        text_turn("second answer"),
    ]));
    let runtime = AgentRuntime::new(dependencies(model.clone(), Vec::new()).0).expect("runtime");
    let handle = runtime
        .create_temporary(
            TemporaryOptions::new().with_workspace(WorkspaceId::parse("/tmp/temporary").unwrap()),
        )
        .await
        .expect("temporary session");
    let (first, mut events) = runtime
        .run_temporary(
            &handle,
            TemporaryRun::new(huge.clone(), "provider", "model"),
        )
        .await
        .expect("temporary run");
    first.start().expect("start");
    loop {
        match next_event(&mut events).await {
            TemporaryEvent::Completed { .. } => break,
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            _ => {}
        }
    }
    let (run, mut events) = runtime
        .run_temporary(
            &handle,
            TemporaryRun::new("second", "provider", "model").with_compaction(true),
        )
        .await
        .expect("temporary run");
    run.start().expect("start");
    let text = loop {
        match next_event(&mut events).await {
            TemporaryEvent::Completed { text, .. } => break text,
            TemporaryEvent::Error { error } => panic!("unexpected error {}", code(&error)),
            _ => {}
        }
    };
    assert_eq!(text, "second answer");
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(request_text(&requests[1]).contains("HUGE_MARKER"));
    let second_chunk = request_text(&requests[2]);
    assert!(second_chunk.contains("summary text"));
    let second = request_text(&requests[3]);
    assert!(second.contains("updated summary"));
    assert!(second.contains("second"));
    assert!(!second.contains("HUGE_MARKER"));
}
