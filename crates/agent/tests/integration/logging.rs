use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use agent::*;
use futures::stream;
use serde_json::json;

struct CapturedLogs {
    handle: logging::LogHandle,
    _guard: logging::LogGuard,
    _directory: tempfile::TempDir,
}

static LOGS: OnceLock<CapturedLogs> = OnceLock::new();
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn log_handle() -> &'static logging::LogHandle {
    let captured = LOGS.get_or_init(|| {
        let directory = tempfile::tempdir().expect("log tempdir");
        let config = logging::LogConfig::new(directory.path().join("logs"), "0.1.0")
            .with_filter("agent=debug")
            .with_stderr(false)
            .with_events(agent::LOG_EVENTS);
        let (handle, guard) = logging::init(config).expect("init logging");
        CapturedLogs {
            handle,
            _guard: guard,
            _directory: directory,
        }
    });
    &captured.handle
}

fn latest_log_id(handle: &logging::LogHandle) -> i64 {
    let _ = handle.flush(Duration::from_secs(3));
    handle
        .query(
            logging::LogQuery::new()
                .with_min_level(logging::Level::DEBUG)
                .with_newest_first(true)
                .with_limit(1),
        )
        .expect("query latest log id")
        .records()
        .first()
        .and_then(logging::LogRecord::id)
        .unwrap_or(0)
}

fn records_after(handle: &logging::LogHandle, after_id: i64) -> Vec<logging::LogRecord> {
    let _ = handle.flush(Duration::from_secs(3));
    handle
        .query(
            logging::LogQuery::new()
                .with_min_level(logging::Level::DEBUG)
                .with_newest_first(false)
                .with_limit(1000),
        )
        .expect("query log records")
        .records()
        .iter()
        .filter(|record| record.id().unwrap_or(0) > after_id && record.target() == "agent")
        .cloned()
        .collect()
}

fn assert_no_sentinel_leaks(records: &[logging::LogRecord], sentinels: &[&str]) {
    for record in records {
        for sentinel in sentinels {
            assert!(
                !record.message().contains(sentinel),
                "sentinel {sentinel} leaked in log message: {}",
                record.message()
            );
            assert!(
                !record.target().contains(sentinel),
                "sentinel {sentinel} leaked in log target: {}",
                record.target()
            );
            if let Some(session_id) = record.session_id() {
                assert!(
                    !session_id.contains(sentinel),
                    "sentinel {sentinel} leaked in session_id: {session_id}"
                );
            }
            for (key, value) in record.fields() {
                assert!(
                    !key.contains(sentinel) && !value.contains(sentinel),
                    "sentinel {sentinel} leaked in field {key}={value} at level {:?}",
                    record.level()
                );
            }
            for span in record.spans() {
                assert!(
                    !span.name().contains(sentinel),
                    "sentinel {sentinel} leaked in span name: {}",
                    span.name()
                );
                for (key, value) in span.fields() {
                    assert!(
                        !key.contains(sentinel) && !value.contains(sentinel),
                        "sentinel {sentinel} leaked in span field {key}={value}"
                    );
                }
            }
        }
    }
}

fn has_field(record: &logging::LogRecord, key: &str) -> bool {
    record.fields().iter().any(|(name, _)| name == key)
}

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

struct MemoryAttachments {
    body: Vec<u8>,
}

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
        let body = self.body.clone();
        Box::pin(async move { Ok(body) })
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
                bytes: self.body.len() as u64,
                note: None,
            })
        })
    }
}

struct NoQuestions;

impl QuestionSink for NoQuestions {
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

struct FixedResolver;

impl ModelResolver for FixedResolver {
    fn resolve<'a>(
        &'a self,
        request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async move {
            Ok(ModelSelection::new(
                request.provider_id,
                request
                    .protocol
                    .unwrap_or(providers::Protocol::OpenAiCompletions),
                request.model_id,
                100_000,
                4_096,
            )
            .with_connection_revision("rev-1"))
        })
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

#[derive(Clone)]
struct MemoryAutomations {
    workspace: WorkspaceId,
    state: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
}

impl MemoryAutomations {
    fn new(workspace: WorkspaceId) -> Self {
        Self {
            workspace,
            state: Arc::new(Mutex::new((None, 0))),
        }
    }
}

struct MemoryLease {
    state: Arc<Mutex<(Option<Vec<u8>>, u64)>>,
}

impl AutomationStore for MemoryAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        let state = self.state.clone();
        Box::pin(async move { Ok(Box::new(MemoryLease { state }) as Box<dyn AutomationLease>) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        let (bytes, revision) = self.state.lock().unwrap().clone();
        Box::pin(async move {
            Ok(AutomationSnapshot {
                bytes,
                revision: AutomationRevision::from_host(format!("auto-{revision}")),
            })
        })
    }

    fn workspace_for_directory(
        &self,
        directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        let matched = (directory == self.workspace.as_str()).then(|| self.workspace.clone());
        Box::pin(async move { Ok(matched) })
    }
}

impl AutomationLease for MemoryLease {
    fn replace<'lease>(
        &'lease self,
        expected: &'lease AutomationRevision,
        bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        let mut guard = self.state.lock().unwrap();
        let current = format!("auto-{}", guard.1);
        let result = if expected.as_str() != current {
            Err(AgentError::AutomationConflict)
        } else {
            guard.0 = Some(bytes.to_vec());
            guard.1 += 1;
            Ok(AutomationRevision::from_host(format!("auto-{}", guard.1)))
        };
        Box::pin(async move { result })
    }
}

struct InstantClock;

impl Clock for InstantClock {
    fn wall_time_ms(&self) -> i64 {
        1_767_225_600_000
    }

    fn sleep(
        &self,
        _duration: Duration,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async move {
            if !cancel.is_cancelled() {
                tokio::task::yield_now().await;
            }
        })
    }
}

enum ScriptedStep {
    Events(Vec<providers::TextEvent>),
    Error(providers::ProviderError),
}

struct ScriptedModel {
    steps: Mutex<VecDeque<ScriptedStep>>,
    calls: AtomicUsize,
}

impl ScriptedModel {
    fn new(steps: Vec<ScriptedStep>) -> Self {
        Self {
            steps: Mutex::new(steps.into()),
            calls: AtomicUsize::new(0),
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
        self.calls.fetch_add(1, Ordering::SeqCst);
        let step = self.steps.lock().unwrap().pop_front().unwrap_or_else(|| {
            ScriptedStep::Events(vec![providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            }])
        });
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(providers::ProviderError::Cancelled);
            }
            match step {
                ScriptedStep::Events(events) => {
                    Ok(Box::pin(stream::iter(events.into_iter().map(Ok))) as ModelEvents)
                }
                ScriptedStep::Error(error) => Err(error),
            }
        })
    }
}

struct BlockingModel {
    started: Arc<tokio::sync::Notify>,
}

impl BlockingModel {
    fn new() -> Self {
        Self {
            started: Arc::new(tokio::sync::Notify::new()),
        }
    }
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
        self.started.notify_waiters();
        Box::pin(async move {
            cancel.cancelled().await;
            Err(providers::ProviderError::Cancelled)
        })
    }
}

struct FailingTool {
    error_message: String,
}

impl Tool for FailingTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "probe_fail",
            "always fails with sentinel",
            json!({
                "type": "object",
                "properties": {"secret": {"type": "string"}},
                "required": ["secret"]
            }),
        )
    }

    fn execute(
        &self,
        _call: ToolInvocation,
        _context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        let message = self.error_message.clone();
        Box::pin(async move { Err(ToolError::Failed(message)) })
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
    .with_connection_revision("rev-1")
}

fn workspace() -> WorkspaceId {
    WorkspaceId::parse("/tmp/agent-logging-test").unwrap()
}

fn text_events(text: &str) -> Vec<providers::TextEvent> {
    vec![
        providers::TextEvent::TextDelta {
            block_id: "text-1".to_owned(),
            text: text.to_owned(),
        },
        providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        },
    ]
}

fn build_runtime(
    model: Arc<dyn ModelStream>,
    tools: Vec<Arc<dyn Tool>>,
    attachment_body: &[u8],
    automations: Arc<MemoryAutomations>,
) -> AgentRuntime {
    AgentRuntime::new(
        AgentDependencies::new(
            model,
            Arc::new(FixedResolver),
            Arc::new(MemorySessions::new()),
            Arc::new(MemoryAttachments {
                body: attachment_body.to_vec(),
            }),
            Arc::new(NoQuestions),
            Arc::new(EmptySkills),
            Arc::new(EmptyTeams),
            Arc::new(EmptyRemoteTeams),
            Arc::new(AcceptingAdmission),
            automations,
            Arc::new(InstantClock),
            Arc::new(FixedTools { tools }),
        )
        .with_environment(HostEnvironment {
            platform: "test".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        }),
    )
    .unwrap()
}

#[tokio::test]
async fn normal_run_logs_do_not_leak_prompt_reply_or_attachment_sentinels() {
    let _serial = SERIAL.lock().await;
    let handle = log_handle();
    let after_id = latest_log_id(handle);

    let prompt_sentinel = "SENTINEL_PROMPT_ALPHA_9182";
    let reply_sentinel = "SENTINEL_REPLY_BETA_7391";
    let attachment_name = "SENTINEL_ATTACH_NAME_4421.png";
    let attachment_body = b"SENTINEL_ATTACH_BODY_4422";

    let model = Arc::new(ScriptedModel::new(vec![ScriptedStep::Events(text_events(
        reply_sentinel,
    ))]));
    let runtime = build_runtime(
        model,
        Vec::new(),
        attachment_body,
        Arc::new(MemoryAutomations::new(workspace())),
    );
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let message = UserMessage::new(prompt_sentinel).with_attachments(vec![Attachment {
        name: attachment_name.to_owned(),
        path: format!(".agent/attachments/{attachment_name}"),
        mime_type: "image/png".to_owned(),
    }]);
    let SendOutcome::Prepared(run) = runtime
        .send(&session, message, RunOptions::new(selection()))
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));

    let records = records_after(handle, after_id);
    assert!(
        records
            .iter()
            .any(|record| record.level() == logging::Level::INFO
                && record.session_id() == Some(session.session_id().as_str()))
    );
    assert_no_sentinel_leaks(
        &records,
        &[
            prompt_sentinel,
            reply_sentinel,
            attachment_name,
            "SENTINEL_ATTACH_BODY_4422",
        ],
    );
}

#[tokio::test]
async fn tool_failure_logs_do_not_leak_arguments_or_error_body() {
    let _serial = SERIAL.lock().await;
    let handle = log_handle();
    let after_id = latest_log_id(handle);

    let arg_sentinel = "SENTINEL_TOOL_ARG_5510";
    let err_sentinel = "SENTINEL_TOOL_ERR_6620";

    let model = Arc::new(ScriptedModel::new(vec![
        ScriptedStep::Events(vec![
            providers::TextEvent::ToolCallStarted {
                block_id: "block-tool".to_owned(),
                call_id: "call-tool".to_owned(),
                name: "probe_fail".to_owned(),
            },
            providers::TextEvent::ToolCallFinished {
                block_id: "block-tool".to_owned(),
                call_id: "call-tool".to_owned(),
                arguments: json!({"secret": arg_sentinel}),
            },
            providers::TextEvent::Finished {
                reason: providers::FinishReason::ToolCalls,
            },
        ]),
        ScriptedStep::Events(text_events("handled failure")),
    ]));
    let runtime = build_runtime(
        model,
        vec![Arc::new(FailingTool {
            error_message: err_sentinel.to_owned(),
        })],
        b"",
        Arc::new(MemoryAutomations::new(workspace())),
    );
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("invoke failing tool"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));

    let records = records_after(handle, after_id);
    assert!(
        records
            .iter()
            .any(|record| record.level() == logging::Level::DEBUG)
    );
    assert_no_sentinel_leaks(&records, &[arg_sentinel, err_sentinel]);
}

#[tokio::test]
async fn model_failure_and_retry_logs_record_error_codes_without_raw_upstream_text() {
    let _serial = SERIAL.lock().await;
    let handle = log_handle();
    let after_id = latest_log_id(handle);

    let retry_err_sentinel = "SENTINEL_UPSTREAM_RETRY_8811";
    let retry_reply_sentinel = "SENTINEL_RETRY_REPLY_8812";
    let fatal_err_sentinel = "SENTINEL_UPSTREAM_FATAL_9911";

    let retry_model = Arc::new(ScriptedModel::new(vec![
        ScriptedStep::Error(providers::ProviderError::Network {
            message: retry_err_sentinel.to_owned(),
        }),
        ScriptedStep::Events(text_events(retry_reply_sentinel)),
    ]));
    let retry_runtime = build_runtime(
        retry_model,
        Vec::new(),
        b"",
        Arc::new(MemoryAutomations::new(workspace())),
    );
    let retry_session = retry_runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(retry_run) = retry_runtime
        .send(
            &retry_session,
            UserMessage::new("trigger retry"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    retry_run.start().unwrap();
    assert!(matches!(
        retry_run.completion().await,
        RunOutcome::Completed
    ));

    let fatal_model = Arc::new(ScriptedModel::new(vec![ScriptedStep::Error(
        providers::ProviderError::BadResponse {
            message: fatal_err_sentinel.to_owned(),
        },
    )]));
    let fatal_runtime = build_runtime(
        fatal_model,
        Vec::new(),
        b"",
        Arc::new(MemoryAutomations::new(workspace())),
    );
    let fatal_session = fatal_runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(fatal_run) = fatal_runtime
        .send(
            &fatal_session,
            UserMessage::new("trigger model failure"),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    fatal_run.start().unwrap();
    assert!(matches!(
        fatal_run.completion().await,
        RunOutcome::Failed(_)
    ));

    let records = records_after(handle, after_id);
    assert!(records.iter().any(|record| {
        record.level() == logging::Level::DEBUG
            && has_field(record, "attempt")
            && has_field(record, "error.code")
    }));
    assert!(records.iter().any(|record| {
        record.level() == logging::Level::ERROR && has_field(record, "error.code")
    }));
    assert_no_sentinel_leaks(
        &records,
        &[retry_err_sentinel, retry_reply_sentinel, fatal_err_sentinel],
    );
}

#[tokio::test]
async fn compaction_logs_do_not_leak_instructions_or_summary() {
    let _serial = SERIAL.lock().await;
    let handle = log_handle();
    let after_id = latest_log_id(handle);

    let user_sentinel = "SENTINEL_COMPACT_USER_1111";
    let reply_sentinel = "SENTINEL_COMPACT_REPLY_2222";
    let instruction_sentinel = "SENTINEL_COMPACT_INSTR_3333";
    let summary_sentinel = "SENTINEL_COMPACT_SUMMARY_4444";

    let model = Arc::new(ScriptedModel::new(vec![
        ScriptedStep::Events(text_events(reply_sentinel)),
        ScriptedStep::Events(text_events(summary_sentinel)),
    ]));
    let runtime = build_runtime(
        model,
        Vec::new(),
        b"",
        Arc::new(MemoryAutomations::new(workspace())),
    );
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new(user_sentinel),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Completed));

    let CommandOutcome::Prepared(compact_run) = runtime
        .apply(
            &session,
            AgentCommand::Compact {
                instructions: Some(instruction_sentinel.to_owned()),
                options: RunOptions::new(selection()),
            },
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared compaction run");
    };
    compact_run.start().unwrap();
    let _ = compact_run.completion().await;

    let records = records_after(handle, after_id);
    assert!(
        records
            .iter()
            .any(|record| record.level() == logging::Level::INFO)
    );
    assert_no_sentinel_leaks(
        &records,
        &[
            user_sentinel,
            reply_sentinel,
            instruction_sentinel,
            summary_sentinel,
        ],
    );
}

#[tokio::test]
async fn cancellation_logs_do_not_leak_prompt_sentinel() {
    let _serial = SERIAL.lock().await;
    let handle = log_handle();
    let after_id = latest_log_id(handle);

    let prompt_sentinel = "SENTINEL_CANCEL_PROMPT_7744";
    let model = Arc::new(BlockingModel::new());
    let started = model.started.clone();
    let runtime = build_runtime(
        model,
        Vec::new(),
        b"",
        Arc::new(MemoryAutomations::new(workspace())),
    );
    let session = runtime.open_session(workspace(), None).await.unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new(prompt_sentinel),
            RunOptions::new(selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();
    tokio::time::timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("blocking model started");
    runtime.stop(run.id()).await.unwrap();
    assert!(matches!(run.completion().await, RunOutcome::Cancelled));

    let records = records_after(handle, after_id);
    assert!(
        records
            .iter()
            .any(|record| record.level() == logging::Level::INFO
                && record.session_id() == Some(session.session_id().as_str()))
    );
    assert_no_sentinel_leaks(&records, &[prompt_sentinel]);
}

#[tokio::test]
async fn automation_claim_logs_do_not_leak_task_name_or_prompt() {
    let _serial = SERIAL.lock().await;
    let handle = log_handle();
    let after_id = latest_log_id(handle);

    let name_sentinel = "SENTINEL_AUTO_NAME_3141";
    let prompt_sentinel = "SENTINEL_AUTO_PROMPT_2718";
    let reply_sentinel = "SENTINEL_AUTO_REPLY_1618";

    let workspace = workspace();
    let automations = Arc::new(MemoryAutomations::new(workspace.clone()));
    let model = Arc::new(ScriptedModel::new(vec![ScriptedStep::Events(text_events(
        reply_sentinel,
    ))]));
    let runtime = build_runtime(model.clone(), Vec::new(), b"", automations);
    runtime.start_automations().await.unwrap();
    let saved = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: AutomationInput {
                    name: name_sentinel.to_owned(),
                    prompt: prompt_sentinel.to_owned(),
                    schedule: AutomationSchedule::Interval { every_seconds: 300 },
                    session_file: None,
                    provider_id: "provider".to_owned(),
                    model_id: "model".to_owned(),
                    thinking_level: Some(providers::ThinkingLevel::Off),
                    protocol: Some(providers::Protocol::OpenAiCompletions),
                },
            },
        )
        .await
        .unwrap();
    let task = saved.first().expect("saved automation");
    runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Run {
                id: task.id.clone(),
                revision: task.revision,
                retry_run_id: None,
            },
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let tasks = runtime.automations(workspace.clone()).await.unwrap();
            let finished = tasks.first().is_some_and(|item| {
                item.runs
                    .iter()
                    .any(|run| run.status == AutomationRunStatus::Completed)
            });
            if finished {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("automation run completed");
    runtime
        .stop_automations(Duration::from_secs(2))
        .await
        .unwrap();

    let records = records_after(handle, after_id);
    assert!(
        records
            .iter()
            .any(|record| record.level() == logging::Level::INFO)
    );
    assert_no_sentinel_leaks(&records, &[name_sentinel, prompt_sentinel, reply_sentinel]);
}
