use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use futures::stream::StreamExt;
use logging::Instrument as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Notify, broadcast, watch};

use crate::automation_tool::ManageAutomationTool;
use crate::builtin_tools::{
    AgentMessageTool, GoalGetTool, GoalUpdateTool, InterruptAgentTool, ListAgentsTool, PlanTool,
    ReportTool, SessionQuestionSink, SpawnAgentTool, WaitAgentTool,
};
use crate::codex_tools::{
    ApplyPatchTool, ExecCommandTool, ToolSearchTool, UpdatePlanTool, ViewImageTool, WriteStdinTool,
};
use crate::compaction;
use crate::contracts::{
    AgentApprovalPolicy, AgentCommand, AgentDependencies, AgentError, AgentEvent, AgentQueue,
    AgentStats, AppError, ApprovalDecision, ApprovalRequest, Attachment, ClientToolResult,
    CommandStream, ContextBudget, ContextLimit, ContextUsage, DeliveryMode, ExecutionMode,
    ForkPoint, ForkedSession, FrozenProjectContext, InternalRun, MessagePart, ModelSelection,
    PatchPhase, PluginContextView, PluginToolApproval, QuestionAnswer, QuestionRequest,
    QuestionSink, QueueCommand, QueueOutcome, QueuedMessage, ReportView, RewriteInfo,
    RunCompletion, RunOptions, RunOutcome, RunSource, SessionDelivery, SessionHandle,
    SessionMessage, SessionMessageRole, SessionSnapshot, SessionSummary, SubAgentStatus,
    SubAgentView, TemporaryControl, TemporaryEvents, TemporaryHandle, TemporaryOptions,
    TemporaryRun, TemporaryStatus, ToolAccess, ToolCallView, ToolContent, ToolContext, ToolError,
    ToolInvocation, ToolOutput, ToolRequest, ToolScope, ToolStatus, ToolTiming, UserMessage,
    UserMessageDraft, UserMessageView, usage_from_value,
};
use crate::extensions::{
    AssistantReply, DeliveryKind, PluginRef, PluginRewrite, RebuildReasonV15, ReplyOutcome,
    RequestTriggerV15, RetryDirectiveV15, RetryErrorFallbackV15, TurnInput, TurnOutcome,
};
use crate::plugin_audit::{
    PLUGIN_VIEW_ESTIMATE_METADATA_KEY, PluginReplayMeta, PluginViewEstimateRecord,
};
use crate::stream_gate_v1_5::{AttemptGateBuffer, RetryBudgetTracker};
use crate::tool_results_v1_5::ToolResultRewriteCache;
use crate::memory::{
    MemoryDeleteTool, MemoryListTool, MemoryReadTool, MemorySaveTool, MemorySearchTool,
};
use crate::modes;
use crate::turn::{Turn, TurnCall};

use crate::session::{
    CompactionAnchor, SessionDocument, SessionEntry, SubAgentRecord, new_session_document, now_iso,
};

const MAX_TURNS_PER_RUN: usize = 64;
const MAX_REPEATED_TOOL_FAILURES: u8 = 3;
const COMPACTION_COOLDOWN_TURNS: usize = 3;
const MAX_CONSECUTIVE_LENGTH_COMPACTIONS: u8 = 1;
const MAX_CONSECUTIVE_COMPACTION_FAILURES: u64 = 3;
const PROTECTED_TOOL_RESULTS: &[&str] = &[
    "exit_plan_mode",
    "requestInput",
    "update_plan",
    "getGoal",
    "updateGoal",
];
const SESSION_TITLE_TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const SESSION_TITLE_MAX_OUTPUT_TOKENS: u64 = 64;
const SESSION_TITLE_INPUT_LIMIT_CHARS: usize = 1_000;
const SESSION_TITLE_OUTPUT_LIMIT_CHARS: usize = 60;
pub(crate) const SESSION_TITLE_SYSTEM_PROMPT: &str = "Generate a concise title for this conversation in the user's language. Use the same language and script as the conversation. Reply with plain text only: at most 20 characters for Chinese text or 8 words for English text, no quotes, no markdown, no trailing punctuation, and no prefix such as \"Title:\".";

const MAIN_BUILTIN_TOOLS: &[&str] = &[
    "exec_command",
    "write_stdin",
    "apply_patch",
    "view_image",
    "tool_search",
    "update_plan",
    "exit_plan_mode",
    "getGoal",
    "updateGoal",
    "spawn_agent",
    "send_message",
    "followup_task",
    "wait_agent",
    "interrupt_agent",
    "stop_agent",
    "list_agents",
    "manageAutomation",
    "memory_list",
    "memory_read",
    "memory_search",
    "memory_save",
    "memory_delete",
];
const CHILD_BUILTIN_TOOLS: &[&str] = &[
    "exec_command",
    "write_stdin",
    "apply_patch",
    "view_image",
    "tool_search",
    "update_plan",
    "spawn_agent",
    "send_message",
    "followup_task",
    "wait_agent",
    "interrupt_agent",
    "stop_agent",
    "list_agents",
    "report",
    "memory_list",
    "memory_read",
    "memory_search",
];
const SCHEDULED_BUILTIN_TOOLS: &[&str] = &[
    "exec_command",
    "write_stdin",
    "apply_patch",
    "view_image",
    "tool_search",
    "update_plan",
    "exit_plan_mode",
    "getGoal",
    "updateGoal",
    "spawn_agent",
    "send_message",
    "followup_task",
    "wait_agent",
    "interrupt_agent",
    "stop_agent",
    "list_agents",
    "memory_list",
    "memory_read",
    "memory_search",
    "memory_save",
];
const TEMPORARY_BUILTIN_TOOLS: &[&str] = &[];
const PROMPT_HELP_BUILTIN_TOOLS: &[&str] = &[];

fn builtin_tool_names(scope: ToolScope) -> &'static [&'static str] {
    match scope {
        ToolScope::Main => MAIN_BUILTIN_TOOLS,
        ToolScope::Child => CHILD_BUILTIN_TOOLS,
        ToolScope::Scheduled => SCHEDULED_BUILTIN_TOOLS,
        ToolScope::Temporary => TEMPORARY_BUILTIN_TOOLS,
        ToolScope::PromptHelp => PROMPT_HELP_BUILTIN_TOOLS,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SessionKey {
    workspace: String,
    file: String,
}

pub(crate) enum SessionOpenRequest {
    Current,
    Existing(crate::contracts::SessionFile),
    Named(crate::contracts::SessionFile),
    New,
    NewDraft,
}

impl SessionKey {
    fn new(handle: &SessionHandle) -> Self {
        Self {
            workspace: handle.workspace().as_str().to_owned(),
            file: handle.file().as_str().to_owned(),
        }
    }

    pub(crate) fn from_parts(
        workspace: &crate::contracts::WorkspaceId,
        file: &crate::contracts::SessionFile,
    ) -> Self {
        Self {
            workspace: workspace.as_str().to_owned(),
            file: file.as_str().to_owned(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct SandboxedCommandAutoApprove {
    sessions: Arc<Mutex<HashMap<SessionKey, AgentApprovalPolicy>>>,
}

impl SandboxedCommandAutoApprove {
    pub(crate) fn set_policy(&self, session: SessionKey, policy: AgentApprovalPolicy) {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if policy == AgentApprovalPolicy::AskForApproval {
            sessions.remove(&session);
        } else {
            sessions.insert(session, policy);
        }
    }

    pub(crate) fn policy(&self, session: &SessionKey) -> AgentApprovalPolicy {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(session)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn revoke(&self, session: &SessionKey) {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(session);
    }

    pub(crate) fn allows(&self, session: &SessionKey) -> bool {
        matches!(
            self.policy(session),
            AgentApprovalPolicy::ApproveForMe | AgentApprovalPolicy::FullAccess
        )
    }
}

pub(crate) struct LoadedSession {
    pub(crate) document: SessionDocument,
    revision: Option<crate::contracts::SessionRevision>,
}

#[derive(Clone)]
struct QueueItem {
    id: String,
    content: String,
    frozen: Option<FrozenProjectContext>,
    plugin_rewrites: Vec<PluginRewrite>,
}

#[derive(Default)]
struct QueueState {
    run_id: Option<types::RunId>,
    revision: u64,
    steering: Vec<QueueItem>,
    follow_up: Vec<QueueItem>,
    pending_peer_messages: bool,
}

impl QueueState {
    fn view(&self) -> AgentQueue {
        AgentQueue {
            run_id: self.run_id.clone(),
            revision: self.revision,
            steering: self
                .steering
                .iter()
                .map(|item| QueuedMessage {
                    id: item.id.clone(),
                    content: item.content.clone(),
                })
                .collect(),
            follow_up: self
                .follow_up
                .iter()
                .map(|item| QueuedMessage {
                    id: item.id.clone(),
                    content: item.content.clone(),
                })
                .collect(),
        }
    }
}

pub(crate) struct ActiveRun {
    pub(crate) run_id: types::RunId,
    control: Arc<RunControl>,
    pub(crate) scheduled: bool,
    pub(crate) source: RunSource,
    context_window: u64,
    plugin_context_built: AtomicBool,
}

pub(crate) struct StreamingMessage {
    pub(crate) run_id: types::RunId,
    pub(crate) reply_to: String,
    pub(crate) parts: Vec<StreamingPart>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "in-flight snapshot parts mirror the public message parts"
)]
pub(crate) enum StreamingPart {
    Text { id: String, content: String },
    Thinking { id: String, content: String },
    Tool { id: String, call: ToolCallView },
}

pub(crate) struct SessionState {
    pub(crate) handle: SessionHandle,
    pub(crate) document: Mutex<LoadedSession>,
    pub(crate) events: broadcast::Sender<SessionDelivery>,
    sequence: AtomicU64,
    context_window: AtomicU64,
    max_output_tokens: AtomicU64,
    context_tokens: AtomicU64,
    protocol: Mutex<Option<providers::Protocol>>,
    pub(crate) active: Mutex<Option<ActiveRun>>,
    queue: Mutex<QueueState>,
    pub(crate) queue_notify: Notify,
    terminal: Mutex<Option<RunOutcome>>,
    pub(crate) streaming: Mutex<Option<StreamingMessage>>,
    project_epoch: Mutex<Option<String>>,
    pending_approval_wait: Mutex<HashMap<String, u64>>,
    compaction_failures: Mutex<CompactionFailures>,
    commit_lock: tokio::sync::Mutex<()>,
    closed: AtomicBool,
    close_cancel: types::CancellationToken,
}

#[derive(Default)]
struct CompactionFailures {
    consecutive: u64,
    signature: Option<(String, String, u64)>,
    pause_logged: bool,
}

impl CompactionFailures {
    fn record(&mut self, provider_id: &str, model_id: &str, window: u64, compacted: bool) {
        if compacted {
            self.consecutive = 0;
            self.signature = None;
            self.pause_logged = false;
            return;
        }
        let signature = (provider_id.to_owned(), model_id.to_owned(), window);
        if self.signature.as_ref() != Some(&signature) {
            self.consecutive = 0;
            self.pause_logged = false;
            self.signature = Some(signature);
        }
        self.consecutive = self.consecutive.saturating_add(1);
    }

    fn paused(&self, provider_id: &str, model_id: &str, window: u64) -> bool {
        self.consecutive >= MAX_CONSECUTIVE_COMPACTION_FAILURES
            && self.signature.as_ref().is_some_and(|signature| {
                signature.0 == provider_id && signature.1 == model_id && signature.2 == window
            })
    }
}

impl SessionState {
    fn new(
        handle: SessionHandle,
        document: SessionDocument,
        revision: Option<crate::contracts::SessionRevision>,
        event_capacity: usize,
    ) -> Self {
        let (events, _) = broadcast::channel(event_capacity.max(1));
        Self {
            handle,
            document: Mutex::new(LoadedSession { document, revision }),
            events,
            sequence: AtomicU64::new(0),
            context_window: AtomicU64::new(0),
            max_output_tokens: AtomicU64::new(0),
            context_tokens: AtomicU64::new(0),
            protocol: Mutex::new(None),
            active: Mutex::new(None),
            queue: Mutex::new(QueueState::default()),
            queue_notify: Notify::new(),
            terminal: Mutex::new(None),
            streaming: Mutex::new(None),
            project_epoch: Mutex::new(None),
            pending_approval_wait: Mutex::new(HashMap::new()),
            compaction_failures: Mutex::new(CompactionFailures::default()),
            commit_lock: tokio::sync::Mutex::new(()),
            closed: AtomicBool::new(false),
            close_cancel: types::CancellationToken::new(),
        }
    }

    fn record_approval_wait(&self, call_id: &str, elapsed: Duration) {
        let elapsed_ms = duration_ms(elapsed);
        let mut waits = self
            .pending_approval_wait
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let total = waits.entry(call_id.to_owned()).or_insert(0);
        *total = total.saturating_add(elapsed_ms);
    }

    fn take_approval_wait(&self, call_id: &str) -> Option<u64> {
        self.pending_approval_wait
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(call_id)
    }

    pub(crate) fn project_epoch(&self) -> Option<String> {
        self.project_epoch
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn set_project_epoch(&self, epoch: String) {
        *self
            .project_epoch
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(epoch);
    }

    pub(crate) fn publish(&self, event: AgentEvent) {
        let sequence = self.sequence.fetch_add(1, Ordering::SeqCst) + 1;
        match self.events.send(SessionDelivery::Event { sequence, event }) {
            Ok(_) => {}
            Err(_) => logging::trace!("agent.no_agent_session_subscribers"),
        }
    }

    fn current_sequence(&self) -> u64 {
        self.sequence.load(Ordering::SeqCst)
    }

    pub(crate) fn set_context_selection(&self, selection: &ModelSelection) {
        if self.context_window.load(Ordering::SeqCst) != selection.context_window
            || self.max_output_tokens.load(Ordering::SeqCst) != selection.max_output_tokens
        {
            // The cached request size belongs to the previous selection.
            self.context_tokens.store(0, Ordering::SeqCst);
        }
        self.context_window
            .store(selection.context_window, Ordering::SeqCst);
        self.max_output_tokens
            .store(selection.max_output_tokens, Ordering::SeqCst);
        *self
            .protocol
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(selection.protocol);
    }

    pub(crate) fn context_protocol(&self) -> Option<providers::Protocol> {
        *self
            .protocol
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn cached_context_tokens(&self) -> u64 {
        self.context_tokens.load(Ordering::SeqCst)
    }

    pub(crate) fn store_context_tokens(&self, tokens: u64) {
        self.context_tokens.store(tokens, Ordering::SeqCst);
    }

    fn claim_completion(&self, run_id: &types::RunId) -> bool {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if queue.run_id.as_ref() == Some(run_id)
            && (!queue.steering.is_empty()
                || !queue.follow_up.is_empty()
                || queue.pending_peer_messages)
        {
            return false;
        }
        if active
            .as_ref()
            .is_some_and(|active| &active.run_id == run_id)
        {
            *active = None;
        }
        if queue.run_id.as_ref() == Some(run_id) {
            queue.run_id = None;
            queue.pending_peer_messages = false;
            queue.revision += 1;
        }
        let view = queue.view();
        drop(active);
        drop(queue);
        self.publish(AgentEvent::Queue(view));
        true
    }

    pub(crate) fn notify_peer_message_if_running(&self) -> bool {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(active) = active.as_ref() else {
            return false;
        };
        if queue.run_id.as_ref() != Some(&active.run_id) {
            queue.steering.clear();
            queue.follow_up.clear();
            queue.run_id = Some(active.run_id.clone());
            queue.revision += 1;
        }
        queue.pending_peer_messages = true;
        true
    }

    fn take_pending_peer_messages(&self, run_id: &types::RunId) -> bool {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if queue.run_id.as_ref() == Some(run_id) && queue.pending_peer_messages {
            queue.pending_peer_messages = false;
            true
        } else {
            false
        }
    }

    pub(crate) fn active_run_id(&self) -> Option<types::RunId> {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|active| active.run_id.clone())
    }

    pub(crate) fn is_running(&self) -> bool {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    pub(crate) fn has_steering(&self, run_id: &types::RunId) -> bool {
        let queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.run_id.as_ref() == Some(run_id) && !queue.steering.is_empty()
    }

    fn close(&self) {
        let _active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.closed.store(true, Ordering::SeqCst);
        self.close_cancel.cancel();
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn close_cancel(&self) -> types::CancellationToken {
        self.close_cancel.clone()
    }

    pub(crate) fn take_plugin_context_first_build(&self) -> bool {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match active.as_ref() {
            Some(active) => !active.plugin_context_built.swap(true, Ordering::SeqCst),
            None => true,
        }
    }

    fn is_unpersisted_empty_draft(&self) -> bool {
        let loaded = self
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loaded.revision.is_none()
            && !loaded
                .document
                .branch()
                .iter()
                .any(|entry| entry.role() == Some("user"))
            && !self.is_running()
    }
}

pub(crate) trait RunObserver: Send + Sync {
    fn run_finished(&self, run_id: &types::RunId, outcome: &RunOutcome);
}

pub(crate) struct RunControl {
    id: types::RunId,
    cancel: types::CancellationToken,
    started: AtomicBool,
    finished: AtomicBool,
    outcome_tx: watch::Sender<Option<RunOutcome>>,
    outcome_rx: watch::Receiver<Option<RunOutcome>>,
    session: Option<Weak<SessionState>>,
    observer: Option<Weak<dyn RunObserver>>,
}

impl RunControl {
    fn new(id: types::RunId, session: &Arc<SessionState>) -> Self {
        Self::build(id, Some(Arc::downgrade(session)), None)
    }

    pub(crate) fn observed(id: types::RunId, observer: Weak<dyn RunObserver>) -> Self {
        Self::build(id, None, Some(observer))
    }

    fn build(
        id: types::RunId,
        session: Option<Weak<SessionState>>,
        observer: Option<Weak<dyn RunObserver>>,
    ) -> Self {
        let (outcome_tx, outcome_rx) = watch::channel(None);
        Self {
            id,
            cancel: types::CancellationToken::new(),
            started: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            outcome_tx,
            outcome_rx,
            session,
            observer,
        }
    }

    pub(crate) fn completion(control: &Arc<Self>) -> RunCompletion {
        let control = control.clone();
        Box::pin(async move {
            let mut receiver = control.outcome_rx.clone();
            loop {
                if let Some(outcome) = receiver.borrow().clone() {
                    return outcome;
                }
                if receiver.changed().await.is_err() {
                    return RunOutcome::Interrupted;
                }
            }
        })
    }

    pub(crate) fn finish(&self, outcome: RunOutcome) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(session) = self.session.as_ref().and_then(Weak::upgrade) {
            let mut active = session
                .active
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut terminal = session
                .terminal
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let owns_active = active
                .as_ref()
                .is_some_and(|current| current.run_id == self.id);
            let owns_session = owns_active || (active.is_none() && terminal.is_none());
            if owns_session {
                *terminal = Some(outcome.clone());
                if let RunOutcome::Failed(error)
                | RunOutcome::Limited(error)
                | RunOutcome::ResultUnknown(error) = &outcome
                {
                    session.publish(AgentEvent::Error {
                        error: error.clone().into(),
                    });
                }
                session.publish(AgentEvent::Done {
                    run_id: self.id.clone(),
                    outcome: outcome.clone(),
                });
                if owns_active {
                    *active = None;
                }
            }
        }
        if let Some(observer) = self.observer.as_ref().and_then(Weak::upgrade) {
            observer.run_finished(&self.id, &outcome);
        }
        if self.outcome_tx.send(Some(outcome)).is_err() {
            logging::trace!("agent.no_agent_run_completion_observer");
        }
    }

    pub(crate) fn stop(&self) {
        self.cancel();
        if !self.started.load(Ordering::SeqCst) {
            self.finish(RunOutcome::Cancelled);
        }
    }

    fn belongs_to(&self, session: &Arc<SessionState>) -> bool {
        self.session
            .as_ref()
            .and_then(Weak::upgrade)
            .is_some_and(|current| Arc::ptr_eq(&current, session))
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }

    pub(crate) fn token(&self) -> types::CancellationToken {
        self.cancel.clone()
    }
}

#[derive(Clone)]
pub(crate) struct RunSlot {
    control: Weak<RunControl>,
}

impl RunSlot {
    fn new(control: &Arc<RunControl>) -> Self {
        Self {
            control: Arc::downgrade(control),
        }
    }

    pub(crate) fn cancel(&self) {
        if let Some(control) = self.control.upgrade() {
            control.cancel();
        }
    }

    pub(crate) fn stop(&self) -> Result<(), AgentError> {
        let control = self.control.upgrade().ok_or(AgentError::RunNotFound)?;
        control.cancel();
        if !control.started.load(Ordering::SeqCst) {
            control.finish(RunOutcome::Cancelled);
        }
        Ok(())
    }

    fn belongs_to(&self, session: &Arc<SessionState>) -> bool {
        self.control
            .upgrade()
            .is_some_and(|control| control.belongs_to(session))
    }
}

#[derive(Clone)]
struct PreparedRun {
    state: Arc<SessionState>,
    control: Arc<RunControl>,
    internal: InternalRun,
    message: UserMessage,
    text_attachments: BTreeMap<String, String>,
    options: RunOptions,
    kind: RunKind,
    frozen: Option<FrozenProjectContext>,
    plugin_rewrites: Vec<PluginRewrite>,
    admission: RunAdmissionMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunAdmissionMode {
    External,
    Internal,
}

#[derive(Default)]
pub(crate) struct TurnState {
    active: String,
    last_finished: Option<String>,
}

impl TurnState {
    pub(crate) fn current(&self) -> &str {
        &self.active
    }

    pub(crate) fn task_id(&self, run_id: &types::RunId) -> String {
        if self.active.is_empty() {
            format!("run:{run_id}")
        } else {
            self.active.clone()
        }
    }

    fn set(&mut self, message_id: String) {
        self.active = message_id;
    }

    pub(crate) async fn finish_active(
        &mut self,
        inner: &RuntimeInner,
        state: &SessionState,
        run_id: &types::RunId,
    ) {
        if self.active.is_empty() {
            return;
        }
        self.finish(inner, state, run_id).await;
    }

    pub(crate) async fn finish(
        &mut self,
        inner: &RuntimeInner,
        state: &SessionState,
        run_id: &types::RunId,
    ) {
        let Some(port) = inner.dependencies.project_context().cloned() else {
            return;
        };
        let message_id = self.task_id(run_id);
        if self.last_finished.as_deref() == Some(message_id.as_str()) {
            return;
        }
        if let Err(error) = port
            .finish_turn(state.handle.clone(), run_id.clone(), message_id.clone())
            .await
        {
            logging::warn!(
                error.code = error.code(),
                "agent.project_turn_finalization_failed"
            );
        }
        self.last_finished = Some(message_id);
    }
}

pub(crate) struct LogicalRequestContext {
    pub request_id: String,
    pub turn_index: u32,
    pub build: u32,
    pub attempt: u32,
    pub provider_attempt: u32,
    pub prune_done: bool,
    pub compact_done: bool,
    pub context_compacted: bool,
    pub offload_rebuilds: usize,
    pub pre_turn_disabled: bool,
    pub retry_message: Option<String>,
    pub provider_retry_attempts: usize,
    pub last_base_estimated: u64,
    pub last_effective_estimated: u64,
    pub sent: bool,
    pub pending_retry_directive: Option<(PluginRef, RetryDirectiveV15)>,
    pub last_discarded_buffer: Option<(PluginRef, u32, AttemptGateBuffer)>,
    pub last_audit_id: Option<String>,
    pub last_trigger: RequestTriggerV15,
    pub last_rebuild_reason: Option<RebuildReasonV15>,
    pub retry_message_committed: bool,
    pub retry_fallback_mode: Option<RetryErrorFallbackV15>,
}

impl LogicalRequestContext {
    pub(crate) fn new(turn_index: u32) -> Self {
        Self {
            request_id: uuid::Uuid::new_v4().to_string(),
            turn_index,
            build: 0,
            attempt: 0,
            provider_attempt: 0,
            prune_done: false,
            compact_done: false,
            context_compacted: false,
            offload_rebuilds: 0,
            pre_turn_disabled: false,
            retry_message: None,
            provider_retry_attempts: 0,
            last_base_estimated: 0,
            last_effective_estimated: 0,
            sent: false,
            pending_retry_directive: None,
            last_discarded_buffer: None,
            last_audit_id: None,
            last_trigger: RequestTriggerV15::Initial,
            last_rebuild_reason: None,
            retry_message_committed: false,
            retry_fallback_mode: None,
        }
    }
}

pub(crate) struct RunV15State {
    pub compaction_cooldown: Option<(u64, usize)>,
    pub tool_result_cache: ToolResultRewriteCache,
    pub retry_budget: RetryBudgetTracker,
}

impl RunV15State {
    pub(crate) fn new() -> Self {
        Self {
            compaction_cooldown: None,
            tool_result_cache: ToolResultRewriteCache::new(),
            retry_budget: RetryBudgetTracker::new(),
        }
    }

    pub(crate) fn begin_request(&mut self) {
        self.retry_budget.plugin_retries_this_request = 0;
        self.retry_budget.per_plugin_retries_this_request.clear();
        self.retry_budget.total_streams_this_request = 0;
        self.retry_budget.gate_wall_ms_this_request = 0;
        self.retry_budget.non_gate_wall_ms_this_request = 0;
    }
}

pub(crate) struct AssistantPersistV15 {
    pub request_id: String,
    pub build: u32,
    pub sent_view_estimate: Option<PluginViewEstimateRecord>,
    pub plugin_replayed: Option<PluginReplayMeta>,
    pub audit_id: Option<String>,
}

pub(crate) struct V15UsageSnapshot {
    pub threshold_estimate: u64,
    pub base_estimated: u64,
    pub effective_estimated: u64,
}

#[derive(Clone)]
pub(crate) enum RunKind {
    Chat,
    Resend { original_id: String },
    Rewind { original_id: String },
    Compact { instructions: Option<String> },
    GoalStart { id: String, revision: u64 },
}

struct RewindCommit {
    parent: Option<String>,
    selection: ModelSelection,
    timestamp: String,
}

pub struct RunHandle {
    id: types::RunId,
    control: Arc<RunControl>,
    start: Arc<dyn Fn() -> Result<(), AgentError> + Send + Sync>,
}

impl RunHandle {
    pub(crate) fn attach(
        id: types::RunId,
        control: Arc<RunControl>,
        start: Arc<dyn Fn() -> Result<(), AgentError> + Send + Sync>,
    ) -> Self {
        Self { id, control, start }
    }

    pub fn id(&self) -> &types::RunId {
        &self.id
    }

    pub fn start(&self) -> Result<(), AgentError> {
        if self
            .control
            .started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(());
        }
        if self.control.cancel.is_cancelled() {
            self.control.finish(RunOutcome::Cancelled);
            return Err(AgentError::Cancelled);
        }
        match (self.start)() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.control.finish(RunOutcome::Failed(error.clone()));
                Err(error)
            }
        }
    }

    pub fn completion(&self) -> RunCompletion {
        RunControl::completion(&self.control)
    }
}

impl Drop for RunHandle {
    fn drop(&mut self) {
        if !self.control.started.load(Ordering::SeqCst) && !self.control.cancel.is_cancelled() {
            self.control.cancel();
            self.control.finish(RunOutcome::Cancelled);
        }
    }
}

#[non_exhaustive]
pub enum SendOutcome {
    Prepared(RunHandle),
    Queued {
        run_id: types::RunId,
        message_id: String,
        queue_revision: u64,
    },
}

#[expect(
    clippy::large_enum_variant,
    reason = "public command result mirrors the session API"
)]
#[non_exhaustive]
pub enum CommandOutcome {
    SessionChanged(SessionSnapshot),
    Branched(SessionHandle),
    Prepared(RunHandle),
}

pub struct EventStream {
    receiver: broadcast::Receiver<SessionDelivery>,
    last_sequence: u64,
    closed: bool,
}

impl EventStream {
    pub async fn next(&mut self) -> Option<SessionDelivery> {
        if self.closed {
            return None;
        }
        loop {
            match self.receiver.recv().await {
                Ok(SessionDelivery::Event { sequence, event }) => {
                    if sequence <= self.last_sequence {
                        continue;
                    }
                    self.last_sequence = sequence;
                    return Some(SessionDelivery::Event { sequence, event });
                }
                Ok(SessionDelivery::ResyncRequired) => {
                    self.closed = true;
                    return Some(SessionDelivery::ResyncRequired);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    self.closed = true;
                    return Some(SessionDelivery::ResyncRequired);
                }
                Err(broadcast::error::RecvError::Closed) => {
                    self.closed = true;
                    return None;
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct AgentRuntime {
    inner: Arc<RuntimeInner>,
    temporary: crate::temporary::TemporaryRegistry,
}

pub(crate) struct RuntimeInner {
    pub(crate) dependencies: AgentDependencies,
    pub(crate) sessions: Mutex<HashMap<SessionKey, Arc<SessionState>>>,
    pub(crate) runs: Mutex<HashMap<types::RunId, RunSlot>>,
    pub(crate) automation: Mutex<crate::automation::AutomationManager>,
    pub(crate) command_sessions: crate::codex_tools::CommandSessions,
    pub(crate) sandboxed_auto_approve: SandboxedCommandAutoApprove,
    pub(crate) finalizing_subagents: Mutex<HashSet<SessionKey>>,
}

impl AgentRuntime {
    pub fn new(dependencies: AgentDependencies) -> Result<Self, AgentError> {
        Ok(Self {
            inner: Arc::new(RuntimeInner {
                dependencies,
                sessions: Mutex::new(HashMap::new()),
                runs: Mutex::new(HashMap::new()),
                automation: Mutex::new(crate::automation::AutomationManager::default()),
                command_sessions: crate::codex_tools::command_sessions(),
                sandboxed_auto_approve: SandboxedCommandAutoApprove::default(),
                finalizing_subagents: Mutex::new(HashSet::new()),
            }),
            temporary: Default::default(),
        })
    }

    pub async fn open_session(
        &self,
        workspace: crate::contracts::WorkspaceId,
        file: Option<crate::contracts::SessionFile>,
    ) -> Result<SessionHandle, AgentError> {
        let inner = self.inner.clone();
        let request = match file {
            Some(file) => SessionOpenRequest::Existing(file),
            None => SessionOpenRequest::Current,
        };
        inner.open_session(workspace, request).await
    }

    pub async fn create_session(
        &self,
        workspace: crate::contracts::WorkspaceId,
    ) -> Result<SessionHandle, AgentError> {
        let inner = self.inner.clone();
        inner.open_session(workspace, SessionOpenRequest::New).await
    }

    pub async fn create_session_with_file(
        &self,
        workspace: crate::contracts::WorkspaceId,
        file: crate::contracts::SessionFile,
    ) -> Result<SessionHandle, AgentError> {
        let inner = self.inner.clone();
        inner
            .open_session(workspace, SessionOpenRequest::Named(file))
            .await
    }

    pub fn set_session_approval_policy(
        &self,
        session: &SessionHandle,
        policy: AgentApprovalPolicy,
    ) {
        let key = SessionKey::new(session);
        let sessions = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !sessions.contains_key(&key) {
            return;
        }
        drop(sessions);
        self.inner.sandboxed_auto_approve.set_policy(key, policy);
    }

    pub fn session_approval_policy(&self, session: &SessionHandle) -> AgentApprovalPolicy {
        self.inner
            .sandboxed_auto_approve
            .policy(&SessionKey::new(session))
    }

    pub fn allow_sandboxed_commands(&self, session: &SessionHandle) {
        self.set_session_approval_policy(session, AgentApprovalPolicy::ApproveForMe);
    }

    pub fn revoke_sandboxed_commands(&self, session: &SessionHandle) {
        self.inner
            .sandboxed_auto_approve
            .revoke(&SessionKey::new(session));
    }

    pub fn sandboxed_commands_allowed(&self, session: &SessionHandle) -> bool {
        self.inner
            .sandboxed_auto_approve
            .allows(&SessionKey::new(session))
    }

    pub async fn fork_session(
        &self,
        source: &SessionHandle,
        entry_id: &str,
        point: ForkPoint,
    ) -> Result<ForkedSession, AgentError> {
        let state = self
            .inner
            .session_state(source)
            .ok_or(AgentError::SessionNotFound)?;
        let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
        let new_file = crate::contracts::SessionFile::new();
        let new_id = uuid::Uuid::new_v4().to_string();
        let source_session_id = source.session_id().as_str().to_owned();
        let target_file_stem = new_file.as_str().to_owned();
        let (bytes, draft, retained_audit_requests) = {
            let loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let active = state
                .active
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if active.is_some() {
                return Err(AgentError::RunActive);
            }
            if loaded.document.readonly() {
                return Err(AgentError::SessionInvalid);
            }
            let draft = match point {
                ForkPoint::Before => {
                    let entry = loaded
                        .document
                        .entry(entry_id)
                        .ok_or(AgentError::ForkPointInvalid)?;
                    if entry.role() != Some("user") {
                        return Err(AgentError::ForkPointInvalid);
                    }
                    let metadata = user_metadata(&loaded.document, entry_id);
                    Some(UserMessageDraft {
                        text: metadata
                            .as_ref()
                            .and_then(|metadata| metadata.content.clone())
                            .unwrap_or_else(|| entry.text_content()),
                        mentions: metadata
                            .as_ref()
                            .map(|metadata| metadata.mentions.clone())
                            .unwrap_or_default(),
                        attachments: metadata
                            .as_ref()
                            .map(|metadata| metadata.attachments.clone())
                            .unwrap_or_default(),
                    })
                }
                ForkPoint::Through => None,
            };
            let fork = loaded
                .document
                .fork_document(entry_id, point, new_id.clone(), timestamp.clone())?;
            let retained = fork.retained_plugin_audit_request_ids();
            (fork.encode()?, draft, retained)
        };
        self.inner
            .dependencies
            .sessions
            .create(source.workspace().clone(), new_file.clone(), bytes)
            .await?;
        let session = self
            .inner
            .clone()
            .open_session(
                source.workspace().clone(),
                SessionOpenRequest::Existing(new_file),
            )
            .await?;
        if let Some(root) = self.inner.dependencies.audit_root()
            && let Err(error) = crate::plugin_audit::PluginAuditStore::new(
                root.as_path().to_path_buf(),
            )
            .fork_session(
                &source_session_id,
                &new_id,
                &target_file_stem,
                Some(&retained_audit_requests),
            )
        {
            logging::warn!(reason = %error, "agent.plugin_audit_unavailable");
        }
        logging::info!(
            session_id = %session.session_id(),
            source_session_id = %source.session_id(),
            "agent session forked"
        );
        Ok(ForkedSession { session, draft })
    }

    pub async fn fork_session_at_end(
        &self,
        source: &SessionHandle,
    ) -> Result<ForkedSession, AgentError> {
        let state = self
            .inner
            .session_state(source)
            .ok_or(AgentError::SessionNotFound)?;
        let entry_id = {
            let loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loaded
                .document
                .branch()
                .into_iter()
                .rev()
                .find(|entry| entry.role() == Some("assistant"))
                .map(|entry| entry.id.clone())
                .ok_or(AgentError::ForkPointInvalid)?
        };
        self.fork_session(source, &entry_id, ForkPoint::Through)
            .await
    }

    pub async fn list_sessions(
        &self,
        workspace: &crate::contracts::WorkspaceId,
    ) -> Result<Vec<SessionSummary>, AgentError> {
        crate::session_list::list(&self.inner, workspace).await
    }

    pub async fn close_session(&self, session: &SessionHandle) -> Result<(), AgentError> {
        let started = Instant::now();
        let key = SessionKey::new(session);
        self.inner.sandboxed_auto_approve.revoke(&key);
        let state = {
            let sessions = self
                .inner
                .sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let state = sessions
                .get(&key)
                .cloned()
                .ok_or(AgentError::SessionNotFound)?;
            state.close();
            state
        };
        self.inner.wait_for_idle(&state).await;
        let removed = {
            let mut sessions = self
                .inner
                .sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if sessions
                .get(&key)
                .is_some_and(|existing| Arc::ptr_eq(existing, &state))
            {
                sessions.remove(&key).is_some()
            } else {
                false
            }
        };
        if removed {
            self.inner.sandboxed_auto_approve.revoke(&key);
        }
        let released = self.inner.release_runs(&state);
        logging::info!(
            session_id = %session.session_id(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            released_runs = released,
            "agent.session_closed"
        );
        logging::debug!(released_runs = released, "agent.session_state_released");
        Ok(())
    }

    pub async fn discard_draft_session(
        &self,
        workspace: &crate::contracts::WorkspaceId,
        file: &crate::contracts::SessionFile,
    ) -> Result<bool, AgentError> {
        let key = SessionKey::from_parts(workspace, file);
        let state = {
            let sessions = self
                .inner
                .sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            sessions.get(&key).cloned()
        };
        let Some(state) = state else {
            return Ok(false);
        };
        if state.is_closed() || !state.is_unpersisted_empty_draft() {
            return Ok(false);
        }
        state.close();
        self.inner.wait_for_idle(&state).await;
        let removed = {
            let mut sessions = self
                .inner
                .sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if sessions
                .get(&key)
                .is_some_and(|existing| Arc::ptr_eq(existing, &state))
            {
                sessions.remove(&key).is_some()
            } else {
                false
            }
        };
        if removed {
            self.inner.sandboxed_auto_approve.revoke(&key);
        }
        self.inner.release_runs(&state);
        Ok(removed)
    }

    pub async fn create_temporary(
        &self,
        options: TemporaryOptions,
    ) -> Result<TemporaryHandle, AgentError> {
        crate::temporary::create(self.temporary.clone(), options)
    }

    pub async fn run_temporary(
        &self,
        handle: &TemporaryHandle,
        run: TemporaryRun,
    ) -> Result<(RunHandle, TemporaryEvents), AgentError> {
        crate::temporary::run(self.temporary.clone(), self.inner.clone(), handle, run).await
    }

    pub async fn control_temporary(
        &self,
        handle: &TemporaryHandle,
        run_id: Option<types::RunId>,
        action: TemporaryControl,
    ) -> Result<TemporaryStatus, AgentError> {
        crate::temporary::control(self.temporary.clone(), handle, run_id, action).await
    }

    pub async fn submit_client_tool_result(
        &self,
        handle: &TemporaryHandle,
        call_id: String,
        result: ClientToolResult,
    ) -> Result<(), AgentError> {
        crate::temporary::submit(self.temporary.clone(), handle, call_id, result)
    }

    pub async fn send(
        &self,
        session: &SessionHandle,
        message: UserMessage,
        options: RunOptions,
    ) -> Result<SendOutcome, AgentError> {
        self.send_with_context(session, message, options, None)
            .await
    }

    pub async fn send_with_context(
        &self,
        session: &SessionHandle,
        message: UserMessage,
        options: RunOptions,
        context: Option<FrozenProjectContext>,
    ) -> Result<SendOutcome, AgentError> {
        self.send_with_context_cancellable(
            session,
            message,
            options,
            context,
            types::CancellationToken::new(),
        )
        .await
    }

    pub async fn send_with_context_cancellable(
        &self,
        session: &SessionHandle,
        mut message: UserMessage,
        options: RunOptions,
        context: Option<FrozenProjectContext>,
        cancel: types::CancellationToken,
    ) -> Result<SendOutcome, AgentError> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let state = self.session_state(session)?;
        message.validate()?;
        crate::mentions::validate_mentions(&message.content, &message.mentions)?;
        let initial_queued = queued_delivery(&state, &message, &options)?;
        if initial_queued.is_none() && options.selection.is_none() {
            return Err(AgentError::ModelUnavailable);
        }
        let delivery = match initial_queued {
            Some((_, DeliveryMode::Steer)) => DeliveryKind::Steer,
            Some((_, DeliveryMode::FollowUp)) => DeliveryKind::FollowUp,
            None => DeliveryKind::Immediate,
        };
        let (rewritten, plugin_rewrites) = self
            .inner
            .apply_before_turn(
                &state,
                RunSource::User,
                delivery,
                message.content.clone(),
                message.attachments.len() as u32,
                &cancel,
            )
            .await?;
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        message.content = rewritten;
        message.validate()?;
        crate::mentions::validate_mentions(&message.content, &message.mentions)?;
        if let Some((active_run, delivery)) = queued_delivery(&state, &message, &options)? {
            let frozen = if message.content.trim().is_empty() && message.automation.is_none() {
                None
            } else {
                match context.as_ref() {
                    Some(context) => Some(context.clone()),
                    None => {
                        self.inner
                            .freeze_project_context(&state, &message, &cancel)
                            .await?
                    }
                }
            };
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let message_id = uuid::Uuid::new_v4().to_string();
            let mut queue = state
                .queue
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if state.active_run_id().as_ref() != Some(&active_run) {
                return Err(AgentError::RunActive);
            }
            if queue.run_id.as_ref() != Some(&active_run) {
                queue.steering.clear();
                queue.follow_up.clear();
                queue.pending_peer_messages = false;
                queue.run_id = Some(active_run.clone());
                queue.revision += 1;
            }
            let item = QueueItem {
                id: message_id.clone(),
                content: message.content.clone(),
                frozen,
                plugin_rewrites,
            };
            match delivery {
                DeliveryMode::Steer => {
                    queue.steering.push(item);
                    state.queue_notify.notify_one();
                }
                DeliveryMode::FollowUp => queue.follow_up.push(item),
            }
            queue.revision += 1;
            let queue_view = queue.view();
            let revision = queue_view.revision;
            drop(queue);
            state.publish(AgentEvent::Accepted {
                run_id: active_run.clone(),
                message: QueuedMessage {
                    id: message_id.clone(),
                    content: message.content,
                },
                mode: delivery,
            });
            state.publish(AgentEvent::Queue(queue_view));
            return Ok(SendOutcome::Queued {
                run_id: active_run,
                message_id,
                queue_revision: revision,
            });
        }
        let selection = options
            .selection
            .clone()
            .ok_or(AgentError::ModelUnavailable)?;
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        self.inner.validate_selection(&selection, &cancel).await?;
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        message.mentions = crate::mentions::prepare_mentions(
            session.workspace(),
            &message.content,
            &message.mentions,
            self.inner.dependencies.attachments.as_ref(),
            self.inner.dependencies.execution_host(),
            &cancel,
        )
        .await?;
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let text_attachments = self
            .inner
            .inline_text_attachments(session.workspace(), &message.attachments, &cancel)
            .await?;
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let internal = InternalRun {
            run_id: types::RunId::new(),
            workspace: session.workspace().clone(),
            session: session.clone(),
            source: RunSource::User,
        };
        self.inner
            .prepare_with_text_attachments(
                state,
                internal,
                message,
                text_attachments,
                options,
                RunKind::Chat,
                context,
                plugin_rewrites,
                RunAdmissionMode::External,
            )
            .map(SendOutcome::Prepared)
    }

    pub async fn stop(&self, run: &types::RunId) -> Result<(), AgentError> {
        self.inner.prune_runs();
        let slot = self
            .inner
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(run)
            .cloned()
            .ok_or(AgentError::RunNotFound)?;
        slot.stop()
    }

    pub async fn prompt_decisions(
        &self,
        session: &SessionHandle,
    ) -> Result<Vec<crate::contracts::PromptDecisionView>, AgentError> {
        let state = self.session_state(session)?;
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok(loaded.document.prompt_decisions())
    }

    pub async fn subscribe(
        &self,
        session: &SessionHandle,
    ) -> Result<(SessionSnapshot, EventStream), AgentError> {
        let state = self.session_state(session)?;
        let receiver = state.events.subscribe();
        let snapshot = build_snapshot(&state);
        let last_sequence = snapshot.sequence;
        Ok((
            snapshot,
            EventStream {
                receiver,
                last_sequence,
                closed: false,
            },
        ))
    }

    pub async fn queue(&self, session: &SessionHandle) -> Result<AgentQueue, AgentError> {
        let state = self.session_state(session)?;
        Ok(state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .view())
    }

    pub async fn edit_queued(
        &self,
        session: &SessionHandle,
        command: QueueCommand,
    ) -> Result<QueueOutcome, AgentError> {
        let state = self.session_state(session)?;
        if let QueueCommand::Edit { content, .. } = &command
            && content.trim().is_empty()
        {
            return Err(AgentError::InvalidCommand("queued_message".to_owned()));
        }
        let (run_id, message_id, revision) = match &command {
            QueueCommand::Edit {
                run_id,
                message_id,
                revision,
                ..
            }
            | QueueCommand::Take {
                run_id,
                message_id,
                revision,
            }
            | QueueCommand::Steer {
                run_id,
                message_id,
                revision,
            } => (run_id.clone(), message_id.clone(), *revision),
        };
        let mut edited_content = None;
        let mut edited_rewrites = None;
        if let QueueCommand::Edit { content, .. } = &command {
            let steering = {
                let active_run = state.active_run_id();
                let queue = state
                    .queue
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(active_run) = &active_run {
                    if run_id != *active_run {
                        return Err(AgentError::QueueConflict);
                    }
                } else if queue.run_id.as_ref() != Some(&run_id) {
                    return Err(AgentError::QueueConflict);
                }
                if queue.revision != revision {
                    return Err(AgentError::QueueConflict);
                }
                if queue.steering.iter().any(|item| item.id == message_id) {
                    true
                } else if queue.follow_up.iter().any(|item| item.id == message_id) {
                    false
                } else {
                    return Err(AgentError::QueueConflict);
                }
            };
            let delivery = if steering {
                DeliveryKind::Steer
            } else {
                DeliveryKind::FollowUp
            };
            let cancel = types::CancellationToken::new();
            let (rewritten, rewrites) = self
                .inner
                .apply_before_turn(
                    &state,
                    RunSource::User,
                    delivery,
                    content.clone(),
                    0,
                    &cancel,
                )
                .await?;
            crate::mentions::validate_mentions(&rewritten, &[])?;
            if rewritten.trim().is_empty() {
                return Err(AgentError::InvalidCommand("queued_message".to_owned()));
            }
            edited_content = Some(rewritten);
            edited_rewrites = Some(rewrites);
        }
        let active_run = state.active_run_id();
        if let Some(active_run) = &active_run {
            if run_id != *active_run {
                return Err(AgentError::QueueConflict);
            }
        } else if state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .run_id
            .as_ref()
            != Some(&run_id)
        {
            return Err(AgentError::QueueConflict);
        }
        let mut queue = state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if queue.revision != revision {
            return Err(AgentError::QueueConflict);
        }
        let (position, steering) = queue
            .steering
            .iter()
            .position(|item| item.id == message_id)
            .map(|position| (position, true))
            .or_else(|| {
                queue
                    .follow_up
                    .iter()
                    .position(|item| item.id == message_id)
                    .map(|position| (position, false))
            })
            .ok_or(AgentError::QueueConflict)?;
        let mut message = if steering {
            queue.steering.remove(position)
        } else {
            queue.follow_up.remove(position)
        };
        match command {
            QueueCommand::Edit { content, .. } => {
                message.content = edited_content.unwrap_or(content);
                if let Some(rewrites) = edited_rewrites {
                    message.plugin_rewrites = rewrites;
                }
                if steering {
                    queue.steering.insert(position, message.clone());
                } else {
                    queue.follow_up.insert(position, message.clone());
                }
            }
            QueueCommand::Take { .. } => {}
            QueueCommand::Steer { .. } => {
                queue.steering.push(message.clone());
                state.queue_notify.notify_one();
            }
        }
        queue.revision += 1;
        let view = queue.view();
        drop(queue);
        state.publish(AgentEvent::Queue(view.clone()));
        Ok(QueueOutcome {
            queue: view,
            message: Some(QueuedMessage {
                id: message.id,
                content: message.content,
            }),
        })
    }

    pub async fn apply(
        &self,
        session: &SessionHandle,
        command: AgentCommand,
    ) -> Result<CommandOutcome, AgentError> {
        let state = self.session_state(session)?;
        {
            let document = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if document.document.readonly() {
                return Err(AgentError::SessionInvalid);
            }
            if document.document.subagent_info().is_some() {
                return Err(AgentError::InvalidCommand("main_session".to_owned()));
            }
        }
        match command {
            AgentCommand::PromptDecision {
                call_id,
                node,
                decision,
            } => {
                ensure_idle(&state)?;
                let Some(session_node) = session.file().prompt_help_node() else {
                    return Err(AgentError::InvalidCommand("prompt_decision".to_owned()));
                };
                if session_node != node || call_id.trim().is_empty() {
                    return Err(AgentError::InvalidCommand("prompt_decision".to_owned()));
                }
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                let view = crate::contracts::PromptDecisionView {
                    call_id: call_id.clone(),
                    node: node.clone(),
                    decision,
                };
                let data = serde_json::json!({
                    "callId": call_id,
                    "node": node,
                    "decision": decision.as_str(),
                });
                self.inner
                    .commit(&state, |document| {
                        document.append_custom("openflowPromptDecision", data, &timestamp)
                    })
                    .await?;
                state.publish(AgentEvent::PromptDecision(view));
                Ok(CommandOutcome::SessionChanged(build_snapshot(&state)))
            }
            AgentCommand::Rename { name, expected } => {
                ensure_idle(&state)?;
                if state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .revision
                    .is_none()
                {
                    return Err(AgentError::SessionNotFound);
                }
                let name = name.trim();
                if name.is_empty() || name.chars().count() > 120 {
                    return Err(AgentError::InvalidCommand("name".to_owned()));
                }
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                let name = name.to_owned();
                self.inner
                    .commit_checked(&state, expected.as_ref(), |document| {
                        document.append_session_info(&name, &timestamp)?;
                        Ok(())
                    })
                    .await?;
                Ok(CommandOutcome::SessionChanged(build_snapshot(&state)))
            }
            AgentCommand::Branch { entry_id, reply_to } => {
                ensure_idle(&state)?;
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                let new_file = crate::contracts::SessionFile::new();
                let new_id = uuid::Uuid::new_v4().to_string();
                let bytes = {
                    let document = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let branch = document.document.branch_document(
                        entry_id.as_deref(),
                        reply_to.as_deref(),
                        new_id,
                        timestamp,
                    )?;
                    branch.encode()?
                };
                self.inner
                    .dependencies
                    .sessions
                    .create(session.workspace().clone(), new_file.clone(), bytes)
                    .await?;
                let handle = self
                    .inner
                    .clone()
                    .open_session(
                        session.workspace().clone(),
                        SessionOpenRequest::Existing(new_file),
                    )
                    .await?;
                Ok(CommandOutcome::Branched(handle))
            }
            AgentCommand::Resend {
                message_id,
                options,
            } => {
                ensure_idle(&state)?;
                let selection = options
                    .selection
                    .clone()
                    .ok_or(AgentError::ModelUnavailable)?;
                let cancel = types::CancellationToken::new();
                self.inner.validate_selection(&selection, &cancel).await?;
                let (content, attachments, text_attachments, mentions, plugin_rewrites, stored) = {
                    let document = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let entry = document
                        .document
                        .entry(&message_id)
                        .ok_or(AgentError::InvalidCommand("message".to_owned()))?;
                    if entry.role() != Some("user") {
                        return Err(AgentError::InvalidCommand("message".to_owned()));
                    }
                    let metadata = user_metadata(&document.document, &message_id);
                    let mut stored_contexts = crate::context::stored_project_contexts_for_epoch(
                        &document.document,
                        state.handle.session_id().as_str(),
                        state.project_epoch().as_deref(),
                    );
                    let stored = stored_contexts.remove(&message_id);
                    (
                        metadata
                            .as_ref()
                            .and_then(|metadata| metadata.content.clone())
                            .unwrap_or_else(|| entry.text_content()),
                        metadata
                            .as_ref()
                            .map(|metadata| metadata.attachments.clone())
                            .unwrap_or_default(),
                        metadata
                            .as_ref()
                            .map(|metadata| metadata.text_attachments.clone())
                            .unwrap_or_default(),
                        metadata
                            .as_ref()
                            .map(|metadata| metadata.mentions.clone())
                            .unwrap_or_default(),
                        metadata
                            .as_ref()
                            .map(|metadata| metadata.plugin_rewrites.clone())
                            .unwrap_or_default(),
                        stored,
                    )
                };
                let message = UserMessage {
                    content,
                    attachments,
                    mentions,
                    automation: None,
                };
                let frozen = match stored {
                    Some(frozen) => Some(frozen),
                    None => {
                        self.inner
                            .freeze_project_context(&state, &message, &cancel)
                            .await?
                    }
                };
                let internal = InternalRun {
                    run_id: types::RunId::new(),
                    workspace: session.workspace().clone(),
                    session: session.clone(),
                    source: RunSource::User,
                };
                self.inner
                    .prepare_with_text_attachments(
                        state,
                        internal,
                        message,
                        text_attachments,
                        options,
                        RunKind::Resend {
                            original_id: message_id,
                        },
                        frozen,
                        plugin_rewrites,
                        RunAdmissionMode::External,
                    )
                    .map(CommandOutcome::Prepared)
            }
            AgentCommand::Rewind {
                message_id,
                mut message,
                options,
            } => {
                ensure_idle(&state)?;
                if state.handle.file().prompt_help_node().is_some() {
                    return Err(AgentError::InvalidCommand("rewind".to_owned()));
                }
                let selection = options
                    .selection
                    .clone()
                    .ok_or(AgentError::ModelUnavailable)?;
                let cancel = types::CancellationToken::new();
                self.inner.validate_selection(&selection, &cancel).await?;
                {
                    let document = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let on_branch = document
                        .document
                        .branch()
                        .iter()
                        .any(|entry| entry.id == message_id && entry.role() == Some("user"));
                    if !on_branch {
                        return Err(AgentError::InvalidCommand("message".to_owned()));
                    }
                    if let Some(metadata) = user_metadata(&document.document, &message_id)
                        && (metadata.delivery.is_some() || metadata.automation.is_some())
                    {
                        return Err(AgentError::InvalidCommand("message".to_owned()));
                    }
                }
                message.automation = None;
                message.validate()?;
                crate::mentions::validate_mentions(&message.content, &message.mentions)?;
                let (rewritten, plugin_rewrites) = self
                    .inner
                    .apply_before_turn(
                        &state,
                        RunSource::User,
                        DeliveryKind::Immediate,
                        message.content.clone(),
                        message.attachments.len() as u32,
                        &cancel,
                    )
                    .await?;
                message.content = rewritten;
                message.validate()?;
                crate::mentions::validate_mentions(&message.content, &message.mentions)?;
                ensure_idle(&state)?;
                message.mentions = crate::mentions::prepare_mentions(
                    session.workspace(),
                    &message.content,
                    &message.mentions,
                    self.inner.dependencies.attachments.as_ref(),
                    self.inner.dependencies.execution_host(),
                    &cancel,
                )
                .await?;
                let text_attachments = self
                    .inner
                    .inline_text_attachments(session.workspace(), &message.attachments, &cancel)
                    .await?;
                let frozen = if message.content.trim().is_empty() && message.automation.is_none() {
                    None
                } else {
                    self.inner
                        .freeze_project_context(&state, &message, &cancel)
                        .await?
                };
                let internal = InternalRun {
                    run_id: types::RunId::new(),
                    workspace: session.workspace().clone(),
                    session: session.clone(),
                    source: RunSource::User,
                };
                self.inner
                    .prepare_with_text_attachments(
                        state,
                        internal,
                        message,
                        text_attachments,
                        options,
                        RunKind::Rewind {
                            original_id: message_id,
                        },
                        frozen,
                        plugin_rewrites,
                        RunAdmissionMode::External,
                    )
                    .map(CommandOutcome::Prepared)
            }
            AgentCommand::DeleteMessages {
                entry_ids,
                reply_to,
            } => {
                ensure_idle(&state)?;
                if entry_ids.is_empty() == reply_to.is_none() {
                    return Err(AgentError::InvalidCommand("delete".to_owned()));
                }
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                self.inner
                    .commit(&state, |document| {
                        document.apply_delete(&entry_ids, reply_to.as_deref(), &timestamp)
                    })
                    .await?;
                // The cached request size belongs to the deleted messages.
                state.store_context_tokens(0);
                Ok(CommandOutcome::SessionChanged(build_snapshot(&state)))
            }
            AgentCommand::Compact {
                instructions,
                options,
            } => {
                ensure_idle(&state)?;
                {
                    let document = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if !modes::has_messages(&document.document) {
                        return Err(AgentError::NothingToCompact);
                    }
                }
                let selection = options
                    .selection
                    .clone()
                    .ok_or(AgentError::ModelUnavailable)?;
                let cancel = types::CancellationToken::new();
                self.inner.validate_selection(&selection, &cancel).await?;
                let internal = InternalRun {
                    run_id: types::RunId::new(),
                    workspace: session.workspace().clone(),
                    session: session.clone(),
                    source: RunSource::User,
                };
                self.prepare(
                    state,
                    internal,
                    UserMessage::new(""),
                    options,
                    RunKind::Compact { instructions },
                    None,
                    RunAdmissionMode::External,
                )
                .map(CommandOutcome::Prepared)
            }
            AgentCommand::SetContextLimit { limit } => {
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                self.inner
                    .commit(&state, |document| {
                        document.append_context_limit_change(limit, &timestamp)?;
                        Ok(())
                    })
                    .await?;
                self.inner.publish_stats_for_session(&state);
                Ok(CommandOutcome::SessionChanged(build_snapshot(&state)))
            }
            AgentCommand::Plan { enabled } => {
                ensure_idle(&state)?;
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                let plan = self
                    .inner
                    .commit(&state, |document| {
                        modes::save_plan(document, enabled, &timestamp)
                    })
                    .await?;
                state.publish(AgentEvent::Plan(plan));
                Ok(CommandOutcome::SessionChanged(build_snapshot(&state)))
            }
            AgentCommand::Goal(command) => {
                let running = state.is_running();
                if running {
                    match &command {
                        crate::contracts::GoalCommand::Pause { .. }
                        | crate::contracts::GoalCommand::Clear { .. } => {
                            if let Some(active) = state
                                .active
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .as_ref()
                            {
                                active.control.cancel();
                            }
                        }
                        _ => return Err(AgentError::RunActive),
                    }
                }
                let timestamp = now_iso(self.inner.dependencies.clock.as_ref());
                let goal = self
                    .inner
                    .commit(&state, |document| {
                        modes::apply_goal_command(document, &command, running, &timestamp)
                    })
                    .await?;
                state.publish(AgentEvent::Goal(goal));
                Ok(CommandOutcome::SessionChanged(build_snapshot(&state)))
            }
            AgentCommand::StartGoal {
                id,
                revision,
                options,
            } => {
                ensure_idle(&state)?;
                let selection = options
                    .selection
                    .clone()
                    .ok_or(AgentError::ModelUnavailable)?;
                let cancel = types::CancellationToken::new();
                self.inner.validate_selection(&selection, &cancel).await?;
                let (content, goal_id) = {
                    let document = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let goal = modes::read_goal(&document.document, false)
                        .ok_or(AgentError::GoalConflict)?;
                    if goal.id != id
                        || goal.revision != revision
                        || goal.status != crate::contracts::GoalStatus::Active
                    {
                        return Err(AgentError::GoalConflict);
                    }
                    (String::new(), goal.id)
                };
                if goal_id.is_empty() {
                    return Err(AgentError::GoalConflict);
                }
                let internal = InternalRun {
                    run_id: types::RunId::new(),
                    workspace: session.workspace().clone(),
                    session: session.clone(),
                    source: RunSource::User,
                };
                self.prepare(
                    state,
                    internal,
                    UserMessage::new(content),
                    options,
                    RunKind::GoalStart { id, revision },
                    None,
                    RunAdmissionMode::External,
                )
                .map(CommandOutcome::Prepared)
            }
        }
    }

    fn session_state(&self, session: &SessionHandle) -> Result<Arc<SessionState>, AgentError> {
        self.inner
            .session_state(session)
            .ok_or(AgentError::SessionNotFound)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run preparation carries explicit message metadata"
    )]
    fn prepare(
        &self,
        state: Arc<SessionState>,
        internal: InternalRun,
        message: UserMessage,
        options: RunOptions,
        kind: RunKind,
        frozen: Option<FrozenProjectContext>,
        admission: RunAdmissionMode,
    ) -> Result<RunHandle, AgentError> {
        self.inner
            .prepare(state, internal, message, options, kind, frozen, admission)
    }

    pub async fn start_automations(&self) -> Result<(), AgentError> {
        let manager = self.inner.clone();
        crate::automation::start(manager).await
    }

    pub async fn stop_automations(&self, timeout: Duration) -> Result<(), AgentError> {
        crate::automation::stop(self.inner.clone(), timeout).await
    }

    pub async fn automations(
        &self,
        workspace: crate::contracts::WorkspaceId,
    ) -> Result<Vec<crate::contracts::Automation>, AgentError> {
        crate::automation::list(self.inner.clone(), workspace).await
    }

    pub async fn update_automation(
        &self,
        workspace: crate::contracts::WorkspaceId,
        command: crate::contracts::AutomationCommand,
    ) -> Result<Vec<crate::contracts::Automation>, AgentError> {
        crate::automation::update(self.inner.clone(), workspace, command).await
    }
}

fn ensure_idle(state: &SessionState) -> Result<(), AgentError> {
    if state.is_running() {
        Err(AgentError::RunActive)
    } else {
        Ok(())
    }
}

fn queued_delivery(
    state: &SessionState,
    message: &UserMessage,
    options: &RunOptions,
) -> Result<Option<(types::RunId, DeliveryMode)>, AgentError> {
    let Some(active_run) = state.active_run_id() else {
        return Ok(None);
    };
    if state.handle.file().prompt_help_node().is_some() {
        return Err(AgentError::RunActive);
    }
    let Some(delivery) = options.delivery else {
        return Err(AgentError::RunActive);
    };
    if !message.attachments.is_empty() || !message.mentions.is_empty() {
        return Err(AgentError::InvalidCommand("queued_message".to_owned()));
    }
    Ok(Some((active_run, delivery)))
}

pub(crate) fn summary_name(document: &SessionDocument) -> Option<String> {
    document.name().or_else(|| {
        document
            .first_user_text()
            .map(|text| text.chars().take(60).collect())
    })
}

fn bounded_session_title_input(text: &str) -> String {
    text.trim()
        .chars()
        .map(|character| {
            if character.is_control() && !matches!(character, '\n' | '\t' | '\r') {
                ' '
            } else {
                character
            }
        })
        .take(SESSION_TITLE_INPUT_LIMIT_CHARS)
        .collect()
}

fn sanitize_generated_title(raw: &str) -> Option<String> {
    let line = raw.lines().map(str::trim).find(|line| !line.is_empty())?;
    let line = line
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    let mut text = line.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let before = text.clone();
        text = text.trim().to_owned();
        loop {
            let previous = text.clone();
            text = text
                .trim_start_matches(|character: char| {
                    matches!(
                        character,
                        '"' | '\'' | '`' | '「' | '」' | '《' | '》' | '“' | '”' | '‘' | '’'
                    )
                })
                .trim_end_matches(|character: char| {
                    matches!(
                        character,
                        '"' | '\'' | '`' | '「' | '」' | '《' | '》' | '“' | '”' | '‘' | '’'
                    )
                })
                .trim()
                .to_owned();
            text = text
                .trim_end_matches(|character: char| {
                    matches!(
                        character,
                        '。' | '.' | ',' | '!' | '?' | '！' | '？' | '，' | '、'
                    )
                })
                .trim()
                .to_owned();
            if text == previous {
                break;
            }
        }
        let trimmed = text.as_str();
        if let Some(rest) = trimmed.strip_prefix('#') {
            text = rest.trim_start().to_owned();
        } else if let Some(rest) = trimmed.strip_prefix('-') {
            text = rest.trim_start().to_owned();
        } else if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "title:") {
            text = rest.trim_start().to_owned();
        } else if let Some(rest) = strip_ascii_prefix_ignore_case(trimmed, "title：") {
            text = rest.trim_start().to_owned();
        } else if let Some(rest) = trimmed
            .strip_prefix("标题：")
            .or_else(|| trimmed.strip_prefix("标题:"))
        {
            text = rest.trim_start().to_owned();
        }
        text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text == before {
            break;
        }
    }
    let truncated: String = text
        .chars()
        .take(SESSION_TITLE_OUTPUT_LIMIT_CHARS)
        .collect();
    let title = truncated
        .trim_end_matches(|character: char| {
            matches!(
                character,
                '。' | '.' | ',' | '!' | '?' | '！' | '？' | '，' | '、' | ' '
            )
        })
        .trim();
    if title.is_empty() {
        None
    } else {
        Some(title.to_owned())
    }
}

fn strip_ascii_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| text.get(prefix.len()..))
        .flatten()
}

fn automatic_session_name(message: &UserMessage) -> Option<String> {
    let triggered = message.automation.is_some()
        || !message.attachments.is_empty()
        || !message.mentions.is_empty()
        || message.content.trim_start().starts_with("/skill:");
    if !triggered {
        return None;
    }
    let content = mention_text(message.content.trim(), &message.mentions);
    let name = message
        .automation
        .as_ref()
        .map(|automation| automation.name.clone())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| Some(content).filter(|content| !content.is_empty()))
        .or_else(|| {
            message
                .attachments
                .first()
                .map(|attachment| attachment.name.clone())
        })
        .or_else(|| {
            message
                .mentions
                .first()
                .map(|mention| mention.label.clone())
        })?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some(name.chars().take(60).collect())
}

fn mention_text(content: &str, mentions: &[crate::contracts::AgentMention]) -> String {
    let mut text = content.to_owned();
    for mention in mentions {
        text = text.replace(
            &format!("{{{{mention:{}}}}}", mention.id),
            &format!("@{}", mention.label),
        );
    }
    text
}

impl RuntimeInner {
    pub(crate) async fn open_session(
        self: Arc<Self>,
        workspace: crate::contracts::WorkspaceId,
        request: SessionOpenRequest,
    ) -> Result<SessionHandle, AgentError> {
        let started = Instant::now();
        let replace_draft = matches!(&request, SessionOpenRequest::New);
        let existing = match &request {
            SessionOpenRequest::Existing(file) => {
                let key = SessionKey::from_parts(&workspace, file);
                self.sessions
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get(&key)
                    .cloned()
            }
            SessionOpenRequest::Named(file) => {
                let key = SessionKey::from_parts(&workspace, file);
                self.sessions
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get(&key)
                    .filter(|state| state.is_unpersisted_empty_draft())
                    .cloned()
            }
            SessionOpenRequest::Current => self
                .workspace_unpersisted_drafts(&workspace)
                .into_iter()
                .next()
                .map(|(_, state)| state),
            SessionOpenRequest::New | SessionOpenRequest::NewDraft => None,
        };
        if let Some(existing) = existing {
            if !existing.is_closed() {
                return Ok(existing.handle.clone());
            }
            self.wait_for_idle(&existing).await;
        }
        let (file, document, revision) = match request {
            SessionOpenRequest::Existing(file) => {
                let stored = self
                    .dependencies
                    .sessions
                    .load(workspace.clone(), file.clone())
                    .await?;
                let document = match SessionDocument::parse(&stored.bytes) {
                    Ok(document) => document,
                    Err(error) => {
                        let confirmed = SessionDocument::parse_confirmed_prefix(&stored.bytes);
                        if confirmed.is_foreign() {
                            logging::warn!(
                                error.code = AgentError::SessionInvalid.code(),
                                "agent.foreign_agent_session_refused"
                            );
                            return Err(AgentError::SessionInvalid);
                        }
                        logging::warn!(error.code = error.code(), "agent.session_opened_read_only");
                        confirmed.document()
                    }
                };
                (file, document, Some(stored.revision))
            }
            SessionOpenRequest::Named(file) => {
                match self
                    .dependencies
                    .sessions
                    .load(workspace.clone(), file.clone())
                    .await
                {
                    Ok(_) => return Err(AgentError::SessionWriteConflict),
                    Err(AgentError::SessionNotFound) => {}
                    Err(error) => return Err(error),
                }
                let timestamp = now_iso(self.dependencies.clock.as_ref());
                let session_id = uuid::Uuid::new_v4().to_string();
                let document =
                    new_session_document(session_id, workspace.as_str().to_owned(), timestamp);
                (file, document, None)
            }
            SessionOpenRequest::Current
            | SessionOpenRequest::New
            | SessionOpenRequest::NewDraft => {
                if replace_draft {
                    self.discard_unpersisted_drafts(&workspace).await;
                }
                let timestamp = now_iso(self.dependencies.clock.as_ref());
                let session_id = uuid::Uuid::new_v4().to_string();
                let file = crate::contracts::SessionFile::new();
                let document =
                    new_session_document(session_id, workspace.as_str().to_owned(), timestamp);
                (file, document, None)
            }
        };
        let session_id = match types::SessionId::parse(&document.header_id()) {
            Ok(session_id) => session_id,
            Err(_) => {
                let stem = file
                    .as_str()
                    .strip_suffix(".jsonl")
                    .unwrap_or(file.as_str());
                types::SessionId::parse(stem).map_err(|_| AgentError::SessionInvalid)?
            }
        };
        let handle = SessionHandle::new(workspace, file.clone(), session_id);
        let state = Arc::new(SessionState::new(
            handle.clone(),
            document,
            revision,
            self.dependencies.event_capacity(),
        ));
        let key = SessionKey::new(&handle);
        {
            let mut sessions = self
                .sessions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match sessions.entry(key) {
                std::collections::hash_map::Entry::Occupied(existing)
                    if !existing.get().is_closed() =>
                {
                    return Ok(existing.get().handle.clone());
                }
                std::collections::hash_map::Entry::Occupied(mut existing) => {
                    existing.insert(state);
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(state);
                }
            }
        }
        logging::info!(
            session_id = %handle.session_id(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "agent.session_opened"
        );
        Ok(handle)
    }

    fn workspace_unpersisted_drafts(
        &self,
        workspace: &crate::contracts::WorkspaceId,
    ) -> Vec<(SessionKey, Arc<SessionState>)> {
        let sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions
            .iter()
            .filter(|(key, state)| {
                key.workspace == workspace.as_str()
                    && !state.is_closed()
                    && state.is_unpersisted_empty_draft()
            })
            .map(|(key, state)| (key.clone(), state.clone()))
            .collect()
    }

    async fn discard_unpersisted_drafts(&self, workspace: &crate::contracts::WorkspaceId) {
        for (key, state) in self.workspace_unpersisted_drafts(workspace) {
            state.close();
            self.wait_for_idle(&state).await;
            let removed = {
                let mut sessions = self
                    .sessions
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if sessions
                    .get(&key)
                    .is_some_and(|existing| Arc::ptr_eq(existing, &state))
                {
                    sessions.remove(&key).is_some()
                } else {
                    false
                }
            };
            if removed {
                self.sandboxed_auto_approve.revoke(&key);
            }
            self.release_runs(&state);
        }
    }

    pub(crate) fn session_state(&self, handle: &SessionHandle) -> Option<Arc<SessionState>> {
        let key = SessionKey::new(handle);
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
            .filter(|state| !state.is_closed())
            .cloned()
    }

    pub(crate) async fn validate_selection(
        &self,
        selection: &ModelSelection,
        cancel: &types::CancellationToken,
    ) -> Result<(), AgentError> {
        selection.validate()?;
        let request = crate::contracts::ModelResolveRequest {
            provider_id: selection.provider_id.clone(),
            model_id: selection.model_id.clone(),
            thinking_level: selection.thinking_level,
            protocol: Some(selection.protocol),
        };
        match self
            .dependencies
            .model_resolver
            .resolve(request, cancel.clone())
            .await
        {
            Ok(_) => Ok(()),
            Err(AgentError::UnsupportedReasoningEffort) => {
                Err(AgentError::UnsupportedReasoningEffort)
            }
            Err(AgentError::Cancelled) => Err(AgentError::Cancelled),
            Err(_) => Ok(()),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run preparation carries explicit message metadata"
    )]
    pub(crate) fn prepare(
        self: &Arc<Self>,
        state: Arc<SessionState>,
        internal: InternalRun,
        message: UserMessage,
        options: RunOptions,
        kind: RunKind,
        frozen: Option<FrozenProjectContext>,
        admission: RunAdmissionMode,
    ) -> Result<RunHandle, AgentError> {
        self.prepare_with_text_attachments(
            state,
            internal,
            message,
            BTreeMap::new(),
            options,
            kind,
            frozen,
            Vec::new(),
            admission,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run preparation carries explicit message metadata"
    )]
    pub(crate) fn prepare_with_text_attachments(
        self: &Arc<Self>,
        state: Arc<SessionState>,
        internal: InternalRun,
        message: UserMessage,
        text_attachments: BTreeMap<String, String>,
        options: RunOptions,
        kind: RunKind,
        frozen: Option<FrozenProjectContext>,
        plugin_rewrites: Vec<PluginRewrite>,
        admission: RunAdmissionMode,
    ) -> Result<RunHandle, AgentError> {
        if state.is_closed() {
            return Err(AgentError::SessionNotFound);
        }
        if state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .document
            .readonly()
        {
            return Err(AgentError::SessionInvalid);
        }
        if let Some(frozen) = &frozen
            && !frozen.epoch().is_empty()
        {
            state.set_project_epoch(frozen.epoch().to_owned());
        }
        self.prune_runs();
        let mut active = state
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.is_closed() {
            return Err(AgentError::SessionNotFound);
        }
        if active.is_some() {
            return Err(AgentError::RunActive);
        }
        let run_id = internal.run_id.clone();
        let control = Arc::new(RunControl::new(run_id.clone(), &state));
        let scheduled = matches!(internal.source, RunSource::Automation { .. });
        let source = internal.source.clone();
        let context_window = options
            .selection
            .as_ref()
            .map(|selection| selection.context_window)
            .unwrap_or(0);
        if let Some(selection) = options.selection.as_ref() {
            state.set_context_selection(selection);
        } else {
            state.context_window.store(0, Ordering::SeqCst);
            state.max_output_tokens.store(0, Ordering::SeqCst);
            *state
                .protocol
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        }
        *active = Some(ActiveRun {
            run_id: run_id.clone(),
            control: control.clone(),
            scheduled,
            source,
            context_window,
            plugin_context_built: AtomicBool::new(false),
        });
        drop(active);
        *state
            .terminal
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(run_id.clone(), RunSlot::new(&control));
        let prepared = PreparedRun {
            state,
            control: control.clone(),
            internal,
            message,
            text_attachments,
            options,
            kind,
            frozen,
            plugin_rewrites,
            admission,
        };
        let prepared = Arc::new(Mutex::new(Some(prepared)));
        let start_inner = self.clone();
        let start: Arc<dyn Fn() -> Result<(), AgentError> + Send + Sync> = Arc::new(move || {
            let prepared = prepared
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(prepared) = prepared {
                let inner = start_inner.clone();
                tokio::spawn(async move {
                    inner.start_prepared(prepared).await;
                });
            }
            Ok(())
        });
        Ok(RunHandle {
            id: run_id,
            control,
            start,
        })
    }

    fn prune_runs(&self) {
        let mut runs = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        runs.retain(|_, slot| slot.control.strong_count() > 0);
    }

    fn release_runs(&self, state: &Arc<SessionState>) -> usize {
        let mut runs = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = runs.len();
        runs.retain(|_, slot| slot.control.strong_count() > 0 && !slot.belongs_to(state));
        before.saturating_sub(runs.len())
    }

    async fn wait_for_idle(&self, state: &Arc<SessionState>) {
        loop {
            let control = {
                let active = state
                    .active
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                active.as_ref().map(|active| active.control.clone())
            };
            let Some(control) = control else {
                break;
            };
            if !control.started.load(Ordering::SeqCst) {
                control.cancel();
                control.finish(RunOutcome::Cancelled);
                let mut active = state
                    .active
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if active
                    .as_ref()
                    .is_some_and(|slot| Arc::ptr_eq(&slot.control, &control))
                {
                    *active = None;
                }
                continue;
            }
            RunControl::completion(&control).await;
            tokio::task::yield_now().await;
        }
    }

    async fn start_prepared(self: Arc<Self>, mut prepared: PreparedRun) {
        if prepared.control.cancel.is_cancelled() {
            let mut turn = TurnState::default();
            turn.finish(&self, &prepared.state, &prepared.internal.run_id)
                .await;
            prepared.control.finish(RunOutcome::Cancelled);
            return;
        }
        if matches!(
            &prepared.internal.source,
            RunSource::SubAgent { .. } | RunSource::Automation { .. }
        ) && !matches!(&prepared.kind, RunKind::Compact { .. })
        {
            let cancel = prepared.control.cancel.clone();
            let outcome = tokio::select! {
                biased;
                () = cancel.cancelled() => Err(AgentError::Cancelled),
                result = self.apply_internal_before_turn(&mut prepared, &cancel) => result,
            };
            if let Err(error) = outcome {
                let mut turn = TurnState::default();
                turn.finish(&self, &prepared.state, &prepared.internal.run_id)
                    .await;
                prepared.control.finish(run_failure(error));
                return;
            }
        }
        if matches!(prepared.admission, RunAdmissionMode::External) {
            let control = prepared.control.clone();
            let outcome = self.execute_run(prepared).await;
            control.finish(outcome);
            return;
        }
        let completion = RunControl::completion(&prepared.control);
        match self
            .dependencies
            .admission
            .bind(
                prepared.internal.clone(),
                completion,
                prepared.control.cancel.clone(),
            )
            .await
        {
            Ok(()) => {
                let control = prepared.control.clone();
                let outcome = self.execute_run(prepared).await;
                control.finish(outcome);
            }
            Err(error) => {
                let mut turn = TurnState::default();
                turn.finish(&self, &prepared.state, &prepared.internal.run_id)
                    .await;
                prepared.control.finish(RunOutcome::Failed(error));
            }
        }
    }

    pub(crate) async fn commit<T>(
        &self,
        state: &SessionState,
        mutate: impl FnOnce(&mut SessionDocument) -> Result<T, AgentError>,
    ) -> Result<T, AgentError> {
        self.commit_checked(state, None, mutate).await
    }

    async fn commit_checked<T>(
        &self,
        state: &SessionState,
        expected_revision: Option<&crate::contracts::SessionRevision>,
        mutate: impl FnOnce(&mut SessionDocument) -> Result<T, AgentError>,
    ) -> Result<T, AgentError> {
        let _commit = state.commit_lock.lock().await;
        let (value, candidate, bytes, expected) = {
            let loaded = state
                .document
                .lock()
                .map_err(|_| AgentError::SessionInvalid)?;
            if let Some(expected_revision) = expected_revision
                && loaded.revision.as_ref() != Some(expected_revision)
            {
                return Err(AgentError::SessionWriteConflict);
            }
            let mut candidate = loaded.document.clone();
            let value = mutate(&mut candidate)?;
            let bytes = candidate.encode()?;
            (value, candidate, bytes, loaded.revision.clone())
        };
        let materialize = expected.is_none()
            && candidate
                .branch()
                .iter()
                .any(|entry| entry.role() == Some("user"));
        if expected.is_none() && !materialize {
            let mut loaded = state
                .document
                .lock()
                .map_err(|_| AgentError::SessionInvalid)?;
            loaded.document = candidate;
            return Ok(value);
        }
        let revision = match expected {
            Some(expected) => {
                self.dependencies
                    .sessions
                    .replace(
                        state.handle.workspace().clone(),
                        state.handle.file().clone(),
                        expected,
                        bytes,
                    )
                    .await?
            }
            None => {
                self.dependencies
                    .sessions
                    .create(
                        state.handle.workspace().clone(),
                        state.handle.file().clone(),
                        bytes,
                    )
                    .await?
            }
        };
        let mut loaded = state
            .document
            .lock()
            .map_err(|_| AgentError::SessionInvalid)?;
        loaded.document = candidate;
        loaded.revision = Some(revision);
        Ok(value)
    }
}

fn user_metadata(document: &SessionDocument, message_id: &str) -> Option<UserMetadata> {
    document
        .branch()
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.custom_type(),
                Some("openflowUserMessage") | Some("openflowAttachments")
            )
        })
        .filter_map(|entry| serde_json::from_value::<UserMetadata>(entry.data()?.clone()).ok())
        .find(|metadata| metadata.message_id == message_id)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UserMetadata {
    pub(crate) message_id: String,
    pub(crate) content: Option<String>,
    #[serde(default)]
    pub(crate) attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) text_attachments: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) mentions: Vec<crate::contracts::AgentMention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) plugin_rewrites: Vec<PluginRewrite>,
    delivery: Option<DeliveryMode>,
    automation: Option<crate::contracts::AutomationSource>,
    queue_id: Option<String>,
}

struct CancelOnDrop(types::CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl RuntimeInner {
    async fn apply_internal_before_turn(
        &self,
        prepared: &mut PreparedRun,
        cancel: &types::CancellationToken,
    ) -> Result<(), AgentError> {
        let source = prepared.internal.source.clone();
        let original = prepared.message.content.clone();
        let attachment_count = prepared.message.attachments.len() as u32;
        let (rewritten, rewrites) = self
            .apply_before_turn(
                &prepared.state,
                source,
                DeliveryKind::Immediate,
                original.clone(),
                attachment_count,
                cancel,
            )
            .await?;
        if rewritten == original && rewrites.is_empty() {
            return Ok(());
        }
        prepared.message.content = rewritten;
        prepared.message.validate()?;
        crate::mentions::validate_mentions(&prepared.message.content, &prepared.message.mentions)?;
        prepared.plugin_rewrites = rewrites;
        Ok(())
    }

    async fn apply_before_turn(
        &self,
        state: &SessionState,
        source: RunSource,
        delivery: DeliveryKind,
        text: String,
        attachment_count: u32,
        cancel: &types::CancellationToken,
    ) -> Result<(String, Vec<PluginRewrite>), AgentError> {
        if state.handle.file().prompt_help_node().is_some() {
            return Ok((text, Vec::new()));
        }
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let original = text.clone();
        let session_id = state.handle.session_id().as_str().to_owned();
        let scope = Self::run_scope(state, &source);
        let hook_cancel = cancel.child_token();
        let _guard = CancelOnDrop(hook_cancel.clone());
        let outcome = self
            .dependencies
            .extensions()
            .before_turn(
                TurnInput {
                    session_id,
                    scope,
                    source,
                    delivery,
                    text,
                    attachment_count,
                },
                hook_cancel.clone(),
            )
            .await?;
        if cancel.is_cancelled() || hook_cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        match outcome {
            TurnOutcome::Continue => Ok((original, Vec::new())),
            TurnOutcome::Rewritten { text, rewrites } => Ok((text, rewrites)),
        }
    }

    fn collect_run_assistant_output(
        state: &SessionState,
        existing_entry_ids: &HashSet<String>,
    ) -> Option<(String, Vec<String>)> {
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut last_text = None;
        let mut tool_names = Vec::new();
        for entry in loaded.document.branch() {
            if existing_entry_ids.contains(&entry.id) || entry.role() != Some("assistant") {
                continue;
            }
            let Some(content) = entry.content().and_then(Value::as_array) else {
                continue;
            };
            let mut texts = Vec::new();
            for part in content {
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(text) = part.get("text").and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            texts.push(text.to_owned());
                        }
                    }
                    Some("toolCall") => {
                        if let Some(name) = part.get("name").and_then(Value::as_str) {
                            tool_names.push(name.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            let text = texts.join("\n");
            if !text.trim().is_empty() {
                last_text = Some(text);
            }
        }
        last_text.map(|text| (text, tool_names))
    }

    fn spawn_after_assistant(
        self: &Arc<Self>,
        state: &Arc<SessionState>,
        kind: &RunKind,
        source: &RunSource,
        outcome: &RunOutcome,
        assistant_output: Option<(String, Vec<String>)>,
    ) {
        if !matches!(
            kind,
            RunKind::Chat | RunKind::Resend { .. } | RunKind::GoalStart { .. }
        ) {
            return;
        }
        let reply_outcome = match outcome {
            RunOutcome::Completed => ReplyOutcome::Completed,
            RunOutcome::Failed(_) => ReplyOutcome::Failed,
            RunOutcome::Cancelled
            | RunOutcome::Interrupted
            | RunOutcome::Limited(_)
            | RunOutcome::ResultUnknown(_) => return,
        };
        let scope = Self::run_scope(state, source);
        if scope == ToolScope::PromptHelp {
            return;
        }
        let Some((text, tool_names)) = assistant_output else {
            return;
        };
        let reply = AssistantReply {
            session_id: state.handle.session_id().as_str().to_owned(),
            scope,
            source: source.clone(),
            outcome: reply_outcome,
            text,
            tool_names,
        };
        let cancel = state.close_cancel();
        let hook_cancel = cancel.clone();
        let extensions = self.dependencies.extensions().clone();
        let inner = self.clone();
        let state = state.clone();
        tokio::spawn(async move {
            let contexts = tokio::select! {
                biased;
                contexts = extensions.after_assistant(reply, hook_cancel) => contexts,
                _ = cancel.cancelled() => return,
            };
            if cancel.is_cancelled() || contexts.is_empty() || state.is_closed() {
                return;
            }
            let timestamp = now_iso(inner.dependencies.clock.as_ref());
            let persisted = tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                result = inner.commit(&state, |document| {
                    for context in contexts {
                        document.append_plugin_context(
                            &context.plugin.id,
                            &context.plugin.name,
                            &context.plugin.version,
                            &context.text,
                            &timestamp,
                        )?;
                    }
                    Ok(())
                }) => result,
            };
            match persisted {
                Ok(()) => state.publish(AgentEvent::PluginContextsChanged),
                Err(error) => {
                    logging::warn!(error.code = error.code(), "agent.plugin_context_not_recorded");
                }
            }
        });
    }
}

fn run_failure(error: AgentError) -> RunOutcome {
    match error {
        AgentError::Cancelled => RunOutcome::Cancelled,
        error => RunOutcome::Failed(error),
    }
}

impl RuntimeInner {
    async fn execute_run(self: Arc<Self>, prepared: PreparedRun) -> RunOutcome {
        let started = Instant::now();
        let run_id = prepared.internal.run_id.clone();
        let session_id = prepared.state.handle.session_id().clone();
        logging::info!(agent_run_id = %run_id, session_id = %session_id, "agent.run_started");
        let span = logging::info_span!("run", agent_run_id = %run_id, session_id = %session_id);
        let result = self
            .clone()
            .execute_run_inner(prepared)
            .instrument(span)
            .await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match &result {
            RunOutcome::Completed => {
                logging::info!(
                    agent_run_id = %run_id,
                    session_id = %session_id,
                    duration_ms,
                    "agent.run_completed"
                )
            }
            RunOutcome::Cancelled => {
                logging::info!(
                    agent_run_id = %run_id,
                    session_id = %session_id,
                    duration_ms,
                    "agent.run_cancelled"
                )
            }
            RunOutcome::Failed(error) => logging::error!(
                agent_run_id = %run_id,
                session_id = %session_id,
                error.code = error.code(),
                duration_ms,
                "agent.run_failed"
            ),
            RunOutcome::Limited(error) => logging::warn!(
                agent_run_id = %run_id,
                session_id = %session_id,
                error.code = error.code(),
                duration_ms,
                "agent.run_limited"
            ),
            RunOutcome::Interrupted => {
                logging::warn!(
                    agent_run_id = %run_id,
                    session_id = %session_id,
                    duration_ms,
                    "agent.run_interrupted"
                )
            }
            RunOutcome::ResultUnknown(error) => logging::error!(
                agent_run_id = %run_id,
                session_id = %session_id,
                error.code = error.code(),
                duration_ms,
                "agent.run_result_unknown"
            ),
        }
        crate::codex_tools::kill_sessions_for_run(&self.command_sessions, &run_id).await;
        result
    }

    async fn execute_run_inner(self: Arc<Self>, prepared: PreparedRun) -> RunOutcome {
        let state = prepared.state.clone();
        let run_id = prepared.internal.run_id.clone();
        let kind = prepared.kind.clone();
        let source = prepared.internal.source.clone();
        let existing_entry_ids: HashSet<String> = {
            let loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loaded
                .document
                .branch()
                .into_iter()
                .map(|entry| entry.id.clone())
                .collect()
        };
        let mut turn = TurnState::default();
        let result = self.clone().execute_run_body(prepared, &mut turn).await;
        turn.finish(&self, &state, &run_id).await;
        let assistant_output = Self::collect_run_assistant_output(&state, &existing_entry_ids);
        self.spawn_after_assistant(&state, &kind, &source, &result, assistant_output);
        result
    }

    async fn execute_run_body(
        self: Arc<Self>,
        prepared: PreparedRun,
        turn: &mut TurnState,
    ) -> RunOutcome {
        let PreparedRun {
            state,
            control,
            internal,
            message,
            text_attachments,
            options,
            kind,
            frozen,
            plugin_rewrites,
            admission: _,
        } = prepared;
        let run_id = internal.run_id.clone();
        let Some(selection) = options.selection.clone() else {
            return RunOutcome::Failed(AgentError::ModelUnavailable);
        };
        let cancel = control.cancel.clone();
        let scope = Self::run_scope(&state, &internal.source);
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        if matches!(kind, RunKind::Compact { .. }) {
            let RunKind::Compact { instructions } = kind else {
                return RunOutcome::Failed(AgentError::RunFailed);
            };
            return match self
                .compact_run(&state, &selection, instructions.as_deref(), None, &cancel)
                .await
            {
                Ok(Compaction::Compacted) => {
                    record_compaction_result(&state, &selection, true);
                    RunOutcome::Completed
                }
                Ok(Compaction::NothingToCompact) => {
                    RunOutcome::Failed(AgentError::NothingToCompact)
                }
                Ok(Compaction::Failed) => RunOutcome::Failed(AgentError::CompactionFailed),
                Err(error) => run_failure(error),
            };
        }
        state.publish(AgentEvent::Session {
            file: state.handle.file().clone(),
            run_id: run_id.clone(),
        });
        let rewind_parent = match &kind {
            RunKind::Rewind { original_id } => {
                let parent = {
                    let document = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let entry = document
                        .document
                        .entry(original_id)
                        .ok_or(AgentError::InvalidCommand("message".to_owned()));
                    match entry {
                        Ok(entry) if entry.role() == Some("user") => Ok(entry.parent_id.clone()),
                        _ => Err(AgentError::InvalidCommand("message".to_owned())),
                    }
                };
                match parent {
                    Ok(parent) => Some(parent),
                    Err(error) => return run_failure(error),
                }
            }
            _ => None,
        };
        if let RunKind::Resend { original_id } = &kind {
            let parent = {
                let document = state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let entry = document
                    .document
                    .entry(original_id)
                    .ok_or(AgentError::InvalidCommand("message".to_owned()));
                match entry {
                    Ok(entry) if entry.role() == Some("user") => Ok(entry.parent_id.clone()),
                    _ => Err(AgentError::InvalidCommand("message".to_owned())),
                }
            };
            let parent = match parent {
                Ok(parent) => parent,
                Err(error) => return run_failure(error),
            };
            let committed = self
                .commit(&state, |document| {
                    document.set_leaf(parent)?;
                    document.append_model_change(
                        &selection.provider_id,
                        &selection.model_id,
                        &timestamp,
                    )?;
                    document.append_thinking_level_change(selection.thinking_level, &timestamp)?;
                    document.append_reasoning(selection.thinking_level, &timestamp)?;
                    Ok(())
                })
                .await;
            if let Err(error) = committed {
                return run_failure(error);
            }
            state.store_context_tokens(0);
        } else if rewind_parent.is_none() {
            let committed = self
                .commit(&state, |document| {
                    document.append_model_change(
                        &selection.provider_id,
                        &selection.model_id,
                        &timestamp,
                    )?;
                    document.append_thinking_level_change(selection.thinking_level, &timestamp)?;
                    document.append_reasoning(selection.thinking_level, &timestamp)?;
                    Ok(())
                })
                .await;
            if let Err(error) = committed {
                return run_failure(error);
            }
        }
        if rewind_parent.is_none() {
            state.publish(AgentEvent::Plan(modes::read_plan(
                &state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .document,
            )));
            state.publish(AgentEvent::Goal(modes::read_goal(
                &state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .document,
                false,
            )));
        }
        let mut pending_context = None;
        let mut auto_title_input = None;
        let view = if message.content.trim().is_empty()
            && message.attachments.is_empty()
            && message.mentions.is_empty()
            && message.automation.is_none()
        {
            None
        } else {
            let has_context = frozen.is_some();
            let rewind = rewind_parent.clone().map(|parent| RewindCommit {
                parent,
                selection: selection.clone(),
                timestamp: timestamp.clone(),
            });
            match self
                .append_user(
                    &state,
                    message.clone(),
                    text_attachments,
                    RunKind::delivery(&kind),
                    message.automation.clone(),
                    frozen,
                    None,
                    plugin_rewrites,
                    rewind,
                    &cancel,
                )
                .await
            {
                Ok((id, view)) => {
                    turn.set(id.clone());
                    if !has_context {
                        pending_context = Some(id);
                    }
                    if matches!(&internal.source, RunSource::User) {
                        let loaded = state
                            .document
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        let user_messages = loaded
                            .document
                            .branch()
                            .iter()
                            .filter(|entry| entry.role() == Some("user"))
                            .count();
                        if user_messages == 1
                            && loaded.revision.is_some()
                            && !loaded.document.has_user_defined_name()
                            && loaded.document.subagent_info().is_none()
                            && loaded.document.parent_session().is_none()
                            && let Some(text) = loaded.document.first_user_text()
                        {
                            auto_title_input = Some(text);
                        }
                    }
                    Some(view)
                }
                Err(error) => return run_failure(error),
            }
        };
        if rewind_parent.is_some() {
            if view.is_none() {
                return run_failure(AgentError::InvalidCommand("empty_message".to_owned()));
            }
            state.store_context_tokens(0);
            if let RunKind::Rewind { original_id } = &kind {
                state.publish(AgentEvent::Rewound {
                    entry_id: original_id.clone(),
                });
            }
            state.publish(AgentEvent::Plan(modes::read_plan(
                &state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .document,
            )));
            state.publish(AgentEvent::Goal(modes::read_goal(
                &state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .document,
                false,
            )));
        }
        if let Some(view) = view {
            state.publish(AgentEvent::UserMessage(view));
        }
        if let Some(text) = auto_title_input {
            self.spawn_auto_session_title(&state, &selection, text);
        }
        if let Some(entry_id) = pending_context {
            let frozen = match self.freeze_project_context(&state, &message, &cancel).await {
                Ok(frozen) => frozen,
                Err(error) => return run_failure(error),
            };
            if let Err(error) = self.append_user_context(&state, &entry_id, frozen).await {
                return run_failure(error);
            }
        }
        self.publish_stats(&state, &selection);
        let tools = match self
            .run_tools(&state, &run_id, &selection, &cancel, scope)
            .await
        {
            Ok(tools) => tools,
            Err(error) => return run_failure(error),
        };
        let mut goal_round: Option<GoalRoundState> = None;
        if let RunKind::GoalStart { id, revision } = &kind {
            match self
                .start_goal_round(
                    &state,
                    &run_id,
                    Some((id.as_str(), *revision)),
                    None,
                    turn,
                    &cancel,
                )
                .await
            {
                Ok(Some(round)) => goal_round = Some(round),
                Ok(None) => return RunOutcome::Failed(AgentError::GoalConflict),
                Err(error) => return run_failure(error),
            }
        }
        let result = self
            .run_loop(
                &state,
                &selection,
                &run_id,
                &cancel,
                &tools,
                turn,
                &mut goal_round,
            )
            .await;
        if let Some(round) = &goal_round {
            let finish_timestamp = now_iso(self.dependencies.clock.as_ref());
            if let Err(error) = self
                .commit(&state, |document| {
                    modes::finish_goal_run(
                        document,
                        &round.id,
                        Some(round.pause_reason.clone()),
                        &finish_timestamp,
                    )
                })
                .await
            {
                logging::warn!(error.code = error.code(), "agent.goal_finish_commit_failed");
            }
            state.publish(AgentEvent::Goal(modes::read_goal(
                &state
                    .document
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .document,
                false,
            )));
        }
        result
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    async fn run_v15_turn(
        &self,
        state: &Arc<SessionState>,
        selection: &ModelSelection,
        run_id: &types::RunId,
        cancel: &types::CancellationToken,
        tools: &[Arc<dyn crate::contracts::Tool>],
        task_state: &mut TurnState,
        turn_index: usize,
        run_v15: &mut RunV15State,
    ) -> Result<(Turn, AssistantPersistV15, V15UsageSnapshot), AgentError> {
        run_v15.begin_request();
        let mut logical = LogicalRequestContext::new(turn_index.min(u32::MAX as usize) as u32);
        let trigger = if turn_index == 0 {
            RequestTriggerV15::Initial
        } else {
            RequestTriggerV15::AfterTool
        };
        let mut built = self
            .build_request_v1_5(
                state,
                selection,
                tools,
                task_state.current(),
                run_id,
                cancel,
                &mut logical,
                run_v15,
                trigger,
                None,
            )
            .await?;
        let budget = ContextBudget::for_session(
            selection.context_window,
            selection.max_output_tokens,
            session_context_limit(state),
        );
        let mut measured_base = v15_measured_base_tokens(state, selection);
        let mut base_estimated = built.base_estimated;
        let mut effective_estimated = built.effective_estimated;
        let mut threshold_estimate = base_estimated.max(measured_base);
        if !logical.pre_turn_disabled && budget.is_enabled() {
            if threshold_estimate >= budget.prune_at && !logical.prune_done {
                let base_before = base_estimated;
                match self
                    .prune_tool_results(state, &budget, threshold_estimate)
                    .await
                {
                    Ok(true) => {
                        logical.prune_done = true;
                        logical.build = logical.build.saturating_add(1);
                        built = self
                            .build_request_v1_5(
                                state,
                                selection,
                                tools,
                                task_state.current(),
                                run_id,
                                cancel,
                                &mut logical,
                                run_v15,
                                RequestTriggerV15::Rebuilt,
                                Some(RebuildReasonV15::Prune),
                            )
                            .await?;
                        let reclaimed = base_before.saturating_sub(built.base_estimated);
                        measured_base = measured_base.saturating_sub(reclaimed);
                        base_estimated = built.base_estimated;
                        effective_estimated = built.effective_estimated;
                        threshold_estimate = base_estimated.max(measured_base);
                        self.publish_stats_v15(
                            state,
                            selection,
                            &V15UsageSnapshot {
                                threshold_estimate,
                                base_estimated,
                                effective_estimated,
                            },
                        );
                    }
                    Ok(false) => {}
                    Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                    Err(error) => return Err(error),
                }
            }
            let compaction_paused = threshold_estimate >= budget.compact_at
                && v15_compaction_paused(state, selection);
            let cooling = v15_compaction_cooling_usize(run_v15, turn_index, threshold_estimate);
            if threshold_estimate >= budget.compact_at
                && !logical.compact_done
                && !logical.pre_turn_disabled
                && !cooling
                && !compaction_paused
            {
                match self
                    .compact_run(
                        state,
                        selection,
                        None,
                        logical.retry_message.as_deref(),
                        cancel,
                    )
                    .await
                {
                    Ok(Compaction::Compacted) => {
                        record_compaction_result(state, selection, true);
                        logical.compact_done = true;
                        logical.context_compacted = true;
                        logical.build = logical.build.saturating_add(1);
                        measured_base = v15_measured_base_tokens(state, selection);
                        built = self
                            .build_request_v1_5(
                                state,
                                selection,
                                tools,
                                task_state.current(),
                                run_id,
                                cancel,
                                &mut logical,
                                run_v15,
                                RequestTriggerV15::Rebuilt,
                                Some(RebuildReasonV15::Compaction),
                            )
                            .await?;
                        base_estimated = built.base_estimated;
                        effective_estimated = built.effective_estimated;
                        threshold_estimate = base_estimated.max(measured_base);
                        run_v15.compaction_cooldown = Some((threshold_estimate, turn_index));
                        self.publish_stats_v15(
                            state,
                            selection,
                            &V15UsageSnapshot {
                                threshold_estimate,
                                base_estimated,
                                effective_estimated,
                            },
                        );
                    }
                    Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                        record_compaction_result(state, selection, false);
                        run_v15.compaction_cooldown = Some((threshold_estimate, turn_index));
                    }
                    Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                    Err(error) => return Err(error),
                }
            }
        }
        let turn = self
            .model_turn(
                state,
                run_id,
                selection,
                tools,
                built.request,
                cancel,
                turn_index,
                task_state,
                Some(&mut logical),
                Some(run_v15),
            )
            .await?;
        base_estimated = logical.last_base_estimated;
        effective_estimated = logical.last_effective_estimated;
        threshold_estimate = base_estimated.max(measured_base);
        let usage = V15UsageSnapshot {
            threshold_estimate,
            base_estimated,
            effective_estimated,
        };
        let persist = AssistantPersistV15 {
            request_id: logical.request_id.clone(),
            build: logical.build,
            sent_view_estimate: logical.sent.then_some(PluginViewEstimateRecord {
                base_estimated,
                effective_estimated,
                provider_prompt_tokens: 0,
                provider_delta_tokens: 0,
                sent: true,
            }),
            plugin_replayed: turn.plugin_replayed.clone(),
            audit_id: logical.last_audit_id.clone(),
        };
        Ok((turn, persist, usage))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    async fn run_loop(
        &self,
        state: &Arc<SessionState>,
        selection: &ModelSelection,
        run_id: &types::RunId,
        cancel: &types::CancellationToken,
        tools: &[Arc<dyn crate::contracts::Tool>],
        logical: &mut TurnState,
        goal_round: &mut Option<GoalRoundState>,
    ) -> RunOutcome {
        let mut turn_index = 0usize;
        let mut consecutive_length_compactions: u8 = 0;
        let mut last_failed_signature: Option<String> = None;
        let mut repeated_failures: u8 = 0;
        let mut compaction_cooldown: Option<(u64, usize)> = None;
        let mut run_v15 = RunV15State::new();
        loop {
            if turn_index >= MAX_TURNS_PER_RUN {
                logging::warn!(turns = turn_index, "agent.run_reached_maximum_turn_limit");
                return RunOutcome::Limited(AgentError::TurnLimitReached);
            }
            if cancel.is_cancelled() {
                state
                    .streaming
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                return RunOutcome::Cancelled;
            }
            if let Some(message_id) = self
                .drain_queue(state, run_id, DeliveryMode::Steer, logical)
                .await
            {
                match message_id {
                    Ok(()) => {}
                    Err(error) => return error_outcome(error),
                }
            }
            let mut v15_persist: Option<AssistantPersistV15> = None;
            let mut v15_usage: Option<V15UsageSnapshot> = None;
            let request_scope = crate::context::request_scope_for_state(state);
            let use_v15 = request_scope.0 != ToolScope::PromptHelp
                && self
                    .dependencies
                    .extensions()
                    .has_v1_5_assistant_contributions(request_scope.0);
            let turn = if use_v15 {
                match self
                    .run_v15_turn(
                        state,
                        selection,
                        run_id,
                        cancel,
                        tools,
                        logical,
                        turn_index,
                        &mut run_v15,
                    )
                    .await
                {
                    Ok((turn, persist, usage)) => {
                        v15_persist = Some(persist);
                        v15_usage = Some(usage);
                        turn
                    }
                    Err(error) => {
                        state
                            .streaming
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .take();
                        return error_outcome(error);
                    }
                }
            } else {
            let mut request = match self
                .build_request(state, selection, tools, logical.current(), cancel)
                .await
            {
                Ok(request) => request,
                Err(error) => return error_outcome(error),
            };
            let budget = ContextBudget::for_session(
                selection.context_window,
                selection.max_output_tokens,
                session_context_limit(state),
            );
            if budget.is_enabled() {
                let measured_tokens = || {
                    let loaded = state
                        .document
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    measured_active_tokens(
                        &loaded.document,
                        Some(selection.protocol),
                        &selection.provider_id,
                        &selection.model_id,
                    )
                    .total
                };
                let measured = measured_tokens();
                let mut estimated = crate::context::estimate_request_tokens(&request).max(measured);
                if estimated >= budget.prune_at {
                    let estimate_before_prune = crate::context::estimate_request_tokens(&request);
                    match self.prune_tool_results(state, &budget, estimated).await {
                        Ok(true) => {
                            request = match self
                                .build_request(state, selection, tools, logical.current(), cancel)
                                .await
                            {
                                Ok(request) => request,
                                Err(error) => return error_outcome(error),
                            };
                            let rebuilt = crate::context::estimate_request_tokens(&request);
                            let reclaimed = estimate_before_prune.saturating_sub(rebuilt);
                            estimated = rebuilt.max(measured.saturating_sub(reclaimed));
                            self.publish_stats(state, selection);
                        }
                        Ok(false) => {}
                        Err(AgentError::Cancelled) => return RunOutcome::Cancelled,
                        Err(error) => return error_outcome(error),
                    }
                }
                let compaction_paused = {
                    let mut failures = state
                        .compaction_failures
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let paused = estimated >= budget.compact_at
                        && failures.paused(
                            &selection.provider_id,
                            &selection.model_id,
                            budget.context_window,
                        );
                    if paused && !failures.pause_logged {
                        failures.pause_logged = true;
                        logging::warn!(
                            provider_id = %selection.provider_id,
                            model_id = %selection.model_id,
                            context_window = budget.context_window,
                            "agent.compaction_paused"
                        );
                    }
                    paused
                };
                let cooling = compaction_cooldown.is_some_and(|(tokens, index)| {
                    turn_index < index.saturating_add(COMPACTION_COOLDOWN_TURNS)
                        && estimated < tokens.saturating_mul(110) / 100
                });
                if estimated >= budget.compact_at && !cooling && !compaction_paused {
                    match self.compact_run(state, selection, None, None, cancel).await {
                        Ok(Compaction::Compacted) => {
                            record_compaction_result(state, selection, true);
                            request = match self
                                .build_request(state, selection, tools, logical.current(), cancel)
                                .await
                            {
                                Ok(request) => request,
                                Err(error) => return error_outcome(error),
                            };
                            // Do not compact again next turn unless the request
                            // grew; a tail or tool schema that still exceeds the
                            // threshold must not trigger a request every turn.
                            let rebuilt = crate::context::estimate_request_tokens(&request);
                            estimated = rebuilt.max(measured_tokens());
                            compaction_cooldown = Some((rebuilt, turn_index));
                            self.publish_stats(state, selection);
                        }
                        Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                            record_compaction_result(state, selection, false);
                            compaction_cooldown = Some((estimated, turn_index));
                        }
                        Err(AgentError::Cancelled) => return RunOutcome::Cancelled,
                        Err(error) => return error_outcome(error),
                    }
                }
                request = request.with_max_output_tokens(
                    budget.request_output_tokens(estimated, selection.context_window),
                );
            }
            match self
                .model_turn(
                    state,
                    run_id,
                    selection,
                    tools,
                    request,
                    cancel,
                    turn_index,
                    logical,
                    None,
                    None,
                )
                .await
            {
                Ok(turn) => turn,
                Err(error) => {
                    state
                        .streaming
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .take();
                    return error_outcome(error);
                }
            }
            };
            turn_index += 1;
            let timestamp = now_iso(self.dependencies.clock.as_ref());
            let persist_result = self
                .persist_assistant(
                    state, selection, &turn, &timestamp, false, cancel, v15_persist,
                )
                .await;
            state
                .streaming
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Err(error) = persist_result {
                return error_outcome(error);
            }
            if let Some(usage) = &v15_usage {
                self.publish_stats_v15(state, selection, usage);
            } else {
                self.publish_stats(state, selection);
            }
            if !matches!(turn.reason, Some(providers::FinishReason::Length)) {
                consecutive_length_compactions = 0;
            }
            if let Some(reason) = &turn.reason {
                match reason {
                    providers::FinishReason::ToolCalls
                        if turn.all_calls_complete() && !turn.calls.is_empty() =>
                    {
                        let task_id = logical.task_id(run_id);
                        let (outcome, all_failed) = self
                            .execute_tools(state, run_id, tools, &turn, cancel, &task_id)
                            .await;
                        if let Some(outcome) = outcome {
                            return outcome;
                        }
                        if all_failed {
                            let signature = turn_tool_signature(&turn.calls);
                            if last_failed_signature.as_deref() == Some(signature.as_str()) {
                                repeated_failures = repeated_failures.saturating_add(1);
                            } else {
                                last_failed_signature = Some(signature);
                                repeated_failures = 1;
                            }
                            if repeated_failures >= MAX_REPEATED_TOOL_FAILURES {
                                logging::warn!(
                                    repeated_failures,
                                    "agent.loop_guard_stopped_repeated_failing_tool_calls"
                                );
                                return RunOutcome::Limited(AgentError::ToolLoopDetected);
                            }
                        } else {
                            last_failed_signature = None;
                            repeated_failures = 0;
                        }
                        continue;
                    }
                    providers::FinishReason::Length => {
                        for call in &turn.calls {
                            let output =
                                ToolOutput::failure("模型输出因长度限制被截断，工具调用未执行。");
                            if let Err(error) = self
                                .persist_tool_result(state, call, &output, None, true, true, cancel)
                                .await
                            {
                                return error_outcome(error);
                            }
                        }
                        if consecutive_length_compactions < MAX_CONSECUTIVE_LENGTH_COMPACTIONS {
                            let tokens_before = active_context_tokens(state);
                            match self.compact_run(state, selection, None, None, cancel).await {
                                Ok(Compaction::Compacted) => {
                                    record_compaction_result(state, selection, true);
                                    let tokens_after = active_context_tokens(state);
                                    if tokens_after >= tokens_before {
                                        return RunOutcome::Limited(AgentError::ContextOverflow);
                                    }
                                    let continuation_timestamp =
                                        now_iso(self.dependencies.clock.as_ref());
                                    if let Err(error) = self
                                        .commit(state, |document| {
                                            document.append_custom_message(
                                                "openflowLengthContinuation",
                                                "The previous response was truncated by the length limit and the context was compacted. Continue completing the unfinished task."
                                                    .to_owned(),
                                                false,
                                                None,
                                                &continuation_timestamp,
                                            )?;
                                            Ok(())
                                        })
                                        .await
                                    {
                                        return error_outcome(error);
                                    }
                                    consecutive_length_compactions =
                                        consecutive_length_compactions.saturating_add(1);
                                    continue;
                                }
                                Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                                    record_compaction_result(state, selection, false)
                                }
                                Err(error) => return error_outcome(error),
                            }
                        }
                        return RunOutcome::Limited(AgentError::ContextOverflow);
                    }
                    providers::FinishReason::ContentFilter => {
                        return RunOutcome::Failed(AgentError::RunFailed);
                    }
                    providers::FinishReason::Other(reason) => {
                        logging::warn!(reason = %reason, "agent.finish_reason_unknown");
                        return RunOutcome::Failed(AgentError::RunFailed);
                    }
                    providers::FinishReason::Stop | providers::FinishReason::ToolCalls => {}
                    _ => {}
                }
            }
            if let Some(round) = goal_round.clone() {
                match self
                    .start_goal_round(
                        state,
                        run_id,
                        None,
                        Some(round.first_round),
                        logical,
                        cancel,
                    )
                    .await
                {
                    Ok(Some(next)) => {
                        *goal_round = Some(next);
                        continue;
                    }
                    Ok(None) => {
                        *goal_round = None;
                    }
                    Err(error) => return error_outcome(error),
                }
            }
            loop {
                if let Some(next) = self
                    .drain_queue(state, run_id, DeliveryMode::Steer, logical)
                    .await
                {
                    if let Err(error) = next {
                        return error_outcome(error);
                    }
                    break;
                }
                if let Some(next) = self
                    .drain_queue(state, run_id, DeliveryMode::FollowUp, logical)
                    .await
                {
                    if let Err(error) = next {
                        return error_outcome(error);
                    }
                    break;
                }
                if state.take_pending_peer_messages(run_id) {
                    break;
                }
                if state.claim_completion(run_id) {
                    return RunOutcome::Completed;
                }
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "user message persistence carries explicit metadata and cancellation"
    )]
    async fn append_user(
        &self,
        state: &Arc<SessionState>,
        message: UserMessage,
        text_attachments: BTreeMap<String, String>,
        delivery: Option<DeliveryMode>,
        automation: Option<crate::contracts::AutomationSource>,
        frozen: Option<FrozenProjectContext>,
        queue_id: Option<String>,
        plugin_rewrites: Vec<PluginRewrite>,
        rewind: Option<RewindCommit>,
        cancel: &types::CancellationToken,
    ) -> Result<(String, UserMessageView), AgentError> {
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        let content = message.content.clone();
        let attachments = message.attachments.clone();
        let mentions = message.mentions.clone();
        let session_id = state.handle.session_id().as_str().to_owned();
        let published_images = self
            .publish_user_images(state.handle.workspace(), &attachments, cancel)
            .await?;
        let message_content = if published_images.is_empty() {
            Value::String(content.clone())
        } else {
            let mut parts = Vec::new();
            if !content.is_empty() {
                parts.push(serde_json::json!({
                    "type": "text",
                    "text": content,
                }));
            }
            for (attachment, reference) in &published_images {
                let label = if attachment.name.trim().is_empty() {
                    attachment.path.clone()
                } else {
                    attachment.name.clone()
                };
                let reference_value =
                    serde_json::to_value(reference).map_err(|_| AgentError::SessionInvalid)?;
                parts.push(serde_json::json!({
                    "type": "text",
                    "text": format!("[图片附件：{label}]"),
                    "openflowImage": reference_value,
                }));
            }
            Value::Array(parts)
        };
        let metadata = UserMetadata {
            message_id: String::new(),
            content: Some(content.clone()),
            attachments: attachments.clone(),
            text_attachments,
            mentions: mentions.clone(),
            plugin_rewrites: plugin_rewrites.clone(),
            delivery,
            automation: automation.clone(),
            queue_id: queue_id.clone(),
        };
        let (entry_id, _) = self
            .commit(state, |document| {
                if let Some(rewind) = &rewind {
                    document.set_leaf(rewind.parent.clone())?;
                    document.append_model_change(
                        &rewind.selection.provider_id,
                        &rewind.selection.model_id,
                        &rewind.timestamp,
                    )?;
                    document.append_thinking_level_change(
                        rewind.selection.thinking_level,
                        &rewind.timestamp,
                    )?;
                    document.append_reasoning(
                        rewind.selection.thinking_level,
                        &rewind.timestamp,
                    )?;
                }
                let first_user_message = !document
                    .branch()
                    .iter()
                    .any(|entry| entry.role() == Some("user"));
                if first_user_message
                    && document.name().is_none()
                    && let Some(name) = automatic_session_name(&message)
                {
                    document.append_auto_session_info(&name, &timestamp)?;
                }
                let entry_id =
                    document.append_message("user", message_content.clone(), &timestamp)?;
                let metadata = UserMetadata {
                    message_id: entry_id.clone(),
                    ..metadata.clone()
                };
                document.append_custom(
                    "openflowUserMessage",
                    serde_json::to_value(&metadata).map_err(|_| AgentError::SessionInvalid)?,
                    &timestamp,
                )?;
                for (_, reference) in &published_images {
                    let reference_value =
                        serde_json::to_value(reference).map_err(|_| AgentError::SessionInvalid)?;
                    document.append_custom(
                        "openflowImageAttachment",
                        serde_json::json!({
                            "messageId": entry_id,
                            "image": reference_value,
                        }),
                        &timestamp,
                    )?;
                }
                if let Some(frozen) = &frozen {
                    crate::context::append_project_context(
                        document,
                        &entry_id,
                        &session_id,
                        frozen,
                        &timestamp,
                    )?;
                }
                Ok((entry_id, ()))
            })
            .await?;
        let rewritten_by = plugin_rewrites
            .iter()
            .map(|rewrite| RewriteInfo {
                plugin_name: rewrite.plugin.name.clone(),
            })
            .collect();
        let original = plugin_rewrites
            .first()
            .map(|rewrite| rewrite.original.clone());
        let view = UserMessageView {
            id: entry_id.clone(),
            queue_id,
            content,
            attachments,
            mentions,
            delivery,
            automation,
            rewritten_by,
            original,
        };
        Ok((entry_id, view))
    }

    fn spawn_auto_session_title(
        self: &Arc<Self>,
        state: &Arc<SessionState>,
        selection: &ModelSelection,
        user_text: String,
    ) {
        let input = bounded_session_title_input(&user_text);
        if input.is_empty() {
            return;
        }
        let inner = self.clone();
        let state = state.clone();
        let selection = selection.clone();
        tokio::spawn(async move {
            let Some(title) = inner.generate_session_title(&selection, &input).await else {
                return;
            };
            match inner.apply_auto_session_title(&state, &title).await {
                Ok(true) => {}
                Ok(false) => logging::debug!(
                    reason = "session_title_discarded",
                    "agent.session_title_unavailable"
                ),
                Err(error) => {
                    logging::debug!(error.code = error.code(), "agent.session_title_unavailable")
                }
            }
        });
    }

    async fn generate_session_title(
        &self,
        selection: &ModelSelection,
        input: &str,
    ) -> Option<String> {
        let mut selection = selection.clone();
        selection.thinking_level = None;
        let request = providers::TextRequest::new(
            selection.model_id.clone(),
            vec![providers::Message::new(
                providers::MessageRole::User,
                vec![providers::MessageBlock::text(input.to_owned())],
            )],
        )
        .with_system(SESSION_TITLE_SYSTEM_PROMPT.to_owned())
        .with_max_output_tokens(SESSION_TITLE_MAX_OUTPUT_TOKENS);
        let cancel = types::CancellationToken::new();
        let generated = tokio::time::timeout(SESSION_TITLE_TIMEOUT, async {
            let mut stream = self
                .dependencies
                .model
                .stream(selection, request, cancel.clone())
                .await
                .map_err(AgentError::from)?;
            let mut raw = String::new();
            while let Some(item) = stream.next().await {
                match item {
                    Ok(providers::TextEvent::TextDelta { text, .. }) => raw.push_str(&text),
                    Ok(providers::TextEvent::Usage(_)) => {}
                    Ok(providers::TextEvent::Finished { .. }) => break,
                    Ok(_) => {}
                    Err(error) => return Err(AgentError::from(error)),
                }
            }
            Ok::<String, AgentError>(raw)
        })
        .await;
        let raw = match generated {
            Ok(Ok(raw)) => raw,
            Ok(Err(error)) => {
                logging::debug!(error.code = error.code(), "agent.session_title_unavailable");
                return None;
            }
            Err(_) => {
                cancel.cancel();
                logging::debug!(reason = "timed_out", "agent.session_title_unavailable");
                return None;
            }
        };
        let title = sanitize_generated_title(&raw);
        if title.is_none() {
            logging::debug!(reason = "empty_title", "agent.session_title_unavailable");
        }
        title
    }

    async fn apply_auto_session_title(
        &self,
        state: &Arc<SessionState>,
        title: &str,
    ) -> Result<bool, AgentError> {
        let _commit = state.commit_lock.lock().await;
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        let (candidate, bytes, expected) = {
            let loaded = state
                .document
                .lock()
                .map_err(|_| AgentError::SessionInvalid)?;
            let Some(expected) = loaded.revision.clone() else {
                return Ok(false);
            };
            if state.is_closed()
                || loaded.document.readonly()
                || loaded.document.has_user_defined_name()
            {
                return Ok(false);
            }
            let mut candidate = loaded.document.clone();
            candidate.append_auto_session_info(title, &timestamp)?;
            let bytes = candidate.encode()?;
            (candidate, bytes, expected)
        };
        if state.is_closed() {
            return Ok(false);
        }
        let revision = self
            .dependencies
            .sessions
            .replace(
                state.handle.workspace().clone(),
                state.handle.file().clone(),
                expected,
                bytes,
            )
            .await?;
        let mut loaded = state
            .document
            .lock()
            .map_err(|_| AgentError::SessionInvalid)?;
        loaded.document = candidate;
        loaded.revision = Some(revision);
        drop(loaded);
        state.publish(AgentEvent::SessionInfoUpdated {
            name: title.to_owned(),
        });
        Ok(true)
    }

    async fn append_user_context(
        &self,
        state: &SessionState,
        entry_id: &str,
        frozen: Option<FrozenProjectContext>,
    ) -> Result<(), AgentError> {
        let Some(frozen) = frozen else {
            return Ok(());
        };
        let session_id = state.handle.session_id().as_str().to_owned();
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        self.commit(state, |document| {
            crate::context::append_project_context(
                document,
                entry_id,
                &session_id,
                &frozen,
                &timestamp,
            )
        })
        .await?;
        Ok(())
    }

    async fn start_goal_round(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        start: Option<(&str, u64)>,
        first_round: Option<u32>,
        logical: &mut TurnState,
        cancel: &types::CancellationToken,
    ) -> Result<Option<GoalRoundState>, AgentError> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        logical.finish_active(self, state, run_id).await;
        let round = self
            .commit(state, |document| {
                let round =
                    modes::begin_goal_round(document, start, first_round, true, &timestamp)?;
                let Some(round) = round else {
                    return Ok(None);
                };
                let entry_id = document.append_custom_message(
                    "openflowGoalRound",
                    round.instructions.clone(),
                    false,
                    None,
                    &timestamp,
                )?;
                Ok(Some((round, entry_id)))
            })
            .await?;
        let Some((round, entry_id)) = round else {
            return Ok(None);
        };
        let frozen = match self
            .freeze_project_context(state, &UserMessage::new(round.instructions.clone()), cancel)
            .await
        {
            Ok(frozen) => frozen,
            Err(error) => {
                logging::warn!(error.code = error.code(), "agent.goal_context_unavailable");
                None
            }
        };
        if let Some(frozen) = frozen {
            let session_id = state.handle.session_id().as_str().to_owned();
            let committed = self
                .commit(state, |document| {
                    crate::context::append_project_context(
                        document,
                        &entry_id,
                        &session_id,
                        &frozen,
                        &timestamp,
                    )
                })
                .await;
            if let Err(error) = committed {
                logging::warn!(
                    error.code = error.code(),
                    "agent.goal_context_was_not_persisted"
                );
            }
        }
        logical.set(entry_id.clone());
        state.publish(AgentEvent::GoalRound { reply_to: entry_id });
        state.publish(AgentEvent::Goal(modes::read_goal(
            &state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .document,
            true,
        )));
        Ok(Some(GoalRoundState {
            id: round.id,
            first_round: round.first_round,
            pause_reason: String::new(),
        }))
    }
}

#[derive(Clone)]
struct GoalRoundState {
    id: String,
    first_round: u32,
    pause_reason: String,
}

impl RunKind {
    fn delivery(&self) -> Option<DeliveryMode> {
        None
    }
}

enum ToolExecution {
    Output {
        output: ToolOutput,
        timing: Option<ToolTiming>,
    },
    Cancelled {
        timing: Option<ToolTiming>,
    },
    Unknown {
        message: String,
        timing: Option<ToolTiming>,
    },
}

fn duration_ms(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

struct ApprovalWaitGuard<'a> {
    state: &'a SessionState,
    call_id: String,
    started: Instant,
    recorded: bool,
}

impl<'a> ApprovalWaitGuard<'a> {
    fn record(&mut self) {
        if !self.recorded {
            self.recorded = true;
            self.state
                .record_approval_wait(&self.call_id, self.started.elapsed());
        }
    }
}

impl<'a> Drop for ApprovalWaitGuard<'a> {
    fn drop(&mut self) {
        self.record();
    }
}

struct TimedQuestionSink {
    inner: Arc<dyn QuestionSink>,
    state: Arc<SessionState>,
}

impl QuestionSink for TimedQuestionSink {
    fn ask(
        &self,
        request: QuestionRequest,
        cancel: types::CancellationToken,
    ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        self.inner.ask(request, cancel)
    }

    fn approve<'a>(
        &'a self,
        request: ApprovalRequest,
        cancel: types::CancellationToken,
    ) -> BoxFuture<'a, Result<ApprovalDecision, AgentError>> {
        Box::pin(async move {
            let mut guard = ApprovalWaitGuard {
                state: self.state.as_ref(),
                call_id: request.call_id().to_owned(),
                started: Instant::now(),
                recorded: false,
            };
            let result = self.inner.approve(request, cancel).await;
            guard.record();
            result
        })
    }
}

fn timed_questions(
    inner: Arc<dyn QuestionSink>,
    state: &Arc<SessionState>,
) -> Arc<dyn QuestionSink> {
    Arc::new(TimedQuestionSink {
        inner,
        state: state.clone(),
    })
}

impl RuntimeInner {
    async fn execute_tools(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        tools: &[Arc<dyn crate::contracts::Tool>],
        turn: &Turn,
        cancel: &types::CancellationToken,
        task_id: &str,
    ) -> (Option<RunOutcome>, bool) {
        let plan_active = self.plan_active_for(state);
        let mut index = 0usize;
        let mut all_failed = !turn.calls.is_empty();
        while index < turn.calls.len() {
            let mode = tools
                .iter()
                .find(|tool| tool.definition().name == turn.calls[index].name)
                .map(|tool| tool.definition().execution_mode)
                .unwrap_or(ExecutionMode::Sequential);
            if mode == ExecutionMode::Parallel {
                let mut end = index + 1;
                while end < turn.calls.len() {
                    let next = tools
                        .iter()
                        .find(|tool| tool.definition().name == turn.calls[end].name)
                        .map(|tool| tool.definition().execution_mode)
                        .unwrap_or(ExecutionMode::Sequential);
                    if next != ExecutionMode::Parallel {
                        break;
                    }
                    end += 1;
                }
                let calls = &turn.calls[index..end];
                let futures = calls.iter().map(|call| {
                    self.execute_one_tool(state, run_id, tools, call, plan_active, cancel, task_id)
                });
                let results = futures::future::join_all(futures).await;
                let mut stop_outcome = None;
                for (call, execution) in calls.iter().zip(results) {
                    if let ToolExecution::Output { output, .. } = &execution
                        && !output.failed
                    {
                        all_failed = false;
                    }
                    if let Some(outcome) = self
                        .finish_tool_execution(state, call, execution, cancel)
                        .await
                        && stop_outcome.is_none()
                    {
                        stop_outcome = Some(outcome);
                    }
                }
                index = end;
                if let Some(outcome) = stop_outcome {
                    for remaining in &turn.calls[index..] {
                        self.finish_tool_execution(
                            state,
                            remaining,
                            ToolExecution::Cancelled { timing: None },
                            cancel,
                        )
                        .await;
                    }
                    return (Some(outcome), all_failed);
                }
            } else {
                let call = &turn.calls[index];
                let execution = self
                    .execute_one_tool(state, run_id, tools, call, plan_active, cancel, task_id)
                    .await;
                if let ToolExecution::Output { output, .. } = &execution
                    && !output.failed
                {
                    all_failed = false;
                }
                index += 1;
                if let Some(outcome) = self
                    .finish_tool_execution(state, call, execution, cancel)
                    .await
                {
                    for remaining in &turn.calls[index..] {
                        self.finish_tool_execution(
                            state,
                            remaining,
                            ToolExecution::Cancelled { timing: None },
                            cancel,
                        )
                        .await;
                    }
                    return (Some(outcome), all_failed);
                }
            }
        }
        (None, all_failed)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "tool execution needs the explicit run state"
    )]
    async fn execute_one_tool(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        tools: &[Arc<dyn crate::contracts::Tool>],
        call: &TurnCall,
        plan_active: bool,
        cancel: &types::CancellationToken,
        task_id: &str,
    ) -> ToolExecution {
        let Some(tool) = tools
            .iter()
            .find(|tool| tool.definition().name == call.name)
            .cloned()
        else {
            return ToolExecution::Output {
                output: ToolOutput::failure("未知工具"),
                timing: None,
            };
        };
        let definition = tool.definition();
        if plan_active && definition.access == ToolAccess::Mutating {
            return ToolExecution::Output {
                output: ToolOutput::failure("计划模式只能使用只读工具，请先提交计划并等待批准"),
                timing: None,
            };
        }
        if let Err(message) =
            validate_tool_arguments(tool.as_ref(), &definition.parameters, &call.arguments)
        {
            return ToolExecution::Output {
                output: ToolOutput::failure(format!("工具参数无效：{message}")),
                timing: None,
            };
        }
        let progress_state = state.clone();
        let progress_call_id = call.id.clone();
        let progress_name = call.name.clone();
        let progress_arguments = call.arguments.clone();
        let progress = Arc::new(move |update: crate::contracts::ToolUpdate| {
            let text = update
                .content
                .iter()
                .filter_map(|item| match item {
                    ToolContent::Text(text) => Some(text.as_str()),
                    ToolContent::Image { .. } => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            progress_state.publish(AgentEvent::Tool {
                block_id: progress_call_id.clone(),
                call: ToolCallView {
                    id: progress_call_id.clone(),
                    name: progress_name.clone(),
                    arguments: progress_arguments.clone(),
                    status: ToolStatus::Running,
                    result: Some(text),
                    question: None,
                },
            });
        });
        let context = ToolContext::new(
            run_id.clone(),
            state.handle.clone(),
            cancel.clone(),
            timed_questions(
                Arc::new(SessionQuestionSink {
                    state: state.clone(),
                    inner: self.dependencies.questions.clone(),
                }),
                state,
            ),
        )
        .with_plan_active(plan_active)
        .with_progress(progress)
        .with_turn_id(task_id);
        let invocation = ToolInvocation {
            call_id: call.id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
        };
        if let Some(plugin) = &definition.plugin {
            let approval_policy = self
                .sandboxed_auto_approve
                .policy(&SessionKey::new(&state.handle));
            let scope = {
                let source = state
                    .active
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .as_ref()
                    .map(|active| active.source.clone())
                    .unwrap_or(RunSource::User);
                Self::run_scope(state, &source)
            };
            match crate::codex_tools::plugin_tool_approval(
                definition.access,
                approval_policy,
                scope,
            ) {
                crate::codex_tools::PluginToolApprovalOutcome::Execute => {}
                crate::codex_tools::PluginToolApprovalOutcome::ForegroundRequired => {
                    return ToolExecution::Output {
                        output: ToolOutput::failure("需要用户在前台确认"),
                        timing: None,
                    };
                }
                crate::codex_tools::PluginToolApprovalOutcome::Ask => {
                    let request = ApprovalRequest::PluginTool(
                        PluginToolApproval::new(
                            call.id.clone(),
                            plugin.id.clone(),
                            plugin.name.clone(),
                            definition.name.clone(),
                            crate::contracts::plugin_tool_arguments_preview(&call.arguments),
                            definition.access,
                        )
                        .with_run_id(run_id.clone()),
                    );
                    match context.questions.approve(request, cancel.clone()).await {
                        Ok(ApprovalDecision::Approved) => {}
                        Ok(ApprovalDecision::Denied) => {
                            return ToolExecution::Output {
                                output: ToolOutput::failure("插件工具未获批准"),
                                timing: None,
                            };
                        }
                        Ok(ApprovalDecision::Abort) => {
                            return ToolExecution::Cancelled { timing: None };
                        }
                        Err(AgentError::Cancelled) => {
                            return ToolExecution::Cancelled { timing: None };
                        }
                        Err(error) => {
                            return ToolExecution::Output {
                                output: ToolOutput::failure(ToolError::from(error).to_string()),
                                timing: None,
                            };
                        }
                    }
                }
            }
        }
        if call.name == "apply_patch"
            && let Some(patch) = call
                .arguments
                .get("patch")
                .and_then(Value::as_str)
                .and_then(|input| crate::patch::parse(input).ok())
        {
            state.publish(AgentEvent::Patch {
                call_id: call.id.clone(),
                files: patch.views(),
                phase: PatchPhase::Before,
                result: None,
            });
        }
        let started = Instant::now();
        let future = tool.execute(invocation, context);
        let result = tokio::select! {
            _ = cancel.cancelled() => Err(ToolError::Cancelled),
            result = async {
                match definition.timeout {
                    Some(timeout) => match tokio::time::timeout(timeout, future).await {
                        Ok(result) => result,
                        Err(_) => Err(ToolError::ResultUnknown("tool timed out".to_owned())),
                    },
                    None => future.await,
                }
            } => result,
        };
        let timing = ToolTiming::new(
            duration_ms(started.elapsed()),
            Some(state.take_approval_wait(&call.id).unwrap_or(0)),
        );
        match result {
            Ok(output) => ToolExecution::Output {
                output,
                timing: Some(timing),
            },
            Err(ToolError::Cancelled) => ToolExecution::Cancelled {
                timing: Some(timing),
            },
            Err(ToolError::ResultUnknown(message)) => ToolExecution::Unknown {
                message,
                timing: Some(timing),
            },
            Err(error) => {
                logging::debug!(tool = %call.name, "agent.tool_failed");
                ToolExecution::Output {
                    output: ToolOutput::failure(error.to_string()),
                    timing: Some(timing),
                }
            }
        }
    }

    async fn finish_tool_execution(
        &self,
        state: &Arc<SessionState>,
        call: &TurnCall,
        execution: ToolExecution,
        cancel: &types::CancellationToken,
    ) -> Option<RunOutcome> {
        match execution {
            ToolExecution::Output { output, timing } => {
                if let Err(error) = self
                    .persist_tool_result(state, call, &output, timing, output.failed, false, cancel)
                    .await
                {
                    return Some(RunOutcome::ResultUnknown(AgentError::ToolResultUnknown(
                        error.code().to_owned(),
                    )));
                }
                self.publish_tool_result(state, call, &output, output.failed, false);
                self.publish_tool_details(state, call, &output);
                None
            }
            ToolExecution::Cancelled { timing } => {
                let output = ToolOutput::failure("已停止生成");
                if let Err(error) = self
                    .persist_tool_result(state, call, &output, timing, true, true, cancel)
                    .await
                {
                    logging::warn!(
                        error.code = error.code(),
                        "agent.cancelled_tool_result_was_not_persisted"
                    );
                }
                self.publish_tool_result(state, call, &output, true, true);
                Some(RunOutcome::Cancelled)
            }
            ToolExecution::Unknown { message, timing } => {
                let output = ToolOutput::failure(format!("工具结果未知：{message}"));
                if let Err(error) = self
                    .persist_tool_result(state, call, &output, timing, true, false, cancel)
                    .await
                {
                    logging::warn!(
                        error.code = error.code(),
                        "agent.unknown_tool_result_was_not_persisted"
                    );
                }
                self.publish_tool_result(state, call, &output, true, false);
                Some(RunOutcome::ResultUnknown(AgentError::ToolResultUnknown(
                    message,
                )))
            }
        }
    }

    fn publish_tool_details(&self, state: &SessionState, call: &TurnCall, output: &ToolOutput) {
        match call.name.as_str() {
            "apply_patch" => {
                let files = output
                    .details
                    .as_ref()
                    .and_then(|details| details.get("files"))
                    .and_then(|files| serde_json::from_value(files.clone()).ok())
                    .unwrap_or_default();
                state.publish(AgentEvent::Patch {
                    call_id: call.id.clone(),
                    files,
                    phase: PatchPhase::After,
                    result: Some(output.text_content()),
                });
            }
            "exec_command" | "write_stdin" => {
                state.publish(AgentEvent::CommandOutput {
                    call_id: call.id.clone(),
                    stream: CommandStream::Stdout,
                    text: output.text_content(),
                });
            }
            _ => {}
        }
    }

    fn publish_tool_result(
        &self,
        state: &SessionState,
        call: &TurnCall,
        output: &ToolOutput,
        failed: bool,
        interrupted: bool,
    ) {
        let text = output.text_content();
        state.publish(AgentEvent::Tool {
            block_id: call.id.clone(),
            call: ToolCallView {
                id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
                status: if interrupted {
                    ToolStatus::Interrupted
                } else if failed {
                    ToolStatus::Error
                } else {
                    ToolStatus::Success
                },
                result: Some(text),
                question: None,
            },
        });
    }

    pub(crate) async fn drain_queue(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        mode: DeliveryMode,
        logical: &mut TurnState,
    ) -> Option<Result<(), AgentError>> {
        let items = {
            let mut queue = state
                .queue
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if queue.run_id.as_ref() != Some(run_id) {
                return None;
            }
            let items = match mode {
                DeliveryMode::Steer => std::mem::take(&mut queue.steering),
                DeliveryMode::FollowUp => {
                    if queue.follow_up.is_empty() {
                        return None;
                    }
                    queue.follow_up.drain(..1).collect()
                }
            };
            if items.is_empty() {
                return None;
            }
            queue.revision += 1;
            items
        };
        let queue_view = state
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .view();
        state.publish(AgentEvent::Queue(queue_view));
        let mut items = items.into_iter();
        while let Some(item) = items.next() {
            logical.finish_active(self, state, run_id).await;
            let message = UserMessage::new(item.content.clone());
            let cancel = types::CancellationToken::new();
            match self
                .append_user(
                    state,
                    message,
                    BTreeMap::new(),
                    Some(mode),
                    None,
                    item.frozen.clone(),
                    Some(item.id.clone()),
                    item.plugin_rewrites.clone(),
                    None,
                    &cancel,
                )
                .await
            {
                Ok((entry_id, view)) => {
                    logical.set(entry_id);
                    state.publish(AgentEvent::UserMessage(view));
                }
                Err(error) => {
                    let mut queue = state
                        .queue
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let remaining = std::iter::once(item).chain(items);
                    match mode {
                        DeliveryMode::Steer => queue.steering.splice(0..0, remaining),
                        DeliveryMode::FollowUp => queue.follow_up.splice(0..0, remaining),
                    };
                    queue.revision += 1;
                    let view = queue.view();
                    drop(queue);
                    state.publish(AgentEvent::Queue(view));
                    return Some(Err(error));
                }
            }
        }
        Some(Ok(()))
    }

    pub(crate) async fn run_tools(
        self: &Arc<Self>,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        selection: &ModelSelection,
        cancel: &types::CancellationToken,
        scope: ToolScope,
    ) -> Result<Vec<Arc<dyn crate::contracts::Tool>>, AgentError> {
        let request = ToolRequest::new(state.handle.workspace().clone(), run_id.clone(), scope)
            .with_session(state.handle.file().clone());
        let mut tools = self
            .dependencies
            .tool_provider
            .tools(request, cancel.clone())
            .await?;
        if scope == ToolScope::PromptHelp
            && tools
                .iter()
                .any(|tool| tool.definition().access != ToolAccess::ReadOnly)
        {
            return Err(AgentError::ToolFailed);
        }
        tools.sort_by_key(|tool| tool.definition().name);
        let mut names = HashSet::new();
        for tool in &tools {
            let name = tool.definition().name;
            if !names.insert(name.clone()) {
                return Err(AgentError::ToolDuplicate(name));
            }
        }
        for name in builtin_tool_names(scope) {
            let Some(tool) = builtin_tool(self, state, run_id, selection, scope, name) else {
                continue;
            };
            let name = tool.definition().name;
            if !names.insert(name.clone()) {
                return Err(AgentError::ToolDuplicate(name));
            }
            tools.push(tool);
        }
        if builtin_tool_names(scope).contains(&"tool_search")
            && names.insert("tool_search".to_owned())
        {
            let plan_active = self.plan_active_for(state);
            let available = tools
                .iter()
                .filter(|tool| {
                    let definition = tool.definition();
                    !(plan_active
                        && definition.plugin.is_some()
                        && definition.access == ToolAccess::Mutating)
                })
                .map(|tool| {
                    let definition = tool.definition();
                    (definition.name, definition.description)
                })
                .collect();
            tools.push(Arc::new(ToolSearchTool::new(available)));
        }
        Ok(tools)
    }

    fn run_scope(state: &SessionState, source: &RunSource) -> ToolScope {
        if state.handle.file().prompt_help_node().is_some() {
            return ToolScope::PromptHelp;
        }
        let subagent = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .document
            .subagent_info()
            .is_some();
        if subagent {
            return ToolScope::Child;
        }
        match source {
            RunSource::User => ToolScope::Main,
            RunSource::SubAgent { .. } => ToolScope::Child,
            RunSource::Automation { .. } => ToolScope::Scheduled,
        }
    }

    fn plan_active_for(&self, state: &SessionState) -> bool {
        let (plan_active, parent_file) = {
            let document = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let parent_file = document
                .document
                .subagent_info()
                .and_then(|info| info.get("parentFile")?.as_str().map(str::to_owned));
            (document.document.plan_active(), parent_file)
        };
        if plan_active {
            return true;
        }
        let Some(parent_file) = parent_file else {
            return false;
        };
        let Ok(parent_file) = crate::contracts::SessionFile::parse(&parent_file) else {
            return false;
        };
        let key = SessionKey::from_parts(state.handle.workspace(), &parent_file);
        let parent = self
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
            .cloned();
        parent.is_some_and(|parent| {
            parent
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .document
                .plan_active()
        })
    }
}

fn builtin_tool(
    inner: &Arc<RuntimeInner>,
    state: &Arc<SessionState>,
    run_id: &types::RunId,
    selection: &ModelSelection,
    scope: ToolScope,
    name: &str,
) -> Option<Arc<dyn crate::contracts::Tool>> {
    let host = inner.dependencies.execution_host().cloned();
    match name {
        "exec_command" if cfg!(target_os = "macos") => host.map(|host| {
            Arc::new(
                ExecCommandTool::new(
                    host,
                    timed_questions(inner.dependencies.questions.clone(), state),
                    state.handle.workspace().clone(),
                    run_id.clone(),
                    scope,
                    inner.command_sessions.clone(),
                )
                .with_approval_policies(
                    inner.sandboxed_auto_approve.clone(),
                    SessionKey::new(&state.handle),
                ),
            ) as Arc<dyn crate::contracts::Tool>
        }),
        "write_stdin" if cfg!(target_os = "macos") => Some(Arc::new(WriteStdinTool::new(
            inner.command_sessions.clone(),
        ))),
        "apply_patch"
            if cfg!(target_os = "macos")
                || host
                    .as_ref()
                    .is_some_and(|host| host.supports_managed_patch()) =>
        {
            host.map(|host| {
                Arc::new(
                    ApplyPatchTool::new(
                        host,
                        timed_questions(inner.dependencies.questions.clone(), state),
                        state.handle.workspace().clone(),
                        run_id.clone(),
                        scope,
                    )
                    .with_approval_policies(
                        inner.sandboxed_auto_approve.clone(),
                        SessionKey::new(&state.handle),
                    ),
                ) as Arc<dyn crate::contracts::Tool>
            })
        }
        "view_image" if cfg!(target_os = "macos") => host.map(|host| {
            Arc::new(ViewImageTool::new(
                host,
                state.handle.workspace().clone(),
                run_id.clone(),
                scope,
            )) as Arc<dyn crate::contracts::Tool>
        }),
        "update_plan" => Some(Arc::new(UpdatePlanTool::new(
            Arc::downgrade(inner),
            state.clone(),
        ))),
        "exit_plan_mode" => Some(Arc::new(PlanTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
        })),
        "getGoal" => Some(Arc::new(GoalGetTool {
            state: state.clone(),
        })),
        "updateGoal" => Some(Arc::new(GoalUpdateTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
        })),
        "spawn_agent" => Some(Arc::new(SpawnAgentTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            run_id: run_id.clone(),
            selection: selection.clone(),
        })),
        "send_message" => Some(Arc::new(AgentMessageTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            run_id: run_id.clone(),
            selection: selection.clone(),
            followup: false,
        })),
        "followup_task" => Some(Arc::new(AgentMessageTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            run_id: run_id.clone(),
            selection: selection.clone(),
            followup: true,
        })),
        "wait_agent" => Some(Arc::new(WaitAgentTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
        })),
        "interrupt_agent" => Some(Arc::new(InterruptAgentTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            stop: false,
        })),
        "stop_agent" => Some(Arc::new(InterruptAgentTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            stop: true,
        })),
        "list_agents" => Some(Arc::new(ListAgentsTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
        })),
        "report" => Some(Arc::new(ReportTool {
            inner: Arc::downgrade(inner),
            state: state.clone(),
            run_id: run_id.clone(),
        })),
        "manageAutomation" => Some(Arc::new(ManageAutomationTool {
            inner: Arc::downgrade(inner),
            selection: selection.clone(),
        })),
        "memory_list" => inner.dependencies.memory_store().map(|store| {
            Arc::new(MemoryListTool::new(
                store.clone(),
                state.handle.workspace().clone(),
            )) as Arc<dyn crate::contracts::Tool>
        }),
        "memory_read" => inner.dependencies.memory_store().map(|store| {
            Arc::new(MemoryReadTool::new(
                store.clone(),
                state.handle.workspace().clone(),
            )) as Arc<dyn crate::contracts::Tool>
        }),
        "memory_search" => inner.dependencies.memory_store().map(|store| {
            Arc::new(MemorySearchTool::new(
                store.clone(),
                state.handle.workspace().clone(),
            )) as Arc<dyn crate::contracts::Tool>
        }),
        "memory_save" => inner.dependencies.memory_store().map(|store| {
            Arc::new(MemorySaveTool::new(
                store.clone(),
                state.handle.workspace().clone(),
            )) as Arc<dyn crate::contracts::Tool>
        }),
        "memory_delete" => inner.dependencies.memory_store().map(|store| {
            Arc::new(MemoryDeleteTool::new(
                store.clone(),
                state.handle.workspace().clone(),
            )) as Arc<dyn crate::contracts::Tool>
        }),
        _ => None,
    }
}

pub(crate) fn validate_tool_arguments(
    tool: &dyn crate::contracts::Tool,
    parameters: &Value,
    arguments: &Value,
) -> Result<(), String> {
    match validate_arguments(parameters, arguments) {
        Ok(()) => Ok(()),
        Err(message) => Err(tool.argument_error(arguments).unwrap_or(message)),
    }
}

pub(crate) fn validate_arguments(schema: &Value, value: &Value) -> Result<(), String> {
    validate_arguments_at(schema, value, "")
}

fn validate_arguments_at(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    let Some(object) = schema.as_object() else {
        return Ok(());
    };
    if let Some(kind) = object.get("type") {
        let valid = match kind {
            Value::String(kind) => type_matches(kind, value),
            Value::Array(kinds) => kinds
                .iter()
                .filter_map(Value::as_str)
                .any(|kind| type_matches(kind, value)),
            _ => true,
        };
        if !valid {
            let expected = match kind {
                Value::String(kind) => kind.clone(),
                Value::Array(kinds) => kinds
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" 或 "),
                _ => String::new(),
            };
            return Err(format!(
                "{} 类型不匹配，应为 {expected}",
                argument_path(path)
            ));
        }
    }
    if let Some(options) = object.get("enum").and_then(Value::as_array)
        && !options.iter().any(|option| option == value)
    {
        return Err(format!("{} 不在允许的枚举内", argument_path(path)));
    }
    if let Some(number) = value.as_f64() {
        if let Some(minimum) = object.get("minimum").and_then(Value::as_f64)
            && number < minimum
        {
            return Err(format!("{} 不能小于 {minimum}", argument_path(path)));
        }
        if let Some(maximum) = object.get("maximum").and_then(Value::as_f64)
            && number > maximum
        {
            return Err(format!("{} 不能大于 {maximum}", argument_path(path)));
        }
    }
    if let Some(Value::Array(any)) = object.get("anyOf") {
        let mut errors = Vec::new();
        let mut matched = false;
        for schema in any {
            match validate_arguments_at(schema, value, path) {
                Ok(()) => {
                    matched = true;
                    break;
                }
                Err(error) => errors.push(error),
            }
        }
        if !matched {
            return Err(format!(
                "{} 不满足任何允许形式：{}",
                argument_path(path),
                errors.join("；")
            ));
        }
    }
    if let Some(Value::Array(one)) = object.get("oneOf") {
        let mut errors = Vec::new();
        let mut matches = 0usize;
        for schema in one {
            match validate_arguments_at(schema, value, path) {
                Ok(()) => matches += 1,
                Err(error) => errors.push(error),
            }
        }
        if matches == 0 {
            return Err(format!(
                "{} 不符合允许形式：{}",
                argument_path(path),
                errors.join("；")
            ));
        }
        if matches > 1 {
            return Err(format!("{} 同时符合多个互斥形式", argument_path(path)));
        }
    }
    if let Some(map) = value.as_object() {
        let mut problems = Vec::new();
        if let Some(required) = object.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !map.contains_key(key) {
                    problems.push(format!("缺少参数 {}", join_argument_path(path, key)));
                }
            }
        }
        if object.get("additionalProperties") == Some(&Value::Bool(false))
            && let Some(properties) = object.get("properties").and_then(Value::as_object)
        {
            for key in map.keys() {
                if !properties.contains_key(key) {
                    problems.push(format!("包含未知参数 {}", join_argument_path(path, key)));
                }
            }
        }
        if !problems.is_empty() {
            return Err(problems.join("；"));
        }
        if let Some(properties) = object.get("properties").and_then(Value::as_object) {
            for (key, property) in properties {
                if let Some(property_value) = map.get(key) {
                    validate_arguments_at(
                        property,
                        property_value,
                        &join_argument_path(path, key),
                    )?;
                }
            }
        }
    }
    if let Some(items) = object.get("items")
        && let Some(array) = value.as_array()
    {
        for (index, item) in array.iter().enumerate() {
            let item_path = if path.is_empty() {
                format!("[{index}]")
            } else {
                format!("{path}[{index}]")
            };
            validate_arguments_at(items, item, &item_path)?;
        }
    }
    Ok(())
}

fn join_argument_path(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn argument_path(path: &str) -> &str {
    if path.is_empty() { "参数" } else { path }
}

fn type_matches(kind: &str, value: &Value) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => true,
    }
}

pub(crate) enum Compaction {
    Compacted,
    NothingToCompact,
    Failed,
}

impl RuntimeInner {
    async fn prune_tool_results(
        &self,
        state: &Arc<SessionState>,
        budget: &ContextBudget,
        estimated: u64,
    ) -> Result<bool, AgentError> {
        let target = estimated
            .saturating_sub(budget.prune_at)
            .saturating_add(budget.min_reclaim_tokens());
        let (ids, reclaimed) = {
            let loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let branch = loaded.document.branch();
            let active = active_branch_slice(&loaded.document, &branch);
            let pruned = pruned_entry_ids(&branch);
            let protect_from = protected_tail_start(active, &pruned, budget);
            let mut ids = Vec::new();
            let mut reclaimed = 0u64;
            for entry in active.iter().take(protect_from) {
                if entry.role() != Some("toolResult") || pruned.contains(&entry.id) {
                    continue;
                }
                let protected = entry
                    .message()
                    .and_then(|message| message.get("toolName"))
                    .and_then(Value::as_str)
                    .is_some_and(|name| PROTECTED_TOOL_RESULTS.contains(&name));
                if protected {
                    continue;
                }
                let saving =
                    estimate_entry_tokens(entry).saturating_sub(projected_entry_tokens(entry));
                if saving < 64 {
                    continue;
                }
                reclaimed = reclaimed.saturating_add(saving);
                ids.push(entry.id.clone());
                if reclaimed >= target {
                    break;
                }
            }
            (ids, reclaimed)
        };
        if ids.is_empty() || reclaimed < budget.min_reclaim_tokens() {
            return Ok(false);
        }
        let count = ids.len();
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        self.commit(state, |document| {
            document.append_custom(
                "openflowToolPrune",
                serde_json::json!({"entryIds": ids, "tokens": reclaimed}),
                &timestamp,
            )?;
            Ok(())
        })
        .await?;
        logging::info!(
            entries = count,
            tokens = reclaimed,
            "agent.context_tool_prune"
        );
        Ok(true)
    }

    pub(crate) async fn compact_run(
        &self,
        state: &Arc<SessionState>,
        selection: &ModelSelection,
        instructions: Option<&str>,
        excluded_message_id: Option<&str>,
        cancel: &types::CancellationToken,
    ) -> Result<Compaction, AgentError> {
        struct CompactionGuard<'a> {
            state: &'a SessionState,
            active: bool,
        }
        impl CompactionGuard<'_> {
            fn finish(&mut self) {
                if self.active {
                    self.active = false;
                    self.state.publish(AgentEvent::Compaction { active: false });
                }
            }
        }
        impl Drop for CompactionGuard<'_> {
            fn drop(&mut self) {
                self.finish();
            }
        }
        struct CompactionPlan {
            lines: Vec<String>,
            files: compaction::FileChanges,
            recent_user_messages: String,
            first_kept: String,
            tokens_before: u64,
            kept_tokens: u64,
            previous_summary: Option<String>,
        }
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let budget = ContextBudget::for_session(
            selection.context_window,
            selection.max_output_tokens,
            session_context_limit(state),
        );
        let plan = {
            let loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let branch = loaded.document.branch();
            let window = compaction_active_entries(&loaded.document, &branch, excluded_message_id);
            let pruned = pruned_entry_ids(&branch);
            let previous = branch
                .iter()
                .rev()
                .find(|entry| entry.entry_type == "compaction");
            let previous_details = previous.and_then(|entry| entry.raw.get("details")).cloned();
            let previous_summary = previous.and_then(|entry| {
                entry
                    .raw
                    .get("details")
                    .and_then(|details| details.get("modelSummary"))
                    .and_then(Value::as_str)
                    .or_else(|| entry.raw.get("summary").and_then(Value::as_str))
                    .map(str::to_owned)
            });
            let window_tokens = window
                .iter()
                .map(|entry| estimate_entry_tokens_projected(entry, &pruned))
                .sum::<u64>();
            let tokens_before =
                compaction::text_tokens(previous_summary.as_deref().unwrap_or_default())
                    .saturating_add(window_tokens);
            let Some(first_kept) =
                select_first_kept_entry(&window, &pruned, &budget, window_tokens)
            else {
                logging::warn!(
                    reason = "no_boundary",
                    tokens = tokens_before,
                    "agent.compaction_failed"
                );
                return Ok(Compaction::NothingToCompact);
            };
            let Some(index) = window.iter().position(|entry| entry.id == first_kept) else {
                logging::warn!(
                    reason = "no_boundary",
                    tokens = tokens_before,
                    "agent.compaction_failed"
                );
                return Ok(Compaction::NothingToCompact);
            };
            if index == 0 {
                logging::warn!(
                    reason = "no_boundary",
                    tokens = tokens_before,
                    "agent.compaction_failed"
                );
                return Ok(Compaction::NothingToCompact);
            }
            let dropped = &window[..index];
            let kept = &window[index..];
            CompactionPlan {
                lines: compaction::serialize_entries(dropped, &pruned),
                files: compaction::file_changes(dropped, previous_details.as_ref()),
                recent_user_messages: compaction::recent_user_messages(dropped),
                first_kept,
                tokens_before,
                kept_tokens: kept
                    .iter()
                    .map(|entry| estimate_entry_tokens_projected(entry, &pruned))
                    .sum(),
                previous_summary,
            }
        };
        if plan.lines.is_empty() {
            logging::warn!(
                reason = "empty_transcript",
                tokens = plan.tokens_before,
                "agent.compaction_failed"
            );
            return Ok(Compaction::NothingToCompact);
        }
        let summary_out = budget.summary_output_tokens();
        let window_cap = if selection.context_window > 0 {
            selection.context_window.min(budget.context_window)
        } else {
            budget.context_window
        };
        let input_cap = window_cap
            .saturating_sub(summary_out)
            .saturating_sub(compaction::prompt_tokens(
                plan.previous_summary.as_deref(),
                instructions,
            ))
            .saturating_sub(budget.buffer);
        let chunks = compaction::pack_chunks(
            &plan.lines,
            compaction::chunk_capacity(
                input_cap,
                plan.previous_summary.as_deref().unwrap_or_default(),
                summary_out,
            ),
        );
        if chunks.is_empty() {
            logging::warn!(
                reason = "empty_transcript",
                tokens = plan.tokens_before,
                "agent.compaction_failed"
            );
            return Ok(Compaction::NothingToCompact);
        }
        if plan.tokens_before.saturating_sub(plan.kept_tokens) < budget.min_reclaim_tokens() {
            logging::warn!(
                reason = "no_savings",
                tokens = plan.tokens_before,
                "agent.compaction_failed"
            );
            return Ok(Compaction::NothingToCompact);
        }
        state.publish(AgentEvent::Compaction { active: true });
        let mut compaction_guard = CompactionGuard {
            state,
            active: true,
        };
        let mut summary = plan.previous_summary.clone().unwrap_or_default();
        let mut usage = providers::TokenUsage::default();
        for chunk in &chunks {
            let request = providers::TextRequest::new(
                selection.model_id.clone(),
                vec![providers::Message::new(
                    providers::MessageRole::User,
                    vec![providers::MessageBlock::text(compaction::summary_prompt(
                        (!summary.is_empty()).then_some(summary.as_str()),
                        chunk,
                        instructions,
                    ))],
                )],
            )
            .with_system(compaction::SYSTEM_PROMPT.to_owned())
            .with_max_output_tokens(summary_out)
            .with_session_id(state.handle.session_id().as_str());
            let mut stream = match self
                .dependencies
                .model
                .stream(selection.clone(), request, cancel.clone())
                .await
            {
                Ok(stream) => stream,
                Err(error) => {
                    if cancel.is_cancelled() {
                        return Err(AgentError::Cancelled);
                    }
                    logging::warn!(
                        reason = "request",
                        error.code = error.code(),
                        "agent.compaction_failed"
                    );
                    return Ok(Compaction::Failed);
                }
            };
            let mut chunk_summary = String::new();
            let mut finished = None;
            while let Some(item) = tokio::select! {
                _ = cancel.cancelled() => return Err(AgentError::Cancelled),
                item = stream.next() => item,
            } {
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                match item {
                    Ok(providers::TextEvent::TextDelta { text, .. }) => {
                        chunk_summary.push_str(&text);
                    }
                    Ok(providers::TextEvent::Usage(value)) => {
                        usage.input = usage.input.saturating_add(value.input);
                        usage.output = usage.output.saturating_add(value.output);
                        usage.cache_read = usage.cache_read.saturating_add(value.cache_read);
                        usage.cache_write = usage.cache_write.saturating_add(value.cache_write);
                    }
                    Ok(providers::TextEvent::Finished { reason }) => {
                        finished = Some(reason);
                        break;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        if cancel.is_cancelled() {
                            return Err(AgentError::Cancelled);
                        }
                        logging::warn!(
                            reason = "stream",
                            error.code = error.code(),
                            "agent.compaction_failed"
                        );
                        return Ok(Compaction::Failed);
                    }
                }
            }
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let failure = match finished {
                Some(providers::FinishReason::Stop) => None,
                Some(providers::FinishReason::Length) => Some("length"),
                Some(providers::FinishReason::ContentFilter) => Some("content_filter"),
                Some(_) => Some("other"),
                None => Some("stream_ended"),
            };
            if let Some(reason) = failure {
                logging::warn!(
                    reason,
                    tokens = plan.tokens_before,
                    "agent.compaction_failed"
                );
                return Ok(Compaction::Failed);
            }
            if chunk_summary.trim().is_empty() {
                logging::warn!(
                    reason = "empty_summary",
                    tokens = plan.tokens_before,
                    "agent.compaction_failed"
                );
                return Ok(Compaction::Failed);
            }
            summary = chunk_summary.trim().to_owned();
        }
        let model_summary = summary.trim().to_owned();
        let final_summary =
            compaction::final_summary(&model_summary, &plan.files, &plan.recent_user_messages);
        let projected = compaction::text_tokens(&final_summary).saturating_add(plan.kept_tokens);
        if plan.tokens_before.saturating_sub(projected) < budget.min_reclaim_tokens() {
            logging::warn!(
                reason = "no_savings",
                tokens = plan.tokens_before,
                "agent.compaction_failed"
            );
            return Ok(Compaction::Failed);
        }
        let details = serde_json::json!({
            "readFiles": plan.files.read,
            "modifiedFiles": plan.files.modified,
            "modelSummary": model_summary,
        });
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        self.commit(state, |document| {
            document.append_compaction(
                &final_summary,
                &plan.first_kept,
                plan.tokens_before,
                Some(usage),
                Some(details),
                &timestamp,
            )?;
            Ok(())
        })
        .await?;
        compaction_guard.finish();
        state.store_context_tokens(0);
        self.publish_stats(state, selection);
        Ok(Compaction::Compacted)
    }

    pub(crate) fn publish_stats_v15(
        &self,
        state: &SessionState,
        selection: &ModelSelection,
        usage: &V15UsageSnapshot,
    ) {
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stats = compute_stats(&loaded.document);
        let session_context_limit = loaded.document.context_limit();
        let budget = ContextBudget::for_session(
            selection.context_window,
            selection.max_output_tokens,
            session_context_limit,
        );
        let context = budget.is_enabled().then(|| {
            let tokens = usage.threshold_estimate;
            let percent = ((tokens as f64 / budget.context_window as f64) * 100.0).clamp(0.0, 100.0);
            ContextUsage {
                tokens,
                base_estimated: usage.base_estimated,
                plugin_injected: usage
                    .effective_estimated
                    .saturating_sub(usage.base_estimated),
                context_window: budget.context_window,
                model_context_window: selection.context_window,
                session_context_limit,
                input_budget: budget.input_budget,
                compact_at: budget.compact_at,
                percent,
            }
        });
        drop(loaded);
        state.publish(AgentEvent::Stats { stats, context });
    }

    pub(crate) fn publish_stats(&self, state: &SessionState, selection: &ModelSelection) {
        self.publish_stats_with_context(
            state,
            Some(selection.protocol),
            &selection.provider_id,
            &selection.model_id,
            selection.context_window,
            selection.max_output_tokens,
        );
    }

    pub(crate) fn publish_stats_for_session(&self, state: &SessionState) {
        let (provider_id, model_id) = {
            let loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            loaded.document.provider_model().unwrap_or_default()
        };
        self.publish_stats_with_context(
            state,
            state.context_protocol(),
            &provider_id,
            &model_id,
            state.context_window.load(Ordering::SeqCst),
            state.max_output_tokens.load(Ordering::SeqCst),
        );
    }

    fn publish_stats_with_context(
        &self,
        state: &SessionState,
        protocol: Option<providers::Protocol>,
        provider_id: &str,
        model_id: &str,
        model_context_window: u64,
        max_output_tokens: u64,
    ) {
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stats = compute_stats(&loaded.document);
        let session_context_limit = loaded.document.context_limit();
        let budget = ContextBudget::for_session(
            model_context_window,
            max_output_tokens,
            session_context_limit,
        );
        let context = compute_context(
            &loaded.document,
            budget,
            protocol,
            provider_id,
            model_id,
            model_context_window,
            session_context_limit,
            state.cached_context_tokens(),
        );
        drop(loaded);
        state.publish(AgentEvent::Stats { stats, context });
    }
}

fn session_context_limit(state: &SessionState) -> ContextLimit {
    state
        .document
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .document
        .context_limit()
}

pub(crate) fn record_compaction_result(
    state: &SessionState,
    selection: &ModelSelection,
    compacted: bool,
) {
    let window = session_context_limit(state).effective_window(selection.context_window);
    state
        .compaction_failures
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .record(
            &selection.provider_id,
            &selection.model_id,
            window,
            compacted,
        );
}

fn active_context_tokens(state: &SessionState) -> u64 {
    let loaded = state
        .document
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let branch = loaded.document.branch();
    let active = active_branch_slice(&loaded.document, &branch);
    let pruned = pruned_entry_ids(&branch);
    estimate_active_tokens(active, &pruned)
}

fn active_branch_slice<'a>(
    document: &SessionDocument,
    branch: &'a [&'a SessionEntry],
) -> &'a [&'a SessionEntry] {
    match document.compaction_anchor() {
        CompactionAnchor::None => branch,
        CompactionAnchor::Start(start) => branch.get(start..).unwrap_or_default(),
        CompactionAnchor::Legacy(position) => {
            branch.get(position.saturating_add(1)..).unwrap_or_default()
        }
    }
}

fn estimate_entry_tokens(entry: &SessionEntry) -> u64 {
    crate::context::estimate_entry_tokens(entry)
}

fn pruned_entry_ids(branch: &[&SessionEntry]) -> HashSet<String> {
    crate::context::pruned_entry_ids(branch.iter().copied())
}

fn projected_entry_tokens(entry: &SessionEntry) -> u64 {
    let text = crate::context::pruned_tool_result_text(entry);
    crate::context::text_units(&text) / 4
}

fn estimate_entry_tokens_projected(entry: &SessionEntry, pruned: &HashSet<String>) -> u64 {
    if !pruned.contains(&entry.id) {
        return estimate_entry_tokens(entry);
    }
    projected_entry_tokens(entry)
}

fn estimate_active_tokens(branch: &[&SessionEntry], pruned: &HashSet<String>) -> u64 {
    let latest_compaction = branch
        .iter()
        .rposition(|entry| entry.entry_type == "compaction");
    branch
        .iter()
        .enumerate()
        .map(|(index, entry)| estimate_active_entry_tokens(entry, index, latest_compaction, pruned))
        .sum()
}

fn estimate_active_entry_tokens(
    entry: &SessionEntry,
    index: usize,
    latest_compaction: Option<usize>,
    pruned: &HashSet<String>,
) -> u64 {
    if entry.entry_type == "compaction" && Some(index) != latest_compaction {
        return 0;
    }
    estimate_entry_tokens_projected(entry, pruned)
}

fn protected_tail_start(
    branch: &[&SessionEntry],
    pruned: &HashSet<String>,
    budget: &ContextBudget,
) -> usize {
    let total = estimate_active_tokens(branch, pruned);
    let latest_compaction = branch
        .iter()
        .rposition(|entry| entry.entry_type == "compaction");
    let protect = budget.protect_tokens(total);
    let mut start = branch.len();
    let mut tokens = 0u64;
    while start > 0 && tokens < protect {
        start -= 1;
        tokens = tokens.saturating_add(estimate_active_entry_tokens(
            branch[start],
            start,
            latest_compaction,
            pruned,
        ));
    }
    let users = branch
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.role() == Some("user"))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let suffix = |index: usize| -> u64 {
        branch[index..]
            .iter()
            .enumerate()
            .map(|(offset, entry)| {
                estimate_active_entry_tokens(entry, index + offset, latest_compaction, pruned)
            })
            .sum()
    };
    if let Some(&last) = users.last() {
        // Keep the last two user turns when they fit in half of the transcript;
        // otherwise fall back to one turn and finally to the token tail so a
        // single long turn can still reclaim space. The user boundary wins over
        // the token tail: counting one huge entry as tail would protect an old
        // tool output that is no longer part of the recent conversation.
        let candidate = users
            .get(users.len().saturating_sub(2))
            .copied()
            .unwrap_or(last);
        if users.len() >= 2 && suffix(candidate) <= total / 2 {
            start = candidate;
        } else if suffix(last) <= total / 2 {
            start = last;
        }
    }
    start
}

fn compute_stats(document: &SessionDocument) -> AgentStats {
    let mut stats = AgentStats::default();
    let mut decode_ms = 0u64;
    let mut timed_output = 0u64;
    for entry in document.stats_entries() {
        if let Some(usage) = entry
            .message()
            .and_then(|message| message.get("usage"))
            .and_then(usage_from_value)
        {
            stats.input = stats.input.saturating_add(usage.input);
            stats.output = stats.output.saturating_add(usage.output);
            stats.cache_read = stats.cache_read.saturating_add(usage.cache_read);
            stats.cache_write = stats.cache_write.saturating_add(usage.cache_write);
        }
        if matches!(entry.entry_type.as_str(), "compaction" | "branch_summary")
            && let Some(usage) = entry.raw.get("usage").and_then(usage_from_value)
        {
            stats.input = stats.input.saturating_add(usage.input);
            stats.output = stats.output.saturating_add(usage.output);
            stats.cache_read = stats.cache_read.saturating_add(usage.cache_read);
            stats.cache_write = stats.cache_write.saturating_add(usage.cache_write);
        }
        if entry.custom_type() == Some("openflowTiming") {
            let output = entry
                .data()
                .and_then(|data| data.get("outputTokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let decode = entry
                .data()
                .and_then(|data| data.get("decodeMs"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            timed_output = timed_output.saturating_add(output);
            decode_ms = decode_ms.saturating_add(decode);
        }
    }
    stats.total = stats
        .input
        .saturating_add(stats.output)
        .saturating_add(stats.cache_read)
        .saturating_add(stats.cache_write);
    if decode_ms > 0 && timed_output > 0 {
        stats.tokens_per_second = Some(timed_output.saturating_mul(1000) / decode_ms);
    }
    stats
}

struct MeasuredActiveTokens {
    total: u64,
    base: u64,
    provider_delta_tokens: u64,
}

fn estimate_provider_delta_tokens(message: &serde_json::Map<String, Value>) -> u64 {
    let Some(estimate) = message.get(PLUGIN_VIEW_ESTIMATE_METADATA_KEY) else {
        return 0;
    };
    estimate
        .get("providerDeltaTokens")
        .or_else(|| estimate.get("provider_delta_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

fn measured_active_tokens(
    document: &SessionDocument,
    protocol: Option<providers::Protocol>,
    provider_id: &str,
    model_id: &str,
) -> MeasuredActiveTokens {
    let branch = document.branch();
    let active = active_branch_slice(document, &branch);
    let pruned = pruned_entry_ids(&branch);
    let stale_at = branch.iter().rposition(|entry| {
        entry.entry_type == "compaction"
            || matches!(
                entry.custom_type(),
                Some(
                    "openflowToolPrune"
                        | "openflowDeleted"
                        | "openflowDeletedUser"
                        | "openflowDeletedEntry"
                        | "openflowRetriedMessage"
                )
            )
    });
    let active_start = active
        .first()
        .and_then(|first| branch.iter().position(|entry| entry.id == first.id))
        .unwrap_or_default();
    for (index, entry) in active.iter().enumerate().rev() {
        if stale_at.is_some_and(|stale| active_start + index <= stale) {
            continue;
        }
        if entry.role() != Some("assistant") {
            continue;
        }
        let Some(message) = entry.message() else {
            continue;
        };
        if message.get("stopReason").and_then(Value::as_str) == Some("error") {
            continue;
        }
        let provider = message
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let model = message
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if provider != provider_id || model != model_id {
            continue;
        }
        let Some(usage) = message.get("usage").and_then(usage_from_value) else {
            continue;
        };
        let prompt = match protocol {
            Some(protocol) => prompt_tokens(&usage, protocol),
            None => fallback_prompt_tokens(&usage, provider),
        };
        if prompt == 0 && usage.output == 0 {
            continue;
        }
        let after = estimate_active_tokens(&active[index + 1..], &pruned);
        let measured_output_tail = usage.output.saturating_add(after);
        let provider_delta_tokens = estimate_provider_delta_tokens(message);
        let prev_plugin_delta = provider_delta_tokens.min(prompt / 4);
        let measured_base = prompt
            .saturating_sub(prev_plugin_delta)
            .saturating_add(measured_output_tail);
        return MeasuredActiveTokens {
            total: prompt.saturating_add(measured_output_tail),
            base: measured_base,
            provider_delta_tokens,
        };
    }
    MeasuredActiveTokens {
        total: 0,
        base: 0,
        provider_delta_tokens: 0,
    }
}

pub(crate) fn v15_measured_base_tokens(
    state: &SessionState,
    selection: &ModelSelection,
) -> u64 {
    let loaded = state
        .document
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    measured_active_tokens(
        &loaded.document,
        Some(selection.protocol),
        &selection.provider_id,
        &selection.model_id,
    )
    .base
}

pub(crate) fn v15_compaction_paused(state: &SessionState, selection: &ModelSelection) -> bool {
    let budget = ContextBudget::for_session(
        selection.context_window,
        selection.max_output_tokens,
        session_context_limit(state),
    );
    let mut failures = state
        .compaction_failures
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let paused = failures.paused(
        &selection.provider_id,
        &selection.model_id,
        budget.context_window,
    );
    if paused && !failures.pause_logged {
        failures.pause_logged = true;
        logging::warn!(
            provider_id = %selection.provider_id,
            model_id = %selection.model_id,
            context_window = budget.context_window,
            "agent.compaction_paused"
        );
    }
    paused
}

pub(crate) fn v15_compaction_cooling(
    run: &RunV15State,
    turn_index: u32,
    estimated: u64,
) -> bool {
    run.compaction_cooldown.is_some_and(|(tokens, index)| {
        (turn_index as usize) < index.saturating_add(COMPACTION_COOLDOWN_TURNS)
            && estimated < tokens.saturating_mul(110) / 100
    })
}

fn v15_compaction_cooling_usize(
    run: &RunV15State,
    turn_index: usize,
    estimated: u64,
) -> bool {
    run.compaction_cooldown.is_some_and(|(tokens, index)| {
        turn_index < index.saturating_add(COMPACTION_COOLDOWN_TURNS)
            && estimated < tokens.saturating_mul(110) / 100
    })
}

fn compute_context(
    document: &SessionDocument,
    budget: ContextBudget,
    protocol: Option<providers::Protocol>,
    provider_id: &str,
    model_id: &str,
    model_context_window: u64,
    session_context_limit: ContextLimit,
    cached_request_tokens: u64,
) -> Option<ContextUsage> {
    if !budget.is_enabled() {
        return None;
    }
    let branch = document.branch();
    let active = active_branch_slice(document, &branch);
    let pruned = pruned_entry_ids(&branch);
    let projected = estimate_active_tokens(active, &pruned);
    let measured = measured_active_tokens(document, protocol, provider_id, model_id);
    let tokens = if measured.total > 0 {
        measured.total
    } else {
        cached_request_tokens.max(projected)
    };
    let base_estimated = if measured.total > 0 {
        measured.base
    } else {
        tokens
    };
    let plugin_injected = tokens.saturating_sub(base_estimated);
    let percent = ((tokens as f64 / budget.context_window as f64) * 100.0).clamp(0.0, 100.0);
    Some(ContextUsage {
        tokens,
        base_estimated,
        plugin_injected,
        context_window: budget.context_window,
        model_context_window,
        session_context_limit,
        input_budget: budget.input_budget,
        compact_at: budget.compact_at,
        percent,
    })
}

pub(crate) fn prompt_tokens(usage: &providers::TokenUsage, protocol: providers::Protocol) -> u64 {
    match protocol {
        providers::Protocol::AnthropicMessages => usage
            .input
            .saturating_add(usage.cache_read)
            .saturating_add(usage.cache_write),
        _ => usage.input,
    }
}

fn fallback_prompt_tokens(usage: &providers::TokenUsage, provider_id: &str) -> u64 {
    if provider_id.eq_ignore_ascii_case("anthropic") {
        usage
            .input
            .saturating_add(usage.cache_read)
            .saturating_add(usage.cache_write)
    } else {
        usage.input
    }
}

pub(crate) fn build_snapshot(state: &SessionState) -> SessionSnapshot {
    let loaded = state
        .document
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let streaming = state
        .streaming
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let queue = state
        .queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let active = state
        .active
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let terminal = state
        .terminal
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let sequence = state.current_sequence();
    let document = &loaded.document;
    let mut messages = project_messages(document);
    if let Some(streaming_message) = streaming.as_ref() {
        messages.push(partial_message(streaming_message));
    }
    let max_output_tokens = state.max_output_tokens.load(Ordering::SeqCst);
    let (running, run_id, scheduled, context_window) = active
        .as_ref()
        .map(|active| {
            (
                true,
                Some(active.run_id.clone()),
                active.scheduled,
                active.context_window,
            )
        })
        .unwrap_or((
            false,
            None,
            false,
            state.context_window.load(Ordering::SeqCst),
        ));
    let goal_running = running;
    let (provider_id, model_id) = document
        .provider_model()
        .map(|(provider, model)| (Some(provider), Some(model)))
        .unwrap_or((None, None));
    let session_context_limit = document.context_limit();
    let parent_file = if document.subagent_info().is_some() {
        document
            .parent_session()
            .and_then(|path| basename(&path))
            .and_then(|name| crate::contracts::SessionFile::parse(&name).ok())
    } else {
        None
    };
    let budget =
        ContextBudget::for_session(context_window, max_output_tokens, session_context_limit);
    let context_usage = compute_context(
        document,
        budget,
        state.context_protocol(),
        provider_id.as_deref().unwrap_or_default(),
        model_id.as_deref().unwrap_or_default(),
        context_window,
        session_context_limit,
        state.cached_context_tokens(),
    );
    SessionSnapshot {
        sequence,
        file: state.handle.file().clone(),
        session_id: state.handle.session_id().clone(),
        name: summary_name(document),
        messages,
        plan: modes::read_plan(document),
        goal: modes::read_goal(document, goal_running),
        sub_agents: sub_agents(document),
        provider_id,
        model_id,
        thinking_level: document.thinking_level(),
        session_context_limit,
        parent_file,
        running,
        scheduled,
        run_id,
        queue: queue.view(),
        stats: compute_stats(document),
        context_usage,
        checklist: document.latest_checklist(),
        readonly: document.readonly(),
        terminal: terminal.clone(),
        prompt_decisions: document.prompt_decisions(),
        plugin_session: document.plugin_session_view(),
    }
}

fn basename(path: &str) -> Option<String> {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

fn sub_agents(document: &SessionDocument) -> Vec<SubAgentView> {
    let mut agents = HashMap::new();
    for value in document.subagent_entries() {
        let Some(record) = serde_json::from_value::<SubAgentRecord>(value).ok() else {
            continue;
        };
        let Some(file) = crate::contracts::SessionFile::parse(&record.file).ok() else {
            continue;
        };
        let Some(parent_file) = crate::contracts::SessionFile::parse(&record.parent_file).ok()
        else {
            continue;
        };
        let status = match record.status.as_str() {
            "completed" => SubAgentStatus::Completed,
            "error" => SubAgentStatus::Error,
            "limited" => SubAgentStatus::Limited,
            "cancelled" => SubAgentStatus::Cancelled,
            "inputRequired" => SubAgentStatus::InputRequired,
            _ => SubAgentStatus::Running,
        };
        let view = SubAgentView {
            file: file.clone(),
            run_id: record
                .run_id
                .as_deref()
                .and_then(|run_id| types::RunId::parse(run_id).ok()),
            parent_file,
            name: record.name,
            task: record.task,
            status,
            result: record.result,
            provider_id: record.provider_id,
            model_id: record.model_id,
            thinking_level: record
                .thinking_level
                .as_deref()
                .and_then(providers::ThinkingLevel::parse),
        };
        agents.insert(file.as_str().to_owned(), view);
    }
    agents.into_values().collect()
}

fn partial_message(streaming: &StreamingMessage) -> SessionMessage {
    let mut parts = Vec::new();
    for part in &streaming.parts {
        match part {
            StreamingPart::Text { id, content } => parts.push(MessagePart::Text {
                id: id.clone(),
                content: content.clone(),
                collapsed: false,
            }),
            StreamingPart::Thinking { id, content } => parts.push(MessagePart::Thinking {
                id: id.clone(),
                content: content.clone(),
                collapsed: true,
                duration_ms: None,
            }),
            StreamingPart::Tool { id, call } => parts.push(MessagePart::Tool {
                id: id.clone(),
                call: call.clone(),
            }),
        }
    }
    let content = parts
        .iter()
        .filter_map(|part| match part {
            MessagePart::Text { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("");
    SessionMessage {
        id: format!("streaming-{}", streaming.run_id),
        entry_id: format!("streaming-{}", streaming.run_id),
        role: SessionMessageRole::Assistant,
        content,
        parts,
        reply_to: Some(streaming.reply_to.clone()),
        error: None,
        streaming: true,
        attachments: Vec::new(),
        mentions: Vec::new(),
        automation: None,
        queue_id: None,
        delivery: None,
        report: None,
        peer_message: None,
        plugin_context: None,
        rewritten_by: Vec::new(),
        original: None,
    }
}

struct ToolResultInfo {
    text: String,
    failed: bool,
    interrupted: bool,
}

fn project_messages(document: &SessionDocument) -> Vec<SessionMessage> {
    let branch: Vec<SessionEntry> = document.branch().into_iter().cloned().collect();
    let mut metadata = HashMap::new();
    for entry in &branch {
        if matches!(
            entry.custom_type(),
            Some("openflowUserMessage") | Some("openflowAttachments")
        ) && let Some(data) = entry.data()
            && let Ok(parsed) = serde_json::from_value::<UserMetadata>(data.clone())
        {
            metadata.insert(parsed.message_id.clone(), parsed);
        }
    }
    let retried: HashSet<String> = branch
        .iter()
        .filter(|entry| entry.custom_type() == Some("openflowRetriedMessage"))
        .filter_map(|entry| entry.data()?.get("messageId")?.as_str().map(str::to_owned))
        .collect();
    let tool_results: HashMap<String, ToolResultInfo> = branch
        .iter()
        .filter(|entry| entry.role() == Some("toolResult"))
        .filter_map(|entry| {
            let message = entry.message()?;
            let id = message.get("toolCallId")?.as_str()?.to_owned();
            let failed = message.get("isError")?.as_bool().unwrap_or(false);
            let interrupted = entry
                .details()
                .and_then(|details| details.get("openflowInterrupted"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some((
                id,
                ToolResultInfo {
                    text: entry.text_content(),
                    failed,
                    interrupted,
                },
            ))
        })
        .collect();
    let mut messages: Vec<SessionMessage> = Vec::new();
    let mut current_reply: Option<String> = None;
    for entry in &branch {
        if entry.custom_type() == Some("openflowGoalRound") {
            current_reply = Some(entry.id.clone());
            continue;
        }
        if entry.custom_type() == Some("openflowDeletedUser") {
            current_reply = Some(entry.id.clone());
            continue;
        }
        if entry.custom_type() == Some("openflowDeletedEntry") {
            continue;
        }
        if entry.custom_type() == Some(crate::session::PLUGIN_CONTEXT_ENTRY) {
            if let Some(record) = crate::session::plugin_context_record(entry) {
                messages.push(SessionMessage {
                    id: record.id.clone(),
                    entry_id: entry.id.clone(),
                    role: SessionMessageRole::PluginContext,
                    content: record.text.clone(),
                    parts: Vec::new(),
                    reply_to: None,
                    error: None,
                    streaming: false,
                    attachments: Vec::new(),
                    mentions: Vec::new(),
                    automation: None,
                    queue_id: None,
                    delivery: None,
                    report: None,
                    peer_message: None,
                    plugin_context: Some(PluginContextView {
                        id: record.id,
                        plugin_id: record.plugin_id,
                        plugin_name: record.plugin_name,
                        plugin_version: record.plugin_version,
                        text: record.text,
                        consumed_by: record.consumed_by,
                    }),
                    rewritten_by: Vec::new(),
                    original: None,
                });
            }
            continue;
        }
        if entry.entry_type == "custom_message" {
            if entry.custom_type() == Some("agentMessage")
                && let Some(peer) = peer_message(entry)
            {
                if peer.starts_turn {
                    current_reply = Some(peer.id.clone());
                }
                let content = peer.content.clone();
                messages.push(SessionMessage {
                    id: peer.id.clone(),
                    entry_id: entry.id.clone(),
                    role: SessionMessageRole::Assistant,
                    content: content.clone(),
                    parts: vec![MessagePart::Text {
                        id: peer.id.clone(),
                        content,
                        collapsed: false,
                    }],
                    reply_to: None,
                    error: None,
                    streaming: false,
                    attachments: Vec::new(),
                    mentions: Vec::new(),
                    automation: None,
                    queue_id: None,
                    delivery: None,
                    report: None,
                    peer_message: Some(peer),
                    plugin_context: None,
                    rewritten_by: Vec::new(),
                    original: None,
                });
                continue;
            }
            if entry.custom_type() == Some("subAgentReport")
                && let Some(report) = report(entry)
            {
                messages.push(SessionMessage {
                    id: report.id.clone(),
                    entry_id: entry.id.clone(),
                    role: SessionMessageRole::Assistant,
                    content: report.content.clone(),
                    parts: vec![MessagePart::Text {
                        id: report.id.clone(),
                        content: report.content.clone(),
                        collapsed: false,
                    }],
                    reply_to: None,
                    error: None,
                    streaming: false,
                    attachments: Vec::new(),
                    mentions: Vec::new(),
                    automation: None,
                    queue_id: None,
                    delivery: None,
                    report: Some(report),
                    peer_message: None,
                    plugin_context: None,
                    rewritten_by: Vec::new(),
                    original: None,
                });
            }
            continue;
        }
        let Some(role) = entry.role() else {
            continue;
        };
        if role == "toolResult" {
            continue;
        }
        if role == "user" {
            current_reply = Some(entry.id.clone());
            let metadata = metadata.get(&entry.id);
            let content = metadata
                .and_then(|metadata| metadata.content.clone())
                .unwrap_or_else(|| entry.text_content());
            let rewritten_by = metadata
                .map(|metadata| {
                    metadata
                        .plugin_rewrites
                        .iter()
                        .map(|rewrite| RewriteInfo {
                            plugin_name: rewrite.plugin.name.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let original = metadata.and_then(|metadata| {
                metadata
                    .plugin_rewrites
                    .first()
                    .map(|rewrite| rewrite.original.clone())
            });
            messages.push(SessionMessage {
                id: entry.id.clone(),
                entry_id: entry.id.clone(),
                role: SessionMessageRole::User,
                content,
                parts: Vec::new(),
                reply_to: None,
                error: None,
                streaming: false,
                attachments: metadata
                    .map(|metadata| metadata.attachments.clone())
                    .unwrap_or_default(),
                mentions: metadata
                    .map(|metadata| metadata.mentions.clone())
                    .unwrap_or_default(),
                automation: metadata.and_then(|metadata| metadata.automation.clone()),
                queue_id: metadata.and_then(|metadata| metadata.queue_id.clone()),
                delivery: metadata.and_then(|metadata| metadata.delivery),
                report: None,
                peer_message: None,
                plugin_context: None,
                rewritten_by,
                original,
            });
            continue;
        }
        if role != "assistant" {
            continue;
        }
        let stop_reason = entry
            .message()
            .and_then(|message| message.get("stopReason"))
            .and_then(Value::as_str)
            .unwrap_or("stop");
        if stop_reason == "error" && retried.contains(&entry.id) {
            continue;
        }
        let mut parts = Vec::new();
        if let Some(content) = entry.content().and_then(Value::as_array) {
            for (index, part) in content.iter().enumerate() {
                let Some(part_type) = part.get("type").and_then(Value::as_str) else {
                    continue;
                };
                let id = format!("{}:{index}", entry.id);
                match part_type {
                    "text" => {
                        let text = part
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        if !text.is_empty() {
                            parts.push(MessagePart::Text {
                                id,
                                content: text,
                                collapsed: false,
                            });
                        }
                    }
                    "thinking" => {
                        let thinking =
                            serde_json::from_value::<crate::contracts::PersistedThinking>(
                                part.clone(),
                            )
                            .unwrap_or_else(|_| {
                                crate::contracts::PersistedThinking {
                                    thinking: part
                                        .get("thinking")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_owned(),
                                    duration_ms: part.get("durationMs").and_then(Value::as_u64),
                                }
                            });
                        parts.push(MessagePart::Thinking {
                            id,
                            content: thinking.thinking,
                            collapsed: true,
                            duration_ms: thinking.duration_ms,
                        });
                    }
                    "toolCall" => {
                        let call_id = part
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let name = part
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let arguments = part
                            .get("arguments")
                            .cloned()
                            .unwrap_or_else(|| Value::Object(Default::default()));
                        let result = tool_results.get(&call_id);
                        let status = match result {
                            Some(result) if result.interrupted => ToolStatus::Interrupted,
                            Some(result) if result.failed => ToolStatus::Error,
                            Some(_) => ToolStatus::Success,
                            None => ToolStatus::Interrupted,
                        };
                        parts.push(MessagePart::Tool {
                            id,
                            call: ToolCallView {
                                id: call_id,
                                name,
                                arguments,
                                status,
                                result: result.map(|result| result.text.clone()),
                                question: None,
                            },
                        });
                    }
                    _ => {}
                }
            }
        }
        let error = match stop_reason {
            "error" => Some(
                AppError::builder(types::ErrorCode::from_static("agent.run_failed"))
                    .external_message(
                        entry
                            .message()
                            .and_then(|message| message.get("errorMessage"))
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    )
                    .build(),
            ),
            "aborted" => {
                if parts.is_empty() {
                    None
                } else {
                    Some(AppError::from(AgentError::Cancelled))
                }
            }
            _ => None,
        };
        let content = parts
            .iter()
            .filter_map(|part| match part {
                MessagePart::Text { content, .. } => Some(content.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let reply_to = current_reply.clone();
        let previous = messages.last_mut();
        if let Some(previous) = previous
            && previous.role == SessionMessageRole::Assistant
            && previous.reply_to == reply_to
            && previous.report.is_none()
            && previous.peer_message.is_none()
        {
            previous.parts.extend(parts);
            previous.content = previous
                .parts
                .iter()
                .filter_map(|part| match part {
                    MessagePart::Text { content, .. } => Some(content.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            previous.error = error;
            continue;
        }
        messages.push(SessionMessage {
            id: entry.id.clone(),
            entry_id: entry.id.clone(),
            role: SessionMessageRole::Assistant,
            content,
            parts,
            reply_to,
            error,
            streaming: false,
            attachments: Vec::new(),
            mentions: Vec::new(),
            automation: None,
            queue_id: None,
            delivery: None,
            report: None,
            peer_message: None,
            plugin_context: None,
            rewritten_by: Vec::new(),
            original: None,
        });
    }
    messages.retain(|message| {
        !message.content.trim().is_empty()
            || !message.parts.is_empty()
            || message.error.is_some()
            || !message.attachments.is_empty()
            || !message.mentions.is_empty()
            || message.report.is_some()
            || message.peer_message.is_some()
            || message.plugin_context.is_some()
    });
    messages
}

fn peer_message(entry: &SessionEntry) -> Option<crate::contracts::PeerMessageView> {
    let details = entry.details()?;
    Some(crate::contracts::PeerMessageView {
        id: details.get("id")?.as_str()?.to_owned(),
        from_file: crate::contracts::SessionFile::parse(details.get("fromFile")?.as_str()?).ok()?,
        from_name: details.get("fromName")?.as_str()?.to_owned(),
        to_file: crate::contracts::SessionFile::parse(details.get("toFile")?.as_str()?).ok()?,
        to_name: details.get("toName")?.as_str()?.to_owned(),
        content: entry.text_content(),
        starts_turn: details
            .get("startsTurn")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn report(entry: &SessionEntry) -> Option<ReportView> {
    let details = entry.details()?;
    Some(ReportView {
        id: details
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or(&entry.id)
            .to_owned(),
        parent_file: crate::contracts::SessionFile::parse(details.get("parentFile")?.as_str()?)
            .ok()?,
        file: crate::contracts::SessionFile::parse(details.get("file")?.as_str()?).ok()?,
        name: details.get("name")?.as_str()?.to_owned(),
        content: entry.text_content(),
    })
}

fn error_outcome(error: AgentError) -> RunOutcome {
    match error {
        AgentError::Cancelled => RunOutcome::Cancelled,
        other => RunOutcome::Failed(other),
    }
}

fn turn_tool_signature(calls: &[TurnCall]) -> String {
    calls
        .iter()
        .map(|call| format!("{}:{}", call.name, call.arguments))
        .collect::<Vec<_>>()
        .join("|")
}

fn select_first_kept_entry(
    branch: &[&SessionEntry],
    pruned: &HashSet<String>,
    budget: &ContextBudget,
    transcript_tokens: u64,
) -> Option<String> {
    if branch.len() < 2 || !budget.is_enabled() {
        return None;
    }
    let target = budget.tail_tokens(transcript_tokens).max(1);
    let half = transcript_tokens / 2;
    let mut suffix = Vec::with_capacity(branch.len() + 1);
    suffix.push(0u64);
    for entry in branch.iter().rev() {
        let next = suffix.last().copied().unwrap_or_default()
            + estimate_entry_tokens_projected(entry, pruned);
        suffix.push(next);
    }
    suffix.reverse();
    let valid_cut = |index: usize| match branch[index].role() {
        Some("user") | Some("assistant") => true,
        _ => false,
    };
    let first_message = branch
        .iter()
        .position(|entry| matches!(entry.role(), Some("user") | Some("assistant")))?;
    let candidates = (first_message + 1..branch.len())
        .filter(|&index| valid_cut(index))
        .collect::<Vec<_>>();
    let within_half = candidates
        .iter()
        .copied()
        .filter(|&index| suffix[index] <= half)
        .collect::<Vec<_>>();
    let mut index = if within_half.is_empty() {
        *candidates.last()?
    } else {
        within_half
            .iter()
            .rev()
            .find(|&&index| suffix[index] >= target)
            .copied()
            .unwrap_or(within_half[0])
    };
    let users = branch
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.role() == Some("user"))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if users.len() >= 2 {
        let second_last = users[users.len() - 2];
        if second_last > first_message && suffix[second_last] <= half && valid_cut(second_last) {
            index = index.min(second_last);
        }
    }
    while index < branch.len() {
        if valid_cut(index) && (suffix[index] <= half || within_half.is_empty()) {
            return Some(branch[index].id.clone());
        }
        index += 1;
    }
    None
}

#[cfg(test)]
fn entry_has_tool_calls(entry: &SessionEntry) -> bool {
    entry
        .content()
        .and_then(Value::as_array)
        .is_some_and(|blocks| {
            blocks.iter().any(|block| {
                block
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|value| value == "toolCall" || value == "tool_use")
            })
        })
}

fn compaction_active_entries<'a>(
    document: &'a SessionDocument,
    branch: &'a [&'a SessionEntry],
    excluded_message_id: Option<&str>,
) -> Vec<&'a SessionEntry> {
    let mut retried: HashSet<String> = branch
        .iter()
        .filter(|entry| entry.custom_type() == Some("openflowRetriedMessage"))
        .filter_map(|entry| entry.data()?.get("messageId")?.as_str().map(str::to_owned))
        .collect();
    if let Some(message_id) = excluded_message_id {
        retried.insert(message_id.to_owned());
    }
    active_branch_slice(document, branch)
        .iter()
        .copied()
        .filter(|entry| entry.entry_type != "compaction")
        .filter(|entry| {
            !(entry.role() == Some("assistant")
                && entry
                    .message()
                    .and_then(|message| message.get("stopReason"))
                    .and_then(Value::as_str)
                    == Some("error")
                && retried.contains(&entry.id))
        })
        .collect()
}

#[cfg(test)]
mod compaction_tests {
    use serde_json::json;

    use super::*;

    fn append_path(document: &mut SessionDocument) -> Vec<String> {
        let timestamp = "2026-01-01T00:00:00.000Z";
        let mut ids = Vec::new();
        ids.push(
            document
                .append_message("user", Value::String("start".to_owned()), timestamp)
                .expect("user"),
        );
        ids.push(
            document
                .append_message_map(
                    json!({
                        "role": "assistant",
                        "content": [{"type": "toolCall", "id": "call-1", "name": "exec_command", "arguments": {}}],
                    })
                    .as_object()
                    .expect("assistant")
                    .clone(),
                    timestamp,
                )
                .expect("call"),
        );
        ids.push(
            document
                .append_message_map(
                    json!({"role": "toolResult", "toolCallId": "call-1", "content": "ok"})
                        .as_object()
                        .expect("tool")
                        .clone(),
                    timestamp,
                )
                .expect("result"),
        );
        ids.push(
            document
                .append_message("user", Value::String("next".to_owned()), timestamp)
                .expect("user"),
        );
        ids.push(
            document
                .append_message_map(
                    json!({
                        "role": "assistant",
                        "content": [{"type": "toolCall", "id": "call-2", "name": "exec_command", "arguments": {}}],
                    })
                    .as_object()
                    .expect("assistant")
                    .clone(),
                    timestamp,
                )
                .expect("call"),
        );
        ids.push(
            document
                .append_message_map(
                    json!({"role": "toolResult", "toolCallId": "call-2", "content": "ok"})
                        .as_object()
                        .expect("tool")
                        .clone(),
                    timestamp,
                )
                .expect("result"),
        );
        ids.push(
            document
                .append_message("user", Value::String("more".to_owned()), timestamp)
                .expect("user"),
        );
        ids.push(
            document
                .append_message("assistant", Value::String("done".to_owned()), timestamp)
                .expect("assistant"),
        );
        ids
    }

    #[test]
    fn compaction_boundary_moves_before_tool_call_pair() {
        let mut document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        append_path(&mut document);
        let branch = document.branch();
        assert_eq!(branch.len(), 8);
        assert!(entry_has_tool_calls(branch[4]));
        let tokens = branch
            .iter()
            .map(|entry| estimate_entry_tokens(entry))
            .sum::<u64>();
        let budget = ContextBudget::new(100_000, 4_096);
        let first_kept =
            select_first_kept_entry(&branch, &HashSet::new(), &budget, tokens).expect("boundary");
        let kept_start = branch
            .iter()
            .position(|entry| entry.id == first_kept)
            .expect("kept start");
        assert!(kept_start >= 3);
        assert!(matches!(
            branch[kept_start].role(),
            Some("user") | Some("assistant")
        ));
        if entry_has_tool_calls(branch[kept_start]) {
            assert!(matches!(branch[kept_start + 1].role(), Some("toolResult")));
        }
        let kept = branch[kept_start..]
            .iter()
            .map(|entry| estimate_entry_tokens(entry))
            .sum::<u64>();
        assert!(kept <= tokens / 2);
    }

    #[test]
    fn compaction_boundary_accepts_assistant_tool_calls_in_one_user_turn() {
        let mut document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:00.000Z";
        document
            .append_message("user", Value::String("start".to_owned()), timestamp)
            .expect("user");
        for index in 0..4 {
            document
                .append_message_map(
                    json!({
                        "role": "assistant",
                        "content": [{
                            "type": "toolCall",
                            "id": format!("call-{index}"),
                            "name": "exec_command",
                            "arguments": {"value": "x".repeat(2_000)},
                        }],
                    })
                    .as_object()
                    .expect("assistant")
                    .clone(),
                    timestamp,
                )
                .expect("call");
            document
                .append_message_map(
                    json!({
                        "role": "toolResult",
                        "toolCallId": format!("call-{index}"),
                        "content": "ok",
                    })
                    .as_object()
                    .expect("tool")
                    .clone(),
                    timestamp,
                )
                .expect("result");
        }
        let branch = document.branch();
        let tokens = branch
            .iter()
            .map(|entry| estimate_entry_tokens(entry))
            .sum::<u64>();
        let budget = ContextBudget::new(100_000, 4_096);
        let first_kept =
            select_first_kept_entry(&branch, &HashSet::new(), &budget, tokens).expect("boundary");
        let kept_start = branch
            .iter()
            .position(|entry| entry.id == first_kept)
            .expect("kept start");
        assert!(kept_start >= 1);
        assert_eq!(branch[kept_start].role(), Some("assistant"));
        assert!(entry_has_tool_calls(branch[kept_start]));
        assert_eq!(branch[kept_start + 1].role(), Some("toolResult"));
    }

    #[test]
    fn select_first_kept_entry_never_cuts_at_first_message_after_leading_metadata() {
        let mut document = SessionDocument::new(
            "s-meta".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "/tmp".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:01.000Z";
        document
            .append_custom(
                "openflowProjectContext",
                json!({"payload": "x".repeat(40_000)}),
                timestamp,
            )
            .expect("custom");
        let first_user = document
            .append_message("user", Value::String("first user".to_owned()), timestamp)
            .expect("u1");
        document
            .append_message(
                "assistant",
                Value::String("first reply".to_owned()),
                timestamp,
            )
            .expect("a1");
        document
            .append_message("user", Value::String("second user".to_owned()), timestamp)
            .expect("u2");
        document
            .append_message(
                "assistant",
                Value::String("second reply".to_owned()),
                timestamp,
            )
            .expect("a2");
        let branch = document.branch();
        let tokens = branch
            .iter()
            .map(|entry| estimate_entry_tokens(entry))
            .sum::<u64>();
        let budget = ContextBudget::new(100_000, 4_096);
        let first_kept =
            select_first_kept_entry(&branch, &HashSet::new(), &budget, tokens).expect("boundary");
        assert_ne!(first_kept, first_user);
        let kept_start = branch
            .iter()
            .position(|entry| entry.id == first_kept)
            .expect("kept start");
        assert!(kept_start > 1);
        assert!(
            branch[..kept_start]
                .iter()
                .any(|entry| entry.id == first_user)
        );
    }

    #[test]
    fn context_budget_thresholds_follow_the_effective_session_window() {
        let auto = ContextBudget::for_session(1_000_000, 128_000, ContextLimit::Auto);
        assert_eq!(auto.context_window, 400_000);
        assert_eq!(auto.max_output_tokens, 128_000);
        assert_eq!(auto.output_floor, 32_000);
        assert_eq!(auto.buffer, 16_000);
        assert_eq!(auto.input_budget, 368_000);
        assert_eq!(auto.compact_at, 352_000);
        assert_eq!(auto.prune_at, 246_400);
        assert_eq!(auto.summary_output_tokens(), 16_000);
        assert_eq!(auto.tail_tokens(1_000_000), 32_000);
        assert_eq!(auto.tail_tokens(40_000), 20_000);
        assert_eq!(auto.protect_tokens(0), 36_800);
        assert_eq!(auto.min_reclaim_tokens(), 18_400);

        let model_max = ContextBudget::for_session(1_000_000, 128_000, ContextLimit::ModelMax);
        assert_eq!(model_max.context_window, 1_000_000);
        assert_eq!(model_max.compact_at, 952_000);

        let medium = ContextBudget::for_session(200_000, 64_000, ContextLimit::ModelMax);
        assert_eq!(medium.compact_at, 152_000);

        let small = ContextBudget::for_session(32_000, 8_000, ContextLimit::ModelMax);
        assert_eq!(small.compact_at, 20_800);
        assert_eq!(small.prune_at, 14_560);

        let tiny = ContextBudget::for_session(8_000, 8_000, ContextLimit::ModelMax);
        assert_eq!(tiny.compact_at, 5_200);

        let below = ContextBudget::for_session(31_999, 8_000, ContextLimit::ModelMax);
        let at = ContextBudget::for_session(32_000, 8_000, ContextLimit::ModelMax);
        assert!(at.compact_at.abs_diff(below.compact_at) <= 1);

        assert_eq!(ContextBudget::new(0, 4_096).input_budget, 0);
    }

    #[test]
    fn request_output_tokens_respects_the_output_floor_and_the_physical_window() {
        let auto = ContextBudget::for_session(1_000_000, 128_000, ContextLimit::Auto);
        assert_eq!(auto.request_output_tokens(10_000, 1_000_000), 128_000);
        assert_eq!(auto.request_output_tokens(300_000, 1_000_000), 84_000);
        assert_eq!(auto.request_output_tokens(390_000, 1_000_000), 32_000);

        let narrow = ContextBudget::for_session(100_000, 4_096, ContextLimit::Auto);
        assert_eq!(narrow.request_output_tokens(99_900, 100_000), 1);
    }

    #[test]
    fn compaction_breaker_pauses_after_three_failures_and_resets_on_success() {
        let mut failures = CompactionFailures::default();
        failures.record("provider", "model", 400_000, false);
        failures.record("provider", "model", 400_000, false);
        assert!(!failures.paused("provider", "model", 400_000));
        failures.record("provider", "model", 400_000, false);
        assert!(failures.paused("provider", "model", 400_000));
        assert!(!failures.paused("provider", "other", 400_000));

        failures.record("provider", "other", 400_000, false);
        assert!(!failures.paused("provider", "other", 400_000));
        failures.record("provider", "other", 400_000, false);
        failures.record("provider", "other", 400_000, false);
        assert!(failures.paused("provider", "other", 400_000));

        failures.record("provider", "other", 400_000, true);
        assert!(!failures.paused("provider", "other", 400_000));
    }

    #[test]
    fn prompt_tokens_follow_the_wire_protocol() {
        let usage = providers::TokenUsage::new(1_000, 200, 300, 50);
        assert_eq!(
            prompt_tokens(&usage, providers::Protocol::AnthropicMessages),
            1_350
        );
        assert_eq!(
            prompt_tokens(&usage, providers::Protocol::OpenAiCompletions),
            1_000
        );
        assert_eq!(fallback_prompt_tokens(&usage, "Anthropic"), 1_350);
        assert_eq!(fallback_prompt_tokens(&usage, "custom"), 1_000);
    }

    #[test]
    fn context_usage_ignores_usage_from_before_compaction_or_prune() {
        let mut document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:00.000Z";
        document
            .append_message("user", Value::String("hello".to_owned()), timestamp)
            .expect("user");
        let anchor = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "hi"}],
                    "provider": "provider",
                    "model": "model",
                    "usage": {"input": 80_000, "output": 1_000, "cacheRead": 0, "cacheWrite": 0},
                    "stopReason": "stop"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("anchor");
        let budget = ContextBudget::new(100_000, 4_096);
        let usage = compute_context(
            &document,
            budget,
            Some(providers::Protocol::OpenAiCompletions),
            "provider",
            "model",
            100_000,
            ContextLimit::Auto,
            0,
        )
        .expect("usage");
        assert_eq!(usage.tokens, 81_000);
        assert_eq!(usage.context_window, 100_000);
        assert_eq!(usage.model_context_window, 100_000);
        assert_eq!(usage.session_context_limit, ContextLimit::Auto);
        assert_eq!(usage.compact_at, 85_904);
        assert!((usage.percent - 81.0).abs() < 1e-9);

        document
            .append_compaction("summary", &anchor, 81_000, None, None, timestamp)
            .expect("compaction");
        let usage = compute_context(
            &document,
            budget,
            Some(providers::Protocol::OpenAiCompletions),
            "provider",
            "model",
            100_000,
            ContextLimit::Auto,
            0,
        )
        .expect("usage");
        assert!(usage.tokens < 10_000, "stale usage: {}", usage.tokens);

        let mut document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        let tool = document
            .append_message_map(
                json!({
                    "role": "toolResult",
                    "toolCallId": "call-1",
                    "toolName": "exec_command",
                    "content": [{"type": "text", "text": "x".repeat(80_000)}]
                })
                .as_object()
                .expect("tool")
                .clone(),
                timestamp,
            )
            .expect("tool");
        document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "done"}],
                    "provider": "provider",
                    "model": "model",
                    "usage": {"input": 80_000, "output": 1_000, "cacheRead": 0, "cacheWrite": 0},
                    "stopReason": "stop"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("anchor");
        document
            .append_custom(
                "openflowToolPrune",
                json!({"entryIds": [tool], "tokens": 20_000}),
                timestamp,
            )
            .expect("prune");
        let usage = compute_context(
            &document,
            budget,
            Some(providers::Protocol::OpenAiCompletions),
            "provider",
            "model",
            100_000,
            ContextLimit::Auto,
            0,
        )
        .expect("usage");
        assert!(usage.tokens < 10_000, "stale usage: {}", usage.tokens);
    }

    #[test]
    fn context_usage_prefers_measured_tokens_and_uses_the_effective_window() {
        let mut document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:00.000Z";
        document
            .append_message("user", Value::String("x".repeat(400_000)), timestamp)
            .expect("user");
        document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "hi"}],
                    "provider": "provider",
                    "model": "model",
                    "usage": {"input": 12_000, "output": 1_000, "cacheRead": 0, "cacheWrite": 0},
                    "stopReason": "stop"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("assistant");
        let budget = ContextBudget::for_session(1_000_000, 4_096, ContextLimit::Custom(64_000));
        let usage = compute_context(
            &document,
            budget,
            Some(providers::Protocol::OpenAiCompletions),
            "provider",
            "model",
            1_000_000,
            ContextLimit::Custom(64_000),
            999_999,
        )
        .expect("usage");
        assert_eq!(usage.tokens, 13_000);
        assert_eq!(usage.context_window, 64_000);
        assert_eq!(usage.model_context_window, 1_000_000);
        assert_eq!(usage.session_context_limit, ContextLimit::Custom(64_000));
        assert_eq!(usage.input_budget, 59_904);
        assert_eq!(usage.compact_at, 53_504);
        assert!((usage.percent - 20.3125).abs() < 1e-9);
        assert_eq!(usage.context_window.saturating_sub(usage.tokens), 51_000);
    }

    #[test]
    fn session_context_limit_clamps_minimum_and_model_window() {
        let clamped = ContextBudget::for_session(100_000, 4_096, ContextLimit::Custom(4_000));
        assert_eq!(clamped.context_window, 8_000);
        let lower = ContextBudget::for_session(100_000, 4_096, ContextLimit::Custom(64_000));
        assert_eq!(lower.context_window, 64_000);
        let higher = ContextBudget::for_session(100_000, 4_096, ContextLimit::Custom(200_000));
        assert_eq!(higher.context_window, 100_000);
        let unknown = ContextBudget::for_session(0, 4_096, ContextLimit::Custom(64_000));
        assert_eq!(unknown.context_window, 64_000);
        let default = ContextBudget::for_session(100_000, 4_096, ContextLimit::Auto);
        assert_eq!(default.context_window, 100_000);
        let capped = ContextBudget::for_session(1_000_000, 4_096, ContextLimit::Auto);
        assert_eq!(capped.context_window, 400_000);
        let model_max = ContextBudget::for_session(1_000_000, 4_096, ContextLimit::ModelMax);
        assert_eq!(model_max.context_window, 1_000_000);
    }

    #[test]
    fn pruned_tool_result_text_keeps_a_short_skeleton() {
        let mut document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        document
            .append_message_map(
                json!({
                    "role": "toolResult",
                    "toolCallId": "call-1",
                    "toolName": "exec_command",
                    "isError": true,
                    "content": [{"type": "text", "text": "first line\nsecond line"}],
                })
                .as_object()
                .expect("tool")
                .clone(),
                "2026-01-01T00:00:00.000Z",
            )
            .expect("result");
        let branch = document.branch();
        let text = crate::context::pruned_tool_result_text(branch[0]);
        assert!(text.contains("exec_command"));
        assert!(text.contains("first line"));
        assert!(!text.contains("second line"));
        assert!(text.contains("The call failed"));
        assert!(text.contains("session record"));
    }

    #[test]
    fn compaction_active_entries_excludes_committed_and_uncommitted_retried_errors() {
        let mut document = SessionDocument::new(
            "session".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "workspace".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:00.000Z";
        let user_id = document
            .append_message("user", Value::String("hello".to_owned()), timestamp)
            .expect("user");
        let committed_err = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "partial 1"}],
                    "stopReason": "error"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("committed err");
        document
            .append_custom(
                "openflowRetriedMessage",
                json!({ "messageId": committed_err }),
                timestamp,
            )
            .expect("retried marker");
        let uncommitted_err = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "partial 2"}],
                    "stopReason": "error"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("uncommitted err");
        let kept_err = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "unretried err"}],
                    "stopReason": "error"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("kept err");
        let normal_assistant = document
            .append_message_map(
                json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": "ok"}],
                    "stopReason": "stop"
                })
                .as_object()
                .expect("assistant")
                .clone(),
                timestamp,
            )
            .expect("normal");
        document
            .append_compaction("summary", &user_id, 10, None, None, timestamp)
            .expect("compaction");

        let branch = document.branch();
        let active = compaction_active_entries(&document, &branch, Some(&uncommitted_err));
        let ids: Vec<&str> = active.iter().map(|entry| entry.id.as_str()).collect();
        assert!(ids.contains(&user_id.as_str()));
        assert!(!ids.contains(&committed_err.as_str()));
        assert!(!ids.contains(&uncommitted_err.as_str()));
        assert!(ids.contains(&kept_err.as_str()));
        assert!(ids.contains(&normal_assistant.as_str()));
        assert!(active.iter().all(|entry| entry.entry_type != "compaction"));
    }

    #[test]
    fn active_branch_slice_starts_after_a_deleted_anchor_and_skips_legacy_windows() {
        let mut document = SessionDocument::new(
            "session".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "workspace".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:00.000Z";
        document
            .append_message("user", Value::String("before".to_owned()), timestamp)
            .expect("before");
        let kept = document
            .append_message("assistant", Value::String("kept".to_owned()), timestamp)
            .expect("kept");
        document
            .append_message("user", Value::String("after".to_owned()), timestamp)
            .expect("after");
        document
            .append_compaction("summary", &kept, 10, None, None, timestamp)
            .expect("compaction");
        document
            .append_custom("openflowDeleted", json!({"entryIds": [kept]}), timestamp)
            .expect("delete anchor");
        let branch = document.branch();
        let active = active_branch_slice(&document, &branch);
        let texts: Vec<String> = active.iter().map(|entry| entry.text_content()).collect();
        assert!(!texts.iter().any(|text| text == "kept"));
        assert_eq!(texts.first().map(String::as_str), Some("after"));

        let mut legacy = SessionDocument::new(
            "session".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "workspace".to_owned(),
        );
        legacy
            .append_message("user", Value::String("hello".to_owned()), timestamp)
            .expect("user");
        legacy
            .append_entry(
                json!({
                    "timestamp": timestamp,
                    "replacement": [{"role": "user", "content": "summary"}],
                    "tokensBefore": 10,
                })
                .as_object()
                .expect("legacy")
                .clone(),
            )
            .expect("legacy compaction");
        let branch = legacy.branch();
        assert!(active_branch_slice(&legacy, &branch).is_empty());
    }

    #[test]
    fn active_token_estimate_counts_only_the_latest_compaction_summary() {
        let mut document = SessionDocument::new(
            "session".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "workspace".to_owned(),
        );
        let timestamp = "2026-01-01T00:00:00.000Z";
        let user = document
            .append_message("user", Value::String("kept".to_owned()), timestamp)
            .expect("user");
        document
            .append_compaction("early summary", &user, 10, None, None, timestamp)
            .expect("first compaction");
        document
            .append_compaction(
                "latest summary with more detail",
                &user,
                20,
                None,
                None,
                timestamp,
            )
            .expect("second compaction");
        let branch = document.branch();
        let active = active_branch_slice(&document, &branch);
        assert_eq!(
            active
                .iter()
                .filter(|entry| entry.entry_type == "compaction")
                .count(),
            2
        );
        let pruned = pruned_entry_ids(&branch);
        let latest_compaction = branch
            .iter()
            .rev()
            .find(|entry| entry.entry_type == "compaction")
            .expect("latest compaction");
        let expected = branch
            .iter()
            .filter(|entry| entry.entry_type != "compaction")
            .map(|entry| estimate_entry_tokens(entry))
            .sum::<u64>()
            + estimate_entry_tokens(latest_compaction);
        assert_eq!(estimate_active_tokens(active, &pruned), expected);
    }
}

#[cfg(test)]
mod run_control_tests {
    use super::*;
    use crate::contracts::{SessionFile, SessionRevision, WorkspaceId};

    #[test]
    fn old_run_finish_does_not_clobber_newer_active_run() {
        let handle = SessionHandle::new(
            WorkspaceId::new(),
            SessionFile::new(),
            types::SessionId::new(),
        );
        let document = new_session_document(
            "session".to_owned(),
            "/tmp/workspace".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
        );
        let state = Arc::new(SessionState::new(
            handle,
            document,
            Some(SessionRevision::from_host("revision-1")),
            crate::contracts::DEFAULT_EVENT_CAPACITY,
        ));
        let old_id = types::RunId::new();
        let new_id = types::RunId::new();
        let old_control = Arc::new(RunControl::new(old_id, &state));
        let new_control = Arc::new(RunControl::new(new_id.clone(), &state));
        *state
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ActiveRun {
            run_id: new_id.clone(),
            control: new_control.clone(),
            scheduled: false,
            source: RunSource::User,
            context_window: 0,
            plugin_context_built: AtomicBool::new(false),
        });
        old_control.finish(RunOutcome::Completed);
        assert!(
            state
                .terminal
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_none()
        );
        assert_eq!(state.active_run_id(), Some(new_id));
        new_control.finish(RunOutcome::Completed);
        assert!(matches!(
            state
                .terminal
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_ref(),
            Some(RunOutcome::Completed)
        ));
        assert!(state.active_run_id().is_none());
        let late_old = Arc::new(RunControl::new(types::RunId::new(), &state));
        late_old.finish(RunOutcome::Failed(AgentError::RunFailed));
        assert!(matches!(
            state
                .terminal
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_ref(),
            Some(RunOutcome::Completed)
        ));
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    #[test]
    fn builtin_tool_names_follow_the_scope_table() {
        assert!(builtin_tool_names(ToolScope::PromptHelp).is_empty());
        assert_eq!(
            builtin_tool_names(ToolScope::Main),
            &[
                "exec_command",
                "write_stdin",
                "apply_patch",
                "view_image",
                "tool_search",
                "update_plan",
                "exit_plan_mode",
                "getGoal",
                "updateGoal",
                "spawn_agent",
                "send_message",
                "followup_task",
                "wait_agent",
                "interrupt_agent",
                "stop_agent",
                "list_agents",
                "manageAutomation",
                "memory_list",
                "memory_read",
                "memory_search",
                "memory_save",
                "memory_delete",
            ]
        );
        assert_eq!(
            builtin_tool_names(ToolScope::Child),
            &[
                "exec_command",
                "write_stdin",
                "apply_patch",
                "view_image",
                "tool_search",
                "update_plan",
                "spawn_agent",
                "send_message",
                "followup_task",
                "wait_agent",
                "interrupt_agent",
                "stop_agent",
                "list_agents",
                "report",
                "memory_list",
                "memory_read",
                "memory_search",
            ]
        );
        assert_eq!(
            builtin_tool_names(ToolScope::Scheduled),
            &[
                "exec_command",
                "write_stdin",
                "apply_patch",
                "view_image",
                "tool_search",
                "update_plan",
                "exit_plan_mode",
                "getGoal",
                "updateGoal",
                "spawn_agent",
                "send_message",
                "followup_task",
                "wait_agent",
                "interrupt_agent",
                "stop_agent",
                "list_agents",
                "memory_list",
                "memory_read",
                "memory_search",
                "memory_save",
            ]
        );
        assert!(builtin_tool_names(ToolScope::Temporary).is_empty());
    }
}

#[cfg(test)]
mod session_lifecycle_tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use futures::future::BoxFuture;
    use futures::stream;

    use super::*;
    use crate::contracts::{
        AgentDependencies, AttachmentStore, AutomationLease, AutomationRevision,
        AutomationSnapshot, AutomationStore, Clock, HostEnvironment, ImageInput, ImageReference,
        InternalRun, MentionMedia, ModelEvents, ModelResolveRequest, ModelResolver, ModelStream,
        PromptResources, QuestionAnswer, QuestionRequest, QuestionSink, RemoteTeamPort,
        RemoteTeamReply, RemoteTeamRequest, RunAdmission, RunCompletion, SessionFile,
        SessionListing, SessionRevision, SessionStore, SkillCatalog, StoredSession, TeamCatalog,
        TeamDefinition, TeamSummary, Tool, ToolProvider, ToolRequest, WorkspaceId,
    };

    type StoredFiles = HashMap<(String, String), (Vec<u8>, String)>;

    struct TestSessions {
        files: Mutex<StoredFiles>,
        revision: AtomicU64,
        creates: AtomicU64,
        replaces: AtomicU64,
    }

    impl TestSessions {
        fn new() -> Self {
            Self {
                files: Mutex::new(HashMap::new()),
                revision: AtomicU64::new(1),
                creates: AtomicU64::new(0),
                replaces: AtomicU64::new(0),
            }
        }

        fn next_revision(&self) -> SessionRevision {
            SessionRevision::from_host(format!(
                "rev-{}",
                self.revision.fetch_add(1, Ordering::SeqCst)
            ))
        }

        fn create_count(&self) -> u64 {
            self.creates.load(Ordering::SeqCst)
        }

        fn replace_count(&self) -> u64 {
            self.replaces.load(Ordering::SeqCst)
        }

        fn file_count(&self) -> usize {
            self.files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len()
        }

        fn bytes(&self, workspace: &WorkspaceId, file: &SessionFile) -> Vec<u8> {
            self.files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
                .map(|(bytes, _)| bytes.clone())
                .unwrap_or_default()
        }
    }

    impl SessionStore for TestSessions {
        fn list(
            &self,
            workspace: WorkspaceId,
        ) -> BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
            let listings = {
                let files = self
                    .files
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                files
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
                    .collect::<Vec<_>>()
            };
            Box::pin(async move { Ok(listings) })
        }

        fn load(
            &self,
            workspace: WorkspaceId,
            file: SessionFile,
        ) -> BoxFuture<'_, Result<StoredSession, AgentError>> {
            let stored = self
                .files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&(workspace.as_str().to_owned(), file.as_str().to_owned()))
                .cloned();
            Box::pin(async move {
                let (bytes, revision) = stored.ok_or(AgentError::SessionNotFound)?;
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
        ) -> BoxFuture<'_, Result<SessionRevision, AgentError>> {
            self.creates.fetch_add(1, Ordering::SeqCst);
            let revision = self.next_revision();
            let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
            let mut files = self
                .files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if files.contains_key(&key) {
                return Box::pin(async { Err(AgentError::SessionWriteConflict) });
            }
            files.insert(key, (bytes, revision.as_str().to_owned()));
            Box::pin(async move { Ok(revision) })
        }

        fn replace(
            &self,
            workspace: WorkspaceId,
            file: SessionFile,
            expected: SessionRevision,
            bytes: Vec<u8>,
        ) -> BoxFuture<'_, Result<SessionRevision, AgentError>> {
            self.replaces.fetch_add(1, Ordering::SeqCst);
            let revision = self.next_revision();
            let key = (workspace.as_str().to_owned(), file.as_str().to_owned());
            let mut files = self
                .files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some((stored, current)) = files.get_mut(&key) else {
                return Box::pin(async { Err(AgentError::SessionNotFound) });
            };
            if current != expected.as_str() {
                return Box::pin(async { Err(AgentError::SessionWriteConflict) });
            }
            *stored = bytes;
            *current = revision.as_str().to_owned();
            Box::pin(async move { Ok(revision) })
        }
    }

    struct NoAttachments;

    impl AttachmentStore for NoAttachments {
        fn snapshot_media(
            &self,
            _workspace: WorkspaceId,
            source: MentionMedia,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<MentionMedia, AgentError>> {
            Box::pin(async move { Ok(source) })
        }

        fn read(
            &self,
            _workspace: WorkspaceId,
            _reference: ImageReference,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
            Box::pin(async { Err(AgentError::AttachmentInvalid) })
        }

        fn publish(
            &self,
            _workspace: WorkspaceId,
            _image: ImageInput,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<ImageReference, AgentError>> {
            Box::pin(async { Err(AgentError::AttachmentInvalid) })
        }
    }

    struct NoQuestions;

    impl QuestionSink for NoQuestions {
        fn ask(
            &self,
            _request: QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
            Box::pin(async { Err(AgentError::QuestionInvalid) })
        }
    }

    struct EmptySkills;

    impl SkillCatalog for EmptySkills {
        fn load(
            &self,
            _workspace: WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<PromptResources, AgentError>> {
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
        ) -> BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn load(
            &self,
            _workspace: WorkspaceId,
            _team_id: String,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<TeamDefinition, AgentError>> {
            Box::pin(async { Ok(TeamDefinition::default()) })
        }

        fn write_resource(
            &self,
            _workspace: WorkspaceId,
            _team_id: String,
            _path: String,
            _content: String,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct NoRemoteTeams;

    impl RemoteTeamPort for NoRemoteTeams {
        fn send<'a>(
            &'a self,
            _request: RemoteTeamRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
            Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
        }
    }

    struct NoAdmission;

    impl RunAdmission for NoAdmission {
        fn bind(
            &self,
            _run: InternalRun,
            _completion: RunCompletion,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct NoAutomations;

    struct NoLease;

    impl AutomationStore for NoAutomations {
        fn claim_scheduler(&self) -> BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
            Box::pin(async { Ok(Box::new(NoLease) as Box<dyn AutomationLease>) })
        }

        fn load(&self) -> BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
            Box::pin(async {
                Ok(AutomationSnapshot {
                    bytes: None,
                    revision: AutomationRevision::from_host("0"),
                })
            })
        }

        fn workspace_for_directory(
            &self,
            _directory: &str,
        ) -> BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
            Box::pin(async { Ok(None) })
        }
    }

    impl AutomationLease for NoLease {
        fn replace<'lease>(
            &'lease self,
            _expected: &'lease AutomationRevision,
            _bytes: &'lease [u8],
        ) -> BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
            Box::pin(async { Ok(AutomationRevision::from_host("1")) })
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn wall_time_ms(&self) -> i64 {
            1_767_225_600_000
        }

        fn sleep(
            &self,
            _duration: Duration,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    struct NoTools;

    impl ToolProvider for NoTools {
        fn tools<'a>(
            &'a self,
            _request: ToolRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    struct NoModelResolver;

    impl ModelResolver for NoModelResolver {
        fn resolve<'a>(
            &'a self,
            _request: ModelResolveRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<ModelSelection, AgentError>> {
            Box::pin(async { Err(AgentError::ModelUnavailable) })
        }
    }

    #[derive(Clone)]
    enum TitleMode {
        Reply(String),
        Fail,
        Blocked {
            reply: String,
            started: Arc<tokio::sync::Notify>,
            release: Arc<tokio::sync::Notify>,
        },
    }

    struct TestModel {
        title_mode: TitleMode,
        title_calls: AtomicU64,
        title_requests: Mutex<Vec<providers::TextRequest>>,
    }

    impl TestModel {
        fn new(title_mode: TitleMode) -> Self {
            Self {
                title_mode,
                title_calls: AtomicU64::new(0),
                title_requests: Mutex::new(Vec::new()),
            }
        }

        fn title_calls(&self) -> u64 {
            self.title_calls.load(Ordering::SeqCst)
        }

        fn title_requests(&self) -> Vec<providers::TextRequest> {
            self.title_requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    fn title_stream(text: String) -> ModelEvents {
        let events = vec![
            Ok(providers::TextEvent::TextDelta {
                block_id: "title".to_owned(),
                text,
            }),
            Ok(providers::TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            }),
        ];
        Box::pin(stream::iter(events))
    }

    impl ModelStream for TestModel {
        fn stream(
            &self,
            _selection: ModelSelection,
            request: providers::TextRequest,
            cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
            if request.max_output_tokens == Some(SESSION_TITLE_MAX_OUTPUT_TOKENS) {
                self.title_calls.fetch_add(1, Ordering::SeqCst);
                self.title_requests
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(request);
                let mode = self.title_mode.clone();
                return Box::pin(async move {
                    if cancel.is_cancelled() {
                        return Err(providers::ProviderError::Cancelled);
                    }
                    match mode {
                        TitleMode::Reply(text) => Ok(title_stream(text)),
                        TitleMode::Fail => Err(providers::ProviderError::Cancelled),
                        TitleMode::Blocked {
                            reply,
                            started,
                            release,
                        } => {
                            started.notify_one();
                            release.notified().await;
                            Ok(title_stream(reply))
                        }
                    }
                });
            }
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(providers::ProviderError::Cancelled);
                }
                let events = vec![
                    Ok(providers::TextEvent::TextDelta {
                        block_id: "main".to_owned(),
                        text: "reply".to_owned(),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::Stop,
                    }),
                ];
                Ok(Box::pin(stream::iter(events)) as ModelEvents)
            })
        }
    }

    struct CompactionModel {
        summary: String,
        finish: providers::FinishReason,
        requests: Mutex<Vec<providers::TextRequest>>,
    }

    impl CompactionModel {
        fn new(summary: impl Into<String>, finish: providers::FinishReason) -> Self {
            Self {
                summary: summary.into(),
                finish,
                requests: Mutex::new(Vec::new()),
            }
        }

        fn requests(&self) -> Vec<providers::TextRequest> {
            self.requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    impl ModelStream for CompactionModel {
        fn stream(
            &self,
            _selection: ModelSelection,
            request: providers::TextRequest,
            cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
            if request.system.as_deref() == Some(crate::compaction::SYSTEM_PROMPT) {
                self.requests
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(request);
                let events = vec![
                    Ok(providers::TextEvent::TextDelta {
                        block_id: "summary".to_owned(),
                        text: self.summary.clone(),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: self.finish.clone(),
                    }),
                ];
                return Box::pin(async move {
                    if cancel.is_cancelled() {
                        return Err(providers::ProviderError::Cancelled);
                    }
                    Ok(Box::pin(stream::iter(events)) as ModelEvents)
                });
            }
            Box::pin(async {
                let events = vec![
                    Ok(providers::TextEvent::TextDelta {
                        block_id: "main".to_owned(),
                        text: "reply".to_owned(),
                    }),
                    Ok(providers::TextEvent::Finished {
                        reason: providers::FinishReason::Stop,
                    }),
                ];
                Ok(Box::pin(stream::iter(events)) as ModelEvents)
            })
        }
    }

    fn dependencies(model: Arc<dyn ModelStream>, sessions: Arc<TestSessions>) -> AgentDependencies {
        AgentDependencies::new(
            model,
            Arc::new(NoModelResolver),
            sessions,
            Arc::new(NoAttachments),
            Arc::new(NoQuestions),
            Arc::new(EmptySkills),
            Arc::new(EmptyTeams),
            Arc::new(NoRemoteTeams),
            Arc::new(NoAdmission),
            Arc::new(NoAutomations),
            Arc::new(FixedClock),
            Arc::new(NoTools),
        )
        .with_environment(HostEnvironment {
            platform: "test".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        })
    }

    fn test_workspace() -> WorkspaceId {
        WorkspaceId::parse("/tmp/agent-session-lifecycle-test").unwrap()
    }

    fn test_selection() -> ModelSelection {
        ModelSelection::new(
            "provider",
            providers::Protocol::OpenAiCompletions,
            "model",
            100_000,
            4_096,
        )
        .with_connection_revision("revision-1")
    }

    async fn send_and_finish(
        runtime: &AgentRuntime,
        session: &SessionHandle,
        text: &str,
    ) -> RunOutcome {
        let SendOutcome::Prepared(run) = runtime
            .send(
                session,
                UserMessage::new(text),
                RunOptions::new(test_selection()),
            )
            .await
            .expect("send first message")
        else {
            panic!("unexpected queued message");
        };
        run.start().expect("start run");
        run.completion().await
    }

    async fn wait_until(label: &str, mut condition: impl FnMut() -> bool) {
        let reached = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if condition() {
                    return;
                }
                tokio::task::yield_now().await;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        assert!(reached.is_ok(), "{label}");
    }

    #[tokio::test]
    async fn opening_a_draft_session_does_not_write_until_the_first_message() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply("标题".to_owned())));
        let runtime = AgentRuntime::new(dependencies(model, sessions.clone())).unwrap();
        let workspace = test_workspace();
        let first_draft = runtime.create_session(workspace.clone()).await.unwrap();
        let draft = runtime.create_session(workspace.clone()).await.unwrap();
        assert_ne!(first_draft.file(), draft.file());
        assert_eq!(sessions.create_count(), 0);
        assert_eq!(sessions.file_count(), 0);
        assert!(runtime.list_sessions(&workspace).await.unwrap().is_empty());
        let rename = runtime
            .apply(
                &draft,
                AgentCommand::Rename {
                    name: "Manual".to_owned(),
                    expected: None,
                },
            )
            .await;
        assert_eq!(rename.err(), Some(AgentError::SessionNotFound));
        assert_eq!(sessions.create_count(), 0);

        let outcome = send_and_finish(&runtime, &draft, "first message").await;
        assert!(matches!(outcome, RunOutcome::Completed));
        assert_eq!(sessions.create_count(), 1);
        assert_eq!(sessions.file_count(), 1);
        let replaced = sessions.replace_count();
        let outcome = send_and_finish(&runtime, &draft, "second message").await;
        assert!(matches!(outcome, RunOutcome::Completed));
        assert_eq!(sessions.create_count(), 1);
        assert!(sessions.replace_count() > replaced);
        let listed = runtime.list_sessions(&workspace).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(&listed[0].file, draft.file());
    }

    #[tokio::test]
    async fn first_message_generates_a_sanitized_title_and_publishes_it() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply(
            "\"# Title:  雨夜 推门。\"\n第二行".to_owned(),
        )));
        let runtime = AgentRuntime::new(dependencies(model.clone(), sessions.clone())).unwrap();
        let workspace = test_workspace();
        let session = runtime.create_session(workspace).await.unwrap();
        let (_, mut events) = runtime.subscribe(&session).await.unwrap();
        let outcome = send_and_finish(&runtime, &session, "帮我写一个雨夜推门的镜头").await;
        assert!(matches!(outcome, RunOutcome::Completed));
        let state = runtime.inner.session_state(&session).unwrap();
        wait_until("the generated title", || {
            state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .document
                .name()
                .as_deref()
                == Some("雨夜 推门")
        })
        .await;
        let event_name = tokio::time::timeout(Duration::from_secs(2), async {
            while let Some(delivery) = events.next().await {
                if let SessionDelivery::Event {
                    event: AgentEvent::SessionInfoUpdated { name },
                    ..
                } = delivery
                {
                    return Some(name);
                }
            }
            None
        })
        .await
        .expect("title event")
        .expect("title name");
        assert_eq!(event_name, "雨夜 推门");
        let requests = model.title_requests();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].tools.is_empty());
        assert_eq!(
            requests[0].max_output_tokens,
            Some(SESSION_TITLE_MAX_OUTPUT_TOKENS)
        );
        assert!(
            requests[0]
                .system
                .as_deref()
                .is_some_and(|system| !system.is_empty())
        );
        let prompt = requests[0]
            .messages
            .iter()
            .flat_map(|message| &message.blocks)
            .find_map(|block| match block {
                providers::MessageBlock::Text(text) => Some(text.as_str()),
                _ => None,
            });
        assert_eq!(prompt, Some("帮我写一个雨夜推门的镜头"));
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(!loaded.document.has_user_defined_name());
        assert_eq!(loaded.document.name().as_deref(), Some("雨夜 推门"));
    }

    #[tokio::test]
    async fn title_generation_failure_does_not_fail_the_turn() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Fail));
        let runtime = AgentRuntime::new(dependencies(model.clone(), sessions.clone())).unwrap();
        let workspace = test_workspace();
        let session = runtime.create_session(workspace).await.unwrap();
        let outcome = send_and_finish(&runtime, &session, "hello").await;
        assert!(matches!(outcome, RunOutcome::Completed));
        wait_until("the failed title call", || model.title_calls() == 1).await;
        let state = runtime.inner.session_state(&session).unwrap();
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(loaded.document.name().is_none());
        assert!(loaded.revision.is_some());
        assert_eq!(sessions.create_count(), 1);
    }

    #[tokio::test]
    async fn manual_rename_wins_over_an_in_flight_auto_title() {
        let sessions = Arc::new(TestSessions::new());
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let model = Arc::new(TestModel::new(TitleMode::Blocked {
            reply: "自动标题".to_owned(),
            started: started.clone(),
            release: release.clone(),
        }));
        let runtime = AgentRuntime::new(dependencies(model, sessions.clone())).unwrap();
        let workspace = test_workspace();
        let session = runtime.create_session(workspace.clone()).await.unwrap();
        let outcome = send_and_finish(&runtime, &session, "hello").await;
        assert!(matches!(outcome, RunOutcome::Completed));
        tokio::time::timeout(Duration::from_secs(2), started.notified())
            .await
            .expect("the title request started");
        let CommandOutcome::SessionChanged(snapshot) = runtime
            .apply(
                &session,
                AgentCommand::Rename {
                    name: "手动标题".to_owned(),
                    expected: None,
                },
            )
            .await
            .expect("manual rename")
        else {
            panic!("expected session change");
        };
        assert_eq!(snapshot.name.as_deref(), Some("手动标题"));
        release.notify_one();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let state = runtime.inner.session_state(&session).unwrap();
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(loaded.document.name().as_deref(), Some("手动标题"));
        assert!(loaded.document.has_user_defined_name());
        drop(loaded);
        let bytes = sessions.bytes(&workspace, session.file());
        let records = String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect::<Vec<_>>();
        let latest = records
            .iter()
            .rev()
            .find(|record| record["customType"] == serde_json::json!("session_info"))
            .expect("session info");
        assert_eq!(latest["data"]["name"], serde_json::json!("手动标题"));
        assert_eq!(latest["data"]["source"], serde_json::json!("user"));
    }

    #[tokio::test]
    async fn new_draft_keeps_other_unpersisted_drafts() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply("标题".to_owned())));
        let runtime = AgentRuntime::new(dependencies(model, sessions.clone())).unwrap();
        let workspace = test_workspace();
        let first = runtime.create_session(workspace.clone()).await.unwrap();
        let second = runtime
            .inner
            .clone()
            .open_session(workspace.clone(), SessionOpenRequest::NewDraft)
            .await
            .unwrap();
        assert_ne!(first.file(), second.file());
        assert!(runtime.inner.session_state(&first).is_some());
        assert!(runtime.inner.session_state(&second).is_some());
        assert_eq!(sessions.create_count(), 0);
        assert_eq!(sessions.file_count(), 0);
    }

    #[tokio::test]
    async fn new_chat_keeps_a_draft_with_an_active_send() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply("标题".to_owned())));
        let runtime = AgentRuntime::new(dependencies(model, sessions.clone())).unwrap();
        let workspace = test_workspace();
        let first = runtime.create_session(workspace.clone()).await.unwrap();
        let SendOutcome::Prepared(run) = runtime
            .send(
                &first,
                UserMessage::new("first message"),
                RunOptions::new(test_selection()),
            )
            .await
            .unwrap()
        else {
            panic!("unexpected queued message");
        };
        let second = runtime.create_session(workspace).await.unwrap();
        assert_ne!(first.file(), second.file());
        assert!(runtime.inner.session_state(&first).is_some());
        drop(run);
        assert!(runtime.inner.session_state(&first).is_some());
    }

    #[tokio::test]
    async fn legacy_manual_session_info_blocks_automatic_title() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply("自动标题".to_owned())));
        let runtime = AgentRuntime::new(dependencies(model.clone(), sessions.clone())).unwrap();
        let workspace = test_workspace();
        let file = SessionFile::new();
        let header = serde_json::json!({
            "format": "openflow-session",
            "version": 1,
            "id": "22222222-2222-4222-8222-222222222222",
            "timestamp": "2026-01-01T00:00:00.000Z",
            "cwd": workspace.as_str(),
        });
        let info = serde_json::json!({
            "id": "info-1",
            "timestamp": "2026-01-01T00:00:01.000Z",
            "customType": "session_info",
            "data": {"name": "旧标题"},
        });
        sessions.files.lock().unwrap().insert(
            (workspace.as_str().to_owned(), file.as_str().to_owned()),
            (
                format!("{header}\n{info}\n").into_bytes(),
                "rev-0".to_owned(),
            ),
        );
        let session = runtime
            .open_session(workspace.clone(), Some(file))
            .await
            .unwrap();
        let outcome = send_and_finish(&runtime, &session, "hello").await;
        assert!(matches!(outcome, RunOutcome::Completed));
        assert_eq!(model.title_calls(), 0);
        let state = runtime.inner.session_state(&session).unwrap();
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(loaded.document.name().as_deref(), Some("旧标题"));
        assert!(loaded.document.has_user_defined_name());
    }

    #[tokio::test]
    async fn automatic_title_replaces_an_automatic_mention_name() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply("自动标题".to_owned())));
        let runtime = AgentRuntime::new(dependencies(model.clone(), sessions.clone())).unwrap();
        let workspace = test_workspace();
        let session = runtime.create_session(workspace.clone()).await.unwrap();
        let mention_id = "11111111-1111-4111-8111-111111111111";
        let message =
            UserMessage::new(format!("看看 {{{{mention:{mention_id}}}}}")).with_mentions(vec![
                crate::contracts::AgentMention {
                    id: mention_id.to_owned(),
                    label: "角色".to_owned(),
                    source: crate::contracts::MentionSource::Asset {
                        path: "assets/a.png".to_owned(),
                    },
                    data_type: "STRING".to_owned(),
                    value: serde_json::Value::String("value".to_owned()),
                },
            ]);
        let SendOutcome::Prepared(run) = runtime
            .send(&session, message, RunOptions::new(test_selection()))
            .await
            .unwrap()
        else {
            panic!("unexpected queued message");
        };
        run.start().unwrap();
        assert!(matches!(run.completion().await, RunOutcome::Completed));
        wait_until("the replacement automatic title", || {
            let loaded = runtime
                .inner
                .session_state(&session)
                .unwrap()
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .document
                .name();
            loaded.as_deref() == Some("自动标题")
        })
        .await;
        let state = runtime.inner.session_state(&session).unwrap();
        let loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(!loaded.document.has_user_defined_name());
        assert_eq!(model.title_calls(), 1);
    }

    #[tokio::test]
    async fn compaction_request_drops_a_deleted_anchor_and_keeps_the_checklist() {
        let sessions = Arc::new(TestSessions::new());
        let model = Arc::new(TestModel::new(TitleMode::Reply("title".to_owned())));
        let runtime = AgentRuntime::new(dependencies(model, sessions)).unwrap();
        let session = runtime.create_session(test_workspace()).await.unwrap();
        let state = runtime.inner.session_state(&session).unwrap();
        let timestamp = "2026-01-01T00:00:00.000Z";
        {
            let mut loaded = state
                .document
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let document = &mut loaded.document;
            document
                .append_message("user", Value::String("start".to_owned()), timestamp)
                .expect("start");
            let anchor = document
                .append_message(
                    "assistant",
                    Value::String("stale anchor".to_owned()),
                    timestamp,
                )
                .expect("anchor");
            document
                .append_custom(
                    "openflowChecklist",
                    serde_json::json!({
                        "items": [{"step": "write output", "status": "in_progress"}],
                    }),
                    timestamp,
                )
                .expect("checklist");
            document
                .append_message("user", Value::String("after".to_owned()), timestamp)
                .expect("after");
            document
                .append_compaction("summary", &anchor, 10, None, None, timestamp)
                .expect("compaction");
            document
                .append_custom(
                    "openflowDeleted",
                    serde_json::json!({"entryIds": [anchor]}),
                    timestamp,
                )
                .expect("delete anchor");
        }
        let cancel = types::CancellationToken::new();
        let request = runtime
            .inner
            .build_request_excluding(&state, &test_selection(), &[], "", None, &cancel)
            .await
            .unwrap();
        let text = request
            .messages
            .iter()
            .flat_map(|message| &message.blocks)
            .filter_map(|block| match block {
                providers::MessageBlock::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!text.contains("stale anchor"));
        assert!(text.contains("after"));
        assert!(text.contains("## Context Summary"));
        assert!(text.contains("This summary was generated automatically"));
        assert!(text.contains("## Current Checklist"));
        assert!(text.contains("- [in_progress] write output"));
    }

    #[test]
    fn generated_title_sanitizer_strips_markdown_quotes_and_trailing_punctuation() {
        assert_eq!(
            sanitize_generated_title("  「# 标题：  分镜  草案！」 \nignored"),
            Some("分镜 草案".to_owned())
        );
        assert_eq!(
            sanitize_generated_title("`Title: Rainy Night Shot.`"),
            Some("Rainy Night Shot".to_owned())
        );
        assert_eq!(
            sanitize_generated_title("雨\u{0007}夜\u{0000}推门"),
            Some("雨 夜 推门".to_owned())
        );
        assert_eq!(sanitize_generated_title("   \n  "), None);
        let long = "a".repeat(100);
        assert_eq!(
            sanitize_generated_title(&long).map(|title| title.chars().count()),
            Some(SESSION_TITLE_OUTPUT_LIMIT_CHARS)
        );
        let bounded = bounded_session_title_input(&"x".repeat(2_000));
        assert_eq!(bounded.chars().count(), SESSION_TITLE_INPUT_LIMIT_CHARS);
    }

    fn compaction_selection() -> ModelSelection {
        ModelSelection::new(
            "provider",
            providers::Protocol::OpenAiCompletions,
            "model",
            20_000,
            2_000,
        )
        .with_connection_revision("revision-1")
    }

    fn append_compaction_history(state: &SessionState, text: &str) {
        let timestamp = "2026-01-01T00:00:00.000Z";
        let mut loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loaded
            .document
            .append_message("user", Value::String(text.to_owned()), timestamp)
            .expect("user");
        loaded
            .document
            .append_message(
                "assistant",
                Value::String("acknowledged".to_owned()),
                timestamp,
            )
            .expect("assistant");
    }

    fn append_previous_compaction(state: &SessionState, summary: &str) {
        let timestamp = "2026-01-01T00:00:00.000Z";
        let mut loaded = state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let first_kept = loaded
            .document
            .branch()
            .first()
            .map(|entry| entry.id.clone())
            .expect("first entry");
        loaded
            .document
            .append_compaction(summary, &first_kept, 1_000, None, None, timestamp)
            .expect("compaction");
    }

    fn compaction_count(state: &SessionState) -> usize {
        state
            .document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .document
            .branch()
            .iter()
            .filter(|entry| entry.entry_type == "compaction")
            .count()
    }

    fn request_text(request: &providers::TextRequest) -> String {
        request
            .messages
            .iter()
            .flat_map(|message| &message.blocks)
            .filter_map(|block| match block {
                providers::MessageBlock::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    async fn run_compaction(
        runtime: &AgentRuntime,
        session: &SessionHandle,
        instructions: Option<&str>,
    ) -> RunOutcome {
        let CommandOutcome::Prepared(run) = runtime
            .apply(
                session,
                AgentCommand::Compact {
                    instructions: instructions.map(str::to_owned),
                    options: RunOptions::new(compaction_selection()),
                },
            )
            .await
            .expect("prepare compaction")
        else {
            panic!("expected prepared compaction");
        };
        run.start().expect("start compaction");
        run.completion().await
    }

    async fn compaction_session(
        model: Arc<CompactionModel>,
        large_users: usize,
    ) -> (AgentRuntime, SessionHandle) {
        let runtime =
            AgentRuntime::new(dependencies(model, Arc::new(TestSessions::new()))).unwrap();
        let session = runtime.create_session(test_workspace()).await.unwrap();
        let state = runtime.inner.session_state(&session).unwrap();
        append_compaction_history(&state, "early user message");
        append_previous_compaction(&state, "PREVIOUS-SUMMARY-MARKER");
        for index in 0..large_users {
            append_compaction_history(
                &state,
                &format!("later user {index} {}", "x".repeat(12_000)),
            );
        }
        (runtime, session)
    }

    #[tokio::test]
    async fn compaction_passes_the_previous_summary_once() {
        let model = Arc::new(CompactionModel::new(
            "## Goal\ncontinue the task",
            providers::FinishReason::Stop,
        ));
        let (runtime, session) = compaction_session(model.clone(), 4).await;
        let outcome = run_compaction(&runtime, &session, None).await;
        assert!(matches!(&outcome, RunOutcome::Completed), "{outcome:?}");
        let requests = model.requests();
        assert_eq!(requests.len(), 1);
        let text = request_text(&requests[0]);
        assert_eq!(text.matches("PREVIOUS-SUMMARY-MARKER").count(), 1, "{text}");
        assert!(text.contains("<previous-summary>"), "{text}");
    }

    #[tokio::test]
    async fn compaction_with_a_length_finish_is_not_committed() {
        let model = Arc::new(CompactionModel::new(
            "## Goal\ntruncated",
            providers::FinishReason::Length,
        ));
        let (runtime, session) = compaction_session(model, 2).await;
        let state = runtime.inner.session_state(&session).unwrap();
        let outcome = run_compaction(&runtime, &session, None).await;
        assert!(
            matches!(&outcome, RunOutcome::Failed(AgentError::CompactionFailed)),
            "{outcome:?}"
        );
        assert_eq!(compaction_count(&state), 1);
    }

    #[tokio::test]
    async fn compaction_without_net_savings_is_not_committed() {
        let model = Arc::new(CompactionModel::new(
            "x".repeat(40_000),
            providers::FinishReason::Stop,
        ));
        let (runtime, session) = compaction_session(model, 2).await;
        let state = runtime.inner.session_state(&session).unwrap();
        let outcome = run_compaction(&runtime, &session, None).await;
        assert!(
            matches!(&outcome, RunOutcome::Failed(AgentError::CompactionFailed)),
            "{outcome:?}"
        );
        assert_eq!(compaction_count(&state), 1);
    }

    #[tokio::test]
    async fn manual_compaction_without_enough_droppable_tokens_reports_nothing_to_compact() {
        let model = Arc::new(CompactionModel::new(
            "## Goal\ncontinue",
            providers::FinishReason::Stop,
        ));
        let (runtime, session) = compaction_session(model.clone(), 0).await;
        let state = runtime.inner.session_state(&session).unwrap();
        let outcome = run_compaction(&runtime, &session, None).await;
        assert!(
            matches!(&outcome, RunOutcome::Failed(AgentError::NothingToCompact)),
            "{outcome:?}"
        );
        assert!(model.requests().is_empty());
        assert_eq!(compaction_count(&state), 1);
    }

    #[tokio::test]
    async fn compaction_summarizes_entries_from_the_middle_of_the_window() {
        let model = Arc::new(CompactionModel::new(
            "## Goal\ncontinue",
            providers::FinishReason::Stop,
        ));
        let runtime =
            AgentRuntime::new(dependencies(model.clone(), Arc::new(TestSessions::new()))).unwrap();
        let session = runtime.create_session(test_workspace()).await.unwrap();
        let state = runtime.inner.session_state(&session).unwrap();
        append_compaction_history(&state, "early user message");
        append_previous_compaction(&state, "PREVIOUS-SUMMARY-MARKER");
        for index in 0..12 {
            let text = if index == 4 {
                format!("MIDDLE-MARKER {}", "x".repeat(10_000))
            } else {
                format!("later user {index} {}", "x".repeat(10_000))
            };
            append_compaction_history(&state, &text);
        }
        let outcome = run_compaction(&runtime, &session, None).await;
        assert!(matches!(&outcome, RunOutcome::Completed), "{outcome:?}");
        let requests = model.requests();
        assert!(!requests.is_empty());
        assert!(
            requests
                .iter()
                .any(|request| request_text(request).contains("MIDDLE-MARKER")),
            "middle marker missing from {} requests",
            requests.len()
        );
    }
}

#[cfg(test)]
mod tool_execution_tests {
    use futures::future::BoxFuture;

    use super::*;
    use crate::contracts::{
        ApprovalDecision, ApprovalRequest, CommandApproval, QuestionAnswer, QuestionRequest,
        QuestionSink, Tool,
    };

    struct SlowApproval;

    impl QuestionSink for SlowApproval {
        fn ask(
            &self,
            _request: QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
            Box::pin(async { Ok(QuestionAnswer::default()) })
        }

        fn approve<'a>(
            &'a self,
            _request: ApprovalRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<ApprovalDecision, AgentError>> {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                Ok(ApprovalDecision::Approved)
            })
        }
    }

    fn test_state() -> Arc<SessionState> {
        Arc::new(SessionState::new(
            crate::contracts::SessionHandle::new(
                crate::contracts::WorkspaceId::new(),
                crate::contracts::SessionFile::new(),
                types::SessionId::parse("test-session").expect("session id"),
            ),
            SessionDocument::new(
                "session".to_owned(),
                "2026-01-01T00:00:00.000Z".to_owned(),
                "/tmp".to_owned(),
            ),
            None,
            4,
        ))
    }

    struct BlockingApproval;

    impl QuestionSink for BlockingApproval {
        fn ask(
            &self,
            _request: QuestionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
            Box::pin(async { Ok(QuestionAnswer::default()) })
        }

        fn approve<'a>(
            &'a self,
            _request: ApprovalRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<ApprovalDecision, AgentError>> {
            Box::pin(async { std::future::pending::<Result<ApprovalDecision, AgentError>>().await })
        }
    }

    struct ArgumentErrorTool;

    impl crate::contracts::Tool for ArgumentErrorTool {
        fn definition(&self) -> crate::contracts::ToolDefinition {
            crate::contracts::ToolDefinition::new(
                "demo",
                "demo",
                serde_json::json!({
                    "type": "object",
                    "properties": {"cmd": {"type": "string"}},
                    "required": ["cmd"],
                    "additionalProperties": false
                }),
            )
        }

        fn argument_error(&self, arguments: &Value) -> Option<String> {
            arguments
                .get("command")
                .map(|_| "use cmd with the documented example".to_owned())
        }

        fn execute(
            &self,
            _call: ToolInvocation,
            _context: ToolContext,
        ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
            Box::pin(async { Err(ToolError::Failed("unused".to_owned())) })
        }
    }

    #[tokio::test]
    async fn approval_wait_is_measured_by_call_id_and_omitted_when_unobserved() {
        let state = test_state();
        assert_eq!(state.take_approval_wait("call-1"), None);
        let sink = TimedQuestionSink {
            inner: Arc::new(SlowApproval),
            state: state.clone(),
        };
        let decision = sink
            .approve(
                ApprovalRequest::Command(CommandApproval::new(
                    "call-1",
                    vec!["ls".to_owned()],
                    "/tmp",
                )),
                types::CancellationToken::new(),
            )
            .await
            .expect("approved");
        assert_eq!(decision, ApprovalDecision::Approved);
        let elapsed = state
            .take_approval_wait("call-1")
            .expect("approval observed");
        assert!(elapsed >= 1, "approval wait {elapsed}ms");
        assert_eq!(state.take_approval_wait("call-1"), None);
        assert_eq!(state.take_approval_wait("call-2"), None);
    }

    #[tokio::test]
    async fn cancelled_approval_wait_is_recorded_on_drop() {
        let state = test_state();
        let sink = TimedQuestionSink {
            inner: Arc::new(BlockingApproval),
            state: state.clone(),
        };
        let request = ApprovalRequest::Command(CommandApproval::new(
            "call-drop",
            vec!["ls".to_owned()],
            "/tmp",
        ));
        let timed_out = tokio::time::timeout(
            Duration::from_millis(5),
            sink.approve(request, types::CancellationToken::new()),
        )
        .await;
        assert!(timed_out.is_err());
        let elapsed = state
            .take_approval_wait("call-drop")
            .expect("approval wait observed on drop");
        assert!(elapsed >= 1, "approval wait {elapsed}ms");
        assert_eq!(state.take_approval_wait("call-drop"), None);
    }

    #[tokio::test]
    async fn parallel_approval_waits_are_recorded_per_call() {
        let state = test_state();
        let sink = Arc::new(TimedQuestionSink {
            inner: Arc::new(SlowApproval),
            state: state.clone(),
        });
        let cancellation = types::CancellationToken::new();
        let (left, right) = tokio::join!(
            sink.approve(
                ApprovalRequest::Command(CommandApproval::new(
                    "call-left",
                    vec!["ls".to_owned()],
                    "/tmp",
                )),
                cancellation.clone(),
            ),
            sink.approve(
                ApprovalRequest::Command(CommandApproval::new(
                    "call-right",
                    vec!["ls".to_owned()],
                    "/tmp",
                )),
                cancellation,
            ),
        );
        assert_eq!(left.expect("left"), ApprovalDecision::Approved);
        assert_eq!(right.expect("right"), ApprovalDecision::Approved);
        assert!(state.take_approval_wait("call-left").is_some());
        assert!(state.take_approval_wait("call-right").is_some());
        assert_eq!(state.take_approval_wait("call-left"), None);
    }

    #[test]
    fn runtime_argument_validation_uses_tool_specific_error() {
        let tool = ArgumentErrorTool;
        let definition = tool.definition();
        let error = validate_tool_arguments(
            &tool,
            &definition.parameters,
            &serde_json::json!({"command": "secret-token"}),
        )
        .expect_err("invalid schema");
        assert_eq!(error, "use cmd with the documented example");
        assert!(!error.contains("secret-token"));
        let error = validate_tool_arguments(&tool, &definition.parameters, &serde_json::json!({}))
            .expect_err("missing cmd");
        assert!(error.contains("缺少参数 cmd"));
    }

    #[test]
    fn title_and_compaction_prompts_are_english_and_follow_user_language() {
        assert!(
            SESSION_TITLE_SYSTEM_PROMPT.starts_with(
                "Generate a concise title for this conversation in the user's language."
            )
        );
        assert!(SESSION_TITLE_SYSTEM_PROMPT.contains("same language and script"));
        assert!(SESSION_TITLE_SYSTEM_PROMPT.is_ascii());
        assert!(crate::compaction::SYSTEM_PROMPT.is_ascii());
        assert!(crate::compaction::SYSTEM_PROMPT.contains("user's language"));
        assert!(crate::compaction::DEFAULT_INSTRUCTIONS.is_ascii());
        assert!(crate::compaction::DEFAULT_INSTRUCTIONS.contains("user's language"));
    }

    #[test]
    fn argument_validation_reports_argument_paths() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "cmd": {
                    "oneOf": [
                        {"type": "string"},
                        {"type": "array", "items": {"type": "string"}}
                    ]
                }
            },
            "required": ["cmd"],
            "additionalProperties": false
        });
        let error = validate_arguments(&schema, &serde_json::json!({"command": "ls"}))
            .expect_err("wrong key");
        assert!(error.contains("缺少参数 cmd"));
        assert!(error.contains("包含未知参数 command"));
        let error =
            validate_arguments(&schema, &serde_json::json!({"cmd": [["ls"]]})).expect_err("nested");
        assert!(error.contains("cmd[0] 类型不匹配，应为 string"), "{error}");
        assert!(validate_arguments(&schema, &serde_json::json!({"cmd": ["ls"]})).is_ok());
    }

    #[test]
    fn argument_validation_enforces_numeric_bounds() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "yield_time_ms": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": 600000
                }
            }
        });
        let below = validate_arguments(&schema, &serde_json::json!({"yield_time_ms": -1}))
            .expect_err("below minimum");
        assert!(below.contains("yield_time_ms"), "{below}");
        let above = validate_arguments(&schema, &serde_json::json!({"yield_time_ms": 600001}))
            .expect_err("above maximum");
        assert!(above.contains("yield_time_ms"), "{above}");
        assert!(validate_arguments(&schema, &serde_json::json!({"yield_time_ms": 0})).is_ok());
        assert!(validate_arguments(&schema, &serde_json::json!({"yield_time_ms": 600000})).is_ok());
    }
}

#[cfg(test)]
mod plugin_view_tests {
    use super::*;

    #[test]
    fn reloaded_user_messages_keep_plugin_rewrite_details() {
        let timestamp = "2026-01-01T00:00:00.000Z";
        let mut document = SessionDocument::new(
            "session-id".to_owned(),
            timestamp.to_owned(),
            "workspace".to_owned(),
        );
        let entry_id = document
            .append_message(
                "user",
                Value::String("rewritten request".to_owned()),
                timestamp,
            )
            .expect("user message");
        document
            .append_custom(
                "openflowUserMessage",
                serde_json::json!({
                    "messageId": entry_id,
                    "content": "rewritten request",
                    "attachments": [],
                    "mentions": [],
                    "pluginRewrites": [{
                        "plugin": {
                            "id": "example.assistant",
                            "name": "Prompt Kit",
                            "version": "1.4.0",
                            "package_digest": "digest"
                        },
                        "original": "original request"
                    }]
                }),
                timestamp,
            )
            .expect("metadata");
        let messages = project_messages(&document);
        let user = messages
            .iter()
            .find(|message| message.role == SessionMessageRole::User)
            .expect("user message");
        assert_eq!(user.content, "rewritten request");
        assert_eq!(
            user.rewritten_by,
            vec![RewriteInfo {
                plugin_name: "Prompt Kit".to_owned()
            }]
        );
        assert_eq!(user.original.as_deref(), Some("original request"));
    }
}
