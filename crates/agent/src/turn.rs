use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::StreamExt;
use serde_json::{Map, Value, json};

use crate::contracts::{
    AgentError, AgentEvent, ContextBudget, DeliveryMode, ModelSelection, ToolCallView,
    ToolStatus, usage_to_value,
};
use crate::context::{request_scope_for_state, sha256_hex};
use crate::extensions::{
    PluginStreamHookMeta, RebuildReasonV15, RequestTriggerV15,
};
use crate::plugin_audit::{
    AuditTokenUsage, PluginAuditEvent, PluginAuditStore, PluginReplayMeta,
    PluginViewEstimateRecord,
};
use crate::runtime::{
    AssistantPersistV15, Compaction, LogicalRequestContext, RunV15State, RuntimeInner,
    SessionState, StreamingMessage, StreamingPart, TurnState, prompt_tokens,
    record_compaction_result, v15_compaction_cooling, v15_compaction_paused,
    v15_measured_base_tokens,
};
use crate::session::now_iso;
use crate::stream_gate_v1_5::{
    AttemptGateBuffer, GateEventIdentity, GateOutcome, SharedGateConfig, StreamGateEvaluation,
    evaluate_stream_gate, select_replay_fallback,
};
const RETRY_DELAYS_MS: [u64; 3] = [2_000, 4_000, 8_000];
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Turn {
    blocks: Vec<TurnBlock>,
    pub(crate) calls: Vec<TurnCall>,
    usage: providers::TokenUsage,
    pub(crate) reason: Option<providers::FinishReason>,
    pub(crate) decode_ms: u64,
    pub(crate) plugin_replayed: Option<PluginReplayMeta>,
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

enum ConsumeV15Outcome {
    Completed,
    PluginRetry,
    Failed { error: AgentError, released: bool },
}

enum V15StreamWait {
    Item(Option<Result<providers::TextEvent, providers::ProviderError>>),
    Deadline,
    Cancelled,
}

enum GateStep {
    Hold,
    Released { events: Vec<crate::stream_gate_v1_5::HeldStreamEvent> },
    Retry,
    Failed(AgentError),
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn trigger_name(trigger: RequestTriggerV15) -> &'static str {
    match trigger {
        RequestTriggerV15::Initial => "initial",
        RequestTriggerV15::AfterTool => "after_tool",
        RequestTriggerV15::Retry => "retry",
        RequestTriggerV15::Rebuilt => "rebuilt",
    }
}

fn fallback_reject_reason_name(
    reason: crate::stream_gate_v1_5::FallbackRejectReason,
) -> &'static str {
    match reason {
        crate::stream_gate_v1_5::FallbackRejectReason::Aborted => "aborted",
        crate::stream_gate_v1_5::FallbackRejectReason::ReasoningRequired => "reasoning_required",
        crate::stream_gate_v1_5::FallbackRejectReason::ContainsToolCall => "contains_tool_call",
        crate::stream_gate_v1_5::FallbackRejectReason::EmptyAnswer => "empty_answer",
    }
}

fn audit_usage(usage: &providers::TokenUsage) -> AuditTokenUsage {
    AuditTokenUsage {
        input: usage.input,
        output: usage.output,
        cache_read: usage.cache_read,
        cache_write: usage.cache_write,
    }
}

fn can_open_extra_stream(run_v15: &RunV15State) -> bool {
    run_v15.retry_budget.total_streams_this_request
        < crate::stream_gate_v1_5::MAX_TOTAL_STREAMS_PER_REQUEST
        && run_v15.retry_budget.extra_streams_this_turn
            < crate::stream_gate_v1_5::MAX_EXTRA_STREAMS_PER_TURN
}

fn finalize_v15_request_output(
    mut request: providers::TextRequest,
    effective_estimated: u64,
    state: &SessionState,
    selection: &ModelSelection,
) -> providers::TextRequest {
    let limit = state
        .document
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .document
        .context_limit();
    let budget = ContextBudget::for_session(
        selection.context_window,
        selection.max_output_tokens,
        limit,
    );
    if budget.is_enabled() {
        let cap = budget.request_output_tokens(effective_estimated, selection.context_window);
        let max_output = request.max_output_tokens.unwrap_or(cap).min(cap);
        request = request.with_max_output_tokens(max_output);
    } else if let Some(max_output) = request.max_output_tokens {
        request = request.with_max_output_tokens(max_output);
    }
    request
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
        request_context: Option<&mut LogicalRequestContext>,
        run_v15: Option<&mut RunV15State>,
    ) -> Result<Turn, AgentError> {
        if let (Some(request_context), Some(run_v15)) = (request_context, run_v15) {
            return self
                .model_turn_v15(
                    state,
                    run_id,
                    selection,
                    tools,
                    request.clone(),
                    cancel,
                    turn_index,
                    &mut *logical,
                    request_context,
                    run_v15,
                )
                .await;
        }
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
                            .persist_assistant(state, selection, &turn, &timestamp, true, cancel, None)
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
                                    state, selection, &turn, &timestamp, true, cancel, None,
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
                            .persist_assistant(state, selection, &turn, &timestamp, true, cancel, None)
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
                            .persist_assistant(state, selection, &turn, &timestamp, true, cancel, None)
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

    #[expect(
        clippy::too_many_arguments,
        reason = "WIT 1.5 model turn needs the shared logical request and run state"
    )]
    async fn persist_failed_turn_v15(
        &self,
        state: &Arc<SessionState>,
        selection: &ModelSelection,
        turn: &Turn,
        logical: &mut LogicalRequestContext,
        cancel: &types::CancellationToken,
    ) -> Result<(), AgentError> {
        let timestamp = now_iso(self.dependencies.clock.as_ref());
        let persisted = self
            .persist_assistant(state, selection, turn, &timestamp, true, cancel, None)
            .await?;
        if let Some(message_id) = persisted {
            logical.retry_message = Some(message_id);
            logical.retry_message_committed = false;
            self.publish_stats(state, selection);
        }
        Ok(())
    }

    fn record_retry_fallback_v15(
        &self,
        state: &SessionState,
        logical: &LogicalRequestContext,
        plugin_id: &str,
        outcome: &str,
        source_attempt: u32,
        replayed_text: Option<&str>,
        reason: Option<String>,
    ) {
        let store = self.audit_store_option();
        let replayed_sha256 = replayed_text.map(|text| {
            let sha256 = sha256_hex(text.as_bytes());
            if store.is_some() {
                self.store_plugin_audit_blob(state, store.as_ref(), text.as_bytes());
            }
            sha256
        });
        let event = PluginAuditEvent::PluginRetryFallback {
            request_id: logical.request_id.clone(),
            build: logical.build.to_string(),
            attempt: logical.attempt,
            provider_attempt: logical.provider_attempt,
            plugin_id: plugin_id.to_owned(),
            outcome: outcome.to_owned(),
            source_attempt,
            replayed_sha256,
            usage_ref: None,
            reason,
        };
        self.append_plugin_audit_events(state, store.as_ref(), &[event], false);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "WIT 1.5 model turn needs the shared logical request and run state"
    )]
    async fn model_turn_v15(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        selection: &ModelSelection,
        tools: &[Arc<dyn crate::contracts::Tool>],
        mut request: providers::TextRequest,
        cancel: &types::CancellationToken,
        turn_index: usize,
        task_state: &mut TurnState,
        logical: &mut LogicalRequestContext,
        run_v15: &mut RunV15State,
    ) -> Result<Turn, AgentError> {
        let scope = request_scope_for_state(state).0;
        let stream_plugins = self.dependencies.extensions().v1_5_stream_plugins(scope);
        let compat = providers::model_compat(
            &selection.provider_id,
            &selection.model_id,
            selection.protocol,
        );
        let mut stream_calls_this_request = 0usize;
        loop {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let is_extra = stream_calls_this_request > 0;
            if is_extra && !can_open_extra_stream(run_v15) {
                return Err(AgentError::ContextOverflow);
            }
            let stream_cancel = cancel.child_token();
            run_v15.retry_budget.record_host_stream_call(is_extra);
            stream_calls_this_request = stream_calls_this_request.saturating_add(1);
            let mut turn = Turn::default();
            let mut attempt_error: Option<(AgentError, bool)> = None;
            match self
                .dependencies
                .model
                .stream(selection.clone(), request.clone(), stream_cancel.clone())
                .await
            {
                Ok(stream) => {
                    logical.sent = true;
                    match self
                        .consume_turn_v15(
                            state,
                            run_id,
                            stream,
                            stream_cancel.clone(),
                            task_state.current(),
                            turn_index,
                            cancel,
                            &mut turn,
                            logical,
                            run_v15,
                            &stream_plugins,
                            &compat,
                        )
                        .await
                    {
                        ConsumeV15Outcome::Completed => return Ok(turn),
                        ConsumeV15Outcome::PluginRetry => {
                            let built = self
                                .build_request_v1_5(
                                    state,
                                    selection,
                                    tools,
                                    task_state.current(),
                                    run_id,
                                    cancel,
                                    logical,
                                    run_v15,
                                    RequestTriggerV15::Retry,
                                    None,
                                )
                                .await?;
                            request = finalize_v15_request_output(
                                built.request,
                                built.effective_estimated,
                                state,
                                selection,
                            );
                            continue;
                        }
                        ConsumeV15Outcome::Failed { error, released } => {
                            attempt_error = Some((error, released));
                        }
                    }
                }
                Err(error) => {
                    attempt_error = Some((AgentError::from(error), false));
                }
            }
            let (error, released) = attempt_error.unwrap_or((AgentError::RunFailed, false));
            if matches!(&error, AgentError::Cancelled) {
                return Err(AgentError::Cancelled);
            }
            if matches!(&error, AgentError::AssistantAborted { .. }) {
                return Err(error);
            }
            let provider_error = match &error {
                AgentError::Provider(error) => Some(error.clone()),
                _ => None,
            };
            if let Some(error_ref) = provider_error.as_ref()
                && let providers::ProviderError::RequestTooLarge {
                    budget,
                    limit,
                    size,
                    ..
                } = error_ref
                && matches!(
                    budget,
                    providers::RequestBudget::Images | providers::RequestBudget::Request
                )
                && logical.offload_rebuilds < crate::context::MAX_IMAGE_OFFLOAD_REBUILDS
                && self
                    .offload_images_for_request(state, &request, *limit, *size, *budget)
                    .await?
            {
                logical.offload_rebuilds = logical.offload_rebuilds.saturating_add(1);
                if released {
                    self.persist_failed_turn_v15(state, selection, &turn, logical, cancel)
                        .await?;
                }
                logical.build = logical.build.saturating_add(1);
                let built = self
                    .build_request_v1_5(
                        state,
                        selection,
                        tools,
                        task_state.current(),
                        run_id,
                        cancel,
                        logical,
                        run_v15,
                        RequestTriggerV15::Rebuilt,
                        Some(RebuildReasonV15::ImageOffload),
                    )
                    .await?;
                request = finalize_v15_request_output(
                    built.request,
                    built.effective_estimated,
                    state,
                    selection,
                );
                continue;
            }
            let request_too_large_images_request = provider_error.as_ref().is_some_and(|error| {
                matches!(
                    error,
                    providers::ProviderError::RequestTooLarge {
                        budget: providers::RequestBudget::Images
                            | providers::RequestBudget::Request,
                        ..
                    }
                )
            });
            let context_overflow = provider_error
                .as_ref()
                .is_some_and(Self::is_context_overflow);
            if request_too_large_images_request || context_overflow {
                let current_estimated = logical
                    .last_base_estimated
                    .max(v15_measured_base_tokens(state, selection));
                if !logical.context_compacted
                    && !v15_compaction_paused(state, selection)
                    && !v15_compaction_cooling(run_v15, logical.turn_index, current_estimated)
                {
                    if released {
                        self.persist_failed_turn_v15(state, selection, &turn, logical, cancel)
                            .await?;
                    }
                    logical.context_compacted = true;
                    self.publish_retry(state, turn_index, task_state.current());
                    if let Some(provider_error) = provider_error.as_ref() {
                        Self::log_context_compaction(selection, provider_error);
                    }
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
                            logical.build = logical.build.saturating_add(1);
                            let built = self
                                .build_request_v1_5(
                                    state,
                                    selection,
                                    tools,
                                    task_state.current(),
                                    run_id,
                                    cancel,
                                    logical,
                                    run_v15,
                                    RequestTriggerV15::Rebuilt,
                                    Some(RebuildReasonV15::ContextOverflow),
                                )
                                .await?;
                            let measured = v15_measured_base_tokens(state, selection);
                            let cooldown = built.base_estimated.max(measured);
                            run_v15.compaction_cooldown = Some((cooldown, turn_index));
                            request = finalize_v15_request_output(
                                built.request,
                                built.effective_estimated,
                                state,
                                selection,
                            );
                            continue;
                        }
                        Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                            record_compaction_result(state, selection, false);
                            run_v15.compaction_cooldown = Some((current_estimated, turn_index));
                            return Err(if request_too_large_images_request {
                                AgentError::ContextOverflow
                            } else {
                                error
                            });
                        }
                        Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
                        Err(error) => return Err(error),
                    }
                } else if request_too_large_images_request {
                    return Err(AgentError::ContextOverflow);
                }
            }
            if let Some(provider_error) = provider_error.as_ref()
                && provider_error.retryable()
                && logical.provider_retry_attempts < RETRY_DELAYS_MS.len()
                && can_open_extra_stream(run_v15)
                && let Some(delay) = retry_delay(
                    logical.provider_retry_attempts,
                    provider_retry_after(provider_error),
                )
            {
                if released {
                    self.persist_failed_turn_v15(state, selection, &turn, logical, cancel)
                        .await?;
                }
                let attempt = logical.provider_retry_attempts;
                self.publish_retry(state, turn_index, task_state.current());
                logging::debug!(
                    attempt,
                    wait_ms = delay.as_millis(),
                    provider_id = %selection.provider_id,
                    model_id = %selection.model_id,
                    error.code = provider_error.code(),
                    status_code = Self::provider_status(provider_error),
                    "agent.request_retry"
                );
                self.publish_retry_scheduled(state, attempt, delay, provider_error);
                let steered = match self.retry_wait(state, run_id, delay, cancel).await {
                    RetryWake::Elapsed => false,
                    RetryWake::Cancelled => return Err(AgentError::Cancelled),
                    RetryWake::Steered => {
                        if let Some(result) = self
                            .drain_queue(state, run_id, DeliveryMode::Steer, task_state)
                            .await
                        {
                            result?;
                        }
                        true
                    }
                };
                logical.provider_retry_attempts = logical.provider_retry_attempts.saturating_add(1);
                logical.provider_attempt = logical.provider_attempt.saturating_add(1);
                logical.build = logical.build.saturating_add(1);
                let reason = if steered {
                    RebuildReasonV15::Steer
                } else {
                    RebuildReasonV15::ProviderRetry
                };
                let built = self
                    .build_request_v1_5(
                        state,
                        selection,
                        tools,
                        task_state.current(),
                        run_id,
                        cancel,
                        logical,
                        run_v15,
                        RequestTriggerV15::Rebuilt,
                        Some(reason),
                    )
                    .await?;
                request = finalize_v15_request_output(
                    built.request,
                    built.effective_estimated,
                    state,
                    selection,
                );
                continue;
            }
            if released
                && provider_error
                    .as_ref()
                    .is_some_and(|error| error.retryable())
            {
                self.persist_failed_turn_v15(state, selection, &turn, logical, cancel)
                    .await?;
            }
            if provider_error.is_some()
                && logical.attempt > 0
                && !released
                && let Some(fallback_mode) = logical.retry_fallback_mode
                && let Some((source_plugin, source_attempt, source_buf)) =
                    logical.last_discarded_buffer.clone()
            {
                match select_replay_fallback(&source_buf, fallback_mode, false, &compat, false) {
                    Ok(answer_text) => {
                        self.record_retry_fallback_v15(
                            state,
                            logical,
                            &source_plugin.id,
                            "replayed",
                            source_attempt,
                            Some(&answer_text),
                            None,
                        );
                        let mut fallback_turn = Turn::default();
                        fallback_turn.blocks.push(TurnBlock {
                            id: format!("{turn_index}:plugin_replayed"),
                            call_id: String::new(),
                            kind: TurnBlockKind::Text,
                            text: answer_text,
                            replay: None,
                            arguments: Value::Null,
                            name: String::new(),
                            done: true,
                            thinking_started: None,
                            duration_ms: None,
                        });
                        fallback_turn.reason = Some(providers::FinishReason::Stop);
                        fallback_turn.usage = providers::TokenUsage::default();
                        fallback_turn.decode_ms = 0;
                        fallback_turn.plugin_replayed = Some(PluginReplayMeta {
                            plugin_id: source_plugin.id.clone(),
                            attempt: source_attempt,
                        });
                        logical.sent = false;
                        return Ok(fallback_turn);
                    }
                    Err(reason) => {
                        self.record_retry_fallback_v15(
                            state,
                            logical,
                            &source_plugin.id,
                            "aborted",
                            source_attempt,
                            None,
                            Some(fallback_reject_reason_name(reason).to_owned()),
                        );
                    }
                }
            }
            if let Some(provider_error) = provider_error.as_ref() {
                logging::warn!(
                    attempt = logical.provider_retry_attempts,
                    provider_id = %selection.provider_id,
                    model_id = %selection.model_id,
                    error.code = provider_error.code(),
                    status_code = Self::provider_status(provider_error),
                    "agent.request_retry_abandoned"
                );
            }
            return Err(error);
        }
    }

    async fn append_retried_message_v15(
        &self,
        state: &Arc<SessionState>,
        logical: &mut LogicalRequestContext,
    ) -> Result<(), AgentError> {
        if logical.retry_message_committed {
            return Ok(());
        }
        let Some(message_id) = logical.retry_message.clone() else {
            return Ok(());
        };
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
        logical.retry_message_committed = true;
        Ok(())
    }

    fn apply_stream_event_v15(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        task_id: &str,
        turn_index: usize,
        event: providers::TextEvent,
        event_time: Instant,
        turn: &mut Turn,
        started: &mut Option<Instant>,
    ) -> bool {
        let releases_output = match &event {
            providers::TextEvent::TextDelta { text, .. }
            | providers::TextEvent::ThinkingDelta { text, .. } => !text.is_empty(),
            providers::TextEvent::ToolCallStarted { .. }
            | providers::TextEvent::ToolCallFinished { .. } => true,
            providers::TextEvent::ToolCallArguments { delta, .. } => !delta.is_empty(),
            _ => false,
        };
        match event {
            providers::TextEvent::TextDelta { block_id, text } => {
                let block_id = format!("{turn_index}:{block_id}");
                finish_active_thinking(turn, event_time, None);
                if !text.is_empty() {
                    started.get_or_insert(event_time);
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
                if !text.is_empty() {
                    started.get_or_insert(event_time);
                }
                let position = ensure_block(turn, &block_id, TurnBlockKind::Thinking, "");
                finish_active_thinking(turn, event_time, Some(&block_id));
                if let Some(block) = turn.blocks.get_mut(position) {
                    block.thinking_started.get_or_insert(event_time);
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
                finish_active_thinking(turn, event_time, None);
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
                finish_active_thinking(turn, event_time, None);
                if !delta.is_empty() {
                    started.get_or_insert(event_time);
                }
            }
            providers::TextEvent::ToolCallFinished {
                block_id,
                call_id,
                arguments,
            } => {
                let block_id = format!("{turn_index}:{block_id}");
                finish_active_thinking(turn, event_time, None);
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
                turn.usage.cache_write = turn.usage.cache_write.saturating_add(usage.cache_write);
            }
            providers::TextEvent::Finished { reason } => {
                turn.reason = Some(reason);
            }
            _ => {}
        }
        releases_output
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "stream gate evaluation carries the shared request audit context"
    )]
    async fn evaluate_gate_v15(
        &self,
        state: &Arc<SessionState>,
        cancel: &types::CancellationToken,
        stream_plugins: &[PluginStreamHookMeta],
        gate_config: &SharedGateConfig,
        buffer: &AttemptGateBuffer,
        identity: &GateEventIdentity,
        run_v15: &mut RunV15State,
        audit_store: Option<&PluginAuditStore>,
    ) -> GateOutcome {
        let hold_limit = u32::try_from(gate_config.hold_chars).unwrap_or(u32::MAX);
        let event = buffer.build_event(identity, hold_limit);
        let now = Instant::now();
        let started = Instant::now();
        let outcome = evaluate_stream_gate(StreamGateEvaluation {
            extensions: self.dependencies.extensions().as_ref(),
            plugins: stream_plugins,
            event: &event,
            buffer,
            config: gate_config,
            budget: &run_v15.retry_budget,
            now,
            cancel: cancel.clone(),
        })
        .await;
        let elapsed = duration_ms(started.elapsed());
        run_v15.retry_budget.gate_wall_ms_this_request = run_v15
            .retry_budget
            .gate_wall_ms_this_request
            .saturating_add(elapsed);
        run_v15.retry_budget.gate_wall_ms_this_turn = run_v15
            .retry_budget
            .gate_wall_ms_this_turn
            .saturating_add(elapsed);
        let decisions = match &outcome {
            GateOutcome::Allow { decisions, .. }
            | GateOutcome::Hold { decisions }
            | GateOutcome::Abort { decisions, .. }
            | GateOutcome::Retry { decisions, .. } => decisions,
        };
        let held_text = buffer.held_text_snapshot();
        let held_sha256 = if held_text.is_empty() {
            None
        } else {
            let sha256 = sha256_hex(held_text.as_bytes());
            self.store_plugin_audit_blob(state, audit_store, held_text.as_bytes());
            Some(sha256)
        };
        let refusal_reason = match &outcome {
            GateOutcome::Allow { refusal_reason, .. } => refusal_reason.clone(),
            _ => None,
        };
        let mut events = Vec::new();
        for decision in decisions {
            let mut reason = decision.reason.clone();
            if decision.decision == "retry"
                && let Some(refusal) = refusal_reason.as_ref()
            {
                reason = Some(refusal.clone());
            }
            events.push(PluginAuditEvent::PluginStreamDecision {
                request_id: identity.request_id.clone(),
                build: identity.build.to_string(),
                attempt: identity.attempt,
                provider_attempt: identity.provider_attempt,
                plugin_id: decision.plugin.id.clone(),
                decision: decision.decision.clone(),
                held_sha256: held_sha256.clone(),
                reason,
                gate_delay_ms: decision.gate_delay_ms,
            });
        }
        if !events.is_empty() {
            self.append_plugin_audit_events(state, audit_store, &events, false);
        }
        outcome
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "stream gate handling carries the shared request audit context"
    )]
    async fn handle_gate_outcome_v15(
        &self,
        state: &Arc<SessionState>,
        logical: &mut LogicalRequestContext,
        run_v15: &mut RunV15State,
        audit_store: Option<&PluginAuditStore>,
        outcome: GateOutcome,
        buffer: &mut AttemptGateBuffer,
    ) -> GateStep {
        match outcome {
            GateOutcome::Hold { .. } => {
                buffer.mark_evaluated();
                GateStep::Hold
            }
            GateOutcome::Allow { .. } => match self.append_retried_message_v15(state, logical).await
            {
                Ok(()) => {
                    let events = buffer.drain_for_release();
                    GateStep::Released { events }
                }
                Err(error) => GateStep::Failed(error),
            },
            GateOutcome::Abort { plugin, reason, .. } => {
                GateStep::Failed(AgentError::AssistantAborted {
                    plugin_id: plugin.id,
                    plugin_name: plugin.name,
                    reason,
                })
            }
            GateOutcome::Retry {
                plugin, directive, ..
            } => {
                let build = logical.build;
                let attempt = logical.attempt;
                let provider_attempt = logical.provider_attempt;
                let request_id = logical.request_id.clone();
                let discarded_text = buffer.held_text_snapshot();
                let discarded_sha256 = sha256_hex(discarded_text.as_bytes());
                self.store_plugin_audit_blob(state, audit_store, discarded_text.as_bytes());
                let parameters = serde_json::to_value(&directive.parameters)
                    .unwrap_or(Value::Null);
                let contexts_sha256 = if directive.contexts.is_empty() {
                    None
                } else {
                    let bytes = serde_json::to_vec(&directive.contexts).unwrap_or_default();
                    let sha256 = sha256_hex(&bytes);
                    self.store_plugin_audit_blob(state, audit_store, &bytes);
                    Some(sha256)
                };
                let overlay_sha256 = directive.overlay.as_ref().map(|overlay| {
                    let bytes = serde_json::to_vec(overlay).unwrap_or_default();
                    let sha256 = sha256_hex(&bytes);
                    self.store_plugin_audit_blob(state, audit_store, &bytes);
                    sha256
                });
                let usage = audit_usage(&buffer.usage);
                let events = vec![
                    PluginAuditEvent::PluginRetryAttempt {
                        request_id: request_id.clone(),
                        build: build.to_string(),
                        attempt,
                        provider_attempt,
                        trigger: trigger_name(logical.last_trigger).to_owned(),
                        plugin_id: plugin.id.clone(),
                        reason: directive.reason.clone(),
                        discarded_sha256: Some(discarded_sha256.clone()),
                        parameters,
                        contexts_sha256,
                        overlay_sha256,
                        usage: usage.clone(),
                    },
                    PluginAuditEvent::PluginRetryDiscarded {
                        request_id: request_id.clone(),
                        build: build.to_string(),
                        attempt,
                        plugin_id: plugin.id.clone(),
                        sha256: Some(discarded_sha256),
                        chars: buffer.held_chars,
                        tool_call_summaries: buffer.tool_call_summaries.clone(),
                        usage: usage.clone(),
                    },
                    PluginAuditEvent::PluginUsageExtra {
                        request_id,
                        build: build.to_string(),
                        attempt,
                        plugin_id: plugin.id.clone(),
                        reason: directive.reason.clone(),
                        usage,
                    },
                ];
                self.append_plugin_audit_events(state, audit_store, &events, false);
                logical.last_discarded_buffer =
                    Some((plugin.clone(), attempt, buffer.clone()));
                logical.retry_fallback_mode = Some(directive.fallback_on_error);
                logical.pending_retry_directive = Some((plugin.clone(), directive));
                logical.attempt = logical.attempt.saturating_add(1);
                logical.provider_attempt = 0;
                logical.build = logical.build.saturating_add(1);
                run_v15.retry_budget.record_plugin_retry(&plugin.id);
                GateStep::Retry
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "WIT 1.5 streaming consumes gate state alongside the turn builder"
    )]
    async fn consume_turn_v15(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        mut stream: crate::contracts::ModelEvents,
        stream_cancel: types::CancellationToken,
        task_id: &str,
        turn_index: usize,
        cancel: &types::CancellationToken,
        turn: &mut Turn,
        logical: &mut LogicalRequestContext,
        run_v15: &mut RunV15State,
        stream_plugins: &[PluginStreamHookMeta],
        compat: &providers::ModelCompat,
    ) -> ConsumeV15Outcome {
        let identity = GateEventIdentity {
            session_id: state.handle.session_id().as_str().to_owned(),
            run_id: run_id.to_string(),
            request_id: logical.request_id.clone(),
            turn: logical.turn_index,
            build: logical.build,
            attempt: logical.attempt,
            provider_attempt: logical.provider_attempt,
        };
        let gate_config = SharedGateConfig::from_plugins(
            stream_plugins,
            run_v15.retry_budget.remaining_gate_budget_ms(),
        );
        let mut gate_buffer = gate_config.as_ref().map(|_| AttemptGateBuffer::new());
        let audit_store = self.audit_store_option();
        let mut started: Option<Instant> = None;
        let mut last_event_time: Option<Instant> = None;
        let mut released_output = false;
        let mut stream_ended = false;
        loop {
            let deadline = match (gate_config.as_ref(), gate_buffer.as_ref()) {
                (Some(config), Some(buffer)) if !buffer.released => {
                    buffer.first_event_at.map(|first| {
                        first + Duration::from_millis(config.max_hold_ms)
                    })
                }
                _ => None,
            };
            let wait = if let Some(deadline) = deadline {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => V15StreamWait::Cancelled,
                    item = stream.next() => V15StreamWait::Item(item),
                    _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => V15StreamWait::Deadline,
                }
            } else {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => V15StreamWait::Cancelled,
                    item = stream.next() => V15StreamWait::Item(item),
                }
            };
            match wait {
                V15StreamWait::Cancelled => {
                    let end = last_event_time.unwrap_or_else(Instant::now);
                    turn.decode_ms = started
                        .map(|started| duration_ms(end.saturating_duration_since(started)))
                        .unwrap_or(0);
                    finish_active_thinking(turn, end, None);
                    return ConsumeV15Outcome::Failed {
                        error: AgentError::Cancelled,
                        released: released_output,
                    };
                }
                V15StreamWait::Deadline => {
                    let Some(config) = gate_config.as_ref() else {
                        continue;
                    };
                    let outcome = {
                        let Some(buffer) = gate_buffer.as_ref() else {
                            continue;
                        };
                        self.evaluate_gate_v15(
                            state,
                            cancel,
                            stream_plugins,
                            config,
                            buffer,
                            &identity,
                            run_v15,
                            audit_store.as_ref(),
                        )
                        .await
                    };
                    let step = {
                        let Some(buffer) = gate_buffer.as_mut() else {
                            continue;
                        };
                        self.handle_gate_outcome_v15(
                            state,
                            logical,
                            run_v15,
                            audit_store.as_ref(),
                            outcome,
                            buffer,
                        )
                        .await
                    };
                    match step {
                        GateStep::Hold => {}
                        GateStep::Released { events } => {
                            for held in events {
                                let event_time = held.arrived_at;
                                last_event_time = Some(event_time);
                                let releases = self.apply_stream_event_v15(
                                    state,
                                    run_id,
                                    task_id,
                                    turn_index,
                                    held.event,
                                    event_time,
                                    turn,
                                    &mut started,
                                );
                                released_output |= releases;
                            }
                        }
                        GateStep::Retry => {
                            stream_cancel.cancel();
                            return ConsumeV15Outcome::PluginRetry;
                        }
                        GateStep::Failed(error) => {
                            stream_cancel.cancel();
                            return ConsumeV15Outcome::Failed {
                                error,
                                released: released_output,
                            };
                        }
                    }
                }
                V15StreamWait::Item(None) => {
                    stream_ended = true;
                    let needs_gate = gate_buffer
                        .as_ref()
                        .is_some_and(|buffer| !buffer.released && !buffer.events.is_empty());
                    if needs_gate
                        && let Some(buffer) = gate_buffer.as_mut()
                    {
                        buffer.is_final = true;
                    }
                    if needs_gate && let Some(config) = gate_config.as_ref() {
                        let outcome = {
                            let Some(buffer) = gate_buffer.as_ref() else {
                                break;
                            };
                            self.evaluate_gate_v15(
                                state,
                                cancel,
                                stream_plugins,
                                config,
                                buffer,
                                &identity,
                                run_v15,
                                audit_store.as_ref(),
                            )
                            .await
                        };
                        let step = {
                            let Some(buffer) = gate_buffer.as_mut() else {
                                break;
                            };
                            self.handle_gate_outcome_v15(
                                state,
                                logical,
                                run_v15,
                                audit_store.as_ref(),
                                outcome,
                                buffer,
                            )
                            .await
                        };
                        match step {
                            GateStep::Hold => {}
                            GateStep::Released { events } => {
                                for held in events {
                                    let event_time = held.arrived_at;
                                    last_event_time = Some(event_time);
                                    let releases = self.apply_stream_event_v15(
                                        state,
                                        run_id,
                                        task_id,
                                        turn_index,
                                        held.event,
                                        event_time,
                                        turn,
                                        &mut started,
                                    );
                                    released_output |= releases;
                                }
                            }
                            GateStep::Retry => {
                                stream_cancel.cancel();
                                return ConsumeV15Outcome::PluginRetry;
                            }
                            GateStep::Failed(error) => {
                                stream_cancel.cancel();
                                return ConsumeV15Outcome::Failed {
                                    error,
                                    released: released_output,
                                };
                            }
                        }
                    }
                    break;
                }
                V15StreamWait::Item(Some(Err(error))) => {
                    let gate_unreleased = gate_buffer
                        .as_ref()
                        .is_some_and(|buffer| !buffer.released);
                    if gate_unreleased {
                        return ConsumeV15Outcome::Failed {
                            error: AgentError::from(error),
                            released: false,
                        };
                    }
                    let end = last_event_time.unwrap_or_else(Instant::now);
                    turn.decode_ms = started
                        .map(|started| duration_ms(end.saturating_duration_since(started)))
                        .unwrap_or(0);
                    finish_active_thinking(turn, end, None);
                    return ConsumeV15Outcome::Failed {
                        error: AgentError::from(error),
                        released: released_output,
                    };
                }
                V15StreamWait::Item(Some(Ok(event))) => {
                    let gate_held = gate_buffer
                        .as_ref()
                        .is_some_and(|buffer| !buffer.released);
                    if gate_held {
                        let now = Instant::now();
                        let should_evaluate = {
                            let Some(buffer) = gate_buffer.as_mut() else {
                                continue;
                            };
                            buffer.push(logical.turn_index, event, now);
                            last_event_time = Some(now);
                            gate_config
                                .as_ref()
                                .is_some_and(|config| buffer.should_evaluate(config, Instant::now()))
                        };
                        if !should_evaluate {
                            continue;
                        }
                        let Some(config) = gate_config.as_ref() else {
                            continue;
                        };
                        let outcome = {
                            let Some(buffer) = gate_buffer.as_ref() else {
                                continue;
                            };
                            self.evaluate_gate_v15(
                                state,
                                cancel,
                                stream_plugins,
                                config,
                                buffer,
                                &identity,
                                run_v15,
                                audit_store.as_ref(),
                            )
                            .await
                        };
                        let step = {
                            let Some(buffer) = gate_buffer.as_mut() else {
                                continue;
                            };
                            self.handle_gate_outcome_v15(
                                state,
                                logical,
                                run_v15,
                                audit_store.as_ref(),
                                outcome,
                                buffer,
                            )
                            .await
                        };
                        match step {
                            GateStep::Hold => {}
                            GateStep::Released { events } => {
                                for held in events {
                                    let event_time = held.arrived_at;
                                    last_event_time = Some(event_time);
                                    let releases = self.apply_stream_event_v15(
                                        state,
                                        run_id,
                                        task_id,
                                        turn_index,
                                        held.event,
                                        event_time,
                                        turn,
                                        &mut started,
                                    );
                                    released_output |= releases;
                                }
                            }
                            GateStep::Retry => {
                                stream_cancel.cancel();
                                return ConsumeV15Outcome::PluginRetry;
                            }
                            GateStep::Failed(error) => {
                                stream_cancel.cancel();
                                return ConsumeV15Outcome::Failed {
                                    error,
                                    released: released_output,
                                };
                            }
                        }
                        continue;
                    }
                    if let Err(error) = self.append_retried_message_v15(state, logical).await {
                        return ConsumeV15Outcome::Failed {
                            error,
                            released: released_output,
                        };
                    }
                    let now = Instant::now();
                    last_event_time = Some(now);
                    let releases = self.apply_stream_event_v15(
                        state,
                        run_id,
                        task_id,
                        turn_index,
                        event,
                        now,
                        turn,
                        &mut started,
                    );
                    released_output |= releases;
                }
            }
            if stream_ended {
                break;
            }
        }
        let end = last_event_time.unwrap_or_else(Instant::now);
        turn.decode_ms = started
            .map(|started| duration_ms(end.saturating_duration_since(started)))
            .unwrap_or(0);
        finish_active_thinking(turn, end, None);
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
            return ConsumeV15Outcome::Failed {
                error: AgentError::Provider(providers::ProviderError::bad_response(
                    "incomplete text stream",
                )),
                released: released_output,
            };
        }
        if matches!(turn.reason, Some(providers::FinishReason::ToolCalls))
            && !turn.all_calls_complete()
        {
            return ConsumeV15Outcome::Failed {
                error: AgentError::Provider(providers::ProviderError::bad_response(
                    "incomplete text stream",
                )),
                released: released_output,
            };
        }
        ConsumeV15Outcome::Completed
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
        v15: Option<AssistantPersistV15>,
    ) -> Result<Option<String>, AgentError> {
        if turn.blocks.is_empty() {
            return Ok(None);
        }
        let plugin_replayed = v15
            .as_ref()
            .and_then(|persist| persist.plugin_replayed.clone());
        let sent_view_estimate = if failed {
            None
        } else {
            v15.as_ref()
                .and_then(|persist| persist.sent_view_estimate.clone())
        };
        let mut content = Vec::new();
        let mut reply_text = Vec::new();
        for block in &turn.blocks {
            if plugin_replayed.is_some() && !matches!(block.kind, TurnBlockKind::Text) {
                continue;
            }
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
        let annotations = if failed || reply_text.trim().is_empty() || plugin_replayed.is_some() {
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
        let stop_reason = if plugin_replayed.is_some() {
            "plugin_replayed"
        } else if failed {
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
        let effective_usage = if plugin_replayed.is_some() {
            providers::TokenUsage::default()
        } else {
            turn.usage.clone()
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
        message.insert("usage".to_owned(), usage_to_value(&effective_usage));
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
        if let Some(meta) = &plugin_replayed {
            message.insert(
                crate::plugin_audit::PLUGIN_REPLAY_METADATA_KEY.to_owned(),
                serde_json::to_value(meta).map_err(|_| AgentError::SessionInvalid)?,
            );
        }
        let filled_estimate = if let Some(estimate) = sent_view_estimate {
            let provider_prompt_tokens = prompt_tokens(&turn.usage, selection.protocol);
            let plugin_delta = estimate
                .effective_estimated
                .saturating_sub(estimate.base_estimated);
            let provider_delta_tokens =
                if provider_prompt_tokens > 0 && estimate.effective_estimated > 0 {
                    (u128::from(plugin_delta) * u128::from(provider_prompt_tokens)
                        / u128::from(estimate.effective_estimated)) as u64
                } else {
                    plugin_delta
                };
            let filled = PluginViewEstimateRecord {
                base_estimated: estimate.base_estimated,
                effective_estimated: estimate.effective_estimated,
                provider_prompt_tokens,
                provider_delta_tokens,
                sent: true,
            };
            message.insert(
                crate::plugin_audit::PLUGIN_VIEW_ESTIMATE_METADATA_KEY.to_owned(),
                serde_json::to_value(&filled).map_err(|_| AgentError::SessionInvalid)?,
            );
            Some(filled)
        } else {
            None
        };
        let timestamp = timestamp.to_owned();
        let entry_id = self
            .commit(state, |document| {
                let entry_id = document.append_message_map(message, &timestamp)?;
                if effective_usage.output > 0 && turn.decode_ms > 0 {
                    document.append_timing(effective_usage.output, turn.decode_ms, &timestamp)?;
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
        if let (Some(persist), Some(estimate)) = (v15.as_ref(), filled_estimate) {
            if let Some(store) = self.audit_store_option() {
                let event = PluginAuditEvent::PluginViewEstimate {
                    request_id: persist.request_id.clone(),
                    build: persist.build.to_string(),
                    message_id: Some(entry_id.clone()),
                    sent: true,
                    base_estimated: estimate.base_estimated,
                    effective_estimated: estimate.effective_estimated,
                    provider_prompt_tokens: estimate.provider_prompt_tokens,
                    provider_delta_tokens: estimate.provider_delta_tokens,
                };
                let audit_id = self
                    .append_plugin_audit_events(state, Some(&store), &[event], true)
                    .or_else(|| persist.audit_id.clone());
                if let Some(audit_id) = audit_id {
                    let timestamp = timestamp.clone();
                    let request_id = persist.request_id.clone();
                    self.commit(state, |document| {
                        document.append_plugin_audit_ref(&request_id, &audit_id, &timestamp);
                        Ok(())
                    })
                    .await?;
                }
            }
        }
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
