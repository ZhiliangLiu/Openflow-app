use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use a2a_client::jsonrpc::JsonRpcTransport;
use a2a_client::rest::RestTransport;
use a2a_client::{ServiceParams, Transport};
use futures::StreamExt;
use logging::Secret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OwnedMutexGuard;
use tokio::sync::mpsc;
use url::Url;
use uuid::Uuid;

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
const A2A_VERSION: &str = "1.0";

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
            if let Some(outcome) = execute(spec, &sender).await {
                let _ = sender.send(A2aEvent::Finished(outcome)).await;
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
            "a2a card fetched"
        );
        logging::info!(
            count = card.supported_interfaces.len(),
            binding = selected.binding.label(),
            "a2a connection ready"
        );
        Ok(A2aConnection {
            http: self.http.clone(),
            card: summary,
            endpoint: selected.url,
            binding: selected.binding,
            tenant: selected.tenant,
            token: endpoint.token_value().map(Arc::<str>::from),
            forward_token: selected.forward_token,
            streaming: card.capabilities.streaming,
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
    fn parse(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("JSONRPC") || value.eq_ignore_ascii_case("JSON-RPC") {
            Some(Self::JsonRpc)
        } else if value.eq_ignore_ascii_case("HTTP+JSON")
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardDocument {
    name: String,
    #[serde(default)]
    description: String,
    version: String,
    #[serde(default)]
    supported_interfaces: Vec<CardInterface>,
    #[serde(default)]
    capabilities: CardCapabilities,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardInterface {
    url: String,
    protocol_binding: String,
    #[serde(default)]
    protocol_version: String,
    #[serde(default)]
    tenant: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct CardCapabilities {
    #[serde(default)]
    streaming: bool,
}

struct SelectedInterface {
    url: String,
    binding: Binding,
    tenant: Option<String>,
    forward_token: bool,
}

fn select_interface(
    card: &CardDocument,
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
) -> Result<CardDocument, ConnectorError> {
    let mut request = http
        .get(endpoint.card_url())
        .header("A2A-Version", A2A_VERSION)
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
    serde_json::from_slice(&bytes).map_err(|_| ConnectorError::protocol_error())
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

fn protocol_major_is_one(version: &str) -> bool {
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
        logging::warn!(error.code = %code, "a2a degraded");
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RemoteState {
    Unspecified,
    Submitted,
    Working,
    Completed,
    Failed,
    Canceled,
    InputRequired,
    Rejected,
    AuthRequired,
}

impl RemoteState {
    fn parse(value: &str) -> Self {
        match value {
            "TASK_STATE_SUBMITTED" => Self::Submitted,
            "TASK_STATE_WORKING" => Self::Working,
            "TASK_STATE_COMPLETED" => Self::Completed,
            "TASK_STATE_FAILED" => Self::Failed,
            "TASK_STATE_CANCELED" => Self::Canceled,
            "TASK_STATE_INPUT_REQUIRED" => Self::InputRequired,
            "TASK_STATE_REJECTED" => Self::Rejected,
            "TASK_STATE_AUTH_REQUIRED" => Self::AuthRequired,
            _ => Self::Unspecified,
        }
    }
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

struct Projection {
    task_id: Option<String>,
    context_id: Option<String>,
    artifacts: Vec<StoredArtifact>,
    text: Vec<StoredPart>,
    status_parts: Vec<StoredPart>,
    state: Option<RemoteState>,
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

    fn apply_task(&mut self, task: &Value) -> Result<Option<A2aStatus>, ConnectorError> {
        self.identify(
            task.get("id").and_then(Value::as_str),
            task.get("contextId").and_then(Value::as_str),
        )?;
        self.artifacts.clear();
        if let Some(artifacts) = task.get("artifacts").and_then(Value::as_array) {
            for artifact in artifacts {
                self.upsert_artifact(artifact, false);
            }
        }
        self.text = task
            .get("history")
            .and_then(Value::as_array)
            .and_then(|history| {
                history.iter().rev().find(|message| {
                    message.get("role").and_then(Value::as_str) == Some("ROLE_AGENT")
                })
            })
            .map(parts_from_message)
            .unwrap_or_default();
        if let Some(status) = task.get("status") {
            self.apply_status(status);
        }
        Ok(self.settled())
    }

    fn apply_message(&mut self, message: &Value) -> Result<Option<A2aStatus>, ConnectorError> {
        self.identify(
            message.get("taskId").and_then(Value::as_str),
            message.get("contextId").and_then(Value::as_str),
        )?;
        self.text = parts_from_message(message);
        self.status_parts.clear();
        self.state = None;
        self.direct_reply = true;
        Ok(self.settled())
    }

    fn apply_status_update(&mut self, event: &Value) -> Result<Option<A2aStatus>, ConnectorError> {
        self.identify(
            event.get("taskId").and_then(Value::as_str),
            event.get("contextId").and_then(Value::as_str),
        )?;
        if let Some(status) = event.get("status") {
            self.apply_status(status);
        }
        Ok(self.settled())
    }

    fn apply_artifact_update(&mut self, event: &Value) -> Result<(), ConnectorError> {
        self.identify(
            event.get("taskId").and_then(Value::as_str),
            event.get("contextId").and_then(Value::as_str),
        )?;
        let append = event
            .get("append")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(artifact) = event.get("artifact") {
            self.upsert_artifact(artifact, append);
        }
        Ok(())
    }

    fn apply_status(&mut self, status: &Value) {
        let state = status
            .get("state")
            .and_then(Value::as_str)
            .map(RemoteState::parse)
            .unwrap_or(RemoteState::Unspecified);
        self.state = Some(state);
        self.status_parts = status
            .get("message")
            .map(parts_from_message)
            .unwrap_or_default();
        if status.get("message").is_some() {
            self.text = self.status_parts.clone();
        }
    }

    fn upsert_artifact(&mut self, artifact: &Value, append: bool) {
        let Some(id) = artifact.get("artifactId").and_then(Value::as_str) else {
            return;
        };
        let parts = artifact
            .get("parts")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(parse_part).collect::<Vec<_>>())
            .unwrap_or_default();
        if let Some(existing) = self.artifacts.iter_mut().find(|item| item.id == id) {
            if append {
                for part in parts {
                    let merged = match existing.parts.last_mut() {
                        Some(last) => match (&mut last.content, &part.content) {
                            (StoredContent::Text(last_text), StoredContent::Text(new_text))
                                if last.filename.is_none() && part.filename.is_none() =>
                            {
                                last_text.push_str(new_text);
                                true
                            }
                            _ => false,
                        },
                        None => false,
                    };
                    if !merged {
                        existing.parts.push(part);
                    }
                }
            } else {
                existing.parts = parts;
            }
        } else if self.artifacts.len() < ARTIFACT_LIMIT {
            self.artifacts.push(StoredArtifact {
                id: id.to_owned(),
                parts,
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
            Some(RemoteState::Completed) => Some(success(self.truncated)),
            Some(RemoteState::Failed) | Some(RemoteState::Rejected) => Some(A2aStatus::Failed),
            Some(RemoteState::Canceled) => Some(A2aStatus::Cancelled),
            Some(RemoteState::InputRequired) => Some(A2aStatus::InputRequired),
            Some(RemoteState::AuthRequired) => Some(A2aStatus::AuthRequired),
            Some(RemoteState::Submitted) | Some(RemoteState::Working) => None,
            Some(RemoteState::Unspecified) | None => {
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
            Some(RemoteState::Submitted) => A2aProgressState::Submitted,
            Some(RemoteState::Working) => A2aProgressState::Working,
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

fn parts_from_message(message: &Value) -> Vec<StoredPart> {
    message
        .get("parts")
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(parse_part).collect())
        .unwrap_or_default()
}

fn parse_part(value: &Value) -> Option<StoredPart> {
    let filename = value
        .get("filename")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(text) = value.get("text").and_then(Value::as_str) {
        return Some(StoredPart {
            content: StoredContent::Text(text.to_owned()),
            filename,
        });
    }
    if let Some(url) = value.get("url").and_then(Value::as_str) {
        return Some(StoredPart {
            content: StoredContent::Url(url.to_owned()),
            filename,
        });
    }
    if let Some(data) = value.get("data") {
        return Some(StoredPart {
            content: StoredContent::Data(data.clone()),
            filename,
        });
    }
    if let Some(raw) = value.get("raw").and_then(Value::as_str) {
        return Some(StoredPart {
            content: StoredContent::Raw(base64_len(raw)),
            filename,
        });
    }
    None
}

fn base64_len(value: &str) -> u64 {
    let padding = value.bytes().rev().take_while(|byte| *byte == b'=').count();
    let length = value.len() / 4 * 3;
    length.saturating_sub(padding) as u64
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

#[allow(clippy::needless_return)]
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
    let request_value = build_send_request(&spec);
    logging::debug!(
        binding = spec.binding.label(),
        status = "running",
        operation = "send",
        "a2a run started"
    );
    if spec.streaming {
        let request = match serde_json::from_value(request_value) {
            Ok(request) => request,
            Err(_) => return Some(protocol_failed(&projection)),
        };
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
                    finish_after_break(&spec, &*transport, &params, &mut projection).await,
                );
            }
            Err(WaitError::Cancelled) => {
                if !polled.load(Ordering::Relaxed) {
                    return Some(projection.outcome(A2aStatus::Cancelled, None));
                }
                return Some(finish_cancelled(&spec, &*transport, &params, &mut projection).await);
            }
            Err(WaitError::Timeout) => {
                if !polled.load(Ordering::Relaxed) {
                    return Some(failed_timeout(&projection));
                }
                return Some(
                    finish_after_break(&spec, &*transport, &params, &mut projection).await,
                );
            }
        };
        logging::debug!(
            binding = spec.binding.label(),
            duration_ms = millis(started.elapsed()),
            status = "running",
            operation = "stream",
            "a2a stream opened"
        );
        loop {
            match wait(stream.next(), deadline, &cancel).await {
                Ok(Some(Ok(event))) => {
                    let value = match serde_json::to_value(&event) {
                        Ok(value) => value,
                        Err(_) => {
                            return Some(
                                finish_after_break(&spec, &*transport, &params, &mut projection)
                                    .await,
                            );
                        }
                    };
                    match handle_event(value, &mut projection, sender).await {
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
                                finish_after_break(&spec, &*transport, &params, &mut projection)
                                    .await,
                            );
                        }
                    }
                }
                Ok(Some(Err(_))) | Ok(None) => {
                    return Some(
                        finish_after_break(&spec, &*transport, &params, &mut projection).await,
                    );
                }
                Err(WaitError::Cancelled) => {
                    return Some(
                        finish_cancelled(&spec, &*transport, &params, &mut projection).await,
                    );
                }
                Err(WaitError::Timeout) => {
                    return Some(
                        finish_after_break(&spec, &*transport, &params, &mut projection).await,
                    );
                }
            }
        }
    } else {
        let request = match serde_json::from_value(request_value) {
            Ok(request) => request,
            Err(_) => return Some(protocol_failed(&projection)),
        };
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
                let value = match serde_json::to_value(&response) {
                    Ok(value) => value,
                    Err(_) => return Some(protocol_failed(&projection)),
                };
                logging::debug!(
                    binding = spec.binding.label(),
                    duration_ms = millis(started.elapsed()),
                    status = "completed",
                    operation = "send",
                    "a2a response received"
                );
                match handle_event(value, &mut projection, sender).await {
                    Ok(Some(outcome)) => Some(outcome),
                    Ok(None) => {
                        return Some(
                            finish_after_break(&spec, &*transport, &params, &mut projection).await,
                        );
                    }
                    Err(EventError::Closed) => return None,
                    Err(EventError::Connector(error))
                        if error.kind() == ConnectorErrorCode::A2aIdentityMismatch =>
                    {
                        return Some(projection.outcome(A2aStatus::Failed, Some(error)));
                    }
                    Err(EventError::Connector(_)) => {
                        return Some(
                            finish_after_break(&spec, &*transport, &params, &mut projection).await,
                        );
                    }
                }
            }
            Ok(Err(_)) => {
                return Some(
                    finish_after_break(&spec, &*transport, &params, &mut projection).await,
                );
            }
            Err(WaitError::Cancelled) => {
                if !polled.load(Ordering::Relaxed) {
                    return Some(projection.outcome(A2aStatus::Cancelled, None));
                }
                return Some(finish_cancelled(&spec, &*transport, &params, &mut projection).await);
            }
            Err(WaitError::Timeout) => {
                if !polled.load(Ordering::Relaxed) {
                    return Some(failed_timeout(&projection));
                }
                return Some(
                    finish_after_break(&spec, &*transport, &params, &mut projection).await,
                );
            }
        }
    }
}

fn build_transport(spec: &RunSpec) -> Box<dyn Transport> {
    match spec.binding {
        Binding::JsonRpc => Box::new(JsonRpcTransport::new(
            spec.http.clone(),
            spec.endpoint.clone(),
        )),
        Binding::Rest => Box::new(RestTransport::new(spec.http.clone(), spec.endpoint.clone())),
    }
}

fn service_params(token: Option<&str>, forward: bool) -> ServiceParams {
    let mut params = ServiceParams::new();
    params.insert("A2A-Version".to_owned(), vec![A2A_VERSION.to_owned()]);
    if forward && let Some(token) = token {
        params.insert("Authorization".to_owned(), vec![format!("Bearer {token}")]);
    }
    params
}

fn build_send_request(spec: &RunSpec) -> Value {
    let mut message = json!({
        "messageId": Uuid::new_v4().to_string(),
        "role": "ROLE_USER",
        "parts": [{ "text": spec.input.text() }],
    });
    if let Some(continuation) = spec.input.continuation() {
        if let Some(task_id) = continuation.task_id() {
            message["taskId"] = json!(task_id);
        }
        if let Some(context_id) = continuation.context_id() {
            message["contextId"] = json!(context_id);
        }
    }
    let mut request = json!({ "message": message });
    if let Some(tenant) = &spec.tenant {
        request["tenant"] = json!(tenant);
    }
    request
}

async fn handle_event(
    value: Value,
    projection: &mut Projection,
    sender: &mpsc::Sender<A2aEvent>,
) -> Result<Option<A2aOutcome>, EventError> {
    let terminal = if let Some(task) = value.get("task") {
        let terminal = projection.apply_task(task).map_err(EventError::Connector)?;
        send_announcement(projection, sender).await?;
        send_progress(projection, sender)?;
        terminal
    } else if let Some(message) = value.get("message") {
        let terminal = projection
            .apply_message(message)
            .map_err(EventError::Connector)?;
        send_announcement(projection, sender).await?;
        terminal
    } else if let Some(update) = value.get("statusUpdate") {
        let terminal = projection
            .apply_status_update(update)
            .map_err(EventError::Connector)?;
        send_announcement(projection, sender).await?;
        send_progress(projection, sender)?;
        terminal
    } else if let Some(update) = value.get("artifactUpdate") {
        projection
            .apply_artifact_update(update)
            .map_err(EventError::Connector)?;
        send_announcement(projection, sender).await?;
        None
    } else {
        return Err(EventError::Connector(ConnectorError::protocol_error()));
    };
    Ok(terminal.map(|status| outcome_for_status(projection, status)))
}

async fn send_announcement(
    projection: &mut Projection,
    sender: &mpsc::Sender<A2aEvent>,
) -> Result<(), EventError> {
    if let Some(continuation) = projection.take_announcement() {
        sender
            .send(A2aEvent::Identified(continuation))
            .await
            .map_err(|_| EventError::Closed)?;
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
    transport: &dyn Transport,
    params: &ServiceParams,
    projection: &mut Projection,
) -> A2aOutcome {
    let Some(task_id) = projection.task_id.clone() else {
        note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
        return result_unknown(projection);
    };
    let mut request = json!({ "id": task_id });
    if let Some(tenant) = &spec.tenant {
        request["tenant"] = json!(tenant);
    }
    let request = match serde_json::from_value(request) {
        Ok(request) => request,
        Err(_) => {
            note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
            return result_unknown(projection);
        }
    };
    let started = Instant::now();
    let response = tokio::time::timeout(FINISH_BUDGET, transport.get_task(params, &request)).await;
    let status = match response {
        Ok(Ok(task)) => {
            let value = serde_json::to_value(&task).unwrap_or(Value::Null);
            match projection.apply_task(&value) {
                Ok(Some(status)) => Some(status),
                _ => None,
            }
        }
        _ => None,
    };
    let outcome = match status {
        Some(status) => outcome_for_status(projection, status),
        None => {
            note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
            result_unknown(projection)
        }
    };
    logging::debug!(
        binding = spec.binding.label(),
        duration_ms = millis(started.elapsed()),
        count = 1,
        status = status_label(outcome.status()),
        operation = "query",
        "a2a task query finished"
    );
    outcome
}

async fn finish_cancelled(
    spec: &RunSpec,
    transport: &dyn Transport,
    params: &ServiceParams,
    projection: &mut Projection,
) -> A2aOutcome {
    let Some(task_id) = projection.task_id.clone() else {
        note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
        return result_unknown(projection);
    };
    let mut request = json!({ "id": task_id });
    if let Some(tenant) = &spec.tenant {
        request["tenant"] = json!(tenant);
    }
    let request = match serde_json::from_value(request) {
        Ok(request) => request,
        Err(_) => {
            note_degradation(&spec.degraded, ConnectorErrorCode::A2aResultUnknown);
            return result_unknown(projection);
        }
    };
    let started = Instant::now();
    let response =
        tokio::time::timeout(FINISH_BUDGET, transport.cancel_task(params, &request)).await;
    let confirmed = match response {
        Ok(Ok(task)) => {
            let value = serde_json::to_value(&task).unwrap_or(Value::Null);
            if confirms_cancel(&value, projection) {
                let _ = projection.apply_task(&value);
                true
            } else {
                false
            }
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
        "a2a task cancel finished"
    );
    outcome
}

fn confirms_cancel(task: &Value, projection: &Projection) -> bool {
    let id_matches = task.get("id").and_then(Value::as_str) == projection.task_id.as_deref();
    let context_matches = match (
        task.get("contextId").and_then(Value::as_str),
        projection.context_id.as_deref(),
    ) {
        (Some(remote), Some(known)) => remote == known,
        _ => true,
    };
    let canceled = task
        .get("status")
        .and_then(|status| status.get("state"))
        .and_then(Value::as_str)
        == Some("TASK_STATE_CANCELED");
    id_matches && context_matches && canceled
}

fn failed_timeout(projection: &Projection) -> A2aOutcome {
    projection.outcome(A2aStatus::Failed, Some(ConnectorError::timeout()))
}

fn protocol_failed(projection: &Projection) -> A2aOutcome {
    projection.outcome(A2aStatus::Failed, Some(ConnectorError::protocol_error()))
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
