use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use a2a::A2AError;
use a2a::AgentCard;
use a2a::Artifact;
use a2a::CancelTaskRequest;
use a2a::GetTaskRequest;
use a2a::JsonRpcId;
use a2a::JsonRpcRequest;
use a2a::JsonRpcResponse;
use a2a::Message;
use a2a::Part;
use a2a::PartContent;
use a2a::ProtocolVersion;
use a2a::Role;
use a2a::SVC_PARAM_VERSION;
use a2a::SendMessageRequest;
use a2a::SendMessageResponse;
use a2a::StreamResponse;
use a2a::Task;
use a2a::TaskArtifactUpdateEvent;
use a2a::TaskState;
use a2a::TaskStatus;
use a2a::TaskStatusUpdateEvent;
use a2a::TransportProtocol;
use a2a::TypedDetail;
use a2a::VERSION;
use a2a::error_code;
use a2a::methods;
use a2a_client::{ServiceParams, Transport};
use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use futures::stream;
use futures::stream::BoxStream;
use logging::Secret;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::OwnedMutexGuard;
use tokio::sync::mpsc;
use url::Url;

use crate::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};
use types::CancellationToken;

const CARD_BUDGET: Duration = Duration::from_secs(20);
const FINISH_BUDGET: Duration = Duration::from_secs(15);
const CARD_LIMIT_BYTES: usize = 2 * 1024 * 1024;
const CARD_URL_LIMIT: usize = 4096;
const TOKEN_LIMIT: usize = 8192;
const TEXT_LIMIT: usize = 24000;
const ID_LIMIT: usize = 512;
const AGGREGATE_LIMIT: usize = 16000;
const ARTIFACT_LIMIT: usize = 128;
const CHANNEL_CAPACITY: usize = 16;
const RUN_LIMIT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum A2aStatus {
    Completed,
    Limited,
    InputRequired,
    AuthRequired,
    Failed,
    Cancelled,
    ResultUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum A2aProgressState {
    Submitted,
    Working,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum A2aResultPart {
    Text(String),
    RemoteUrl {
        filename: Option<String>,
        url: String,
    },
    RemoteAttachment {
        filename: Option<String>,
        bytes: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct A2aCardSummary {
    name: String,
    #[serde(default)]
    description: String,
    version: String,
}

impl A2aCardSummary {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            version: version.into(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn version(&self) -> &str {
        &self.version
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct A2aTeamRecord {
    card_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_service_origin: Option<String>,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    installed_at_ms: i64,
    card: A2aCardSummary,
    #[serde(default, flatten)]
    unknown: BTreeMap<String, Value>,
}

fn enabled_by_default() -> bool {
    true
}

impl A2aTeamRecord {
    pub fn new(card_url: impl Into<String>, card: A2aCardSummary, installed_at_ms: i64) -> Self {
        Self {
            card_url: card_url.into(),
            approved_service_origin: None,
            enabled: true,
            token: None,
            installed_at_ms,
            card,
            unknown: BTreeMap::new(),
        }
    }

    pub fn with_approved_service_origin(mut self, origin: impl Into<String>) -> Self {
        self.approved_service_origin = Some(origin.into());
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    pub fn card_url(&self) -> &str {
        &self.card_url
    }

    pub fn approved_service_origin(&self) -> Option<&str> {
        self.approved_service_origin.as_deref()
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn installed_at_ms(&self) -> i64 {
        self.installed_at_ms
    }

    pub fn card(&self) -> &A2aCardSummary {
        &self.card
    }
}

impl fmt::Debug for A2aTeamRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("A2aTeamRecord")
            .field("card_url", &"[redacted]")
            .field(
                "approved_service_origin",
                &self.approved_service_origin.as_ref().map(|_| "[redacted]"),
            )
            .field("enabled", &self.enabled)
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .field("installed_at_ms", &self.installed_at_ms)
            .field("card", &self.card)
            .finish()
    }
}

impl fmt::Display for A2aTeamRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "A2aTeamRecord({})", self.card.name)
    }
}

pub struct A2aEndpoint {
    card_url: String,
    approved_service_origin: Option<String>,
    token: Option<Secret<String>>,
}

impl A2aEndpoint {
    pub fn new(card_url: impl Into<String>) -> Result<Self, ConnectorError> {
        let card_url = card_url.into();
        validate_http_url(&card_url, CARD_URL_LIMIT)?;
        Ok(Self {
            card_url,
            approved_service_origin: None,
            token: None,
        })
    }

    pub fn with_approved_service_origin(
        mut self,
        origin: impl Into<String>,
    ) -> Result<Self, ConnectorError> {
        self.approved_service_origin = Some(normalize_origin(&origin.into())?);
        Ok(self)
    }

    pub fn with_token(mut self, token: impl Into<String>) -> Result<Self, ConnectorError> {
        let token = token.into();
        let units = utf16_len(&token);
        if units == 0
            || units > TOKEN_LIMIT
            || token.chars().any(char::is_whitespace)
            || token.chars().any(char::is_control)
            || reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")).is_err()
        {
            return Err(ConnectorError::invalid_request());
        }
        self.token = Some(Secret::new(token));
        Ok(self)
    }

    pub fn card_url(&self) -> &str {
        &self.card_url
    }

    pub fn approved_service_origin(&self) -> Option<&str> {
        self.approved_service_origin.as_deref()
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    fn token_value(&self) -> Option<&str> {
        self.token.as_ref().map(|token| token.expose().as_str())
    }
}

impl fmt::Debug for A2aEndpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("A2aEndpoint")
            .field("card_url", &"[redacted]")
            .field(
                "approved_service_origin",
                &self.approved_service_origin.as_ref().map(|_| "[redacted]"),
            )
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

#[derive(Clone)]
pub struct A2aContinuation {
    task_id: Option<String>,
    context_id: Option<String>,
}

impl A2aContinuation {
    pub fn new(task_id: Option<&str>, context_id: Option<&str>) -> Result<Self, ConnectorError> {
        validate_remote_id(task_id)?;
        validate_remote_id(context_id)?;
        if task_id.is_none() && context_id.is_none() {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            task_id: task_id.map(str::to_owned),
            context_id: context_id.map(str::to_owned),
        })
    }

    pub fn task_id(&self) -> Option<&str> {
        self.task_id.as_deref()
    }

    pub fn context_id(&self) -> Option<&str> {
        self.context_id.as_deref()
    }

    fn from_known(task_id: Option<String>, context_id: Option<String>) -> Option<Self> {
        let task_id = task_id.filter(|id| valid_remote_id(id));
        let context_id = context_id.filter(|id| valid_remote_id(id));
        if task_id.is_none() && context_id.is_none() {
            return None;
        }
        Some(Self {
            task_id,
            context_id,
        })
    }
}

impl fmt::Debug for A2aContinuation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("A2aContinuation")
            .field("task_id", &self.task_id.as_ref().map(|_| "[redacted]"))
            .field(
                "context_id",
                &self.context_id.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}

#[derive(Clone)]
pub struct A2aRunInput {
    text: String,
    continuation: Option<A2aContinuation>,
}

impl A2aRunInput {
    pub fn new(text: &str) -> Result<Self, ConnectorError> {
        let text = text.trim();
        let units = utf16_len(text);
        if units == 0 || units > TEXT_LIMIT {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            text: text.to_owned(),
            continuation: None,
        })
    }

    pub fn with_continuation(mut self, continuation: A2aContinuation) -> Self {
        self.continuation = Some(continuation);
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn continuation(&self) -> Option<&A2aContinuation> {
        self.continuation.as_ref()
    }
}

impl fmt::Debug for A2aRunInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("A2aRunInput")
            .field("text", &"[redacted]")
            .field("continuation", &self.continuation)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct A2aProgress {
    state: A2aProgressState,
    parts: Vec<A2aResultPart>,
}

impl A2aProgress {
    pub fn state(&self) -> A2aProgressState {
        self.state
    }

    pub fn parts(&self) -> &[A2aResultPart] {
        &self.parts
    }
}

#[derive(Clone, Debug)]
pub struct A2aOutcome {
    status: A2aStatus,
    continuation: Option<A2aContinuation>,
    parts: Vec<A2aResultPart>,
    truncated: bool,
    error: Option<ConnectorError>,
}

impl A2aOutcome {
    pub fn status(&self) -> A2aStatus {
        self.status
    }

    pub fn continuation(&self) -> Option<&A2aContinuation> {
        self.continuation.as_ref()
    }

    pub fn parts(&self) -> &[A2aResultPart] {
        &self.parts
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn error(&self) -> Option<&ConnectorError> {
        self.error.as_ref()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum A2aEvent {
    Identified(A2aContinuation),
    Progress(A2aProgress),
    Finished(A2aOutcome),
}

pub struct A2aRun {
    receiver: mpsc::Receiver<A2aEvent>,
    finished: bool,
}

impl A2aRun {
    pub async fn next(&mut self) -> Option<A2aEvent> {
        if self.finished {
            return None;
        }
        let event = self.receiver.recv().await?;
        if matches!(&event, A2aEvent::Finished(_)) {
            self.finished = true;
        }
        Some(event)
    }
}

pub struct A2aConnection {
    http: reqwest::Client,
    card: A2aCardSummary,
    endpoint: String,
    binding: Binding,
    tenant: Option<String>,
    token: Option<Arc<str>>,
    forward_token: bool,
    streaming: bool,
    admission: Arc<Admission>,
    degraded: Arc<AtomicBool>,
}

impl A2aConnection {
    pub fn card(&self) -> &A2aCardSummary {
        &self.card
    }

    pub fn run(
        &self,
        input: A2aRunInput,
        request: RequestContext,
    ) -> Result<A2aRun, ConnectorError> {
        let admission_key = input.continuation().and_then(|continuation| {
            continuation
                .task_id()
                .map(|id| format!("t\u{0}{id}"))
                .or_else(|| continuation.context_id().map(|id| format!("c\u{0}{id}")))
        });
        let spec = RunSpec {
            http: self.http.clone(),
            endpoint: self.endpoint.clone(),
            binding: self.binding,
            tenant: self.tenant.clone(),
            token: self.token.clone(),
            forward_token: self.forward_token,
            streaming: self.streaming,
            admission: self.admission.clone(),
            admission_key,
            degraded: self.degraded.clone(),
            input,
            deadline: request.deadline(),
            cancel: request.cancellation().clone(),
        };
        let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
        let handle =
            tokio::runtime::Handle::try_current().map_err(|_| ConnectorError::unsupported())?;
        handle.spawn(async move {
            if let Some(outcome) = execute(spec, &sender).await
                && sender.send(A2aEvent::Finished(outcome)).await.is_err()
            {
                logging::debug!("connectors.a2a_run_receiver_dropped_before_final_event");
            }
        });
        Ok(A2aRun {
            receiver,
            finished: false,
        })
    }
}

pub struct A2aClient {
    http: reqwest::Client,
    degraded: Arc<AtomicBool>,
}

impl A2aClient {
    pub fn new() -> Result<Self, ConnectorError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                attempt.error("redirects are not allowed")
            }))
            .retry(reqwest::retry::never())
            .no_proxy()
            .build()
            .map_err(|_| ConnectorError::connection_failed())?;
        Ok(Self {
            http,
            degraded: Arc::new(AtomicBool::new(false)),
        })
    }

    pub async fn connect(
        &self,
        endpoint: &A2aEndpoint,
        request: RequestContext,
    ) -> Result<A2aConnection, ConnectorError> {
        let started = Instant::now();
        let deadline = request.deadline().min(started + CARD_BUDGET);
        let fetched = wait(
            fetch_card(&self.http, endpoint),
            deadline,
            request.cancellation(),
        )
        .await;
        let card = match fetched {
            Ok(Ok(card)) => card,
            Ok(Err(error)) => {
                note_degradation(&self.degraded, error.kind());
                return Err(error);
            }
            Err(WaitError::Cancelled) => return Err(ConnectorError::cancelled()),
            Err(WaitError::Timeout) => return Err(ConnectorError::timeout()),
        };
        if request.cancellation().is_cancelled() {
            return Err(ConnectorError::cancelled());
        }
        if Instant::now() >= deadline {
            return Err(ConnectorError::timeout());
        }
        let card_url =
            Url::parse(endpoint.card_url()).map_err(|_| ConnectorError::invalid_request())?;
        let selected = select_interface(&card, &card_url, endpoint)?;
        let interface_count = card.supported_interfaces.len();
        let summary = A2aCardSummary::new(card.name, card.description, card.version);
        logging::debug!(
            binding = selected.binding.label(),
            count = interface_count,
            duration_ms = millis(started.elapsed()),
            status = "completed",
            operation = "card",
            "connectors.a2a_card_fetched"
        );
        logging::info!(
            count = card.supported_interfaces.len(),
            binding = selected.binding.label(),
            "connectors.a2a_connection_ready"
        );
        Ok(A2aConnection {
            http: self.http.clone(),
            card: summary,
            endpoint: selected.url,
            binding: selected.binding,
            tenant: selected.tenant,
            token: endpoint.token_value().map(Arc::<str>::from),
            forward_token: selected.forward_token,
            streaming: card.capabilities.streaming.unwrap_or(false),
            admission: Arc::new(Admission::default()),
            degraded: self.degraded.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    JsonRpc,
    Rest,
}

impl Binding {
    fn parse(value: &TransportProtocol) -> Option<Self> {
        if value.eq_ignore_ascii_case(a2a::TRANSPORT_PROTOCOL_JSONRPC)
            || value.eq_ignore_ascii_case("JSON-RPC")
        {
            Some(Self::JsonRpc)
        } else if value.eq_ignore_ascii_case(a2a::TRANSPORT_PROTOCOL_HTTP_JSON)
            || value.eq_ignore_ascii_case("HTTP_JSON")
            || value.eq_ignore_ascii_case("REST")
        {
            Some(Self::Rest)
        } else {
            None
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::JsonRpc => "jsonrpc",
            Self::Rest => "rest",
        }
    }
}

pub struct BoundedA2aTransport {
    http: reqwest::Client,
    endpoint: String,
    binding: Binding,
    oversized: Arc<AtomicBool>,
}

impl BoundedA2aTransport {
    pub fn json_rpc(http: reqwest::Client, endpoint: impl Into<String>) -> Self {
        Self {
            http,
            endpoint: endpoint.into(),
            binding: Binding::JsonRpc,
            oversized: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn rest(http: reqwest::Client, endpoint: impl Into<String>) -> Self {
        Self {
            http,
            endpoint: endpoint.into().trim_end_matches('/').to_owned(),
            binding: Binding::Rest,
            oversized: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_oversized(&self) -> bool {
        self.oversized.load(Ordering::Relaxed)
    }

    fn params(
        &self,
        mut builder: reqwest::RequestBuilder,
        params: &ServiceParams,
    ) -> reqwest::RequestBuilder {
        for (name, values) in params {
            for value in values {
                builder = builder.header(name, value);
            }
        }
        builder
    }

    fn tenant_path(tenant: Option<&str>, path: &str) -> String {
        match tenant {
            Some(tenant) if !tenant.is_empty() => format!("/{}{}", encode_segment(tenant), path),
            _ => path.to_owned(),
        }
    }

    fn rest_url(&self, path: &str) -> String {
        format!("{}{}", self.endpoint, path)
    }

    async fn read_response(
        &self,
        response: reqwest::Response,
        event: usize,
    ) -> Result<Vec<u8>, A2AError> {
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| A2AError::internal("failed to read response body"))?;
            let total = body.len().saturating_add(chunk.len());
            if total > RUN_LIMIT_BYTES {
                self.mark_oversized(event, total);
                return Err(limit_error());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    fn mark_oversized(&self, event: usize, bytes: usize) {
        self.oversized.store(true, Ordering::Relaxed);
        logging::warn!(
            error.code = %ConnectorErrorCode::TooLarge,
            event,
            bytes,
            "connectors.a2a_response_limit_exceeded"
        );
    }

    async fn rpc_call(
        &self,
        params: &ServiceParams,
        method: &str,
        payload: Value,
    ) -> Result<Value, A2AError> {
        let id = JsonRpcId::String(uuid::Uuid::new_v4().to_string());
        let envelope = JsonRpcRequest::new(id.clone(), method, Some(payload));
        let builder = self
            .params(self.http.post(&self.endpoint), params)
            .json(&envelope);
        let response = builder
            .send()
            .await
            .map_err(|_| A2AError::internal("HTTP request failed"))?;
        let status = response.status();
        let body = self.read_response(response, 0).await?;
        let text =
            std::str::from_utf8(&body).map_err(|_| A2AError::internal("response was not UTF-8"))?;
        let parsed = serde_json::from_str::<JsonRpcResponse>(text).map_err(|_| {
            A2AError::internal(format!(
                "HTTP {status} response was not a JSON-RPC envelope"
            ))
        })?;
        validate_response_id(&parsed, &id)?;
        if let Some(error) = parsed.error {
            return Err(jsonrpc_error(error));
        }
        parsed
            .result
            .ok_or_else(|| A2AError::internal("JSON-RPC response missing result"))
    }

    async fn rest_call(&self, builder: reqwest::RequestBuilder) -> Result<Value, A2AError> {
        let response = builder
            .send()
            .await
            .map_err(|_| A2AError::internal("HTTP request failed"))?;
        let status = response.status();
        let body = self.read_response(response, 0).await?;
        if !status.is_success() {
            return Err(
                rest_error(&body).unwrap_or_else(|| A2AError::internal(format!("HTTP {status}")))
            );
        }
        serde_json::from_slice(&body).map_err(|_| A2AError::internal("response was not JSON"))
    }

    fn stream_events(
        &self,
        stream: impl futures::Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
        expected_id: Option<JsonRpcId>,
    ) -> BoxStream<'static, Result<StreamResponse, A2AError>> {
        struct State {
            source: Option<BoxStream<'static, Result<Bytes, reqwest::Error>>>,
            buffer: Vec<u8>,
            search: usize,
            total_bytes: usize,
            pending: VecDeque<Result<StreamResponse, A2AError>>,
            event: usize,
            binding: Binding,
            expected_id: Option<JsonRpcId>,
            oversized: Arc<AtomicBool>,
            done: bool,
        }
        let state = State {
            source: Some(stream.boxed()),
            buffer: Vec::new(),
            search: 0,
            total_bytes: 0,
            pending: VecDeque::new(),
            event: 0,
            binding: self.binding,
            expected_id,
            oversized: self.oversized.clone(),
            done: false,
        };
        Box::pin(stream::unfold(state, |mut state| async move {
            loop {
                if let Some(item) = state.pending.pop_front() {
                    return Some((item, state));
                }
                if state.done {
                    return None;
                }
                let source = state.source.as_mut()?;
                match source.next().await {
                    Some(Ok(chunk)) => {
                        let next_total = state.total_bytes.checked_add(chunk.len());
                        let next_len = state.buffer.len().checked_add(chunk.len());
                        if next_total.is_none_or(|len| len > RUN_LIMIT_BYTES)
                            || next_len.is_none_or(|len| len > RUN_LIMIT_BYTES)
                        {
                            mark_event_oversized(
                                &state.oversized,
                                state.event,
                                next_total.or(next_len).unwrap_or(usize::MAX),
                            );
                            state.source = None;
                            state.done = true;
                            state.pending.push_back(Err(limit_error()));
                            continue;
                        }
                        state.total_bytes = next_total.unwrap_or(RUN_LIMIT_BYTES);
                        state.buffer.extend_from_slice(&chunk);
                        while let Some((start, end)) =
                            event_boundary(&state.buffer, &mut state.search)
                        {
                            let event: Vec<u8> = state.buffer.drain(..end).collect();
                            state.search = 0;
                            let index = state.event;
                            state.event += 1;
                            if start > RUN_LIMIT_BYTES {
                                mark_event_oversized(&state.oversized, index, start);
                                state.source = None;
                                state.done = true;
                                state.pending.push_back(Err(limit_error()));
                                break;
                            }
                            if let Some(item) = parse_event(
                                &event[..start],
                                state.binding,
                                state.expected_id.as_ref(),
                            ) {
                                state.pending.push_back(item);
                            }
                        }
                        if !state.done && state.buffer.len() > RUN_LIMIT_BYTES {
                            mark_event_oversized(&state.oversized, state.event, state.buffer.len());
                            state.source = None;
                            state.done = true;
                            state.pending.push_back(Err(limit_error()));
                        }
                    }
                    Some(Err(_)) => {
                        state.source = None;
                        state.done = true;
                        state
                            .pending
                            .push_back(Err(A2AError::internal("SSE stream failed")));
                    }
                    None => {
                        state.source = None;
                        state.done = true;
                        let tail = std::mem::take(&mut state.buffer);
                        if !tail.is_empty()
                            && let Some(item) =
                                parse_tail(&tail, state.binding, state.expected_id.as_ref())
                        {
                            state.pending.push_back(item);
                        }
                    }
                }
            }
        }))
    }
}

fn mark_event_oversized(flag: &AtomicBool, event: usize, bytes: usize) {
    flag.store(true, Ordering::Relaxed);
    logging::warn!(
        error.code = %ConnectorErrorCode::TooLarge,
        event,
        bytes,
        "connectors.a2a_event_limit_exceeded"
    );
}

fn limit_error() -> A2AError {
    A2AError::internal("response exceeds the 8 MiB limit")
}

fn encode_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

fn event_boundary(buffer: &[u8], search: &mut usize) -> Option<(usize, usize)> {
    let mut index = (*search).min(buffer.len().saturating_sub(1));
    while index + 1 < buffer.len() {
        if buffer[index] == b'\n' && buffer[index + 1] == b'\n' {
            return Some((index, index + 2));
        }
        if buffer[index] == b'\r' && buffer[index + 1] == b'\r' {
            return Some((index, index + 2));
        }
        if buffer[index] == b'\r'
            && buffer.get(index + 1) == Some(&b'\n')
            && buffer.get(index + 2) == Some(&b'\r')
            && buffer.get(index + 3) == Some(&b'\n')
        {
            return Some((index, index + 4));
        }
        index += 1;
    }
    *search = buffer.len().saturating_sub(3);
    None
}

fn sse_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' {
            lines.push(&text[start..index]);
            if bytes.get(index + 1) == Some(&b'\n') {
                index += 2;
            } else {
                index += 1;
            }
            start = index;
        } else if bytes[index] == b'\n' {
            lines.push(&text[start..index]);
            index += 1;
            start = index;
        } else {
            index += 1;
        }
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn event_data(event: &[u8]) -> Result<Option<String>, A2AError> {
    let text =
        std::str::from_utf8(event).map_err(|_| A2AError::internal("SSE event was not UTF-8"))?;
    let mut data = String::new();
    for line in sse_lines(text) {
        if let Some(value) = line.strip_prefix("data: ") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value);
        } else if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value);
        }
    }
    if data.is_empty() {
        Ok(None)
    } else {
        Ok(Some(data))
    }
}

fn parse_event(
    event: &[u8],
    binding: Binding,
    expected_id: Option<&JsonRpcId>,
) -> Option<Result<StreamResponse, A2AError>> {
    let data = match event_data(event) {
        Ok(Some(data)) => data,
        Ok(None) => return None,
        Err(error) => return Some(Err(error)),
    };
    Some(match binding {
        Binding::JsonRpc => jsonrpc_event(&data, expected_id),
        Binding::Rest => rest_event(&data),
    })
}

fn parse_tail(
    tail: &[u8],
    binding: Binding,
    expected_id: Option<&JsonRpcId>,
) -> Option<Result<StreamResponse, A2AError>> {
    let text = match std::str::from_utf8(tail) {
        Ok(text) => text,
        Err(_) => return Some(Err(A2AError::internal("SSE tail was not UTF-8"))),
    };
    if text.trim().is_empty() {
        return None;
    }
    if sse_lines(text)
        .into_iter()
        .any(|line| line.starts_with("data:"))
    {
        return parse_event(tail, binding, expected_id);
    }
    match binding {
        Binding::JsonRpc => Some(jsonrpc_event(text, expected_id)),
        Binding::Rest => Some(rest_event(text)),
    }
}

fn jsonrpc_event(data: &str, expected_id: Option<&JsonRpcId>) -> Result<StreamResponse, A2AError> {
    let Ok(response) = serde_json::from_str::<JsonRpcResponse>(data) else {
        return serde_json::from_str::<StreamResponse>(data)
            .map_err(|_| A2AError::internal("SSE event was not an A2A response"));
    };
    if let Some(expected) = expected_id {
        validate_response_id(&response, expected)?;
    }
    if let Some(error) = response.error {
        return Err(jsonrpc_error(error));
    }
    let result = response
        .result
        .ok_or_else(|| A2AError::internal("JSON-RPC response missing result"))?;
    serde_json::from_value::<StreamResponse>(result)
        .map_err(|_| A2AError::internal("SSE event was not an A2A response"))
}

fn rest_event(data: &str) -> Result<StreamResponse, A2AError> {
    if let Some(error) = rest_error(data.as_bytes()) {
        return Err(error);
    }
    serde_json::from_str::<StreamResponse>(data)
        .map_err(|_| A2AError::internal("SSE event was not an A2A response"))
}

#[derive(Deserialize)]
struct RestErrorEnvelope {
    error: RestErrorBody,
}

#[derive(Deserialize)]
struct RestErrorBody {
    #[serde(default)]
    message: String,
    #[serde(default)]
    details: Vec<TypedDetail>,
}

fn rest_error(body: &[u8]) -> Option<A2AError> {
    let envelope = serde_json::from_slice::<RestErrorEnvelope>(body).ok()?;
    Some(a2a::a2a_error_from_details(
        error_code::INTERNAL_ERROR,
        envelope.error.message,
        envelope.error.details,
    ))
}

fn validate_response_id(response: &JsonRpcResponse, expected: &JsonRpcId) -> Result<(), A2AError> {
    if response.id == *expected || (response.id == JsonRpcId::Null && response.error.is_some()) {
        return Ok(());
    }
    Err(A2AError::new(
        error_code::INVALID_AGENT_RESPONSE,
        "JSON-RPC response ID mismatch",
    ))
}

fn jsonrpc_error(error: a2a::JsonRpcError) -> A2AError {
    let details = error
        .data
        .and_then(|data| match data {
            Value::Array(values) => Some(values),
            _ => None,
        })
        .map(|values| {
            values
                .into_iter()
                .filter_map(|value| serde_json::from_value::<TypedDetail>(value).ok())
                .collect()
        })
        .unwrap_or_default();
    a2a::a2a_error_from_details(error.code, error.message, details)
}

#[async_trait]
impl Transport for BoundedA2aTransport {
    async fn send_message(
        &self,
        params: &ServiceParams,
        request: &SendMessageRequest,
    ) -> Result<SendMessageResponse, A2AError> {
        match self.binding {
            Binding::JsonRpc => {
                let payload = serde_json::to_value(request)
                    .map_err(|_| A2AError::internal("failed to serialize request"))?;
                let value = self
                    .rpc_call(params, methods::SEND_MESSAGE, payload)
                    .await?;
                serde_json::from_value(value)
                    .map_err(|_| A2AError::internal("response was not a send message result"))
            }
            Binding::Rest => {
                let path = Self::tenant_path(request.tenant.as_deref(), "/message:send");
                let builder = self
                    .params(self.http.post(self.rest_url(&path)), params)
                    .json(request);
                let value = self.rest_call(builder).await?;
                serde_json::from_value(value)
                    .map_err(|_| A2AError::internal("response was not a send message result"))
            }
        }
    }

    async fn send_streaming_message(
        &self,
        params: &ServiceParams,
        request: &SendMessageRequest,
    ) -> Result<BoxStream<'static, Result<StreamResponse, A2AError>>, A2AError> {
        match self.binding {
            Binding::JsonRpc => {
                let id = JsonRpcId::String(uuid::Uuid::new_v4().to_string());
                let payload = serde_json::to_value(request)
                    .map_err(|_| A2AError::internal("failed to serialize request"))?;
                let envelope =
                    JsonRpcRequest::new(id.clone(), methods::SEND_STREAMING_MESSAGE, Some(payload));
                let builder = self
                    .params(self.http.post(&self.endpoint), params)
                    .header(reqwest::header::ACCEPT, "text/event-stream")
                    .json(&envelope);
                let response = builder
                    .send()
                    .await
                    .map_err(|_| A2AError::internal("HTTP request failed"))?;
                let status = response.status();
                let is_event_stream = status.is_success()
                    && response
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .map(|value| value.as_bytes().starts_with(b"text/event-stream"))
                        .unwrap_or(true);
                if is_event_stream {
                    return Ok(self.stream_events(response.bytes_stream(), Some(id)));
                }
                let body = self.read_response(response, 0).await?;
                let text = std::str::from_utf8(&body)
                    .map_err(|_| A2AError::internal("response was not UTF-8"))?;
                let parsed = serde_json::from_str::<JsonRpcResponse>(text).map_err(|_| {
                    A2AError::internal(format!(
                        "HTTP {status} response was not a JSON-RPC envelope"
                    ))
                })?;
                validate_response_id(&parsed, &id)?;
                match parsed.error {
                    Some(error) => Err(jsonrpc_error(error)),
                    None => Err(A2AError::internal(
                        "expected a streaming response but received a single result",
                    )),
                }
            }
            Binding::Rest => {
                let path = Self::tenant_path(request.tenant.as_deref(), "/message:stream");
                let builder = self
                    .params(self.http.post(self.rest_url(&path)), params)
                    .header(reqwest::header::ACCEPT, "text/event-stream")
                    .json(request);
                let response = builder
                    .send()
                    .await
                    .map_err(|_| A2AError::internal("HTTP request failed"))?;
                if !response.status().is_success() {
                    let status = response.status();
                    let body = self.read_response(response, 0).await?;
                    return Err(rest_error(&body)
                        .unwrap_or_else(|| A2AError::internal(format!("HTTP {status}"))));
                }
                Ok(self.stream_events(response.bytes_stream(), None))
            }
        }
    }

    async fn get_task(
        &self,
        params: &ServiceParams,
        request: &GetTaskRequest,
    ) -> Result<Task, A2AError> {
        match self.binding {
            Binding::JsonRpc => {
                let payload = serde_json::to_value(request)
                    .map_err(|_| A2AError::internal("failed to serialize request"))?;
                let value = self.rpc_call(params, methods::GET_TASK, payload).await?;
                serde_json::from_value(value)
                    .map_err(|_| A2AError::internal("response was not a task"))
            }
            Binding::Rest => {
                let path = Self::tenant_path(
                    request.tenant.as_deref(),
                    &format!("/tasks/{}", encode_segment(&request.id)),
                );
                let mut builder = self.params(self.http.get(self.rest_url(&path)), params);
                if let Some(history_length) = request.history_length {
                    builder = builder.query(&[("historyLength", history_length)]);
                }
                let value = self.rest_call(builder).await?;
                serde_json::from_value(value)
                    .map_err(|_| A2AError::internal("response was not a task"))
            }
        }
    }

    async fn cancel_task(
        &self,
        params: &ServiceParams,
        request: &CancelTaskRequest,
    ) -> Result<Task, A2AError> {
        match self.binding {
            Binding::JsonRpc => {
                let payload = serde_json::to_value(request)
                    .map_err(|_| A2AError::internal("failed to serialize request"))?;
                let value = self.rpc_call(params, methods::CANCEL_TASK, payload).await?;
                serde_json::from_value(value)
                    .map_err(|_| A2AError::internal("response was not a task"))
            }
            Binding::Rest => {
                let path = Self::tenant_path(
                    request.tenant.as_deref(),
                    &format!("/tasks/{}:cancel", encode_segment(&request.id)),
                );
                let builder = self
                    .params(self.http.post(self.rest_url(&path)), params)
                    .json(request);
                let value = self.rest_call(builder).await?;
                serde_json::from_value(value)
                    .map_err(|_| A2AError::internal("response was not a task"))
            }
        }
    }

    async fn list_tasks(
        &self,
        _params: &ServiceParams,
        _request: &a2a::ListTasksRequest,
    ) -> Result<a2a::ListTasksResponse, A2AError> {
        Err(A2AError::unsupported_operation(
            "list_tasks is not supported",
        ))
    }

    async fn subscribe_to_task(
        &self,
        _params: &ServiceParams,
        _request: &a2a::SubscribeToTaskRequest,
    ) -> Result<BoxStream<'static, Result<StreamResponse, A2AError>>, A2AError> {
        Err(A2AError::unsupported_operation(
            "subscribe_to_task is not supported",
        ))
    }

    async fn create_push_config(
        &self,
        _params: &ServiceParams,
        _request: &a2a::TaskPushNotificationConfig,
    ) -> Result<a2a::TaskPushNotificationConfig, A2AError> {
        Err(A2AError::unsupported_operation(
            "create_push_config is not supported",
        ))
    }

    async fn get_push_config(
        &self,
        _params: &ServiceParams,
        _request: &a2a::GetTaskPushNotificationConfigRequest,
    ) -> Result<a2a::TaskPushNotificationConfig, A2AError> {
        Err(A2AError::unsupported_operation(
            "get_push_config is not supported",
        ))
    }

    async fn list_push_configs(
        &self,
        _params: &ServiceParams,
        _request: &a2a::ListTaskPushNotificationConfigsRequest,
    ) -> Result<a2a::ListTaskPushNotificationConfigsResponse, A2AError> {
        Err(A2AError::unsupported_operation(
            "list_push_configs is not supported",
        ))
    }

    async fn delete_push_config(
        &self,
        _params: &ServiceParams,
        _request: &a2a::DeleteTaskPushNotificationConfigRequest,
    ) -> Result<(), A2AError> {
        Err(A2AError::unsupported_operation(
            "delete_push_config is not supported",
        ))
    }

    async fn get_extended_agent_card(
        &self,
        _params: &ServiceParams,
        _request: &a2a::GetExtendedAgentCardRequest,
    ) -> Result<AgentCard, A2AError> {
        Err(A2AError::unsupported_operation(
            "get_extended_agent_card is not supported",
        ))
    }

    async fn destroy(&self) -> Result<(), A2AError> {
        Err(A2AError::unsupported_operation("destroy is not supported"))
    }
}

struct SelectedInterface {
    url: String,
    binding: Binding,
    tenant: Option<String>,
    forward_token: bool,
}

fn select_interface(
    card: &AgentCard,
    card_url: &Url,
    endpoint: &A2aEndpoint,
) -> Result<SelectedInterface, ConnectorError> {
    let card_origin = card_url.origin().ascii_serialization();
    let approved = endpoint.approved_service_origin();
    let mut blocked = false;
    for interface in &card.supported_interfaces {
        let Some(binding) = Binding::parse(&interface.protocol_binding) else {
            continue;
        };
        if !protocol_major_is_one(&interface.protocol_version) {
            continue;
        }
        let Ok(url) = validate_http_url(&interface.url, CARD_URL_LIMIT) else {
            continue;
        };
        let origin = url.origin().ascii_serialization();
        let same_origin = origin == card_origin;
        if !same_origin && approved != Some(origin.as_str()) {
            blocked = true;
            continue;
        }
        return Ok(SelectedInterface {
            url: interface.url.clone(),
            binding,
            tenant: interface.tenant.clone().filter(|tenant| !tenant.is_empty()),
            forward_token: same_origin,
        });
    }
    if blocked {
        Err(ConnectorError::permission_denied())
    } else {
        Err(ConnectorError::new(
            ConnectorErrorCode::A2aInterfaceUnsupported,
        ))
    }
}

async fn fetch_card(
    http: &reqwest::Client,
    endpoint: &A2aEndpoint,
) -> Result<AgentCard, ConnectorError> {
    let mut request = http
        .get(endpoint.card_url())
        .header(SVC_PARAM_VERSION, VERSION)
        .header("Accept", "application/json");
    if let Some(token) = endpoint.token_value() {
        request = request.bearer_auth(token);
    }
    let response = request
        .send()
        .await
        .map_err(|_| ConnectorError::connection_failed())?;
    if response.status().is_redirection() {
        return Err(ConnectorError::connection_failed());
    }
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(ConnectorError::permission_denied());
    }
    if !response.status().is_success() {
        return Err(ConnectorError::connection_failed());
    }
    let bytes = read_bounded(response, CARD_LIMIT_BYTES).await?;
    serde_json::from_slice::<AgentCard>(&bytes).map_err(|_| ConnectorError::protocol_error())
}

async fn read_bounded(
    response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ConnectorError> {
    let mut stream = response.bytes_stream();
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ConnectorError::connection_failed())?;
        if body.len() + chunk.len() > limit {
            return Err(ConnectorError::too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn validate_http_url(value: &str, max_utf16: usize) -> Result<Url, ConnectorError> {
    if utf16_len(value) > max_utf16 {
        return Err(ConnectorError::invalid_request());
    }
    let url = Url::parse(value).map_err(|_| ConnectorError::invalid_request())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(ConnectorError::invalid_request());
    }
    Ok(url)
}

fn normalize_origin(value: &str) -> Result<String, ConnectorError> {
    let url = validate_http_url(value, CARD_URL_LIMIT)?;
    if !url.path().eq("/") || url.query().is_some() {
        return Err(ConnectorError::invalid_request());
    }
    Ok(url.origin().ascii_serialization())
}

fn protocol_major_is_one(version: &ProtocolVersion) -> bool {
    version.split('.').next().is_some_and(|major| major == "1")
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn validate_remote_id(value: Option<&str>) -> Result<(), ConnectorError> {
    if let Some(id) = value {
        let units = utf16_len(id);
        if units == 0 || units > ID_LIMIT {
            return Err(ConnectorError::invalid_request());
        }
    }
    Ok(())
}

fn valid_remote_id(value: &str) -> bool {
    let units = utf16_len(value);
    units > 0 && units <= ID_LIMIT
}

enum WaitError {
    Cancelled,
    Timeout,
}

async fn wait<F: Future>(
    future: F,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<F::Output, WaitError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(WaitError::Cancelled),
        _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => Err(WaitError::Timeout),
        output = future => Ok(output),
    }
}

fn note_degradation(flag: &AtomicBool, code: ConnectorErrorCode) {
    if !flag.swap(true, Ordering::Relaxed) {
        logging::warn!(error.code = %code, "connectors.a2a_degraded");
    }
}

#[derive(Default)]
struct Admission {
    locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
}

impl Admission {
    fn lock_for(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = locks.get(key).and_then(Weak::upgrade) {
            return existing;
        }
        locks.retain(|_, weak| weak.strong_count() > 0);
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert(key.to_owned(), Arc::downgrade(&lock));
        lock
    }
}

struct RunSpec {
    http: reqwest::Client,
    endpoint: String,
    binding: Binding,
    tenant: Option<String>,
    token: Option<Arc<str>>,
    forward_token: bool,
    streaming: bool,
    admission: Arc<Admission>,
    admission_key: Option<String>,
    degraded: Arc<AtomicBool>,
    input: A2aRunInput,
    deadline: Instant,
    cancel: CancellationToken,
}

#[derive(Clone)]
enum StoredContent {
    Text(String),
    Data(Value),
    Url(String),
    Raw(u64),
}

#[derive(Clone)]
struct StoredPart {
    content: StoredContent,
    filename: Option<String>,
}

struct StoredArtifact {
    id: String,
    parts: Vec<StoredPart>,
}

const MAX_PROJECTION_PARTS: usize = ARTIFACT_LIMIT * 16;

fn stored_part_bytes(part: &StoredPart) -> usize {
    let name_len = part.filename.as_ref().map_or(0, String::len);
    let content_len = match &part.content {
        StoredContent::Text(text) => text.len(),
        StoredContent::Data(value) => value.to_string().len(),
        StoredContent::Url(url) => url.len(),
        StoredContent::Raw(_) => 8,
    };
    name_len.saturating_add(content_len)
}

struct Projection {
    task_id: Option<String>,
    context_id: Option<String>,
    artifacts: Vec<StoredArtifact>,
    total_parts: usize,
    total_bytes: usize,
    text: Vec<StoredPart>,
    status_parts: Vec<StoredPart>,
    state: Option<TaskState>,
    direct_reply: bool,
    announced: bool,
    announce: bool,
    truncated: bool,
}

impl Projection {
    fn new(continuation: Option<&A2aContinuation>) -> Self {
        Self {
            task_id: continuation.and_then(|value| value.task_id().map(str::to_owned)),
            context_id: continuation.and_then(|value| value.context_id().map(str::to_owned)),
            artifacts: Vec::new(),
            total_parts: 0,
            total_bytes: 0,
            text: Vec::new(),
            status_parts: Vec::new(),
            state: None,
            direct_reply: false,
            announced: false,
            announce: false,
            truncated: false,
        }
    }

    fn identify(
        &mut self,
        task_id: Option<&str>,
        context_id: Option<&str>,
    ) -> Result<(), ConnectorError> {
        let task_id = task_id.filter(|value| !value.is_empty());
        let context_id = context_id.filter(|value| !value.is_empty());
        let mut changed = false;
        if let Some(value) = task_id {
            match &self.task_id {
                Some(known) if known != value => {
                    return Err(ConnectorError::new(ConnectorErrorCode::A2aIdentityMismatch));
                }
                Some(_) => {}
                None => {
                    self.task_id = Some(value.to_owned());
                    changed = true;
                }
            }
        }
        if let Some(value) = context_id {
            match &self.context_id {
                Some(known) if known != value => {
                    return Err(ConnectorError::new(ConnectorErrorCode::A2aIdentityMismatch));
                }
                Some(_) => {}
                None => {
                    self.context_id = Some(value.to_owned());
                    changed = true;
                }
            }
        }
        if changed && !self.announced {
            self.announced = true;
            self.announce = true;
        }
        Ok(())
    }

    fn take_announcement(&mut self) -> Option<A2aContinuation> {
        if !self.announce {
            return None;
        }
        self.announce = false;
        A2aContinuation::from_known(self.task_id.clone(), self.context_id.clone())
    }

    fn apply_task(&mut self, task: &Task) -> Result<Option<A2aStatus>, ConnectorError> {
        self.identify(Some(task.id.as_str()), Some(task.context_id.as_str()))?;
        self.artifacts.clear();
        self.total_parts = 0;
        self.total_bytes = 0;
        if let Some(artifacts) = &task.artifacts {
            for artifact in artifacts {
                self.upsert_artifact(artifact, false);
            }
        }
        self.text = task
            .history
            .as_deref()
            .and_then(|history| {
                history
                    .iter()
                    .rev()
                    .find(|message| message.role == Role::Agent)
            })
            .map(|message| message.parts.iter().map(stored_part).collect())
            .unwrap_or_default();
        self.apply_status(&task.status);
        Ok(self.settled())
    }

    fn apply_message(&mut self, message: &Message) -> Result<Option<A2aStatus>, ConnectorError> {
        self.identify(message.task_id.as_deref(), message.context_id.as_deref())?;
        self.text = message.parts.iter().map(stored_part).collect();
        self.status_parts.clear();
        self.state = None;
        self.direct_reply = true;
        Ok(self.settled())
    }

    fn apply_status_update(
        &mut self,
        event: &TaskStatusUpdateEvent,
    ) -> Result<Option<A2aStatus>, ConnectorError> {
        self.identify(
            Some(event.task_id.as_str()),
            Some(event.context_id.as_str()),
        )?;
        self.apply_status(&event.status);
        Ok(self.settled())
    }

    fn apply_artifact_update(
        &mut self,
        event: &TaskArtifactUpdateEvent,
    ) -> Result<(), ConnectorError> {
        self.identify(
            Some(event.task_id.as_str()),
            Some(event.context_id.as_str()),
        )?;
        self.upsert_artifact(&event.artifact, event.append.unwrap_or(false));
        Ok(())
    }

    fn apply_status(&mut self, status: &TaskStatus) {
        self.state = Some(status.state.clone());
        self.status_parts = status
            .message
            .as_ref()
            .map(|message| message.parts.iter().map(stored_part).collect())
            .unwrap_or_default();
        if status.message.is_some() {
            self.text = self.status_parts.clone();
        }
    }

    fn upsert_artifact(&mut self, artifact: &Artifact, append: bool) {
        let parts = artifact.parts.iter().map(stored_part).collect::<Vec<_>>();
        if let Some(index) = self
            .artifacts
            .iter()
            .position(|item| item.id == artifact.artifact_id)
        {
            if append {
                for part in parts {
                    let can_merge = match self.artifacts[index].parts.last() {
                        Some(last) => matches!(
                            (&last.content, &part.content),
                            (StoredContent::Text(_), StoredContent::Text(_))
                                if last.filename.is_none() && part.filename.is_none()
                        ),
                        None => false,
                    };
                    if can_merge {
                        if let (
                            Some(StoredPart {
                                content: StoredContent::Text(last_text),
                                ..
                            }),
                            StoredContent::Text(new_text),
                        ) = (self.artifacts[index].parts.last_mut(), part.content)
                        {
                            let added = new_text.len();
                            if self.total_bytes.saturating_add(added) > RUN_LIMIT_BYTES {
                                self.truncated = true;
                                break;
                            }
                            last_text.push_str(&new_text);
                            self.total_bytes = self.total_bytes.saturating_add(added);
                        }
                    } else {
                        let added = stored_part_bytes(&part);
                        if self.total_parts >= MAX_PROJECTION_PARTS
                            || self.total_bytes.saturating_add(added) > RUN_LIMIT_BYTES
                        {
                            self.truncated = true;
                            break;
                        }
                        self.artifacts[index].parts.push(part);
                        self.total_parts += 1;
                        self.total_bytes = self.total_bytes.saturating_add(added);
                    }
                }
            } else {
                let old_parts = self.artifacts[index].parts.len();
                let old_bytes: usize = self.artifacts[index]
                    .parts
                    .iter()
                    .map(stored_part_bytes)
                    .fold(0, usize::saturating_add);
                self.total_parts = self.total_parts.saturating_sub(old_parts);
                self.total_bytes = self.total_bytes.saturating_sub(old_bytes);
                let mut kept = Vec::new();
                for part in parts {
                    let added = stored_part_bytes(&part);
                    if self.total_parts >= MAX_PROJECTION_PARTS
                        || self.total_bytes.saturating_add(added) > RUN_LIMIT_BYTES
                    {
                        self.truncated = true;
                        break;
                    }
                    kept.push(part);
                    self.total_parts += 1;
                    self.total_bytes = self.total_bytes.saturating_add(added);
                }
                self.artifacts[index].parts = kept;
            }
        } else if self.artifacts.len() < ARTIFACT_LIMIT {
            let mut kept = Vec::new();
            for part in parts {
                let added = stored_part_bytes(&part);
                if self.total_parts >= MAX_PROJECTION_PARTS
                    || self.total_bytes.saturating_add(added) > RUN_LIMIT_BYTES
                {
                    self.truncated = true;
                    break;
                }
                kept.push(part);
                self.total_parts += 1;
                self.total_bytes = self.total_bytes.saturating_add(added);
            }
            self.artifacts.push(StoredArtifact {
                id: artifact.artifact_id.clone(),
                parts: kept,
            });
        } else {
            self.truncated = true;
        }
    }

    fn settled(&self) -> Option<A2aStatus> {
        let success = |truncated: bool| {
            if truncated {
                A2aStatus::Limited
            } else {
                A2aStatus::Completed
            }
        };
        match self.state {
            Some(TaskState::Completed) => Some(success(self.truncated)),
            Some(TaskState::Failed) | Some(TaskState::Rejected) => Some(A2aStatus::Failed),
            Some(TaskState::Canceled) => Some(A2aStatus::Cancelled),
            Some(TaskState::InputRequired) => Some(A2aStatus::InputRequired),
            Some(TaskState::AuthRequired) => Some(A2aStatus::AuthRequired),
            Some(TaskState::Submitted) | Some(TaskState::Working) => None,
            Some(TaskState::Unspecified) | None => {
                if self.direct_reply {
                    Some(success(self.truncated))
                } else {
                    None
                }
            }
        }
    }

    fn progress(&mut self) -> Option<A2aProgress> {
        let state = match self.state {
            Some(TaskState::Submitted) => A2aProgressState::Submitted,
            Some(TaskState::Working) => A2aProgressState::Working,
            _ => return None,
        };
        let (parts, truncated) = project_parts(&self.status_parts, AGGREGATE_LIMIT);
        self.truncated |= truncated;
        Some(A2aProgress { state, parts })
    }

    fn continuation(&self) -> Option<A2aContinuation> {
        A2aContinuation::from_known(self.task_id.clone(), self.context_id.clone())
    }

    fn outcome(&self, status: A2aStatus, error: Option<ConnectorError>) -> A2aOutcome {
        let (parts, projected_truncated) = self.final_parts();
        let truncated = self.truncated || projected_truncated;
        let status = if status == A2aStatus::Completed && truncated {
            A2aStatus::Limited
        } else {
            status
        };
        A2aOutcome {
            status,
            continuation: self.continuation(),
            parts,
            truncated,
            error,
        }
    }

    fn final_parts(&self) -> (Vec<A2aResultPart>, bool) {
        let mut parts = Vec::new();
        let mut truncated = false;
        let mut seen = HashSet::new();
        let mut budget = AGGREGATE_LIMIT;
        let mut first = true;
        for part in &self.text {
            project_part(
                part,
                &mut parts,
                &mut budget,
                &mut first,
                &mut seen,
                &mut truncated,
            );
        }
        for artifact in &self.artifacts {
            for part in &artifact.parts {
                project_part(
                    part,
                    &mut parts,
                    &mut budget,
                    &mut first,
                    &mut seen,
                    &mut truncated,
                );
            }
        }
        (parts, truncated)
    }
}

fn stored_part(part: &Part) -> StoredPart {
    let content = match &part.content {
        PartContent::Text(text) => StoredContent::Text(text.clone()),
        PartContent::Data(data) => StoredContent::Data(data.clone()),
        PartContent::Url(url) => StoredContent::Url(url.clone()),
        PartContent::Raw(bytes) => {
            StoredContent::Raw(u64::try_from(bytes.len()).unwrap_or(u64::MAX))
        }
    };
    StoredPart {
        content,
        filename: part.filename.clone(),
    }
}

fn project_parts(parts: &[StoredPart], budget: usize) -> (Vec<A2aResultPart>, bool) {
    let mut projected = Vec::new();
    let mut truncated = false;
    let mut seen = HashSet::new();
    let mut remaining = budget;
    let mut first = true;
    for part in parts {
        project_part(
            part,
            &mut projected,
            &mut remaining,
            &mut first,
            &mut seen,
            &mut truncated,
        );
    }
    (projected, truncated)
}

fn project_part(
    part: &StoredPart,
    projected: &mut Vec<A2aResultPart>,
    remaining: &mut usize,
    first: &mut bool,
    seen: &mut HashSet<String>,
    truncated: &mut bool,
) {
    match &part.content {
        StoredContent::Text(text) => {
            if !seen.insert(text.clone()) {
                return;
            }
            push_text(text, projected, remaining, first, truncated);
        }
        StoredContent::Data(value) => {
            let text = serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned());
            if !seen.insert(text.clone()) {
                return;
            }
            push_text(&text, projected, remaining, first, truncated);
        }
        StoredContent::Url(url) => {
            let separator = if *first { 0 } else { 2 };
            let filename_units = part.filename.as_deref().map(utf16_len).unwrap_or(0);
            let cost =
                separator + filename_units + utf16_len(url) + usize::from(filename_units > 0);
            if url.is_empty() || cost > *remaining {
                *truncated = true;
                return;
            }
            *remaining -= cost;
            *first = false;
            projected.push(A2aResultPart::RemoteUrl {
                filename: part.filename.clone(),
                url: url.clone(),
            });
        }
        StoredContent::Raw(bytes) => {
            let separator = if *first { 0 } else { 2 };
            let filename_units = part.filename.as_deref().map(utf16_len).unwrap_or(0);
            let cost = separator + filename_units + 24;
            if cost > *remaining {
                *truncated = true;
                return;
            }
            *remaining -= cost;
            *first = false;
            projected.push(A2aResultPart::RemoteAttachment {
                filename: part.filename.clone(),
                bytes: *bytes,
            });
        }
    }
}

fn push_text(
    text: &str,
    projected: &mut Vec<A2aResultPart>,
    remaining: &mut usize,
    first: &mut bool,
    truncated: &mut bool,
) {
    if text.is_empty() {
        return;
    }
    let separator = if *first { 0 } else { 2 };
    let available = remaining.saturating_sub(separator);
    let units = utf16_len(text);
    let value = if units > available {
        *truncated = true;
        truncate_utf16(text, available)
    } else {
        text.to_owned()
    };
    if value.is_empty() {
        *remaining = 0;
        return;
    }
    *remaining = remaining.saturating_sub(separator + utf16_len(&value));
    *first = false;
    projected.push(A2aResultPart::Text(value));
}

fn truncate_utf16(text: &str, max_units: usize) -> String {
    let mut units = 0;
    let mut result = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > max_units {
            break;
        }
        units += width;
        result.push(character);
    }
    result
}

enum EventError {
    Closed,
    Connector(ConnectorError),
}

async fn execute(spec: RunSpec, sender: &mpsc::Sender<A2aEvent>) -> Option<A2aOutcome> {
    let mut projection = Projection::new(spec.input.continuation());
    let deadline = spec.deadline;
    let cancel = spec.cancel.clone();
    let _guard: Option<OwnedMutexGuard<()>> = if let Some(key) = &spec.admission_key {
        let lock = spec.admission.lock_for(key);
        match wait(lock.lock_owned(), deadline, &cancel).await {
            Ok(guard) => Some(guard),
            Err(WaitError::Cancelled) => {
                return Some(projection.outcome(A2aStatus::Cancelled, None));
            }
            Err(WaitError::Timeout) => return Some(failed_timeout(&projection)),
        }
    } else {
        None
    };
    if cancel.is_cancelled() {
        return Some(projection.outcome(A2aStatus::Cancelled, None));
    }
    if Instant::now() >= deadline {
        return Some(failed_timeout(&projection));
    }
    let transport = build_transport(&spec);
    let params = service_params(spec.token.as_deref(), spec.forward_token);
    logging::debug!(
        binding = spec.binding.label(),
        status = "running",
        operation = "send",
        "connectors.a2a_run_started"
    );
    if spec.streaming {
        let request = build_send_request(&spec);
        let started = Instant::now();
        let polled = Arc::new(AtomicBool::new(false));
        let mark = polled.clone();
        let send = async {
            mark.store(true, Ordering::Relaxed);
            transport.send_streaming_message(&params, &request).await
        };
        let response = wait(send, deadline, &cancel).await;
        let mut stream = match response {
            Ok(Ok(stream)) => stream,
            Ok(Err(_)) => {
                return Some(
                    finish_after_break(
                        &spec,
                        &transport,
                        &params,
                        &mut projection,
                        limit_failure(&transport),
                    )
                    .await,
                );
            }
            Err(WaitError::Cancelled) => {
                if !polled.load(Ordering::Relaxed) {
                    return Some(projection.outcome(A2aStatus::Cancelled, None));
                }
                return Some(finish_cancelled(&spec, &transport, &params, &mut projection).await);
            }
            Err(WaitError::Timeout) => {
                if !polled.load(Ordering::Relaxed) {
                    return Some(failed_timeout(&projection));
                }
                return Some(
                    finish_after_break(
                        &spec,
                        &transport,
                        &params,
                        &mut projection,
                        limit_failure(&transport),
                    )
                    .await,
                );
            }
        };
        logging::debug!(
            binding = spec.binding.label(),
            duration_ms = millis(started.elapsed()),
            status = "running",
            operation = "stream",
            "connectors.a2a_stream_opened"
        );
        loop {
            match wait(stream.next(), deadline, &cancel).await {
                Ok(Some(Ok(event))) => match handle_event(event, &mut projection, sender).await {
                    Ok(Some(outcome)) => return Some(outcome),
                    Ok(None) => {}
                    Err(EventError::Closed) => return None,
                    Err(EventError::Connector(error))
                        if error.kind() == ConnectorErrorCode::A2aIdentityMismatch =>
                    {
                        return Some(projection.outcome(A2aStatus::Failed, Some(error)));
                    }
                    Err(EventError::Connector(_)) => {
                        return Some(
                            finish_after_break(
                                &spec,
                                &transport,
                                &params,
                                &mut projection,
                                limit_failure(&transport),
                            )
                            .await,
                        );
                    }
                },
                Ok(Some(Err(_))) | Ok(None) => {
                    return Some(
                        finish_after_break(
                            &spec,
                            &transport,
                            &params,
                            &mut projection,
                            limit_failure(&transport),
                        )
                        .await,
                    );
                }
                Err(WaitError::Cancelled) => {
                    return Some(
                        finish_cancelled(&spec, &transport, &params, &mut projection).await,
                    );
                }
                Err(WaitError::Timeout) => {
                    return Some(
                        finish_after_break(
                            &spec,
                            &transport,
                            &params,
                            &mut projection,
                            limit_failure(&transport),
                        )
                        .await,
                    );
                }
            }
        }
    } else {
        'outcome: {
            let request = build_send_request(&spec);
            let started = Instant::now();
            let polled = Arc::new(AtomicBool::new(false));
            let mark = polled.clone();
            let send = async {
                mark.store(true, Ordering::Relaxed);
                transport.send_message(&params, &request).await
            };
            let response = wait(send, deadline, &cancel).await;
            match response {
                Ok(Ok(response)) => {
                    let event = match response {
                        SendMessageResponse::Task(task) => StreamResponse::Task(task),
                        SendMessageResponse::Message(message) => StreamResponse::Message(message),
                    };
                    logging::debug!(
                        binding = spec.binding.label(),
                        duration_ms = millis(started.elapsed()),
                        status = "completed",
                        operation = "send",
                        "connectors.a2a_response_received"
                    );
                    match handle_event(event, &mut projection, sender).await {
                        Ok(Some(outcome)) => Some(outcome),
                        Ok(None) => Some(
                            finish_after_break(
                                &spec,
                                &transport,
                                &params,
                                &mut projection,
                                limit_failure(&transport),
                            )
                            .await,
                        ),
                        Err(EventError::Closed) => break 'outcome None,
                        Err(EventError::Connector(error))
                            if error.kind() == ConnectorErrorCode::A2aIdentityMismatch =>
                        {
                            Some(projection.outcome(A2aStatus::Failed, Some(error)))
                        }
                        Err(EventError::Connector(_)) => Some(
                            finish_after_break(
                                &spec,
                                &transport,
                                &params,
                                &mut projection,
                                limit_failure(&transport),
                            )
                            .await,
                        ),
                    }
                }
                Ok(Err(_)) => Some(
                    finish_after_break(
                        &spec,
                        &transport,
                        &params,
                        &mut projection,
                        limit_failure(&transport),
                    )
                    .await,
                ),
                Err(WaitError::Cancelled) => {
                    if !polled.load(Ordering::Relaxed) {
                        Some(projection.outcome(A2aStatus::Cancelled, None))
                    } else {
                        Some(finish_cancelled(&spec, &transport, &params, &mut projection).await)
                    }
                }
                Err(WaitError::Timeout) => {
                    if !polled.load(Ordering::Relaxed) {
                        Some(failed_timeout(&projection))
                    } else {
                        Some(
                            finish_after_break(
                                &spec,
                                &transport,
                                &params,
                                &mut projection,
                                limit_failure(&transport),
                            )
                            .await,
                        )
                    }
                }
            }
        }
    }
}

fn build_transport(spec: &RunSpec) -> BoundedA2aTransport {
    match spec.binding {
        Binding::JsonRpc => BoundedA2aTransport::json_rpc(spec.http.clone(), spec.endpoint.clone()),
        Binding::Rest => BoundedA2aTransport::rest(spec.http.clone(), spec.endpoint.clone()),
    }
}

fn limit_failure(transport: &BoundedA2aTransport) -> Option<ConnectorError> {
    transport.is_oversized().then(ConnectorError::too_large)
}

fn service_params(token: Option<&str>, forward: bool) -> ServiceParams {
    let mut params = ServiceParams::new();
    params.insert(SVC_PARAM_VERSION.to_owned(), vec![VERSION.to_owned()]);
    if forward && let Some(token) = token {
        params.insert("Authorization".to_owned(), vec![format!("Bearer {token}")]);
    }
    params
}

fn build_send_request(spec: &RunSpec) -> SendMessageRequest {
    let mut message = Message::new(Role::User, vec![Part::text(spec.input.text())]);
    if let Some(continuation) = spec.input.continuation() {
        message.task_id = continuation.task_id().map(str::to_owned);
        message.context_id = continuation.context_id().map(str::to_owned);
    }
    SendMessageRequest {
        message,
        configuration: None,
        metadata: None,
        tenant: spec.tenant.clone(),
    }
}

async fn handle_event(
    event: StreamResponse,
    projection: &mut Projection,
    sender: &mpsc::Sender<A2aEvent>,
) -> Result<Option<A2aOutcome>, EventError> {
    let terminal = match event {
        StreamResponse::Task(task) => {
            let terminal = projection
                .apply_task(&task)
                .map_err(EventError::Connector)?;
            send_announcement(projection, sender).await?;
            send_progress(projection, sender)?;
            terminal
        }
        StreamResponse::Message(message) => {
            let terminal = projection
                .apply_message(&message)
                .map_err(EventError::Connector)?;
            send_announcement(projection, sender).await?;
            terminal
        }
        StreamResponse::StatusUpdate(update) => {
            let terminal = projection
                .apply_status_update(&update)
                .map_err(EventError::Connector)?;
            send_announcement(projection, sender).await?;
            send_progress(projection, sender)?;
            terminal
        }
        StreamResponse::ArtifactUpdate(update) => {
            projection
                .apply_artifact_update(&update)
                .map_err(EventError::Connector)?;
            send_announcement(projection, sender).await?;
            None
        }
    };
    Ok(terminal.map(|status| outcome_for_status(projection, status)))
}

async fn send_announcement(
    projection: &mut Projection,
    sender: &mpsc::Sender<A2aEvent>,
) -> Result<(), EventError> {
    if let Some(continuation) = projection.take_announcement() {
        match sender.try_send(A2aEvent::Identified(continuation)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                projection.announce = true;
            }
            Err(mpsc::error::TrySendError::Closed(_)) => return Err(EventError::Closed),
        }
    }
    Ok(())
}

fn send_progress(
    projection: &mut Projection,
    sender: &mpsc::Sender<A2aEvent>,
) -> Result<(), EventError> {
    if let Some(progress) = projection.progress() {
        match sender.try_send(A2aEvent::Progress(progress)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {}
            Err(mpsc::error::TrySendError::Closed(_)) => return Err(EventError::Closed),
        }
    }
    Ok(())
}

async fn finish_after_break(
    spec: &RunSpec,
    transport: &BoundedA2aTransport,
    params: &ServiceParams,
    projection: &mut Projection,
    fallback: Option<ConnectorError>,
) -> A2aOutcome {
    let fallback = fallback.or_else(|| limit_failure(transport));
    let Some(task_id) = projection.task_id.clone() else {
        return match fallback {
            Some(error) => projection.outcome(A2aStatus::ResultUnknown, Some(error)),
            None => {
                note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
                result_unknown(projection)
            }
        };
    };
    let request = GetTaskRequest {
        id: task_id,
        history_length: None,
        tenant: spec.tenant.clone(),
    };
    let started = Instant::now();
    let response = tokio::time::timeout(FINISH_BUDGET, transport.get_task(params, &request)).await;
    let status = match response {
        Ok(Ok(task)) => match projection.apply_task(&task) {
            Ok(Some(status)) => Some(status),
            _ => None,
        },
        _ => None,
    };
    let outcome = match status {
        Some(status) => outcome_for_status(projection, status),
        None => match fallback.or_else(|| limit_failure(transport)) {
            Some(error) => projection.outcome(A2aStatus::ResultUnknown, Some(error)),
            None => {
                note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
                result_unknown(projection)
            }
        },
    };
    logging::debug!(
        binding = spec.binding.label(),
        duration_ms = millis(started.elapsed()),
        count = 1,
        status = status_label(outcome.status()),
        operation = "query",
        "connectors.a2a_task_query_finished"
    );
    outcome
}

async fn finish_cancelled(
    spec: &RunSpec,
    transport: &BoundedA2aTransport,
    params: &ServiceParams,
    projection: &mut Projection,
) -> A2aOutcome {
    let Some(task_id) = projection.task_id.clone() else {
        note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
        return result_unknown(projection);
    };
    let request = CancelTaskRequest {
        id: task_id,
        metadata: None,
        tenant: spec.tenant.clone(),
    };
    let started = Instant::now();
    let response =
        tokio::time::timeout(FINISH_BUDGET, transport.cancel_task(params, &request)).await;
    let confirmed = match response {
        Ok(Ok(task)) if confirms_cancel(&task, projection) => {
            if let Err(error) = projection.apply_task(&task) {
                logging::debug!(
                    binding = spec.binding.label(),
                    code = %error.code(),
                    "connectors.a2a_cancel_task_projection_failed"
                );
            }
            true
        }
        _ => false,
    };
    let outcome = if confirmed {
        projection.outcome(A2aStatus::Cancelled, None)
    } else {
        note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
        result_unknown(projection)
    };
    logging::debug!(
        binding = spec.binding.label(),
        duration_ms = millis(started.elapsed()),
        count = 1,
        status = status_label(outcome.status()),
        operation = "cancel",
        "connectors.a2a_task_cancel_finished"
    );
    outcome
}

fn confirms_cancel(task: &Task, projection: &Projection) -> bool {
    let id_matches = projection.task_id.as_deref() == Some(task.id.as_str());
    let context_matches = match projection.context_id.as_deref() {
        Some(known) => task.context_id == known,
        None => true,
    };
    id_matches && context_matches && task.status.state == TaskState::Canceled
}

fn failed_timeout(projection: &Projection) -> A2aOutcome {
    projection.outcome(A2aStatus::Failed, Some(ConnectorError::timeout()))
}

fn result_unknown(projection: &Projection) -> A2aOutcome {
    projection.outcome(
        A2aStatus::ResultUnknown,
        Some(ConnectorError::new(ConnectorErrorCode::A2aResultUnknown)),
    )
}

fn outcome_for_status(projection: &Projection, status: A2aStatus) -> A2aOutcome {
    let error = match status {
        A2aStatus::Failed => Some(ConnectorError::new(ConnectorErrorCode::A2aRemoteFailed)),
        A2aStatus::ResultUnknown => Some(ConnectorError::new(ConnectorErrorCode::A2aResultUnknown)),
        _ => None,
    };
    projection.outcome(status, error)
}

fn status_label(status: A2aStatus) -> &'static str {
    match status {
        A2aStatus::Completed | A2aStatus::Limited => "success",
        A2aStatus::InputRequired | A2aStatus::AuthRequired => "waiting",
        A2aStatus::Failed => "failed",
        A2aStatus::Cancelled => "cancelled",
        A2aStatus::ResultUnknown => "error",
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_caps_appended_artifact_bytes_and_parts() {
        let mut projection = Projection::new(None);
        let chunk = "x".repeat(1024 * 1024);
        for _ in 0..10 {
            let artifact: Artifact = serde_json::from_value(serde_json::json!({
                "artifactId": "art-1",
                "parts": [{ "text": chunk }]
            }))
            .expect("artifact");
            projection.upsert_artifact(&artifact, true);
        }
        assert!(projection.truncated);
        assert!(projection.total_bytes <= RUN_LIMIT_BYTES);

        let mut parts_projection = Projection::new(None);
        for index in 0..(MAX_PROJECTION_PARTS + 10) {
            let artifact: Artifact = serde_json::from_value(serde_json::json!({
                "artifactId": "art-2",
                "parts": [{ "text": "a", "filename": format!("file-{index}.txt") }]
            }))
            .expect("artifact");
            parts_projection.upsert_artifact(&artifact, true);
        }
        assert!(parts_projection.truncated);
        assert_eq!(parts_projection.total_parts, MAX_PROJECTION_PARTS);
    }

    #[test]
    fn event_data_parses_cr_delimited_and_multiline_payloads() {
        let single = event_data(b"event: message\rdata: {\"ok\":true}").expect("cr event");
        assert_eq!(single.as_deref(), Some("{\"ok\":true}"));

        let multiline = event_data(b"event: message\rdata: line1\r\ndata: line2\ndata:line3")
            .expect("multiline event");
        assert_eq!(multiline.as_deref(), Some("line1\nline2\nline3"));
    }
}
