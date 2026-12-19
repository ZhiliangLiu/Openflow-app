use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream;
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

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

#[derive(Clone, Default)]
struct ControlledQuestions {
    asked: Arc<Notify>,
    release: Arc<Notify>,
}

impl QuestionSink for ControlledQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        let asked = self.asked.clone();
        let release = self.release.clone();
        Box::pin(async move {
            asked.notify_one();
            tokio::select! {
                _ = release.notified() => {
                    let mut values = serde_json::Map::new();
                    values.insert("decision".to_owned(), Value::String("approve".to_owned()));
                    Ok(QuestionAnswer { values })
                }
                _ = cancel.cancelled() => Err(AgentError::Cancelled),
            }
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

struct FakeClock;

impl Clock for FakeClock {
    fn wall_time_ms(&self) -> i64 {
        1_700_000_000_000
    }

    fn sleep(
        &self,
        _duration: Duration,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async {})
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
        let selection = self.selection.clone();
        Box::pin(async move { Ok(selection) })
    }
}

struct StaticTools {
    tools: Vec<Arc<dyn Tool>>,
}

impl ToolProvider for StaticTools {
    fn tools<'a>(
        &'a self,
        _request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        let tools = self.tools.clone();
        Box::pin(async move { Ok(tools) })
    }
}

struct AskingTool;

impl Tool for AskingTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "ask_confirm",
            "Ask a confirmation question",
            json!({"type": "object", "properties": {}}),
        )
    }

    fn execute(
        &self,
        invocation: ToolInvocation,
        context: ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let mut request = QuestionRequest::new(
                context.run_id.clone(),
                context.session.clone(),
                "Confirm action",
                "Proceed?",
            );
            request.tool_call_id = Some(invocation.call_id);
            let mut decision = QuestionField::new("decision", "Decision", "select");
            decision.options = vec![
                QuestionOption::new("approve", "approve"),
                QuestionOption::new("reject", "reject"),
            ];
            decision.required = true;
            request.fields = vec![decision];
            let _answer = context.questions.ask(request, context.cancel).await?;
            Ok(ToolOutput::text("confirmed"))
        })
    }
}

type ModelEvent = Result<providers::TextEvent, providers::ProviderError>;
type QueuedStreams = Arc<Mutex<VecDeque<mpsc::UnboundedReceiver<ModelEvent>>>>;

struct ChannelModel {
    streams: QueuedStreams,
}

impl ChannelModel {
    fn new(streams: Vec<mpsc::UnboundedReceiver<ModelEvent>>) -> Self {
        Self {
            streams: Arc::new(Mutex::new(streams.into_iter().collect())),
        }
    }
}

impl ModelStream for ChannelModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        if let Some(stream) = agent::test_support::session_title_stream(&request) {
            return Box::pin(async move { Ok(stream) });
        }
        let next = self.streams.lock().unwrap().pop_front();
        Box::pin(async move {
            let Some(mut receiver) = next else {
                return Err(providers::ProviderError::bad_response("no stream queued"));
            };
            let event_stream = stream::poll_fn(move |cx| receiver.poll_recv(cx));
            Ok(Box::pin(event_stream) as ModelEvents)
        })
    }
}

fn default_selection() -> ModelSelection {
    ModelSelection::new(
        "provider",
        providers::Protocol::OpenAiCompletions,
        "model",
        100_000,
        4_096,
    )
    .with_connection_revision("rev-1")
}

fn test_workspace() -> WorkspaceId {
    WorkspaceId::parse("/tmp/agent-resubscribe-test").unwrap()
}

fn build_runtime(
    model: Arc<dyn ModelStream>,
    sessions: Arc<MemorySessions>,
    questions: Arc<dyn QuestionSink>,
    tools: Vec<Arc<dyn Tool>>,
    event_capacity: Option<usize>,
) -> AgentRuntime {
    let selection = default_selection();
    let mut deps = AgentDependencies::new(
        model,
        Arc::new(FixedResolver { selection }),
        sessions,
        Arc::new(MemoryAttachments),
        questions,
        Arc::new(EmptySkills),
        Arc::new(EmptyTeams),
        Arc::new(UnusedRemoteTeams),
        Arc::new(AcceptingAdmission),
        Arc::new(EmptyAutomations),
        Arc::new(FakeClock),
        Arc::new(StaticTools { tools }),
    )
    .with_environment(HostEnvironment {
        platform: "test".to_owned(),
        time_zone: "UTC".to_owned(),
        system_prompt: None,
    });
    if let Some(capacity) = event_capacity {
        deps = deps.with_event_capacity(capacity);
    }
    AgentRuntime::new(deps).expect("runtime")
}

fn snapshot_assistant_text(snapshot: &SessionSnapshot) -> String {
    let mut combined = String::new();
    for message in &snapshot.messages {
        if message.role == SessionMessageRole::Assistant {
            for part in &message.parts {
                if let MessagePart::Text { content, .. } = part {
                    combined.push_str(content);
                }
            }
        }
    }
    combined
}

#[tokio::test]
async fn resubscribe_during_concurrent_deltas_is_monotonic_without_drops_or_duplicates() {
    let (tx, rx) = mpsc::unbounded_channel();
    let model = Arc::new(ChannelModel::new(vec![rx]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model,
        sessions.clone(),
        Arc::new(ControlledQuestions::default()),
        Vec::new(),
        Some(128),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("stream deltas"),
            RunOptions::new(default_selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();

    let total_chunks = 40usize;
    let producer = tokio::spawn(async move {
        for index in 0..total_chunks {
            let _ = tx.send(Ok(providers::TextEvent::TextDelta {
                block_id: "t0".to_owned(),
                text: format!("[{index}]"),
            }));
            tokio::task::yield_now().await;
        }
        let _ = tx.send(Ok(providers::TextEvent::Finished {
            reason: providers::FinishReason::Stop,
        }));
    });

    tokio::task::yield_now().await;
    let (snapshot, mut stream) = runtime.subscribe(&session).await.unwrap();
    let mut reconstructed = snapshot_assistant_text(&snapshot);
    let mut last_sequence = snapshot.sequence;

    while let Some(delivery) = stream.next().await {
        match delivery {
            SessionDelivery::Event { sequence, event } => {
                assert!(sequence > last_sequence);
                last_sequence = sequence;
                if let AgentEvent::Text {
                    delta: Some(delta), ..
                } = &event
                {
                    reconstructed.push_str(delta);
                }
                if matches!(event, AgentEvent::Done { .. }) {
                    break;
                }
            }
            SessionDelivery::ResyncRequired => panic!("unexpected resync with capacity 128"),
            _ => {}
        }
    }

    producer.await.unwrap();
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let expected: String = (0..total_chunks)
        .map(|index| format!("[{index}]"))
        .collect();
    assert_eq!(reconstructed, expected);

    runtime.close_session(&session).await.unwrap();
    let reopened = runtime
        .open_session(test_workspace(), Some(session.file().clone()))
        .await
        .unwrap();
    let (reopened_snapshot, _) = runtime.subscribe(&reopened).await.unwrap();
    assert_eq!(snapshot_assistant_text(&reopened_snapshot), expected);
}

#[tokio::test]
async fn resubscribe_lagged_subscriber_receives_resync_required_once_and_recovers() {
    let (tx, rx) = mpsc::unbounded_channel();
    let model = Arc::new(ChannelModel::new(vec![rx]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model,
        sessions,
        Arc::new(ControlledQuestions::default()),
        Vec::new(),
        Some(4),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let (_initial_snapshot, mut lagged_stream) = runtime.subscribe(&session).await.unwrap();

    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("overflow broadcast"),
            RunOptions::new(default_selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();

    for index in 0..24 {
        let _ = tx.send(Ok(providers::TextEvent::TextDelta {
            block_id: "t0".to_owned(),
            text: format!("{index}-"),
        }));
    }
    let _ = tx.send(Ok(providers::TextEvent::Finished {
        reason: providers::FinishReason::Stop,
    }));
    drop(tx);
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let mut saw_resync = false;
    while let Some(delivery) = tokio::time::timeout(Duration::from_secs(5), lagged_stream.next())
        .await
        .expect("lagged stream event")
    {
        if matches!(delivery, SessionDelivery::ResyncRequired) {
            saw_resync = true;
            break;
        }
    }
    assert!(saw_resync);
    assert!(lagged_stream.next().await.is_none());

    let (recovered_snapshot, _) = runtime.subscribe(&session).await.unwrap();
    let expected: String = (0..24).map(|index| format!("{index}-")).collect();
    assert_eq!(snapshot_assistant_text(&recovered_snapshot), expected);
    assert_eq!(recovered_snapshot.terminal, Some(RunOutcome::Completed));
}

#[tokio::test]
async fn resubscribe_preserves_pending_question_and_reopened_jsonl_matches_replay() {
    let (tx1, rx1) = mpsc::unbounded_channel();
    let (tx2, rx2) = mpsc::unbounded_channel();
    let model = Arc::new(ChannelModel::new(vec![rx1, rx2]));
    let sessions = Arc::new(MemorySessions::new());
    let questions = Arc::new(ControlledQuestions::default());
    let runtime = build_runtime(
        model,
        sessions,
        questions.clone(),
        vec![Arc::new(AskingTool)],
        Some(64),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("ask me"),
            RunOptions::new(default_selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    run.start().unwrap();

    let _ = tx1.send(Ok(providers::TextEvent::ToolCallStarted {
        block_id: "tc0".to_owned(),
        call_id: "call-1".to_owned(),
        name: "ask_confirm".to_owned(),
    }));
    let _ = tx1.send(Ok(providers::TextEvent::ToolCallFinished {
        block_id: "tc0".to_owned(),
        call_id: "call-1".to_owned(),
        arguments: json!({}),
    }));
    let _ = tx1.send(Ok(providers::TextEvent::Finished {
        reason: providers::FinishReason::ToolCalls,
    }));
    drop(tx1);

    questions.asked.notified().await;
    let (mid_snapshot, mut mid_stream) = runtime.subscribe(&session).await.unwrap();
    assert!(mid_snapshot.running);

    questions.release.notify_one();
    let _ = tx2.send(Ok(providers::TextEvent::TextDelta {
        block_id: "t1".to_owned(),
        text: "all done".to_owned(),
    }));
    let _ = tx2.send(Ok(providers::TextEvent::Finished {
        reason: providers::FinishReason::Stop,
    }));
    drop(tx2);

    let mut saw_done = false;
    while let Some(delivery) = mid_stream.next().await {
        if let SessionDelivery::Event {
            event: AgentEvent::Done { outcome, .. },
            ..
        } = delivery
        {
            assert_eq!(outcome, RunOutcome::Completed);
            saw_done = true;
            break;
        }
    }
    assert!(saw_done);
    assert_eq!(run.completion().await, RunOutcome::Completed);

    let (final_snapshot, _) = runtime.subscribe(&session).await.unwrap();
    runtime.close_session(&session).await.unwrap();
    let reopened = runtime
        .open_session(test_workspace(), Some(session.file().clone()))
        .await
        .unwrap();
    let (reopened_snapshot, _) = runtime.subscribe(&reopened).await.unwrap();
    assert_eq!(
        snapshot_assistant_text(&final_snapshot),
        snapshot_assistant_text(&reopened_snapshot)
    );
    assert_eq!(snapshot_assistant_text(&reopened_snapshot), "all done");
}

#[tokio::test]
async fn resubscribe_handles_cancellation_and_failure_states() {
    let (tx_cancel, rx_cancel) = mpsc::unbounded_channel();
    let (tx_fail, rx_fail) = mpsc::unbounded_channel();
    let model = Arc::new(ChannelModel::new(vec![rx_cancel, rx_fail]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model,
        sessions,
        Arc::new(ControlledQuestions::default()),
        Vec::new(),
        Some(64),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();

    let SendOutcome::Prepared(cancel_run) = runtime
        .send(
            &session,
            UserMessage::new("cancel me"),
            RunOptions::new(default_selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    let cancel_run_id = cancel_run.id().clone();
    cancel_run.start().unwrap();
    let _ = tx_cancel.send(Ok(providers::TextEvent::TextDelta {
        block_id: "t0".to_owned(),
        text: "partial".to_owned(),
    }));
    tokio::task::yield_now().await;
    let (_snap, mut cancel_stream) = runtime.subscribe(&session).await.unwrap();
    runtime.stop(&cancel_run_id).await.unwrap();
    assert_eq!(cancel_run.completion().await, RunOutcome::Cancelled);
    drop(tx_cancel);

    let mut observed_cancel = false;
    while let Some(delivery) = cancel_stream.next().await {
        if let SessionDelivery::Event {
            event: AgentEvent::Done { outcome, .. },
            ..
        } = delivery
        {
            assert_eq!(outcome, RunOutcome::Cancelled);
            observed_cancel = true;
            break;
        }
    }
    assert!(observed_cancel);

    let SendOutcome::Prepared(fail_run) = runtime
        .send(
            &session,
            UserMessage::new("fail me"),
            RunOptions::new(default_selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    fail_run.start().unwrap();
    let (_snap2, mut fail_stream) = runtime.subscribe(&session).await.unwrap();
    let _ = tx_fail.send(Err(providers::ProviderError::bad_response("boom")));
    drop(tx_fail);
    let outcome = fail_run.completion().await;
    assert!(matches!(outcome, RunOutcome::Failed(_)));

    let mut observed_error = false;
    let mut observed_done = false;
    while let Some(delivery) = fail_stream.next().await {
        if let SessionDelivery::Event { event, .. } = delivery {
            if matches!(event, AgentEvent::Error { .. }) {
                observed_error = true;
            }
            if matches!(
                event,
                AgentEvent::Done {
                    outcome: RunOutcome::Failed(_),
                    ..
                }
            ) {
                observed_done = true;
                break;
            }
        }
    }
    assert!(observed_error);
    assert!(observed_done);
}

#[tokio::test]
async fn resubscribe_forwards_subagent_events_without_terminating_parent() {
    let (tx_parent_1, rx_parent_1) = mpsc::unbounded_channel();
    let (tx_child, rx_child) = mpsc::unbounded_channel();
    let (tx_parent_2, rx_parent_2) = mpsc::unbounded_channel();
    let model = Arc::new(ChannelModel::new(vec![rx_parent_1, rx_child, rx_parent_2]));
    let sessions = Arc::new(MemorySessions::new());
    let runtime = build_runtime(
        model,
        sessions,
        Arc::new(ControlledQuestions::default()),
        Vec::new(),
        Some(128),
    );
    let session = runtime.create_session(test_workspace()).await.unwrap();
    let (_snap, mut stream) = runtime.subscribe(&session).await.unwrap();

    let SendOutcome::Prepared(run) = runtime
        .send(
            &session,
            UserMessage::new("delegate task"),
            RunOptions::new(default_selection()),
        )
        .await
        .unwrap()
    else {
        panic!("expected prepared run");
    };
    let parent_run_id = run.id().clone();
    run.start().unwrap();

    let _ = tx_parent_1.send(Ok(providers::TextEvent::ToolCallStarted {
        block_id: "tc0".to_owned(),
        call_id: "spawn-1".to_owned(),
        name: "spawn_agent".to_owned(),
    }));
    let _ = tx_parent_1.send(Ok(providers::TextEvent::ToolCallFinished {
        block_id: "tc0".to_owned(),
        call_id: "spawn-1".to_owned(),
        arguments: json!({"name": "worker", "task": "do child work"}),
    }));
    let _ = tx_parent_1.send(Ok(providers::TextEvent::Finished {
        reason: providers::FinishReason::ToolCalls,
    }));
    drop(tx_parent_1);

    let _ = tx_child.send(Ok(providers::TextEvent::TextDelta {
        block_id: "c0".to_owned(),
        text: "child output".to_owned(),
    }));
    let _ = tx_child.send(Ok(providers::TextEvent::Finished {
        reason: providers::FinishReason::Stop,
    }));
    drop(tx_child);

    let _ = tx_parent_2.send(Ok(providers::TextEvent::TextDelta {
        block_id: "p1".to_owned(),
        text: "parent finished".to_owned(),
    }));
    let _ = tx_parent_2.send(Ok(providers::TextEvent::Finished {
        reason: providers::FinishReason::Stop,
    }));
    drop(tx_parent_2);

    let mut saw_subagent_event = false;
    let mut saw_parent_done = false;
    while let Some(delivery) = stream.next().await {
        if let SessionDelivery::Event { event, .. } = delivery {
            match event {
                AgentEvent::SubAgentEvent { .. } => {
                    saw_subagent_event = true;
                }
                AgentEvent::Done { run_id, outcome } => {
                    assert_eq!(run_id, parent_run_id);
                    assert_eq!(outcome, RunOutcome::Completed);
                    saw_parent_done = true;
                    break;
                }
                _ => {}
            }
        }
    }
    assert!(saw_subagent_event);
    assert!(saw_parent_done);
    assert_eq!(run.completion().await, RunOutcome::Completed);
}
