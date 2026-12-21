use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::StreamExt;
use serde_json::{Map, Value, json};

use crate::contracts::{
    AgentError, AgentEvent, DeliveryMode, ModelSelection, ToolCallView, ToolStatus, usage_to_value,
};
use crate::runtime::{
    Compaction, RuntimeInner, SessionState, StreamingMessage, StreamingPart, TurnState,
    record_compaction_result,
};
use crate::session::now_iso;

const RETRY_DELAYS_MS: [u64; 3] = [2_000, 4_000, 8_000];
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Turn {
    blocks: Vec<TurnBlock>,
    pub(crate) calls: Vec<TurnCall>,
    usage: providers::TokenUsage,
    pub(crate) reason: Option<providers::FinishReason>,
    pub(crate) decode_ms: u64,
}

enum RetryWake {
    Elapsed,
    Steered,
    Cancelled,
}

impl Turn {
    pub(crate) fn all_calls_complete(&self) -> bool {
        !self.calls.is_empty() && self.calls.iter().all(|call| call.completed)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TurnBlockKind {
    Text,
    Thinking,
    ToolCall,
}

struct TurnBlock {
    id: String,
    call_id: String,
    kind: TurnBlockKind,
    text: String,
    replay: Option<providers::ReasoningReplay>,
    arguments: Value,
    name: String,
    done: bool,
    thinking_started: Option<Instant>,
    duration_ms: Option<u64>,
}

pub(crate) struct TurnCall {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) arguments: Value,
    completed: bool,
}

impl RuntimeInner {
    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    pub(crate) async fn model_turn(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        selection: &ModelSelection,
        tools: &[Arc<dyn crate::contracts::Tool>],
        mut request: providers::TextRequest,
        cancel: &types::CancellationToken,
        turn_index: usize,
        logical: &mut TurnState,
    ) -> Result<Turn, AgentError> {
        let mut attempt = 0usize;
        let mut offload_rebuilds = 0usize;
        let mut retry_message: Option<String> = None;
        let mut context_compacted = false;
        loop {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let stream = match self
                .dependencies
                .model
                .stream(selection.clone(), request.clone(), cancel.clone())
                .await
            {
                Ok(stream) => stream,
                Err(error) => {
                    if let providers::ProviderError::RequestTooLarge {
                        budget,
                        limit,
                        size,
                        ..
                    } = &error
                        && matches!(
                            budget,
                            providers::RequestBudget::Images | providers::RequestBudget::Request
                        )
                        && offload_rebuilds < crate::context::MAX_IMAGE_OFFLOAD_REBUILDS
                        && self
                            .offload_images_for_request(state, &request, *limit, *size, *budget)
                            .await?
                    {
                        offload_rebuilds += 1;
                        request = self
                            .build_request_excluding(
                                state,
                                selection,
                                tools,
                                logical.current(),
                                retry_message.as_deref(),
                                cancel,
                            )
                            .await?;
                        continue;
                    }
                    if matches!(
                        &error,
                        providers::ProviderError::RequestTooLarge {
                            budget: providers::RequestBudget::Images
                                | providers::RequestBudget::Request,
                            ..
                        }
                    ) {
                        if !context_compacted {
                            context_compacted = true;
                            self.publish_retry(state, turn_index, logical.current());
                            Self::log_context_compaction(selection, &error);
                            match self
                                .compact_run(
                                    state,
                                    selection,
                                    None,
                                    retry_message.as_deref(),
                                    cancel,
                                )
                                .await
                            {
                                Ok(Compaction::Compacted) => {
                                    record_compaction_result(state, selection, true);
                                    request = self
                                        .build_request_excluding(
                                            state,
                                            selection,
                                            tools,
                                            logical.current(),
                                            retry_message.as_deref(),
                                            cancel,
                                        )
                                        .await?;
                                    continue;
                                }
                                Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                                    record_compaction_result(state, selection, false);
                                    return Err(AgentError::ContextOverflow);
                                }
                                Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                                Err(error) => return Err(error),
                            }
                        }
                        return Err(AgentError::ContextOverflow);
                    }
                    if !context_compacted && Self::is_context_overflow(&error) {
                        context_compacted = true;
                        self.publish_retry(state, turn_index, logical.current());
                        Self::log_context_compaction(selection, &error);
                        match self
                            .compact_run(state, selection, None, retry_message.as_deref(), cancel)
                            .await
                        {
                            Ok(Compaction::Compacted) => {
                                record_compaction_result(state, selection, true);
                                request = self
                                    .build_request_excluding(
                                        state,
                                        selection,
                                        tools,
                                        logical.current(),
                                        retry_message.as_deref(),
                                        cancel,
                                    )
                                    .await?;
                                continue;
                            }
                            Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                                record_compaction_result(state, selection, false)
                            }
                            Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                            Err(error) => return Err(error),
                        }
                    }
                    if attempt < RETRY_DELAYS_MS.len()
                        && error.retryable()
                        && let Some(delay) = retry_delay(attempt, provider_retry_after(&error))
                    {
                        self.publish_retry(state, turn_index, logical.current());
                        logging::debug!(
                            attempt,
                            wait_ms = delay.as_millis(),
                            provider_id = %selection.provider_id,
                            model_id = %selection.model_id,
                            error.code = error.code(),
                            status_code = Self::provider_status(&error),
                                "agent.request_retry"
                        );
                        self.publish_retry_scheduled(state, attempt, delay, &error);
                        if !self
                            .wake_after_retry(
                                state,
                                run_id,
                                selection,
                                tools,
                                delay,
                                cancel,
                                &mut request,
                                logical,
                                retry_message.as_deref(),
                            )
                            .await?
                        {
                            return Err(AgentError::Cancelled);
                        }
                        attempt += 1;
                        continue;
                    }
                    logging::warn!(
                        attempt,
                        provider_id = %selection.provider_id,
                        model_id = %selection.model_id,
                        error.code = error.code(),
                        status_code = Self::provider_status(&error),
                        "agent.request_retry_abandoned"
                    );
                    return Err(AgentError::from(error));
                }
            };
            let mut turn = Turn::default();
            match self
                .consume_turn(
                    state,
                    run_id,
                    stream,
                    logical.current(),
                    turn_index,
                    cancel,
                    &mut turn,
                    &mut retry_message,
                )
                .await
            {
                Ok(()) => return Ok(turn),
                Err(AgentError::Provider(error)) => {
                    if let providers::ProviderError::RequestTooLarge {
                        budget,
                        limit,
                        size,
                        ..
                    } = &error
                        && matches!(
                            budget,
                            providers::RequestBudget::Images | providers::RequestBudget::Request
                        )
                        && offload_rebuilds < crate::context::MAX_IMAGE_OFFLOAD_REBUILDS
                        && self
                            .offload_images_for_request(state, &request, *limit, *size, *budget)
                            .await?
                    {
                        offload_rebuilds += 1;
                        let timestamp = now_iso(self.dependencies.clock.as_ref());
                        let persisted = self
                            .persist_assistant(state, selection, &turn, &timestamp, true, cancel)
                            .await?;
                        if let Some(message_id) = persisted {
                            retry_message = Some(message_id);
                            self.publish_stats(state, selection);
                        }
                        self.publish_retry(state, turn_index, logical.current());
                        request = self
                            .build_request_excluding(
                                state,
                                selection,
                                tools,
                                logical.current(),
                                retry_message.as_deref(),
                                cancel,
                            )
                            .await?;
                        continue;
                    }
                    if matches!(
                        &error,
                        providers::ProviderError::RequestTooLarge {
                            budget: providers::RequestBudget::Images
                                | providers::RequestBudget::Request,
                            ..
                        }
                    ) {
                        if !context_compacted {
                            context_compacted = true;
                            let timestamp = now_iso(self.dependencies.clock.as_ref());
                            let persisted = self
                                .persist_assistant(
                                    state, selection, &turn, &timestamp, true, cancel,
                                )
                                .await?;
                            if let Some(message_id) = persisted {
                                retry_message = Some(message_id);
                                self.publish_stats(state, selection);
                            }
                            self.publish_retry(state, turn_index, logical.current());
                            Self::log_context_compaction(selection, &error);
                            match self
                                .compact_run(
                                    state,
                                    selection,
                                    None,
                                    retry_message.as_deref(),
                                    cancel,
                                )
                                .await
                            {
                                Ok(Compaction::Compacted) => {
                                    record_compaction_result(state, selection, true);
                                    request = self
                                        .build_request_excluding(
                                            state,
                                            selection,
                                            tools,
                                            logical.current(),
                                            retry_message.as_deref(),
                                            cancel,
                                        )
                                        .await?;
                                    continue;
                                }
                                Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                                    record_compaction_result(state, selection, false);
                                    return Err(AgentError::ContextOverflow);
                                }
                                Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                                Err(error) => return Err(error),
                            }
                        }
                        return Err(AgentError::ContextOverflow);
                    }
                    if !context_compacted && Self::is_context_overflow(&error) {
                        context_compacted = true;
                        let timestamp = now_iso(self.dependencies.clock.as_ref());
                        let persisted = self
                            .persist_assistant(state, selection, &turn, &timestamp, true, cancel)
                            .await?;
                        if let Some(message_id) = persisted {
                            retry_message = Some(message_id);
                            self.publish_stats(state, selection);
                        }
                        self.publish_retry(state, turn_index, logical.current());
                        Self::log_context_compaction(selection, &error);
                        match self
                            .compact_run(state, selection, None, retry_message.as_deref(), cancel)
                            .await
                        {
                            Ok(Compaction::Compacted) => {
                                record_compaction_result(state, selection, true);
                                request = self
                                    .build_request_excluding(
                                        state,
                                        selection,
                                        tools,
                                        logical.current(),
                                        retry_message.as_deref(),
                                        cancel,
                                    )
                                    .await?;
                                continue;
                            }
                            Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                                record_compaction_result(state, selection, false)
                            }
                            Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                            Err(error) => return Err(error),
                        }
                    }
                    if error.retryable() {
                        let timestamp = now_iso(self.dependencies.clock.as_ref());
                        let persisted = self
                            .persist_assistant(state, selection, &turn, &timestamp, true, cancel)
                            .await?;
                        if let Some(message_id) = persisted {
                            retry_message = Some(message_id);
                            self.publish_stats(state, selection);
                        }
                        if attempt < RETRY_DELAYS_MS.len()
                            && let Some(delay) = retry_delay(attempt, provider_retry_after(&error))
                        {
                            self.publish_retry(state, turn_index, logical.current());
                            logging::debug!(
                                attempt,
                                wait_ms = delay.as_millis(),
                                provider_id = %selection.provider_id,
                                model_id = %selection.model_id,
                                error.code = error.code(),
                                status_code = Self::provider_status(&error),
                                        "agent.request_retry"
                            );
                            self.publish_retry_scheduled(state, attempt, delay, &error);
                            if !self
                                .wake_after_retry(
                                    state,
                                    run_id,
                                    selection,
                                    tools,
                                    delay,
                                    cancel,
                                    &mut request,
                                    logical,
                                    retry_message.as_deref(),
                                )
                                .await?
                            {
                                return Err(AgentError::Cancelled);
                            }
                            attempt += 1;
                            continue;
                        }
                    }
                    logging::warn!(
                        attempt,
                        provider_id = %selection.provider_id,
                        model_id = %selection.model_id,
                        error.code = error.code(),
                        status_code = Self::provider_status(&error),
                        "agent.request_retry_abandoned"
                    );
                    return Err(AgentError::Provider(error));
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn is_context_overflow(error: &providers::ProviderError) -> bool {
        matches!(
            error,
            providers::ProviderError::RequestTooLarge {
                budget: providers::RequestBudget::Upstream | providers::RequestBudget::Request,
                ..
            }
        )
    }

    fn provider_status(error: &providers::ProviderError) -> Option<u16> {
        match error {
            providers::ProviderError::Unauthorized { status }
            | providers::ProviderError::InsufficientBalance { status }
            | providers::ProviderError::Server { status } => Some(*status),
            _ => None,
        }
    }

    fn log_context_compaction(selection: &ModelSelection, error: &providers::ProviderError) {
        logging::warn!(
            provider_id = %selection.provider_id,
            model_id = %selection.model_id,
            error.code = error.code(),
                "agent.context_compaction_started"
        );
    }

    fn publish_retry(&self, state: &SessionState, turn_index: usize, task_id: &str) {
        logging::debug!(turn = turn_index, "agent.request_retry");
        let mut streaming = state
            .streaming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        streaming.take();
        state.publish(AgentEvent::Retry {
            block_prefix: format!("{turn_index}:"),
            reply_to: Some(task_id.to_owned()),
        });
    }

    fn publish_retry_scheduled(
        &self,
        state: &SessionState,
        attempt: usize,
        delay: Duration,
        error: &providers::ProviderError,
    ) {
        state.publish(AgentEvent::RetryScheduled {
            attempt: u32::try_from(attempt.saturating_add(1)).unwrap_or(u32::MAX),
            attempts: u32::try_from(RETRY_DELAYS_MS.len()).unwrap_or(u32::MAX),
            wait_ms: u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
            error_code: error.code().to_owned(),
        });
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    async fn wake_after_retry(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        selection: &ModelSelection,
        tools: &[Arc<dyn crate::contracts::Tool>],
        delay: Duration,
        cancel: &types::CancellationToken,
        request: &mut providers::TextRequest,
        logical: &mut TurnState,
        excluded_message_id: Option<&str>,
    ) -> Result<bool, AgentError> {
        match self.retry_wait(state, run_id, delay, cancel).await {
            RetryWake::Elapsed => Ok(true),
            RetryWake::Cancelled => Ok(false),
            RetryWake::Steered => {
                if let Some(result) = self
                    .drain_queue(state, run_id, DeliveryMode::Steer, logical)
                    .await
                {
                    result?;
                }
                *request = self
                    .build_request_excluding(
                        state,
                        selection,
                        tools,
                        logical.current(),
                        excluded_message_id,
                        cancel,
                    )
                    .await?;
                Ok(true)
            }
        }
    }

    async fn retry_wait(
        &self,
        state: &SessionState,
        run_id: &types::RunId,
        delay: Duration,
        cancel: &types::CancellationToken,
    ) -> RetryWake {
        let deadline = Instant::now() + delay;
        loop {
            let notified = state.queue_notify.notified();
            if state.has_steering(run_id) {
                return RetryWake::Steered;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return RetryWake::Elapsed;
            }
            tokio::select! {
                _ = self.dependencies.clock.sleep(remaining, cancel.clone()) => {
                    return if cancel.is_cancelled() {
                        RetryWake::Cancelled
                    } else {
                        RetryWake::Elapsed
                    };
                }
                _ = cancel.cancelled() => return RetryWake::Cancelled,
                _ = notified => {}
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    async fn consume_turn(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        mut stream: crate::contracts::ModelEvents,
        task_id: &str,
        turn_index: usize,
        cancel: &types::CancellationToken,
        turn: &mut Turn,
        retry_message: &mut Option<String>,
    ) -> Result<(), AgentError> {
        let mut started: Option<Instant> = None;
        loop {
            let item = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    turn.decode_ms = decode_ms(started);
                    finish_active_thinking(turn, Instant::now(), None);
                    return Err(AgentError::Cancelled);
                }
                item = stream.next() => match item {
                    Some(item) => item,
                    None => break,
                },
            };
            let event = match item {
                Ok(event) => event,
                Err(error) => {
                    turn.decode_ms = decode_ms(started);
                    finish_active_thinking(turn, Instant::now(), None);
                    return Err(AgentError::from(error));
                }
            };
            if let Some(message_id) = retry_message.take() {
                let timestamp = now_iso(self.dependencies.clock.as_ref());
                self.commit(state, |document| {
                    document.append_custom(
                        "openflowRetriedMessage",
                        json!({"messageId": message_id}),
                        &timestamp,
                    )?;
                    Ok(())
                })
                .await?;
            }
            match event {
                providers::TextEvent::TextDelta { block_id, text } => {
                    let block_id = format!("{turn_index}:{block_id}");
                    finish_active_thinking(turn, Instant::now(), None);
                    if !text.is_empty() {
                        started.get_or_insert_with(Instant::now);
                    }
                    let position = ensure_block(turn, &block_id, TurnBlockKind::Text, "");
                    if let Some(block) = turn.blocks.get_mut(position) {
                        block.text.push_str(&text);
                    }
                    self.update_streaming_text(
                        state,
                        run_id,
                        task_id,
                        &block_id,
                        TurnBlockKind::Text,
                        &text,
                        false,
                        AgentEvent::Text {
                            block_id: block_id.clone(),
                            delta: Some(text.clone()),
                            content: None,
                            done: false,
                        },
                    );
                }
                providers::TextEvent::ThinkingDelta { block_id, text } => {
                    let block_id = format!("{turn_index}:{block_id}");
                    let now = Instant::now();
                    if !text.is_empty() {
                        started.get_or_insert(now);
                    }
                    let position = ensure_block(turn, &block_id, TurnBlockKind::Thinking, "");
                    finish_active_thinking(turn, now, Some(&block_id));
                    if let Some(block) = turn.blocks.get_mut(position) {
                        block.thinking_started.get_or_insert(now);
                        block.text.push_str(&text);
                    }
                    self.update_streaming_text(
                        state,
                        run_id,
                        task_id,
                        &block_id,
                        TurnBlockKind::Thinking,
                        &text,
                        false,
                        AgentEvent::Thinking {
                            block_id: block_id.clone(),
                            delta: Some(text.clone()),
                            content: None,
                            done: false,
                            duration_ms: None,
                        },
                    );
                }
                providers::TextEvent::ReasoningReplay { block_id, data } => {
                    let block_id = format!("{turn_index}:{block_id}");
                    let position = ensure_block(turn, &block_id, TurnBlockKind::Thinking, "");
                    if let Some(block) = turn.blocks.get_mut(position) {
                        block.replay = Some(data);
                    }
                }
                providers::TextEvent::ToolCallStarted {
                    block_id,
                    call_id,
                    name,
                } => {
                    let block_id = format!("{turn_index}:{block_id}");
                    finish_active_thinking(turn, Instant::now(), None);
                    ensure_call(turn, &call_id, &name, Value::Null);
                    let position = ensure_block(turn, &block_id, TurnBlockKind::ToolCall, &name);
                    if let Some(block) = turn.blocks.get_mut(position) {
                        block.call_id = call_id.clone();
                        block.name = name.clone();
                        block.arguments = Value::Object(Default::default());
                    }
                    self.update_streaming_tool(
                        state,
                        run_id,
                        task_id,
                        &block_id,
                        &call_id,
                        &name,
                        Value::Object(Default::default()),
                        ToolStatus::Running,
                        None,
                        AgentEvent::Tool {
                            block_id: block_id.clone(),
                            call: ToolCallView {
                                id: call_id.clone(),
                                name: name.clone(),
                                arguments: Value::Object(Default::default()),
                                status: ToolStatus::Running,
                                result: None,
                                question: None,
                            },
                        },
                    );
                }
                providers::TextEvent::ToolCallArguments { delta, .. } => {
                    finish_active_thinking(turn, Instant::now(), None);
                    if !delta.is_empty() {
                        started.get_or_insert_with(Instant::now);
                    }
                }
                providers::TextEvent::ToolCallFinished {
                    block_id,
                    call_id,
                    arguments,
                } => {
                    let block_id = format!("{turn_index}:{block_id}");
                    finish_active_thinking(turn, Instant::now(), None);
                    let name = turn
                        .calls
                        .iter()
                        .find(|call| call.id == call_id)
                        .map(|call| call.name.clone())
                        .unwrap_or_default();
                    ensure_call(turn, &call_id, &name, arguments.clone());
                    if let Some(call) = turn.calls.iter_mut().find(|call| call.id == call_id) {
                        call.arguments = arguments.clone();
                        call.completed = true;
                    }
                    let position = ensure_block(turn, &block_id, TurnBlockKind::ToolCall, &name);
                    if let Some(block) = turn.blocks.get_mut(position) {
                        block.call_id = call_id.clone();
                        block.arguments = arguments.clone();
                    }
                    self.update_streaming_tool(
                        state,
                        run_id,
                        task_id,
                        &block_id,
                        &call_id,
                        &name,
                        arguments.clone(),
                        ToolStatus::Running,
                        None,
                        AgentEvent::Tool {
                            block_id: block_id.clone(),
                            call: ToolCallView {
                                id: call_id.clone(),
                                name: name.clone(),
                                arguments: arguments.clone(),
                                status: ToolStatus::Running,
                                result: None,
                                question: None,
                            },
                        },
                    );
                }
                providers::TextEvent::Usage(usage) => {
                    turn.usage.input = turn.usage.input.saturating_add(usage.input);
                    turn.usage.output = turn.usage.output.saturating_add(usage.output);
                    turn.usage.cache_read = turn.usage.cache_read.saturating_add(usage.cache_read);
                    turn.usage.cache_write =
                        turn.usage.cache_write.saturating_add(usage.cache_write);
                }
                providers::TextEvent::Finished { reason } => {
                    turn.reason = Some(reason);
                }
                _ => {}
            }
        }
        turn.decode_ms = decode_ms(started);
        finish_active_thinking(turn, Instant::now(), None);
        for block in &mut turn.blocks {
            if (block.kind == TurnBlockKind::Text || block.kind == TurnBlockKind::Thinking)
                && !block.done
            {
                block.done = true;
                let content = block.text.clone();
                match block.kind {
                    TurnBlockKind::Text => state.publish(AgentEvent::Text {
                        block_id: block.id.clone(),
                        delta: None,
                        content: Some(content),
                        done: true,
                    }),
                    TurnBlockKind::Thinking => state.publish(AgentEvent::Thinking {
                        block_id: block.id.clone(),
                        delta: None,
                        content: Some(content),
                        done: true,
                        duration_ms: block.duration_ms,
                    }),
                    TurnBlockKind::ToolCall => {}
                }
            }
        }
        if turn.reason.is_none() {
            return Err(AgentError::Provider(
                providers::ProviderError::bad_response("incomplete text stream"),
            ));
        }
        if matches!(turn.reason, Some(providers::FinishReason::ToolCalls))
            && !turn.all_calls_complete()
        {
            return Err(AgentError::Provider(
                providers::ProviderError::bad_response("incomplete text stream"),
            ));
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    fn update_streaming_text(
        &self,
        state: &SessionState,
        run_id: &types::RunId,
        task_id: &str,
        block_id: &str,
        kind: TurnBlockKind,
        text: &str,
        done: bool,
        event: AgentEvent,
    ) {
        let mut streaming = state
            .streaming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let message = streaming.get_or_insert_with(|| StreamingMessage {
            run_id: run_id.clone(),
            reply_to: task_id.to_owned(),
            parts: Vec::new(),
        });
        if message.run_id != *run_id {
            *message = StreamingMessage {
                run_id: run_id.clone(),
                reply_to: task_id.to_owned(),
                parts: Vec::new(),
            };
        }
        let position = message.parts.iter().position(|part| match (part, kind) {
            (StreamingPart::Text { id, .. }, TurnBlockKind::Text) => id == block_id,
            (StreamingPart::Thinking { id, .. }, TurnBlockKind::Thinking) => id == block_id,
            (StreamingPart::Tool { id, .. }, TurnBlockKind::ToolCall) => id == block_id,
            _ => false,
        });
        let position = match position {
            Some(position) => position,
            None => {
                message.parts.push(match kind {
                    TurnBlockKind::Text => StreamingPart::Text {
                        id: block_id.to_owned(),
                        content: String::new(),
                    },
                    TurnBlockKind::Thinking => StreamingPart::Thinking {
                        id: block_id.to_owned(),
                        content: String::new(),
                    },
                    TurnBlockKind::ToolCall => StreamingPart::Tool {
                        id: block_id.to_owned(),
                        call: ToolCallView {
                            id: block_id.to_owned(),
                            name: String::new(),
                            arguments: Value::Null,
                            status: ToolStatus::Running,
                            result: None,
                            question: None,
                        },
                    },
                });
                message.parts.len() - 1
            }
        };
        match message.parts.get_mut(position) {
            Some(StreamingPart::Text { content, .. })
            | Some(StreamingPart::Thinking { content, .. }) => {
                if done {
                    *content = text.to_owned();
                } else {
                    content.push_str(text);
                }
            }
            Some(StreamingPart::Tool { call, .. }) if !text.is_empty() => {
                call.result = Some(text.to_owned());
            }
            Some(StreamingPart::Tool { .. }) | None => {}
        }
        state.publish(event);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    fn update_streaming_tool(
        &self,
        state: &SessionState,
        run_id: &types::RunId,
        task_id: &str,
        block_id: &str,
        call_id: &str,
        name: &str,
        arguments: Value,
        status: ToolStatus,
        result: Option<String>,
        event: AgentEvent,
    ) {
        let mut streaming = state
            .streaming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let message = streaming.get_or_insert_with(|| StreamingMessage {
            run_id: run_id.clone(),
            reply_to: task_id.to_owned(),
            parts: Vec::new(),
        });
        if message.run_id != *run_id {
            *message = StreamingMessage {
                run_id: run_id.clone(),
                reply_to: task_id.to_owned(),
                parts: Vec::new(),
            };
        }
        let position = message
            .parts
            .iter()
            .position(|part| matches!(part, StreamingPart::Tool { id, .. } if id == block_id));
        let position = position.unwrap_or_else(|| {
            message.parts.push(StreamingPart::Tool {
                id: block_id.to_owned(),
                call: ToolCallView {
                    id: call_id.to_owned(),
                    name: name.to_owned(),
                    arguments: arguments.clone(),
                    status,
                    result: result.clone(),
                    question: None,
                },
            });
            message.parts.len() - 1
        });
        if let Some(StreamingPart::Tool { call, .. }) = message.parts.get_mut(position) {
            call.id = call_id.to_owned();
            call.name = name.to_owned();
            call.arguments = arguments;
            call.status = status;
            if result.is_some() {
                call.result = result;
            }
        }
        state.publish(event);
    }
}

fn finish_active_thinking(turn: &mut Turn, now: Instant, keep_block: Option<&str>) {
    for block in &mut turn.blocks {
        if block.kind != TurnBlockKind::Thinking || keep_block == Some(block.id.as_str()) {
            continue;
        }
        finish_thinking_block(block, now);
    }
}

fn finish_thinking_block(block: &mut TurnBlock, now: Instant) {
    if let Some(started) = block.thinking_started.take() {
        let elapsed = now.saturating_duration_since(started);
        block.duration_ms = Some(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
    }
}

fn ensure_block(turn: &mut Turn, id: &str, kind: TurnBlockKind, name: &str) -> usize {
    if let Some(position) = turn
        .blocks
        .iter()
        .position(|block| block.id == id && block.kind == kind)
    {
        return position;
    }
    turn.blocks.push(TurnBlock {
        id: id.to_owned(),
        call_id: String::new(),
        kind,
        text: String::new(),
        replay: None,
        arguments: Value::Null,
        name: name.to_owned(),
        done: false,
        thinking_started: None,
        duration_ms: None,
    });
    turn.blocks.len() - 1
}

fn ensure_call(turn: &mut Turn, id: &str, name: &str, arguments: Value) {
    if let Some(call) = turn.calls.iter_mut().find(|call| call.id == id) {
        if call.name.is_empty() {
            call.name = name.to_owned();
        }
        if !arguments.is_null() {
            call.arguments = arguments;
        }
        return;
    }
    turn.calls.push(TurnCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
        completed: false,
    });
}

impl RuntimeInner {
    pub(crate) async fn persist_assistant(
        &self,
        state: &Arc<SessionState>,
        selection: &ModelSelection,
        turn: &Turn,
        timestamp: &str,
        failed: bool,
        cancel: &types::CancellationToken,
    ) -> Result<Option<String>, AgentError> {
        if turn.blocks.is_empty() {
            return Ok(None);
        }
        let mut content = Vec::new();
        let mut reply_text = Vec::new();
        for block in &turn.blocks {
            match block.kind {
                TurnBlockKind::Text => {
                    if !block.text.is_empty() {
                        reply_text.push(block.text.clone());
                        content.push(json!({"type": "text", "text": block.text}));
                    }
                }
                TurnBlockKind::Thinking => {
                    let mut part = Map::new();
                    part.insert("type".to_owned(), Value::String("thinking".to_owned()));
                    part.insert("thinking".to_owned(), Value::String(block.text.clone()));
                    if let Some(duration_ms) = block.duration_ms {
                        part.insert("durationMs".to_owned(), Value::from(duration_ms));
                    }
                    if !failed
                        && matches!(
                            turn.reason,
                            Some(
                                providers::FinishReason::Stop | providers::FinishReason::ToolCalls
                            )
                        )
                        && let Some(replay) = &block.replay
                    {
                        part.insert(
                            "openflowReasoningReplay".to_owned(),
                            json!({
                                "providerId": replay.provider_id,
                                "protocol": replay.protocol,
                                "connectionRevision": selection.connection_revision,
                                "data": replay.data,
                            }),
                        );
                    }
                    content.push(Value::Object(part));
                }
                TurnBlockKind::ToolCall => {
                    content.push(json!({
                        "type": "toolCall",
                        "id": block.call_id,
                        "name": block.name,
                        "arguments": block.arguments,
                    }));
                }
            }
        }
        if content.is_empty() {
            return Ok(None);
        }
        let reply_text = reply_text.join("\n");
        let annotations = if failed || reply_text.trim().is_empty() {
            None
        } else {
            match self.dependencies.project_context().cloned() {
                Some(port) => match port
                    .diagnose_reply(state.handle.clone(), reply_text, cancel.clone())
                    .await
                {
                    Ok(annotations) => annotations,
                    Err(error) => {
                        logging::warn!(error.code = error.code(), "agent.reply_diagnosis_failed");
                        None
                    }
                },
                None => None,
            }
        };
        let stop_reason = if failed {
            "error"
        } else {
            match &turn.reason {
                Some(providers::FinishReason::Stop) => "stop",
                Some(providers::FinishReason::ToolCalls) => "toolUse",
                Some(providers::FinishReason::Length) => "length",
                Some(providers::FinishReason::ContentFilter) => "error",
                Some(providers::FinishReason::Other(_)) => "error",
                Some(_) => "error",
                None => "error",
            }
        };
        let mut message = Map::new();
        message.insert("role".to_owned(), Value::String("assistant".to_owned()));
        message.insert("content".to_owned(), Value::Array(content));
        message.insert(
            "provider".to_owned(),
            Value::String(selection.provider_id.clone()),
        );
        message.insert(
            "model".to_owned(),
            Value::String(selection.model_id.clone()),
        );
        message.insert("usage".to_owned(), usage_to_value(&turn.usage));
        message.insert(
            "stopReason".to_owned(),
            Value::String(stop_reason.to_owned()),
        );
        if failed || turn.reason.is_none() {
            message.insert(
                "errorMessage".to_owned(),
                Value::String("模型请求失败".to_owned()),
            );
        }
        let timestamp = timestamp.to_owned();
        let entry_id = self
            .commit(state, |document| {
                let entry_id = document.append_message_map(message, &timestamp)?;
                if turn.usage.output > 0 && turn.decode_ms > 0 {
                    document.append_timing(turn.usage.output, turn.decode_ms, &timestamp)?;
                }
                if let Some(annotations) = annotations {
                    let annotations = bounded_annotations(annotations);
                    document.append_custom(
                        REPLY_DIAGNOSTICS_ENTRY,
                        json!({
                            "messageId": entry_id,
                            "annotations": annotations,
                        }),
                        &timestamp,
                    )?;
                }
                Ok(entry_id)
            })
            .await?;
        Ok(Some(entry_id))
    }
}

const REPLY_DIAGNOSTICS_ENTRY: &str = "openflowReplyDiagnostics";
const MAX_REPLY_DIAGNOSTICS_BYTES: usize = 16_384;

fn bounded_annotations(value: Value) -> Value {
    let Ok(serialized) = serde_json::to_string(&value) else {
        return Value::Null;
    };
    if serialized.len() <= MAX_REPLY_DIAGNOSTICS_BYTES {
        return value;
    }
    let mut limit = MAX_REPLY_DIAGNOSTICS_BYTES / 2;
    loop {
        let mut end = limit.min(serialized.len());
        while end > 0 && !serialized.is_char_boundary(end) {
            end -= 1;
        }
        let candidate = json!({
            "truncated": true,
            "preview": &serialized[..end],
        });
        let size = serde_json::to_string(&candidate)
            .map(|text| text.len())
            .unwrap_or(usize::MAX);
        if size <= MAX_REPLY_DIAGNOSTICS_BYTES || limit == 0 {
            return candidate;
        }
        limit /= 2;
    }
}

fn retry_delay(attempt: usize, retry_after: Option<Duration>) -> Option<Duration> {
    let delay = retry_after.unwrap_or_else(|| {
        Duration::from_millis(RETRY_DELAYS_MS[attempt.min(RETRY_DELAYS_MS.len() - 1)])
    });
    (delay <= MAX_RETRY_DELAY).then_some(delay)
}

fn decode_ms(started: Option<Instant>) -> u64 {
    started
        .and_then(|started| u64::try_from(started.elapsed().as_millis()).ok())
        .unwrap_or(0)
}

fn provider_retry_after(error: &providers::ProviderError) -> Option<Duration> {
    match error {
        providers::ProviderError::RateLimited {
            retry_after_seconds: Some(seconds),
        } => Some(Duration::from_secs(*seconds)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_duration_is_recorded_once_until_the_block_finishes() {
        let mut turn = Turn::default();
        let started = Instant::now();
        let now = started + Duration::from_millis(350);
        let position = ensure_block(&mut turn, "0:think", TurnBlockKind::Thinking, "");
        turn.blocks[position].thinking_started = Some(started);
        finish_active_thinking(&mut turn, now, Some("0:next"));
        assert_eq!(turn.blocks[position].duration_ms, Some(350));
        assert!(turn.blocks[position].thinking_started.is_none());
        finish_active_thinking(&mut turn, now + Duration::from_secs(1), None);
        assert_eq!(turn.blocks[position].duration_ms, Some(350));
    }
}
