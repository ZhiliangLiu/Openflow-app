use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Map, Value, json};
use sha2::Digest;
use types::CancellationToken;
use url::{Host, Url};

use crate::contracts::*;
use crate::text_config::{ModelCompat, model_compat_for_config};

const DEFAULT_MAX_REQUEST_BYTES: u64 = 32 * 1024 * 1024;
const DEFAULT_MAX_REQUEST_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ERROR_BYTES: usize = 16 * 1024;
const MAX_MODELS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_UPLOAD_RESPONSE_BYTES: u64 = 64 * 1024;
const DEEPSEEK_FILES_URL: &str = "https://api.deepseek.com/files";
const DEEPSEEK_FILE_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;
const DEEPSEEK_MIN_REMAINING_SECONDS: i64 = 60 * 60;
const DEEPSEEK_MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const DEEPSEEK_MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
const DEEPSEEK_MAX_FILES: usize = 600;
const DEEPSEEK_VIDEO_NOTE: &str =
    "当前 DeepSeek 接口不接收视频输入；本次未发送视频内容，尚未读取或理解视频画面和声音。";
const OPENFLOW_USER_AGENT: &str = concat!("Openflow/", env!("CARGO_PKG_VERSION"));
const SESSION_ID_TEMPLATE: &str = "{{session_id}}";
const OPENCODE_SESSION_HEADER: &str = "x-opencode-session";
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const STREAM_RESPONSE_HEADER_TIMEOUT: Duration = STREAM_IDLE_TIMEOUT;
const ERROR_BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_SSE_EVENT_BYTES: usize = 4 * 1024 * 1024;
const MAX_ACCUMULATED_BLOCK_BYTES: usize = 2 * 1024 * 1024;
const MAX_ACTIVE_STREAM_BLOCKS: usize = 256;

pub(crate) async fn stream(
    client: &TextClient,
    mut request: TextRequest,
    cancel: CancellationToken,
) -> Result<BoxStream<'static, Result<TextEvent, ProviderError>>, ProviderError> {
    let model = client
        .config
        .model(&request.model)
        .cloned()
        .ok_or_else(|| ProviderError::unsupported("selected model is not configured"))?;
    validate_request(client, &model, &request)?;
    let session_id = effective_session_id(request.session_id.as_deref());
    let provider_id = client.config.id.clone();
    let model_id = request.model.clone();
    request.tools = portable_tools(request.tools);
    let limits = model_limits(&client.config.id, &model);
    let reasoning = model_reasoning_for_config(&client.config, &model, client.config.protocol);
    let compat = model_compat_for_config(&client.config, &model.id);
    let mut files = deepseek_endpoint(&client.config, client.allow_loopback_deepseek)
        .map(|endpoint| DeepSeekFiles::new(client.config.protocol, endpoint));
    if files.is_some() {
        logging::debug!(provider_id = %client.config.id, "providers.deepseek_file_upload_adapter_active");
        offload_videos(&mut request);
    }
    let max_request_bytes = client
        .config
        .max_request_bytes
        .unwrap_or(DEFAULT_MAX_REQUEST_BYTES);
    let max_image_bytes = client
        .config
        .max_request_image_bytes
        .unwrap_or(DEFAULT_MAX_REQUEST_IMAGE_BYTES);
    let mut recovered = false;
    loop {
        if let Some(files) = files.as_mut() {
            prepare_uploads(client, &request, &session_id, files, &cancel).await?;
        }
        let body = build_body(
            &client.config,
            &request,
            &limits,
            &reasoning,
            &compat,
            files.as_ref(),
        )?;
        let bytes = serde_json::to_vec(&body).map_err(|error| {
            ProviderError::invalid_config(format!("request serialization failed: {error}"))
        })?;
        if bytes.len() as u64 > max_request_bytes {
            return Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Request,
                limit: max_request_bytes,
                size: Some(bytes.len() as u64),
                image_index: None,
            });
        }
        validate_image_budget(&request, files.as_ref(), max_image_bytes)?;
        logging::debug!(
            provider_id = %client.config.id,
            model_id = %request.model,
            backend = client.config.protocol.as_str(),
            "providers.text_request_started"
        );
        let url = request_url(&client.config, Endpoint::Messages);
        let mut headers = build_headers(
            &client.config,
            client.secret_value(),
            &session_id,
            matches!(
                client.config.protocol,
                Protocol::OpenAiCompletions | Protocol::OpenAiResponses
            ),
            compat.force_adaptive_thinking || reasoning.force_adaptive_thinking,
        )?;
        if files.is_some() && client.config.protocol == Protocol::AnthropicMessages {
            add_files_beta(&mut headers)?;
        }
        let request_started = Instant::now();
        let response = send_request_with_timeout(
            client.http.post(url).headers(headers).json(&body).send(),
            &cancel,
            STREAM_RESPONSE_HEADER_TIMEOUT,
            &provider_id,
            &model_id,
            client.secret_value(),
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok());
            let error_body = read_error_body_with_timeout(
                read_error_body(response),
                &cancel,
                ERROR_BODY_READ_TIMEOUT,
            )
            .await?;
            if !recovered && let Some(files) = files.as_mut() {
                let stale = stale_file_ids(status.as_u16(), &error_body, &files.referenced_ids());
                if !stale.is_empty() {
                    recovered = true;
                    logging::debug!(
                        provider_id = %client.config.id,
                        stale = stale.len(),
                        "providers.retrying_text_request_after_stale_file_references"
                    );
                    files.invalidate(client, &stale).await;
                    continue;
                }
            }
            return Err(status_error(
                &provider_id,
                &model_id,
                status.as_u16(),
                retry_after,
                error_body,
                client.secret_value(),
                max_request_bytes,
            ));
        }
        let secret = client.secret_value().to_owned();
        let diagnostics = Arc::new(Mutex::new(None));
        let events = match client.config.protocol {
            Protocol::OpenAiCompletions => chat_stream(
                response,
                cancel,
                provider_id.clone(),
                secret,
                diagnostics.clone(),
                request_started,
            ),
            Protocol::OpenAiResponses => responses_stream(
                response,
                cancel,
                provider_id.clone(),
                secret,
                diagnostics.clone(),
                request_started,
            ),
            Protocol::AnthropicMessages => anthropic_stream(
                response,
                cancel,
                provider_id.clone(),
                secret,
                diagnostics.clone(),
                request_started,
            ),
        };
        let events = events.map(move |item| {
            if let Err(error) = &item
                && !matches!(error, ProviderError::Cancelled)
            {
                let diagnostic = diagnostics
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                let message = diagnostic
                    .as_ref()
                    .map(|diagnostic| diagnostic.message.as_str());
                let error_type = diagnostic
                    .as_ref()
                    .and_then(|diagnostic| diagnostic.error_type.as_deref());
                log_provider_failure(&provider_id, &model_id, None, error_type, message, error);
            }
            item
        });
        return Ok(Box::pin(events));
    }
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
    session_id: &str,
    _openai: bool,
    adaptive: bool,
) -> Result<reqwest::header::HeaderMap, ProviderError> {
    let mut headers = reqwest::header::HeaderMap::new();
    match config.protocol {
        Protocol::AnthropicMessages => {
            headers.insert(
                reqwest::header::HeaderName::from_static("x-api-key"),
                sensitive_header_value(secret)?,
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
                    sensitive_header_value(&format!("Bearer {secret}"))?,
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
    headers.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_static(OPENFLOW_USER_AGENT),
    );
    for (name, value) in &config.headers {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProviderError::invalid_config("invalid header name"))?;
        let value = reqwest::header::HeaderValue::from_str(&expand_session_id(value, session_id))
            .map_err(|_| ProviderError::invalid_config("invalid header value"))?;
        headers.insert(name, value);
    }
    if is_opencode_url(&config.api_url) && !headers.contains_key(OPENCODE_SESSION_HEADER) {
        headers.insert(
            reqwest::header::HeaderName::from_static(OPENCODE_SESSION_HEADER),
            reqwest::header::HeaderValue::from_str(session_id).map_err(|_| {
                ProviderError::invalid_config("session id contains invalid header characters")
            })?,
        );
    }
    Ok(headers)
}

fn effective_session_id(session_id: Option<&str>) -> String {
    session_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| types::SessionId::new().to_string())
}

fn expand_session_id(value: &str, session_id: &str) -> String {
    value.replace(SESSION_ID_TEMPLATE, session_id)
}

fn is_opencode_url(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("opencode.ai")
            || host.to_ascii_lowercase().ends_with(".opencode.ai")
    })
}

fn validate_request(
    client: &TextClient,
    model: &ModelConfig,
    request: &TextRequest,
) -> Result<(), ProviderError> {
    let config = &client.config;
    let reasoning = model_reasoning_for_config(config, model, config.protocol);
    if let Some(level) = request.thinking
        && !reasoning.levels.contains(&level)
    {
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
                MessageBlock::Video { input } => {
                    if input.kind() != Some(MediaType::Video) {
                        return Err(ProviderError::invalid_config(
                            "text request video blocks must use a video media type",
                        ));
                    }
                    if config.protocol == Protocol::AnthropicMessages
                        && deepseek_endpoint(config, client.allow_loopback_deepseek).is_none()
                    {
                        return Err(ProviderError::unsupported(
                            "anthropic messages does not accept video input",
                        ));
                    }
                }
                MessageBlock::Document { input } => {
                    if input.kind().is_some() || input.mime_type.trim().is_empty() {
                        return Err(ProviderError::invalid_config(
                            "text request document blocks must use a document media type",
                        ));
                    }
                    if config.protocol == Protocol::OpenAiCompletions {
                        return Err(ProviderError::unsupported(
                            "openai chat completions does not accept document input",
                        ));
                    }
                }
                MessageBlock::Text(_) | MessageBlock::Thinking { .. } => {}
            }
        }
    }
    Ok(())
}

fn build_body(
    config: &ProviderConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    match config.protocol {
        Protocol::OpenAiCompletions => {
            build_chat_body(config, request, limits, reasoning, compat, files)
        }
        Protocol::OpenAiResponses => {
            build_responses_body(config, request, limits, reasoning, compat, files)
        }
        Protocol::AnthropicMessages => {
            build_anthropic_body(config, request, limits, reasoning, compat, files)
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
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert(
        "messages".to_owned(),
        Value::Array(chat_messages(config, request, compat, files)?),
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
    apply_chat_thinking(&mut body, request, reasoning, compat);
    Ok(Value::Object(body))
}

fn chat_messages(
    config: &ProviderConfig,
    request: &TextRequest,
    compat: &ModelCompat,
    files: Option<&DeepSeekFiles>,
) -> Result<Vec<Value>, ProviderError> {
    let mut messages = Vec::new();
    if let Some(system) = request.system.as_ref().filter(|system| !system.is_empty()) {
        messages.push(json!({ "role": "system", "content": system }));
    }
    let mut pending_tool_images = Vec::new();
    for message in &request.messages {
        if message.role != MessageRole::Tool {
            flush_chat_tool_images(&mut messages, &mut pending_tool_images);
        }
        match message.role {
            MessageRole::User => {
                messages.push(json!({
                    "role": "user",
                    "content": chat_content(&message.blocks, config, files)?,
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
                let text = text.join("");
                let thinking = thinking.join("");
                let has_text = !text.is_empty();
                let has_tool_calls = !tool_calls.is_empty();
                let has_reasoning_content =
                    compat.requires_reasoning_content_on_assistant_messages && !thinking.is_empty();
                if !has_text && !has_tool_calls && !has_reasoning_content {
                    continue;
                }
                let content = if has_text {
                    Value::String(text)
                } else {
                    Value::Null
                };
                let mut value = Map::new();
                value.insert("role".to_owned(), Value::String("assistant".to_owned()));
                value.insert("content".to_owned(), content);
                if has_tool_calls {
                    value.insert("tool_calls".to_owned(), Value::Array(tool_calls));
                }
                if has_reasoning_content {
                    value.insert("reasoning_content".to_owned(), Value::String(thinking));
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
                        for image in images {
                            pending_tool_images.push(chat_image(image, config, files)?);
                        }
                    }
                }
            }
        }
    }
    flush_chat_tool_images(&mut messages, &mut pending_tool_images);
    Ok(messages)
}

fn flush_chat_tool_images(messages: &mut Vec<Value>, pending_images: &mut Vec<Value>) {
    if !pending_images.is_empty() {
        messages.push(json!({
            "role": "user",
            "content": std::mem::take(pending_images),
        }));
    }
}

fn chat_content(
    blocks: &[MessageBlock],
    config: &ProviderConfig,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            MessageBlock::Text(text) => parts.push(json!({ "type": "text", "text": text })),
            MessageBlock::Image { input } => parts.push(chat_image(input, config, files)?),
            MessageBlock::Video { input } => parts.push(json!({
                "type": "video_url",
                "video_url": { "url": media_data_url(input, config)? }
            })),
            MessageBlock::Thinking { .. }
            | MessageBlock::ToolCall { .. }
            | MessageBlock::ToolResult { .. }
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

fn chat_image(
    input: &MediaInput,
    config: &ProviderConfig,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    if let Some(files) = files
        && let Some(file_id) = files.file_id(input)
    {
        return Ok(files.reference(file_id));
    }
    Ok(json!({
        "type": "image_url",
        "image_url": { "url": media_data_url(input, config)? }
    }))
}

fn apply_chat_thinking(
    body: &mut Map<String, Value>,
    request: &TextRequest,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
) {
    let Some(level) = request.thinking else {
        return;
    };
    let format = compat.thinking_format.as_deref();
    if level == ThinkingLevel::Off {
        match format {
            Some("deepseek" | "ant-ling") => {
                body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
            }
            Some("zai") => {
                body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
            }
            Some("qwen") => {
                body.insert("enable_thinking".to_owned(), Value::Bool(false));
            }
            Some("together") => {
                body.insert("reasoning".to_owned(), json!({ "enabled": false }));
            }
            Some("openrouter") => {
                let value = reasoning
                    .wire_values
                    .get(&ThinkingLevel::Off)
                    .cloned()
                    .unwrap_or_else(|| "none".to_owned());
                body.insert("reasoning".to_owned(), json!({ "effort": value }));
            }
            Some("string-thinking") => {
                if let Some(value) = reasoning.wire_values.get(&ThinkingLevel::Off) {
                    body.insert("thinking".to_owned(), Value::String(value.clone()));
                }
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
    let Some(wire) = reasoning.wire_values.get(&level).cloned() else {
        return;
    };
    match format {
        Some("deepseek" | "ant-ling") => {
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
}

fn build_responses_body(
    config: &ProviderConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert(
        "input".to_owned(),
        Value::Array(responses_input(config, request, files)?),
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
    match request.thinking {
        None => {}
        Some(ThinkingLevel::Off) => {
            if let Some(wire) = reasoning.wire_values.get(&ThinkingLevel::Off)
                && compat.supports_reasoning_effort
            {
                body.insert("reasoning".to_owned(), json!({ "effort": wire }));
            }
        }
        Some(level) => {
            if let Some(wire) = reasoning.wire_values.get(&level) {
                body.insert("reasoning".to_owned(), json!({ "effort": wire }));
                body.insert("include".to_owned(), json!(["reasoning.encrypted_content"]));
            }
        }
    }
    Ok(Value::Object(body))
}

fn responses_input(
    config: &ProviderConfig,
    request: &TextRequest,
    files: Option<&DeepSeekFiles>,
) -> Result<Vec<Value>, ProviderError> {
    let mut input = Vec::new();
    for message in &request.messages {
        match message.role {
            MessageRole::User => {
                input.push(json!({
                    "role": "user",
                    "content": responses_content(&message.blocks, config, false, files)?,
                }));
            }
            MessageRole::Assistant => {
                let mut content = Vec::new();
                for block in &message.blocks {
                    match block {
                        MessageBlock::Text(text) => {
                            if !text.is_empty() {
                                content.push(json!({ "type": "output_text", "text": text }));
                            }
                        }
                        MessageBlock::Image { input } => {
                            content.push(responses_image(input, config, files)?);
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
                        MessageBlock::Video { input } | MessageBlock::Document { input } => {
                            content.push(responses_file(input, config)?);
                        }
                        MessageBlock::ToolResult { .. } => {}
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
                                parts.push(responses_image(image, config, files)?);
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
    files: Option<&DeepSeekFiles>,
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
            MessageBlock::Image { input } => {
                content.push(responses_image(input, config, files)?);
            }
            MessageBlock::Video { input } | MessageBlock::Document { input } => {
                content.push(responses_file(input, config)?);
            }
            MessageBlock::Thinking { .. }
            | MessageBlock::ToolCall { .. }
            | MessageBlock::ToolResult { .. } => {}
        }
    }
    Ok(Value::Array(content))
}

fn responses_image(
    input: &MediaInput,
    config: &ProviderConfig,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    if let Some(files) = files
        && let Some(file_id) = files.file_id(input)
    {
        return Ok(json!({
            "type": "input_image",
            "file_id": file_id,
        }));
    }
    Ok(json!({
        "type": "input_image",
        "image_url": media_data_url(input, config)?,
    }))
}

fn responses_file(input: &MediaInput, config: &ProviderConfig) -> Result<Value, ProviderError> {
    match &input.source {
        MediaInputSource::Url(url) => Ok(json!({
            "type": "input_file",
            "filename": media_file_name(input),
            "file_url": url.as_str(),
        })),
        MediaInputSource::Base64(_) | MediaInputSource::Bytes(_) => Ok(json!({
            "type": "input_file",
            "filename": media_file_name(input),
            "file_data": media_data_url(input, config)?,
        })),
    }
}

fn build_anthropic_body(
    config: &ProviderConfig,
    request: &TextRequest,
    limits: &ModelLimits,
    reasoning: &ModelReasoning,
    compat: &ModelCompat,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    if let Some(system) = request.system.as_ref().filter(|system| !system.is_empty()) {
        body.insert("system".to_owned(), Value::String(system.clone()));
    }
    body.insert(
        "messages".to_owned(),
        Value::Array(anthropic_messages(config, request, files)?),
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
    match request.thinking {
        None => {}
        Some(ThinkingLevel::Off) => {
            if reasoning.levels.contains(&ThinkingLevel::Off) {
                body.insert("thinking".to_owned(), json!({ "type": "disabled" }));
            }
        }
        Some(level) => {
            if let Some(wire) = reasoning.wire_values.get(&level) {
                if compat.force_adaptive_thinking || reasoning.force_adaptive_thinking {
                    body.insert("thinking".to_owned(), json!({ "type": "adaptive" }));
                    body.insert("output_config".to_owned(), json!({ "effort": wire }));
                } else if let Some(budget) = thinking_budget(level, max_tokens) {
                    body.insert(
                        "thinking".to_owned(),
                        json!({ "type": "enabled", "budget_tokens": budget }),
                    );
                }
            }
        }
    }
    Ok(Value::Object(body))
}

fn thinking_budget(level: ThinkingLevel, max_tokens: u64) -> Option<u64> {
    let max_budget = max_tokens.checked_sub(1)?;
    if max_budget < 1024 {
        return None;
    }
    let requested = match level {
        ThinkingLevel::Minimal => 1024,
        ThinkingLevel::Low => 2048,
        ThinkingLevel::Medium => 4096,
        ThinkingLevel::High => 8192,
        ThinkingLevel::Xhigh => 16_384,
        ThinkingLevel::Max => 32_000,
        ThinkingLevel::Off => return None,
    };
    Some(requested.min(max_budget))
}

fn anthropic_messages(
    config: &ProviderConfig,
    request: &TextRequest,
    files: Option<&DeepSeekFiles>,
) -> Result<Vec<Value>, ProviderError> {
    let mut messages = Vec::new();
    for message in &request.messages {
        match message.role {
            MessageRole::User => push_anthropic_user_blocks(
                &mut messages,
                anthropic_content(config, &message.blocks, false, files)?,
            ),
            MessageRole::Assistant => {
                let content = anthropic_content(config, &message.blocks, true, files)?;
                if !content.is_empty() {
                    messages.push(json!({
                        "role": "assistant",
                        "content": content,
                    }));
                }
            }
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
                        let result_content = if images.is_empty() {
                            Value::String(text.clone())
                        } else {
                            let mut parts = Vec::new();
                            if !text.is_empty() {
                                parts.push(json!({ "type": "text", "text": text }));
                            }
                            for image in images {
                                parts.push(anthropic_image(image, config, files)?);
                            }
                            Value::Array(parts)
                        };
                        content.push(json!({
                            "type": "tool_result",
                            "tool_use_id": id,
                            "content": result_content,
                            "is_error": failed,
                        }));
                    }
                }
                push_anthropic_user_blocks(&mut messages, content);
            }
        }
    }
    Ok(messages)
}

fn push_anthropic_user_blocks(messages: &mut Vec<Value>, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut()
        && last.get("role").and_then(Value::as_str) == Some("user")
        && let Some(content) = last.get_mut("content").and_then(Value::as_array_mut)
    {
        content.extend(blocks);
        return;
    }
    messages.push(json!({ "role": "user", "content": blocks }));
}

fn anthropic_content(
    config: &ProviderConfig,
    blocks: &[MessageBlock],
    assistant: bool,
    files: Option<&DeepSeekFiles>,
) -> Result<Vec<Value>, ProviderError> {
    let mut content = Vec::new();
    for block in blocks {
        match block {
            MessageBlock::Text(text) => {
                let empty = if assistant {
                    text.trim().is_empty()
                } else {
                    text.is_empty()
                };
                if !empty {
                    content.push(json!({ "type": "text", "text": text }));
                }
            }
            MessageBlock::Image { input } => {
                content.push(anthropic_image(input, config, files)?);
            }
            MessageBlock::Document { input } => {
                content.push(anthropic_document(input, config)?);
            }
            MessageBlock::Thinking { text, replay } => {
                if assistant
                    && let Some(replay) = replay
                    && replay.provider_id == config.id
                    && replay.protocol == config.protocol
                {
                    if replay.data.get("type").and_then(Value::as_str) == Some("redacted_thinking")
                    {
                        if let Some(data) = replay
                            .data
                            .get("data")
                            .and_then(Value::as_str)
                            .filter(|data| !data.is_empty())
                        {
                            content.push(json!({
                                "type": "redacted_thinking",
                                "data": data,
                            }));
                        }
                    } else {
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
            MessageBlock::ToolResult { .. } | MessageBlock::Video { .. } => {}
        }
    }
    Ok(content)
}

fn anthropic_image(
    input: &MediaInput,
    config: &ProviderConfig,
    files: Option<&DeepSeekFiles>,
) -> Result<Value, ProviderError> {
    if let Some(files) = files
        && let Some(file_id) = files.file_id(input)
    {
        return Ok(json!({
            "type": "image",
            "source": { "type": "file", "file_id": file_id },
        }));
    }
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

fn anthropic_document(input: &MediaInput, config: &ProviderConfig) -> Result<Value, ProviderError> {
    match &input.source {
        MediaInputSource::Url(url) => Ok(json!({
            "type": "document",
            "source": { "type": "url", "url": url },
        })),
        MediaInputSource::Base64(_) | MediaInputSource::Bytes(_) => {
            let (media_type, data) = media_base64(input, config)?;
            Ok(json!({
                "type": "document",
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

fn image_inputs(request: &TextRequest) -> Vec<(usize, &MediaInput)> {
    let mut inputs = Vec::new();
    for message in &request.messages {
        for block in &message.blocks {
            match block {
                MessageBlock::Image { input } => inputs.push(input),
                MessageBlock::ToolResult { images, .. } => inputs.extend(images.iter()),
                MessageBlock::Text(_)
                | MessageBlock::Thinking { .. }
                | MessageBlock::ToolCall { .. }
                | MessageBlock::Video { .. }
                | MessageBlock::Document { .. } => {}
            }
        }
    }
    inputs
        .into_iter()
        .filter(|input| input.kind() == Some(MediaType::Image))
        .enumerate()
        .collect()
}

fn inline_image_inputs(request: &TextRequest) -> Vec<(usize, &MediaInput)> {
    image_inputs(request)
        .into_iter()
        .filter(|(_, input)| !matches!(&input.source, MediaInputSource::Url(_)))
        .collect()
}

fn validate_image_budget(
    request: &TextRequest,
    files: Option<&DeepSeekFiles>,
    limit: u64,
) -> Result<(), ProviderError> {
    let mut total = 0u64;
    let mut over_limit = None;
    for (index, input) in image_inputs(request) {
        if files.is_some_and(|files| files.file_id(input).is_some()) {
            continue;
        }
        total += image_bytes(input);
        if over_limit.is_none() && total > limit {
            over_limit = Some(index);
        }
    }
    if let Some(image_index) = over_limit {
        return Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Images,
            limit,
            size: Some(total),
            image_index: Some(image_index),
        });
    }
    Ok(())
}

fn offload_videos(request: &mut TextRequest) {
    for message in &mut request.messages {
        for block in &mut message.blocks {
            if let MessageBlock::Video { .. } = block {
                *block = MessageBlock::Text(DEEPSEEK_VIDEO_NOTE.to_owned());
            }
        }
    }
}

fn deepseek_endpoint(config: &ProviderConfig, allow_loopback: bool) -> Option<String> {
    let url = &config.api_url;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    if !matches!(path, "" | "/v1" | "/anthropic" | "/anthropic/v1") {
        return None;
    }
    if url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("api.deepseek.com"))
        && url.port().is_none_or(|port| port == 443)
    {
        return Some(DEEPSEEK_FILES_URL.to_owned());
    }
    if allow_loopback
        && url.scheme() == "http"
        && config.id.eq_ignore_ascii_case("deepseek")
        && is_loopback_host(url)
    {
        return Some(format!("{}/files", url.origin().ascii_serialization()));
    }
    None
}

fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|ipv4| ipv4.is_loopback())
        }
        Some(Host::Domain(domain)) => crate::media::is_localhost_domain(domain),
        None => false,
    }
}

struct DeepSeekFiles {
    protocol: Protocol,
    endpoint: String,
    ids: BTreeMap<String, String>,
}

impl DeepSeekFiles {
    fn new(protocol: Protocol, endpoint: String) -> Self {
        Self {
            protocol,
            endpoint,
            ids: BTreeMap::new(),
        }
    }

    fn reference(&self, file_id: &str) -> Value {
        match self.protocol {
            Protocol::OpenAiCompletions => json!({ "type": "file", "file_id": file_id }),
            Protocol::OpenAiResponses => json!({ "type": "input_image", "file_id": file_id }),
            Protocol::AnthropicMessages => json!({
                "type": "image",
                "source": { "type": "file", "file_id": file_id },
            }),
        }
    }

    fn file_id(&self, input: &MediaInput) -> Option<&str> {
        let digest = image_digest(input)?;
        self.ids.get(&digest).map(String::as_str)
    }

    fn referenced_ids(&self) -> Vec<String> {
        self.ids
            .values()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    async fn ensure(
        &mut self,
        client: &TextClient,
        input: &MediaInput,
        session_id: &str,
        cancel: &CancellationToken,
    ) -> Result<(), ProviderError> {
        if !supported_image_mime(&input.mime_type) {
            return Ok(());
        }
        let Some(bytes) = inline_media_bytes(input)? else {
            return Ok(());
        };
        let digest = sha256_hex(&bytes);
        if self.ids.contains_key(&digest) {
            return Ok(());
        }
        let cache_key = FileCacheKey::new(client.config.id.clone(), digest.clone());
        if let Some(cache) = client.cache.as_ref()
            && let Some(cached) = cache.get(&cache_key).await
            && reusable(&cached)
        {
            logging::debug!(provider_id = %client.config.id, "providers.file_upload_cache_hit");
            self.ids.insert(digest, cached.file_id);
            return Ok(());
        }
        let file = self
            .upload(
                client,
                &bytes,
                &digest,
                &input.mime_type,
                session_id,
                cancel,
            )
            .await?;
        if let Some(cache) = client.cache.as_ref() {
            cache
                .put(
                    &cache_key,
                    CachedFile::new(file.file_id.clone(), file.expires_at),
                )
                .await;
        }
        self.ids.insert(digest, file.file_id);
        Ok(())
    }

    async fn invalidate(&mut self, client: &TextClient, stale: &[String]) {
        let digests = self
            .ids
            .iter()
            .filter(|(_, file_id)| stale.contains(*file_id))
            .map(|(digest, _)| digest.clone())
            .collect::<Vec<_>>();
        for digest in digests {
            self.ids.remove(&digest);
            if let Some(cache) = client.cache.as_ref() {
                cache
                    .remove(&FileCacheKey::new(client.config.id.clone(), digest))
                    .await;
            }
        }
        logging::debug!(
            provider_id = %client.config.id,
            invalidated = stale.len(),
            "providers.stale_file_references_removed"
        );
    }

    async fn upload(
        &self,
        client: &TextClient,
        bytes: &[u8],
        digest: &str,
        mime_type: &str,
        session_id: &str,
        cancel: &CancellationToken,
    ) -> Result<UploadedFile, ProviderError> {
        let mime_type = normalized_mime(mime_type);
        let prefix = digest.get(..16).unwrap_or(digest);
        let part = reqwest::multipart::Part::bytes(bytes.to_vec())
            .file_name(format!("openflow-{prefix}.{}", image_extension(&mime_type)))
            .mime_str(&mime_type)
            .map_err(|error| {
                ProviderError::invalid_config(format!("invalid image mime type: {error}"))
            })?;
        let form = reqwest::multipart::Form::new()
            .text("purpose", "user_data")
            .text("expires_after[anchor]", "created_at")
            .text(
                "expires_after[seconds]",
                DEEPSEEK_FILE_TTL_SECONDS.to_string(),
            )
            .part("file", part);
        let headers = upload_headers(client, session_id)?;
        const DEEPSEEK_UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);
        logging::debug!(provider_id = %client.config.id, bytes = bytes.len(), "providers.file_upload_started");
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            response = client
                .http
                .post(&self.endpoint)
                .timeout(DEEPSEEK_UPLOAD_TIMEOUT)
                .headers(headers)
                .multipart(form)
                .send() => {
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
            let body = tokio::time::timeout(DEEPSEEK_UPLOAD_TIMEOUT, read_error_body(response))
                .await
                .unwrap_or_default();
            return Err(status_error(
                &client.config.id,
                "",
                status.as_u16(),
                retry_after,
                body,
                client.secret_value(),
                DEEPSEEK_MAX_FILE_BYTES,
            ));
        }
        let response_bytes = tokio::time::timeout(
            DEEPSEEK_UPLOAD_TIMEOUT,
            read_limited(
                response,
                MAX_UPLOAD_RESPONSE_BYTES,
                cancel,
                client.secret_value(),
            ),
        )
        .await
        .map_err(|_| ProviderError::Network {
            message: "file upload response timed out".to_owned(),
        })??;
        let value: Value = serde_json::from_slice(&response_bytes).map_err(|error| {
            ProviderError::bad_response(crate::redact::sanitize(
                &format!("file upload response is not valid JSON: {error}"),
                client.secret_value(),
            ))
        })?;
        let file_id = value
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                ProviderError::bad_response("file upload response is missing a file id")
            })?
            .to_owned();
        let expires_at = value
            .get("expires_at")
            .and_then(|value| {
                value
                    .as_i64()
                    .or_else(|| value.as_f64().map(|seconds| seconds as i64))
            })
            .ok_or_else(|| {
                ProviderError::bad_response("file upload response is missing an expiry")
            })?;
        if expires_at <= now_seconds() + DEEPSEEK_MIN_REMAINING_SECONDS {
            return Err(ProviderError::bad_response(
                "file upload response expires too soon",
            ));
        }
        logging::debug!(
            provider_id = %client.config.id,
            bytes = bytes.len(),
            "providers.file_upload_finished"
        );
        Ok(UploadedFile {
            file_id,
            expires_at,
        })
    }
}

struct UploadedFile {
    file_id: String,
    expires_at: i64,
}

async fn prepare_uploads(
    client: &TextClient,
    request: &TextRequest,
    session_id: &str,
    files: &mut DeepSeekFiles,
    cancel: &CancellationToken,
) -> Result<(), ProviderError> {
    let images = inline_image_inputs(request);
    validate_upload_limits(&images)?;
    for (_, input) in images {
        files.ensure(client, input, session_id, cancel).await?;
    }
    Ok(())
}

fn validate_upload_limits(images: &[(usize, &MediaInput)]) -> Result<(), ProviderError> {
    let lengths = images
        .iter()
        .map(|(index, input)| (*index, inline_image_len(input)))
        .collect::<Vec<_>>();
    validate_upload_lengths(&lengths)
}

fn validate_upload_lengths(lengths: &[(usize, u64)]) -> Result<(), ProviderError> {
    let mut total = 0u64;
    let mut over_total = None;
    for (index, bytes) in lengths {
        if *bytes > DEEPSEEK_MAX_FILE_BYTES {
            return Err(upload_too_large(DEEPSEEK_MAX_FILE_BYTES, *bytes, *index));
        }
        total += bytes;
        if over_total.is_none() && total > DEEPSEEK_MAX_TOTAL_BYTES {
            over_total = Some(*index);
        }
    }
    if let Some(index) = over_total {
        return Err(upload_too_large(DEEPSEEK_MAX_TOTAL_BYTES, total, index));
    }
    if lengths.len() > DEEPSEEK_MAX_FILES {
        return Err(upload_too_large(
            DEEPSEEK_MAX_FILES as u64,
            lengths.len() as u64,
            lengths
                .get(DEEPSEEK_MAX_FILES)
                .map_or(0, |(index, _)| *index),
        ));
    }
    Ok(())
}

fn upload_too_large(limit: u64, size: u64, image_index: usize) -> ProviderError {
    ProviderError::RequestTooLarge {
        budget: RequestBudget::Upload,
        limit,
        size: Some(size),
        image_index: Some(image_index),
    }
}

fn inline_image_len(input: &MediaInput) -> u64 {
    match &input.source {
        MediaInputSource::Url(_) => 0,
        MediaInputSource::Bytes(bytes) => bytes.len() as u64,
        MediaInputSource::Base64(data) => base64_decoded_len(data),
    }
}

fn base64_decoded_len(data: &str) -> u64 {
    let data = data.split_once(',').map(|(_, data)| data).unwrap_or(data);
    let mut length = 0u64;
    let mut padding = 0u64;
    for byte in data.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        length += 1;
        if byte == b'=' {
            padding += 1;
        } else {
            padding = 0;
        }
    }
    (length * 3 / 4).saturating_sub(padding)
}

fn inline_media_bytes(input: &MediaInput) -> Result<Option<Vec<u8>>, ProviderError> {
    match &input.source {
        MediaInputSource::Url(_) => Ok(None),
        MediaInputSource::Bytes(bytes) => Ok(Some(bytes.clone())),
        MediaInputSource::Base64(data) => decode_base64(data).map(Some),
    }
}

fn decode_base64(data: &str) -> Result<Vec<u8>, ProviderError> {
    let data = data.split_once(',').map(|(_, data)| data).unwrap_or(data);
    let compact = data
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>();
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
        .map_err(|_| ProviderError::invalid_config("image data is not valid base64"))
}

fn image_digest(input: &MediaInput) -> Option<String> {
    match &input.source {
        MediaInputSource::Url(_) => None,
        MediaInputSource::Base64(data) => decode_base64(data).ok().map(|bytes| sha256_hex(&bytes)),
        MediaInputSource::Bytes(bytes) => Some(sha256_hex(bytes)),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn normalized_mime(mime_type: &str) -> String {
    mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn supported_image_mime(mime_type: &str) -> bool {
    matches!(
        normalized_mime(mime_type).as_str(),
        "image/jpeg" | "image/png" | "image/gif" | "image/webp"
    )
}

fn image_extension(mime_type: &str) -> &'static str {
    match mime_type {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "bin",
    }
}

fn media_file_name(input: &MediaInput) -> String {
    if let Some(name) = input.name.as_deref().filter(|name| !name.trim().is_empty()) {
        return name.to_owned();
    }
    let extension = input
        .mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .split('/')
        .nth(1)
        .map(str::trim)
        .filter(|extension| !extension.is_empty())
        .unwrap_or("bin");
    format!("reference.{extension}")
}

fn reusable(file: &CachedFile) -> bool {
    !file.file_id.trim().is_empty()
        && file.expires_at > now_seconds() + DEEPSEEK_MIN_REMAINING_SECONDS
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn upload_headers(
    client: &TextClient,
    session_id: &str,
) -> Result<reqwest::header::HeaderMap, ProviderError> {
    let mut headers = reqwest::header::HeaderMap::new();
    let secret = client.secret_value();
    if !secret.is_empty() {
        headers.insert(
            reqwest::header::AUTHORIZATION,
            sensitive_header_value(&format!("Bearer {secret}"))?,
        );
    }
    headers.insert(
        reqwest::header::USER_AGENT,
        reqwest::header::HeaderValue::from_static(OPENFLOW_USER_AGENT),
    );
    for (name, value) in &client.config.headers {
        if name.eq_ignore_ascii_case("content-type") || name.eq_ignore_ascii_case("content-length")
        {
            continue;
        }
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProviderError::invalid_config("invalid header name"))?;
        let value = reqwest::header::HeaderValue::from_str(&expand_session_id(value, session_id))
            .map_err(|_| ProviderError::invalid_config("invalid header value"))?;
        headers.insert(name, value);
    }
    headers.insert(
        reqwest::header::CONNECTION,
        reqwest::header::HeaderValue::from_static("close"),
    );
    Ok(headers)
}

fn add_files_beta(headers: &mut reqwest::header::HeaderMap) -> Result<(), ProviderError> {
    let name = reqwest::header::HeaderName::from_static("anthropic-beta");
    let mut values = BTreeSet::new();
    if let Some(existing) = headers.get(&name).and_then(|value| value.to_str().ok()) {
        for value in existing.split(',') {
            let value = value.trim();
            if !value.is_empty() {
                values.insert(value.to_owned());
            }
        }
    }
    values.insert("files-api-2025-04-14".to_owned());
    let joined = values.into_iter().collect::<Vec<_>>().join(",");
    headers.insert(
        name,
        reqwest::header::HeaderValue::from_str(&joined)
            .map_err(|_| ProviderError::invalid_config("invalid anthropic-beta header"))?,
    );
    Ok(())
}

fn stale_file_ids(status: u16, body: &str, file_ids: &[String]) -> Vec<String> {
    if !matches!(status, 400 | 404 | 422) || file_ids.is_empty() {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let error = value
        .get("error")
        .filter(|error| error.is_object())
        .unwrap_or(&value);
    let message = error.get("message").and_then(Value::as_str).unwrap_or("");
    let code = [error.get("code"), error.get("type")]
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    if !stale_code(&code) && !stale_message(message) {
        return Vec::new();
    }
    let named = file_ids
        .iter()
        .filter(|file_id| contains_token(message, file_id))
        .cloned()
        .collect::<Vec<_>>();
    if !named.is_empty() {
        return named;
    }
    file_ids.to_vec()
}

fn stale_code(code: &str) -> bool {
    let code = code.to_ascii_lowercase();
    [
        "file_not_found",
        "file-not-found",
        "file_expired",
        "file-expired",
        "file_deleted",
        "file-deleted",
        "file_not_owned",
        "file-not-owned",
        "file_not_exist",
        "file-not-exist",
    ]
    .iter()
    .any(|pattern| code.contains(pattern))
}

fn stale_message(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    if !message.contains("file") {
        return false;
    }
    [
        "expired",
        "deleted",
        "not found",
        "does not exist",
        "not created",
        "not owned",
        "does not belong",
        "not belong",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

fn contains_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(position) = haystack[start..].find(needle) {
        let index = start + position;
        let before = haystack[..index].chars().next_back();
        let after = haystack[index + needle.len()..].chars().next();
        let boundary = |character: Option<char>| {
            character.is_none_or(|character| {
                !(character.is_alphanumeric() || character == '_' || character == '-')
            })
        };
        if boundary(before) && boundary(after) {
            return true;
        }
        start = index + needle.len();
    }
    false
}

fn portable_tools(tools: Vec<ToolDefinition>) -> Vec<ToolDefinition> {
    tools
        .into_iter()
        .map(|mut tool| {
            tool.parameters = portable_schema(tool.parameters);
            tool
        })
        .collect()
}

fn portable_schema(parameters: Value) -> Value {
    let any = any_json_schema();
    let mut refs = BTreeSet::new();
    for key in ["$defs", "definitions"] {
        let Some(definitions) = parameters.get(key).and_then(Value::as_object) else {
            continue;
        };
        for (name, definition) in definitions {
            let reference = format!("#/{key}/{name}");
            let mut self_refs = BTreeSet::new();
            self_refs.insert(reference.clone());
            if strip_refs(definition, &self_refs) == any {
                refs.insert(reference);
            }
        }
    }
    if refs.is_empty() {
        return parameters;
    }
    let mut parameters = strip_refs(&parameters, &refs);
    for key in ["$defs", "definitions"] {
        let remove =
            if let Some(definitions) = parameters.get_mut(key).and_then(Value::as_object_mut) {
                definitions.retain(|name, _| !refs.contains(&format!("#/{key}/{name}")));
                definitions.is_empty()
            } else {
                false
            };
        if remove && let Some(object) = parameters.as_object_mut() {
            object.remove(key);
        }
    }
    parameters
}

fn any_json_schema() -> Value {
    json!({
        "anyOf": [
            { "type": "string" },
            { "type": "number" },
            { "type": "boolean" },
            { "type": "null" },
            { "type": "array", "items": {} },
            { "type": "object", "propertyNames": { "type": "string" }, "additionalProperties": {} }
        ]
    })
}

fn strip_refs(value: &Value, refs: &BTreeSet<String>) -> Value {
    match value {
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| strip_refs(item, refs)).collect())
        }
        Value::Object(object) => {
            let mut stripped = Map::new();
            for (key, item) in object {
                if key == "$ref"
                    && item
                        .as_str()
                        .is_some_and(|reference| refs.contains(reference))
                {
                    continue;
                }
                let next = strip_refs(item, refs);
                if key == "allOf" && next == json!([{}]) {
                    continue;
                }
                stripped.insert(key.clone(), next);
            }
            Value::Object(stripped)
        }
        other => other.clone(),
    }
}

pub(crate) fn validate_limits(
    request: &TextRequest,
    limits: &TextRequestLimits,
) -> Result<(), ProviderError> {
    if request.messages.len() > limits.messages {
        return Err(request_limit(
            limits.messages as u64,
            request.messages.len() as u64,
        ));
    }
    for message in &request.messages {
        if message.blocks.len() > limits.blocks_per_message {
            return Err(request_limit(
                limits.blocks_per_message as u64,
                message.blocks.len() as u64,
            ));
        }
    }
    if request.tools.len() > limits.tools {
        return Err(request_limit(
            limits.tools as u64,
            request.tools.len() as u64,
        ));
    }
    for tool in &request.tools {
        let size = serialized_len(&tool.parameters)?;
        if size > limits.tool_parameters_bytes as u64 {
            return Err(request_limit(limits.tool_parameters_bytes as u64, size));
        }
    }
    let system_characters = request
        .system
        .as_ref()
        .map_or(0, |system| system.chars().count() as u64);
    if system_characters > limits.system_characters as u64 {
        return Err(request_limit(
            limits.system_characters as u64,
            system_characters,
        ));
    }
    let total = request_size_bytes(request)?;
    if total > limits.total_bytes {
        return Err(request_limit(limits.total_bytes, total));
    }
    Ok(())
}

fn request_limit(limit: u64, size: u64) -> ProviderError {
    ProviderError::RequestTooLarge {
        budget: RequestBudget::Request,
        limit,
        size: Some(size),
        image_index: None,
    }
}

fn serialized_len(value: &Value) -> Result<u64, ProviderError> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len() as u64)
        .map_err(|error| {
            ProviderError::invalid_config(format!("request serialization failed: {error}"))
        })
}

fn request_size_bytes(request: &TextRequest) -> Result<u64, ProviderError> {
    let system = request.system.as_deref().map_or(0, str::len) as u64;
    Ok(request_size_bytes_without_system(request)?.saturating_add(system))
}

fn request_size_bytes_without_system(request: &TextRequest) -> Result<u64, ProviderError> {
    let mut size = 0u64;
    for message in &request.messages {
        for block in &message.blocks {
            size += match block {
                MessageBlock::Text(text) => text.len() as u64,
                MessageBlock::Image { input } => image_bytes(input),
                MessageBlock::Thinking { text, replay } => {
                    text.len() as u64
                        + replay
                            .as_ref()
                            .map_or(Ok(0), |replay| serialized_len(&replay.data))?
                }
                MessageBlock::ToolCall {
                    id,
                    name,
                    arguments,
                } => (id.len() + name.len()) as u64 + serialized_len(arguments)?,
                MessageBlock::ToolResult {
                    id, text, images, ..
                } => (id.len() + text.len()) as u64 + images.iter().map(image_bytes).sum::<u64>(),
                MessageBlock::Video { input } | MessageBlock::Document { input } => {
                    image_bytes(input)
                }
            };
        }
    }
    for tool in &request.tools {
        size +=
            (tool.name.len() + tool.description.len()) as u64 + serialized_len(&tool.parameters)?;
    }
    Ok(size)
}

fn record_ttft(ttft_ms: &mut Option<u64>, started: Instant) {
    if ttft_ms.is_none() {
        *ttft_ms = Some(started.elapsed().as_millis() as u64);
    }
}

fn chat_stream(
    response: reqwest::Response,
    cancel: CancellationToken,
    provider_id: String,
    secret: String,
    diagnostics: Arc<Mutex<Option<StreamDiagnostic>>>,
    started: Instant,
) -> BoxStream<'static, Result<TextEvent, ProviderError>> {
    Box::pin(async_stream::try_stream! {
        let mut ttft_ms: Option<u64> = None;
        let mut events = bounded_sse_stream(response.bytes_stream(), MAX_SSE_EVENT_BYTES).eventsource();
        let mut state = ChatState::default();
        while let Some(next) = next_event(&mut events, &cancel, &secret).await? {
            if next.data.trim().is_empty() {
                continue;
            }
            if next.data.trim() == "[DONE]" {
                break;
            }
            let data: Value = parse_event(&next.data, &secret)?;
            if data.get("error").is_some() {
                record_stream_diagnostic(
                    &diagnostics,
                    provider_error_message(&data, &secret),
                    provider_error_type(&data),
                );
                Err(provider_error_from_value(&data, &secret))?;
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
                        record_ttft(&mut ttft_ms, started);
                        yield TextEvent::TextDelta { block_id: "text".to_owned(), text: text.to_owned() };
                    }
                if let Some(text) = delta.get("reasoning_content").and_then(Value::as_str)
                    .or_else(|| delta.get("reasoning").and_then(Value::as_str))
                    && !text.is_empty() {
                        record_ttft(&mut ttft_ms, started);
                        yield TextEvent::ThinkingDelta { block_id: "thinking".to_owned(), text: text.to_owned() };
                    }
                if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for call in tool_calls {
                        let index = call.get("index").and_then(Value::as_u64);
                        let incoming_id = call
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.is_empty());
                        let slot = state.resolve_tool_slot(index, incoming_id)?;
                        let Some(entry) = state.tools.get_mut(slot) else {
                            Err(ProviderError::bad_response("tool call slot is missing"))?;
                            continue;
                        };
                        if let Some(id) = incoming_id {
                            entry.call_id = id.to_owned();
                        }
                        if let Some(name) = call.get("function").and_then(|function| function.get("name")).and_then(Value::as_str).filter(|name| !name.is_empty()) {
                            entry.name = name.to_owned();
                        }
                        if !entry.started && !entry.call_id.is_empty() && !entry.name.is_empty() {
                            entry.started = true;
                            record_ttft(&mut ttft_ms, started);
                            yield TextEvent::ToolCallStarted {
                                block_id: entry.call_id.clone(),
                                call_id: entry.call_id.clone(),
                                name: entry.name.clone(),
                            };
                        }
                        if let Some(arguments) = call.get("function").and_then(|function| function.get("arguments")).and_then(Value::as_str) {
                            bounded_append(&mut entry.arguments, arguments, MAX_ACCUMULATED_BLOCK_BYTES)?;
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
            Err(ProviderError::Network {
                message: "stream ended before a finish reason".to_owned(),
            })?;
        }
        for tool in state.tools {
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
        let duration_ms = started.elapsed().as_millis() as u64;
        logging::info!(
            provider_id = %provider_id,
            duration_ms,
            ttft_ms = ttft_ms.unwrap_or(duration_ms),
            "providers.text_stream_finished"
        );
        yield TextEvent::Usage(state.usage);
        yield TextEvent::Finished { reason: state.finish.unwrap_or(FinishReason::Stop) };
    })
}

#[derive(Default)]
struct ChatState {
    by_index: BTreeMap<u64, usize>,
    by_id: HashMap<String, usize>,
    tools: Vec<ChatTool>,
    last_tool: Option<usize>,
    usage: TokenUsage,
    finish: Option<FinishReason>,
}

impl ChatState {
    fn resolve_tool_slot(
        &mut self,
        index: Option<u64>,
        incoming_id: Option<&str>,
    ) -> Result<usize, ProviderError> {
        let slot = if let Some(index) = index {
            if let Some(&existing) = self.by_index.get(&index) {
                if let Some(id) = incoming_id {
                    let current = self.tools.get(existing).map(|tool| tool.call_id.as_str());
                    if current.is_some_and(|call_id| !call_id.is_empty() && call_id != id) {
                        return Err(ProviderError::bad_response(
                            "tool call index received a conflicting call id",
                        ));
                    }
                }
                existing
            } else if let Some(id) = incoming_id
                && let Some(&existing) = self.by_id.get(id)
            {
                self.by_index.insert(index, existing);
                existing
            } else {
                ensure_block_capacity(self.tools.len())?;
                let slot = self.tools.len();
                self.tools.push(ChatTool::default());
                self.by_index.insert(index, slot);
                slot
            }
        } else if let Some(id) = incoming_id {
            if let Some(&existing) = self.by_id.get(id) {
                existing
            } else {
                ensure_block_capacity(self.tools.len())?;
                let slot = self.tools.len();
                self.tools.push(ChatTool::default());
                slot
            }
        } else if let Some(last) = self.last_tool {
            last
        } else {
            return Err(ProviderError::bad_response(
                "tool call delta arrived without an index, id, or active tool call",
            ));
        };
        if let Some(id) = incoming_id {
            self.by_id.insert(id.to_owned(), slot);
        }
        self.last_tool = Some(slot);
        Ok(slot)
    }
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
    diagnostics: Arc<Mutex<Option<StreamDiagnostic>>>,
    started: Instant,
) -> BoxStream<'static, Result<TextEvent, ProviderError>> {
    Box::pin(async_stream::try_stream! {
        let mut ttft_ms: Option<u64> = None;
        let mut events = bounded_sse_stream(response.bytes_stream(), MAX_SSE_EVENT_BYTES).eventsource();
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
                    record_stream_diagnostic(
                        &diagnostics,
                        provider_error_message(&data, &secret),
                        provider_error_type(&data),
                    );
                    Err(provider_error_from_value(&data, &secret))?;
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
                            if !state.tools.contains_key(&block_id) {
                                ensure_block_capacity(state.tools.len())?;
                            }
                            state.saw_tool_calls = true;
                            state.tools.insert(block_id.clone(), ResponsesTool {
                                call_id: call_id.clone(),
                                arguments: String::new(),
                            });
                            record_ttft(&mut ttft_ms, started);
                            yield TextEvent::ToolCallStarted { block_id, call_id, name };
                        }
                }
                "response.output_text.delta" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("text").to_owned();
                    if let Some(delta) = data.get("delta").and_then(Value::as_str)
                        && !delta.is_empty() {
                            record_ttft(&mut ttft_ms, started);
                            yield TextEvent::TextDelta { block_id, text: delta.to_owned() };
                        }
                }
                "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("thinking").to_owned();
                    if let Some(delta) = data.get("delta").and_then(Value::as_str)
                        && !delta.is_empty() {
                            record_ttft(&mut ttft_ms, started);
                            yield TextEvent::ThinkingDelta { block_id, text: delta.to_owned() };
                        }
                }
                "response.function_call_arguments.delta" => {
                    if let Some(block_id) = data.get("item_id").and_then(Value::as_str)
                        && let Some(delta) = data.get("delta").and_then(Value::as_str)
                        && let Some(tool) = state.tools.get_mut(block_id)
                    {
                        bounded_append(&mut tool.arguments, delta, MAX_ACCUMULATED_BLOCK_BYTES)?;
                        if !delta.is_empty() {
                            yield TextEvent::ToolCallArguments {
                                block_id: block_id.to_owned(),
                                delta: delta.to_owned(),
                            };
                        }
                    }
                }
                "response.function_call_arguments.done" => {
                    let block_id = data.get("item_id").and_then(Value::as_str).unwrap_or("").to_owned();
                    if let Some(arguments) = data.get("arguments").and_then(Value::as_str)
                        && let Some(tool) = state.tools.get_mut(&block_id) {
                            if !tool.arguments.is_empty()
                                && tool.arguments != arguments
                                && !json_arguments_equivalent(&tool.arguments, arguments)
                            {
                                Err(ProviderError::bad_response("function call arguments changed while streaming"))?;
                            }
                            if arguments.len() > MAX_ACCUMULATED_BLOCK_BYTES {
                                Err(ProviderError::bad_response(
                                    "provider stream exceeded maximum buffered block size",
                                ))?;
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
                                && !json_arguments_equivalent(&tool.arguments, full_arguments)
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
                    let message = crate::redact::sanitize(message, &secret);
                    record_stream_diagnostic(
                        &diagnostics,
                        message.clone(),
                        Some("response_failed"),
                    );
                    Err(ProviderError::bad_response(message))?;
                }
                _ => {}
            }
        }
        if !completed {
            Err(ProviderError::Network {
                message: "stream ended before the response completed".to_owned(),
            })?;
        }
        if !state.tools.is_empty() {
            Err(ProviderError::bad_response("stream completed with unfinished tool calls"))?;
        }
        let duration_ms = started.elapsed().as_millis() as u64;
        logging::info!(
            provider_id = %provider_id,
            duration_ms,
            ttft_ms = ttft_ms.unwrap_or(duration_ms),
            "providers.text_stream_finished"
        );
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
    diagnostics: Arc<Mutex<Option<StreamDiagnostic>>>,
    started: Instant,
) -> BoxStream<'static, Result<TextEvent, ProviderError>> {
    Box::pin(async_stream::try_stream! {
        let mut ttft_ms: Option<u64> = None;
        let mut events = bounded_sse_stream(response.bytes_stream(), MAX_SSE_EVENT_BYTES).eventsource();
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
                    record_stream_diagnostic(
                        &diagnostics,
                        provider_error_message(&data, &secret),
                        provider_error_type(&data),
                    );
                    Err(provider_error_from_value(&data, &secret))?;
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
                    if matches!(block_type, "text" | "thinking" | "redacted_thinking" | "tool_use")
                        && !state.blocks.contains_key(&index)
                    {
                        ensure_block_capacity(state.blocks.len())?;
                    }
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
                        "redacted_thinking" => {
                            let redacted = block
                                .get("data")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            if redacted.len() > MAX_ACCUMULATED_BLOCK_BYTES {
                                Err(ProviderError::bad_response(
                                    "provider stream exceeded maximum buffered block size",
                                ))?;
                            }
                            state.blocks.insert(index, AnthropicBlock::RedactedThinking {
                                id: format!("thinking-{index}"),
                                data: redacted,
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
                            record_ttft(&mut ttft_ms, started);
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
                                    record_ttft(&mut ttft_ms, started);
                                    yield TextEvent::TextDelta { block_id: id.clone(), text: text.to_owned() };
                                }
                        }
                        "thinking_delta" => {
                            if let (Some(AnthropicBlock::Thinking { id, text, .. }), Some(delta_text)) = (state.blocks.get_mut(&index), delta.get("thinking").and_then(Value::as_str)) {
                                bounded_append(text, delta_text, MAX_ACCUMULATED_BLOCK_BYTES)?;
                                if !delta_text.is_empty() {
                                    record_ttft(&mut ttft_ms, started);
                                    yield TextEvent::ThinkingDelta { block_id: id.clone(), text: delta_text.to_owned() };
                                }
                            }
                        }
                        "signature_delta" => {
                            if let (Some(AnthropicBlock::Thinking { signature, .. }), Some(value)) = (state.blocks.get_mut(&index), delta.get("signature").and_then(Value::as_str)) {
                                bounded_append(signature, value, MAX_ACCUMULATED_BLOCK_BYTES)?;
                            }
                        }
                        "input_json_delta" => {
                            if let (Some(AnthropicBlock::Tool { id, arguments, .. }), Some(partial)) = (state.blocks.get_mut(&index), delta.get("partial_json").and_then(Value::as_str)) {
                                bounded_append(arguments, partial, MAX_ACCUMULATED_BLOCK_BYTES)?;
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
                            AnthropicBlock::RedactedThinking { id, data } => {
                                if !data.is_empty() {
                                    yield TextEvent::ReasoningReplay {
                                        block_id: id,
                                        data: ReasoningReplay::new(&provider_id, Protocol::AnthropicMessages, json!({
                                            "type": "redacted_thinking",
                                            "data": data,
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
            Err(ProviderError::Network {
                message: "stream ended before message_stop".to_owned(),
            })?;
        }
        if !state.blocks.is_empty() {
            Err(ProviderError::bad_response("stream ended with unfinished content blocks"))?;
        }
        let duration_ms = started.elapsed().as_millis() as u64;
        logging::info!(
            provider_id = %provider_id,
            duration_ms,
            ttft_ms = ttft_ms.unwrap_or(duration_ms),
            "providers.text_stream_finished"
        );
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
    RedactedThinking {
        id: String,
        data: String,
    },
    Tool {
        id: String,
        arguments: String,
    },
}

fn sensitive_header_value(raw: &str) -> Result<reqwest::header::HeaderValue, ProviderError> {
    let mut value = reqwest::header::HeaderValue::from_str(raw).map_err(|_| {
        ProviderError::invalid_config("provider key contains invalid header characters")
    })?;
    value.set_sensitive(true);
    Ok(value)
}

fn bounded_append(buffer: &mut String, delta: &str, max_bytes: usize) -> Result<(), ProviderError> {
    let next_len = buffer
        .len()
        .checked_add(delta.len())
        .ok_or_else(|| ProviderError::bad_response("provider stream buffer overflow"))?;
    if next_len > max_bytes {
        return Err(ProviderError::bad_response(
            "provider stream exceeded maximum buffered block size",
        ));
    }
    buffer.push_str(delta);
    Ok(())
}

fn ensure_block_capacity(current_len: usize) -> Result<(), ProviderError> {
    if current_len >= MAX_ACTIVE_STREAM_BLOCKS {
        return Err(ProviderError::bad_response(
            "provider stream exceeded maximum active block count",
        ));
    }
    Ok(())
}

#[derive(Debug)]
enum BoundedSseError<E> {
    Transport(E),
    EventTooLarge,
}

impl<E: std::fmt::Display> std::fmt::Display for BoundedSseError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(error) => error.fmt(f),
            Self::EventTooLarge => f.write_str("provider stream event exceeded maximum size"),
        }
    }
}

#[derive(Clone, Copy)]
enum SseLineState {
    Normal,
    AfterCr,
    AfterEol,
    AfterBoundaryCr,
}

struct SseFrameTracker {
    state: SseLineState,
    frame_bytes: usize,
    max_event_bytes: usize,
}

impl SseFrameTracker {
    fn new(max_event_bytes: usize) -> Self {
        Self {
            state: SseLineState::Normal,
            frame_bytes: 0,
            max_event_bytes,
        }
    }

    fn observe(&mut self, bytes: &[u8]) -> bool {
        for &byte in bytes {
            let boundary = match (self.state, byte) {
                (SseLineState::Normal, b'\n') => {
                    self.state = SseLineState::AfterEol;
                    false
                }
                (SseLineState::Normal, b'\r') => {
                    self.state = SseLineState::AfterCr;
                    false
                }
                (SseLineState::Normal, _) => false,
                (SseLineState::AfterCr, b'\n') => {
                    self.state = SseLineState::AfterEol;
                    false
                }
                (SseLineState::AfterCr, b'\r') => {
                    self.state = SseLineState::Normal;
                    true
                }
                (SseLineState::AfterCr, _) => {
                    self.state = SseLineState::Normal;
                    false
                }
                (SseLineState::AfterEol, b'\n') => {
                    self.state = SseLineState::Normal;
                    true
                }
                (SseLineState::AfterEol, b'\r') => {
                    self.state = SseLineState::AfterBoundaryCr;
                    true
                }
                (SseLineState::AfterEol, _) => {
                    self.state = SseLineState::Normal;
                    false
                }
                (SseLineState::AfterBoundaryCr, b'\n') => {
                    self.state = SseLineState::Normal;
                    true
                }
                (SseLineState::AfterBoundaryCr, b'\r') => {
                    self.state = SseLineState::AfterCr;
                    false
                }
                (SseLineState::AfterBoundaryCr, _) => {
                    self.state = SseLineState::Normal;
                    false
                }
            };
            if boundary {
                self.frame_bytes = 0;
            } else {
                self.frame_bytes = self.frame_bytes.saturating_add(1);
                if self.frame_bytes > self.max_event_bytes {
                    return false;
                }
            }
        }
        true
    }
}

fn bounded_sse_stream<S, B, E>(
    source: S,
    max_event_bytes: usize,
) -> BoxStream<'static, Result<B, BoundedSseError<E>>>
where
    S: futures::Stream<Item = Result<B, E>> + Send + 'static,
    B: AsRef<[u8]> + Send + 'static,
    E: Send + 'static,
{
    Box::pin(futures::stream::unfold(
        (
            Box::pin(source),
            SseFrameTracker::new(max_event_bytes),
            false,
        ),
        |(mut source, mut tracker, done)| async move {
            if done {
                return None;
            }
            match source.next().await {
                Some(Ok(chunk)) => {
                    if !tracker.observe(chunk.as_ref()) {
                        Some((Err(BoundedSseError::EventTooLarge), (source, tracker, true)))
                    } else {
                        Some((Ok(chunk), (source, tracker, false)))
                    }
                }
                Some(Err(error)) => Some((
                    Err(BoundedSseError::Transport(error)),
                    (source, tracker, true),
                )),
                None => None,
            }
        },
    ))
}

async fn next_event<E: std::fmt::Display>(
    events: &mut (
             impl futures::Stream<
        Item = Result<
            eventsource_stream::Event,
            eventsource_stream::EventStreamError<BoundedSseError<E>>,
        >,
    > + Unpin
         ),
    cancel: &CancellationToken,
    secret: &str,
) -> Result<Option<eventsource_stream::Event>, ProviderError> {
    next_event_with_timeout(events, cancel, secret, STREAM_IDLE_TIMEOUT).await
}

async fn next_event_with_timeout<E: std::fmt::Display>(
    events: &mut (
             impl futures::Stream<
        Item = Result<
            eventsource_stream::Event,
            eventsource_stream::EventStreamError<BoundedSseError<E>>,
        >,
    > + Unpin
         ),
    cancel: &CancellationToken,
    secret: &str,
    idle_timeout: Duration,
) -> Result<Option<eventsource_stream::Event>, ProviderError> {
    tokio::select! {
        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
        next = tokio::time::timeout(idle_timeout, events.next()) => {
            match next {
                Ok(Some(Ok(event))) => Ok(Some(event)),
                Ok(Some(Err(eventsource_stream::EventStreamError::Transport(
                    BoundedSseError::EventTooLarge,
                )))) => Err(ProviderError::bad_response(
                    "provider stream event exceeded maximum size",
                )),
                Ok(Some(Err(error))) => Err(ProviderError::Network {
                    message: crate::redact::sanitize(&error.to_string(), secret),
                }),
                Ok(None) => Ok(None),
                Err(_) => Err(ProviderError::Network {
                    message: "provider stream timed out while waiting for events".to_owned(),
                }),
            }
        }
    }
}

fn json_arguments_equivalent(left: &str, right: &str) -> bool {
    match (
        serde_json::from_str::<Value>(left),
        serde_json::from_str::<Value>(right),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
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

fn provider_error_type(data: &Value) -> Option<&str> {
    let error = data.get("error").unwrap_or(data);
    error
        .get("type")
        .and_then(Value::as_str)
        .filter(|kind| *kind != "error")
        .or_else(|| error.get("code").and_then(Value::as_str))
}

fn provider_error_message(data: &Value, secret: &str) -> String {
    let error = data.get("error").unwrap_or(data);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .unwrap_or("provider returned an error");
    crate::redact::sanitize(message, secret)
}

fn provider_error_from_value(data: &Value, secret: &str) -> ProviderError {
    let message = provider_error_message(data, secret);
    match provider_error_type(data).unwrap_or("") {
        "authentication_error" => ProviderError::Unauthorized { status: 401 },
        "permission_error" => ProviderError::Unauthorized { status: 403 },
        "rate_limit_error" | "rate_limit_exceeded" => ProviderError::RateLimited {
            retry_after_seconds: None,
        },
        "server_error" | "api_error" => ProviderError::Server { status: 500 },
        "overloaded_error" => ProviderError::Server { status: 529 },
        "service_unavailable" => ProviderError::Server { status: 503 },
        "timeout" | "timeout_error" => ProviderError::Server { status: 504 },
        "invalid_request_error" => ProviderError::bad_response(message),
        _ => ProviderError::bad_response(message),
    }
}

struct StreamDiagnostic {
    message: String,
    error_type: Option<String>,
}

fn record_stream_diagnostic(
    diagnostic: &Mutex<Option<StreamDiagnostic>>,
    message: String,
    error_type: Option<&str>,
) {
    *diagnostic
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(StreamDiagnostic {
        message,
        error_type: error_type.map(str::to_owned),
    });
}

fn log_provider_failure(
    provider_id: &str,
    model_id: &str,
    status: Option<u16>,
    error_type: Option<&str>,
    message: Option<&str>,
    error: &ProviderError,
) {
    let message = bounded_message(message.or_else(|| error.message()).unwrap_or(""));
    let status_code = status.map(u64::from);
    if error.retryable()
        || matches!(
            error,
            ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                ..
            }
        )
    {
        logging::debug!(
            provider_id = %provider_id,
            model_id = %model_id,
            error.code = error.code(),
            status_code = status_code,
            stream_type = error_type.unwrap_or(""),
            error.message = %message,
            retryable = error.retryable(),
            "providers.request_failed"
        );
    } else {
        logging::warn!(
            provider_id = %provider_id,
            model_id = %model_id,
            error.code = error.code(),
            status_code = status_code,
            stream_type = error_type.unwrap_or(""),
            error.message = %message,
            retryable = error.retryable(),
            "providers.request_failed"
        );
    }
}

fn bounded_message(message: &str) -> &str {
    let mut end = message.len().min(1000);
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    &message[..end]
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
    if tokio::time::timeout(Duration::from_secs(3), read)
        .await
        .is_err()
    {
        logging::debug!(
            bytes = bytes.len(),
            "providers.timed_out_reading_provider_error_body"
        );
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn send_request_with_timeout<F, E>(
    send: F,
    cancel: &CancellationToken,
    timeout: Duration,
    provider_id: &str,
    model_id: &str,
    secret: &str,
) -> Result<reqwest::Response, ProviderError>
where
    F: std::future::Future<Output = Result<reqwest::Response, E>>,
    E: std::fmt::Display,
{
    tokio::select! {
        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
        response = tokio::time::timeout(timeout, send) => match response {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(error)) => {
                let error = ProviderError::Network {
                    message: crate::redact::sanitize(&error.to_string(), secret),
                };
                log_provider_failure(provider_id, model_id, None, None, None, &error);
                Err(error)
            }
            Err(_) => {
                let error = ProviderError::Network {
                    message: "provider response header timeout".to_owned(),
                };
                log_provider_failure(provider_id, model_id, None, None, None, &error);
                Err(error)
            }
        },
    }
}

async fn read_error_body_with_timeout<F>(
    read: F,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<String, ProviderError>
where
    F: std::future::Future<Output = String>,
{
    tokio::select! {
        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
        body = tokio::time::timeout(timeout, read) => Ok(body.unwrap_or_default()),
    }
}

fn status_error(
    provider_id: &str,
    model_id: &str,
    status: u16,
    retry_after: Option<u64>,
    body: String,
    secret: &str,
    limit: u64,
) -> ProviderError {
    let message = error_message(&body, secret);
    let message = if message.trim().is_empty() {
        format!("HTTP {status}")
    } else {
        message
    };
    let error = match status {
        401 | 403 => ProviderError::Unauthorized { status },
        402 => ProviderError::InsufficientBalance { status },
        400 if context_length_exceeded(&body) => ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            limit,
            size: None,
            image_index: None,
        },
        408 => ProviderError::Network {
            message: message.clone(),
        },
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
        _ => ProviderError::bad_response(message.clone()),
    };
    log_provider_failure(
        provider_id,
        model_id,
        Some(status),
        None,
        Some(&message),
        &error,
    );
    error
}

fn context_length_exceeded(body: &str) -> bool {
    let body = body.to_ascii_lowercase();
    [
        "context_length_exceeded",
        "maximum context length",
        "context window",
        "too many tokens",
        "reduce the length",
        "request too large",
        "prompt is too long",
        "exceed context limit",
    ]
    .iter()
    .any(|pattern| body.contains(pattern))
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
    let deadline = crate::readonly::DEFAULT_MODELS_DEADLINE;
    logging::debug!(provider_id = %client.config.id, "providers.model_list_request_started");
    let models = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        result = tokio::time::timeout(
            deadline,
            crate::readonly::retry(deadline, &cancel, || {
                Box::pin(list_models_once(client, &cancel))
            }),
        ) => {
            result.map_err(|_| ProviderError::Network {
                message: "model list request timed out".to_owned(),
            })??
        }
    };
    logging::debug!(provider_id = %client.config.id, models = models.len(), "providers.model_list_finished");
    Ok(models)
}

async fn list_models_once(
    client: &TextClient,
    cancel: &CancellationToken,
) -> Result<Vec<DiscoveredModel>, ProviderError> {
    let base_url =
        reqwest::Url::parse(&request_url(&client.config, Endpoint::Models)).map_err(|error| {
            ProviderError::invalid_config(format!("invalid model list url: {error}"))
        })?;
    let anthropic = client.config.protocol == Protocol::AnthropicMessages;
    let mut url = base_url.clone();
    if anthropic {
        url.query_pairs_mut().append_pair("limit", "1000");
    }
    let session_id = effective_session_id(None);
    let headers = build_headers(
        &client.config,
        client.secret_value(),
        &session_id,
        !anthropic,
        false,
    )?;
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
            response = client.http.get(url.clone()).headers(headers.clone()).send() => {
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
                &client.config.id,
                "",
                status.as_u16(),
                retry_after,
                body,
                client.secret_value(),
                MAX_MODELS_BYTES,
            ));
        }
        let bytes = read_limited(response, MAX_MODELS_BYTES, cancel, client.secret_value()).await?;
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
        url = base_url.clone();
        url.query_pairs_mut()
            .append_pair("limit", "1000")
            .append_pair("after_id", &cursor);
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_limits_enforce_file_total_and_count() {
        assert!(matches!(
            validate_upload_lengths(&[(0, DEEPSEEK_MAX_FILE_BYTES + 1)]),
            Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upload,
                limit: 67_108_864,
                image_index: Some(0),
                ..
            })
        ));

        let total = [
            (0, DEEPSEEK_MAX_FILE_BYTES),
            (1, DEEPSEEK_MAX_FILE_BYTES),
            (2, DEEPSEEK_MAX_FILE_BYTES),
            (3, 8 * 1024 * 1024 + 1),
        ];
        assert!(matches!(
            validate_upload_lengths(&total),
            Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upload,
                limit: 209_715_200,
                size: Some(209_715_201),
                image_index: Some(3),
                ..
            })
        ));

        let lengths = (0..601).map(|index| (index, 1u64)).collect::<Vec<_>>();
        assert!(matches!(
            validate_upload_lengths(&lengths),
            Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upload,
                limit: 600,
                size: Some(601),
                image_index: Some(600),
                ..
            })
        ));

        assert!(validate_upload_lengths(&[(0, DEEPSEEK_MAX_FILE_BYTES)]).is_ok());
    }

    fn header_config(api_url: &str, headers: Vec<(&str, &str)>) -> ProviderConfig {
        ProviderConfig::new(
            "test",
            Url::parse(api_url).unwrap(),
            Protocol::OpenAiCompletions,
        )
        .with_headers(
            headers
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
        )
    }

    fn header_value(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    }

    #[test]
    fn session_header_templates_expand_to_the_request_session_id() {
        let config = header_config(
            "https://example.com/v1",
            vec![("x-request-session", "{{session_id}}")],
        );
        let headers = build_headers(&config, "key", "session-1", true, false).unwrap();
        assert_eq!(
            header_value(&headers, "x-request-session").as_deref(),
            Some("session-1")
        );
    }

    #[test]
    fn effective_session_ids_trim_input_and_fall_back_to_opaque_values() {
        assert_eq!(effective_session_id(Some("  session-1 ")), "session-1");
        let fallback = effective_session_id(None);
        assert!(!fallback.is_empty());
        let blank = effective_session_id(Some("   "));
        assert!(!blank.is_empty());
        assert_ne!(blank, "   ");
        let first = effective_session_id(None);
        let second = effective_session_id(None);
        assert_ne!(first, second);
    }

    #[test]
    fn opencode_hosts_get_the_session_header_unless_the_user_configures_one() {
        for api_url in ["https://opencode.ai/v1", "https://api.opencode.ai/v1"] {
            let headers = build_headers(
                &header_config(api_url, Vec::new()),
                "key",
                "session-1",
                true,
                false,
            )
            .unwrap();
            assert_eq!(
                header_value(&headers, OPENCODE_SESSION_HEADER).as_deref(),
                Some("session-1"),
                "{api_url}"
            );
        }

        let custom = header_config(
            "https://opencode.ai/v1",
            vec![("X-OpenCode-Session", "custom-session")],
        );
        let headers = build_headers(&custom, "key", "session-1", true, false).unwrap();
        assert_eq!(
            header_value(&headers, OPENCODE_SESSION_HEADER).as_deref(),
            Some("custom-session")
        );

        let other = header_config("https://example.com/v1", Vec::new());
        let headers = build_headers(&other, "key", "session-1", true, false).unwrap();
        assert!(header_value(&headers, OPENCODE_SESSION_HEADER).is_none());
    }

    #[test]
    fn custom_user_agent_overrides_the_openflow_default() {
        let default = header_config("https://example.com/v1", Vec::new());
        let headers = build_headers(&default, "key", "session-1", true, false).unwrap();
        assert_eq!(
            header_value(&headers, "user-agent").as_deref(),
            Some(OPENFLOW_USER_AGENT)
        );

        let custom = header_config("https://example.com/v1", vec![("User-Agent", "client/1.0")]);
        let headers = build_headers(&custom, "key", "session-1", true, false).unwrap();
        assert_eq!(
            header_value(&headers, "user-agent").as_deref(),
            Some("client/1.0")
        );
    }

    #[test]
    fn empty_provider_error_messages_fall_back_to_the_http_status() {
        let error = status_error(
            "provider",
            "model",
            418,
            None,
            String::new(),
            "secret",
            1024,
        );
        assert!(matches!(
            error,
            ProviderError::BadResponse { ref message } if message == "HTTP 418"
        ));

        let error = status_error(
            "provider",
            "model",
            422,
            None,
            r#"{"error":{"message":"invalid model"}}"#.to_owned(),
            "secret",
            1024,
        );
        assert!(matches!(
            error,
            ProviderError::BadResponse { ref message } if message == "invalid model"
        ));
    }

    fn thinking_config(protocol: Protocol) -> ProviderConfig {
        ProviderConfig::new(
            "test",
            Url::parse("https://example.invalid/v1").unwrap(),
            protocol,
        )
        .with_models(vec![ModelConfig::new("fixture", "Fixture")])
    }

    fn thinking_reasoning(levels: &[ThinkingLevel], off_wire: Option<&str>) -> ModelReasoning {
        let mut wire_values = BTreeMap::new();
        for level in levels {
            if *level != ThinkingLevel::Off {
                wire_values.insert(*level, level.as_str().to_owned());
            }
        }
        if let Some(off) = off_wire {
            wire_values.insert(ThinkingLevel::Off, off.to_owned());
        }
        ModelReasoning {
            levels: levels.to_vec(),
            wire_values,
            force_adaptive_thinking: false,
        }
    }

    fn thinking_compat(format: Option<&str>, supports_reasoning_effort: bool) -> ModelCompat {
        ModelCompat {
            max_tokens_field: "max_tokens".to_owned(),
            supports_reasoning_effort,
            requires_reasoning_content_on_assistant_messages: false,
            thinking_format: format.map(str::to_owned),
            supports_usage_in_streaming: true,
            force_adaptive_thinking: false,
        }
    }

    fn thinking_request(thinking: Option<ThinkingLevel>) -> TextRequest {
        TextRequest::new("fixture", Vec::new()).with_thinking_level(thinking)
    }

    fn assert_no_thinking_fields(body: &Value, context: &str) {
        let object = body.as_object().expect("chat body is an object");
        for key in [
            "thinking",
            "reasoning",
            "reasoning_effort",
            "enable_thinking",
            "output_config",
            "include",
        ] {
            assert!(
                !object.contains_key(key),
                "{context} leaked the {key} field"
            );
        }
    }

    #[test]
    fn model_default_omits_thinking_fields_for_every_chat_format() {
        let config = thinking_config(Protocol::OpenAiCompletions);
        let limits = ModelLimits::new(100_000, 4_096);
        let reasoning = thinking_reasoning(
            &[
                ThinkingLevel::Off,
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High,
            ],
            Some("none"),
        );
        for format in [
            None,
            Some("deepseek"),
            Some("zai"),
            Some("qwen"),
            Some("together"),
            Some("openrouter"),
            Some("string-thinking"),
            Some("openai"),
        ] {
            let body = build_chat_body(
                &config,
                &thinking_request(None),
                &limits,
                &reasoning,
                &thinking_compat(format, true),
                None,
            )
            .unwrap();
            assert_no_thinking_fields(&body, &format!("{format:?}"));
        }
    }

    #[test]
    fn explicit_off_sends_provider_disable_signals_for_chat_requests() {
        let config = thinking_config(Protocol::OpenAiCompletions);
        let limits = ModelLimits::new(100_000, 4_096);
        let reasoning = thinking_reasoning(
            &[
                ThinkingLevel::Off,
                ThinkingLevel::Low,
                ThinkingLevel::Medium,
                ThinkingLevel::High,
            ],
            Some("none"),
        );
        let cases = [
            (
                Some("deepseek"),
                false,
                "thinking",
                json!({ "type": "disabled" }),
            ),
            (
                Some("zai"),
                false,
                "thinking",
                json!({ "type": "disabled" }),
            ),
            (Some("qwen"), false, "enable_thinking", json!(false)),
            (
                Some("together"),
                false,
                "reasoning",
                json!({ "enabled": false }),
            ),
            (
                Some("openrouter"),
                false,
                "reasoning",
                json!({ "effort": "none" }),
            ),
            (Some("string-thinking"), false, "thinking", json!("none")),
            (Some("openai"), true, "reasoning_effort", json!("none")),
            (None, true, "reasoning_effort", json!("none")),
        ];
        for (format, supports_reasoning_effort, key, expected) in cases {
            let body = build_chat_body(
                &config,
                &thinking_request(Some(ThinkingLevel::Off)),
                &limits,
                &reasoning,
                &thinking_compat(format, supports_reasoning_effort),
                None,
            )
            .unwrap();
            assert_eq!(
                body.get(key),
                Some(&expected),
                "{format:?} did not emit the {key} disable signal"
            );
        }
    }

    #[test]
    fn explicit_off_omits_fields_without_an_off_wire_value() {
        let config = thinking_config(Protocol::OpenAiCompletions);
        let limits = ModelLimits::new(100_000, 4_096);
        let reasoning = thinking_reasoning(&[ThinkingLevel::Off, ThinkingLevel::High], None);
        for format in [Some("string-thinking"), Some("openai"), None] {
            let body = build_chat_body(
                &config,
                &thinking_request(Some(ThinkingLevel::Off)),
                &limits,
                &reasoning,
                &thinking_compat(format, true),
                None,
            )
            .unwrap();
            assert_no_thinking_fields(&body, &format!("{format:?}"));
        }
    }

    #[test]
    fn responses_model_default_omits_reasoning_and_off_sends_its_effort() {
        let config = thinking_config(Protocol::OpenAiResponses);
        let limits = ModelLimits::new(100_000, 4_096);
        let reasoning = thinking_reasoning(
            &[ThinkingLevel::Off, ThinkingLevel::Low, ThinkingLevel::High],
            Some("none"),
        );
        let compat = thinking_compat(None, true);
        let default = build_responses_body(
            &config,
            &thinking_request(None),
            &limits,
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_no_thinking_fields(&default, "responses model default");

        let off = build_responses_body(
            &config,
            &thinking_request(Some(ThinkingLevel::Off)),
            &limits,
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_eq!(off.get("reasoning"), Some(&json!({ "effort": "none" })));
        assert!(off.get("include").is_none());

        let high = build_responses_body(
            &config,
            &thinking_request(Some(ThinkingLevel::High)),
            &limits,
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_eq!(high.get("reasoning"), Some(&json!({ "effort": "high" })));
        assert!(high.get("include").is_some());
    }

    fn catalog_body(
        provider_id: &str,
        api_url: &str,
        protocol: Protocol,
        model_id: &str,
        level: ThinkingLevel,
    ) -> Value {
        let model = ModelConfig::new(model_id, model_id);
        let config = ProviderConfig::new(provider_id, Url::parse(api_url).unwrap(), protocol)
            .with_models(vec![model.clone()]);
        build_body(
            &config,
            &TextRequest::new(model_id, Vec::new()).with_thinking_level(Some(level)),
            &model_limits(provider_id, &model),
            &model_reasoning_for_config(&config, &model, protocol),
            &model_compat_for_config(&config, model_id),
            None,
        )
        .unwrap()
    }

    #[test]
    fn deepseek_flash_requests_carry_the_selected_effort() {
        for model_id in ["deepseek-v4.1-flash", "deepseek-flash"] {
            for (level, effort) in [(ThinkingLevel::Low, "low"), (ThinkingLevel::High, "high")] {
                let body = catalog_body(
                    "deepseek",
                    "https://api.deepseek.com/v1",
                    Protocol::OpenAiCompletions,
                    model_id,
                    level,
                );
                assert_eq!(body["thinking"], json!({ "type": "enabled" }), "{model_id}");
                assert_eq!(body["reasoning_effort"], effort, "{model_id}");
            }
        }
    }

    #[test]
    fn openai_responses_off_sends_the_none_effort_except_for_copilot() {
        let openai = catalog_body(
            "openai",
            "https://api.openai.com/v1",
            Protocol::OpenAiResponses,
            "gpt-5.4",
            ThinkingLevel::Off,
        );
        assert_eq!(openai["reasoning"], json!({ "effort": "none" }));

        let copilot = catalog_body(
            "github-copilot",
            "https://api.githubcopilot.com",
            Protocol::OpenAiResponses,
            "gpt-6-luna",
            ThinkingLevel::Off,
        );
        assert_no_thinking_fields(&copilot, "copilot responses off");
    }

    #[test]
    fn anthropic_model_default_omits_thinking_and_off_disables_it() {
        let config = thinking_config(Protocol::AnthropicMessages);
        let limits = ModelLimits::new(100_000, 4_096);
        let reasoning = thinking_reasoning(
            &[ThinkingLevel::Off, ThinkingLevel::Low, ThinkingLevel::High],
            None,
        );
        let compat = ModelCompat::default();
        let default = build_anthropic_body(
            &config,
            &thinking_request(None),
            &limits,
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_no_thinking_fields(&default, "anthropic model default");

        let off = build_anthropic_body(
            &config,
            &thinking_request(Some(ThinkingLevel::Off)),
            &limits,
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_eq!(off.get("thinking"), Some(&json!({ "type": "disabled" })));
        assert!(off.get("output_config").is_none());

        let high = build_anthropic_body(
            &config,
            &thinking_request(Some(ThinkingLevel::High)),
            &limits,
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_eq!(
            high.get("thinking"),
            Some(&json!({ "type": "enabled", "budget_tokens": 4095 }))
        );

        let one_token = build_anthropic_body(
            &config,
            &thinking_request(Some(ThinkingLevel::High)),
            &ModelLimits::new(100_000, 1),
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_no_thinking_fields(&one_token, "anthropic max_tokens=1");

        let minimum_budget = build_anthropic_body(
            &config,
            &thinking_request(Some(ThinkingLevel::High)),
            &ModelLimits::new(100_000, 1024),
            &reasoning,
            &compat,
            None,
        )
        .unwrap();
        assert_no_thinking_fields(&minimum_budget, "anthropic max_tokens=1024");

        let adaptive_compat = ModelCompat {
            force_adaptive_thinking: true,
            ..ModelCompat::default()
        };
        let adaptive = build_anthropic_body(
            &config,
            &thinking_request(Some(ThinkingLevel::High)),
            &limits,
            &reasoning,
            &adaptive_compat,
            None,
        )
        .unwrap();
        assert_eq!(
            adaptive.get("thinking"),
            Some(&json!({ "type": "adaptive" }))
        );
        assert_eq!(
            adaptive.get("output_config"),
            Some(&json!({ "effort": "high" }))
        );
    }

    #[test]
    fn validation_accepts_model_default_and_rejects_unsupported_levels() {
        let config = thinking_config(Protocol::OpenAiCompletions).with_models(vec![
            ModelConfig::new("fixture", "Fixture").with_reasoning_efforts(
                ReasoningEfforts::Explicit(BTreeMap::from([(
                    ThinkingLevel::High,
                    Some("high".to_owned()),
                )])),
            ),
        ]);
        let client =
            TextClient::new(config, logging::Secret::new("fixture-key".to_owned())).unwrap();
        let model = client.config.model("fixture").unwrap();
        let default = thinking_request(None);
        assert!(validate_request(&client, model, &default).is_ok());
        let high = thinking_request(Some(ThinkingLevel::High));
        assert!(validate_request(&client, model, &high).is_ok());
        let off = thinking_request(Some(ThinkingLevel::Off));
        assert!(matches!(
            validate_request(&client, model, &off),
            Err(ProviderError::Unsupported { .. })
        ));
        let low = thinking_request(Some(ThinkingLevel::Low));
        assert!(matches!(
            validate_request(&client, model, &low),
            Err(ProviderError::Unsupported { .. })
        ));
    }

    #[test]
    fn chat_messages_skips_empty_assistant_message_when_reasoning_content_is_not_sent() {
        let config = thinking_config(Protocol::OpenAiCompletions);
        let compat = ModelCompat {
            max_tokens_field: "max_tokens".to_owned(),
            supports_reasoning_effort: false,
            requires_reasoning_content_on_assistant_messages: false,
            thinking_format: None,
            supports_usage_in_streaming: true,
            force_adaptive_thinking: false,
        };
        let request = TextRequest::new(
            "fixture",
            vec![
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("first".to_owned())],
                ),
                Message {
                    role: MessageRole::Assistant,
                    blocks: vec![MessageBlock::Thinking {
                        text: "orphan thought".to_owned(),
                        replay: None,
                    }],
                },
                Message {
                    role: MessageRole::Assistant,
                    blocks: vec![MessageBlock::Text(String::new())],
                },
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("continue".to_owned())],
                ),
            ],
        );
        let messages = chat_messages(&config, &request, &compat, None).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[1]["role"], "user");
    }

    #[test]
    fn chat_messages_includes_reasoning_content_for_deepseek_flash_compat() {
        let config = ProviderConfig::new(
            "strata",
            Url::parse("https://example.invalid/v1").unwrap(),
            Protocol::OpenAiCompletions,
        );
        let compat = crate::text_config::model_compat(
            "strata",
            "deepseek/deepseek-flash",
            Protocol::OpenAiCompletions,
        );
        assert!(compat.requires_reasoning_content_on_assistant_messages);
        let request = TextRequest::new(
            "deepseek/deepseek-flash",
            vec![
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("first".to_owned())],
                ),
                Message {
                    role: MessageRole::Assistant,
                    blocks: vec![MessageBlock::Thinking {
                        text: "step by step".to_owned(),
                        replay: None,
                    }],
                },
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("continue".to_owned())],
                ),
            ],
        );
        let messages = chat_messages(&config, &request, &compat, None).unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["reasoning_content"], "step by step");
    }

    #[test]
    fn anthropic_messages_skips_empty_assistant_message_when_unsigned_thinking_is_dropped() {
        let config = thinking_config(Protocol::AnthropicMessages);
        let request = TextRequest::new(
            "fixture",
            vec![
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("first".to_owned())],
                ),
                Message {
                    role: MessageRole::Assistant,
                    blocks: vec![MessageBlock::Thinking {
                        text: "unsigned cross-provider thought".to_owned(),
                        replay: None,
                    }],
                },
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("continue".to_owned())],
                ),
            ],
        );
        let messages = anthropic_messages(&config, &request, None).unwrap();
        assert_eq!(
            messages,
            vec![json!({
                "role": "user",
                "content": [
                    { "type": "text", "text": "first" },
                    { "type": "text", "text": "continue" },
                ],
            })]
        );
    }

    fn parallel_tool_result_messages() -> Vec<Message> {
        vec![
            Message::new(
                MessageRole::Assistant,
                vec![
                    MessageBlock::tool_call("call_1", "view_reference", json!({})),
                    MessageBlock::tool_call("call_2", "view_reference", json!({})),
                ],
            ),
            Message::new(
                MessageRole::Tool,
                vec![MessageBlock::tool_result(
                    "call_1",
                    "first",
                    vec![MediaInput::bytes("image/png", vec![1, 2, 3])],
                    false,
                )],
            ),
            Message::new(
                MessageRole::Tool,
                vec![MessageBlock::tool_result(
                    "call_2",
                    "second",
                    vec![MediaInput::bytes("image/png", vec![4, 5, 6])],
                    false,
                )],
            ),
        ]
    }

    #[test]
    fn chat_messages_places_parallel_tool_images_after_all_tool_results() {
        let config = thinking_config(Protocol::OpenAiCompletions);
        let compat = thinking_compat(None, false);
        let mut conversation = parallel_tool_result_messages();
        let expected_images = json!({
            "role": "user",
            "content": [
                { "type": "image_url", "image_url": { "url": "data:image/png;base64,AQID" } },
                { "type": "image_url", "image_url": { "url": "data:image/png;base64,BAUG" } },
            ],
        });

        let request = TextRequest::new("fixture", conversation.clone());
        let messages = chat_messages(&config, &request, &compat, None).unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0]["role"], "assistant");
        assert_eq!(messages[1]["tool_call_id"], "call_1");
        assert_eq!(messages[2]["tool_call_id"], "call_2");
        assert_eq!(messages[3], expected_images);

        conversation.push(Message::new(
            MessageRole::User,
            vec![MessageBlock::text("continue")],
        ));
        let request = TextRequest::new("fixture", conversation);
        let messages = chat_messages(&config, &request, &compat, None).unwrap();
        assert_eq!(messages.len(), 5);
        assert_eq!(messages[3], expected_images);
        assert_eq!(messages[4], json!({ "role": "user", "content": "continue" }));
    }

    #[test]
    fn anthropic_messages_merges_tool_results_and_following_user_message() {
        let config = thinking_config(Protocol::AnthropicMessages);
        let mut conversation = parallel_tool_result_messages();
        conversation.push(Message::new(
            MessageRole::User,
            vec![MessageBlock::text("continue")],
        ));
        let request = TextRequest::new("fixture", conversation);
        let messages = anthropic_messages(&config, &request, None).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "assistant");
        assert_eq!(messages[1]["role"], "user");
        let content = messages[1]["content"].as_array().unwrap();
        assert_eq!(content.len(), 3);
        assert_eq!(content[0]["tool_use_id"], "call_1");
        assert_eq!(content[1]["tool_use_id"], "call_2");
        assert_eq!(content[2], json!({ "type": "text", "text": "continue" }));
    }

    #[test]
    fn responses_input_skips_empty_assistant_text_and_unmatched_thinking() {
        let config = thinking_config(Protocol::OpenAiResponses);
        let request = TextRequest::new(
            "fixture",
            vec![
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("first".to_owned())],
                ),
                Message {
                    role: MessageRole::Assistant,
                    blocks: vec![
                        MessageBlock::Text(String::new()),
                        MessageBlock::Thinking {
                            text: "orphan thought".to_owned(),
                            replay: None,
                        },
                    ],
                },
                Message::new(
                    MessageRole::User,
                    vec![MessageBlock::Text("continue".to_owned())],
                ),
            ],
        );
        let input = responses_input(&config, &request, None).unwrap();
        assert_eq!(input.len(), 2);
        assert_eq!(input[0]["role"], "user");
        assert_eq!(input[1]["role"], "user");
    }

    #[test]
    fn sensitive_header_marks_value_sensitive() {
        let value = sensitive_header_value("Bearer sk-secret-123").expect("header");
        assert!(value.is_sensitive());
    }

    #[test]
    fn bounded_append_and_block_capacity_enforce_limits() {
        let mut buffer = String::new();
        assert!(bounded_append(&mut buffer, "abcd", 4).is_ok());
        assert!(bounded_append(&mut buffer, "e", 4).is_err());
        assert!(ensure_block_capacity(MAX_ACTIVE_STREAM_BLOCKS - 1).is_ok());
        assert!(ensure_block_capacity(MAX_ACTIVE_STREAM_BLOCKS).is_err());
    }

    #[tokio::test]
    async fn bounded_sse_stream_rejects_oversized_events_and_idle_streams() {
        let oversized = futures::stream::iter(vec![Ok::<Vec<u8>, std::io::Error>(
            b"data: 1234567890".to_vec(),
        )]);
        let mut events = bounded_sse_stream(oversized, 8).eventsource();
        let error = next_event(&mut events, &CancellationToken::new(), "")
            .await
            .unwrap_err();
        assert!(matches!(error, ProviderError::BadResponse { .. }));

        let valid = futures::stream::iter(vec![
            Ok::<Vec<u8>, std::io::Error>(b"data: a\n\n".to_vec()),
            Ok::<Vec<u8>, std::io::Error>(b"data: b\n\n".to_vec()),
        ]);
        let mut events = bounded_sse_stream(valid, 16).eventsource();
        let first = next_event(&mut events, &CancellationToken::new(), "")
            .await
            .expect("first")
            .expect("event");
        assert_eq!(first.data, "a");
        let second = next_event(&mut events, &CancellationToken::new(), "")
            .await
            .expect("second")
            .expect("event");
        assert_eq!(second.data, "b");

        let stalled = futures::stream::pending::<Result<Vec<u8>, std::io::Error>>();
        let mut events = bounded_sse_stream(stalled, 16).eventsource();
        let error = next_event_with_timeout(
            &mut events,
            &CancellationToken::new(),
            "",
            Duration::from_millis(10),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ProviderError::Network { .. }));
    }

    #[tokio::test]
    async fn response_header_and_error_body_timeouts_handle_timeout_and_cancellation() {
        assert_eq!(STREAM_RESPONSE_HEADER_TIMEOUT, STREAM_IDLE_TIMEOUT);
        assert_eq!(ERROR_BODY_READ_TIMEOUT, Duration::from_secs(30));

        let err = send_request_with_timeout(
            std::future::pending::<Result<reqwest::Response, &'static str>>(),
            &CancellationToken::new(),
            Duration::from_millis(10),
            "provider",
            "model",
            "",
        )
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            ProviderError::Network { ref message } if message == "provider response header timeout"
        ));

        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let err = send_request_with_timeout(
            std::future::pending::<Result<reqwest::Response, &'static str>>(),
            &cancelled,
            Duration::from_secs(5),
            "provider",
            "model",
            "",
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ProviderError::Cancelled));

        let body = read_error_body_with_timeout(
            std::future::pending::<String>(),
            &CancellationToken::new(),
            Duration::from_millis(10),
        )
        .await
        .expect("timed out body");
        assert!(body.is_empty());

        let err = read_error_body_with_timeout(
            std::future::pending::<String>(),
            &cancelled,
            Duration::from_secs(5),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ProviderError::Cancelled));
    }

    #[test]
    fn size_bytes_without_system_excludes_system_and_counts_payload() {
        let system = "system prompt here";
        let request = TextRequest::new(
            "fixture",
            vec![Message::new(
                MessageRole::User,
                vec![
                    MessageBlock::text("hello"),
                    MessageBlock::image(MediaInput::base64(
                        "image/png",
                        "data:image/png;base64,abcd",
                    )),
                    MessageBlock::thinking(
                        "thought",
                        Some(ReasoningReplay::new(
                            "fixture",
                            Protocol::OpenAiCompletions,
                            json!({ "a": 1 }),
                        )),
                    ),
                    MessageBlock::tool_call("call", "lookup", json!({ "q": "x" })),
                    MessageBlock::tool_result(
                        "call",
                        "result",
                        vec![MediaInput::bytes("image/png", vec![1, 2, 3])],
                        true,
                    ),
                    MessageBlock::video(MediaInput::base64(
                        "video/mp4",
                        "data:video/mp4;base64,12345",
                    )),
                    MessageBlock::document(MediaInput::base64("application/pdf", "123456")),
                ],
            )],
        )
        .with_system(system)
        .with_tools(vec![ToolDefinition::new(
            "tool",
            "description",
            json!({ "type": "object" }),
        )]);

        let without_system = request_size_bytes_without_system(&request).expect("size");
        assert_eq!(without_system, 99);
        assert_eq!(
            request_size_bytes(&request).expect("size"),
            without_system + system.len() as u64
        );
    }
}
