use std::collections::HashMap;
use std::time::{Duration, Instant};

use providers::{ModelCompat, TextEvent, TokenUsage};
use types::CancellationToken;

use crate::extensions::{
    AgentExtensions, FailurePolicyV15, PluginRef, PluginStreamHookMeta, RetryDirectiveV15,
    RetryErrorFallbackV15, StreamChannelV15, StreamDecisionV15, StreamEventV15, StreamPartV15,
};

pub(crate) const MAX_SHARED_HOLD_CHARS: usize = 16_384;
pub(crate) const MAX_SHARED_HOLD_MS: u64 = 5_000;
pub(crate) const MAX_PLUGIN_RETRIES_PER_REQUEST: u32 = 4;
pub(crate) const MAX_PLUGIN_RETRIES_PER_TURN: u32 = 8;
pub(crate) const MAX_TOTAL_STREAMS_PER_REQUEST: u32 = 16;
pub(crate) const MAX_EXTRA_STREAMS_PER_TURN: u32 = 24;
pub(crate) const MAX_GATE_WALL_MS_PER_REQUEST: u64 = 15_000;
pub(crate) const MAX_GATE_WALL_MS_PER_TURN: u64 = 30_000;
pub(crate) const MAX_NON_GATE_WALL_MS_PER_REQUEST: u64 = 10_000;
pub(crate) const MAX_NON_GATE_WALL_MS_PER_TURN: u64 = 20_000;
pub(crate) const MAX_ABORT_REASON_CHARS: usize = 500;
pub(crate) const MAX_RETRY_REASON_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeldStreamEvent {
    pub arrived_at: Instant,
    pub event: TextEvent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SharedGateConfig {
    pub hold_chars: usize,
    pub batch_chars: usize,
    pub max_hold_ms: u64,
}

impl SharedGateConfig {
    pub(crate) fn from_plugins(
        plugins: &[PluginStreamHookMeta],
        remaining_gate_budget_ms: u64,
    ) -> Option<Self> {
        let mut active = false;
        let mut hold_chars = 0usize;
        let mut batch_chars = u32::MAX;
        let mut max_hold_ms = 0u64;
        for plugin in plugins.iter().filter(|plugin| plugin.hold_chars > 0) {
            active = true;
            hold_chars = hold_chars.max(plugin.hold_chars as usize);
            batch_chars = batch_chars.min(plugin.batch_chars);
            max_hold_ms = max_hold_ms.max(u64::from(plugin.max_hold_ms));
        }
        if !active {
            return None;
        }
        Some(Self {
            hold_chars: hold_chars.min(MAX_SHARED_HOLD_CHARS),
            batch_chars: (batch_chars as usize).clamp(1, 1_024),
            max_hold_ms: max_hold_ms
                .min(MAX_SHARED_HOLD_MS)
                .min(remaining_gate_budget_ms),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AttemptGateBuffer {
    pub events: Vec<HeldStreamEvent>,
    pub held_parts: Vec<StreamPartV15>,
    pub new_parts_since_call: Vec<StreamPartV15>,
    pub held_chars: usize,
    pub chars_since_call: usize,
    pub contains_tool_call: bool,
    pub is_final: bool,
    pub usage: TokenUsage,
    pub first_event_at: Option<Instant>,
    pub released: bool,
    pub total_gate_delay_ms: u64,
    pub tool_call_summaries: Vec<String>,
}

impl AttemptGateBuffer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, turn_index: u32, event: TextEvent, now: Instant) {
        if self.first_event_at.is_none() {
            self.first_event_at = Some(now);
        }
        match &event {
            TextEvent::TextDelta { block_id, text } => {
                let chars = text.chars().count();
                let block_id = format!("{turn_index}:{block_id}");
                append_stream_part(
                    &mut self.held_parts,
                    &block_id,
                    StreamChannelV15::Answer,
                    text,
                );
                append_stream_part(
                    &mut self.new_parts_since_call,
                    &block_id,
                    StreamChannelV15::Answer,
                    text,
                );
                self.held_chars = self.held_chars.saturating_add(chars);
                self.chars_since_call = self.chars_since_call.saturating_add(chars);
            }
            TextEvent::ThinkingDelta { block_id, text } => {
                let chars = text.chars().count();
                let block_id = format!("{turn_index}:{block_id}");
                append_stream_part(
                    &mut self.held_parts,
                    &block_id,
                    StreamChannelV15::Thinking,
                    text,
                );
                append_stream_part(
                    &mut self.new_parts_since_call,
                    &block_id,
                    StreamChannelV15::Thinking,
                    text,
                );
                self.held_chars = self.held_chars.saturating_add(chars);
                self.chars_since_call = self.chars_since_call.saturating_add(chars);
            }
            TextEvent::ReasoningReplay { .. } => {}
            TextEvent::ToolCallStarted {
                block_id: _,
                call_id,
                name,
            } => {
                self.contains_tool_call = true;
                let summary = if name.is_empty() {
                    call_id.clone()
                } else if call_id.is_empty() {
                    name.clone()
                } else {
                    format!("{name}({call_id})")
                };
                self.tool_call_summaries.push(summary);
            }
            TextEvent::ToolCallArguments { delta, .. } => {
                self.contains_tool_call = true;
                let chars = delta.chars().count();
                self.held_chars = self.held_chars.saturating_add(chars);
                self.chars_since_call = self.chars_since_call.saturating_add(chars);
            }
            TextEvent::ToolCallFinished { .. } => {
                self.contains_tool_call = true;
            }
            TextEvent::Usage(usage) => {
                self.usage = usage.clone();
            }
            TextEvent::Finished { .. } => {
                self.is_final = true;
            }
            _ => {}
        }
        self.events.push(HeldStreamEvent {
            arrived_at: now,
            event,
        });
    }

    pub(crate) fn should_evaluate(&self, config: &SharedGateConfig, now: Instant) -> bool {
        !self.released
            && (self.is_final
                || self.chars_since_call >= config.batch_chars
                || self.held_chars >= config.hold_chars
                || self.hold_elapsed_ms(now) >= config.max_hold_ms)
    }

    pub(crate) fn hold_elapsed_ms(&self, now: Instant) -> u64 {
        self.first_event_at
            .map(|first| duration_ms(now.saturating_duration_since(first)))
            .unwrap_or(0)
    }

    pub(crate) fn build_event(
        &self,
        identity: &GateEventIdentity,
        hold_limit: u32,
    ) -> StreamEventV15 {
        StreamEventV15 {
            session_id: identity.session_id.clone(),
            run_id: identity.run_id.clone(),
            request_id: identity.request_id.clone(),
            turn: identity.turn,
            build: identity.build,
            attempt: identity.attempt,
            provider_attempt: identity.provider_attempt,
            held_parts: self.held_parts.clone(),
            new_parts: self.new_parts_since_call.clone(),
            hold_limit,
            contains_tool_call: self.contains_tool_call,
            is_final: self.is_final,
        }
    }

    pub(crate) fn mark_evaluated(&mut self) {
        self.new_parts_since_call.clear();
        self.chars_since_call = 0;
    }

    pub(crate) fn drain_for_release(&mut self) -> Vec<HeldStreamEvent> {
        self.released = true;
        std::mem::take(&mut self.events)
    }

    pub(crate) fn held_text_snapshot(&self) -> String {
        let mut text = String::new();
        for part in &self.held_parts {
            text.push_str(&part.text);
        }
        text
    }

    pub(crate) fn answer_text_only(&self) -> String {
        let mut text = String::new();
        for part in self
            .held_parts
            .iter()
            .filter(|part| part.channel == StreamChannelV15::Answer)
        {
            text.push_str(&part.text);
        }
        text
    }
}

fn append_stream_part(
    parts: &mut Vec<StreamPartV15>,
    block_id: &str,
    channel: StreamChannelV15,
    text: &str,
) {
    if let Some(part) = parts
        .iter_mut()
        .find(|part| part.block_id == block_id && part.channel == channel)
    {
        part.text.push_str(text);
    } else {
        parts.push(StreamPartV15 {
            block_id: block_id.to_owned(),
            channel,
            text: text.to_owned(),
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GateEventIdentity {
    pub session_id: String,
    pub run_id: String,
    pub request_id: String,
    pub turn: u32,
    pub build: u32,
    pub attempt: u32,
    pub provider_attempt: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RetryRefusalReason {
    RetryNotAuthorized,
    RetryDisabled,
    MaxRetriesZero,
    MaxRetriesPerTurnZero,
    PluginRequestLimit,
    PluginTurnLimit,
    RequestRetryLimit,
    TurnRetryLimit,
    RequestStreamLimit,
    TurnExtraStreamLimit,
    GateBudgetExhausted,
    OverlayNotAuthorized,
    OverlayDisabled,
    RequestScopeMismatch,
}

impl RetryRefusalReason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::RetryNotAuthorized => "retry_not_authorized",
            Self::RetryDisabled => "retry_disabled",
            Self::MaxRetriesZero => "max_retries_zero",
            Self::MaxRetriesPerTurnZero => "max_retries_per_turn_zero",
            Self::PluginRequestLimit => "plugin_request_limit",
            Self::PluginTurnLimit => "plugin_turn_limit",
            Self::RequestRetryLimit => "request_retry_limit",
            Self::TurnRetryLimit => "turn_retry_limit",
            Self::RequestStreamLimit => "request_stream_limit",
            Self::TurnExtraStreamLimit => "turn_extra_stream_limit",
            Self::GateBudgetExhausted => "gate_budget_exhausted",
            Self::OverlayNotAuthorized => "overlay_not_authorized",
            Self::OverlayDisabled => "overlay_disabled",
            Self::RequestScopeMismatch => "request_scope_mismatch",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RetryBudgetTracker {
    pub plugin_retries_this_request: u32,
    pub plugin_retries_this_turn: u32,
    pub per_plugin_retries_this_request: HashMap<String, u32>,
    pub per_plugin_retries_this_turn: HashMap<String, u32>,
    pub total_streams_this_request: u32,
    pub extra_streams_this_turn: u32,
    pub gate_wall_ms_this_request: u64,
    pub gate_wall_ms_this_turn: u64,
    pub non_gate_wall_ms_this_request: u64,
    pub non_gate_wall_ms_this_turn: u64,
}

impl RetryBudgetTracker {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn can_plugin_retry(
        &self,
        plugin: &PluginStreamHookMeta,
        directive: &RetryDirectiveV15,
    ) -> Result<(), RetryRefusalReason> {
        if !plugin.retry_authorized {
            return Err(RetryRefusalReason::RetryNotAuthorized);
        }
        if !plugin.retry_enabled {
            return Err(RetryRefusalReason::RetryDisabled);
        }
        if plugin.max_retries == 0 {
            return Err(RetryRefusalReason::MaxRetriesZero);
        }
        if plugin.max_retries_per_turn == 0 {
            return Err(RetryRefusalReason::MaxRetriesPerTurnZero);
        }
        let plugin_id = plugin.plugin.id.as_str();
        let plugin_request_retries = self
            .per_plugin_retries_this_request
            .get(plugin_id)
            .copied()
            .unwrap_or(0);
        if plugin_request_retries >= plugin.max_retries {
            return Err(RetryRefusalReason::PluginRequestLimit);
        }
        let plugin_turn_retries = self
            .per_plugin_retries_this_turn
            .get(plugin_id)
            .copied()
            .unwrap_or(0);
        if plugin_turn_retries >= plugin.max_retries_per_turn {
            return Err(RetryRefusalReason::PluginTurnLimit);
        }
        if self.plugin_retries_this_request >= MAX_PLUGIN_RETRIES_PER_REQUEST {
            return Err(RetryRefusalReason::RequestRetryLimit);
        }
        if self.plugin_retries_this_turn >= MAX_PLUGIN_RETRIES_PER_TURN {
            return Err(RetryRefusalReason::TurnRetryLimit);
        }
        if self.total_streams_this_request >= MAX_TOTAL_STREAMS_PER_REQUEST {
            return Err(RetryRefusalReason::RequestStreamLimit);
        }
        if self.extra_streams_this_turn >= MAX_EXTRA_STREAMS_PER_TURN {
            return Err(RetryRefusalReason::TurnExtraStreamLimit);
        }
        if self.remaining_gate_budget_ms() == 0 {
            return Err(RetryRefusalReason::GateBudgetExhausted);
        }
        if directive.overlay.is_some() {
            if !plugin.overlay_authorized {
                return Err(RetryRefusalReason::OverlayNotAuthorized);
            }
            if !plugin.overlay_enabled {
                return Err(RetryRefusalReason::OverlayDisabled);
            }
            if !plugin.request_scope_matches {
                return Err(RetryRefusalReason::RequestScopeMismatch);
            }
        }
        Ok(())
    }

    pub(crate) fn record_plugin_retry(&mut self, plugin_id: &str) {
        self.plugin_retries_this_request = self.plugin_retries_this_request.saturating_add(1);
        self.plugin_retries_this_turn = self.plugin_retries_this_turn.saturating_add(1);
        let request_count = self
            .per_plugin_retries_this_request
            .entry(plugin_id.to_owned())
            .or_insert(0);
        *request_count = (*request_count).saturating_add(1);
        let turn_count = self
            .per_plugin_retries_this_turn
            .entry(plugin_id.to_owned())
            .or_insert(0);
        *turn_count = (*turn_count).saturating_add(1);
    }

    pub(crate) fn record_host_stream_call(&mut self, is_extra: bool) {
        self.total_streams_this_request = self.total_streams_this_request.saturating_add(1);
        if is_extra {
            self.extra_streams_this_turn = self.extra_streams_this_turn.saturating_add(1);
        }
    }

    pub(crate) fn remaining_gate_budget_ms(&self) -> u64 {
        MAX_GATE_WALL_MS_PER_REQUEST
            .saturating_sub(self.gate_wall_ms_this_request)
            .min(MAX_GATE_WALL_MS_PER_TURN.saturating_sub(self.gate_wall_ms_this_turn))
    }

    pub(crate) fn remaining_non_gate_budget_ms(&self) -> u64 {
        MAX_NON_GATE_WALL_MS_PER_REQUEST
            .saturating_sub(self.non_gate_wall_ms_this_request)
            .min(
                MAX_NON_GATE_WALL_MS_PER_TURN
                    .saturating_sub(self.non_gate_wall_ms_this_turn),
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GateDecisionAudit {
    pub plugin: PluginRef,
    pub decision: String,
    pub reason: Option<String>,
    pub gate_delay_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GateOutcome {
    Allow {
        forced: bool,
        refusal_reason: Option<String>,
        decisions: Vec<GateDecisionAudit>,
    },
    Hold {
        decisions: Vec<GateDecisionAudit>,
    },
    Abort {
        plugin: PluginRef,
        reason: String,
        decisions: Vec<GateDecisionAudit>,
    },
    Retry {
        plugin: PluginRef,
        directive: RetryDirectiveV15,
        decisions: Vec<GateDecisionAudit>,
    },
}

pub(crate) struct StreamGateEvaluation<'a> {
    pub extensions: &'a dyn AgentExtensions,
    pub plugins: &'a [PluginStreamHookMeta],
    pub event: &'a StreamEventV15,
    pub buffer: &'a AttemptGateBuffer,
    pub config: &'a SharedGateConfig,
    pub budget: &'a RetryBudgetTracker,
    pub now: Instant,
    pub cancel: CancellationToken,
}

pub(crate) async fn evaluate_stream_gate(evaluation: StreamGateEvaluation<'_>) -> GateOutcome {
    let initial_hold_elapsed = evaluation.buffer.hold_elapsed_ms(evaluation.now);
    let initial_remaining_gate = evaluation.budget.remaining_gate_budget_ms();
    if evaluation.buffer.held_chars >= evaluation.config.hold_chars
        || initial_hold_elapsed >= evaluation.config.max_hold_ms
        || initial_remaining_gate == 0
    {
        let reason = if evaluation.buffer.held_chars >= evaluation.config.hold_chars {
            "hold_chars"
        } else if initial_hold_elapsed >= evaluation.config.max_hold_ms {
            "max_hold_ms"
        } else {
            "gate_budget"
        };
        logging::warn!(reason = %reason, "agent.plugin_stream_gate_forced_allow");
        return GateOutcome::Allow {
            forced: true,
            refusal_reason: None,
            decisions: Vec::new(),
        };
    }

    let started = Instant::now();
    let mut decisions = Vec::new();
    let mut retry: Option<(PluginStreamHookMeta, RetryDirectiveV15)> = None;
    let mut hold_seen = false;
    let mut forced_by_budget_exhaustion = false;

    for plugin in evaluation.plugins {
        let elapsed_ms = duration_ms(started.elapsed());
        let hold_elapsed = evaluation
            .buffer
            .hold_elapsed_ms(evaluation.now)
            .saturating_add(elapsed_ms);
        let remaining_hold = evaluation.config.max_hold_ms.saturating_sub(hold_elapsed);
        let remaining_gate = evaluation
            .budget
            .remaining_gate_budget_ms()
            .saturating_sub(elapsed_ms);
        if remaining_hold == 0 || remaining_gate == 0 {
            let reason = if remaining_hold == 0 {
                "hold limit reached"
            } else {
                "gate budget exhausted"
            };
            decisions.push(GateDecisionAudit {
                plugin: plugin.plugin.clone(),
                decision: "budget_exhausted".to_owned(),
                reason: Some(reason.to_owned()),
                gate_delay_ms: hold_elapsed,
            });
            match plugin.on_failure {
                FailurePolicyV15::Block => {
                    return GateOutcome::Abort {
                        plugin: plugin.plugin.clone(),
                        reason: clamped_chars(reason, MAX_ABORT_REASON_CHARS),
                        decisions,
                    };
                }
                FailurePolicyV15::Skip => {
                    forced_by_budget_exhaustion = true;
                    break;
                }
            }
        }
        let call_limit = if plugin.call_timeout_ms > 0 {
            remaining_hold
                .min(remaining_gate)
                .min(u64::from(plugin.call_timeout_ms))
        } else {
            remaining_hold.min(remaining_gate)
        };
        let result = tokio::time::timeout(
            Duration::from_millis(call_limit),
            evaluation.extensions.invoke_stream_gate(
                &plugin.plugin.id,
                evaluation.event.clone(),
                evaluation.cancel.clone(),
            ),
        )
        .await;
        let gate_delay_ms = evaluation
            .buffer
            .hold_elapsed_ms(evaluation.now)
            .saturating_add(duration_ms(started.elapsed()));
        match result {
            Ok(Ok(StreamDecisionV15::Allow)) => {
                decisions.push(GateDecisionAudit {
                    plugin: plugin.plugin.clone(),
                    decision: "allow".to_owned(),
                    reason: None,
                    gate_delay_ms,
                });
            }
            Ok(Ok(StreamDecisionV15::Hold)) => {
                hold_seen = true;
                decisions.push(GateDecisionAudit {
                    plugin: plugin.plugin.clone(),
                    decision: "hold".to_owned(),
                    reason: None,
                    gate_delay_ms,
                });
            }
            Ok(Ok(StreamDecisionV15::Abort(reason))) => {
                let reason = clamped_chars(&reason, MAX_ABORT_REASON_CHARS);
                decisions.push(GateDecisionAudit {
                    plugin: plugin.plugin.clone(),
                    decision: "abort".to_owned(),
                    reason: Some(reason.clone()),
                    gate_delay_ms,
                });
                return GateOutcome::Abort {
                    plugin: plugin.plugin.clone(),
                    reason,
                    decisions,
                };
            }
            Ok(Ok(StreamDecisionV15::Retry(mut directive))) => {
                directive.reason = clamped_chars(&directive.reason, MAX_RETRY_REASON_CHARS);
                decisions.push(GateDecisionAudit {
                    plugin: plugin.plugin.clone(),
                    decision: "retry".to_owned(),
                    reason: Some(directive.reason.clone()),
                    gate_delay_ms,
                });
                if retry.is_none() {
                    retry = Some((plugin.clone(), directive));
                }
            }
            Ok(Err(error)) => {
                let reason = clamped_chars(&error.to_string(), MAX_ABORT_REASON_CHARS);
                decisions.push(GateDecisionAudit {
                    plugin: plugin.plugin.clone(),
                    decision: "error".to_owned(),
                    reason: Some(reason.clone()),
                    gate_delay_ms,
                });
                match plugin.on_failure {
                    FailurePolicyV15::Block => {
                        return GateOutcome::Abort {
                            plugin: plugin.plugin.clone(),
                            reason,
                            decisions,
                        };
                    }
                    FailurePolicyV15::Skip => {}
                }
            }
            Err(_) => {
                let reason = clamped_chars("stream gate timed out", MAX_ABORT_REASON_CHARS);
                decisions.push(GateDecisionAudit {
                    plugin: plugin.plugin.clone(),
                    decision: "timeout".to_owned(),
                    reason: Some(reason.clone()),
                    gate_delay_ms,
                });
                match plugin.on_failure {
                    FailurePolicyV15::Block => {
                        return GateOutcome::Abort {
                            plugin: plugin.plugin.clone(),
                            reason,
                            decisions,
                        };
                    }
                    FailurePolicyV15::Skip => {}
                }
            }
        }
    }

    if let Some((plugin, directive)) = retry {
        match evaluation.budget.can_plugin_retry(&plugin, &directive) {
            Ok(()) => {
                return GateOutcome::Retry {
                    plugin: plugin.plugin,
                    directive,
                    decisions,
                };
            }
            Err(refusal) => {
                logging::warn!(
                    plugin_id = %plugin.plugin.id,
                    reason = %refusal.as_str(),
                    "agent.plugin_stream_retry_refused"
                );
                return GateOutcome::Allow {
                    forced: false,
                    refusal_reason: Some(refusal.as_str().to_owned()),
                    decisions,
                };
            }
        }
    }

    if hold_seen {
        let elapsed_ms = duration_ms(started.elapsed());
        let hold_elapsed = evaluation
            .buffer
            .hold_elapsed_ms(evaluation.now)
            .saturating_add(elapsed_ms);
        let remaining_gate = evaluation
            .budget
            .remaining_gate_budget_ms()
            .saturating_sub(elapsed_ms);
        let forced = evaluation.event.is_final
            || evaluation.buffer.held_chars >= evaluation.config.hold_chars
            || hold_elapsed >= evaluation.config.max_hold_ms
            || remaining_gate == 0;
        if forced {
            logging::warn!(
                reason = "hold_limit",
                "agent.plugin_stream_gate_forced_allow"
            );
            return GateOutcome::Allow {
                forced: true,
                refusal_reason: None,
                decisions,
            };
        }
        return GateOutcome::Hold { decisions };
    }

    GateOutcome::Allow {
        forced: forced_by_budget_exhaustion,
        refusal_reason: None,
        decisions,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FallbackRejectReason {
    Aborted,
    ReasoningRequired,
    ContainsToolCall,
    EmptyAnswer,
}

pub(crate) fn select_replay_fallback(
    source_buffer: &AttemptGateBuffer,
    fallback_mode: RetryErrorFallbackV15,
    attempt_already_released: bool,
    compat: &ModelCompat,
    compat_allows_plain_replay_override: bool,
) -> Result<String, FallbackRejectReason> {
    if fallback_mode == RetryErrorFallbackV15::Abort || attempt_already_released {
        return Err(FallbackRejectReason::Aborted);
    }
    if compat.requires_reasoning_content_on_assistant_messages
        && !compat_allows_plain_replay_override
    {
        return Err(FallbackRejectReason::ReasoningRequired);
    }
    if source_buffer.contains_tool_call {
        return Err(FallbackRejectReason::ContainsToolCall);
    }
    let answer = source_buffer.answer_text_only();
    if answer.is_empty() {
        return Err(FallbackRejectReason::EmptyAnswer);
    }
    Ok(answer)
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn clamped_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    use futures::future::BoxFuture;
    use providers::Protocol;

    use super::*;
    use crate::contracts::AgentError;
    use crate::extensions::RequestOverlayV15;

    fn plugin_ref(id: &str) -> PluginRef {
        PluginRef {
            id: id.to_owned(),
            name: id.to_owned(),
            version: "1.0.0".to_owned(),
            package_digest: "digest".to_owned(),
        }
    }

    fn plugin_meta(id: &str) -> PluginStreamHookMeta {
        PluginStreamHookMeta {
            plugin: plugin_ref(id),
            hold_chars: 100,
            batch_chars: 20,
            call_timeout_ms: 500,
            max_hold_ms: 1_000,
            on_failure: FailurePolicyV15::Block,
            max_retries: 4,
            max_retries_per_turn: 8,
            retry_authorized: true,
            retry_enabled: true,
            overlay_authorized: true,
            overlay_enabled: true,
            params_authorized: true,
            request_scope_matches: true,
        }
    }

    fn retry_directive(reason: &str) -> RetryDirectiveV15 {
        RetryDirectiveV15 {
            reason: reason.to_owned(),
            contexts: Vec::new(),
            parameters: Vec::new(),
            overlay: None,
            fallback_on_error: RetryErrorFallbackV15::ReplayBuffered,
        }
    }

    fn identity() -> GateEventIdentity {
        GateEventIdentity {
            session_id: "session".to_owned(),
            run_id: "run".to_owned(),
            request_id: "request".to_owned(),
            turn: 2,
            build: 1,
            attempt: 1,
            provider_attempt: 1,
        }
    }

    struct MockExtensions {
        decisions: HashMap<String, Result<StreamDecisionV15, AgentError>>,
        slow: HashSet<String>,
        calls: Mutex<Vec<String>>,
    }

    impl MockExtensions {
        fn new() -> Self {
            Self {
                decisions: HashMap::new(),
                slow: HashSet::new(),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn decide(mut self, plugin_id: &str, decision: StreamDecisionV15) -> Self {
            self.decisions
                .insert(plugin_id.to_owned(), Ok(decision));
            self
        }

        fn fail(mut self, plugin_id: &str, error: AgentError) -> Self {
            self.decisions.insert(plugin_id.to_owned(), Err(error));
            self
        }

        fn slow(mut self, plugin_id: &str) -> Self {
            self.slow.insert(plugin_id.to_owned());
            self
        }

        fn called(&self) -> Vec<String> {
            self.calls.lock().expect("calls lock").clone()
        }
    }

    impl AgentExtensions for MockExtensions {
        fn invoke_stream_gate<'a>(
            &'a self,
            plugin_id: &'a str,
            _event: StreamEventV15,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<StreamDecisionV15, AgentError>> {
            self.calls
                .lock()
                .expect("calls lock")
                .push(plugin_id.to_owned());
            let slow = self.slow.contains(plugin_id);
            let decision = self
                .decisions
                .get(plugin_id)
                .cloned()
                .unwrap_or(Ok(StreamDecisionV15::Allow));
            Box::pin(async move {
                if slow {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                decision
            })
        }
    }

    async fn evaluate(
        extensions: &dyn AgentExtensions,
        plugins: &[PluginStreamHookMeta],
        event: &StreamEventV15,
        buffer: &AttemptGateBuffer,
        config: &SharedGateConfig,
        budget: &RetryBudgetTracker,
        now: Instant,
    ) -> GateOutcome {
        evaluate_stream_gate(StreamGateEvaluation {
            extensions,
            plugins,
            event,
            buffer,
            config,
            budget,
            now,
            cancel: CancellationToken::new(),
        })
        .await
    }

    fn config_for(plugins: &[PluginStreamHookMeta]) -> SharedGateConfig {
        SharedGateConfig::from_plugins(plugins, 15_000).expect("gate config")
    }

    fn buffer_with_answer(now: Instant, answer: &str) -> AttemptGateBuffer {
        let mut buffer = AttemptGateBuffer::new();
        buffer.push(
            1,
            TextEvent::TextDelta {
                block_id: "answer".to_owned(),
                text: answer.to_owned(),
            },
            now,
        );
        buffer
    }

    #[test]
    fn shared_gate_config_requires_holding_plugins_and_clamps_limits() {
        let mut inactive = plugin_meta("inactive");
        inactive.hold_chars = 0;
        assert!(SharedGateConfig::from_plugins(&[inactive], 15_000).is_none());
        assert!(SharedGateConfig::from_plugins(&[], 15_000).is_none());

        let mut huge = plugin_meta("huge");
        huge.hold_chars = 30_000;
        huge.batch_chars = 4_000;
        huge.max_hold_ms = 9_000;
        let mut tiny = plugin_meta("tiny");
        tiny.hold_chars = 10;
        tiny.batch_chars = 0;
        tiny.max_hold_ms = 20;
        let config =
            SharedGateConfig::from_plugins(&[huge.clone(), tiny], 3_000).expect("gate config");
        assert_eq!(
            config,
            SharedGateConfig {
                hold_chars: MAX_SHARED_HOLD_CHARS,
                batch_chars: 1,
                max_hold_ms: 3_000,
            }
        );
        let config = SharedGateConfig::from_plugins(&[huge], 99_000).expect("gate config");
        assert_eq!(config.max_hold_ms, MAX_SHARED_HOLD_MS);
        assert_eq!(config.batch_chars, 1_024);
    }

    #[test]
    fn buffer_coalesces_parts_counts_chars_and_marks_evaluation_boundaries() {
        let start = Instant::now();
        let mut buffer = AttemptGateBuffer::new();
        buffer.push(
            3,
            TextEvent::ThinkingDelta {
                block_id: "t".to_owned(),
                text: "think".to_owned(),
            },
            start,
        );
        buffer.push(
            3,
            TextEvent::TextDelta {
                block_id: "a".to_owned(),
                text: "hel".to_owned(),
            },
            start + Duration::from_millis(10),
        );
        buffer.push(
            3,
            TextEvent::TextDelta {
                block_id: "a".to_owned(),
                text: "lo".to_owned(),
            },
            start + Duration::from_millis(20),
        );
        assert_eq!(buffer.held_parts.len(), 2);
        assert_eq!(buffer.held_parts[0].block_id, "3:t");
        assert_eq!(buffer.held_parts[1].block_id, "3:a");
        assert_eq!(buffer.held_parts[1].text, "hello");
        assert_eq!(buffer.held_chars, 10);
        assert_eq!(buffer.chars_since_call, 10);
        assert_eq!(buffer.held_text_snapshot(), "thinkhello");
        assert_eq!(buffer.answer_text_only(), "hello");
        assert_eq!(buffer.first_event_at, Some(start));

        buffer.mark_evaluated();
        assert!(buffer.new_parts_since_call.is_empty());
        assert_eq!(buffer.chars_since_call, 0);
        buffer.push(
            3,
            TextEvent::TextDelta {
                block_id: "a".to_owned(),
                text: "!".to_owned(),
            },
            start + Duration::from_millis(30),
        );
        assert_eq!(buffer.held_parts[1].text, "hello!");
        assert_eq!(buffer.new_parts_since_call.len(), 1);
        assert_eq!(buffer.new_parts_since_call[0].text, "!");
        assert_eq!(buffer.chars_since_call, 1);
    }

    #[test]
    fn buffer_preserves_arrival_timestamps_and_order_through_hold_and_release() {
        let start = Instant::now();
        let config = SharedGateConfig {
            hold_chars: 64,
            batch_chars: 100,
            max_hold_ms: 5_000,
        };
        let mut buffer = AttemptGateBuffer::new();
        let first_at = start;
        let second_at = start + Duration::from_millis(25);
        buffer.push(
            1,
            TextEvent::TextDelta {
                block_id: "a".to_owned(),
                text: "one".to_owned(),
            },
            first_at,
        );
        buffer.push(
            1,
            TextEvent::TextDelta {
                block_id: "a".to_owned(),
                text: "two".to_owned(),
            },
            second_at,
        );
        assert!(!buffer.should_evaluate(&config, start + Duration::from_millis(10)));
        assert!(buffer.should_evaluate(&config, start + Duration::from_millis(5_000)));
        assert_eq!(buffer.hold_elapsed_ms(second_at), 25);

        let drained = buffer.drain_for_release();
        assert!(buffer.released);
        assert!(!buffer.should_evaluate(&config, start + Duration::from_secs(10)));
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].arrived_at, first_at);
        assert_eq!(drained[1].arrived_at, second_at);
        assert!(matches!(
            &drained[0].event,
            TextEvent::TextDelta { text, .. } if text.as_str() == "one"
        ));
        assert!(matches!(
            &drained[1].event,
            TextEvent::TextDelta { text, .. } if text.as_str() == "two"
        ));
        assert!(buffer.drain_for_release().is_empty());
    }

    #[test]
    fn buffer_tracks_tool_calls_usage_and_final_state() {
        let start = Instant::now();
        let mut buffer = AttemptGateBuffer::new();
        let usage = TokenUsage::new(10, 4, 2, 0);
        buffer.push(
            1,
            TextEvent::ToolCallStarted {
                block_id: "call".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            },
            start,
        );
        buffer.push(
            1,
            TextEvent::ToolCallArguments {
                block_id: "call".to_owned(),
                delta: "{}".to_owned(),
            },
            start,
        );
        buffer.push(1, TextEvent::Usage(usage.clone()), start);
        assert!(buffer.contains_tool_call);
        assert_eq!(buffer.tool_call_summaries, vec!["echo(call-1)".to_owned()]);
        assert_eq!(buffer.usage, usage);
        assert_eq!(buffer.held_chars, 2);
        assert!(!buffer.is_final);
        buffer.push(
            1,
            TextEvent::Finished {
                reason: providers::FinishReason::Stop,
            },
            start,
        );
        assert!(buffer.is_final);
        let config = SharedGateConfig {
            hold_chars: 1_000,
            batch_chars: 1_000,
            max_hold_ms: 5_000,
        };
        assert!(buffer.should_evaluate(&config, start));
    }

    async fn run_priority_case(
        decisions: Vec<(&str, StreamDecisionV15)>,
        final_event: bool,
    ) -> (GateOutcome, MockExtensions, AttemptGateBuffer, SharedGateConfig) {
        let plugins: Vec<PluginStreamHookMeta> = decisions
            .iter()
            .map(|(id, _)| plugin_meta(id))
            .collect();
        let config = config_for(&plugins);
        let now = Instant::now();
        let mut buffer = buffer_with_answer(now, "answer");
        if final_event {
            buffer.push(
                1,
                TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                },
                now,
            );
        }
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let mut extensions = MockExtensions::new();
        for (id, decision) in decisions {
            extensions = extensions.decide(id, decision);
        }
        let budget = RetryBudgetTracker::new();
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        (outcome, extensions, buffer, config)
    }

    #[tokio::test]
    async fn allow_does_not_short_circuit_and_abort_wins_over_retry_hold_and_allow() {
        let (outcome, extensions, _buffer, _config) = run_priority_case(
            vec![
                ("allow-plugin", StreamDecisionV15::Allow),
                ("hold-plugin", StreamDecisionV15::Hold),
                ("retry-plugin", StreamDecisionV15::Retry(retry_directive("retry"))),
                ("abort-plugin", StreamDecisionV15::Abort("blocked".to_owned())),
            ],
            false,
        )
        .await;
        assert_eq!(
            extensions.called(),
            vec![
                "allow-plugin".to_owned(),
                "hold-plugin".to_owned(),
                "retry-plugin".to_owned(),
                "abort-plugin".to_owned()
            ]
        );
        match outcome {
            GateOutcome::Abort {
                plugin,
                reason,
                decisions,
            } => {
                assert_eq!(plugin.id, "abort-plugin");
                assert_eq!(reason, "blocked");
                assert_eq!(decisions.len(), 4);
            }
            other => panic!("expected abort, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn retry_beats_hold_and_uses_first_retry_plugin_in_extension_order() {
        let (outcome, extensions, _buffer, _config) = run_priority_case(
            vec![
                ("allow-plugin", StreamDecisionV15::Allow),
                ("first-retry", StreamDecisionV15::Retry(retry_directive("first"))),
                ("hold-plugin", StreamDecisionV15::Hold),
                ("second-retry", StreamDecisionV15::Retry(retry_directive("second"))),
            ],
            true,
        )
        .await;
        assert_eq!(extensions.called().len(), 4);
        match outcome {
            GateOutcome::Retry {
                plugin,
                directive,
                decisions,
            } => {
                assert_eq!(plugin.id, "first-retry");
                assert_eq!(directive.reason, "first");
                assert_eq!(decisions.len(), 4);
            }
            other => panic!("expected retry, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn hold_beats_allow_and_is_forced_to_allow_at_final_event() {
        let (outcome, _extensions, _buffer, _config) = run_priority_case(
            vec![
                ("allow-plugin", StreamDecisionV15::Allow),
                ("hold-plugin", StreamDecisionV15::Hold),
            ],
            false,
        )
        .await;
        match outcome {
            GateOutcome::Hold { decisions } => {
                assert_eq!(decisions.len(), 2);
                assert_eq!(decisions[1].decision, "hold");
            }
            other => panic!("expected hold, got {other:?}"),
        }

        let (forced, _extensions, _buffer, _config) = run_priority_case(
            vec![
                ("allow-plugin", StreamDecisionV15::Allow),
                ("hold-plugin", StreamDecisionV15::Hold),
            ],
            true,
        )
        .await;
        match forced {
            GateOutcome::Allow {
                forced,
                refusal_reason,
                decisions,
            } => {
                assert!(forced);
                assert!(refusal_reason.is_none());
                assert_eq!(decisions.len(), 2);
            }
            other => panic!("expected forced allow, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn hold_limit_and_gate_budget_force_allow_before_calling_plugins() {
        let plugins = vec![plugin_meta("hold-plugin")];
        let config = SharedGateConfig {
            hold_chars: 4,
            batch_chars: 100,
            max_hold_ms: 5_000,
        };
        let now = Instant::now();
        let buffer = buffer_with_answer(now, "hello");
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let extensions = MockExtensions::new().decide("hold-plugin", StreamDecisionV15::Hold);
        let budget = RetryBudgetTracker::new();
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        assert!(matches!(
            outcome,
            GateOutcome::Allow {
                forced: true,
                refusal_reason: None,
                decisions,
            } if decisions.is_empty()
        ));
        assert!(extensions.called().is_empty());

        let config = SharedGateConfig {
            hold_chars: 1_000,
            batch_chars: 100,
            max_hold_ms: 5_000,
        };
        let buffer = buffer_with_answer(now, "hello");
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let extensions = MockExtensions::new().decide("hold-plugin", StreamDecisionV15::Hold);
        let mut budget = RetryBudgetTracker::new();
        budget.gate_wall_ms_this_request = MAX_GATE_WALL_MS_PER_REQUEST;
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        assert!(matches!(
            outcome,
            GateOutcome::Allow {
                forced: true,
                refusal_reason: None,
                decisions,
            } if decisions.is_empty()
        ));
        assert!(extensions.called().is_empty());
    }

    #[tokio::test]
    async fn retry_refusal_falls_back_to_allow_instead_of_failing_the_turn() {
        let mut plugin = plugin_meta("retry-plugin");
        plugin.retry_authorized = false;
        let plugins = vec![plugin];
        let config = config_for(&plugins);
        let now = Instant::now();
        let buffer = buffer_with_answer(now, "answer");
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let extensions = MockExtensions::new().decide(
            "retry-plugin",
            StreamDecisionV15::Retry(retry_directive("retry")),
        );
        let budget = RetryBudgetTracker::new();
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        match outcome {
            GateOutcome::Allow {
                forced,
                refusal_reason,
                decisions,
            } => {
                assert!(!forced);
                assert_eq!(
                    refusal_reason.as_deref(),
                    Some(RetryRefusalReason::RetryNotAuthorized.as_str())
                );
                assert_eq!(decisions.len(), 1);
                assert_eq!(decisions[0].decision, "retry");
            }
            other => panic!("expected allow fallback, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn abort_reason_is_clamped_and_skip_failures_do_not_block_other_plugins() {
        let plugins = vec![plugin_meta("limited")];
        let config = config_for(&plugins);
        let now = Instant::now();
        let buffer = buffer_with_answer(now, "answer");
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let long_reason = "x".repeat(MAX_ABORT_REASON_CHARS + 100);
        let extensions = MockExtensions::new()
            .decide("limited", StreamDecisionV15::Abort(long_reason));
        let budget = RetryBudgetTracker::new();
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        match outcome {
            GateOutcome::Abort { reason, .. } => {
                assert_eq!(reason.chars().count(), MAX_ABORT_REASON_CHARS);
            }
            other => panic!("expected abort, got {other:?}"),
        }

        let mut skipping = plugin_meta("failing");
        skipping.on_failure = FailurePolicyV15::Skip;
        let mut allow_after = plugin_meta("after");
        allow_after.on_failure = FailurePolicyV15::Block;
        let plugins = vec![skipping, allow_after];
        let config = config_for(&plugins);
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let extensions = MockExtensions::new()
            .fail("failing", AgentError::RunFailed)
            .decide("after", StreamDecisionV15::Allow);
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        assert_eq!(
            extensions.called(),
            vec!["failing".to_owned(), "after".to_owned()]
        );
        assert!(matches!(
            outcome,
            GateOutcome::Allow {
                forced: false,
                refusal_reason: None,
                decisions,
            } if decisions.len() == 2 && decisions[0].decision == "error"
        ));

        let mut blocking = plugin_meta("failing");
        blocking.on_failure = FailurePolicyV15::Block;
        let allow_after = plugin_meta("after");
        let plugins = vec![blocking, allow_after];
        let config = config_for(&plugins);
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let extensions = MockExtensions::new()
            .fail("failing", AgentError::RunFailed)
            .decide("after", StreamDecisionV15::Allow);
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        assert_eq!(extensions.called(), vec!["failing".to_owned()]);
        assert!(matches!(
            outcome,
            GateOutcome::Abort { plugin, .. } if plugin.id == "failing"
        ));
    }

    #[tokio::test]
    async fn plugin_timeout_applies_failure_policy_and_clamps_retry_reason() {
        let mut timeout = plugin_meta("slow");
        timeout.call_timeout_ms = 5;
        timeout.on_failure = FailurePolicyV15::Skip;
        let allow_after = plugin_meta("after");
        let plugins = vec![timeout, allow_after];
        let config = config_for(&plugins);
        let now = Instant::now();
        let buffer = buffer_with_answer(now, "answer");
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let extensions = MockExtensions::new()
            .slow("slow")
            .decide("after", StreamDecisionV15::Allow);
        let budget = RetryBudgetTracker::new();
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        assert!(matches!(
            outcome,
            GateOutcome::Allow {
                forced: false,
                refusal_reason: None,
                decisions,
            } if decisions.len() == 2 && decisions[0].decision == "timeout"
        ));

        let mut retrying = plugin_meta("retry");
        retrying.max_retries = 4;
        let plugins = vec![retrying];
        let config = config_for(&plugins);
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let long_reason = "r".repeat(MAX_RETRY_REASON_CHARS + 50);
        let extensions = MockExtensions::new()
            .decide("retry", StreamDecisionV15::Retry(retry_directive(&long_reason)));
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        match outcome {
            GateOutcome::Retry { directive, .. } => {
                assert_eq!(directive.reason.chars().count(), MAX_RETRY_REASON_CHARS);
            }
            other => panic!("expected retry, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn exhausted_gate_budget_mid_loop_applies_plugin_failure_policy() {
        let mut slow = plugin_meta("slow");
        slow.call_timeout_ms = 500;
        slow.on_failure = FailurePolicyV15::Skip;
        let after = plugin_meta("after");
        let plugins = vec![slow, after];
        let config = SharedGateConfig {
            hold_chars: 1_000,
            batch_chars: 100,
            max_hold_ms: 5_000,
        };
        let now = Instant::now();
        let buffer = buffer_with_answer(now, "answer");
        let event = buffer.build_event(&identity(), config.hold_chars as u32);
        let mut budget = RetryBudgetTracker::new();
        budget.gate_wall_ms_this_request = MAX_GATE_WALL_MS_PER_REQUEST - 10;
        let extensions = MockExtensions::new().slow("slow");
        let outcome = evaluate(
            &extensions,
            &plugins,
            &event,
            &buffer,
            &config,
            &budget,
            now,
        )
        .await;
        assert_eq!(extensions.called(), vec!["slow".to_owned()]);
        assert!(matches!(
            outcome,
            GateOutcome::Abort { plugin, .. } if plugin.id == "after"
        ));
    }

    #[test]
    fn retry_budget_enforces_per_plugin_global_stream_overlay_and_wall_limits() {
        let plugin = plugin_meta("p");
        let directive = retry_directive("retry");
        let mut budget = RetryBudgetTracker::new();
        assert_eq!(budget.can_plugin_retry(&plugin, &directive), Ok(()));
        assert_eq!(
            budget.remaining_gate_budget_ms(),
            MAX_GATE_WALL_MS_PER_REQUEST
        );
        assert_eq!(
            budget.remaining_non_gate_budget_ms(),
            MAX_NON_GATE_WALL_MS_PER_REQUEST
        );

        let mut unauthorized = plugin.clone();
        unauthorized.retry_authorized = false;
        assert_eq!(
            budget.can_plugin_retry(&unauthorized, &directive),
            Err(RetryRefusalReason::RetryNotAuthorized)
        );
        let mut disabled = plugin.clone();
        disabled.retry_enabled = false;
        assert_eq!(
            budget.can_plugin_retry(&disabled, &directive),
            Err(RetryRefusalReason::RetryDisabled)
        );
        let mut zero = plugin.clone();
        zero.max_retries = 0;
        assert_eq!(
            budget.can_plugin_retry(&zero, &directive),
            Err(RetryRefusalReason::MaxRetriesZero)
        );
        let mut zero_turn = plugin.clone();
        zero_turn.max_retries_per_turn = 0;
        assert_eq!(
            budget.can_plugin_retry(&zero_turn, &directive),
            Err(RetryRefusalReason::MaxRetriesPerTurnZero)
        );

        let mut capped = plugin.clone();
        capped.max_retries = 1;
        capped.max_retries_per_turn = 1;
        budget.record_plugin_retry("p");
        assert_eq!(budget.per_plugin_retries_this_request.get("p"), Some(&1));
        assert_eq!(budget.per_plugin_retries_this_turn.get("p"), Some(&1));
        assert_eq!(
            budget.can_plugin_retry(&capped, &directive),
            Err(RetryRefusalReason::PluginRequestLimit)
        );

        let mut budget = RetryBudgetTracker::new();
        budget.per_plugin_retries_this_request.insert("p".to_owned(), 0);
        budget.per_plugin_retries_this_turn.insert("p".to_owned(), 4);
        let mut capped_turn = plugin.clone();
        capped_turn.max_retries = 10;
        capped_turn.max_retries_per_turn = 4;
        assert_eq!(
            budget.can_plugin_retry(&capped_turn, &directive),
            Err(RetryRefusalReason::PluginTurnLimit)
        );

        let mut budget = RetryBudgetTracker::new();
        budget.plugin_retries_this_request = MAX_PLUGIN_RETRIES_PER_REQUEST;
        assert_eq!(
            budget.can_plugin_retry(&plugin, &directive),
            Err(RetryRefusalReason::RequestRetryLimit)
        );
        let mut budget = RetryBudgetTracker::new();
        budget.plugin_retries_this_turn = MAX_PLUGIN_RETRIES_PER_TURN;
        assert_eq!(
            budget.can_plugin_retry(&plugin, &directive),
            Err(RetryRefusalReason::TurnRetryLimit)
        );
        let mut budget = RetryBudgetTracker::new();
        budget.total_streams_this_request = MAX_TOTAL_STREAMS_PER_REQUEST;
        assert_eq!(
            budget.can_plugin_retry(&plugin, &directive),
            Err(RetryRefusalReason::RequestStreamLimit)
        );
        let mut budget = RetryBudgetTracker::new();
        budget.extra_streams_this_turn = MAX_EXTRA_STREAMS_PER_TURN;
        assert_eq!(
            budget.can_plugin_retry(&plugin, &directive),
            Err(RetryRefusalReason::TurnExtraStreamLimit)
        );
        let mut budget = RetryBudgetTracker::new();
        budget.gate_wall_ms_this_turn = MAX_GATE_WALL_MS_PER_TURN;
        assert_eq!(
            budget.can_plugin_retry(&plugin, &directive),
            Err(RetryRefusalReason::GateBudgetExhausted)
        );

        let overlay = RequestOverlayV15 {
            edits: Vec::new(),
            tools: None,
            drop_tool_messages: false,
        };
        let directive_with_overlay = RetryDirectiveV15 {
            reason: "retry".to_owned(),
            contexts: Vec::new(),
            parameters: Vec::new(),
            overlay: Some(overlay),
            fallback_on_error: RetryErrorFallbackV15::ReplayBuffered,
        };
        let budget = RetryBudgetTracker::new();
        let mut no_overlay_auth = plugin.clone();
        no_overlay_auth.overlay_authorized = false;
        assert_eq!(
            budget.can_plugin_retry(&no_overlay_auth, &directive_with_overlay),
            Err(RetryRefusalReason::OverlayNotAuthorized)
        );
        let mut overlay_disabled = plugin.clone();
        overlay_disabled.overlay_enabled = false;
        assert_eq!(
            budget.can_plugin_retry(&overlay_disabled, &directive_with_overlay),
            Err(RetryRefusalReason::OverlayDisabled)
        );
        let mut scope_mismatch = plugin.clone();
        scope_mismatch.request_scope_matches = false;
        assert_eq!(
            budget.can_plugin_retry(&scope_mismatch, &directive_with_overlay),
            Err(RetryRefusalReason::RequestScopeMismatch)
        );

        let mut budget = RetryBudgetTracker::new();
        budget.record_host_stream_call(false);
        budget.record_host_stream_call(true);
        assert_eq!(budget.total_streams_this_request, 2);
        assert_eq!(budget.extra_streams_this_turn, 1);
        budget.gate_wall_ms_this_request = 14_900;
        budget.gate_wall_ms_this_turn = 10_000;
        assert_eq!(budget.remaining_gate_budget_ms(), 100);
        budget.gate_wall_ms_this_turn = 29_950;
        assert_eq!(budget.remaining_gate_budget_ms(), 50);
        budget.non_gate_wall_ms_this_turn = MAX_NON_GATE_WALL_MS_PER_TURN + 10;
        assert_eq!(budget.remaining_non_gate_budget_ms(), 0);
    }

    #[test]
    fn replay_fallback_returns_answer_only_and_rejects_invalid_sources() {
        let now = Instant::now();
        let compat = providers::model_compat(
            "unknown",
            "unknown-model",
            Protocol::OpenAiCompletions,
        );
        let reasoning_compat = providers::model_compat(
            "deepseek",
            "deepseek-v4.1-flash",
            Protocol::OpenAiCompletions,
        );
        let mut buffer = AttemptGateBuffer::new();
        buffer.push(
            1,
            TextEvent::ThinkingDelta {
                block_id: "thinking".to_owned(),
                text: "plan".to_owned(),
            },
            now,
        );
        buffer.push(
            1,
            TextEvent::TextDelta {
                block_id: "answer".to_owned(),
                text: "hello ".to_owned(),
            },
            now,
        );
        buffer.push(
            1,
            TextEvent::TextDelta {
                block_id: "answer".to_owned(),
                text: "world".to_owned(),
            },
            now,
        );
        assert_eq!(
            select_replay_fallback(
                &buffer,
                RetryErrorFallbackV15::ReplayBuffered,
                false,
                &compat,
                false,
            ),
            Ok("hello world".to_owned())
        );
        assert_eq!(
            select_replay_fallback(
                &buffer,
                RetryErrorFallbackV15::Abort,
                false,
                &compat,
                false,
            ),
            Err(FallbackRejectReason::Aborted)
        );
        assert_eq!(
            select_replay_fallback(
                &buffer,
                RetryErrorFallbackV15::ReplayBuffered,
                true,
                &compat,
                false,
            ),
            Err(FallbackRejectReason::Aborted)
        );
        assert_eq!(
            select_replay_fallback(
                &buffer,
                RetryErrorFallbackV15::ReplayBuffered,
                false,
                &reasoning_compat,
                false,
            ),
            Err(FallbackRejectReason::ReasoningRequired)
        );
        assert_eq!(
            select_replay_fallback(
                &buffer,
                RetryErrorFallbackV15::ReplayBuffered,
                false,
                &reasoning_compat,
                true,
            ),
            Ok("hello world".to_owned())
        );

        let mut thinking_only = AttemptGateBuffer::new();
        thinking_only.push(
            1,
            TextEvent::ThinkingDelta {
                block_id: "thinking".to_owned(),
                text: "only thinking".to_owned(),
            },
            now,
        );
        assert_eq!(
            select_replay_fallback(
                &thinking_only,
                RetryErrorFallbackV15::ReplayBuffered,
                false,
                &compat,
                false,
            ),
            Err(FallbackRejectReason::EmptyAnswer)
        );

        let mut with_tool = buffer.clone();
        with_tool.push(
            1,
            TextEvent::ToolCallStarted {
                block_id: "tool".to_owned(),
                call_id: "call-1".to_owned(),
                name: "echo".to_owned(),
            },
            now,
        );
        assert_eq!(
            select_replay_fallback(
                &with_tool,
                RetryErrorFallbackV15::ReplayBuffered,
                false,
                &compat,
                false,
            ),
            Err(FallbackRejectReason::ContainsToolCall)
        );
    }
}
