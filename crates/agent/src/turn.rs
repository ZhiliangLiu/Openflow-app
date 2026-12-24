use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::StreamExt;
use serde_json::{Map, Value, json};

use crate::context::{request_scope_for_state, sha256_hex};
use crate::contracts::{
    AgentError, AgentEvent, DeliveryMode, ModelSelection, ToolCallView, ToolStatus, usage_to_value,
};
use crate::extensions::{PluginStreamHookMeta, RebuildReasonV15, RequestTriggerV15};
use crate::plugin_audit::{
    AuditTokenUsage, PluginAuditEvent, PluginAuditStore, PluginReplayMeta, PluginViewEstimateRecord,
};
use crate::runtime::{
    AssistantPersist, Compaction, LogicalRequestContext, RunState, RuntimeInner, SessionState,
    StreamingMessage, StreamingPart, TurnState, measured_base_tokens, prompt_tokens,
    record_compaction_result,
};
use crate::session::now_iso;
use crate::stream_gate_v1_5::{
    AttemptGateBuffer, GateEventIdentity, GateOutcome, SharedGateConfig, StreamGateEvaluation,
    evaluate_stream_gate, select_replay_fallback,
};
pub(crate) const RETRY_DELAYS_MS: [u64; 3] = [2_000, 4_000, 8_000];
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

enum ConsumeOutcome {
    Completed,
    PluginRetry,
    Failed { error: AgentError, released: bool },
}

struct StreamGate<'a> {
    plugins: &'a [PluginStreamHookMeta],
    config: SharedGateConfig,
    identity: GateEventIdentity,
    audit_store: Option<PluginAuditStore>,
    buffer: AttemptGateBuffer,
}

#[derive(Default)]
struct StreamProgress {
    started: Option<Instant>,
    last_event: Option<Instant>,
    released: bool,
}

impl StreamProgress {
    fn finish(&self, turn: &mut Turn) {
        let end = self.last_event.unwrap_or_else(Instant::now);
        turn.decode_ms = self
            .started
            .map(|started| duration_ms(end.saturating_duration_since(started)))
            .unwrap_or(0);
        finish_active_thinking(turn, end, None);
    }
}

enum GateStep {
    Hold,
    Released {
        events: Vec<crate::stream_gate_v1_5::HeldStreamEvent>,
    },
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

impl RuntimeInner {
    async fn persist_failed_turn(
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

    fn record_retry_fallback(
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
    pub(crate) async fn model_turn(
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
        run: &mut RunState,
    ) -> Result<Turn, AgentError> {
        let scope = request_scope_for_state(state).0;
        let stream_plugins = if logical.v1_5_active {
            self.dependencies.extensions().v1_5_stream_plugins(scope)
        } else {
            Vec::new()
        };
        let compat = providers::model_compat(
            &selection.provider_id,
            &selection.model_id,
            selection.protocol,
        );
        let mut extra_stream = false;
        loop {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let stream_cancel = cancel.child_token();
            run.retry_budget.record_host_stream_call(extra_stream);
            extra_stream = true;
            let mut turn = Turn::default();
            let (error, released) = match self
                .dependencies
                .model
                .stream(selection.clone(), request.clone(), stream_cancel.clone())
                .await
            {
                Ok(stream) => {
                    logical.sent = true;
                    match self
                        .consume_turn(
                            state,
                            run_id,
                            stream,
                            task_state.current(),
                            turn_index,
                            cancel,
                            &mut turn,
                            logical,
                            run,
                            &stream_plugins,
                        )
                        .await
                    {
                        ConsumeOutcome::Completed => return Ok(turn),
                        ConsumeOutcome::PluginRetry => {
                            stream_cancel.cancel();
                            request = self
                                .build_request(
                                    state,
                                    selection,
                                    tools,
                                    task_state.current(),
                                    run_id,
                                    cancel,
                                    logical,
                                    run,
                                    RequestTriggerV15::Retry,
                                    None,
                                )
                                .await?
                                .request;
                            continue;
                        }
                        ConsumeOutcome::Failed { error, released } => {
                            stream_cancel.cancel();
                            (error, released)
                        }
                    }
                }
                Err(error) => (AgentError::from(error), false),
            };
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
                    .offload_images_for_request(
                        state,
                        &request,
                        task_state.current(),
                        *limit,
                        *size,
                        *budget,
                    )
                    .await?
            {
                logical.offload_rebuilds = logical.offload_rebuilds.saturating_add(1);
                if released {
                    self.persist_failed_turn(state, selection, &turn, logical, cancel)
                        .await?;
                    self.publish_retry(state, turn_index, task_state.current());
                }
                logical.build = logical.build.saturating_add(1);
                request = self
                    .build_request(
                        state,
                        selection,
                        tools,
                        task_state.current(),
                        run_id,
                        cancel,
                        logical,
                        run,
                        RequestTriggerV15::Rebuilt,
                        Some(RebuildReasonV15::ImageOffload),
                    )
                    .await?
                    .request;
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
                if !logical.context_compacted {
                    if released {
                        self.persist_failed_turn(state, selection, &turn, logical, cancel)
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
                            logical.build = logical.build.saturating_add(1);
                            let built = self
                                .build_request(
                                    state,
                                    selection,
                                    tools,
                                    task_state.current(),
                                    run_id,
                                    cancel,
                                    logical,
                                    run,
                                    RequestTriggerV15::Rebuilt,
                                    Some(RebuildReasonV15::ContextOverflow),
                                )
                                .await?;
                            let measured = measured_base_tokens(state, selection);
                            run.compaction_cooldown =
                                Some((built.base_estimated.max(measured), turn_index));
                            request = built.request;
                            continue;
                        }
                        Ok(Compaction::NothingToCompact | Compaction::Failed) => {
                            record_compaction_result(state, selection, false);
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
                && let Some(delay) = retry_delay(
                    logical.provider_retry_attempts,
                    provider_retry_after(provider_error),
                )
            {
                if released {
                    self.persist_failed_turn(state, selection, &turn, logical, cancel)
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
                request = self
                    .build_request(
                        state,
                        selection,
                        tools,
                        task_state.current(),
                        run_id,
                        cancel,
                        logical,
                        run,
                        RequestTriggerV15::Rebuilt,
                        Some(reason),
                    )
                    .await?
                    .request;
                continue;
            }
            if released
                && provider_error
                    .as_ref()
                    .is_some_and(|error| error.retryable())
            {
                self.persist_failed_turn(state, selection, &turn, logical, cancel)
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
                        self.record_retry_fallback(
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
                        self.record_retry_fallback(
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

    async fn append_retried_message(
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

    #[expect(
        clippy::too_many_arguments,
        reason = "run coordination needs the explicit run state"
    )]
    fn apply_stream_event(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        task_id: &str,
        turn_index: usize,
        event: providers::TextEvent,
        event_time: Instant,
        turn: &mut Turn,
        progress: &mut StreamProgress,
    ) -> Result<(), AgentError> {
        progress.last_event = Some(event_time);
        progress.released |= match &event {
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
                    progress.started.get_or_insert(event_time);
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
                    progress.started.get_or_insert(event_time);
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
                check_tool_block_owner(turn, &block_id, &call_id)?;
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
                    progress.started.get_or_insert(event_time);
                }
            }
            providers::TextEvent::ToolCallFinished {
                block_id,
                call_id,
                arguments,
            } => {
                let block_id = format!("{turn_index}:{block_id}");
                let name = finished_tool_name(turn, &block_id, &call_id)?;
                finish_active_thinking(turn, event_time, None);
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
        Ok(())
    }

    async fn evaluate_gate(
        &self,
        state: &Arc<SessionState>,
        cancel: &types::CancellationToken,
        gate: &StreamGate<'_>,
        run: &mut RunState,
    ) -> GateOutcome {
        let StreamGate {
            plugins,
            config: gate_config,
            identity,
            audit_store,
            buffer,
        } = gate;
        let audit_store = audit_store.as_ref();
        let hold_limit = u32::try_from(gate_config.hold_chars).unwrap_or(u32::MAX);
        let event = buffer.build_event(identity, hold_limit);
        let now = Instant::now();
        let started = Instant::now();
        let outcome = evaluate_stream_gate(StreamGateEvaluation {
            extensions: self.dependencies.extensions().as_ref(),
            plugins,
            event: &event,
            buffer,
            config: gate_config,
            budget: &run.retry_budget,
            now,
            cancel: cancel.clone(),
        })
        .await;
        let elapsed = duration_ms(started.elapsed());
        run.retry_budget.gate_wall_ms_this_request = run
            .retry_budget
            .gate_wall_ms_this_request
            .saturating_add(elapsed);
        run.retry_budget.gate_wall_ms_this_turn = run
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

    async fn handle_gate_outcome(
        &self,
        state: &Arc<SessionState>,
        logical: &mut LogicalRequestContext,
        run: &mut RunState,
        gate: &mut StreamGate<'_>,
        outcome: GateOutcome,
    ) -> GateStep {
        let audit_store = gate.audit_store.as_ref();
        let buffer = &mut gate.buffer;
        match outcome {
            GateOutcome::Hold { .. } => {
                buffer.mark_evaluated();
                GateStep::Hold
            }
            GateOutcome::Allow { .. } => match self.append_retried_message(state, logical).await {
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
                let parameters = serde_json::to_value(&directive.parameters).unwrap_or(Value::Null);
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
                logical.last_discarded_buffer = Some((plugin.clone(), attempt, buffer.clone()));
                logical.retry_fallback_mode = Some(directive.fallback_on_error);
                logical.pending_retry_directive = Some((plugin.clone(), directive));
                logical.attempt = logical.attempt.saturating_add(1);
                logical.provider_attempt = 0;
                logical.build = logical.build.saturating_add(1);
                run.retry_budget.record_plugin_retry(&plugin.id);
                GateStep::Retry
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "stream gate evaluation releases held events into the turn"
    )]
    async fn run_stream_gate(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        task_id: &str,
        turn_index: usize,
        cancel: &types::CancellationToken,
        gate: &mut StreamGate<'_>,
        logical: &mut LogicalRequestContext,
        run: &mut RunState,
        turn: &mut Turn,
        progress: &mut StreamProgress,
    ) -> Result<(), ConsumeOutcome> {
        let outcome = self.evaluate_gate(state, cancel, gate, run).await;
        match self
            .handle_gate_outcome(state, logical, run, gate, outcome)
            .await
        {
            GateStep::Hold => Ok(()),
            GateStep::Released { events } => {
                for held in events {
                    self.apply_stream_event(
                        state,
                        run_id,
                        task_id,
                        turn_index,
                        held.event,
                        held.arrived_at,
                        turn,
                        progress,
                    )
                    .map_err(|error| ConsumeOutcome::Failed {
                        error,
                        released: progress.released,
                    })?;
                }
                Ok(())
            }
            GateStep::Retry => Err(ConsumeOutcome::PluginRetry),
            GateStep::Failed(error) => Err(ConsumeOutcome::Failed {
                error,
                released: progress.released,
            }),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "streaming consumes gate state alongside the turn builder"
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
        logical: &mut LogicalRequestContext,
        run: &mut RunState,
        stream_plugins: &[PluginStreamHookMeta],
    ) -> ConsumeOutcome {
        let mut gate = SharedGateConfig::from_plugins(
            stream_plugins,
            run.retry_budget.remaining_gate_budget_ms(),
        )
        .map(|config| StreamGate {
            plugins: stream_plugins,
            config,
            identity: GateEventIdentity {
                session_id: state.handle.session_id().as_str().to_owned(),
                run_id: run_id.to_string(),
                request_id: logical.request_id.clone(),
                turn: logical.turn_index,
                build: logical.build,
                attempt: logical.attempt,
                provider_attempt: logical.provider_attempt,
            },
            audit_store: self.audit_store_option(),
            buffer: AttemptGateBuffer::new(),
        });
        let mut progress = StreamProgress::default();
        loop {
            let mut holding = gate.as_mut().filter(|gate| !gate.buffer.released);
            let deadline = holding.as_ref().and_then(|gate| {
                gate.buffer
                    .first_event_at
                    .map(|first| first + Duration::from_millis(gate.config.max_hold_ms))
            });
            let hold_expired = async {
                match deadline {
                    Some(deadline) => {
                        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                    }
                    None => std::future::pending().await,
                }
            };
            let item = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    progress.finish(turn);
                    return ConsumeOutcome::Failed {
                        error: AgentError::Cancelled,
                        released: progress.released,
                    };
                }
                item = stream.next() => Some(item),
                _ = hold_expired => None,
            };
            let (evaluate, ended) = match item {
                None => (true, false),
                Some(None) => {
                    let unevaluated = holding.as_mut().is_some_and(|gate| {
                        gate.buffer.is_final = true;
                        !gate.buffer.events.is_empty()
                    });
                    (unevaluated, true)
                }
                Some(Some(Err(error))) => {
                    if holding.is_none() {
                        progress.finish(turn);
                    }
                    return ConsumeOutcome::Failed {
                        error: AgentError::from(error),
                        released: progress.released,
                    };
                }
                Some(Some(Ok(event))) => {
                    let now = Instant::now();
                    progress.last_event = Some(now);
                    if let Some(gate) = holding.as_mut() {
                        gate.buffer.push(logical.turn_index, event, now);
                        (
                            gate.buffer.should_evaluate(&gate.config, Instant::now()),
                            false,
                        )
                    } else {
                        if let Err(error) = self.append_retried_message(state, logical).await {
                            return ConsumeOutcome::Failed {
                                error,
                                released: progress.released,
                            };
                        }
                        if let Err(error) = self.apply_stream_event(
                            state,
                            run_id,
                            task_id,
                            turn_index,
                            event,
                            now,
                            turn,
                            &mut progress,
                        ) {
                            return ConsumeOutcome::Failed {
                                error,
                                released: progress.released,
                            };
                        }
                        (false, false)
                    }
                }
            };
            if evaluate
                && let Some(gate) = holding
                && let Err(outcome) = self
                    .run_stream_gate(
                        state,
                        run_id,
                        task_id,
                        turn_index,
                        cancel,
                        gate,
                        logical,
                        run,
                        turn,
                        &mut progress,
                    )
                    .await
            {
                return outcome;
            }
            if ended {
                break;
            }
        }
        progress.finish(turn);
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
        let incomplete_turn = match turn.reason {
            Some(providers::FinishReason::ToolCalls) => !turn.all_calls_complete(),
            Some(providers::FinishReason::Stop) => {
                !turn.calls.is_empty() && !turn.all_calls_complete()
            }
            None => true,
            _ => false,
        };
        if incomplete_turn {
            return ConsumeOutcome::Failed {
                error: AgentError::Provider(providers::ProviderError::bad_response(
                    "incomplete text stream",
                )),
                released: progress.released,
            };
        }
        ConsumeOutcome::Completed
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

fn check_tool_block_owner(turn: &Turn, block_id: &str, call_id: &str) -> Result<(), AgentError> {
    let reused = turn.blocks.iter().any(|block| {
        block.id == block_id
            && block.kind == TurnBlockKind::ToolCall
            && !block.call_id.is_empty()
            && block.call_id != call_id
    });
    if reused {
        return Err(AgentError::Provider(
            providers::ProviderError::bad_response("tool call block is reused by another call"),
        ));
    }
    Ok(())
}

fn finished_tool_name(turn: &Turn, block_id: &str, call_id: &str) -> Result<String, AgentError> {
    check_tool_block_owner(turn, block_id, call_id)?;
    turn.calls
        .iter()
        .find(|call| call.id == call_id)
        .map(|call| call.name.clone())
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| {
            AgentError::Provider(providers::ProviderError::bad_response(
                "tool call finished without a name",
            ))
        })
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
        persist: Option<AssistantPersist>,
    ) -> Result<Option<String>, AgentError> {
        if turn.blocks.is_empty() {
            return Ok(None);
        }
        let plugin_replayed = persist
            .as_ref()
            .and_then(|persist| persist.plugin_replayed.clone());
        let sent_view_estimate = if failed {
            None
        } else {
            persist
                .as_ref()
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
        if let (Some(persist), Some(estimate)) = (persist.as_ref(), filled_estimate) {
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

pub(crate) fn retry_delay(attempt: usize, retry_after: Option<Duration>) -> Option<Duration> {
    let delay = retry_after.unwrap_or_else(|| {
        Duration::from_millis(RETRY_DELAYS_MS[attempt.min(RETRY_DELAYS_MS.len() - 1)])
    });
    (delay <= MAX_RETRY_DELAY).then_some(delay)
}

pub(crate) fn provider_retry_after(error: &providers::ProviderError) -> Option<Duration> {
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

    #[test]
    fn finished_tool_calls_reject_reused_blocks_and_missing_names() {
        let bad_response = |result: Result<String, AgentError>| {
            matches!(
                result,
                Err(AgentError::Provider(
                    providers::ProviderError::BadResponse { .. }
                ))
            )
        };
        let mut turn = Turn::default();
        assert!(bad_response(finished_tool_name(&turn, "0:a", "call-a")));
        ensure_call(&mut turn, "call-a", "echo", Value::Null);
        ensure_call(&mut turn, "call-b", "echo", Value::Null);
        ensure_call(&mut turn, "call-blank", " ", Value::Null);
        let position = ensure_block(&mut turn, "0:a", TurnBlockKind::ToolCall, "echo");
        turn.blocks[position].call_id = "call-a".to_owned();
        assert_eq!(
            finished_tool_name(&turn, "0:a", "call-a"),
            Ok("echo".to_owned())
        );
        assert_eq!(
            finished_tool_name(&turn, "0:b", "call-b"),
            Ok("echo".to_owned())
        );
        assert!(bad_response(finished_tool_name(&turn, "0:a", "call-b")));
        assert!(bad_response(finished_tool_name(&turn, "0:c", "call-blank")));
    }
}
