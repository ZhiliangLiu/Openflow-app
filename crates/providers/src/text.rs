use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use base64::Engine;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Map, Value, json};
use types::CancellationToken;

use crate::contracts::*;
use crate::text_config::{ModelCompat, model_compat};

const DEFAULT_MAX_REQUEST_BYTES: u64 = 32 * 1024 * 1024;
const DEFAULT_MAX_REQUEST_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ERROR_BYTES: usize = 16 * 1024;
const MAX_MODELS_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) async fn stream(
    client: &TextClient,
    request: TextRequest,
    cancel: CancellationToken,
) -> Result<BoxStream<'static, Result<TextEvent, ProviderError>>, ProviderError> {
    let model = client
        .config
        .model(&request.model)
        .cloned()
        .ok_or_else(|| ProviderError::unsupported("selected model is not configured"))?;
    validate_request(&client.config, &model, &request)?;
    let limits = model_limits(&client.config.id, &model);
    let reasoning = model_reasoning(&client.config.id, &model, client.config.protocol);
    let compat = model_compat(&client.config.id, &model.id, client.config.protocol);
    let body = build_body(
        &client.config,
        &model,
        &request,
        &limits,
        &reasoning,
        &compat,
    )?;
    let bytes = serde_json::to_vec(&body).map_err(|error| {
        ProviderError::invalid_config(format!("request serialization failed: {error}"))
    })?;
    let max_request_bytes = client
        .config
        .max_request_bytes
        .unwrap_or(DEFAULT_MAX_REQUEST_BYTES);
    if bytes.len() as u64 > max_request_bytes {
        return Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Request,
            limit: max_request_bytes,
            size: Some(bytes.len() as u64),
            image_index: None,
        });
    }
    let max_image_bytes = client
        .config
        .max_request_image_bytes
        .unwrap_or(DEFAULT_MAX_REQUEST_IMAGE_BYTES);
    let image_bytes = request_image_bytes(&request);
    if image_bytes > max_image_bytes {
        return Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Images,
            limit: max_image_bytes,
            size: Some(image_bytes),
            image_index: None,
        });
    }
    logging::debug!(
        provider_id = %client.config.id,
        model = %request.model,
        protocol = client.config.protocol.as_str(),
        "text request started"
    );
    let url = request_url(&client.config, Endpoint::Messages);
    let headers = build_headers(
        &client.config,
        client.secret_value(),
        matches!(
            client.config.protocol,
            Protocol::OpenAiCompletions | Protocol::OpenAiResponses
        ),
        compat.force_adaptive_thinking || reasoning.force_adaptive_thinking,
    )?;
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        response = client.http.post(url).headers(headers).json(&body).send() => {
            response.map_err(|error| ProviderError::Network { message: error.to_string() })?
        }
    };
    let status = response.status();
    if !status.is_success() {
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        let body = read_error_body(response).await;
        return Err(status_error(
            status.as_u16(),
            retry_after,
            body,
            client.secret_value(),
            max_request_bytes,
        ));
    }
    let secret = client.secret_value().to_owned();
    let provider_id = client.config.id.clone();
    let events = match client.config.protocol {
        Protocol::OpenAiCompletions => chat_stream(response, cancel, provider_id, secret),
        Protocol::OpenAiResponses => responses_stream(response, cancel, provider_id, secret),
        Protocol::AnthropicMessages => anthropic_stream(response, cancel, provider_id, secret),
    };
    Ok(events)
}

#[derive(Clone, Copy)]
enum Endpoint {
    Messages,
    Models,
}

fn request_url(config: &ProviderConfig, endpoint: Endpoint) -> String {
    let base = normalized_base_url(config);
    match (config.protocol, endpoint) {
        (Protocol::AnthropicMessages, Endpoint::Messages) => format!("{base}/v1/messages"),
        (Protocol::AnthropicMessages, Endpoint::Models) => format!("{base}/v1/models"),
        (Protocol::OpenAiCompletions, Endpoint::Messages) => {
            format!("{base}/chat/completions")
        }
        (Protocol::OpenAiCompletions, Endpoint::Models) => format!("{base}/models"),
        (Protocol::OpenAiResponses, Endpoint::Messages) => format!("{base}/responses"),
        (Protocol::OpenAiResponses, Endpoint::Models) => format!("{base}/models"),
    }
}

fn normalized_base_url(config: &ProviderConfig) -> String {
    let mut url = config.api_url.clone();
    let mut path = url.path().trim_end_matches('/').to_owned();
    if path.is_empty() {
        path.push('/');
    }
    if config.protocol == Protocol::AnthropicMessages {
        if path.ends_with("/v1") {
            path.truncate(path.len() - 3);
        }
    } else if path == "/" {
        path.push_str("v1");
    }
    if path.is_empty() {
        path.push('/');
    }
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    url.as_str().trim_end_matches('/').to_owned()
}

fn build_headers(
    config: &ProviderConfig,
    secret: &str,
    _openai: bool,
    adaptive: bool,
) -> Result<reqwest::header::HeaderMap, ProviderError> {
    let mut headers = reqwest::header::HeaderMap::new();
    match config.protocol {
        Protocol::AnthropicMessages => {
            headers.insert(
                reqwest::header::HeaderName::from_static("x-api-key"),
                reqwest::header::HeaderValue::from_str(secret).map_err(|_| {
                    ProviderError::invalid_config("provider key contains invalid header characters")
                })?,
            );
            let version = if adaptive { "2026-10-21" } else { "2023-06-01" };
            headers.insert(
                reqwest::header::HeaderName::from_static("anthropic-version"),
                reqwest::header::HeaderValue::from_static(version),
            );
        }
        Protocol::OpenAiCompletions | Protocol::OpenAiResponses => {
            if !secret.is_empty() {
                headers.insert(
                    reqwest::header::AUTHORIZATION,
                    reqwest::header::HeaderValue::from_str(&format!("Bearer {secret}")).map_err(
                        |_| {
                            ProviderError::invalid_config(
                                "provider key contains invalid header characters",
                            )
                        },
                    )?,
                );
            }
        }
    }
    headers.insert(
        reqwest::header::CONTENT_TYPE,
        reqwest::header::HeaderValue::from_static("application/json"),
    );
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("text/event-stream"),
    );
    for (name, value) in &config.headers {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProviderError::invalid_config("invalid header name"))?;
        let value = reqwest::header::HeaderValue::from_str(value)
            .map_err(|_| ProviderError::invalid_config("invalid header value"))?;
        headers.insert(name, value);
    }
    Ok(headers)
}

fn validate_request(
    config: &ProviderConfig,
    model: &ModelConfig,
    request: &TextRequest,
) -> Result<(), ProviderError> {
    let reasoning = model_reasoning(&config.id, model, config.protocol);
    if request.thinking != ThinkingLevel::Off && !reasoning.levels.contains(&request.thinking) {
        return Err(ProviderError::unsupported(
            "selected model does not support the requested thinking level",
        ));
    }
    for tool in &request.tools {
        if tool.name.trim().is_empty() {
            return Err(ProviderError::invalid_config("tool name is empty"));
        }
        if !tool.parameters.is_object() {
            return Err(ProviderError::invalid_config(
                "tool parameters must be a JSON object",
            ));
        }
    }
    for message in &request.messages {
        for block in &message.blocks {
            match block {
                MessageBlock::ToolCall { id, name, .. } => {
                    if id.trim().is_empty() || name.trim().is_empty() {
                        return Err(ProviderError::invalid_config(
                            "tool call id and name must be non-empty",
                        ));
                    }
                }
                MessageBlock::ToolResult { id, .. } => {
                    if id.trim().is_empty() {
                        return Err(ProviderError::invalid_config(
                            "tool result id must be non-empty",
                        ));
                    }
                }
                MessageBlock::Image { input } => {
                    if input.kind() != Some(MediaType::Image) {
                        return Err(ProviderError::invalid_config(
                            "text request images must use an image media type",
                        ));
                    }
                }
                MessageBlock::Text(_)
                | MessageBlock::Thinking { .. }
                | MessageBlock::Video { .. }
                | MessageBlock::Document { .. } => {}
            }
        }
    }
    Ok(())
}

fn build_body(
    config: &ProviderConfig,
    model: &ModelConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
) -> Result<Value, ProviderError> {
    match config.protocol {
        Protocol::OpenAiCompletions => {
            build_chat_body(config, model, request, limits, reasoning, compat)
        }
        Protocol::OpenAiResponses => {
            build_responses_body(config, model, request, limits, reasoning, compat)
        }
        Protocol::AnthropicMessages => {
            build_anthropic_body(config, model, request, limits, reasoning, compat)
        }
    }
}

fn max_output_tokens(request: &TextRequest, limits: &ModelLimits) -> u64 {
    request
        .max_output_tokens
        .unwrap_or(limits.max_output_tokens)
        .min(limits.max_output_tokens)
        .max(1)
}

fn build_chat_body(
    config: &ProviderConfig,
    model: &ModelConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
) -> Result<Value, ProviderError> {
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert(
        "messages".to_owned(),
        Value::Array(chat_messages(config, request, compat)?),
    );
    body.insert("stream".to_owned(), Value::Bool(true));
    if compat.supports_usage_in_streaming {
        body.insert(
            "stream_options".to_owned(),
            json!({ "include_usage": true }),
        );
    }
    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(
                request
                    .tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "type": "function",
                            "function": {
                                "name": tool.name,
                                "description": tool.description,
                                "parameters": tool.parameters,
                            }
                        })
                    })
                    .collect(),
            ),
        );
    }
    body.insert(
        compat.max_tokens_field.clone(),
        Value::from(max_output_tokens(request, limits)),
    );
    apply_chat_thinking(&mut body, config, model, request, reasoning, compat);
    Ok(Value::Object(body))
}

fn chat_messages(
    config: &ProviderConfig,
    request: &TextRequest,
    compat: &ModelCompat,
) -> Result<Vec<Value>, ProviderError> {
    let mut messages = Vec::new();
    if let Some(system) = request.system.as_ref().filter(|system| !system.is_empty()) {
        messages.push(json!({ "role": "system", "content": system }));
    }
    for message in &request.messages {
        match message.role {
            MessageRole::User => {
                messages.push(json!({
                    "role": "user",
                    "content": chat_content(&message.blocks, config)?,
                }));
            }
            MessageRole::Assistant => {
                let mut text = Vec::new();
                let mut thinking = Vec::new();
                let mut tool_calls = Vec::new();
                for block in &message.blocks {
                    match block {
                        MessageBlock::Text(value) => text.push(value.clone()),
                        MessageBlock::Thinking { text: value, .. } => thinking.push(value.clone()),
                        MessageBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => tool_calls.push(json!({
                            "id": id,
                            "type": "function",
                            "function": {
                                "name": name,
                                "arguments": serde_json::to_string(arguments).map_err(|error| {
                                    ProviderError::invalid_config(format!(
                                        "tool arguments are invalid: {error}"
                                    ))
                                })?,
                            }
                        })),
                        MessageBlock::Image { .. }
                        | MessageBlock::ToolResult { .. }
                        | MessageBlock::Video { .. }
                        | MessageBlock::Document { .. } => {}
                    }
                }
                let content = if text.is_empty() {
                    Value::Null
                } else {
                    Value::String(text.join(""))
                };
                let mut value = Map::new();
                value.insert("role".to_owned(), Value::String("assistant".to_owned()));
                value.insert("content".to_owned(), content);
                if !tool_calls.is_empty() {
                    value.insert("tool_calls".to_owned(), Value::Array(tool_calls));
                }
                if compat.requires_reasoning_content_on_assistant_messages && !thinking.is_empty() {
                    value.insert(
                        "reasoning_content".to_owned(),
                        Value::String(thinking.join("")),
                    );
                }
                messages.push(Value::Object(value));
            }
            MessageRole::Tool => {
                for block in &message.blocks {
                    if let MessageBlock::ToolResult {
                        id, text, images, ..
                    } = block
                    {
                        messages.push(json!({
                            "role": "tool",
                            "tool_call_id": id,
                            "content": text,
                        }));
                        if !images.is_empty() {
                            messages.push(json!({
                                "role": "user",
                                "content": chat_image_content(images, config)?,
                            }));
                        }
                    }
                }
            }
        }
    }
    Ok(messages)
}

fn chat_content(blocks: &[MessageBlock], config: &ProviderConfig) -> Result<Value, ProviderError> {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            MessageBlock::Text(text) => parts.push(json!({ "type": "text", "text": text })),
            MessageBlock::Image { input } => parts.push(json!({
                "type": "image_url",
                "image_url": { "url": media_data_url(input, config)? }
            })),
            MessageBlock::Thinking { .. }
            | MessageBlock::ToolCall { .. }
            | MessageBlock::ToolResult { .. }
            | MessageBlock::Video { .. }
            | MessageBlock::Document { .. } => {}
        }
    }
    if parts.len() == 1
        && let Some(text) = parts[0].get("text").and_then(Value::as_str)
    {
        return Ok(Value::String(text.to_owned()));
    }
    Ok(Value::Array(parts))
}

fn chat_image_content(
    images: &[MediaInput],
    config: &ProviderConfig,
) -> Result<Value, ProviderError> {
    let mut parts = Vec::new();
    for image in images {
        parts.push(json!({
            "type": "image_url",
            "image_url": { "url": media_data_url(image, config)? }
        }));
    }
    Ok(Value::Array(parts))
}

fn apply_chat_thinking(
    body: &mut Map<String, Value>,
    config: &ProviderConfig,
    _model: &ModelConfig,
    request: &TextRequest,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
) {
    let wire = reasoning.wire_values.get(&request.thinking).cloned();
    let format = compat.thinking_format.as_deref();
    if request.thinking == ThinkingLevel::Off {
        match format {
            Some("deepseek") if reasoning.levels.contains(&ThinkingLevel::Off) => {
                body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
            }
            Some("openrouter") if reasoning.levels.contains(&ThinkingLevel::Off) => {
                let value = reasoning
                    .wire_values
                    .get(&ThinkingLevel::Off)
                    .cloned()
                    .unwrap_or_else(|| "none".to_owned());
                body.insert("reasoning".to_owned(), json!({ "effort": value }));
            }
            _ => {
                if compat.supports_reasoning_effort
                    && let Some(value) = reasoning.wire_values.get(&ThinkingLevel::Off)
                {
                    body.insert("reasoning_effort".to_owned(), Value::String(value.clone()));
                }
            }
        }
        return;
    }
    let Some(wire) = wire else {
        return;
    };
    match format {
        Some("deepseek") => {
            body.insert("thinking".to_owned(), json!({ "type": "enabled" }));
            if compat.supports_reasoning_effort {
                body.insert("reasoning_effort".to_owned(), Value::String(wire));
            }
        }
        Some("zai") => {
            body.insert(
                "thinking".to_owned(),
                json!({ "type": "enabled", "clear_thinking": false }),
            );
            if compat.supports_reasoning_effort {
                body.insert("reasoning_effort".to_owned(), Value::String(wire));
            }
        }
        Some("qwen") => {
            body.insert("enable_thinking".to_owned(), Value::Bool(true));
            if compat.supports_reasoning_effort {
                body.insert("reasoning_effort".to_owned(), Value::String(wire));
            }
        }
        Some("openrouter") => {
            body.insert("reasoning".to_owned(), json!({ "effort": wire }));
        }
        Some("together") => {
            body.insert("reasoning".to_owned(), json!({ "enabled": true }));
            if compat.supports_reasoning_effort {
                body.insert("reasoning_effort".to_owned(), Value::String(wire));
            }
        }
        Some("string-thinking") => {
            body.insert("thinking".to_owned(), Value::String(wire));
        }
        Some("openai") | None => {
            if compat.supports_reasoning_effort {
                body.insert("reasoning_effort".to_owned(), Value::String(wire));
            }
        }
        Some(_) => {
            if compat.supports_reasoning_effort {
                body.insert("reasoning_effort".to_owned(), Value::String(wire));
            }
        }
    }
    let _ = config;
}

fn build_responses_body(
    config: &ProviderConfig,
    model: &ModelConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
) -> Result<Value, ProviderError> {
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert(
        "input".to_owned(),
        Value::Array(responses_input(config, request)?),
    );
    if let Some(system) = request.system.as_ref().filter(|system| !system.is_empty()) {
        body.insert("instructions".to_owned(), Value::String(system.clone()));
    }
    body.insert("stream".to_owned(), Value::Bool(true));
    body.insert("store".to_owned(), Value::Bool(false));
    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(
                request
                    .tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "type": "function",
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                        })
                    })
                    .collect(),
            ),
        );
    }
    body.insert(
        "max_output_tokens".to_owned(),
        Value::from(max_output_tokens(request, limits)),
    );
    if request.thinking != ThinkingLevel::Off {
        if let Some(wire) = reasoning.wire_values.get(&request.thinking) {
            body.insert("reasoning".to_owned(), json!({ "effort": wire }));
            body.insert("include".to_owned(), json!(["reasoning.encrypted_content"]));
        }
    } else if let Some(wire) = reasoning.wire_values.get(&ThinkingLevel::Off)
        && compat.supports_reasoning_effort
    {
        body.insert("reasoning".to_owned(), json!({ "effort": wire }));
    }
    let _ = model;
    Ok(Value::Object(body))
}

fn responses_input(
    config: &ProviderConfig,
    request: &TextRequest,
) -> Result<Vec<Value>, ProviderError> {
    let mut input = Vec::new();
    for message in &request.messages {
        match message.role {
            MessageRole::User => {
                input.push(json!({
                    "role": "user",
                    "content": responses_content(&message.blocks, config, false)?,
                }));
            }
            MessageRole::Assistant => {
                let mut content = Vec::new();
                for block in &message.blocks {
                    match block {
                        MessageBlock::Text(text) => {
                            content.push(json!({ "type": "output_text", "text": text }));
                        }
                        MessageBlock::Image { input } => {
                            content.push(responses_image(input, config)?);
                        }
                        MessageBlock::Thinking { replay, .. } => {
                            if let Some(replay) = replay
                                && replay.provider_id == config.id
                                && replay.protocol == config.protocol
                                && replay.data.is_object()
                            {
                                input.push(replay.data.clone());
                            }
                        }
                        MessageBlock::ToolCall {
                            id,
                            name,
                            arguments,
                        } => {
                            input.push(json!({
                                "type": "function_call",
                                "call_id": id,
                                "name": name,
                                "arguments": serde_json::to_string(arguments).map_err(|error| {
                                    ProviderError::invalid_config(format!(
                                        "tool arguments are invalid: {error}"
                                    ))
                                })?,
                            }));
                        }
                        MessageBlock::ToolResult { .. }
                        | MessageBlock::Video { .. }
                        | MessageBlock::Document { .. } => {}
                    }
                }
                if !content.is_empty() {
                    input.push(json!({ "role": "assistant", "content": content }));
                }
            }
            MessageRole::Tool => {
                for block in &message.blocks {
                    if let MessageBlock::ToolResult {
                        id,
                        text,
                        images,
                        failed,
                    } = block
                    {
                        let output = if images.is_empty() {
                            if *failed {
                                Value::String(format!("Error: {text}"))
                            } else {
                                Value::String(text.clone())
                            }
                        } else {
                            let mut parts = vec![json!({
                                "type": "input_text",
                                "text": if *failed { format!("Error: {text}") } else { text.clone() },
                            })];
                            for image in images {
                                parts.push(responses_image(image, config)?);
                            }
                            Value::Array(parts)
                        };
                        input.push(json!({
                            "type": "function_call_output",
                            "call_id": id,
                            "output": output,
                        }));
                    }
                }
            }
        }
    }
    Ok(input)
}

fn responses_content(
    blocks: &[MessageBlock],
    config: &ProviderConfig,
    assistant: bool,
) -> Result<Value, ProviderError> {
    let text_type = if assistant {
        "output_text"
    } else {
        "input_text"
    };
    let mut content = Vec::new();
    for block in blocks {
        match block {
            MessageBlock::Text(text) => content.push(json!({ "type": text_type, "text": text })),
            MessageBlock::Image { input } => content.push(responses_image(input, config)?),
            MessageBlock::Thinking { .. }
            | MessageBlock::ToolCall { .. }
            | MessageBlock::ToolResult { .. }
            | MessageBlock::Video { .. }
            | MessageBlock::Document { .. } => {}
        }
    }
    Ok(Value::Array(content))
}

fn responses_image(input: &MediaInput, config: &ProviderConfig) -> Result<Value, ProviderError> {
    Ok(json!({
        "type": "input_image",
        "image_url": media_data_url(input, config)?,
    }))
}

fn build_anthropic_body(
    config: &ProviderConfig,
    _model: &ModelConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    _compat: &ModelCompat,
) -> Result<Value, ProviderError> {
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    if let Some(system) = request.system.as_ref().filter(|system| !system.is_empty()) {
        body.insert("system".to_owned(), Value::String(system.clone()));
    }
    body.insert(
        "messages".to_owned(),
        Value::Array(anthropic_messages(config, request)?),
    );
    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(
                request
                    .tools
                    .iter()
                    .map(|tool| {
                        json!({
                            "name": tool.name,
                            "description": tool.description,
                            "input_schema": tool.parameters,
                        })
                    })
                    .collect(),
            ),
        );
    }
    let max_tokens = max_output_tokens(request, limits);
    body.insert("max_tokens".to_owned(), Value::from(max_tokens));
    body.insert("stream".to_owned(), Value::Bool(true));
    if request.thinking != ThinkingLevel::Off {
        if let Some(wire) = reasoning.wire_values.get(&request.thinking) {
            if reasoning.force_adaptive_thinking {
                body.insert("thinking".to_owned(), json!({ "type": "adaptive" }));
                body.insert("output_config".to_owned(), json!({ "effort": wire }));
            } else {
                let budget = thinking_budget(request.thinking, max_tokens);
                body.insert(
                    "thinking".to_owned(),
                    json!({ "type": "enabled", "budget_tokens": budget }),
                );
            }
        }
    } else if reasoning.levels.contains(&ThinkingLevel::Off)
        && reasoning
            .wire_values
            .get(&ThinkingLevel::Off)
            .is_some_and(|value| !value.is_empty())
    {
        body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
    }
    Ok(Value::Object(body))
}

fn thinking_budget(level: ThinkingLevel, max_tokens: u64) -> u64 {
    let requested = match level {
        ThinkingLevel::Minimal => 1024,
        ThinkingLevel::Low => 2048,
        ThinkingLevel::Medium => 4096,
        ThinkingLevel::High => 8192,
        ThinkingLevel::Xhigh => 16_384,
        ThinkingLevel::Max => 32_000,
        ThinkingLevel::Off => 0,
    };
    requested.min(max_tokens.saturating_sub(1)).max(1)
}

fn anthropic_messages(
    config: &ProviderConfig,
    request: &TextRequest,
) -> Result<Vec<Value>, ProviderError> {
    let mut messages = Vec::new();
    for message in &request.messages {
        match message.role {
            MessageRole::User => messages.push(json!({
                "role": "user",
                "content": anthropic_content(config, &message.blocks, false)?,
            })),
            MessageRole::Assistant => messages.push(json!({
                "role": "assistant",
                "content": anthropic_content(config, &message.blocks, true)?,
            })),
            MessageRole::Tool => {
                let mut content = Vec::new();
                for block in &message.blocks {
                    if let MessageBlock::ToolResult {
                        id,
                        text,
                        images,
                        failed,
                    } = block
                    {
                        let mut parts = vec![json!({ "type": "text", "text": text })];
                        for image in images {
                            parts.push(anthropic_image(image, config)?);
                        }
                        content.push(json!({
                            "type": "tool_result",
                            "tool_use_id": id,
                            "content": parts,
                            "is_error": failed,
                        }));
                    }
                }
                if !content.is_empty() {
                    messages.push(json!({ "role": "user", "content": content }));
                }
            }
        }
    }
    Ok(messages)
}

fn anthropic_content(
    config: &ProviderConfig,
    blocks: &[MessageBlock],
    assistant: bool,
) -> Result<Vec<Value>, ProviderError> {
    let mut content = Vec::new();
    for block in blocks {
        match block {
            MessageBlock::Text(text) => content.push(json!({ "type": "text", "text": text })),
            MessageBlock::Image { input } => content.push(anthropic_image(input, config)?),
            MessageBlock::Thinking { text, replay } => {
                if assistant
                    && let Some(replay) = replay
                    && replay.provider_id == config.id
                    && replay.protocol == config.protocol
                {
                    let signature = replay
                        .data
                        .get("signature")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !signature.is_empty() {
                        content.push(json!({
                            "type": "thinking",
                            "thinking": text,
                            "signature": signature,
                        }));
                    }
                }
            }
            MessageBlock::ToolCall {
                id,
                name,
                arguments,
            } => {
                if assistant {
                    content.push(json!({
                        "type": "tool_use",
                        "id": id,
                        "name": name,
                        "input": arguments,
                    }));
                }
            }
            MessageBlock::ToolResult { .. }
            | MessageBlock::Video { .. }
            | MessageBlock::Document { .. } => {}
        }
    }
    Ok(content)
}

fn anthropic_image(input: &MediaInput, config: &ProviderConfig) -> Result<Value, ProviderError> {
    match &input.source {
        MediaInputSource::Url(url) => Ok(json!({
            "type": "image",
            "source": { "type": "url", "url": url },
        })),
        MediaInputSource::Base64(_) | MediaInputSource::Bytes(_) => {
            let (media_type, data) = media_base64(input, config)?;
            Ok(json!({
                "type": "image",
                "source": { "type": "base64", "media_type": media_type, "data": data },
            }))
        }
    }
}

fn media_data_url(input: &MediaInput, config: &ProviderConfig) -> Result<String, ProviderError> {
    match &input.source {
        MediaInputSource::Url(url) => Ok(url.as_str().to_owned()),
        MediaInputSource::Base64(_) | MediaInputSource::Bytes(_) => {
            let (media_type, data) = media_base64(input, config)?;
            Ok(format!("data:{media_type};base64,{data}"))
        }
    }
}

fn media_base64(
    input: &MediaInput,
    _config: &ProviderConfig,
) -> Result<(String, String), ProviderError> {
    let media_type = input
        .mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if media_type.is_empty() {
        return Err(ProviderError::invalid_config(
            "media input mime type is empty",
        ));
    }
    let data = match &input.source {
        MediaInputSource::Base64(data) => {
            let data = data.split_once(',').map(|(_, data)| data).unwrap_or(data);
            data.to_owned()
        }
        MediaInputSource::Bytes(bytes) => base64::engine::general_purpose::STANDARD.encode(bytes),
        MediaInputSource::Url(_) => {
            return Err(ProviderError::invalid_config(
                "media input is not inline data",
            ));
        }
    };
    Ok((media_type, data))
}

fn request_image_bytes(request: &TextRequest) -> u64 {
    let mut total = 0u64;
    for message in &request.messages {
        for block in &message.blocks {
            match block {
                MessageBlock::Image { input } => total += image_bytes(input),
                MessageBlock::ToolResult { images, .. } => {
                    total += images.iter().map(image_bytes).sum::<u64>();
                }
                MessageBlock::Text(_)
                | MessageBlock::Thinking { .. }
                | MessageBlock::ToolCall { .. }
                | MessageBlock::Video { .. }
                | MessageBlock::Document { .. } => {}
            }
        }
    }
    total
}

fn image_bytes(input: &MediaInput) -> u64 {
    match &input.source {
        MediaInputSource::Url(_) => 0,
        MediaInputSource::Base64(data) => {
            let data = data.split_once(',').map(|(_, data)| data).unwrap_or(data);
            data.len() as u64
        }
        MediaInputSource::Bytes(bytes) => (bytes.len() as u64).div_ceil(3) * 4,
    }
}

fn chat_stream(
    response: reqwest::Response,
    cancel: CancellationToken,
    provider_id: String,
    secret: String,
) -> BoxStream<'static, Result<TextEvent, ProviderError>> {
    Box::pin(async_stream::try_stream! {
        let mut events = response.bytes_stream().eventsource();
        let mut state = ChatState::default();
        while let Some(next) = next_event(&mut events, &cancel, &secret).await? {
            if next.data.trim() == "[DONE]" {
                break;
            }
            let data: Value = parse_event(&next.data, &secret)?;
            if let Some(error) = data.get("error") {
                Err(provider_error_from_value(error, 200, &secret))?;
            }
            let Some(choice) = data.get("choices").and_then(Value::as_array).and_then(|choices| choices.first()) else {
                if let Some(usage) = data.get("usage") {
                    state.usage = chat_usage(usage);
                }
                continue;
            };
            if let Some(usage) = data.get("usage") {
                state.usage = chat_usage(usage);
            }
            if let Some(delta) = choice.get("delta") {
                if let Some(text) = delta.get("content").and_then(Value::as_str)
                    && !text.is_empty() {
                        yield TextEvent::TextDelta { block_id: "text".to_owned(), text: text.to_owned() };
                    }
                if let Some(text) = delta.get("reasoning_content").and_then(Value::as_str)
                    .or_else(|| delta.get("reasoning").and_then(Value::as_str))
                    && !text.is_empty() {
                        yield TextEvent::ThinkingDelta { block_id: "thinking".to_owned(), text: text.to_owned() };
                    }
                if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for call in tool_calls {
                        let index = call.get("index").and_then(Value::as_u64).unwrap_or(0);
                        let entry = state.tools.entry(index).or_default();
                        if let Some(id) = call.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) {
                            entry.call_id = id.to_owned();
                        }
                        if let Some(name) = call.get("function").and_then(|function| function.get("name")).and_then(Value::as_str).filter(|name| !name.is_empty()) {
                            entry.name = name.to_owned();
                        }
                        if !entry.started && !entry.call_id.is_empty() && !entry.name.is_empty() {
                            entry.started = true;
                            yield TextEvent::ToolCallStarted {
                                block_id: entry.call_id.clone(),
                                call_id: entry.call_id.clone(),
                                name: entry.name.clone(),
                            };
                        }
                        if let Some(arguments) = call.get("function").and_then(|function| function.get("arguments")).and_then(Value::as_str) {
                            entry.arguments.push_str(arguments);
                        }
                        if entry.started && entry.arguments.len() > entry.emitted_arguments {
                            let delta = entry.arguments[entry.emitted_arguments..].to_owned();
                            entry.emitted_arguments = entry.arguments.len();
                            yield TextEvent::ToolCallArguments {
                                block_id: entry.call_id.clone(),
                                delta,
                            };
                        }
                    }
                }
            }
            if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                state.finish = Some(finish_reason(reason));
            }
        }
        if state.finish.is_none() {
            Err(ProviderError::bad_response("stream ended before a finish reason"))?;
        }
        for (_, tool) in state.tools {
            if !tool.started {
                Err(ProviderError::bad_response("tool call did not include an id and name"))?;
            }
            let arguments = parse_tool_arguments(&tool.arguments, &secret)?;
            yield TextEvent::ToolCallFinished {
                block_id: tool.call_id.clone(),
                call_id: tool.call_id,
                arguments,
            };
        }
        logging::debug!(provider_id = %provider_id, "text stream finished");
        yield TextEvent::Usage(state.usage);
        yield TextEvent::Finished { reason: state.finish.unwrap_or(FinishReason::Stop) };
    })
}

#[derive(Default)]
struct ChatState {
    tools: BTreeMap<u64, ChatTool>,
    usage: TokenUsage,
    finish: Option<FinishReason>,
}

#[derive(Default)]
struct ChatTool {
    call_id: String,
    name: String,
    arguments: String,
    started: bool,
    emitted_arguments: usize,
}

fn responses_stream(
    response: reqwest::Response,
    cancel: CancellationToken,
    provider_id: String,
    secret: String,
) -> BoxStream<'static, Result<TextEvent, ProviderError>> {
    Box::pin(async_stream::try_stream! {
        let mut events = response.bytes_stream().eventsource();
        let mut state = ResponsesState::default();
        let mut completed = false;
        while let Some(next) = next_event(&mut events, &cancel, &secret).await? {
            if next.data.trim().is_empty() {
                continue;
            }
            let data: Value = parse_event(&next.data, &secret)?;
            let event = next.event.as_str();
            match event {
                "error" => {
                    Err(provider_error_from_value(&data, 200, &secret))?;
                }
                "response.output_item.added" => {
                    if let Some(item) = data.get("item")
                        && item.get("type").and_then(Value::as_str) == Some("function_call") {
                            let block_id = item.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
                            let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("").to_owned();
                            let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
                            if block_id.is_empty() || call_id.is_empty() || name.is_empty() {
                                Err(ProviderError::bad_response("function call item is missing identifiers"))?;
                            }
                            state.saw_tool_calls = true;
                            state.tools.insert(block_id.clone(), ResponsesTool {
                                call_id: call_id.clone(),
                                arguments: String::new(),
                            });
                            yield TextEvent::ToolCallStarted { block_id, call_id, name };
                        }
                }
                "response.output_text.delta" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("text").to_owned();
                    if let Some(delta) = data.get("delta").and_then(Value::as_str)
                        && !delta.is_empty() {
                            yield TextEvent::TextDelta { block_id, text: delta.to_owned() };
                        }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("thinking").to_owned();
                    if let Some(delta) = data.get("delta").and_then(Value::as_str)
                        && !delta.is_empty() {
                            yield TextEvent::ThinkingDelta { block_id, text: delta.to_owned() };
                        }
                }
                "response.function_call_arguments.delta" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("").to_owned();
                    if let Some(delta) = data.get("delta").and_then(Value::as_str) {
                        if let Some(tool) = state.tools.get_mut(&block_id) {
                            tool.arguments.push_str(delta);
                        }
                        if !delta.is_empty() {
                            yield TextEvent::ToolCallArguments { block_id, delta: delta.to_owned() };
                        }
                    }
                }
                "response.function_call_arguments.done" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("").to_owned();
                    if let Some(arguments) = data.get("arguments").and_then(Value::as_str)
                        && let Some(tool) = state.tools.get_mut(&block_id) {
                            if !tool.arguments.is_empty() && tool.arguments != arguments {
                                Err(ProviderError::bad_response("function call arguments changed while streaming"))?;
                            }
                            tool.arguments = arguments.to_owned();
                        }
                }
                "response.output_item.done" => {
                    if let Some(item) = data.get("item")
                        && item.get("type").and_then(Value::as_str) == Some("reasoning")
                        && item.get("encrypted_content").and_then(Value::as_str).is_some()
                    {
                        let block_id = item.get("id").and_then(Value::as_str).unwrap_or("reasoning").to_owned();
                        yield TextEvent::ReasoningReplay {
                            block_id,
                            data: ReasoningReplay::new(&provider_id, Protocol::OpenAiResponses, item.clone()),
                        };
                    }
                    if let Some(item) = data.get("item")
                        && item.get("type").and_then(Value::as_str) == Some("function_call") {
                            let block_id = item.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
                            let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or("").to_owned();
                            let arguments = item.get("arguments").and_then(Value::as_str).unwrap_or("");
                            let Some(tool) = state.tools.remove(&block_id) else {
                                Err(ProviderError::bad_response("function call finished before it started"))?;
                                continue;
                            };
                            if tool.call_id != call_id {
                                Err(ProviderError::bad_response("function call id changed while streaming"))?;
                                continue;
                            }
                            let full_arguments = if arguments.is_empty() {
                                tool.arguments.as_str()
                            } else {
                                arguments
                            };
                            if !tool.arguments.is_empty()
                                && !tool.arguments.eq(full_arguments)
                                && serde_json::from_str::<Value>(&tool.arguments).ok()
                                    != serde_json::from_str::<Value>(full_arguments).ok()
                            {
                                Err(ProviderError::bad_response(
                                    "function call arguments changed while streaming",
                                ))?;
                            }
                            let arguments = parse_tool_arguments(full_arguments, &secret)?;
                            yield TextEvent::ToolCallFinished { block_id, call_id, arguments };
                        }
                }
                "response.completed" | "response.incomplete" => {
                    let response = data.get("response").unwrap_or(&data);
                    state.usage = responses_usage(response);
                    state.finish = responses_finish(response, state.saw_tool_calls);
                    completed = true;
                    break;
                }
                "response.failed" => {
                    let response = data.get("response").unwrap_or(&data);
                    let message = response.get("error").and_then(|error| error.get("message")).and_then(Value::as_str).unwrap_or("response failed");
                    Err(ProviderError::bad_response(crate::redact::sanitize(message, &secret)))?;
                }
                _ => {}
            }
        }
        if !completed {
            Err(ProviderError::bad_response("stream ended before the response completed"))?;
        }
        if !state.tools.is_empty() {
            Err(ProviderError::bad_response("stream completed with unfinished tool calls"))?;
        }
        logging::debug!(provider_id = %provider_id, "text stream finished");
        logging::debug!(provider_id = %provider_id, "text stream finished");
        yield TextEvent::Usage(state.usage);
        yield TextEvent::Finished { reason: state.finish.unwrap_or(FinishReason::Stop) };
    })
}

#[derive(Default)]
struct ResponsesState {
    tools: BTreeMap<String, ResponsesTool>,
    usage: TokenUsage,
    finish: Option<FinishReason>,
    saw_tool_calls: bool,
}

struct ResponsesTool {
    call_id: String,
    arguments: String,
}

fn anthropic_stream(
    response: reqwest::Response,
    cancel: CancellationToken,
    provider_id: String,
    secret: String,
) -> BoxStream<'static, Result<TextEvent, ProviderError>> {
    Box::pin(async_stream::try_stream! {
        let mut events = response.bytes_stream().eventsource();
        let mut state = AnthropicState::default();
        let mut stopped = false;
        while let Some(next) = next_event(&mut events, &cancel, &secret).await? {
            if next.data.trim().is_empty() {
                continue;
            }
            let data: Value = parse_event(&next.data, &secret)?;
            let event = next.event.as_str();
            match event {
                "error" => {
                    Err(anthropic_error(&data, &secret))?;
                }
                "message_start" => {
                    if let Some(message) = data.get("message") {
                        state.usage = anthropic_usage(message.get("usage"), state.usage);
                    }
                }
                "content_block_start" => {
                    let index = data.get("index").and_then(Value::as_u64).unwrap_or(0);
                    let block = data.get("content_block").cloned().unwrap_or(Value::Null);
                    let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
                    match block_type {
                        "text" => {
                            state.blocks.insert(index, AnthropicBlock::Text { id: format!("text-{index}") });
                        }
                        "thinking" => {
                            state.blocks.insert(index, AnthropicBlock::Thinking {
                                id: format!("thinking-{index}"),
                                text: String::new(),
                                signature: String::new(),
                            });
                        }
                        "tool_use" => {
                            let id = block.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
                            if id.is_empty() || name.is_empty() {
                                Err(ProviderError::bad_response("tool use block is missing identifiers"))?;
                            }
                            state.blocks.insert(index, AnthropicBlock::Tool {
                                id: id.clone(),
                                arguments: String::new(),
                            });
                            yield TextEvent::ToolCallStarted { block_id: id.clone(), call_id: id, name };
                        }
                        _ => {}
                    }
                }
                "content_block_delta" => {
                    let index = data.get("index").and_then(Value::as_u64).unwrap_or(0);
                    let delta = data.get("delta").cloned().unwrap_or(Value::Null);
                    let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                    match delta_type {
                        "text_delta" => {
                            if let (Some(AnthropicBlock::Text { id }), Some(text)) = (state.blocks.get(&index), delta.get("text").and_then(Value::as_str))
                                && !text.is_empty() {
                                    yield TextEvent::TextDelta { block_id: id.clone(), text: text.to_owned() };
                                }
                        }
                        "thinking_delta" => {
                            if let (Some(AnthropicBlock::Thinking { id, text, .. }), Some(delta_text)) = (state.blocks.get_mut(&index), delta.get("thinking").and_then(Value::as_str)) {
                                text.push_str(delta_text);
                                if !delta_text.is_empty() {
                                    yield TextEvent::ThinkingDelta { block_id: id.clone(), text: delta_text.to_owned() };
                                }
                            }
                        }
                        "signature_delta" => {
                            if let (Some(AnthropicBlock::Thinking { signature, .. }), Some(value)) = (state.blocks.get_mut(&index), delta.get("signature").and_then(Value::as_str)) {
                                signature.push_str(value);
                            }
                        }
                        "input_json_delta" => {
                            if let (Some(AnthropicBlock::Tool { id, arguments, .. }), Some(partial)) = (state.blocks.get_mut(&index), delta.get("partial_json").and_then(Value::as_str)) {
                                arguments.push_str(partial);
                                if !partial.is_empty() {
                                    yield TextEvent::ToolCallArguments { block_id: id.clone(), delta: partial.to_owned() };
                                }
                            }
                        }
                        _ => {}
                    }
                }
                "content_block_stop" => {
                    let index = data.get("index").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(block) = state.blocks.remove(&index) {
                        match block {
                            AnthropicBlock::Thinking { id, text, signature } => {
                                if !signature.is_empty() {
                                    yield TextEvent::ReasoningReplay {
                                        block_id: id,
                                        data: ReasoningReplay::new(&provider_id, Protocol::AnthropicMessages, json!({
                                            "type": "thinking",
                                            "thinking": text,
                                            "signature": signature,
                                        })),
                                    };
                                }
                            }
                            AnthropicBlock::Tool { id, arguments } => {
                                let arguments = parse_tool_arguments(&arguments, &secret)?;
                                yield TextEvent::ToolCallFinished {
                                    block_id: id.clone(),
                                    call_id: id,
                                    arguments,
                                };
                            }
                            AnthropicBlock::Text { .. } => {}
                        }
                    }
                }
                "message_delta" => {
                    if let Some(usage) = data.get("usage") {
                        state.usage = anthropic_usage(Some(usage), state.usage);
                    }
                    if let Some(reason) = data.get("delta").and_then(|delta| delta.get("stop_reason")).and_then(Value::as_str) {
                        state.finish = Some(anthropic_finish(reason));
                    }
                }
                "message_stop" => {
                    stopped = true;
                    break;
                }
                _ => {}
            }
        }
        if !stopped {
            Err(ProviderError::bad_response("stream ended before message_stop"))?;
        }
        if !state.blocks.is_empty() {
            Err(ProviderError::bad_response("stream ended with unfinished content blocks"))?;
        }
        logging::debug!(provider_id = %provider_id, "text stream finished");
        yield TextEvent::Usage(state.usage);
        yield TextEvent::Finished { reason: state.finish.unwrap_or(FinishReason::Stop) };
    })
}

#[derive(Default)]
struct AnthropicState {
    blocks: BTreeMap<u64, AnthropicBlock>,
    usage: TokenUsage,
    finish: Option<FinishReason>,
}

enum AnthropicBlock {
    Text {
        id: String,
    },
    Thinking {
        id: String,
        text: String,
        signature: String,
    },
    Tool {
        id: String,
        arguments: String,
    },
}

async fn next_event(
    events: &mut (
             impl futures::Stream<
        Item = Result<
            eventsource_stream::Event,
            eventsource_stream::EventStreamError<reqwest::Error>,
        >,
    > + Unpin
         ),
    cancel: &CancellationToken,
    secret: &str,
) -> Result<Option<eventsource_stream::Event>, ProviderError> {
    tokio::select! {
        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
        next = events.next() => {
            match next {
                Some(Ok(event)) => Ok(Some(event)),
                Some(Err(error)) => Err(ProviderError::bad_response(crate::redact::sanitize(&error.to_string(), secret))),
                None => Ok(None),
            }
        }
    }
}

fn parse_event(data: &str, secret: &str) -> Result<Value, ProviderError> {
    serde_json::from_str(data).map_err(|error| {
        ProviderError::bad_response(crate::redact::sanitize(
            &format!("malformed event JSON: {error}"),
            secret,
        ))
    })
}

fn parse_tool_arguments(arguments: &str, secret: &str) -> Result<Value, ProviderError> {
    if arguments.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_str(arguments).map_err(|error| {
        ProviderError::bad_response(crate::redact::sanitize(
            &format!("tool arguments are not valid JSON: {error}"),
            secret,
        ))
    })?;
    if !value.is_object() {
        return Err(ProviderError::bad_response(
            "tool arguments must be a JSON object",
        ));
    }
    Ok(value)
}

fn chat_usage(usage: &Value) -> TokenUsage {
    TokenUsage::new(
        usage
            .get("prompt_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        usage
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        usage
            .get("prompt_tokens_details")
            .and_then(|details| details.get("cached_tokens"))
            .and_then(Value::as_u64)
            .or_else(|| usage.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
            .unwrap_or(0),
        usage
            .get("prompt_tokens_details")
            .and_then(|details| details.get("cache_creation_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    )
}

fn responses_usage(response: &Value) -> TokenUsage {
    let mut result = TokenUsage::default();
    let usage = response.get("usage").unwrap_or(&Value::Null);
    result.input = usage
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    result.output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    result.cache_read = usage
        .get("input_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    result
}

fn anthropic_usage(usage: Option<&Value>, mut result: TokenUsage) -> TokenUsage {
    let Some(usage) = usage else {
        return result;
    };
    if let Some(input) = usage.get("input_tokens").and_then(Value::as_u64) {
        result.input = input;
    }
    if let Some(output) = usage.get("output_tokens").and_then(Value::as_u64) {
        result.output = output;
    }
    if let Some(cache_read) = usage.get("cache_read_input_tokens").and_then(Value::as_u64) {
        result.cache_read = cache_read;
    }
    if let Some(cache_write) = usage
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
    {
        result.cache_write = cache_write;
    }
    result
}

fn responses_finish(response: &Value, has_tools: bool) -> Option<FinishReason> {
    if has_tools {
        return Some(FinishReason::ToolCalls);
    }
    if response.get("status").and_then(Value::as_str) == Some("incomplete") {
        let reason = response
            .get("incomplete_details")
            .and_then(|details| details.get("reason"))
            .and_then(Value::as_str)
            .unwrap_or("");
        return Some(match reason {
            "max_output_tokens" => FinishReason::Length,
            "content_filter" => FinishReason::ContentFilter,
            other => FinishReason::Other(other.to_owned()),
        });
    }
    Some(FinishReason::Stop)
}

fn finish_reason(reason: &str) -> FinishReason {
    match reason {
        "stop" | "end_turn" => FinishReason::Stop,
        "tool_calls" | "tool_use" | "function_call" => FinishReason::ToolCalls,
        "length" | "max_tokens" => FinishReason::Length,
        "content_filter" | "refusal" => FinishReason::ContentFilter,
        other => FinishReason::Other(other.to_owned()),
    }
}

fn anthropic_finish(reason: &str) -> FinishReason {
    match reason {
        "end_turn" | "stop_sequence" => FinishReason::Stop,
        "tool_use" => FinishReason::ToolCalls,
        "max_tokens" => FinishReason::Length,
        "refusal" => FinishReason::ContentFilter,
        other => FinishReason::Other(other.to_owned()),
    }
}

fn anthropic_error(data: &Value, secret: &str) -> ProviderError {
    let error = data.get("error").unwrap_or(data);
    let kind = error.get("type").and_then(Value::as_str).unwrap_or("");
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("provider returned an error");
    let message = crate::redact::sanitize(message, secret);
    match kind {
        "authentication_error" | "permission_error" => ProviderError::Unauthorized { status: 401 },
        "rate_limit_error" => ProviderError::RateLimited {
            retry_after_seconds: None,
        },
        "overloaded_error" => ProviderError::Server { status: 529 },
        _ => ProviderError::bad_response(message),
    }
}

fn provider_error_from_value(data: &Value, status: u16, secret: &str) -> ProviderError {
    let error = data.get("error").unwrap_or(data);
    let kind = error.get("type").and_then(Value::as_str).unwrap_or("");
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .unwrap_or("provider returned an error");
    let message = crate::redact::sanitize(message, secret);
    match kind {
        "authentication_error" | "permission_error" => ProviderError::Unauthorized { status },
        "rate_limit_error" => ProviderError::RateLimited {
            retry_after_seconds: None,
        },
        "invalid_request_error" => ProviderError::bad_response(message),
        _ => ProviderError::bad_response(message),
    }
}

async fn read_error_body(response: reqwest::Response) -> String {
    let mut response = response;
    let mut bytes = Vec::new();
    let read = async {
        while let Some(chunk) = response.chunk().await.ok().flatten() {
            let remaining = MAX_ERROR_BYTES.saturating_sub(bytes.len());
            if remaining == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(3), read).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

fn status_error(
    status: u16,
    retry_after: Option<u64>,
    body: String,
    secret: &str,
    limit: u64,
) -> ProviderError {
    let message = error_message(&body, secret);
    match status {
        401 | 403 => ProviderError::Unauthorized { status },
        402 => ProviderError::InsufficientBalance { status },
        413 => ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            limit,
            size: None,
            image_index: None,
        },
        429 => ProviderError::RateLimited {
            retry_after_seconds: retry_after,
        },
        500..=599 => ProviderError::Server { status },
        _ => ProviderError::bad_response(message),
    }
}

fn error_message(body: &str, secret: &str) -> String {
    let text = match serde_json::from_str::<Value>(body) {
        Ok(value) => value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .or_else(|| value.get("error").and_then(Value::as_str))
            .unwrap_or(body)
            .to_owned(),
        Err(_) => body.to_owned(),
    };
    crate::redact::sanitize(&text, secret)
}

async fn read_limited(
    response: reqwest::Response,
    limit: u64,
    cancel: &CancellationToken,
    secret: &str,
) -> Result<Vec<u8>, ProviderError> {
    if let Some(length) = response.content_length()
        && length > limit
    {
        return Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            limit,
            size: Some(length),
            image_index: None,
        });
    }
    let mut response = response;
    let mut bytes = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            chunk = response.chunk() => chunk.map_err(|error| ProviderError::Network {
                message: crate::redact::sanitize(&error.to_string(), secret),
            })?,
        };
        let Some(chunk) = chunk else {
            break;
        };
        if bytes.len() as u64 + chunk.len() as u64 > limit {
            return Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                limit,
                size: Some(bytes.len() as u64 + chunk.len() as u64),
                image_index: None,
            });
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[derive(serde::Deserialize)]
struct RawModels {
    #[serde(default)]
    data: Vec<Value>,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    last_id: Option<String>,
}

pub(crate) async fn list_models(
    client: &TextClient,
    cancel: CancellationToken,
) -> Result<Vec<DiscoveredModel>, ProviderError> {
    let mut url =
        reqwest::Url::parse(&request_url(&client.config, Endpoint::Models)).map_err(|error| {
            ProviderError::invalid_config(format!("invalid model list url: {error}"))
        })?;
    let anthropic = client.config.protocol == Protocol::AnthropicMessages;
    logging::debug!(provider_id = %client.config.id, "model list request started");
    if anthropic {
        url.query_pairs_mut().append_pair("limit", "1000");
    }
    let headers = build_headers(&client.config, client.secret_value(), !anthropic, false)?;
    let mut headers = headers;
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/json"),
    );
    let mut seen = BTreeSet::new();
    let mut cursors = BTreeSet::new();
    let mut models = Vec::new();
    loop {
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            response = client.http.get(url.clone()).headers(headers.clone()).timeout(Duration::from_secs(30)).send() => {
                response.map_err(|error| ProviderError::Network {
                    message: crate::redact::sanitize(&error.to_string(), client.secret_value()),
                })?
            }
        };
        let status = response.status();
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok());
            let body = read_error_body(response).await;
            return Err(status_error(
                status.as_u16(),
                retry_after,
                body,
                client.secret_value(),
                MAX_MODELS_BYTES,
            ));
        }
        let bytes =
            read_limited(response, MAX_MODELS_BYTES, &cancel, client.secret_value()).await?;
        let raw: RawModels = serde_json::from_slice(&bytes).map_err(|error| {
            ProviderError::bad_response(crate::redact::sanitize(
                &format!("model list is not valid JSON: {error}"),
                client.secret_value(),
            ))
        })?;
        for item in raw.data {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| ProviderError::bad_response("model list contains an empty id"))?;
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let label = item
                .get("display_name")
                .and_then(Value::as_str)
                .or_else(|| item.get("displayName").and_then(Value::as_str))
                .or_else(|| item.get("name").and_then(Value::as_str))
                .unwrap_or(id);
            let mut model = DiscoveredModel::new(id, label);
            model.context_window = item
                .get("inputTokenLimit")
                .and_then(Value::as_u64)
                .or_else(|| item.get("input_token_limit").and_then(Value::as_u64));
            model.max_output_tokens = item
                .get("outputTokenLimit")
                .and_then(Value::as_u64)
                .or_else(|| item.get("output_token_limit").and_then(Value::as_u64));
            models.push(model);
        }
        if !anthropic || !raw.has_more {
            break;
        }
        let Some(cursor) = raw.last_id.filter(|cursor| !cursor.is_empty()) else {
            return Err(ProviderError::bad_response(
                "model list is missing a pagination cursor",
            ));
        };
        if !cursors.insert(cursor.clone()) {
            return Err(ProviderError::bad_response(
                "model list repeated a pagination cursor",
            ));
        }
        url.query_pairs_mut().append_pair("after_id", &cursor);
    }
    logging::debug!(provider_id = %client.config.id, models = models.len(), "model list finished");
    Ok(models)
}
