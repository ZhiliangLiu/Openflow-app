use std::sync::Arc;
use std::time::Duration;

use futures::stream::StreamExt;
use serde_json::{Map, Value, json};

use crate::contracts::{
    AgentError, AgentEvent, ModelSelection, ToolCallView, ToolStatus, usage_to_value,
};
use crate::runtime::{RuntimeInner, SessionState, StreamingMessage, StreamingPart};

const RETRY_DELAYS_MS: [u64; 3] = [2_000, 4_000, 8_000];

#[derive(Default)]
pub(crate) struct Turn {
    blocks: Vec<TurnBlock>,
    pub(crate) calls: Vec<TurnCall>,
    usage: providers::TokenUsage,
    pub(crate) reason: Option<providers::FinishReason>,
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
        request: providers::TextRequest,
        cancel: &types::CancellationToken,
        turn_index: usize,
        task_id: &str,
    ) -> Result<Turn, AgentError> {
        let mut attempt = 0usize;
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
                    if attempt < RETRY_DELAYS_MS.len() && error.retryable() {
                        self.publish_retry(state, turn_index, task_id);
                        if !self
                            .retry_wait(state, attempt, provider_retry_after(&error), cancel)
                            .await
                        {
                            return Err(AgentError::Cancelled);
                        }
                        attempt += 1;
                        continue;
                    }
                    return Err(AgentError::from(error));
                }
            };
            match self
                .consume_turn(state, run_id, stream, task_id, cancel)
                .await
            {
                Ok(turn) => return Ok(turn),
                Err(AgentError::Provider(error)) => {
                    if attempt < RETRY_DELAYS_MS.len() && error.retryable() {
                        self.publish_retry(state, turn_index, task_id);
                        if !self
                            .retry_wait(state, attempt, provider_retry_after(&error), cancel)
                            .await
                        {
                            return Err(AgentError::Cancelled);
                        }
                        attempt += 1;
                        continue;
                    }
                    return Err(AgentError::Provider(error));
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn publish_retry(&self, state: &SessionState, turn_index: usize, task_id: &str) {
        logging::debug!(turn = turn_index, "agent request retry");
        state.streaming.lock().expect("agent streaming lock").take();
        state.publish(AgentEvent::Retry {
            block_prefix: format!("{turn_index}:"),
            reply_to: Some(task_id.to_owned()),
        });
    }

    async fn retry_wait(
        &self,
        state: &SessionState,
        attempt: usize,
        retry_after: Option<Duration>,
        cancel: &types::CancellationToken,
    ) -> bool {
        let delay = retry_after.unwrap_or_else(|| {
            Duration::from_millis(RETRY_DELAYS_MS[attempt.min(RETRY_DELAYS_MS.len() - 1)])
        });
        tokio::select! {
            _ = self.dependencies.clock.sleep(delay, cancel.clone()) => !cancel.is_cancelled(),
            _ = cancel.cancelled() => false,
            _ = state.queue_notify.notified() => !cancel.is_cancelled(),
        }
    }

    async fn consume_turn(
        &self,
        state: &Arc<SessionState>,
        run_id: &types::RunId,
        mut stream: crate::contracts::ModelEvents,
        task_id: &str,
        cancel: &types::CancellationToken,
    ) -> Result<Turn, AgentError> {
        let mut turn = Turn::default();
        while let Some(item) = stream.next().await {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let event = item.map_err(AgentError::from)?;
            match event {
                providers::TextEvent::TextDelta { block_id, text } => {
                    let position = ensure_block(&mut turn, &block_id, TurnBlockKind::Text, "");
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
                    );
                    state.publish(AgentEvent::Text {
                        block_id: block_id.clone(),
                        delta: Some(text),
                        content: None,
                        done: false,
                    });
                }
                providers::TextEvent::ThinkingDelta { block_id, text } => {
                    let position = ensure_block(&mut turn, &block_id, TurnBlockKind::Thinking, "");
                    if let Some(block) = turn.blocks.get_mut(position) {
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
                    );
                    state.publish(AgentEvent::Thinking {
                        block_id: block_id.clone(),
                        delta: Some(text),
                        content: None,
                        done: false,
                    });
                }
                providers::TextEvent::ReasoningReplay { block_id, data } => {
                    let position = ensure_block(&mut turn, &block_id, TurnBlockKind::Thinking, "");
                    if let Some(block) = turn.blocks.get_mut(position) {
                        block.replay = Some(data);
                    }
                }
                providers::TextEvent::ToolCallStarted {
                    block_id,
                    call_id,
                    name,
                } => {
                    ensure_call(&mut turn, &call_id, &name, Value::Null);
                    let position =
                        ensure_block(&mut turn, &block_id, TurnBlockKind::ToolCall, &name);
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
                    );
                    state.publish(AgentEvent::Tool {
                        block_id: block_id.clone(),
                        call: ToolCallView {
                            id: call_id.clone(),
                            name,
                            arguments: Value::Object(Default::default()),
                            status: ToolStatus::Running,
                            result: None,
                            question: None,
                        },
                    });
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
                    let position =
                        ensure_block(&mut turn, &block_id, TurnBlockKind::ToolCall, &name);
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
                    );
                    state.publish(AgentEvent::Tool {
                        block_id: block_id.clone(),
                        call: ToolCallView {
                            id: call_id.clone(),
                            name,
                            arguments,
                            status: ToolStatus::Running,
                            result: None,
                            question: None,
                        },
                    });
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
        Ok(turn)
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
    ) {
        let mut streaming = state.streaming.lock().expect("agent streaming lock");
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
        let position = message.parts.iter().position(|part| match part {
            StreamingPart::Text { id, .. } | StreamingPart::Thinking { id, .. } => id == block_id,
            StreamingPart::Tool { id, .. } => id == block_id,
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
    ) {
        let mut streaming = state.streaming.lock().expect("agent streaming lock");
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
        task_id: &str,
        timestamp: &str,
    ) -> Result<Option<String>, AgentError> {
        if turn.blocks.is_empty() {
            return Ok(None);
        }
        let mut content = Vec::new();
        for block in &turn.blocks {
            match block.kind {
                TurnBlockKind::Text => {
                    if !block.text.is_empty() {
                        content.push(json!({"type": "text", "text": block.text}));
                    }
                }
                TurnBlockKind::Thinking => {
                    let mut part = Map::new();
                    part.insert("type".to_owned(), Value::String("thinking".to_owned()));
                    part.insert("thinking".to_owned(), Value::String(block.text.clone()));
                    if let Some(replay) = &block.replay {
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
        let stop_reason = match &turn.reason {
            Some(providers::FinishReason::Stop) => "stop",
            Some(providers::FinishReason::ToolCalls) => "toolUse",
            Some(providers::FinishReason::Length) => "length",
            Some(providers::FinishReason::ContentFilter) => "error",
            Some(providers::FinishReason::Other(_)) => "error",
            Some(_) => "error",
            None => "stop",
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
        if turn.reason.is_none() {
            message.insert(
                "errorMessage".to_owned(),
                Value::String("模型请求失败".to_owned()),
            );
        }
        let timestamp = timestamp.to_owned();
        let entry_id = self
            .commit(state, |document| {
                let entry_id = document.append_message_map(message, &timestamp)?;
                if turn.usage.output > 0 {
                    document.append_timing(turn.usage.output, 0, &timestamp)?;
                }
                let _ = task_id;
                Ok(entry_id)
            })
            .await?;
        Ok(Some(entry_id))
    }
}

fn provider_retry_after(error: &providers::ProviderError) -> Option<Duration> {
    match error {
        providers::ProviderError::RateLimited {
            retry_after_seconds: Some(seconds),
        } => Some(Duration::from_secs(*seconds)),
        _ => None,
    }
}
