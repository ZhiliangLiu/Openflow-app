use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

use futures::StreamExt;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};

use crate::contracts::{
    AgentError, ClientToolResult, ContextBudget, ExecutionMode, ModelResolveRequest,
    ModelSelection, RunOutcome, SessionFile, SessionHandle, TemporaryControl, TemporaryEvent,
    TemporaryEvents, TemporaryHandle, TemporaryOptions, TemporaryRun as TemporaryRunRequest,
    TemporaryStatus, TemporaryToolResult, ToolContent, ToolContext, ToolDefinition, ToolError,
    ToolInvocation, ToolOutput, ToolRequest, ToolScope, ToolUpdate, WorkspaceId,
};
use crate::runtime::{RunControl, RunHandle, RunObserver, RuntimeInner, validate_arguments};

const MAX_TEMPORARY_TOOLS: usize = 128;
const MAX_TEMPORARY_SYSTEM_PROMPT: usize = 100_000;
const MAX_CLIENT_TOOL_PARAMETERS: usize = 100 * 1024;
const MAX_TEMPORARY_IMAGES: usize = 16;
const MAX_TEMPORARY_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_TEMPORARY_TOTAL_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const COMPACTION_COOLDOWN_ROUNDS: u32 = 3;
const MAX_TURNS_PER_RUN: u32 = 64;
const MAX_REPEATED_TOOL_FAILURES: u8 = 3;

const DEFAULT_SYSTEM_PROMPT: &str = "Complete the current task according to the user's request, using the provided tools when needed.";

type ToolResultSender = oneshot::Sender<ClientToolResult>;

pub(crate) type TemporaryRegistry = Arc<Mutex<HashMap<String, Arc<TemporarySession>>>>;

pub(crate) struct TemporarySession {
    workspace: WorkspaceId,
    handle: SessionHandle,
    system_prompt: Option<String>,
    tool_names: Vec<String>,
    client_tools: Vec<ToolDefinition>,
    history: Mutex<Vec<providers::Message>>,
    active: Mutex<Option<Arc<TemporaryRun>>>,
    starting: tokio::sync::Mutex<()>,
}

pub(crate) struct TemporaryRun {
    id: types::RunId,
    control: Arc<RunControl>,
    cancel: types::CancellationToken,
    status: Mutex<TemporaryStatus>,
    pause: watch::Sender<bool>,
    events: mpsc::UnboundedSender<TemporaryEvent>,
    pending: Mutex<HashMap<String, PendingClientCall>>,
}

struct PendingClientCall {
    name: String,
    tool_call_id: String,
    sender: ToolResultSender,
}

#[derive(Clone)]
struct TemporaryRunInput {
    session: Arc<TemporarySession>,
    run: Arc<TemporaryRun>,
    selection: ModelSelection,
    prompt: String,
    images: Vec<providers::MediaInput>,
    include_tool_results: bool,
    compaction: bool,
    tools: Vec<Arc<dyn crate::contracts::Tool>>,
}

impl TemporaryRun {
    fn emit(&self, event: TemporaryEvent) {
        if self.events.send(event).is_err() {
            logging::trace!("agent.no_temporary_event_subscriber");
        }
    }

    fn status(&self) -> TemporaryStatus {
        *self
            .status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn set_status(&self, status: TemporaryStatus) {
        let changed = {
            let mut current = self
                .status
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *current == status {
                false
            } else {
                *current = status;
                true
            }
        };
        if changed {
            self.emit(TemporaryEvent::Status(status));
        }
    }

    fn request_pause(&self) {
        let status = match self.status() {
            TemporaryStatus::Paused => TemporaryStatus::Paused,
            TemporaryStatus::Idle => TemporaryStatus::Idle,
            TemporaryStatus::Running | TemporaryStatus::Pausing => TemporaryStatus::Pausing,
        };
        self.pause.send_replace(true);
        self.set_status(status);
    }

    fn resume(&self) {
        self.pause.send_replace(false);
        self.set_status(TemporaryStatus::Running);
    }

    async fn pause_boundary(&self) -> Result<(), AgentError> {
        if !*self.pause.borrow() {
            return Ok(());
        }
        let mut receiver = self.pause.subscribe();
        while *receiver.borrow() {
            self.set_status(TemporaryStatus::Paused);
            tokio::select! {
                _ = self.cancel.cancelled() => return Err(AgentError::Cancelled),
                changed = receiver.changed() => {
                    if changed.is_err() {
                        return Err(AgentError::Cancelled);
                    }
                }
            }
        }
        self.set_status(TemporaryStatus::Running);
        Ok(())
    }

    fn end_pending(&self) {
        let pending = std::mem::take(
            &mut *self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        for call in pending.into_values() {
            if call
                .sender
                .send(ClientToolResult::Failed("临时会话已结束".to_owned()))
                .is_err()
            {
                logging::debug!("agent.temporary_client_tool_call_ended_without_a_waiter");
            }
        }
    }
}

impl RunObserver for TemporarySession {
    fn run_finished(&self, run_id: &types::RunId, _outcome: &RunOutcome) {
        let active = {
            let mut active = self
                .active
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match active.as_ref() {
                Some(run) if run.id == *run_id => active.take(),
                Some(_) | None => None,
            }
        };
        if let Some(run) = active {
            run.set_status(TemporaryStatus::Idle);
            run.end_pending();
        }
    }
}

pub(crate) fn create(
    registry: TemporaryRegistry,
    options: TemporaryOptions,
) -> Result<TemporaryHandle, AgentError> {
    if options.tools.len() + options.client_tools.len() > MAX_TEMPORARY_TOOLS {
        return Err(AgentError::InvalidCommand("tool_limit".to_owned()));
    }
    if let Some(prompt) = &options.system_prompt
        && prompt.chars().count() > MAX_TEMPORARY_SYSTEM_PROMPT
    {
        return Err(AgentError::InvalidCommand("system_prompt".to_owned()));
    }
    let mut names = HashSet::new();
    for tool in &options.client_tools {
        if tool.name.is_empty() {
            return Err(AgentError::InvalidCommand("client_tool".to_owned()));
        }
        let size = serde_json::to_vec(&tool.parameters)
            .map_err(|_| AgentError::InvalidCommand("client_tool_parameters".to_owned()))?
            .len();
        if size > MAX_CLIENT_TOOL_PARAMETERS {
            return Err(AgentError::InvalidCommand(
                "client_tool_parameters".to_owned(),
            ));
        }
        if !names.insert(tool.name.clone()) {
            return Err(AgentError::ToolDuplicate(tool.name.clone()));
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    let workspace = options.workspace.clone().unwrap_or_default();
    let handle = TemporaryHandle::from_id(id.clone());
    let session_handle = SessionHandle::new(
        workspace.clone(),
        SessionFile::new(),
        types::SessionId::new(),
    );
    let session = Arc::new(TemporarySession {
        workspace,
        handle: session_handle,
        system_prompt: options.system_prompt,
        tool_names: options.tools,
        client_tools: options.client_tools,
        history: Mutex::new(Vec::new()),
        active: Mutex::new(None),
        starting: tokio::sync::Mutex::new(()),
    });
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(id.clone(), session);
    logging::info!(temporary_id = %id, "agent.temporary_session_created");
    Ok(handle)
}

pub(crate) async fn run(
    registry: TemporaryRegistry,
    inner: Arc<RuntimeInner>,
    handle: &TemporaryHandle,
    request: TemporaryRunRequest,
) -> Result<(RunHandle, TemporaryEvents), AgentError> {
    let session = locate(&registry, handle)?;
    let _starting = session.starting.lock().await;
    if session
        .active
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
    {
        return Err(AgentError::RunActive);
    }
    validate_images(&request.images)?;
    if request.prompt.trim().is_empty() {
        return Err(AgentError::InvalidCommand("prompt".to_owned()));
    }
    let run_id = types::RunId::new();
    let cancel = types::CancellationToken::new();
    let resolve = ModelResolveRequest::new(&request.provider_id, &request.model_id);
    let resolve = match request.thinking_level {
        Some(level) => resolve.with_thinking_level(level),
        None => resolve,
    };
    let selection = inner
        .dependencies
        .model_resolver
        .resolve(resolve, cancel.clone())
        .await?;
    selection.validate()?;
    let host_tools = inner
        .dependencies
        .tool_provider
        .tools(
            ToolRequest::new(
                session.workspace.clone(),
                run_id.clone(),
                ToolScope::Temporary,
            ),
            cancel.clone(),
        )
        .await?;
    let tools = select_tools(&session, host_tools)?;
    if !registered(&registry, handle) {
        return Err(AgentError::SessionNotFound);
    }
    let (events, receiver) = mpsc::unbounded_channel();
    let (pause, _pause_receiver) = watch::channel(false);
    let observer: Weak<dyn RunObserver> =
        Arc::downgrade(&(session.clone() as Arc<dyn RunObserver>));
    let control = Arc::new(RunControl::observed(run_id.clone(), observer));
    let run = Arc::new(TemporaryRun {
        id: run_id.clone(),
        control: control.clone(),
        cancel: control.token(),
        status: Mutex::new(TemporaryStatus::Idle),
        pause,
        events,
        pending: Mutex::new(HashMap::new()),
    });
    {
        let mut active = session
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if active.is_some() {
            return Err(AgentError::RunActive);
        }
        *active = Some(run.clone());
    }
    if !registered(&registry, handle) {
        *session
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        return Err(AgentError::SessionNotFound);
    }
    drop(_starting);
    let input = TemporaryRunInput {
        session,
        run,
        selection,
        prompt: request.prompt,
        images: request.images,
        include_tool_results: request.include_tool_results,
        compaction: request.compaction,
        tools,
    };
    let prepared = Arc::new(Mutex::new(Some(input)));
    let start: Arc<dyn Fn() -> Result<(), AgentError> + Send + Sync> = Arc::new(move || {
        let inner = inner.clone();
        let input = prepared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(input) = input {
            tokio::spawn(async move {
                execute(inner, input).await;
            });
        }
        Ok(())
    });
    let events = TemporaryEvents {
        events: futures::stream::unfold(receiver, |mut receiver| async move {
            receiver.recv().await.map(|event| (event, receiver))
        })
        .boxed(),
    };
    Ok((RunHandle::attach(run_id, control, start), events))
}

pub(crate) async fn control(
    registry: TemporaryRegistry,
    handle: &TemporaryHandle,
    run_id: Option<types::RunId>,
    action: TemporaryControl,
) -> Result<TemporaryStatus, AgentError> {
    if action == TemporaryControl::Close {
        let Some(session) = lookup(&registry, handle) else {
            return Ok(TemporaryStatus::Idle);
        };
        let active = session
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(active) = &active
            && run_id.as_ref() != Some(&active.id)
        {
            return Err(AgentError::InvalidCommand("run_id".to_owned()));
        }
        registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(handle.id());
        if let Some(active) = active {
            active.control.stop();
            active.end_pending();
            RunControl::completion(&active.control).await;
        }
        logging::info!(temporary_id = %handle.id(), "agent.temporary_session_closed");
        return Ok(TemporaryStatus::Idle);
    }
    let session = locate(&registry, handle)?;
    let active = session
        .active
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let Some(active) = active else {
        return Ok(TemporaryStatus::Idle);
    };
    if run_id.as_ref() != Some(&active.id) {
        return Err(AgentError::InvalidCommand("run_id".to_owned()));
    }
    match action {
        TemporaryControl::Pause => {
            active.request_pause();
            Ok(active.status())
        }
        TemporaryControl::Resume => {
            active.resume();
            Ok(active.status())
        }
        TemporaryControl::Stop => {
            active.control.stop();
            RunControl::completion(&active.control).await;
            Ok(TemporaryStatus::Idle)
        }
        TemporaryControl::Close => Ok(TemporaryStatus::Idle),
    }
}

pub(crate) fn submit(
    registry: TemporaryRegistry,
    handle: &TemporaryHandle,
    call_id: String,
    result: ClientToolResult,
) -> Result<(), AgentError> {
    let session = locate(&registry, handle)?;
    let active = session
        .active
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .ok_or_else(|| AgentError::InvalidCommand("client_tool_call".to_owned()))?;
    if let ClientToolResult::Partial(output) = &result {
        let pending = active
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let call = pending
            .get(&call_id)
            .ok_or_else(|| AgentError::InvalidCommand("client_tool_call".to_owned()))?;
        let event =
            TemporaryToolResult::new(call.tool_call_id.clone(), call.name.clone(), output.clone());
        drop(pending);
        active.emit(TemporaryEvent::ToolResult(event));
        return Ok(());
    }
    let call = active
        .pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&call_id)
        .ok_or_else(|| AgentError::InvalidCommand("client_tool_call".to_owned()))?;
    if call.sender.send(result).is_err() {
        logging::debug!("agent.temporary_client_tool_result_arrived_after_the_run_ended");
    }
    Ok(())
}

fn locate(
    registry: &TemporaryRegistry,
    handle: &TemporaryHandle,
) -> Result<Arc<TemporarySession>, AgentError> {
    lookup(registry, handle).ok_or(AgentError::SessionNotFound)
}

fn lookup(registry: &TemporaryRegistry, handle: &TemporaryHandle) -> Option<Arc<TemporarySession>> {
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(handle.id())
        .cloned()
}

fn registered(registry: &TemporaryRegistry, handle: &TemporaryHandle) -> bool {
    registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains_key(handle.id())
}

fn validate_images(images: &[providers::MediaInput]) -> Result<(), AgentError> {
    if images.len() > MAX_TEMPORARY_IMAGES {
        return Err(AgentError::AttachmentInvalid);
    }
    let mut total = 0u64;
    for image in images {
        if !image.mime_type.starts_with("image/") {
            return Err(AgentError::AttachmentInvalid);
        }
        let bytes = match &image.source {
            providers::MediaInputSource::Bytes(bytes) => bytes.len() as u64,
            providers::MediaInputSource::Base64(text) => text.len() as u64 * 3 / 4,
            _ => 0,
        };
        if bytes > MAX_TEMPORARY_IMAGE_BYTES {
            return Err(AgentError::AttachmentInvalid);
        }
        total = total.saturating_add(bytes);
    }
    if total > MAX_TEMPORARY_TOTAL_IMAGE_BYTES {
        return Err(AgentError::AttachmentInvalid);
    }
    Ok(())
}

fn select_tools(
    session: &TemporarySession,
    host_tools: Vec<Arc<dyn crate::contracts::Tool>>,
) -> Result<Vec<Arc<dyn crate::contracts::Tool>>, AgentError> {
    let mut host_names = HashSet::new();
    for tool in &host_tools {
        let name = tool.definition().name;
        if !host_names.insert(name.clone()) {
            return Err(AgentError::ToolDuplicate(name));
        }
    }
    let mut names = HashSet::new();
    let mut tools = Vec::new();
    for name in &session.tool_names {
        if !names.insert(name.clone()) {
            return Err(AgentError::ToolDuplicate(name.clone()));
        }
        let tool = host_tools
            .iter()
            .find(|tool| tool.definition().name == *name)
            .cloned()
            .ok_or_else(|| AgentError::InvalidCommand("tool_reference".to_owned()))?;
        tools.push(tool);
    }
    for client in &session.client_tools {
        if !names.insert(client.name.clone()) {
            return Err(AgentError::ToolDuplicate(client.name.clone()));
        }
    }
    Ok(tools)
}

async fn execute(inner: Arc<RuntimeInner>, input: TemporaryRunInput) {
    match run_loop(&inner, &input).await {
        TemporaryOutcome::Completed { text, tool_results } => {
            input
                .run
                .emit(TemporaryEvent::Completed { text, tool_results });
            input.run.control.finish(RunOutcome::Completed);
        }
        TemporaryOutcome::Failed { outcome, error } => {
            input.run.emit(TemporaryEvent::Error {
                error: error.into(),
            });
            input.run.control.finish(outcome);
        }
    }
}

enum TemporaryOutcome {
    Completed {
        text: String,
        tool_results: Vec<TemporaryToolResult>,
    },
    Failed {
        outcome: RunOutcome,
        error: AgentError,
    },
}

impl TemporaryOutcome {
    fn failed(error: AgentError) -> Self {
        let outcome = match &error {
            AgentError::Cancelled => RunOutcome::Cancelled,
            AgentError::ContextOverflow
            | AgentError::TurnLimitReached
            | AgentError::ToolLoopDetected => RunOutcome::Limited(error.clone()),
            AgentError::ToolResultUnknown(_) => RunOutcome::ResultUnknown(error.clone()),
            _ => RunOutcome::Failed(error.clone()),
        };
        Self::Failed { outcome, error }
    }
}

async fn run_loop(inner: &Arc<RuntimeInner>, input: &TemporaryRunInput) -> TemporaryOutcome {
    if input.run.cancel.is_cancelled() {
        return TemporaryOutcome::failed(AgentError::Cancelled);
    }
    input.run.set_status(TemporaryStatus::Running);
    append_user(&input.session, &input.prompt, &input.images);
    let mut tool_results = Vec::new();
    let mut rounds = 0u32;
    let mut repeated_failures = 0u8;
    let mut last_failed_signature: Option<String> = None;
    let mut compaction_cooldown: Option<(u64, u32)> = None;
    loop {
        if let Err(error) = input.run.pause_boundary().await {
            return TemporaryOutcome::failed(error);
        }
        if input.run.cancel.is_cancelled() {
            return TemporaryOutcome::failed(AgentError::Cancelled);
        }
        if rounds >= MAX_TURNS_PER_RUN {
            return TemporaryOutcome::failed(AgentError::TurnLimitReached);
        }
        let mut request = build_request(&input.session, &input.selection, &input.tools);
        let budget = ContextBudget::new(
            input.selection.context_window,
            input.selection.max_output_tokens,
        );
        if input.compaction && budget.is_enabled() {
            let estimated = crate::context::estimate_request_tokens(&request);
            let cooling = compaction_cooldown.is_some_and(|(tokens, round)| {
                rounds < round.saturating_add(COMPACTION_COOLDOWN_ROUNDS)
                    && estimated < tokens.saturating_mul(110) / 100
            });
            if estimated >= budget.compact_at && !cooling {
                if maybe_compact(inner, input, &budget, estimated).await {
                    request = build_request(&input.session, &input.selection, &input.tools);
                    compaction_cooldown =
                        Some((crate::context::estimate_request_tokens(&request), rounds));
                } else {
                    compaction_cooldown = Some((estimated, rounds));
                }
            }
        }
        if input.run.cancel.is_cancelled() {
            return TemporaryOutcome::failed(AgentError::Cancelled);
        }
        rounds = rounds.saturating_add(1);
        let turn = match model_turn(inner, input, request).await {
            Ok(turn) => turn,
            Err(error) => return TemporaryOutcome::failed(error),
        };
        if input.run.cancel.is_cancelled() {
            return TemporaryOutcome::failed(AgentError::Cancelled);
        }
        append_assistant(&input.session, &input.selection, &turn);
        match &turn.reason {
            Some(providers::FinishReason::ToolCalls)
                if turn.all_calls_complete() && !turn.calls.is_empty() =>
            {
                let all_failed =
                    match execute_tools(inner, input, &turn.calls, &mut tool_results).await {
                        Ok(all_failed) => all_failed,
                        Err(error) => return TemporaryOutcome::failed(error),
                    };
                if all_failed {
                    let signature = temporary_tool_signature(&turn.calls);
                    if last_failed_signature.as_deref() == Some(signature.as_str()) {
                        repeated_failures = repeated_failures.saturating_add(1);
                    } else {
                        last_failed_signature = Some(signature);
                        repeated_failures = 1;
                    }
                    if repeated_failures >= MAX_REPEATED_TOOL_FAILURES {
                        return TemporaryOutcome::failed(AgentError::ToolLoopDetected);
                    }
                } else {
                    last_failed_signature = None;
                    repeated_failures = 0;
                }
            }
            Some(providers::FinishReason::Length) => {
                cancel_remaining_calls(input, &turn.calls, &mut tool_results);
                return TemporaryOutcome::failed(AgentError::ContextOverflow);
            }
            Some(providers::FinishReason::ContentFilter)
            | Some(providers::FinishReason::Other(_)) => {
                cancel_remaining_calls(input, &turn.calls, &mut tool_results);
                return TemporaryOutcome::failed(AgentError::RunFailed);
            }
            Some(providers::FinishReason::Stop) | Some(providers::FinishReason::ToolCalls) => {
                cancel_remaining_calls(input, &turn.calls, &mut tool_results);
                return TemporaryOutcome::Completed {
                    text: turn.text,
                    tool_results: if input.include_tool_results {
                        tool_results
                    } else {
                        Vec::new()
                    },
                };
            }
            Some(_) | None => {
                cancel_remaining_calls(input, &turn.calls, &mut tool_results);
                return TemporaryOutcome::failed(AgentError::RunFailed);
            }
        }
    }
}

fn append_user(session: &TemporarySession, prompt: &str, images: &[providers::MediaInput]) {
    let mut blocks = vec![providers::MessageBlock::text(prompt)];
    blocks.extend(images.iter().cloned().map(providers::MessageBlock::image));
    session
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(providers::Message::new(
            providers::MessageRole::User,
            blocks,
        ));
}

fn append_assistant(session: &TemporarySession, selection: &ModelSelection, turn: &TemporaryTurn) {
    let allow_replay = matches!(
        turn.reason,
        Some(providers::FinishReason::Stop | providers::FinishReason::ToolCalls)
    );
    let blocks = turn
        .blocks
        .iter()
        .filter_map(|block| match block {
            TemporaryBlock::Text { text, .. } => {
                if text.is_empty() {
                    None
                } else {
                    Some(providers::MessageBlock::text(text))
                }
            }
            TemporaryBlock::Thinking { text, replay, .. } => {
                let replay = if allow_replay {
                    replay.clone().filter(|replay| {
                        replay.provider_id == selection.provider_id
                            && replay.protocol == selection.protocol
                    })
                } else {
                    None
                };
                if text.is_empty() && replay.is_none() {
                    None
                } else {
                    Some(providers::MessageBlock::thinking(text, replay))
                }
            }
            TemporaryBlock::ToolCall {
                id,
                name,
                arguments,
                ..
            } => Some(providers::MessageBlock::tool_call(
                id,
                name,
                arguments.clone(),
            )),
        })
        .collect::<Vec<_>>();
    if blocks.is_empty() {
        return;
    }
    session
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(providers::Message::new(
            providers::MessageRole::Assistant,
            blocks,
        ));
}

fn build_request(
    session: &TemporarySession,
    selection: &ModelSelection,
    tools: &[Arc<dyn crate::contracts::Tool>],
) -> providers::TextRequest {
    let mut messages = session
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    for message in &mut messages {
        for block in &mut message.blocks {
            if let providers::MessageBlock::Thinking { replay, .. } = block
                && replay.as_ref().is_some_and(|item| {
                    item.provider_id != selection.provider_id || item.protocol != selection.protocol
                })
            {
                *replay = None;
            }
        }
    }
    let mut sections = vec![
        session
            .system_prompt
            .clone()
            .filter(|prompt| !prompt.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_SYSTEM_PROMPT.to_owned()),
    ];
    for tool in tools {
        for guideline in tool.definition().prompt_guidelines {
            if !sections.contains(&guideline) {
                sections.push(guideline);
            }
        }
    }
    for tool in &session.client_tools {
        for guideline in &tool.prompt_guidelines {
            if !sections.contains(guideline) {
                sections.push(guideline.clone());
            }
        }
    }
    let mut definitions: Vec<providers::ToolDefinition> = tools
        .iter()
        .map(|tool| {
            let definition = tool.definition();
            providers::ToolDefinition::new(
                definition.name,
                definition.description,
                definition.parameters,
            )
        })
        .collect();
    for definition in &session.client_tools {
        definitions.push(providers::ToolDefinition::new(
            definition.name.clone(),
            definition.description.clone(),
            definition.parameters.clone(),
        ));
    }
    let budget = ContextBudget::new(selection.context_window, selection.max_output_tokens);
    let request = providers::TextRequest::new(selection.model_id.clone(), messages)
        .with_system(sections.join("\n\n"))
        .with_tools(definitions)
        .with_thinking_level(selection.thinking_level)
        .with_session_id(session.handle.session_id().as_str());
    let estimated = crate::context::estimate_request_tokens(&request);
    request.with_max_output_tokens(
        budget.request_output_tokens(estimated, selection.context_window),
    )
}

struct TemporaryTurn {
    blocks: Vec<TemporaryBlock>,
    text: String,
    calls: Vec<TemporaryCall>,
    reason: Option<providers::FinishReason>,
}

impl TemporaryTurn {
    fn all_calls_complete(&self) -> bool {
        !self.calls.is_empty() && self.calls.iter().all(|call| call.completed)
    }
}

enum TemporaryBlock {
    Text {
        block_id: String,
        text: String,
    },
    Thinking {
        block_id: String,
        text: String,
        replay: Option<providers::ReasoningReplay>,
    },
    ToolCall {
        block_id: String,
        id: String,
        name: String,
        arguments: Value,
    },
}

impl TemporaryBlock {
    fn block_id(&self) -> &str {
        match self {
            Self::Text { block_id, .. }
            | Self::Thinking { block_id, .. }
            | Self::ToolCall { block_id, .. } => block_id,
        }
    }
}

struct TemporaryCall {
    id: String,
    name: String,
    arguments: Value,
    completed: bool,
}

async fn model_turn(
    inner: &Arc<RuntimeInner>,
    input: &TemporaryRunInput,
    request: providers::TextRequest,
) -> Result<TemporaryTurn, AgentError> {
    let mut stream = tokio::select! {
        _ = input.run.cancel.cancelled() => return Err(AgentError::Cancelled),
        stream = inner
            .dependencies
            .model
            .stream(input.selection.clone(), request, input.run.cancel.clone()) => stream,
    }?;
    let mut turn = TemporaryTurn {
        blocks: Vec::new(),
        text: String::new(),
        calls: Vec::new(),
        reason: None,
    };
    loop {
        let item = tokio::select! {
            _ = input.run.cancel.cancelled() => return Err(AgentError::Cancelled),
            item = stream.next() => item,
        };
        let Some(item) = item else {
            break;
        };
        match item.map_err(AgentError::from)? {
            providers::TextEvent::TextDelta { block_id, text } => {
                let position = ensure_block(&mut turn, &block_id, TemporaryBlockKind::Text);
                if let Some(block) = turn.blocks.get_mut(position) {
                    match block {
                        TemporaryBlock::Text { text: content, .. } => content.push_str(&text),
                        TemporaryBlock::Thinking { .. } | TemporaryBlock::ToolCall { .. } => {}
                    }
                }
            }
            providers::TextEvent::ThinkingDelta { block_id, text } => {
                let position = ensure_block(&mut turn, &block_id, TemporaryBlockKind::Thinking);
                if let Some(TemporaryBlock::Thinking { text: content, .. }) =
                    turn.blocks.get_mut(position)
                {
                    content.push_str(&text);
                }
            }
            providers::TextEvent::ReasoningReplay { block_id, data } => {
                let position = ensure_block(&mut turn, &block_id, TemporaryBlockKind::Thinking);
                if let Some(TemporaryBlock::Thinking { replay, .. }) = turn.blocks.get_mut(position)
                {
                    *replay = Some(data);
                }
            }
            providers::TextEvent::ToolCallStarted {
                block_id,
                call_id,
                name,
            } => {
                ensure_call(&mut turn, &call_id, &name, Value::Null);
                let position = ensure_block(&mut turn, &block_id, TemporaryBlockKind::ToolCall);
                if let Some(TemporaryBlock::ToolCall {
                    id,
                    name: call_name,
                    ..
                }) = turn.blocks.get_mut(position)
                {
                    *id = call_id;
                    *call_name = name;
                }
            }
            providers::TextEvent::ToolCallArguments { .. } => {}
            providers::TextEvent::ToolCallFinished {
                block_id,
                call_id,
                arguments,
            } => {
                let name = turn
                    .calls
                    .iter()
                    .find(|call| call.id == call_id)
                    .map(|call| call.name.clone())
                    .unwrap_or_default();
                ensure_call(&mut turn, &call_id, &name, arguments.clone());
                if let Some(call) = turn.calls.iter_mut().find(|call| call.id == call_id) {
                    call.arguments = arguments.clone();
                    call.completed = true;
                }
                let position = ensure_block(&mut turn, &block_id, TemporaryBlockKind::ToolCall);
                if let Some(TemporaryBlock::ToolCall {
                    id,
                    name: call_name,
                    arguments: call_arguments,
                    ..
                }) = turn.blocks.get_mut(position)
                {
                    *id = call_id;
                    *call_name = name;
                    *call_arguments = arguments;
                }
            }
            providers::TextEvent::Usage(_) => {}
            providers::TextEvent::Finished { reason } => {
                turn.reason = Some(reason);
            }
            _ => {}
        }
    }
    if turn.reason.is_none() {
        return Err(AgentError::Provider(
            providers::ProviderError::bad_response("incomplete text stream"),
        ));
    }
    if matches!(turn.reason, Some(providers::FinishReason::ToolCalls)) && !turn.all_calls_complete()
    {
        return Err(AgentError::Provider(
            providers::ProviderError::bad_response("incomplete text stream"),
        ));
    }
    turn.text = turn
        .blocks
        .iter()
        .filter_map(|block| match block {
            TemporaryBlock::Text { text, .. } => Some(text.as_str()),
            TemporaryBlock::Thinking { .. } | TemporaryBlock::ToolCall { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(turn)
}

enum TemporaryBlockKind {
    Text,
    Thinking,
    ToolCall,
}

fn ensure_block(turn: &mut TemporaryTurn, block_id: &str, kind: TemporaryBlockKind) -> usize {
    if let Some(position) = turn
        .blocks
        .iter()
        .position(|block| block.block_id() == block_id && block_matches(block, &kind))
    {
        return position;
    }
    turn.blocks.push(match kind {
        TemporaryBlockKind::Text => TemporaryBlock::Text {
            block_id: block_id.to_owned(),
            text: String::new(),
        },
        TemporaryBlockKind::Thinking => TemporaryBlock::Thinking {
            block_id: block_id.to_owned(),
            text: String::new(),
            replay: None,
        },
        TemporaryBlockKind::ToolCall => TemporaryBlock::ToolCall {
            block_id: block_id.to_owned(),
            id: String::new(),
            name: String::new(),
            arguments: Value::Null,
        },
    });
    turn.blocks.len() - 1
}

fn block_matches(block: &TemporaryBlock, kind: &TemporaryBlockKind) -> bool {
    matches!(
        (block, kind),
        (TemporaryBlock::Text { .. }, TemporaryBlockKind::Text)
            | (
                TemporaryBlock::Thinking { .. },
                TemporaryBlockKind::Thinking
            )
            | (
                TemporaryBlock::ToolCall { .. },
                TemporaryBlockKind::ToolCall
            )
    )
}

fn ensure_call(turn: &mut TemporaryTurn, id: &str, name: &str, arguments: Value) {
    if let Some(call) = turn.calls.iter_mut().find(|call| call.id == id) {
        if call.name.is_empty() {
            call.name = name.to_owned();
        }
        if !arguments.is_null() {
            call.arguments = arguments;
        }
        return;
    }
    turn.calls.push(TemporaryCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
        completed: false,
    });
}

fn temporary_tool_signature(calls: &[TemporaryCall]) -> String {
    calls
        .iter()
        .map(|call| format!("{}:{}", call.name, call.arguments))
        .collect::<Vec<_>>()
        .join("|")
}

async fn execute_tools(
    inner: &Arc<RuntimeInner>,
    input: &TemporaryRunInput,
    calls: &[TemporaryCall],
    tool_results: &mut Vec<TemporaryToolResult>,
) -> Result<bool, AgentError> {
    let mut index = 0usize;
    let mut all_failed = true;
    while index < calls.len() {
        if let Err(error) = input.run.pause_boundary().await {
            cancel_remaining_calls(input, &calls[index..], tool_results);
            return Err(error);
        }
        if input.run.cancel.is_cancelled() {
            cancel_remaining_calls(input, &calls[index..], tool_results);
            return Err(AgentError::Cancelled);
        }
        let mode = tool_mode(&input.session, &input.tools, &calls[index].name);
        if mode == ExecutionMode::Parallel {
            let mut end = index + 1;
            while end < calls.len()
                && tool_mode(&input.session, &input.tools, &calls[end].name)
                    == ExecutionMode::Parallel
            {
                end += 1;
            }
            let futures = calls[index..end]
                .iter()
                .map(|call| execute_tool(inner, input, call));
            let executions = futures::future::join_all(futures).await;
            let mut stop_error = None;
            for (call, execution) in calls[index..end].iter().zip(executions) {
                if matches!(&execution, ToolExecution::Output(output) if !output.failed) {
                    all_failed = false;
                }
                if let Err(error) = finish_tool(input, call, execution, tool_results)
                    && stop_error.is_none()
                {
                    stop_error = Some(error);
                }
            }
            index = end;
            if let Some(error) = stop_error {
                cancel_remaining_calls(input, &calls[index..], tool_results);
                return Err(error);
            }
        } else {
            let execution = execute_tool(inner, input, &calls[index]).await;
            if matches!(&execution, ToolExecution::Output(output) if !output.failed) {
                all_failed = false;
            }
            let result = finish_tool(input, &calls[index], execution, tool_results);
            index += 1;
            if let Err(error) = result {
                cancel_remaining_calls(input, &calls[index..], tool_results);
                return Err(error);
            }
        }
    }
    Ok(all_failed)
}

fn cancel_remaining_calls(
    input: &TemporaryRunInput,
    remaining: &[TemporaryCall],
    tool_results: &mut Vec<TemporaryToolResult>,
) {
    for call in remaining {
        let output = ToolOutput::failure("已停止生成");
        append_temporary_tool_result(&input.session, call, &output);
        input
            .run
            .emit(TemporaryEvent::ToolResult(TemporaryToolResult::new(
                call.id.clone(),
                call.name.clone(),
                output.clone(),
            )));
        tool_results.push(TemporaryToolResult::new(
            call.id.clone(),
            call.name.clone(),
            output,
        ));
    }
}

fn append_temporary_tool_result(
    session: &TemporarySession,
    call: &TemporaryCall,
    output: &ToolOutput,
) {
    let text = output.text_content();
    let images = output
        .content
        .iter()
        .filter_map(|content| match content {
            ToolContent::Text(_) => None,
            ToolContent::Image { mime_type, bytes } => {
                Some(providers::MediaInput::bytes(mime_type, bytes.clone()))
            }
        })
        .collect();
    session
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(providers::Message::new(
            providers::MessageRole::Tool,
            vec![providers::MessageBlock::tool_result(
                call.id.clone(),
                text,
                images,
                output.failed,
            )],
        ));
}

fn tool_mode(
    session: &TemporarySession,
    tools: &[Arc<dyn crate::contracts::Tool>],
    name: &str,
) -> ExecutionMode {
    if let Some(tool) = tools.iter().find(|tool| tool.definition().name == name) {
        return tool.definition().execution_mode;
    }
    session
        .client_tools
        .iter()
        .find(|tool| tool.name == name)
        .map(|tool| tool.execution_mode)
        .unwrap_or(ExecutionMode::Sequential)
}

enum ToolExecution {
    Output(ToolOutput),
    Cancelled,
    Unknown(String),
}

async fn execute_tool(
    inner: &Arc<RuntimeInner>,
    input: &TemporaryRunInput,
    call: &TemporaryCall,
) -> ToolExecution {
    if let Some(definition) = input
        .session
        .client_tools
        .iter()
        .find(|tool| tool.name == call.name)
    {
        if let Err(message) = validate_arguments(&definition.parameters, &call.arguments) {
            return ToolExecution::Output(ToolOutput::failure(format!("工具参数无效：{message}")));
        }
        return execute_client_tool(input, call).await;
    }
    let Some(tool) = input
        .tools
        .iter()
        .find(|tool| tool.definition().name == call.name)
        .cloned()
    else {
        return ToolExecution::Output(ToolOutput::failure("未知工具"));
    };
    let definition = tool.definition();
    if let Err(message) = validate_arguments(&definition.parameters, &call.arguments) {
        return ToolExecution::Output(ToolOutput::failure(format!("工具参数无效：{message}")));
    }
    let progress = {
        let run = input.run.clone();
        let id = call.id.clone();
        let name = call.name.clone();
        Arc::new(move |update: ToolUpdate| {
            run.emit(TemporaryEvent::ToolResult(TemporaryToolResult::new(
                id.clone(),
                name.clone(),
                ToolOutput {
                    content: update.content,
                    failed: false,
                    details: update.details,
                    usage: None,
                },
            )));
        }) as crate::contracts::ToolProgress
    };
    let context = ToolContext::new(
        input.run.id.clone(),
        input.session.handle.clone(),
        input.run.cancel.clone(),
        inner.dependencies.questions.clone(),
    )
    .with_progress(progress);
    let invocation = ToolInvocation {
        call_id: call.id.clone(),
        name: call.name.clone(),
        arguments: call.arguments.clone(),
    };
    let future = tool.execute(invocation, context);
    let result = tokio::select! {
        _ = input.run.cancel.cancelled() => Err(ToolError::Cancelled),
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
    match result {
        Ok(output) => ToolExecution::Output(output),
        Err(ToolError::Cancelled) => ToolExecution::Cancelled,
        Err(ToolError::ResultUnknown(message)) => ToolExecution::Unknown(message),
        Err(error) => ToolExecution::Output(ToolOutput::failure(error.to_string())),
    }
}

async fn execute_client_tool(input: &TemporaryRunInput, call: &TemporaryCall) -> ToolExecution {
    let call_id = uuid::Uuid::new_v4().to_string();
    let (sender, receiver) = oneshot::channel();
    input
        .run
        .pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(
            call_id.clone(),
            PendingClientCall {
                name: call.name.clone(),
                tool_call_id: call.id.clone(),
                sender,
            },
        );
    input.run.emit(TemporaryEvent::ClientTool {
        call_id: call_id.clone(),
        tool_call_id: call.id.clone(),
        name: call.name.clone(),
        arguments: call.arguments.clone(),
    });
    let execution = tokio::select! {
        _ = input.run.cancel.cancelled() => ToolExecution::Cancelled,
        result = receiver => match result {
            Ok(ClientToolResult::Completed(output)) | Ok(ClientToolResult::Partial(output)) => {
                ToolExecution::Output(output)
            }
            Ok(ClientToolResult::Failed(message)) => {
                ToolExecution::Output(ToolOutput::failure(message))
            }
            Err(_) => ToolExecution::Cancelled,
        },
    };
    if matches!(execution, ToolExecution::Cancelled) {
        input
            .run
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&call_id);
    }
    execution
}

fn finish_tool(
    input: &TemporaryRunInput,
    call: &TemporaryCall,
    execution: ToolExecution,
    tool_results: &mut Vec<TemporaryToolResult>,
) -> Result<(), AgentError> {
    match execution {
        ToolExecution::Output(output) => {
            append_temporary_tool_result(&input.session, call, &output);
            input
                .run
                .emit(TemporaryEvent::ToolResult(TemporaryToolResult::new(
                    call.id.clone(),
                    call.name.clone(),
                    output.clone(),
                )));
            tool_results.push(TemporaryToolResult::new(
                call.id.clone(),
                call.name.clone(),
                output,
            ));
            Ok(())
        }
        ToolExecution::Cancelled => {
            let output = ToolOutput::failure("已停止生成");
            append_temporary_tool_result(&input.session, call, &output);
            input
                .run
                .emit(TemporaryEvent::ToolResult(TemporaryToolResult::new(
                    call.id.clone(),
                    call.name.clone(),
                    output.clone(),
                )));
            tool_results.push(TemporaryToolResult::new(
                call.id.clone(),
                call.name.clone(),
                output,
            ));
            Err(AgentError::Cancelled)
        }
        ToolExecution::Unknown(message) => {
            let output = ToolOutput::failure(format!("工具结果未知：{message}"));
            append_temporary_tool_result(&input.session, call, &output);
            input
                .run
                .emit(TemporaryEvent::ToolResult(TemporaryToolResult::new(
                    call.id.clone(),
                    call.name.clone(),
                    output.clone(),
                )));
            tool_results.push(TemporaryToolResult::new(
                call.id.clone(),
                call.name.clone(),
                output,
            ));
            Err(AgentError::ToolResultUnknown(message))
        }
    }
}

async fn maybe_compact(
    inner: &Arc<RuntimeInner>,
    input: &TemporaryRunInput,
    budget: &ContextBudget,
    estimated: u64,
) -> bool {
    let messages = input
        .session
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let split = match messages
        .iter()
        .rposition(|message| message.role == providers::MessageRole::User)
    {
        Some(position) if position > 0 => position,
        _ => match messages
            .iter()
            .rposition(|message| message.role == providers::MessageRole::Assistant)
        {
            Some(position) if position > 0 => position,
            _ => return false,
        },
    };
    let older =
        providers::TextRequest::new(input.selection.model_id.clone(), messages[..split].to_vec());
    let older_tokens = crate::context::estimate_request_tokens(&older);
    if older_tokens < budget.min_reclaim_tokens() {
        return false;
    }
    let (previous, older_messages) = split_previous_summary(messages[..split].to_vec());
    let lines = crate::compaction::serialize_provider_messages(&older_messages);
    if lines.is_empty() {
        return false;
    }
    let summary_out = budget.summary_output_tokens();
    let input_cap = budget
        .context_window
        .saturating_sub(summary_out)
        .saturating_sub(crate::compaction::prompt_tokens(previous.as_deref(), None))
        .saturating_sub(budget.buffer);
    let chunks = crate::compaction::pack_chunks(
        &lines,
        crate::compaction::chunk_capacity(
            input_cap,
            previous.as_deref().unwrap_or_default(),
            summary_out,
        ),
    );
    if chunks.is_empty() {
        return false;
    }
    let mut summary = previous.unwrap_or_default();
    for chunk in &chunks {
        let request = providers::TextRequest::new(
            input.selection.model_id.clone(),
            vec![providers::Message::new(
                providers::MessageRole::User,
                vec![providers::MessageBlock::text(
                    crate::compaction::summary_prompt(
                        (!summary.is_empty()).then_some(summary.as_str()),
                        chunk,
                        None,
                    ),
                )],
            )],
        )
        .with_system(crate::compaction::SYSTEM_PROMPT.to_owned())
        .with_max_output_tokens(summary_out)
        .with_session_id(input.session.handle.session_id().as_str());
        let stream = tokio::select! {
            _ = input.run.cancel.cancelled() => { return false; }
            stream = inner
                .dependencies
                .model
                .stream(input.selection.clone(), request, input.run.cancel.clone()) => stream,
        };
        let Ok(mut stream) = stream else {
            logging::warn!("agent.temporary_compaction_request_failed");
            return false;
        };
        let mut chunk_summary = String::new();
        let mut finished = None;
        loop {
            let item = tokio::select! {
                _ = input.run.cancel.cancelled() => { return false; }
                item = stream.next() => item,
            };
            let Some(item) = item else {
                break;
            };
            match item {
                Ok(providers::TextEvent::TextDelta { text, .. }) => {
                    chunk_summary.push_str(&text);
                }
                Ok(providers::TextEvent::Finished { reason }) => {
                    finished = Some(reason);
                    break;
                }
                Ok(_) => {}
                Err(error) => {
                    logging::warn!(
                        error.code = error.code(),
                        "agent.temporary_compaction_failed"
                    );
                    return false;
                }
            }
        }
        if input.run.cancel.is_cancelled() {
            return false;
        }
        let failure = match finished {
            Some(providers::FinishReason::Stop) => None,
            Some(providers::FinishReason::Length) => Some("length"),
            Some(providers::FinishReason::ContentFilter) => Some("content_filter"),
            Some(_) => Some("other"),
            None => Some("stream_ended"),
        };
        if let Some(reason) = failure {
            logging::warn!(reason, "agent.temporary_compaction_failed");
            return false;
        }
        if chunk_summary.trim().is_empty() {
            logging::warn!(
                reason = "empty_summary",
                "agent.temporary_compaction_failed"
            );
            return false;
        }
        summary = chunk_summary.trim().to_owned();
    }
    let summary = summary.trim().to_owned();
    if summary.is_empty() {
        return false;
    }
    let summary_block = providers::MessageBlock::text(format!("## Context Summary\n{summary}"));
    let replacement = providers::TextRequest::new(
        input.selection.model_id.clone(),
        vec![providers::Message::new(
            providers::MessageRole::User,
            vec![summary_block.clone()],
        )],
    );
    let replacement_tokens = crate::context::estimate_request_tokens(&replacement);
    if older_tokens.saturating_sub(replacement_tokens) < budget.min_reclaim_tokens() {
        logging::warn!(reason = "no_savings", "agent.temporary_compaction_failed");
        return false;
    }
    let mut tail: Vec<providers::Message> = messages.into_iter().skip(split).collect();
    let compacted = if tail
        .first()
        .is_some_and(|message| message.role == providers::MessageRole::User)
    {
        if let Some(first) = tail.first_mut() {
            first.blocks.insert(0, summary_block);
        }
        tail
    } else {
        let mut compacted = vec![providers::Message::new(
            providers::MessageRole::User,
            vec![summary_block],
        )];
        compacted.extend(tail);
        compacted
    };
    *input
        .session
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = compacted;
    logging::info!(tokens = estimated, "agent.temporary_session_compacted");
    true
}

fn split_previous_summary(
    mut messages: Vec<providers::Message>,
) -> (Option<String>, Vec<providers::Message>) {
    let summary = messages.first().and_then(|message| {
        if message.role != providers::MessageRole::User {
            return None;
        }
        let providers::MessageBlock::Text(text) = message.blocks.first()? else {
            return None;
        };
        let summary = text.strip_prefix("## Context Summary\n")?.trim().to_owned();
        (!summary.is_empty()).then_some(summary)
    });
    if summary.is_some()
        && let Some(first) = messages.first_mut()
    {
        first.blocks.remove(0);
        if first.blocks.is_empty() {
            messages.remove(0);
        }
    }
    (summary, messages)
}

#[cfg(test)]
mod tests {
    use super::{
        ModelSelection, Mutex, SessionHandle, TemporaryBlock, TemporarySession, TemporaryTurn,
        WorkspaceId, append_assistant, build_request,
    };
    use super::{TemporaryCall, TemporaryOutcome, temporary_tool_signature};
    use crate::contracts::{AgentError, RunOutcome};
    use serde_json::json;

    #[test]
    fn temporary_outcome_maps_turn_and_tool_loop_limits_to_limited() {
        match TemporaryOutcome::failed(AgentError::TurnLimitReached) {
            TemporaryOutcome::Failed { outcome, error } => {
                assert_eq!(outcome, RunOutcome::Limited(AgentError::TurnLimitReached));
                assert_eq!(error, AgentError::TurnLimitReached);
            }
            TemporaryOutcome::Completed { .. } => panic!("expected failed outcome"),
        }
        match TemporaryOutcome::failed(AgentError::ToolLoopDetected) {
            TemporaryOutcome::Failed { outcome, error } => {
                assert_eq!(outcome, RunOutcome::Limited(AgentError::ToolLoopDetected));
                assert_eq!(error, AgentError::ToolLoopDetected);
            }
            TemporaryOutcome::Completed { .. } => panic!("expected failed outcome"),
        }
    }

    #[test]
    fn temporary_tool_signature_distinguishes_arguments() {
        let first = vec![TemporaryCall {
            id: "1".to_owned(),
            name: "read".to_owned(),
            arguments: json!({"path": "a.txt"}),
            completed: true,
        }];
        let same = vec![TemporaryCall {
            id: "2".to_owned(),
            name: "read".to_owned(),
            arguments: json!({"path": "a.txt"}),
            completed: true,
        }];
        let different = vec![TemporaryCall {
            id: "3".to_owned(),
            name: "read".to_owned(),
            arguments: json!({"path": "b.txt"}),
            completed: true,
        }];
        assert_eq!(
            temporary_tool_signature(&first),
            temporary_tool_signature(&same)
        );
        assert_ne!(
            temporary_tool_signature(&first),
            temporary_tool_signature(&different)
        );
    }

    #[test]
    fn previous_summary_is_extracted_once_for_recompaction() {
        let messages = vec![
            providers::Message::new(
                providers::MessageRole::User,
                vec![
                    providers::MessageBlock::text("## Context Summary\nold summary"),
                    providers::MessageBlock::text("original question"),
                ],
            ),
            providers::Message::new(
                providers::MessageRole::Assistant,
                vec![providers::MessageBlock::text("answer")],
            ),
        ];
        let (summary, remaining) = super::split_previous_summary(messages);
        assert_eq!(summary.as_deref(), Some("old summary"));
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].blocks.len(), 1);
        assert_eq!(
            remaining[0].blocks[0],
            providers::MessageBlock::text("original question")
        );
        let lines = crate::compaction::serialize_provider_messages(&remaining);
        assert!(!lines.iter().any(|line| line.contains("old summary")));
        assert!(lines.iter().any(|line| line.contains("original question")));
    }

    #[test]
    fn previous_summary_is_not_extracted_without_the_marker() {
        let messages = vec![providers::Message::new(
            providers::MessageRole::User,
            vec![providers::MessageBlock::text("ordinary question")],
        )];
        let (summary, remaining) = super::split_previous_summary(messages);
        assert!(summary.is_none());
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].blocks.len(), 1);
    }

    #[test]
    fn append_assistant_filters_empty_blocks_and_gates_reasoning_replay() {
        let session = TemporarySession {
            workspace: WorkspaceId::new(),
            handle: SessionHandle::for_snapshot(),
            system_prompt: None,
            tool_names: Vec::new(),
            client_tools: Vec::new(),
            history: Mutex::new(Vec::new()),
            active: Mutex::new(None),
            starting: tokio::sync::Mutex::new(()),
        };
        let anthropic = ModelSelection::new(
            "anthropic",
            providers::Protocol::AnthropicMessages,
            "claude",
            100_000,
            4_096,
        );
        let replay = providers::ReasoningReplay::new(
            "anthropic",
            providers::Protocol::AnthropicMessages,
            json!({"signature": "sig-1"}),
        );
        let truncated = TemporaryTurn {
            blocks: vec![
                TemporaryBlock::Text {
                    block_id: "t0".to_owned(),
                    text: String::new(),
                },
                TemporaryBlock::Thinking {
                    block_id: "th0".to_owned(),
                    text: String::new(),
                    replay: Some(replay.clone()),
                },
                TemporaryBlock::Thinking {
                    block_id: "th1".to_owned(),
                    text: "partial thought".to_owned(),
                    replay: Some(replay.clone()),
                },
            ],
            text: String::new(),
            calls: Vec::new(),
            reason: Some(providers::FinishReason::Length),
        };
        append_assistant(&session, &anthropic, &truncated);
        let history = session.history.lock().expect("history");
        assert_eq!(history.len(), 1);
        assert_eq!(
            history[0].blocks,
            vec![providers::MessageBlock::thinking("partial thought", None)]
        );
        drop(history);

        let clean = TemporaryTurn {
            blocks: vec![
                TemporaryBlock::Text {
                    block_id: "t1".to_owned(),
                    text: String::new(),
                },
                TemporaryBlock::Thinking {
                    block_id: "th2".to_owned(),
                    text: "thought".to_owned(),
                    replay: Some(replay.clone()),
                },
                TemporaryBlock::Text {
                    block_id: "t2".to_owned(),
                    text: "answer".to_owned(),
                },
            ],
            text: "answer".to_owned(),
            calls: Vec::new(),
            reason: Some(providers::FinishReason::Stop),
        };
        append_assistant(&session, &anthropic, &clean);
        let history = session.history.lock().expect("history");
        assert_eq!(history.len(), 2);
        assert_eq!(
            history[1].blocks,
            vec![
                providers::MessageBlock::thinking("thought", Some(replay)),
                providers::MessageBlock::text("answer"),
            ]
        );
    }

    #[test]
    fn build_request_strips_foreign_reasoning_replay_across_provider_switch() {
        let session = TemporarySession {
            workspace: WorkspaceId::new(),
            handle: SessionHandle::for_snapshot(),
            system_prompt: None,
            tool_names: Vec::new(),
            client_tools: Vec::new(),
            history: Mutex::new(Vec::new()),
            active: Mutex::new(None),
            starting: tokio::sync::Mutex::new(()),
        };
        let anthropic = ModelSelection::new(
            "anthropic",
            providers::Protocol::AnthropicMessages,
            "claude",
            100_000,
            4_096,
        );
        let openai = ModelSelection::new(
            "openai",
            providers::Protocol::OpenAiResponses,
            "gpt-5",
            100_000,
            4_096,
        );
        let replay = providers::ReasoningReplay::new(
            "anthropic",
            providers::Protocol::AnthropicMessages,
            json!({"signature": "sig-2"}),
        );
        let turn = TemporaryTurn {
            blocks: vec![
                TemporaryBlock::Thinking {
                    block_id: "th".to_owned(),
                    text: "thought".to_owned(),
                    replay: Some(replay.clone()),
                },
                TemporaryBlock::Text {
                    block_id: "t".to_owned(),
                    text: "done".to_owned(),
                },
            ],
            text: "done".to_owned(),
            calls: Vec::new(),
            reason: Some(providers::FinishReason::Stop),
        };
        append_assistant(&session, &anthropic, &turn);
        let same_request = build_request(&session, &anthropic, &[]);
        assert_eq!(
            same_request.messages[0].blocks[0],
            providers::MessageBlock::thinking("thought", Some(replay))
        );
        let switched_request = build_request(&session, &openai, &[]);
        assert_eq!(
            switched_request.messages[0].blocks[0],
            providers::MessageBlock::thinking("thought", None)
        );
    }
}
