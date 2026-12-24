use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::DirBuilder;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chromiumoxide::Browser;
use chromiumoxide::cdp::browser_protocol::accessibility::{
    AxNode, AxPropertyName, AxValue, GetFullAxTreeParams,
};
use chromiumoxide::cdp::browser_protocol::browser::{
    BrowserContextId, SetDownloadBehaviorBehavior, SetDownloadBehaviorParams,
};
use chromiumoxide::cdp::browser_protocol::dom::{
    BackendNodeId, EnableParams as DomEnableParams, FocusParams, GetBoxModelParams,
    ScrollIntoViewIfNeededParams,
};
use chromiumoxide::cdp::browser_protocol::fetch::{
    ContinueRequestParams, EnableParams as FetchEnableParams, EventRequestPaused,
    FailRequestParams, RequestPattern,
};
use chromiumoxide::cdp::browser_protocol::input::{
    DispatchKeyEventParams, DispatchKeyEventType, DispatchMouseEventParams, DispatchMouseEventType,
    InsertTextParams as InputInsertTextParams, MouseButton,
};
use chromiumoxide::cdp::browser_protocol::network::{ErrorReason, ResourceType};
use chromiumoxide::cdp::browser_protocol::page::{
    CaptureScreenshotFormat, EnableParams as PageEnableParams, EventScreencastFrame,
    GetFrameTreeParams, GetNavigationHistoryParams, NavigateParams, NavigateToHistoryEntryParams,
    ScreencastFrameAckParams, SetInterceptFileChooserDialogParams, StartScreencastFormat,
    StartScreencastParams, StopScreencastParams,
};
use chromiumoxide::cdp::browser_protocol::target::{
    CreateBrowserContextParams, CreateTargetParams, EventTargetCreated, GetTargetsParams,
};
use chromiumoxide::cdp::js_protocol::runtime::EvaluateParams;
use chromiumoxide::error::CdpError;
use chromiumoxide::handler::HandlerConfig;
use chromiumoxide::page::{Page, ScreenshotParams};
use futures::StreamExt;
use process_wrap::tokio::{CommandWrap, KillOnDrop};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::sync::{Notify, mpsc, watch};
use types::CancellationToken;
use types::TaskId;
use url::Url;
use uuid::Uuid;

use crate::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};

const ACTION_TIMEOUT: Duration = Duration::from_secs(30);
const CDP_TIMEOUT: Duration = Duration::from_secs(15);
const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(20);
const QUEUE_LIMIT: usize = 32;
const SNAPSHOT_PAGE_SIZE: usize = 60;
const SNAPSHOT_TEXT_LIMIT: usize = 500;
const READ_PAGE_SIZE: usize = 12_000;
const TABS_PAGE_SIZE: usize = 20;
const TAB_URL_LIMIT: usize = 2_000;
const TAB_TITLE_LIMIT: usize = 300;
const MAX_READ_TEXT_UTF16: usize = 512_000;
const MAX_SNAPSHOT_FRAMES: usize = 64;
const MAX_SNAPSHOT_NODES: usize = 20_000;
const MAX_SCREENSHOT_BYTES: usize = 16 * 1024 * 1024;
const EGRESS_PROXY_HEADER_LIMIT: usize = 16 * 1024;
const EGRESS_PROXY_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_TITLE_LIMIT: usize = 1_000;
const MAX_TEXT_LENGTH: usize = 20_000;
const MAX_REFERENCE_LENGTH: usize = 100;
const MAX_KEY_LENGTH: usize = 50;
const MAX_SCROLL_AMOUNT: u32 = 10_000;
const MAX_POINTER_COORDINATE: f64 = 100_000.0;
const MAX_WHEEL_DELTA: f64 = 10_000.0;
const FRAME_MAX_WIDTH: u32 = 1_280;
const FRAME_MAX_HEIGHT: u32 = 800;
const FRAME_MAX_BYTES: usize = 2 * 1024 * 1024;
const SCREENSHOT_QUALITY: i64 = 80;
const FRAME_QUALITY: i64 = 65;
const MAX_BROWSER_PROCESSES: usize = 4;
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(3);

type BackendFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ConnectorError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrowserSessionId(String);

impl BrowserSessionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn parse(text: &str) -> Result<Self, ConnectorError> {
        let uuid = Uuid::parse_str(text).map_err(|_| ConnectorError::invalid_request())?;
        Ok(Self(uuid.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for BrowserSessionId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for BrowserSessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrowserTabId(String);

impl BrowserTabId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn parse(text: &str) -> Result<Self, ConnectorError> {
        let uuid = Uuid::parse_str(text).map_err(|_| ConnectorError::invalid_request())?;
        Ok(Self(uuid.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for BrowserTabId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for BrowserTabId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BrowserOptions {
    executable_path: Option<PathBuf>,
    profile_root: Option<PathBuf>,
    allow_loopback: bool,
}

impl BrowserOptions {
    pub fn with_executable_path(mut self, path: PathBuf) -> Result<Self, ConnectorError> {
        if !path.is_absolute() {
            return Err(ConnectorError::invalid_request());
        }
        if !is_executable_file(&path) {
            return Err(ConnectorError::new(ConnectorErrorCode::BrowserMissing));
        }
        self.executable_path = Some(path);
        Ok(self)
    }

    pub fn with_profile_root(mut self, path: PathBuf) -> Result<Self, ConnectorError> {
        if !path.is_absolute() {
            return Err(ConnectorError::invalid_request());
        }
        self.profile_root = Some(path);
        Ok(self)
    }

    pub fn with_allow_loopback(mut self, allow: bool) -> Self {
        self.allow_loopback = allow;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BrowserStatus {
    Running,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BrowserMouseEvent {
    Move,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum BrowserMouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BrowserKeyEvent {
    Down,
    Up,
    Press,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum BrowserModifier {
    Alt,
    Control,
    Meta,
    Shift,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BrowserAction {
    Open {
        url: Option<String>,
    },
    Navigate {
        url: String,
    },
    Snapshot {
        offset: u32,
    },
    Read {
        offset: u32,
    },
    Click {
        reference: String,
    },
    Hover {
        reference: String,
    },
    Type {
        reference: String,
        text: String,
    },
    PressKey {
        key: String,
    },
    Scroll {
        direction: ScrollDirection,
        amount: u32,
    },
    Screenshot,
    Tabs {
        offset: u32,
    },
    NewTab {
        url: Option<String>,
    },
    SelectTab {
        tab_id: BrowserTabId,
    },
    CloseTab {
        tab_id: Option<BrowserTabId>,
    },
    Close,
}

#[derive(Clone, Debug)]
pub struct BrowserRequest {
    action: BrowserAction,
    session: Option<BrowserSessionId>,
}

impl BrowserRequest {
    pub fn new(action: BrowserAction) -> Self {
        Self {
            action,
            session: None,
        }
    }

    pub fn with_session(mut self, session: BrowserSessionId) -> Self {
        self.session = Some(session);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserPage {
    offset: u32,
    total: u32,
    next_offset: Option<u32>,
}

impl BrowserPage {
    pub fn offset(&self) -> u32 {
        self.offset
    }

    pub fn total(&self) -> u32 {
        self.total
    }

    pub fn next_offset(&self) -> Option<u32> {
        self.next_offset
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserTab {
    tab_id: BrowserTabId,
    url: String,
    title: String,
    active: bool,
}

impl BrowserTab {
    pub fn tab_id(&self) -> &BrowserTabId {
        &self.tab_id
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn active(&self) -> bool {
        self.active
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BrowserOutput {
    StateOnly,
    Snapshot {
        snapshot: String,
        page: BrowserPage,
    },
    Text {
        text: String,
        page: BrowserPage,
    },
    Tabs {
        tabs: Vec<BrowserTab>,
        page: BrowserPage,
    },
    Screenshot {
        jpeg: Arc<[u8]>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserResult {
    state: BrowserState,
    output: BrowserOutput,
}

impl BrowserResult {
    pub fn state(&self) -> &BrowserState {
        &self.state
    }

    pub fn output(&self) -> &BrowserOutput {
        &self.output
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserState {
    session_id: BrowserSessionId,
    tab_id: Option<BrowserTabId>,
    url: Option<String>,
    title: String,
    can_go_back: bool,
    can_go_forward: bool,
    status: BrowserStatus,
    input_generation: u64,
}

impl BrowserState {
    pub fn session_id(&self) -> &BrowserSessionId {
        &self.session_id
    }

    pub fn tab_id(&self) -> Option<&BrowserTabId> {
        self.tab_id.as_ref()
    }

    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn can_go_back(&self) -> bool {
        self.can_go_back
    }

    pub fn can_go_forward(&self) -> bool {
        self.can_go_forward
    }

    pub fn status(&self) -> BrowserStatus {
        self.status
    }

    pub fn input_generation(&self) -> u64 {
        self.input_generation
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserFrame {
    session_id: BrowserSessionId,
    tab_id: BrowserTabId,
    input_generation: u64,
    width: u32,
    height: u32,
    jpeg: Arc<[u8]>,
}

impl BrowserFrame {
    pub fn session_id(&self) -> &BrowserSessionId {
        &self.session_id
    }

    pub fn tab_id(&self) -> &BrowserTabId {
        &self.tab_id
    }

    pub fn input_generation(&self) -> u64 {
        self.input_generation
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn jpeg(&self) -> &Arc<[u8]> {
        &self.jpeg
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum BrowserEvent {
    State(BrowserState),
    Frame(BrowserFrame),
    Closed(BrowserSessionId),
    Error(ConnectorError),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BrowserInputTarget {
    session_id: BrowserSessionId,
    tab_id: BrowserTabId,
    input_revision: u64,
}

impl BrowserInputTarget {
    pub fn new(session_id: BrowserSessionId, tab_id: BrowserTabId, input_revision: u64) -> Self {
        Self {
            session_id,
            tab_id,
            input_revision,
        }
    }

    pub fn session_id(&self) -> &BrowserSessionId {
        &self.session_id
    }

    pub fn tab_id(&self) -> &BrowserTabId {
        &self.tab_id
    }

    pub fn input_revision(&self) -> u64 {
        self.input_revision
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BrowserInput {
    Mouse {
        event: BrowserMouseEvent,
        x: f64,
        y: f64,
        button: BrowserMouseButton,
        click_count: u8,
        modifiers: Vec<BrowserModifier>,
    },
    Click {
        x: f64,
        y: f64,
        button: BrowserMouseButton,
        click_count: u8,
        modifiers: Vec<BrowserModifier>,
    },
    Wheel {
        x: f64,
        y: f64,
        delta_x: f64,
        delta_y: f64,
        modifiers: Vec<BrowserModifier>,
    },
    Key {
        event: BrowserKeyEvent,
        key: String,
        modifiers: Vec<BrowserModifier>,
    },
    Text {
        text: String,
    },
    Release,
    Navigate {
        url: String,
    },
    Back,
    Forward,
    Reload,
}

pub struct BrowserEvents {
    subscriber: Arc<Subscriber>,
    runtime: Arc<Runtime>,
    session: Arc<Session>,
    prepared: bool,
}

impl BrowserEvents {
    pub async fn next(&mut self) -> Option<BrowserEvent> {
        if !self.prepared {
            self.prepared = true;
            if let Err(error) = self.runtime.ensure_stream(&self.session).await {
                self.subscriber.push(BrowserEvent::Error(error.clone()));
                self.runtime.fail_session(&self.session, error).await;
            }
        }
        self.subscriber.next().await
    }
}

impl Drop for BrowserEvents {
    fn drop(&mut self) {
        self.subscriber.deactivate();
        let runtime = self.runtime.clone();
        let session = self.session.clone();
        let subscriber = self.subscriber.clone();
        let last = {
            let mut state = lock(&session.state);
            state.subscribers = state.subscribers.saturating_sub(1);
            state.subscribers == 0
        };
        {
            let mut subscribers = lock(&session.subscribers);
            subscribers.retain(|entry| !Arc::ptr_eq(entry, &subscriber));
        }
        if last && let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                runtime.on_last_subscriber(&session).await;
            });
        }
    }
}

#[derive(Clone)]
pub struct BrowserClient {
    runtime: Arc<Runtime>,
}

impl BrowserClient {
    pub fn new(options: BrowserOptions) -> Result<Self, ConnectorError> {
        if let Some(path) = options.executable_path.as_ref()
            && (!path.is_absolute() || !is_executable_file(path))
        {
            return Err(ConnectorError::new(ConnectorErrorCode::BrowserMissing));
        }
        let allow_loopback = options.allow_loopback;
        let backend: Arc<dyn BrowserBackend> = Arc::new(RealBackend::new(options));
        Ok(Self {
            runtime: Arc::new_cyclic(|weak| Runtime::new(backend, allow_loopback, weak.clone())),
        })
    }

    #[cfg(test)]
    fn with_backend(backend: Arc<dyn BrowserBackend>) -> Self {
        Self::with_backend_policy(backend, true)
    }

    #[cfg(test)]
    fn with_backend_policy(backend: Arc<dyn BrowserBackend>, allow_loopback: bool) -> Self {
        Self {
            runtime: Arc::new_cyclic(|weak| Runtime::new(backend, allow_loopback, weak.clone())),
        }
    }

    pub async fn execute(
        &self,
        owner: &TaskId,
        request: BrowserRequest,
        context: RequestContext,
    ) -> Result<BrowserResult, ConnectorError> {
        self.runtime.execute(owner, request, context).await
    }

    pub async fn input(
        &self,
        owner: &TaskId,
        target: BrowserInputTarget,
        input: BrowserInput,
        context: RequestContext,
    ) -> Result<BrowserState, ConnectorError> {
        self.runtime.input(owner, target, input, context).await
    }

    pub fn subscribe(
        &self,
        owner: &TaskId,
        session: &BrowserSessionId,
    ) -> Result<BrowserEvents, ConnectorError> {
        self.runtime.subscribe(owner, session)
    }

    pub async fn close_owner(&self, owner: &TaskId) -> Result<(), ConnectorError> {
        self.runtime.close_owner(owner).await
    }

    pub async fn shutdown(&self) -> Result<(), ConnectorError> {
        self.runtime.shutdown().await
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ContextKey(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PageKey(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
struct PageInfo {
    url: Option<String>,
    raw_url: Option<String>,
    title: String,
    can_go_back: bool,
    can_go_forward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageDescriptor {
    page: PageKey,
    opener: Option<PageKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AxSnapshotNode {
    depth: usize,
    role: String,
    name: String,
    value: Option<String>,
    disabled: bool,
    checked: Option<String>,
    backend_node_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawFrame {
    jpeg: Arc<[u8]>,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryDirection {
    Back,
    Forward,
    Reload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseDispatch {
    Move,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WheelDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
struct MouseSpec {
    event: MouseDispatch,
    x: f64,
    y: f64,
    button: BrowserMouseButton,
    click_count: u8,
    modifiers: Vec<BrowserModifier>,
}

#[derive(Clone, Debug, PartialEq)]
struct WheelSpec {
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
    modifiers: Vec<BrowserModifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeySpec {
    key: String,
    code: Option<String>,
    virtual_key: i64,
    text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyChord {
    modifiers: Vec<BrowserModifier>,
    key: KeySpec,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyDispatch {
    Down,
    Up,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyStroke {
    event: KeyDispatch,
    key: KeySpec,
    modifiers: Vec<BrowserModifier>,
}

trait BrowserBackend: Send + Sync + 'static {
    fn ensure_started(&self, owner: TaskId) -> BackendFuture<'_, ()>;
    fn release_owner(&self, owner: TaskId) -> BackendFuture<'_, ()>;
    fn shutdown(&self) -> BackendFuture<'_, ()>;
    fn create_context(&self, owner: TaskId) -> BackendFuture<'_, ContextKey>;
    fn dispose_context(&self, context: ContextKey) -> BackendFuture<'_, ()>;
    fn new_page(&self, context: ContextKey) -> BackendFuture<'_, PageKey>;
    fn close_page(&self, page: PageKey) -> BackendFuture<'_, ()>;
    fn context_pages(&self, context: ContextKey) -> BackendFuture<'_, Vec<PageDescriptor>>;
    fn activate(&self, page: PageKey) -> BackendFuture<'_, ()>;
    fn navigate(&self, page: PageKey, url: &str) -> BackendFuture<'_, ()>;
    fn history(&self, page: PageKey, direction: HistoryDirection) -> BackendFuture<'_, ()>;
    fn page_info(&self, page: PageKey) -> BackendFuture<'_, PageInfo>;
    fn snapshot(&self, page: PageKey) -> BackendFuture<'_, Vec<AxSnapshotNode>>;
    fn text(&self, page: PageKey) -> BackendFuture<'_, String>;
    fn screenshot(&self, page: PageKey) -> BackendFuture<'_, Arc<[u8]>>;
    fn click(&self, page: PageKey, backend_node_id: i64) -> BackendFuture<'_, ()>;
    fn hover(&self, page: PageKey, backend_node_id: i64) -> BackendFuture<'_, ()>;
    fn type_text(&self, page: PageKey, backend_node_id: i64, text: &str) -> BackendFuture<'_, ()>;
    fn press_key(&self, page: PageKey, chord: &KeyChord) -> BackendFuture<'_, ()>;
    fn scroll(
        &self,
        page: PageKey,
        direction: WheelDirection,
        amount: f64,
    ) -> BackendFuture<'_, ()>;
    fn mouse(&self, page: PageKey, spec: &MouseSpec) -> BackendFuture<'_, ()>;
    fn wheel(&self, page: PageKey, spec: &WheelSpec) -> BackendFuture<'_, ()>;
    fn key(&self, page: PageKey, stroke: &KeyStroke) -> BackendFuture<'_, ()>;
    fn insert_text(&self, page: PageKey, text: &str) -> BackendFuture<'_, ()>;
    fn start_screencast(
        &self,
        page: PageKey,
        sink: mpsc::UnboundedSender<RawFrame>,
    ) -> BackendFuture<'_, ()>;
    fn stop_screencast(&self, page: PageKey) -> BackendFuture<'_, ()>;
    fn disconnect_events(&self) -> Option<mpsc::UnboundedReceiver<TaskId>>;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn connector_error(code: ConnectorErrorCode) -> ConnectorError {
    ConnectorError::new(code)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn truncate_utf16(text: &str, limit: usize) -> String {
    if utf16_len(text) <= limit {
        return text.to_owned();
    }
    let mut result = String::new();
    let mut length = 0;
    for character in text.chars() {
        let width = character.len_utf16();
        if length + width > limit {
            break;
        }
        result.push(character);
        length += width;
    }
    result
}

fn utf16_offset_to_byte(text: &str, offset: usize) -> Option<usize> {
    let mut length = 0;
    for (byte_index, character) in text.char_indices() {
        if length == offset {
            return Some(byte_index);
        }
        length += character.len_utf16();
        if length > offset {
            return None;
        }
    }
    (length == offset).then_some(text.len())
}

fn split_utf16(text: &str, offset: usize, limit: usize) -> Option<(String, usize)> {
    let start = utf16_offset_to_byte(text, offset)?;
    let mut result = String::new();
    let mut length = 0;
    for character in text[start..].chars() {
        let width = character.len_utf16();
        if length + width > limit {
            break;
        }
        result.push(character);
        length += width;
    }
    Some((result, length))
}

fn is_blocked_browser_host(url: &Url, allow_loopback: bool) -> bool {
    match url.host() {
        None => true,
        Some(url::Host::Domain(domain)) => {
            let normalized = domain.trim_end_matches('.').to_ascii_lowercase();
            if normalized == "localhost" || normalized.ends_with(".localhost") {
                return !allow_loopback;
            }
            false
        }
        Some(url::Host::Ipv4(ip)) => !crate::web::public_address(IpAddr::V4(ip), allow_loopback),
        Some(url::Host::Ipv6(ip)) => !crate::web::public_address(IpAddr::V6(ip), allow_loopback),
    }
}

fn validate_web_url(value: &str, allow_loopback: bool) -> Result<String, ConnectorError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ConnectorError::invalid_request());
    }
    let parsed = Url::parse(trimmed).map_err(|_| ConnectorError::invalid_request())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(ConnectorError::invalid_request());
    }
    if is_blocked_browser_host(&parsed, allow_loopback) {
        return Err(ConnectorError::permission_denied());
    }
    Ok(trimmed.to_owned())
}

fn allowed_document_url_with_policy(value: &str, allow_loopback: bool) -> bool {
    Url::parse(value).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https")
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && !is_blocked_browser_host(&parsed, allow_loopback)
    })
}

fn is_internal_popup_document(url: Option<&str>, allow_loopback: bool) -> bool {
    url.is_none_or(|value| {
        value.is_empty()
            || value.starts_with("about:blank")
            || value.starts_with("chrome-error://")
            || allowed_document_url_with_policy(value, allow_loopback)
    })
}

fn validate_reference(reference: &str) -> Result<(), ConnectorError> {
    let length = utf16_len(reference);
    if length == 0 || length > MAX_REFERENCE_LENGTH {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_text(text: &str, allow_empty: bool) -> Result<(), ConnectorError> {
    let length = utf16_len(text);
    if (!allow_empty && length == 0) || length > MAX_TEXT_LENGTH {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_key_text(key: &str) -> Result<(), ConnectorError> {
    let length = utf16_len(key);
    if length == 0 || length > MAX_KEY_LENGTH {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_modifiers(modifiers: &[BrowserModifier]) -> Result<(), ConnectorError> {
    let unique: HashSet<BrowserModifier> = modifiers.iter().copied().collect();
    if unique.len() != modifiers.len() {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_pointer(value: f64) -> Result<(), ConnectorError> {
    if !value.is_finite() || value.abs() > MAX_POINTER_COORDINATE {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn validate_click_count(count: u8) -> Result<(), ConnectorError> {
    if matches!(count, 1 | 2) {
        Ok(())
    } else {
        Err(ConnectorError::invalid_request())
    }
}

fn validate_action(
    action: BrowserAction,
    allow_loopback: bool,
) -> Result<BrowserAction, ConnectorError> {
    match action {
        BrowserAction::Open { url } => Ok(BrowserAction::Open {
            url: url
                .map(|value| validate_web_url(&value, allow_loopback))
                .transpose()?,
        }),
        BrowserAction::Navigate { url } => Ok(BrowserAction::Navigate {
            url: validate_web_url(&url, allow_loopback)?,
        }),
        BrowserAction::Snapshot { offset } => Ok(BrowserAction::Snapshot { offset }),
        BrowserAction::Read { offset } => Ok(BrowserAction::Read { offset }),
        BrowserAction::Click { reference } => {
            validate_reference(&reference)?;
            Ok(BrowserAction::Click { reference })
        }
        BrowserAction::Hover { reference } => {
            validate_reference(&reference)?;
            Ok(BrowserAction::Hover { reference })
        }
        BrowserAction::Type { reference, text } => {
            validate_reference(&reference)?;
            validate_text(&text, true)?;
            Ok(BrowserAction::Type { reference, text })
        }
        BrowserAction::PressKey { key } => {
            parse_chord(&key)?;
            Ok(BrowserAction::PressKey { key })
        }
        BrowserAction::Scroll { direction, amount } => {
            if amount == 0 || amount > MAX_SCROLL_AMOUNT {
                return Err(ConnectorError::invalid_request());
            }
            Ok(BrowserAction::Scroll { direction, amount })
        }
        BrowserAction::Screenshot => Ok(BrowserAction::Screenshot),
        BrowserAction::Tabs { offset } => Ok(BrowserAction::Tabs { offset }),
        BrowserAction::NewTab { url } => Ok(BrowserAction::NewTab {
            url: url
                .map(|value| validate_web_url(&value, allow_loopback))
                .transpose()?,
        }),
        BrowserAction::SelectTab { tab_id } => Ok(BrowserAction::SelectTab { tab_id }),
        BrowserAction::CloseTab { tab_id } => Ok(BrowserAction::CloseTab { tab_id }),
        BrowserAction::Close => Ok(BrowserAction::Close),
    }
}

fn validate_input(input: &BrowserInput, allow_loopback: bool) -> Result<(), ConnectorError> {
    match input {
        BrowserInput::Mouse {
            x,
            y,
            click_count,
            modifiers,
            ..
        } => {
            validate_pointer(*x)?;
            validate_pointer(*y)?;
            validate_click_count(*click_count)?;
            validate_modifiers(modifiers)
        }
        BrowserInput::Click {
            x,
            y,
            click_count,
            modifiers,
            ..
        } => {
            validate_pointer(*x)?;
            validate_pointer(*y)?;
            validate_click_count(*click_count)?;
            validate_modifiers(modifiers)
        }
        BrowserInput::Wheel {
            x,
            y,
            delta_x,
            delta_y,
            modifiers,
        } => {
            validate_pointer(*x)?;
            validate_pointer(*y)?;
            if !delta_x.is_finite()
                || !delta_y.is_finite()
                || delta_x.abs() > MAX_WHEEL_DELTA
                || delta_y.abs() > MAX_WHEEL_DELTA
            {
                return Err(ConnectorError::invalid_request());
            }
            validate_modifiers(modifiers)
        }
        BrowserInput::Key {
            event,
            key,
            modifiers,
        } => {
            validate_key_text(key)?;
            validate_modifiers(modifiers)?;
            match event {
                BrowserKeyEvent::Press => {
                    parse_chord(key)?;
                }
                BrowserKeyEvent::Down | BrowserKeyEvent::Up => {
                    key_spec(key).ok_or_else(ConnectorError::invalid_request)?;
                }
            }
            Ok(())
        }
        BrowserInput::Text { text } => validate_text(text, false),
        BrowserInput::Release
        | BrowserInput::Back
        | BrowserInput::Forward
        | BrowserInput::Reload => Ok(()),
        BrowserInput::Navigate { url } => {
            validate_web_url(url, allow_loopback)?;
            Ok(())
        }
    }
}

fn modifier_name(modifier: BrowserModifier) -> &'static str {
    match modifier {
        BrowserModifier::Alt => "Alt",
        BrowserModifier::Control => "Control",
        BrowserModifier::Meta => "Meta",
        BrowserModifier::Shift => "Shift",
    }
}

fn modifier_bits(modifiers: &[BrowserModifier]) -> i64 {
    modifiers.iter().fold(0, |bits, modifier| {
        bits | match modifier {
            BrowserModifier::Alt => 1,
            BrowserModifier::Control => 2,
            BrowserModifier::Meta => 4,
            BrowserModifier::Shift => 8,
        }
    })
}

fn mouse_button_value(button: BrowserMouseButton) -> MouseButton {
    match button {
        BrowserMouseButton::Left => MouseButton::Left,
        BrowserMouseButton::Right => MouseButton::Right,
        BrowserMouseButton::Middle => MouseButton::Middle,
    }
}

fn mouse_button_mask(button: BrowserMouseButton) -> i64 {
    match button {
        BrowserMouseButton::Left => 1,
        BrowserMouseButton::Right => 2,
        BrowserMouseButton::Middle => 4,
    }
}

fn dispatch_mouse_event(event: MouseDispatch) -> DispatchMouseEventType {
    match event {
        MouseDispatch::Move => DispatchMouseEventType::MouseMoved,
        MouseDispatch::Down => DispatchMouseEventType::MousePressed,
        MouseDispatch::Up => DispatchMouseEventType::MouseReleased,
    }
}

fn dispatch_key_event(event: KeyDispatch) -> DispatchKeyEventType {
    match event {
        KeyDispatch::Down => DispatchKeyEventType::KeyDown,
        KeyDispatch::Up => DispatchKeyEventType::KeyUp,
    }
}

fn parse_chord(value: &str) -> Result<KeyChord, ConnectorError> {
    let parts: Vec<&str> = if value == "+" {
        vec![value]
    } else {
        value.split('+').collect()
    };
    let mut modifiers = Vec::new();
    for part in &parts[..parts.len().saturating_sub(1)] {
        let normalized = match *part {
            "Ctrl" | "Control" => BrowserModifier::Control,
            "Cmd" | "Command" | "Meta" => BrowserModifier::Meta,
            "Alt" => BrowserModifier::Alt,
            "Shift" => BrowserModifier::Shift,
            _ => return Err(ConnectorError::invalid_request()),
        };
        if !modifiers.contains(&normalized) {
            modifiers.push(normalized);
        }
    }
    let key_name = parts
        .last()
        .copied()
        .ok_or_else(ConnectorError::invalid_request)?;
    let key = key_spec(key_name).ok_or_else(ConnectorError::invalid_request)?;
    Ok(KeyChord { modifiers, key })
}

fn key_spec(name: &str) -> Option<KeySpec> {
    let name = match name {
        "Ctrl" => "Control",
        "Cmd" | "Command" => "Meta",
        other => other,
    };
    let named = match name {
        "Alt" => Some(("Alt", "AltLeft", 18, None)),
        "Control" => Some(("Control", "ControlLeft", 17, None)),
        "Meta" => Some(("Meta", "MetaLeft", 91, None)),
        "Shift" => Some(("Shift", "ShiftLeft", 16, None)),
        "Enter" => Some(("Enter", "Enter", 13, Some("\r"))),
        "Tab" => Some(("Tab", "Tab", 9, Some("\t"))),
        "Escape" => Some(("Escape", "Escape", 27, None)),
        "Backspace" => Some(("Backspace", "Backspace", 8, None)),
        "Delete" => Some(("Delete", "Delete", 46, None)),
        "Space" => Some((" ", "Space", 32, Some(" "))),
        "ArrowUp" => Some(("ArrowUp", "ArrowUp", 38, None)),
        "ArrowDown" => Some(("ArrowDown", "ArrowDown", 40, None)),
        "ArrowLeft" => Some(("ArrowLeft", "ArrowLeft", 37, None)),
        "ArrowRight" => Some(("ArrowRight", "ArrowRight", 39, None)),
        "Home" => Some(("Home", "Home", 36, None)),
        "End" => Some(("End", "End", 35, None)),
        "PageUp" => Some(("PageUp", "PageUp", 33, None)),
        "PageDown" => Some(("PageDown", "PageDown", 34, None)),
        "Insert" => Some(("Insert", "Insert", 45, None)),
        _ => None,
    };
    if let Some((key, code, virtual_key, text)) = named {
        return Some(KeySpec {
            key: key.to_owned(),
            code: Some(code.to_owned()),
            virtual_key,
            text: text.map(str::to_owned),
        });
    }
    if let Some(rest) = name.strip_prefix('F')
        && let Ok(number) = rest.parse::<u8>()
        && (1..=12).contains(&number)
    {
        return Some(KeySpec {
            key: name.to_owned(),
            code: Some(name.to_owned()),
            virtual_key: 111 + i64::from(number),
            text: None,
        });
    }
    let mut characters = name.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        return None;
    }
    let (code, virtual_key) = match character {
        'a'..='z' => (
            Some(format!("Key{}", character.to_ascii_uppercase())),
            i64::from(character.to_ascii_uppercase() as u8),
        ),
        'A'..='Z' => (Some(format!("Key{character}")), i64::from(character as u8)),
        '0'..='9' => (
            Some(format!("Digit{character}")),
            i64::from(character as u8),
        ),
        '-' => (Some("Minus".to_owned()), 189),
        '=' => (Some("Equal".to_owned()), 187),
        '[' => (Some("BracketLeft".to_owned()), 219),
        ']' => (Some("BracketRight".to_owned()), 221),
        '\\' => (Some("Backslash".to_owned()), 220),
        ';' => (Some("Semicolon".to_owned()), 186),
        '\'' => (Some("Quote".to_owned()), 222),
        ',' => (Some("Comma".to_owned()), 188),
        '.' => (Some("Period".to_owned()), 190),
        '/' => (Some("Slash".to_owned()), 191),
        '`' => (Some("Backquote".to_owned()), 192),
        '+' => (Some("Equal".to_owned()), 187),
        _ => (None, 0),
    };
    Some(KeySpec {
        key: character.to_string(),
        code,
        virtual_key,
        text: Some(character.to_string()),
    })
}

pub(crate) fn free_port_file_path(profile: &Path) -> PathBuf {
    profile.join("DevToolsActivePort")
}

pub(crate) fn handler_config() -> HandlerConfig {
    HandlerConfig {
        ignore_https_errors: false,
        ..HandlerConfig::default()
    }
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(target_os = "macos")]
fn home_directory() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

#[cfg(target_os = "macos")]
pub(crate) fn candidate_executables() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = home_directory() {
        roots.push(home.join("Applications"));
    }
    roots
        .into_iter()
        .flat_map(|root| {
            [
                ("Google Chrome.app", "Google Chrome"),
                ("Microsoft Edge.app", "Microsoft Edge"),
                ("Chromium.app", "Chromium"),
            ]
            .into_iter()
            .map(move |(bundle, executable)| {
                root.join(bundle)
                    .join("Contents")
                    .join("MacOS")
                    .join(executable)
            })
        })
        .collect()
}

#[cfg(windows)]
pub(crate) fn candidate_executables() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for variable in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
        if let Some(value) = std::env::var_os(variable) {
            roots.push(PathBuf::from(value));
        }
    }
    roots
        .into_iter()
        .flat_map(|root| {
            [
                root.join("Microsoft")
                    .join("Edge")
                    .join("Application")
                    .join("msedge.exe"),
                root.join("Google")
                    .join("Chrome")
                    .join("Application")
                    .join("chrome.exe"),
                root.join("Chromium").join("Application").join("chrome.exe"),
            ]
            .into_iter()
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn candidate_executables() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .flat_map(|root| {
            [
                "google-chrome",
                "google-chrome-stable",
                "chromium",
                "chromium-browser",
                "microsoft-edge",
                "microsoft-edge-stable",
            ]
            .into_iter()
            .map(move |name| root.join(name))
        })
        .collect()
}

fn decode_base64(value: &str) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(value.len() / 4 * 3);
    let mut buffer = 0_u32;
    let mut bits = 0_u32;
    for byte in value.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'a'..=b'z' => u32::from(byte - b'a') + 26,
            b'0'..=b'9' => u32::from(byte - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\r' | b'\n' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | digit;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(output)
}

struct Runtime {
    backend: Arc<dyn BrowserBackend>,
    allow_loopback: bool,
    state: Mutex<RuntimeState>,
    owner_locks: Mutex<HashMap<TaskId, std::sync::Weak<tokio::sync::Mutex<()>>>>,
    watcher_started: AtomicBool,
    shutting_down: AtomicBool,
    shutdown_lock: tokio::sync::Mutex<()>,
    shutdown: watch::Sender<Option<Result<(), ConnectorError>>>,
    weak_self: std::sync::Weak<Runtime>,
}

struct RuntimeState {
    sessions: HashMap<BrowserSessionId, Arc<Session>>,
    owners: HashMap<TaskId, BrowserSessionId>,
    owner_epochs: HashMap<TaskId, u64>,
}

struct Session {
    id: BrowserSessionId,
    owner: TaskId,
    context: ContextKey,
    allow_loopback: bool,
    state: Mutex<SessionState>,
    exec: tokio::sync::Mutex<()>,
    waiting: AtomicUsize,
    subscribers: Mutex<Vec<Arc<Subscriber>>>,
    stream_lock: tokio::sync::Mutex<()>,
    close_lock: tokio::sync::Mutex<()>,
    created: Instant,
}

struct SessionState {
    tabs: Vec<TabEntry>,
    active: Option<BrowserTabId>,
    url: Option<String>,
    title: String,
    can_go_back: bool,
    can_go_forward: bool,
    input_generation: u64,
    ref_generation: u64,
    refs: HashMap<String, RefEntry>,
    snapshot: Option<SnapshotCache>,
    held: HeldInput,
    subscribers: usize,
    latest_frame: Option<BrowserFrame>,
    streaming_page: Option<PageKey>,
    closed: bool,
}

struct TabEntry {
    id: BrowserTabId,
    page: PageKey,
    url: Option<String>,
    title: String,
}

struct RefEntry {
    page: PageKey,
    backend_node_id: i64,
    generation: u64,
}

struct SnapshotCache {
    page: PageKey,
    generation: u64,
    nodes: Vec<CachedSnapshotNode>,
}

struct CachedSnapshotNode {
    depth: usize,
    role: String,
    name: String,
    value: Option<String>,
    disabled: bool,
    checked: Option<String>,
    reference: Option<String>,
}

#[derive(Default)]
struct HeldInput {
    tab: Option<BrowserTabId>,
    generation: u64,
    keys: BTreeMap<String, KeySpec>,
    buttons: BTreeMap<BrowserMouseButton, (f64, f64)>,
}

struct Subscriber {
    slot: Mutex<SubscriberSlot>,
    notify: Notify,
}

struct SubscriberSlot {
    state: Option<BrowserState>,
    frame: Option<BrowserFrame>,
    terminal: Option<BrowserEvent>,
    active: bool,
    finished: bool,
}

impl Subscriber {
    fn new(state: BrowserState, frame: Option<BrowserFrame>) -> Self {
        Self {
            slot: Mutex::new(SubscriberSlot {
                state: Some(state),
                frame,
                terminal: None,
                active: true,
                finished: false,
            }),
            notify: Notify::new(),
        }
    }

    fn push(&self, event: BrowserEvent) {
        {
            let mut slot = lock(&self.slot);
            if !slot.active || slot.finished {
                return;
            }
            match event {
                BrowserEvent::State(state) => {
                    if slot
                        .frame
                        .as_ref()
                        .is_some_and(|frame| Some(frame.tab_id()) != state.tab_id())
                    {
                        slot.frame = None;
                    }
                    slot.state = Some(state);
                }
                BrowserEvent::Frame(frame) => {
                    slot.frame = Some(frame);
                }
                BrowserEvent::Closed(session) => {
                    slot.frame = None;
                    slot.terminal = Some(BrowserEvent::Closed(session));
                    slot.finished = false;
                }
                BrowserEvent::Error(error) => {
                    slot.frame = None;
                    slot.terminal = Some(BrowserEvent::Error(error));
                    slot.finished = false;
                }
            }
        }
        self.notify.notify_one();
    }

    fn deactivate(&self) {
        {
            let mut slot = lock(&self.slot);
            slot.active = false;
        }
        self.notify.notify_one();
    }

    async fn next(&self) -> Option<BrowserEvent> {
        loop {
            let notified = self.notify.notified();
            {
                let mut slot = lock(&self.slot);
                if slot.finished {
                    return None;
                }
                if let Some(state) = slot.state.take() {
                    return Some(BrowserEvent::State(state));
                }
                if let Some(frame) = slot.frame.take() {
                    return Some(BrowserEvent::Frame(frame));
                }
                if let Some(terminal) = slot.terminal.take() {
                    slot.finished = true;
                    return Some(terminal);
                }
                if !slot.active {
                    return None;
                }
            }
            notified.await;
        }
    }
}

impl Runtime {
    fn new(
        backend: Arc<dyn BrowserBackend>,
        allow_loopback: bool,
        weak_self: std::sync::Weak<Runtime>,
    ) -> Self {
        let (shutdown, _) = watch::channel(None);
        Self {
            backend,
            allow_loopback,
            state: Mutex::new(RuntimeState {
                sessions: HashMap::new(),
                owners: HashMap::new(),
                owner_epochs: HashMap::new(),
            }),
            owner_locks: Mutex::new(HashMap::new()),
            watcher_started: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            shutdown_lock: tokio::sync::Mutex::new(()),
            shutdown,
            weak_self,
        }
    }

    fn session_for(
        &self,
        owner: &TaskId,
        session_id: &BrowserSessionId,
    ) -> Result<Arc<Session>, ConnectorError> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(connector_error(ConnectorErrorCode::BrowserDisconnected));
        }
        let session = {
            let state = lock(&self.state);
            state.sessions.get(session_id).cloned()
        };
        let session = session
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserSessionUnavailable))?;
        if session.owner != *owner {
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        if lock(&session.state).closed {
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        Ok(session)
    }

    fn optional_session_for(
        &self,
        owner: &TaskId,
        session_id: &BrowserSessionId,
    ) -> Result<Option<Arc<Session>>, ConnectorError> {
        let session = {
            let state = lock(&self.state);
            state.sessions.get(session_id).cloned()
        };
        match session {
            Some(session) if session.owner == *owner => Ok(Some(session)),
            Some(_) => Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            )),
            None => Ok(None),
        }
    }

    fn current_session(&self, owner: &TaskId) -> Result<Arc<Session>, ConnectorError> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(connector_error(ConnectorErrorCode::BrowserDisconnected));
        }
        let session = {
            let state = lock(&self.state);
            state
                .owners
                .get(owner)
                .and_then(|session_id| state.sessions.get(session_id))
                .cloned()
        };
        let session = session
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserSessionUnavailable))?;
        if lock(&session.state).closed {
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        Ok(session)
    }

    fn owner_epoch(&self, owner: &TaskId) -> u64 {
        lock(&self.state)
            .owner_epochs
            .get(owner)
            .copied()
            .unwrap_or_default()
    }

    fn owner_lock(&self, owner: &TaskId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = lock(&self.owner_locks);
        if let Some(existing) = locks.get(owner).and_then(std::sync::Weak::upgrade) {
            return existing;
        }
        locks.retain(|_, weak| weak.strong_count() > 0);
        let entry = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert(owner.clone(), Arc::downgrade(&entry));
        entry
    }

    fn ensure_watcher(self: &Arc<Self>) {
        if self.watcher_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(mut receiver) = self.backend.disconnect_events() else {
            self.watcher_started.store(false, Ordering::SeqCst);
            return;
        };
        let weak = self.weak_self.clone();
        tokio::spawn(async move {
            while let Some(owner) = receiver.recv().await {
                let Some(runtime) = weak.upgrade() else {
                    return;
                };
                let sessions: Vec<Arc<Session>> = {
                    let state = lock(&runtime.state);
                    state
                        .sessions
                        .values()
                        .filter(|session| session.owner == owner)
                        .cloned()
                        .collect()
                };
                for session in sessions {
                    runtime
                        .close_session(
                            &session,
                            Some(connector_error(ConnectorErrorCode::BrowserDisconnected)),
                        )
                        .await;
                }
                runtime.release_owner(&owner).await;
            }
        });
    }

    fn check_deadline(
        &self,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        if cancel.is_cancelled() {
            return Err(ConnectorError::cancelled());
        }
        if Instant::now() >= deadline {
            return Err(ConnectorError::timeout());
        }
        Ok(())
    }

    fn request_deadline(&self, context: &RequestContext) -> Instant {
        let now = Instant::now();
        let capped = now.checked_add(ACTION_TIMEOUT).unwrap_or(now);
        context.deadline().min(capped)
    }

    fn sub_deadline(&self, deadline: Instant, duration: Duration) -> Instant {
        let now = Instant::now();
        now.checked_add(duration).unwrap_or(now).min(deadline)
    }

    async fn acquire<'a>(
        &self,
        session: &'a Arc<Session>,
        deadline: Instant,
        cancel: &CancellationToken,
        bypass_limit: bool,
    ) -> Result<tokio::sync::MutexGuard<'a, ()>, ConnectorError> {
        struct WaitingGuard<'a>(&'a AtomicUsize);
        impl Drop for WaitingGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        self.check_deadline(deadline, cancel)?;
        let waiting = session.waiting.fetch_add(1, Ordering::SeqCst) + 1;
        let _waiting_guard = WaitingGuard(&session.waiting);
        if !bypass_limit && waiting > QUEUE_LIMIT {
            logging::debug!(
                session_id = %session.id,
                count = waiting,
                code = %ConnectorErrorCode::BrowserBusy.code(),
                "connectors.browser_queue_full"
            );
            return Err(connector_error(ConnectorErrorCode::BrowserBusy));
        }
        with_deadline(session.exec.lock(), deadline, cancel).await
    }

    async fn execute(
        self: &Arc<Self>,
        owner: &TaskId,
        request: BrowserRequest,
        context: RequestContext,
    ) -> Result<BrowserResult, ConnectorError> {
        let started = Instant::now();
        let action = validate_action(request.action, self.allow_loopback)?;
        let deadline = self.request_deadline(&context);
        let cancel = context.cancellation().clone();
        self.check_deadline(deadline, &cancel)?;
        self.ensure_watcher();
        let session = match request.session {
            Some(session_id) => self.session_for(owner, &session_id)?,
            None => match action {
                BrowserAction::Open { .. } => self.ensure_session(owner, deadline, &cancel).await?,
                _ => self.current_session(owner)?,
            },
        };
        let guard = self.acquire(&session, deadline, &cancel, false).await?;
        let result = self.run_action(&session, action, deadline, &cancel).await;
        if let Err(error) = &result
            && matches!(
                error.kind(),
                ConnectorErrorCode::Cancelled
                    | ConnectorErrorCode::Timeout
                    | ConnectorErrorCode::BrowserDisconnected
            )
        {
            self.close_session(&session, Some(error.clone())).await;
        }
        drop(guard);
        self.log_execute(&session, started, &result);
        result
    }

    fn log_execute(
        &self,
        session: &Arc<Session>,
        started: Instant,
        result: &Result<BrowserResult, ConnectorError>,
    ) {
        let duration_ms = started.elapsed().as_millis() as u64;
        match result {
            Ok(value) => {
                let output = match value.output() {
                    BrowserOutput::StateOnly => "state",
                    BrowserOutput::Snapshot { .. } => "snapshot",
                    BrowserOutput::Text { .. } => "text",
                    BrowserOutput::Tabs { .. } => "tabs",
                    BrowserOutput::Screenshot { .. } => "screenshot",
                };
                logging::debug!(
                    session_id = %session.id,
                    owner_id = %session.owner,
                    phase = output,
                    duration_ms,
                    generation = value.state().input_generation(),
                    "connectors.browser_action_finished"
                );
            }
            Err(error) => {
                logging::debug!(
                    session_id = %session.id,
                    owner_id = %session.owner,
                    duration_ms,
                    code = %error.code(),
                    "connectors.browser_action_failed"
                );
            }
        }
    }

    async fn release_owner(&self, owner: &TaskId) {
        if let Err(error) = self.backend.release_owner(owner.clone()).await {
            logging::debug!(owner_id = %owner, phase = "release", code = %error.code(), "connectors.browser_owner_release_failed");
        }
    }

    async fn ensure_session(
        self: &Arc<Self>,
        owner: &TaskId,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Arc<Session>, ConnectorError> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(connector_error(ConnectorErrorCode::BrowserDisconnected));
        }
        if let Ok(session) = self.current_session(owner) {
            return Ok(session);
        }
        let owner_lock = self.owner_lock(owner);
        let epoch = self.owner_epoch(owner);
        let _owner_guard = with_deadline(owner_lock.lock_owned(), deadline, cancel).await?;
        if self.owner_epoch(owner) != epoch {
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        if let Ok(session) = self.current_session(owner) {
            return Ok(session);
        }
        self.check_deadline(deadline, cancel)?;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(connector_error(ConnectorErrorCode::BrowserDisconnected));
        }
        let started = Instant::now();
        match with_deadline(
            self.backend.ensure_started(owner.clone()),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(error)) | Err(error) => {
                logging::warn!(
                    owner_id = %owner,
                    phase = "launch",
                    duration_ms = started.elapsed().as_millis() as u64,
                    code = %error.code(),
                    "connectors.browser_launch_failed"
                );
                self.release_owner(owner).await;
                return Err(error);
            }
        }
        let context = match with_deadline(
            self.backend.create_context(owner.clone()),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await
        {
            Ok(Ok(context)) => context,
            Ok(Err(error)) | Err(error) => {
                logging::warn!(owner_id = %owner, phase = "context", code = %error.code(), "connectors.browser_context_failed");
                self.release_owner(owner).await;
                return Err(error);
            }
        };
        let page = match with_deadline(
            self.backend.new_page(context),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await
        {
            Ok(Ok(page)) => page,
            Ok(Err(error)) | Err(error) => {
                if let Err(cleanup) = self.backend.dispose_context(context).await {
                    logging::debug!(owner_id = %owner, phase = "cleanup", code = %cleanup.code(), "connectors.browser_cleanup_failed");
                }
                self.release_owner(owner).await;
                return Err(error);
            }
        };
        let session = Arc::new(Session {
            id: BrowserSessionId::new(),
            owner: owner.clone(),
            context,
            allow_loopback: self.allow_loopback,
            state: Mutex::new(SessionState {
                tabs: vec![TabEntry {
                    id: BrowserTabId::new(),
                    page,
                    url: None,
                    title: String::new(),
                }],
                active: None,
                url: None,
                title: String::new(),
                can_go_back: false,
                can_go_forward: false,
                input_generation: 0,
                ref_generation: 0,
                refs: HashMap::new(),
                snapshot: None,
                held: HeldInput::default(),
                subscribers: 0,
                latest_frame: None,
                streaming_page: None,
                closed: false,
            }),
            exec: tokio::sync::Mutex::new(()),
            waiting: AtomicUsize::new(0),
            subscribers: Mutex::new(Vec::new()),
            stream_lock: tokio::sync::Mutex::new(()),
            close_lock: tokio::sync::Mutex::new(()),
            created: Instant::now(),
        });
        {
            let mut state = lock(&session.state);
            state.active = state.tabs.first().map(|tab| tab.id.clone());
        }
        {
            let mut runtime = lock(&self.state);
            if self.shutting_down.load(Ordering::SeqCst) {
                drop(runtime);
                if let Err(error) = self.backend.dispose_context(context).await {
                    logging::debug!(owner_id = %owner, phase = "cleanup", code = %error.code(), "connectors.browser_cleanup_failed");
                }
                return Err(connector_error(ConnectorErrorCode::BrowserDisconnected));
            }
            runtime.sessions.insert(session.id.clone(), session.clone());
            runtime.owners.insert(owner.clone(), session.id.clone());
        }
        logging::info!(
            session_id = %session.id,
            owner_id = %owner,
            phase = "open",
            duration_ms = started.elapsed().as_millis() as u64,
            "connectors.browser_session_opened"
        );
        Ok(session)
    }

    async fn run_action(
        &self,
        session: &Arc<Session>,
        action: BrowserAction,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<BrowserResult, ConnectorError> {
        self.check_deadline(deadline, cancel)?;
        if lock(&session.state).closed {
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        match action {
            BrowserAction::Close => {
                self.close_session(session, None).await;
                let state = session.state();
                return Ok(BrowserResult {
                    state,
                    output: BrowserOutput::StateOnly,
                });
            }
            BrowserAction::Open { url } => {
                if let Some(url) = url {
                    self.invalidate_for_action(session, deadline, cancel)
                        .await?;
                    self.navigate_active(session, &url, deadline, cancel)
                        .await?;
                    self.sync_tabs(session, deadline, cancel).await?;
                }
            }
            BrowserAction::Navigate { url } => {
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                self.navigate_active(session, &url, deadline, cancel)
                    .await?;
                self.sync_tabs(session, deadline, cancel).await?;
            }
            BrowserAction::Snapshot { offset } => {
                let output = self.snapshot(session, offset, deadline, cancel).await?;
                self.refresh_state(session, deadline, cancel).await?;
                return Ok(BrowserResult {
                    state: session.state(),
                    output,
                });
            }
            BrowserAction::Read { offset } => {
                let output = self.read(session, offset, deadline, cancel).await?;
                self.refresh_state(session, deadline, cancel).await?;
                return Ok(BrowserResult {
                    state: session.state(),
                    output,
                });
            }
            BrowserAction::Click { reference } => {
                let (page, node) = self.resolve_reference(session, &reference)?;
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                let result = with_deadline(
                    self.backend.click(page, node),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
                self.sync_tabs(session, deadline, cancel).await?;
            }
            BrowserAction::Hover { reference } => {
                let (page, node) = self.resolve_reference(session, &reference)?;
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                let result = with_deadline(
                    self.backend.hover(page, node),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
            }
            BrowserAction::Type { reference, text } => {
                let (page, node) = self.resolve_reference(session, &reference)?;
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                let result = with_deadline(
                    self.backend.type_text(page, node, &text),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
                self.sync_tabs(session, deadline, cancel).await?;
            }
            BrowserAction::PressKey { key } => {
                let chord = parse_chord(&key)?;
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                let (page, _) = self.active_page(session)?;
                let result = with_deadline(
                    self.backend.press_key(page, &chord),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
                self.sync_tabs(session, deadline, cancel).await?;
            }
            BrowserAction::Scroll { direction, amount } => {
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                let (page, _) = self.active_page(session)?;
                let direction = match direction {
                    ScrollDirection::Up => WheelDirection::Up,
                    ScrollDirection::Down => WheelDirection::Down,
                    ScrollDirection::Left => WheelDirection::Left,
                    ScrollDirection::Right => WheelDirection::Right,
                };
                let result = with_deadline(
                    self.backend.scroll(page, direction, f64::from(amount)),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
            }
            BrowserAction::Screenshot => {
                let (page, _) = self.active_page(session)?;
                let jpeg = with_deadline(
                    self.backend.screenshot(page),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await??;
                self.refresh_state(session, deadline, cancel).await?;
                return Ok(BrowserResult {
                    state: session.state(),
                    output: BrowserOutput::Screenshot { jpeg },
                });
            }
            BrowserAction::Tabs { offset } => {
                self.sync_tabs(session, deadline, cancel).await?;
                let output = self.tabs_output(session, offset, deadline, cancel).await?;
                self.refresh_state(session, deadline, cancel).await?;
                return Ok(BrowserResult {
                    state: session.state(),
                    output,
                });
            }
            BrowserAction::NewTab { url } => {
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                self.new_tab(session, deadline, cancel).await?;
                if let Some(url) = url {
                    self.navigate_active(session, &url, deadline, cancel)
                        .await?;
                }
            }
            BrowserAction::SelectTab { tab_id } => {
                self.select_tab(session, &tab_id, deadline, cancel).await?;
            }
            BrowserAction::CloseTab { tab_id } => {
                self.close_tab(session, tab_id, deadline, cancel).await?;
                if lock(&session.state).closed {
                    let state = session.state();
                    return Ok(BrowserResult {
                        state,
                        output: BrowserOutput::StateOnly,
                    });
                }
            }
        }
        self.refresh_state(session, deadline, cancel).await?;
        Ok(BrowserResult {
            state: session.state(),
            output: BrowserOutput::StateOnly,
        })
    }

    async fn handle_action_error(
        &self,
        session: &Arc<Session>,
        error: ConnectorError,
    ) -> Result<(), ConnectorError> {
        if matches!(
            error.kind(),
            ConnectorErrorCode::Cancelled
                | ConnectorErrorCode::Timeout
                | ConnectorErrorCode::BrowserDisconnected
        ) {
            self.close_session(session, Some(error.clone())).await;
        }
        Err(error)
    }

    fn active_page(
        &self,
        session: &Arc<Session>,
    ) -> Result<(PageKey, BrowserTabId), ConnectorError> {
        let state = lock(&session.state);
        let tab_id = state
            .active
            .clone()
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
        let tab = state
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
        Ok((tab.page, tab_id))
    }

    fn resolve_reference(
        &self,
        session: &Arc<Session>,
        reference: &str,
    ) -> Result<(PageKey, i64), ConnectorError> {
        let state = lock(&session.state);
        let entry = state
            .refs
            .get(reference)
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserReferenceStale))?;
        if entry.generation != state.ref_generation {
            return Err(connector_error(ConnectorErrorCode::BrowserReferenceStale));
        }
        let active_page = state.active.as_ref().and_then(|active| {
            state
                .tabs
                .iter()
                .find(|tab| &tab.id == active)
                .map(|tab| tab.page)
        });
        if active_page != Some(entry.page) {
            return Err(connector_error(ConnectorErrorCode::BrowserReferenceStale));
        }
        Ok((entry.page, entry.backend_node_id))
    }

    async fn snapshot(
        &self,
        session: &Arc<Session>,
        offset: u32,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<BrowserOutput, ConnectorError> {
        let (page, _) = self.active_page(session)?;
        if offset == 0 {
            let nodes = with_deadline(
                self.backend.snapshot(page),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await??;
            let mut state = lock(&session.state);
            if state.closed {
                return Err(connector_error(
                    ConnectorErrorCode::BrowserSessionUnavailable,
                ));
            }
            let (_, active_page) = {
                let tab_id = state
                    .active
                    .clone()
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                let tab = state
                    .tabs
                    .iter()
                    .find(|tab| tab.id == tab_id)
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                (tab_id, tab.page)
            };
            if active_page != page {
                return Err(connector_error(ConnectorErrorCode::BrowserReferenceStale));
            }
            state.ref_generation = state.ref_generation.wrapping_add(1);
            state.refs.clear();
            let generation = state.ref_generation;
            let mut cached = Vec::with_capacity(nodes.len());
            for (index, node) in nodes.into_iter().enumerate() {
                let reference = node.backend_node_id.map(|node_id| {
                    let reference = format!("r{generation}_{}", index + 1);
                    state.refs.insert(
                        reference.clone(),
                        RefEntry {
                            page,
                            backend_node_id: node_id,
                            generation,
                        },
                    );
                    reference
                });
                cached.push(CachedSnapshotNode {
                    depth: node.depth,
                    role: node.role,
                    name: truncate_utf16(&node.name, SNAPSHOT_TEXT_LIMIT),
                    value: node
                        .value
                        .map(|value| truncate_utf16(&value, SNAPSHOT_TEXT_LIMIT)),
                    disabled: node.disabled,
                    checked: node.checked,
                    reference,
                });
            }
            state.snapshot = Some(SnapshotCache {
                page,
                generation,
                nodes: cached,
            });
        }
        let state = lock(&session.state);
        let cache = state
            .snapshot
            .as_ref()
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserReferenceStale))?;
        if cache.page != page || cache.generation != state.ref_generation {
            return Err(connector_error(ConnectorErrorCode::BrowserReferenceStale));
        }
        let total = cache.nodes.len();
        let offset_usize = offset as usize;
        if offset_usize > total {
            return Err(ConnectorError::invalid_request());
        }
        let end = offset_usize.saturating_add(SNAPSHOT_PAGE_SIZE).min(total);
        let mut lines = Vec::with_capacity(end.saturating_sub(offset_usize));
        for node in &cache.nodes[offset_usize..end] {
            let mut line = "  ".repeat(node.depth.min(8));
            if let Some(reference) = node.reference.as_ref() {
                line.push('[');
                line.push_str(reference);
                line.push_str("] ");
            }
            line.push_str(&node.role);
            line.push(' ');
            line.push_str(&quote_text(&node.name));
            if let Some(value) = node.value.as_ref() {
                line.push_str(" value=");
                line.push_str(&quote_text(value));
            }
            if node.disabled {
                line.push_str(" disabled");
            }
            if let Some(checked) = node.checked.as_ref() {
                line.push_str(" checked=");
                line.push_str(checked);
            }
            lines.push(line);
        }
        let next_offset = (end < total).then_some(end as u32);
        Ok(BrowserOutput::Snapshot {
            snapshot: lines.join("\n"),
            page: BrowserPage {
                offset,
                total: total as u32,
                next_offset,
            },
        })
    }

    async fn read(
        &self,
        session: &Arc<Session>,
        offset: u32,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<BrowserOutput, ConnectorError> {
        let (page, _) = self.active_page(session)?;
        let text = with_deadline(
            self.backend.text(page),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await??;
        let total = utf16_len(&text);
        let offset_usize = offset as usize;
        if offset_usize > total {
            return Err(ConnectorError::invalid_request());
        }
        let (chunk, _) = split_utf16(&text, offset_usize, READ_PAGE_SIZE)
            .ok_or_else(ConnectorError::invalid_request)?;
        let next = if offset_usize.saturating_add(utf16_len(&chunk)) < total {
            Some((offset_usize + utf16_len(&chunk)) as u32)
        } else {
            None
        };
        Ok(BrowserOutput::Text {
            text: chunk,
            page: BrowserPage {
                offset,
                total: total as u32,
                next_offset: next,
            },
        })
    }

    async fn tabs_output(
        &self,
        session: &Arc<Session>,
        offset: u32,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<BrowserOutput, ConnectorError> {
        let (tabs, active) = {
            let state = lock(&session.state);
            (
                state
                    .tabs
                    .iter()
                    .map(|tab| (tab.id.clone(), tab.page))
                    .collect::<Vec<_>>(),
                state.active.clone(),
            )
        };
        let mut info = Vec::with_capacity(tabs.len());
        for (tab_id, page) in &tabs {
            let page_info = with_deadline(
                self.backend.page_info(*page),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            match page_info {
                Ok(page_info) => info.push((tab_id.clone(), page_info)),
                Err(error) if error.kind() == ConnectorErrorCode::BrowserTabUnavailable => {
                    info.push((
                        tab_id.clone(),
                        PageInfo {
                            url: None,
                            raw_url: None,
                            title: String::new(),
                            can_go_back: false,
                            can_go_forward: false,
                        },
                    ));
                }
                Err(error) => return Err(error),
            }
        }
        let total = info.len();
        let offset_usize = offset as usize;
        if offset_usize > total {
            return Err(ConnectorError::invalid_request());
        }
        let end = offset_usize.saturating_add(TABS_PAGE_SIZE).min(total);
        let result = info[offset_usize..end]
            .iter()
            .map(|(tab_id, page_info)| BrowserTab {
                tab_id: tab_id.clone(),
                url: truncate_utf16(
                    page_info
                        .url
                        .as_deref()
                        .filter(|url| allowed_document_url_with_policy(url, self.allow_loopback))
                        .unwrap_or("about:blank"),
                    TAB_URL_LIMIT,
                ),
                title: truncate_utf16(&page_info.title, TAB_TITLE_LIMIT),
                active: active.as_ref() == Some(tab_id),
            })
            .collect();
        Ok(BrowserOutput::Tabs {
            tabs: result,
            page: BrowserPage {
                offset,
                total: total as u32,
                next_offset: (end < total).then_some(end as u32),
            },
        })
    }

    async fn navigate_active(
        &self,
        session: &Arc<Session>,
        url: &str,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        self.check_deadline(deadline, cancel)?;
        let (page, tab_id) = self.active_page(session)?;
        {
            let mut state = lock(&session.state);
            if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                tab.url = Some(url.to_owned());
            }
        }
        let result = with_deadline(
            self.backend.navigate(page, url),
            self.sub_deadline(deadline, NAVIGATION_TIMEOUT),
            cancel,
        )
        .await?;
        match result {
            Ok(()) => {
                self.clear_refs(session);
                Ok(())
            }
            Err(error) => {
                if matches!(
                    error.kind(),
                    ConnectorErrorCode::Cancelled
                        | ConnectorErrorCode::Timeout
                        | ConnectorErrorCode::BrowserDisconnected
                ) {
                    self.close_session(session, Some(error.clone())).await;
                    return Err(error);
                }
                if let Err(refresh) = self.refresh_state(session, deadline, cancel).await {
                    logging::debug!(
                        session_id = %session.id,
                        phase = "navigation",
                        code = %refresh.code(),
                        "connectors.browser_state_refresh_failed"
                    );
                }
                Err(connector_error(ConnectorErrorCode::BrowserNavigationFailed))
            }
        }
    }

    async fn new_tab(
        &self,
        session: &Arc<Session>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        let context = session.context;
        let page = with_deadline(
            self.backend.new_page(context),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await??;
        let tab_id = BrowserTabId::new();
        let closed = {
            let mut state = lock(&session.state);
            if state.closed {
                true
            } else {
                state.tabs.push(TabEntry {
                    id: tab_id.clone(),
                    page,
                    url: None,
                    title: String::new(),
                });
                state.active = Some(tab_id);
                state.input_generation = state.input_generation.wrapping_add(1);
                state.ref_generation = state.ref_generation.wrapping_add(1);
                state.refs.clear();
                state.snapshot = None;
                state.latest_frame = None;
                false
            }
        };
        if closed {
            if let Err(error) = self.backend.close_page(page).await {
                logging::debug!(
                    session_id = %session.id,
                    phase = "new_tab_cleanup",
                    code = %error.code(),
                    "connectors.browser_page_close_failed"
                );
            }
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        let result = with_deadline(
            self.backend.activate(page),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await?;
        if let Err(error) = result {
            self.handle_action_error(session, error).await?;
        }
        self.emit_state(session);
        self.ensure_stream(session).await
    }

    async fn select_tab(
        &self,
        session: &Arc<Session>,
        tab_id: &BrowserTabId,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        let page = {
            let state = lock(&session.state);
            state
                .tabs
                .iter()
                .find(|tab| &tab.id == tab_id)
                .map(|tab| tab.page)
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?
        };
        let already_active = lock(&session.state).active.as_ref() == Some(tab_id);
        if already_active {
            return Ok(());
        }
        self.invalidate_for_action(session, deadline, cancel)
            .await?;
        {
            let mut state = lock(&session.state);
            state.active = Some(tab_id.clone());
            state.input_generation = state.input_generation.wrapping_add(1);
            state.ref_generation = state.ref_generation.wrapping_add(1);
            state.refs.clear();
            state.snapshot = None;
            state.latest_frame = None;
        }
        let result = with_deadline(
            self.backend.activate(page),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await?;
        if let Err(error) = result {
            self.handle_action_error(session, error).await?;
        }
        self.emit_state(session);
        self.ensure_stream(session).await?;
        self.refresh_state(session, deadline, cancel).await
    }

    async fn close_tab(
        &self,
        session: &Arc<Session>,
        tab_id: Option<BrowserTabId>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        let target = match tab_id {
            Some(tab_id) => Some(tab_id),
            None => lock(&session.state).active.clone(),
        }
        .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
        let page = {
            let state = lock(&session.state);
            state
                .tabs
                .iter()
                .find(|tab| tab.id == target)
                .map(|tab| tab.page)
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?
        };
        let was_active = lock(&session.state).active.as_ref() == Some(&target);
        let result = with_deadline(
            self.backend.close_page(page),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await?;
        if let Err(error) = result {
            self.handle_action_error(session, error).await?;
        }
        let empty = {
            let mut state = lock(&session.state);
            state.tabs.retain(|tab| tab.id != target);
            if state.tabs.is_empty() {
                true
            } else {
                if was_active {
                    let next = state.tabs.first().map(|tab| tab.id.clone());
                    state.active = next;
                    state.input_generation = state.input_generation.wrapping_add(1);
                    state.ref_generation = state.ref_generation.wrapping_add(1);
                    state.refs.clear();
                    state.snapshot = None;
                    state.latest_frame = None;
                }
                false
            }
        };
        if empty {
            self.close_session(session, None).await;
            return Ok(());
        }
        if was_active {
            let (page, _) = self.active_page(session)?;
            let result = with_deadline(
                self.backend.activate(page),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            if let Err(error) = result {
                self.handle_action_error(session, error).await?;
            }
            self.emit_state(session);
            self.ensure_stream(session).await?;
        }
        Ok(())
    }

    async fn sync_tabs(
        &self,
        session: &Arc<Session>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        let (context, active_page) = {
            let state = lock(&session.state);
            let active_page = state.active.as_ref().and_then(|active| {
                state
                    .tabs
                    .iter()
                    .find(|tab| &tab.id == active)
                    .map(|tab| tab.page)
            });
            (session.context, active_page)
        };
        let descriptors = with_deadline(
            self.backend.context_pages(context),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await??;
        let known_pages: HashSet<PageKey> = {
            let state = lock(&session.state);
            state.tabs.iter().map(|tab| tab.page).collect()
        };
        let mut new_tabs = Vec::new();
        let mut new_pages = HashSet::new();
        for descriptor in descriptors {
            if known_pages.contains(&descriptor.page) || !new_pages.insert(descriptor.page) {
                continue;
            }
            let page_info = with_deadline(
                self.backend.page_info(descriptor.page),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            match page_info {
                Ok(info) => {
                    if !is_internal_popup_document(info.raw_url.as_deref(), self.allow_loopback) {
                        if let Err(error) = self.backend.close_page(descriptor.page).await {
                            logging::debug!(session_id = %session.id, phase = "popup", code = %error.code(), "connectors.browser_popup_close_failed");
                        }
                        continue;
                    }
                    new_tabs.push((descriptor, info));
                }
                Err(error) if error.kind() == ConnectorErrorCode::BrowserTabUnavailable => {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        let mut activation: Option<PageKey> = None;
        {
            let mut state = lock(&session.state);
            for (descriptor, info) in new_tabs {
                let tab_id = BrowserTabId::new();
                state.tabs.push(TabEntry {
                    id: tab_id.clone(),
                    page: descriptor.page,
                    url: info
                        .url
                        .filter(|url| allowed_document_url_with_policy(url, self.allow_loopback)),
                    title: truncate_utf16(&info.title, TAB_TITLE_LIMIT),
                });
                if descriptor.opener == active_page {
                    state.active = Some(tab_id);
                    state.input_generation = state.input_generation.wrapping_add(1);
                    state.ref_generation = state.ref_generation.wrapping_add(1);
                    state.refs.clear();
                    state.snapshot = None;
                    state.latest_frame = None;
                    activation = Some(descriptor.page);
                }
            }
        }
        if let Some(page) = activation {
            let result = with_deadline(
                self.backend.activate(page),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            if let Err(error) = result {
                self.handle_action_error(session, error).await?;
            }
            self.emit_state(session);
            self.ensure_stream(session).await?;
        }
        Ok(())
    }

    async fn refresh_state(
        &self,
        session: &Arc<Session>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        self.check_deadline(deadline, cancel)?;
        let (page, tab_id, last_url) = {
            let state = lock(&session.state);
            let tab_id = state
                .active
                .clone()
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
            let tab = state
                .tabs
                .iter()
                .find(|tab| tab.id == tab_id)
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
            (tab.page, tab_id, tab.url.clone())
        };
        let info = with_deadline(
            self.backend.page_info(page),
            self.sub_deadline(deadline, CDP_TIMEOUT),
            cancel,
        )
        .await?;
        match info {
            Ok(info) => {
                let url = info
                    .url
                    .filter(|url| allowed_document_url_with_policy(url, self.allow_loopback))
                    .or(last_url);
                let title = truncate_utf16(&info.title, SESSION_TITLE_LIMIT);
                {
                    let mut state = lock(&session.state);
                    if state.closed {
                        return Err(connector_error(
                            ConnectorErrorCode::BrowserSessionUnavailable,
                        ));
                    }
                    state.url = url.clone();
                    state.title = title.clone();
                    state.can_go_back = info.can_go_back;
                    state.can_go_forward = info.can_go_forward;
                    if let Some(tab) = state.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                        tab.url = url;
                        tab.title = title;
                    }
                }
                self.emit_state(session);
                Ok(())
            }
            Err(error) if error.kind() == ConnectorErrorCode::BrowserTabUnavailable => {
                let empty = {
                    let mut state = lock(&session.state);
                    state.tabs.retain(|tab| tab.id != tab_id);
                    if state.tabs.is_empty() {
                        true
                    } else {
                        let next = state.tabs.first().map(|tab| tab.id.clone());
                        state.active = next;
                        state.input_generation = state.input_generation.wrapping_add(1);
                        state.ref_generation = state.ref_generation.wrapping_add(1);
                        state.refs.clear();
                        state.snapshot = None;
                        state.latest_frame = None;
                        false
                    }
                };
                if empty {
                    self.close_session(session, None).await;
                    return Ok(());
                }
                let (next_page, _) = self.active_page(session)?;
                let result = with_deadline(
                    self.backend.activate(next_page),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(activate_error) = result {
                    self.handle_action_error(session, activate_error).await?;
                }
                self.emit_state(session);
                self.ensure_stream(session).await?;
                Ok(())
            }
            Err(error) => {
                self.handle_action_error(session, error).await?;
                Err(connector_error(ConnectorErrorCode::BrowserDisconnected))
            }
        }
    }

    fn clear_refs(&self, session: &Arc<Session>) {
        let mut state = lock(&session.state);
        state.ref_generation = state.ref_generation.wrapping_add(1);
        state.refs.clear();
        state.snapshot = None;
    }

    async fn invalidate_for_action(
        &self,
        session: &Arc<Session>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        let held = {
            let mut state = lock(&session.state);
            if state.closed {
                return Err(connector_error(
                    ConnectorErrorCode::BrowserSessionUnavailable,
                ));
            }
            state.input_generation = state.input_generation.wrapping_add(1);
            state.ref_generation = state.ref_generation.wrapping_add(1);
            state.refs.clear();
            state.snapshot = None;
            std::mem::take(&mut state.held)
        };
        self.release_held(session, held, deadline, cancel).await?;
        self.emit_state(session);
        Ok(())
    }

    async fn release_held(
        &self,
        session: &Arc<Session>,
        held: HeldInput,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        if held.keys.is_empty() && held.buttons.is_empty() {
            return Ok(());
        }
        let page = match held.tab.as_ref() {
            Some(tab_id) => {
                let state = lock(&session.state);
                match state.tabs.iter().find(|tab| &tab.id == tab_id) {
                    Some(tab) => tab.page,
                    None => return Ok(()),
                }
            }
            None => self.active_page(session)?.0,
        };
        for (button, (x, y)) in held.buttons.iter() {
            let spec = MouseSpec {
                event: MouseDispatch::Up,
                x: *x,
                y: *y,
                button: *button,
                click_count: 1,
                modifiers: Vec::new(),
            };
            let result = with_deadline(
                self.backend.mouse(page, &spec),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            if let Err(error) = result {
                self.close_session(session, Some(error.clone())).await;
                return Err(error);
            }
        }
        for (_, key) in held.keys.iter().rev() {
            let stroke = KeyStroke {
                event: KeyDispatch::Up,
                key: key.clone(),
                modifiers: Vec::new(),
            };
            let result = with_deadline(
                self.backend.key(page, &stroke),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            if let Err(error) = result {
                self.close_session(session, Some(error.clone())).await;
                return Err(error);
            }
        }
        Ok(())
    }

    fn emit_state(&self, session: &Arc<Session>) {
        let state = session.state();
        let subscribers = lock(&session.subscribers).clone();
        for subscriber in subscribers {
            subscriber.push(BrowserEvent::State(state.clone()));
        }
    }

    async fn close_session(&self, session: &Arc<Session>, terminal: Option<ConnectorError>) {
        let _guard = session.close_lock.lock().await;
        if lock(&session.state).closed {
            return;
        }
        let (subscribers, state, stream_page) = {
            let mut state = lock(&session.state);
            state.closed = true;
            state.input_generation = state.input_generation.wrapping_add(1);
            state.ref_generation = state.ref_generation.wrapping_add(1);
            state.refs.clear();
            state.snapshot = None;
            state.held = HeldInput::default();
            state.latest_frame = None;
            let stream_page = state.streaming_page.take();
            let subscribers = lock(&session.subscribers).clone();
            let browser_state = session.state_from(&state);
            (subscribers, browser_state, stream_page)
        };
        if let Some(page) = stream_page
            && let Err(error) = self.backend.stop_screencast(page).await
        {
            logging::debug!(
                session_id = %session.id,
                phase = "stream",
                code = %error.code(),
                "connectors.browser_stream_stop_failed"
            );
        }
        {
            let mut runtime = lock(&self.state);
            if runtime
                .sessions
                .get(&session.id)
                .is_some_and(|current| Arc::ptr_eq(current, session))
            {
                runtime.sessions.remove(&session.id);
            }
            if runtime
                .owners
                .get(&session.owner)
                .is_some_and(|current| current == &session.id)
            {
                runtime.owners.remove(&session.owner);
            }
        }
        let event = terminal
            .map(BrowserEvent::Error)
            .unwrap_or_else(|| BrowserEvent::Closed(session.id.clone()));
        for subscriber in subscribers {
            subscriber.push(BrowserEvent::State(state.clone()));
            subscriber.push(event.clone());
        }
        if let Err(error) = self.backend.dispose_context(session.context).await {
            logging::debug!(
                session_id = %session.id,
                phase = "dispose",
                code = %error.code(),
                "connectors.browser_context_dispose_failed"
            );
        }
        logging::info!(
            session_id = %session.id,
            owner_id = %session.owner,
            phase = "close",
            duration_ms = session.created.elapsed().as_millis() as u64,
            generation = state.input_generation(),
            "connectors.browser_session_closed"
        );
    }

    async fn fail_session(&self, session: &Arc<Session>, error: ConnectorError) {
        if matches!(
            error.kind(),
            ConnectorErrorCode::BrowserDisconnected
                | ConnectorErrorCode::BrowserLaunchFailed
                | ConnectorErrorCode::ConnectionFailed
        ) {
            self.close_session(session, Some(error)).await;
        }
    }

    async fn ensure_stream(&self, session: &Arc<Session>) -> Result<(), ConnectorError> {
        let _guard = session.stream_lock.lock().await;
        let (page, current, subscribers, closed) = {
            let state = lock(&session.state);
            let page = match_state_active_page(&state);
            (page, state.streaming_page, state.subscribers, state.closed)
        };
        if closed || subscribers == 0 {
            return Ok(());
        }
        let page =
            page.ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
        if current == Some(page) {
            return Ok(());
        }
        if let Some(previous) = current
            && let Err(error) = self.backend.stop_screencast(previous).await
        {
            logging::debug!(
                session_id = %session.id,
                phase = "stream",
                code = %error.code(),
                "connectors.browser_stream_stop_failed"
            );
        }
        {
            let mut state = lock(&session.state);
            state.streaming_page = None;
        }
        let (sender, mut receiver) = mpsc::unbounded_channel();
        self.backend.start_screencast(page, sender).await?;
        let keep_streaming = {
            let mut state = lock(&session.state);
            if state.closed || state.subscribers == 0 {
                false
            } else {
                state.streaming_page = Some(page);
                true
            }
        };
        if !keep_streaming {
            if let Err(error) = self.backend.stop_screencast(page).await {
                logging::debug!(
                    session_id = %session.id,
                    phase = "stream",
                    code = %error.code(),
                    "connectors.browser_stream_stop_failed"
                );
            }
            return Ok(());
        }
        let weak_runtime = self.weak_self.clone();
        let weak_session = Arc::downgrade(session);
        tokio::spawn(async move {
            while let Some(frame) = receiver.recv().await {
                let Some(runtime) = weak_runtime.upgrade() else {
                    return;
                };
                let Some(session) = weak_session.upgrade() else {
                    return;
                };
                runtime.on_frame(&session, page, frame);
            }
        });
        Ok(())
    }

    fn on_frame(&self, session: &Arc<Session>, page: PageKey, raw: RawFrame) {
        if raw.jpeg.len() > FRAME_MAX_BYTES
            || raw.width > FRAME_MAX_WIDTH
            || raw.height > FRAME_MAX_HEIGHT
            || raw.width == 0
            || raw.height == 0
        {
            logging::debug!(
                session_id = %session.id,
                phase = "frame",
                bytes = raw.jpeg.len(),
                "connectors.browser_frame_dropped"
            );
            return;
        }
        let (frame, state_event) = {
            let mut state = lock(&session.state);
            if state.closed || state.subscribers == 0 {
                return;
            }
            let active_page = match_state_active_page(&state);
            if active_page != Some(page) {
                return;
            }
            let changed_size = state
                .latest_frame
                .as_ref()
                .is_some_and(|frame| frame.width != raw.width || frame.height != raw.height);
            if changed_size {
                state.input_generation = state.input_generation.wrapping_add(1);
                state.ref_generation = state.ref_generation.wrapping_add(1);
                state.refs.clear();
                state.snapshot = None;
                state.latest_frame = None;
            }
            let Some(tab_id) = state.active.clone() else {
                return;
            };
            let frame = BrowserFrame {
                session_id: session.id.clone(),
                tab_id,
                input_generation: state.input_generation,
                width: raw.width,
                height: raw.height,
                jpeg: raw.jpeg,
            };
            state.latest_frame = Some(frame.clone());
            let state_event = changed_size.then(|| session.state_from(&state));
            (frame, state_event)
        };
        if let Some(state) = state_event {
            let subscribers = lock(&session.subscribers).clone();
            for subscriber in subscribers {
                subscriber.push(BrowserEvent::State(state.clone()));
            }
        }
        let subscribers = lock(&session.subscribers).clone();
        for subscriber in subscribers {
            subscriber.push(BrowserEvent::Frame(frame.clone()));
        }
    }

    async fn on_last_subscriber(&self, session: &Arc<Session>) {
        {
            let _stream_guard = session.stream_lock.lock().await;
            let page = {
                let mut state = lock(&session.state);
                if state.closed || state.subscribers != 0 {
                    return;
                }
                state.streaming_page.take()
            };
            if let Some(page) = page
                && let Err(error) = self.backend.stop_screencast(page).await
            {
                logging::debug!(
                    session_id = %session.id,
                    phase = "stream",
                    code = %error.code(),
                    "connectors.browser_stream_stop_failed"
                );
            }
        }
        let deadline = Instant::now()
            .checked_add(ACTION_TIMEOUT)
            .unwrap_or_else(Instant::now);
        let cancel = CancellationToken::new();
        let Ok(guard) = self.acquire(session, deadline, &cancel, true).await else {
            return;
        };
        let held = {
            let mut state = lock(&session.state);
            if state.closed {
                drop(guard);
                return;
            }
            state.input_generation = state.input_generation.wrapping_add(1);
            std::mem::take(&mut state.held)
        };
        if let Err(error) = self.release_held(session, held, deadline, &cancel).await {
            logging::debug!(
                session_id = %session.id,
                phase = "release",
                code = %error.code(),
                "connectors.browser_release_failed"
            );
        }
        drop(guard);
        self.emit_state(session);
    }

    async fn input(
        &self,
        owner: &TaskId,
        target: BrowserInputTarget,
        input: BrowserInput,
        context: RequestContext,
    ) -> Result<BrowserState, ConnectorError> {
        validate_input(&input, self.allow_loopback)?;
        let deadline = self.request_deadline(&context);
        let cancel = context.cancellation().clone();
        self.check_deadline(deadline, &cancel)?;
        let session = match input {
            BrowserInput::Release => self.optional_session_for(owner, &target.session_id)?,
            _ => Some(self.session_for(owner, &target.session_id)?),
        };
        let Some(session) = session else {
            return Ok(closed_state(&target.session_id));
        };
        if lock(&session.state).closed {
            if matches!(input, BrowserInput::Release) {
                return Ok(session.state());
            }
            return Err(connector_error(
                ConnectorErrorCode::BrowserSessionUnavailable,
            ));
        }
        if matches!(input, BrowserInput::Release) {
            let held = {
                let mut state = lock(&session.state);
                if state.closed {
                    return Ok(session.state());
                }
                let same_tab = state.held.tab.as_ref() == Some(&target.tab_id);
                let matches_active = state.active.as_ref() == Some(&target.tab_id)
                    && state.input_generation == target.input_revision;
                if !same_tab && !matches_active {
                    return Ok(session.state());
                }
                state.input_generation = state.input_generation.wrapping_add(1);
                if same_tab {
                    std::mem::take(&mut state.held)
                } else {
                    HeldInput::default()
                }
            };
            let guard = match self.acquire(&session, deadline, &cancel, true).await {
                Ok(guard) => guard,
                Err(error) => {
                    if !held.keys.is_empty() || !held.buttons.is_empty() {
                        self.close_session(&session, Some(error.clone())).await;
                    }
                    return Err(error);
                }
            };
            let result = self.release_held(&session, held, deadline, &cancel).await;
            drop(guard);
            if let Err(error) = result {
                self.fail_session(&session, error.clone()).await;
                return Err(error);
            }
            self.emit_state(&session);
            return Ok(session.state());
        }
        let guard = self.acquire(&session, deadline, &cancel, false).await?;
        let result = self
            .run_input(&session, &target, input, deadline, &cancel)
            .await;
        if let Err(error) = &result
            && matches!(
                error.kind(),
                ConnectorErrorCode::Cancelled
                    | ConnectorErrorCode::Timeout
                    | ConnectorErrorCode::BrowserDisconnected
            )
        {
            self.close_session(&session, Some(error.clone())).await;
        }
        drop(guard);
        result
    }

    async fn run_input(
        &self,
        session: &Arc<Session>,
        target: &BrowserInputTarget,
        input: BrowserInput,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<BrowserState, ConnectorError> {
        self.check_deadline(deadline, cancel)?;
        let (page, tab_id) = self.active_page(session)?;
        if tab_id != target.tab_id {
            return Err(connector_error(ConnectorErrorCode::BrowserInputStale));
        }
        let generation = lock(&session.state).input_generation;
        if generation != target.input_revision {
            return Err(connector_error(ConnectorErrorCode::BrowserInputStale));
        }
        match input {
            BrowserInput::Navigate { url } => {
                let url = validate_web_url(&url, self.allow_loopback)?;
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                {
                    let state = lock(&session.state);
                    if state.active.as_ref() != Some(&target.tab_id) {
                        return Err(connector_error(ConnectorErrorCode::BrowserInputStale));
                    }
                }
                self.navigate_active(session, &url, deadline, cancel)
                    .await?;
                self.refresh_state(session, deadline, cancel).await?;
                return Ok(session.state());
            }
            BrowserInput::Back | BrowserInput::Forward | BrowserInput::Reload => {
                let direction = match input {
                    BrowserInput::Back => HistoryDirection::Back,
                    BrowserInput::Forward => HistoryDirection::Forward,
                    _ => HistoryDirection::Reload,
                };
                self.invalidate_for_action(session, deadline, cancel)
                    .await?;
                let result = with_deadline(
                    self.backend.history(page, direction),
                    self.sub_deadline(deadline, NAVIGATION_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
                self.sync_tabs(session, deadline, cancel).await?;
                self.refresh_state(session, deadline, cancel).await?;
                return Ok(session.state());
            }
            _ => {}
        }
        let (frame_width, frame_height) = {
            let state = lock(&session.state);
            state
                .latest_frame
                .as_ref()
                .filter(|frame| frame.tab_id == target.tab_id)
                .map(|frame| (frame.width, frame.height))
                .unwrap_or((FRAME_MAX_WIDTH, FRAME_MAX_HEIGHT))
        };
        let clear = !matches!(
            input,
            BrowserInput::Mouse {
                event: BrowserMouseEvent::Move,
                ..
            } | BrowserInput::Key {
                event: BrowserKeyEvent::Up,
                ..
            }
        );
        let may_open_popup = matches!(
            input,
            BrowserInput::Click { .. }
                | BrowserInput::Wheel { .. }
                | BrowserInput::Key { .. }
                | BrowserInput::Text { .. }
                | BrowserInput::Mouse {
                    event: BrowserMouseEvent::Down | BrowserMouseEvent::Up,
                    ..
                }
        );
        if clear {
            self.clear_refs(session);
        }
        match input {
            BrowserInput::Mouse {
                event,
                x,
                y,
                button,
                click_count,
                modifiers,
            } => {
                if matches!(event, BrowserMouseEvent::Down)
                    && !within_frame(x, y, frame_width, frame_height)
                {
                    return Err(ConnectorError::invalid_request());
                }
                self.sync_modifiers(session, page, &modifiers, None, deadline, cancel)
                    .await?;
                let dispatch = match event {
                    BrowserMouseEvent::Move => MouseDispatch::Move,
                    BrowserMouseEvent::Down => MouseDispatch::Down,
                    BrowserMouseEvent::Up => MouseDispatch::Up,
                };
                let spec = MouseSpec {
                    event: dispatch,
                    x,
                    y,
                    button,
                    click_count,
                    modifiers: modifiers.clone(),
                };
                let result = with_deadline(
                    self.backend.mouse(page, &spec),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
                {
                    let mut state = lock(&session.state);
                    match event {
                        BrowserMouseEvent::Down => {
                            state.held.tab = Some(target.tab_id.clone());
                            state.held.generation = state.input_generation;
                            state.held.buttons.insert(button, (x, y));
                        }
                        BrowserMouseEvent::Up => {
                            state.held.buttons.remove(&button);
                        }
                        BrowserMouseEvent::Move => {}
                    }
                }
            }
            BrowserInput::Click {
                x,
                y,
                button,
                click_count,
                modifiers,
            } => {
                if !within_frame(x, y, frame_width, frame_height) {
                    return Err(ConnectorError::invalid_request());
                }
                self.sync_modifiers(session, page, &modifiers, None, deadline, cancel)
                    .await?;
                for dispatch in [MouseDispatch::Down, MouseDispatch::Up] {
                    let spec = MouseSpec {
                        event: dispatch,
                        x,
                        y,
                        button,
                        click_count,
                        modifiers: modifiers.clone(),
                    };
                    let result = with_deadline(
                        self.backend.mouse(page, &spec),
                        self.sub_deadline(deadline, CDP_TIMEOUT),
                        cancel,
                    )
                    .await?;
                    if let Err(error) = result {
                        self.handle_action_error(session, error).await?;
                    }
                }
            }
            BrowserInput::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                modifiers,
            } => {
                if !within_frame(x, y, frame_width, frame_height) {
                    return Err(ConnectorError::invalid_request());
                }
                self.sync_modifiers(session, page, &modifiers, None, deadline, cancel)
                    .await?;
                let spec = WheelSpec {
                    x,
                    y,
                    delta_x,
                    delta_y,
                    modifiers,
                };
                let result = with_deadline(
                    self.backend.wheel(page, &spec),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
            }
            BrowserInput::Key {
                event,
                key,
                modifiers,
            } => {
                if matches!(event, BrowserKeyEvent::Press) {
                    let chord = parse_chord(&key)?;
                    let mut combined = modifiers.clone();
                    for modifier in &chord.modifiers {
                        if !combined.contains(modifier) {
                            combined.push(*modifier);
                        }
                    }
                    self.sync_modifiers(
                        session,
                        page,
                        &combined,
                        Some(&chord.key.key),
                        deadline,
                        cancel,
                    )
                    .await?;
                    for dispatch in [KeyDispatch::Down, KeyDispatch::Up] {
                        let stroke = KeyStroke {
                            event: dispatch,
                            key: chord.key.clone(),
                            modifiers: combined.clone(),
                        };
                        let result = with_deadline(
                            self.backend.key(page, &stroke),
                            self.sub_deadline(deadline, CDP_TIMEOUT),
                            cancel,
                        )
                        .await?;
                        if let Err(error) = result {
                            self.handle_action_error(session, error).await?;
                        }
                    }
                } else {
                    let spec = key_spec(&key).ok_or_else(ConnectorError::invalid_request)?;
                    let mut except = None;
                    if matches!(spec.key.as_str(), "Alt" | "Control" | "Meta" | "Shift") {
                        except = Some(spec.key.clone());
                    }
                    self.sync_modifiers(
                        session,
                        page,
                        &modifiers,
                        except.as_deref(),
                        deadline,
                        cancel,
                    )
                    .await?;
                    let dispatch = match event {
                        BrowserKeyEvent::Down => KeyDispatch::Down,
                        BrowserKeyEvent::Up => KeyDispatch::Up,
                        BrowserKeyEvent::Press => KeyDispatch::Down,
                    };
                    let stroke = KeyStroke {
                        event: dispatch,
                        key: spec.clone(),
                        modifiers: modifiers.clone(),
                    };
                    let result = with_deadline(
                        self.backend.key(page, &stroke),
                        self.sub_deadline(deadline, CDP_TIMEOUT),
                        cancel,
                    )
                    .await?;
                    if let Err(error) = result {
                        self.handle_action_error(session, error).await?;
                    }
                    {
                        let mut state = lock(&session.state);
                        state.held.tab = Some(target.tab_id.clone());
                        state.held.generation = state.input_generation;
                        match event {
                            BrowserKeyEvent::Down => {
                                state.held.keys.insert(spec.key.clone(), spec);
                            }
                            BrowserKeyEvent::Up => {
                                state.held.keys.remove(&spec.key);
                            }
                            BrowserKeyEvent::Press => {}
                        }
                    }
                }
            }
            BrowserInput::Text { text } => {
                let result = with_deadline(
                    self.backend.insert_text(page, &text),
                    self.sub_deadline(deadline, CDP_TIMEOUT),
                    cancel,
                )
                .await?;
                if let Err(error) = result {
                    self.handle_action_error(session, error).await?;
                }
            }
            BrowserInput::Release
            | BrowserInput::Navigate { .. }
            | BrowserInput::Back
            | BrowserInput::Forward
            | BrowserInput::Reload => {}
        }
        self.check_deadline(deadline, cancel)?;
        if may_open_popup {
            self.sync_tabs(session, deadline, cancel).await?;
        }
        if clear {
            self.refresh_state(session, deadline, cancel).await?;
        } else {
            self.emit_state(session);
        }
        Ok(session.state())
    }

    async fn sync_modifiers(
        &self,
        session: &Arc<Session>,
        page: PageKey,
        desired: &[BrowserModifier],
        except: Option<&str>,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<(), ConnectorError> {
        let tab_id = lock(&session.state).active.clone();
        for modifier in [
            BrowserModifier::Alt,
            BrowserModifier::Control,
            BrowserModifier::Meta,
            BrowserModifier::Shift,
        ] {
            let name = modifier_name(modifier);
            if except == Some(name) {
                continue;
            }
            let desired_state = desired.contains(&modifier);
            let (held, current_modifiers) = {
                let state = lock(&session.state);
                let held = state.held.keys.contains_key(name);
                (held, held_modifiers(&state.held))
            };
            if desired_state == held {
                continue;
            }
            let spec = key_spec(name).ok_or_else(ConnectorError::invalid_request)?;
            let stroke = KeyStroke {
                event: if desired_state {
                    KeyDispatch::Down
                } else {
                    KeyDispatch::Up
                },
                key: spec.clone(),
                modifiers: current_modifiers,
            };
            let result = with_deadline(
                self.backend.key(page, &stroke),
                self.sub_deadline(deadline, CDP_TIMEOUT),
                cancel,
            )
            .await?;
            if let Err(error) = result {
                self.handle_action_error(session, error).await?;
            }
            let mut state = lock(&session.state);
            state.held.tab = tab_id.clone();
            state.held.generation = state.input_generation;
            if desired_state {
                state.held.keys.insert(spec.key.clone(), spec);
            } else {
                state.held.keys.remove(&spec.key);
            }
        }
        Ok(())
    }

    fn subscribe(
        &self,
        owner: &TaskId,
        session_id: &BrowserSessionId,
    ) -> Result<BrowserEvents, ConnectorError> {
        let session = self.session_for(owner, session_id)?;
        let subscriber = {
            let mut state = lock(&session.state);
            if state.closed {
                return Err(connector_error(
                    ConnectorErrorCode::BrowserSessionUnavailable,
                ));
            }
            state.subscribers = state.subscribers.saturating_add(1);
            let browser_state = session.state_from(&state);
            let frame = state.latest_frame.clone();
            let subscriber = Arc::new(Subscriber::new(browser_state, frame));
            lock(&session.subscribers).push(subscriber.clone());
            subscriber
        };
        if let Some(runtime) = self.weak_self.upgrade()
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            let stream_session = session.clone();
            handle.spawn(async move {
                if let Err(error) = runtime.ensure_stream(&stream_session).await {
                    runtime.fail_session(&stream_session, error).await;
                }
            });
        }
        Ok(BrowserEvents {
            subscriber,
            runtime: self
                .weak_self
                .upgrade()
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserDisconnected))?,
            session,
            prepared: false,
        })
    }

    async fn close_owner(&self, owner: &TaskId) -> Result<(), ConnectorError> {
        let owner_lock = self.owner_lock(owner);
        let guard = owner_lock.lock().await;
        {
            let mut state = lock(&self.state);
            let epoch = state.owner_epochs.entry(owner.clone()).or_insert(0);
            *epoch = epoch.wrapping_add(1);
        }
        let sessions: Vec<Arc<Session>> = {
            let state = lock(&self.state);
            state
                .sessions
                .values()
                .filter(|session| session.owner == *owner)
                .cloned()
                .collect()
        };
        for session in sessions {
            self.close_session(&session, None).await;
        }
        lock(&self.state).owners.remove(owner);
        self.release_owner(owner).await;
        drop(guard);
        let mut locks = lock(&self.owner_locks);
        if Arc::strong_count(&owner_lock) == 1 {
            locks.remove(owner);
            let mut state = lock(&self.state);
            if !state.owners.contains_key(owner) {
                state.owner_epochs.remove(owner);
            }
        }
        Ok(())
    }

    async fn shutdown(&self) -> Result<(), ConnectorError> {
        let receiver = self.shutdown.subscribe();
        if let Some(result) = receiver.borrow().clone() {
            return result;
        }
        let _guard = self.shutdown_lock.lock().await;
        if let Some(result) = receiver.borrow().clone() {
            return result;
        }
        self.shutting_down.store(true, Ordering::SeqCst);
        let started = Instant::now();
        let sessions: Vec<Arc<Session>> = {
            let state = lock(&self.state);
            state.sessions.values().cloned().collect()
        };
        for session in sessions {
            self.close_session(&session, None).await;
        }
        let result = self.backend.shutdown().await;
        match &result {
            Ok(()) => logging::info!(
                phase = "shutdown",
                duration_ms = started.elapsed().as_millis() as u64,
                "connectors.browser_runtime_stopped"
            ),
            Err(error) => logging::warn!(
                phase = "shutdown",
                duration_ms = started.elapsed().as_millis() as u64,
                code = %error.code(),
                "connectors.browser_runtime_stop_failed"
            ),
        }
        if self.shutdown.send_replace(Some(result.clone())).is_some() {
            logging::debug!(
                phase = "shutdown",
                "connectors.browser_shutdown_result_replaced"
            );
        }
        result
    }
}

impl Session {
    fn state(&self) -> BrowserState {
        self.state_from(&lock(&self.state))
    }

    fn state_from(&self, state: &SessionState) -> BrowserState {
        let tab_id = state.active.clone();
        let mut url = state.url.clone();
        if url
            .as_deref()
            .is_some_and(|value| !allowed_document_url_with_policy(value, self.allow_loopback))
        {
            url = None;
        }
        BrowserState {
            session_id: self.id.clone(),
            tab_id,
            url,
            title: state.title.clone(),
            can_go_back: state.can_go_back,
            can_go_forward: state.can_go_forward,
            status: if state.closed {
                BrowserStatus::Closed
            } else {
                BrowserStatus::Running
            },
            input_generation: state.input_generation,
        }
    }
}

fn match_state_active_page(state: &SessionState) -> Option<PageKey> {
    state.active.as_ref().and_then(|active| {
        state
            .tabs
            .iter()
            .find(|tab| &tab.id == active)
            .map(|tab| tab.page)
    })
}

fn within_frame(x: f64, y: f64, width: u32, height: u32) -> bool {
    x >= 0.0 && y >= 0.0 && x < f64::from(width) && y < f64::from(height)
}

fn held_modifiers(held: &HeldInput) -> Vec<BrowserModifier> {
    let mut result = Vec::new();
    if held.keys.contains_key("Alt") {
        result.push(BrowserModifier::Alt);
    }
    if held.keys.contains_key("Control") {
        result.push(BrowserModifier::Control);
    }
    if held.keys.contains_key("Meta") {
        result.push(BrowserModifier::Meta);
    }
    if held.keys.contains_key("Shift") {
        result.push(BrowserModifier::Shift);
    }
    result
}

fn quote_text(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn closed_state(session_id: &BrowserSessionId) -> BrowserState {
    BrowserState {
        session_id: session_id.clone(),
        tab_id: None,
        url: None,
        title: String::new(),
        can_go_back: false,
        can_go_forward: false,
        status: BrowserStatus::Closed,
        input_generation: 0,
    }
}

async fn with_deadline<F, T>(
    future: F,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<T, ConnectorError>
where
    F: Future<Output = T>,
{
    let cancel_future = cancel.cancelled();
    let timer = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
    let mut future = std::pin::pin!(future);
    let mut cancel_future = std::pin::pin!(cancel_future);
    let mut timer = std::pin::pin!(timer);
    match futures::future::select(
        future.as_mut(),
        futures::future::select(cancel_future.as_mut(), timer.as_mut()),
    )
    .await
    {
        futures::future::Either::Left((value, _)) => Ok(value),
        futures::future::Either::Right((futures::future::Either::Left(_), _)) => {
            Err(ConnectorError::cancelled())
        }
        futures::future::Either::Right((futures::future::Either::Right(_), _)) => {
            Err(ConnectorError::timeout())
        }
    }
}

async fn install_document_policy(slot: &BrowserSlot, page: &Page) -> Result<(), ConnectorError> {
    let target = page.target_id().as_ref().to_owned();
    let _guard = slot.policy_lock.lock().await;
    if lock(&slot.policies).contains(&target) {
        return Ok(());
    }
    let handle = enable_document_policy(page, slot.allow_loopback).await?;
    lock(&slot.policies).insert(target.clone());
    if let Some(previous) = lock(&slot.policy_tasks).insert(target, handle) {
        previous.abort();
    }
    Ok(())
}

async fn enable_document_policy(
    page: &Page,
    allow_loopback: bool,
) -> Result<tokio::task::JoinHandle<()>, ConnectorError> {
    let mut events = page
        .event_listener::<EventRequestPaused>()
        .await
        .map_err(map_backend_error)?;
    let pattern = RequestPattern::builder()
        .resource_type(ResourceType::Document)
        .build();
    page.execute(FetchEnableParams {
        patterns: Some(vec![pattern]),
        handle_auth_requests: None,
    })
    .await
    .map_err(map_backend_error)?;
    let policy_page = page.clone();
    let handle = tokio::spawn(async move {
        while let Some(event) = events.next().await {
            let allowed = allowed_document_url_with_policy(&event.request.url, allow_loopback);
            let outcome = if allowed {
                policy_page
                    .execute(ContinueRequestParams::new(event.request_id.clone()))
                    .await
                    .map(|_| ())
            } else {
                policy_page
                    .execute(FailRequestParams {
                        request_id: event.request_id.clone(),
                        error_reason: ErrorReason::BlockedByClient,
                    })
                    .await
                    .map(|_| ())
            };
            if let Err(error) = outcome {
                match error {
                    CdpError::Ws(_) | CdpError::Io(_) | CdpError::ChannelSendError(_) => break,
                    _ => {
                        logging::debug!(
                            phase = "document_policy",
                            "connectors.browser_action_failed"
                        );
                    }
                }
            }
        }
    });
    Ok(handle)
}

struct BrowserEgressProxy {
    address: SocketAddr,
    shutdown: CancellationToken,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl BrowserEgressProxy {
    async fn start(allow_loopback: bool) -> Result<Self, ConnectorError> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .map_err(|_| connector_error(ConnectorErrorCode::BrowserLaunchFailed))?;
        let address = listener
            .local_addr()
            .map_err(|_| connector_error(ConnectorErrorCode::BrowserLaunchFailed))?;
        let shutdown = CancellationToken::new();
        let loop_shutdown = shutdown.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = loop_shutdown.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            break;
                        };
                        let connection_shutdown = loop_shutdown.clone();
                        tokio::spawn(async move {
                            tokio::select! {
                                _ = connection_shutdown.cancelled() => {}
                                result = handle_browser_proxy_connection(
                                    stream,
                                    allow_loopback,
                                    connection_shutdown.clone(),
                                ) => {
                                    if result.is_err() {
                                        logging::debug!(
                                            "connectors.managed_browser_egress_proxy_rejected_connection"
                                        );
                                    }
                                }
                            }
                        });
                    }
                }
            }
        });
        Ok(Self {
            address,
            shutdown,
            task: Some(task),
        })
    }

    fn proxy_url(&self) -> String {
        format!("http://{}", self.address)
    }

    async fn stop(mut self) {
        self.shutdown.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
            if task.await.is_err() {
                logging::debug!("connectors.managed_browser_egress_proxy_task_stopped");
            }
        }
    }
}

impl Drop for BrowserEgressProxy {
    fn drop(&mut self) {
        self.shutdown.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn handle_browser_proxy_connection(
    mut client: TcpStream,
    allow_loopback: bool,
    shutdown: CancellationToken,
) -> Result<(), ConnectorError> {
    let mut reader = BufReader::new((&mut client).take(EGRESS_PROXY_HEADER_LIMIT as u64));
    let mut request_line = String::new();
    let read = read_browser_proxy_line(&mut reader, &mut request_line, &shutdown).await?;
    if read == 0 || request_line.len() > EGRESS_PROXY_HEADER_LIMIT {
        return Err(ConnectorError::new(ConnectorErrorCode::ProtocolError));
    }
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::ProtocolError))?;
    let target = parts
        .next()
        .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::ProtocolError))?;
    if !method.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return Err(ConnectorError::new(ConnectorErrorCode::ProtocolError));
    }
    let mut header_bytes = request_line.len();
    let mut extra_headers = Vec::new();
    loop {
        let mut line = String::new();
        let count = read_browser_proxy_line(&mut reader, &mut line, &shutdown).await?;
        if count == 0 {
            return Err(ConnectorError::new(ConnectorErrorCode::ProtocolError));
        }
        header_bytes = header_bytes.saturating_add(count);
        if header_bytes > EGRESS_PROXY_HEADER_LIMIT {
            return Err(ConnectorError::new(ConnectorErrorCode::TooLarge));
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        extra_headers.push(line);
    }
    let buffered = reader.buffer().to_vec();
    let client = reader.into_inner().into_inner();
    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = parse_proxy_authority(target, 443)?;
        let mut upstream = match connect_validated_browser_egress(&host, port, allow_loopback).await
        {
            Ok(stream) => stream,
            Err(error) => {
                if error.kind() == ConnectorErrorCode::PermissionDenied {
                    write_browser_proxy_error(client, "403 Forbidden").await;
                } else {
                    write_browser_proxy_error(client, "502 Bad Gateway").await;
                }
                return Err(error);
            }
        };
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::ConnectionFailed))?;
        if !buffered.is_empty() {
            upstream
                .write_all(&buffered)
                .await
                .map_err(|_| ConnectorError::new(ConnectorErrorCode::ConnectionFailed))?;
        }
        tokio::select! {
            _ = shutdown.cancelled() => {}
            result = tokio::io::copy_bidirectional(client, &mut upstream) => {
                if result.is_err() {
                    return Err(ConnectorError::new(ConnectorErrorCode::ConnectionFailed));
                }
            }
        }
        return Ok(());
    }
    let parsed =
        Url::parse(target).map_err(|_| ConnectorError::new(ConnectorErrorCode::ProtocolError))?;
    if !allowed_document_url_with_policy(target, allow_loopback) {
        write_browser_proxy_error(client, "403 Forbidden").await;
        return Err(ConnectorError::permission_denied());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::ProtocolError))?
        .to_owned();
    let port = parsed.port_or_known_default().unwrap_or(80);
    let mut upstream = match connect_validated_browser_egress(&host, port, allow_loopback).await {
        Ok(stream) => stream,
        Err(error) => {
            if error.kind() == ConnectorErrorCode::PermissionDenied {
                write_browser_proxy_error(client, "403 Forbidden").await;
            } else {
                write_browser_proxy_error(client, "502 Bad Gateway").await;
            }
            return Err(error);
        }
    };
    let path_and_query = match parsed.query() {
        Some(query) => format!("{}?{query}", parsed.path()),
        None => parsed.path().to_owned(),
    };
    let mut forward = format!("{method} {path_and_query} HTTP/1.1\r\n");
    for header in extra_headers {
        let lower = header.to_ascii_lowercase();
        if !lower.starts_with("proxy-") && !lower.starts_with("connection:") {
            forward.push_str(&header);
        }
    }
    forward.push_str("Connection: close\r\n\r\n");
    upstream
        .write_all(forward.as_bytes())
        .await
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::ConnectionFailed))?;
    if !buffered.is_empty() {
        upstream
            .write_all(&buffered)
            .await
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::ConnectionFailed))?;
    }
    tokio::select! {
        _ = shutdown.cancelled() => {}
        result = tokio::io::copy_bidirectional(client, &mut upstream) => {
            if result.is_err() {
                return Err(ConnectorError::new(ConnectorErrorCode::ConnectionFailed));
            }
        }
    }
    Ok(())
}

async fn read_browser_proxy_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    buffer: &mut String,
    shutdown: &CancellationToken,
) -> Result<usize, ConnectorError> {
    tokio::select! {
        _ = shutdown.cancelled() => Err(ConnectorError::cancelled()),
        result = tokio::time::timeout(EGRESS_PROXY_CONNECT_TIMEOUT, reader.read_line(buffer)) => {
            match result {
                Ok(Ok(count)) => Ok(count),
                Ok(Err(_)) => Err(ConnectorError::new(ConnectorErrorCode::ProtocolError)),
                Err(_) => Err(ConnectorError::timeout()),
            }
        }
    }
}

async fn write_browser_proxy_error(stream: &mut TcpStream, status: &str) {
    let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    if stream.write_all(response.as_bytes()).await.is_err() {
        logging::debug!("connectors.failed_to_write_egress_proxy_error_response");
    }
}

fn parse_proxy_authority(
    authority: &str,
    default_port: u16,
) -> Result<(String, u16), ConnectorError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::ProtocolError))?;
        let port = match after.strip_prefix(':') {
            Some(value) => value
                .parse::<u16>()
                .map_err(|_| ConnectorError::new(ConnectorErrorCode::ProtocolError))?,
            None => {
                if !after.is_empty() {
                    return Err(ConnectorError::new(ConnectorErrorCode::ProtocolError));
                }
                default_port
            }
        };
        return Ok((format!("[{host}]"), port));
    }
    match authority.rsplit_once(':') {
        Some((host, port_str)) => {
            let port = port_str
                .parse::<u16>()
                .map_err(|_| ConnectorError::new(ConnectorErrorCode::ProtocolError))?;
            Ok((host.to_owned(), port))
        }
        None => Ok((authority.to_owned(), default_port)),
    }
}

async fn connect_validated_browser_egress(
    host: &str,
    port: u16,
    allow_loopback: bool,
) -> Result<TcpStream, ConnectorError> {
    let trimmed = host.trim_matches(|character| character == '[' || character == ']');
    let normalized = trimmed.trim_end_matches('.').to_ascii_lowercase();
    if (normalized == "localhost" || normalized.ends_with(".localhost")) && !allow_loopback {
        return Err(ConnectorError::permission_denied());
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>()
        && !crate::web::public_address(ip, allow_loopback)
    {
        return Err(ConnectorError::permission_denied());
    }
    let deadline = Instant::now() + EGRESS_PROXY_CONNECT_TIMEOUT;
    let resolved: Vec<SocketAddr> =
        tokio::time::timeout(EGRESS_PROXY_CONNECT_TIMEOUT, lookup_host((trimmed, port)))
            .await
            .map_err(|_| ConnectorError::timeout())?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::ConnectionFailed))?
            .collect();
    if resolved.is_empty() {
        return Err(ConnectorError::new(ConnectorErrorCode::ConnectionFailed));
    }
    if resolved
        .iter()
        .any(|addr| !crate::web::public_address(addr.ip(), allow_loopback))
    {
        return Err(ConnectorError::permission_denied());
    }
    connect_before_deadline(&resolved, deadline).await
}

pub(crate) async fn connect_before_deadline(
    addresses: &[SocketAddr],
    deadline: Instant,
) -> Result<TcpStream, ConnectorError> {
    let mut timed_out = false;
    for (index, address) in addresses.iter().enumerate() {
        let attempts_left = u32::try_from(addresses.len() - index).unwrap_or(u32::MAX);
        let budget = deadline.saturating_duration_since(Instant::now()) / attempts_left;
        match tokio::time::timeout(budget, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(_)) => {}
            Err(_) => timed_out = true,
        }
    }
    if timed_out {
        return Err(ConnectorError::timeout());
    }
    Err(ConnectorError::new(ConnectorErrorCode::ConnectionFailed))
}

fn create_profile_directory(profile_root: &Path) -> Result<PathBuf, ConnectorError> {
    let profile = profile_root.join(format!("openflow-browser-{}", Uuid::new_v4()));
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    if builder.create(&profile).is_err() {
        return Err(connector_error(ConnectorErrorCode::BrowserLaunchFailed));
    }
    if !profile_directory_is_private(&profile) {
        if let Err(_error) = std::fs::remove_dir_all(&profile) {
            logging::debug!(
                phase = "profile",
                "connectors.browser_profile_cleanup_failed"
            );
        }
        return Err(connector_error(ConnectorErrorCode::BrowserLaunchFailed));
    }
    Ok(profile)
}

fn profile_directory_is_private(path: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !metadata.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        metadata.permissions().mode() & 0o777 == 0o700
    }
    #[cfg(not(unix))]
    {
        true
    }
}

async fn remove_profile_directory(profile: &Path) {
    if let Err(error) = tokio::fs::remove_dir_all(profile).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        logging::debug!(
            phase = "profile",
            "connectors.browser_profile_cleanup_failed"
        );
    }
}

struct ProfileCleanupGuard {
    path: PathBuf,
    armed: bool,
}

impl ProfileCleanupGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn defuse(mut self) {
        self.armed = false;
    }

    fn disarm(mut self) -> PathBuf {
        self.armed = false;
        std::mem::take(&mut self.path)
    }
}

impl Drop for ProfileCleanupGuard {
    fn drop(&mut self) {
        if self.armed
            && let Err(error) = std::fs::remove_dir_all(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            logging::debug!(
                phase = "profile",
                "connectors.browser_profile_cleanup_failed"
            );
        }
    }
}

async fn discard_process(process: Box<dyn process_wrap::tokio::ChildWrapper>, profile: &Path) {
    let mut process = process;
    if let Err(_error) = Box::into_pin(process.kill()).await {
        logging::debug!(
            phase = "launch",
            "connectors.browser_process_cleanup_failed"
        );
    }
    remove_profile_directory(profile).await;
}

enum SlotEntry {
    Launching(u64, tokio::sync::watch::Receiver<bool>),
    Ready(Arc<BrowserSlot>),
}

struct SlotReservation<'a> {
    slots: &'a Mutex<HashMap<TaskId, SlotEntry>>,
    owner: TaskId,
    token: u64,
    sender: tokio::sync::watch::Sender<bool>,
    armed: bool,
}

impl Drop for SlotReservation<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut slots = lock(self.slots);
        if let Some(SlotEntry::Launching(existing, _)) = slots.get(&self.owner)
            && *existing == self.token
        {
            slots.remove(&self.owner);
        }
        drop(slots);
        self.sender.send_replace(true);
    }
}

struct RealBackend {
    options: BrowserOptions,
    slots: Mutex<HashMap<TaskId, SlotEntry>>,
    next_slot: AtomicU64,
    contexts: Mutex<HashMap<ContextKey, BrowserContextId>>,
    context_slots: Mutex<HashMap<ContextKey, Arc<BrowserSlot>>>,
    pages: Mutex<HashMap<PageKey, Page>>,
    page_contexts: Mutex<HashMap<PageKey, ContextKey>>,
    page_targets: Mutex<HashMap<PageKey, (u64, String)>>,
    targets: Mutex<HashMap<(u64, String), PageKey>>,
    streams: Mutex<HashMap<PageKey, tokio::task::JoinHandle<()>>>,
    next_context: AtomicU64,
    next_page: AtomicU64,
    disconnect: mpsc::UnboundedSender<TaskId>,
    disconnect_receiver: Mutex<Option<mpsc::UnboundedReceiver<TaskId>>>,
}

struct BrowserSlot {
    id: u64,
    owner: TaskId,
    allow_loopback: bool,
    browser: tokio::sync::Mutex<Option<Browser>>,
    process: Mutex<Option<Box<dyn process_wrap::tokio::ChildWrapper>>>,
    proxy: Mutex<Option<BrowserEgressProxy>>,
    profile: PathBuf,
    handler: Mutex<Option<tokio::task::JoinHandle<()>>>,
    target_watcher: Mutex<Option<tokio::task::JoinHandle<()>>>,
    disconnected: AtomicBool,
    contexts: Mutex<HashSet<BrowserContextId>>,
    policies: Mutex<HashSet<String>>,
    policy_tasks: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    policy_lock: tokio::sync::Mutex<()>,
}

impl RealBackend {
    fn new(options: BrowserOptions) -> Self {
        let (disconnect, receiver) = mpsc::unbounded_channel();
        Self {
            options,
            slots: Mutex::new(HashMap::new()),
            next_slot: AtomicU64::new(1),
            contexts: Mutex::new(HashMap::new()),
            context_slots: Mutex::new(HashMap::new()),
            pages: Mutex::new(HashMap::new()),
            page_contexts: Mutex::new(HashMap::new()),
            page_targets: Mutex::new(HashMap::new()),
            targets: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            next_context: AtomicU64::new(1),
            next_page: AtomicU64::new(1),
            disconnect,
            disconnect_receiver: Mutex::new(Some(receiver)),
        }
    }

    fn page(&self, key: PageKey) -> Result<Page, ConnectorError> {
        lock(&self.pages)
            .get(&key)
            .cloned()
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))
    }

    fn context_slot(&self, context: ContextKey) -> Option<Arc<BrowserSlot>> {
        lock(&self.context_slots).get(&context).cloned()
    }

    async fn owner_slot(&self, owner: &TaskId) -> Result<Arc<BrowserSlot>, ConnectorError> {
        let slot = match lock(&self.slots).get(owner) {
            Some(SlotEntry::Ready(slot)) => Some(slot.clone()),
            Some(SlotEntry::Launching(_, _)) | None => None,
        };
        match slot {
            Some(slot) if !slot.disconnected.load(Ordering::SeqCst) => Ok(slot),
            _ => Err(connector_error(ConnectorErrorCode::BrowserDisconnected)),
        }
    }

    async fn launch(
        &self,
        owner: &TaskId,
        executable: &Path,
        profile_root: &Path,
    ) -> Result<Arc<BrowserSlot>, ConnectorError> {
        if !is_executable_file(executable) {
            return Err(connector_error(ConnectorErrorCode::BrowserMissing));
        }
        let proxy = BrowserEgressProxy::start(self.options.allow_loopback).await?;
        let proxy_server_arg = format!("--proxy-server={}", proxy.proxy_url());
        let profile_guard = ProfileCleanupGuard::new(create_profile_directory(profile_root)?);
        let mut command = CommandWrap::with_new(executable, |command| {
            command.arg(format!(
                "--user-data-dir={}",
                profile_guard.path().display()
            ));
            command.arg("--remote-debugging-port=0");
            command.arg("--no-first-run");
            command.arg("--no-default-browser-check");
            command.arg("--headless=new");
            command.arg("--window-size=1280,800");
            command.arg(&proxy_server_arg);
            command.arg("--proxy-bypass-list=<-loopback>");
            command.arg("--disable-webrtc");
            command.arg("--force-webrtc-ip-handling-policy=disable_non_proxied_udp");
            command.arg("--disable-quic");
            command.stdin(std::process::Stdio::null());
            command.stdout(std::process::Stdio::null());
            command.stderr(std::process::Stdio::null());
        });
        command.wrap(KillOnDrop);
        #[cfg(unix)]
        {
            command.wrap(process_wrap::tokio::ProcessGroup::leader());
        }
        #[cfg(windows)]
        {
            command.wrap(process_wrap::tokio::JobObject);
        }
        let mut process = match command.spawn() {
            Ok(process) => process,
            Err(_error) => {
                remove_profile_directory(profile_guard.path()).await;
                profile_guard.defuse();
                return Err(connector_error(ConnectorErrorCode::BrowserLaunchFailed));
            }
        };
        let port_file = free_port_file_path(profile_guard.path());
        let deadline = Instant::now()
            .checked_add(CDP_TIMEOUT)
            .unwrap_or_else(Instant::now);
        let websocket = loop {
            if let Ok(contents) = tokio::fs::read_to_string(&port_file).await
                && let Some(websocket) = devtools_websocket(&contents)
            {
                break Some(websocket);
            }
            if Instant::now() >= deadline {
                break None;
            }
            match process.try_wait() {
                Ok(Some(_)) => break None,
                Ok(None) => {}
                Err(_) => break None,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let Some(websocket) = websocket else {
            discard_process(process, profile_guard.path()).await;
            profile_guard.defuse();
            return Err(connector_error(ConnectorErrorCode::BrowserLaunchFailed));
        };
        let connection = tokio::time::timeout(
            CDP_TIMEOUT,
            Browser::connect_with_config(&websocket, handler_config()),
        )
        .await;
        let (browser, handler) = match connection {
            Ok(Ok(value)) => value,
            _ => {
                discard_process(process, profile_guard.path()).await;
                profile_guard.defuse();
                return Err(connector_error(ConnectorErrorCode::BrowserLaunchFailed));
            }
        };
        let slot = Arc::new(BrowserSlot {
            id: self.next_slot.fetch_add(1, Ordering::SeqCst),
            owner: owner.clone(),
            allow_loopback: self.options.allow_loopback,
            browser: tokio::sync::Mutex::new(Some(browser)),
            process: Mutex::new(Some(process)),
            proxy: Mutex::new(Some(proxy)),
            profile: profile_guard.disarm(),
            handler: Mutex::new(None),
            target_watcher: Mutex::new(None),
            disconnected: AtomicBool::new(false),
            contexts: Mutex::new(HashSet::new()),
            policies: Mutex::new(HashSet::new()),
            policy_tasks: Mutex::new(HashMap::new()),
            policy_lock: tokio::sync::Mutex::new(()),
        });
        let handler_slot = Arc::downgrade(&slot);
        let sender = self.disconnect.clone();
        let handler_task = tokio::spawn(async move {
            let mut handler = handler;
            while let Some(item) = handler.next().await {
                if item.is_err() {
                    break;
                }
            }
            if let Some(slot) = handler_slot.upgrade() {
                slot.disconnected.store(true, Ordering::SeqCst);
                if sender.send(slot.owner.clone()).is_err() {
                    logging::debug!(
                        phase = "disconnect",
                        "connectors.browser_disconnect_has_no_observers"
                    );
                }
            }
        });
        *lock(&slot.handler) = Some(handler_task);
        let events = {
            let guard = slot.browser.lock().await;
            match guard.as_ref() {
                Some(browser) => tokio::time::timeout(
                    CDP_TIMEOUT,
                    browser.event_listener::<EventTargetCreated>(),
                )
                .await
                .ok()
                .and_then(Result::ok),
                None => None,
            }
        };
        if let Some(mut events) = events {
            let watcher_slot = slot.clone();
            let watcher = tokio::spawn(async move {
                while let Some(event) = events.next().await {
                    let info = &event.target_info;
                    if info.r#type != "page" {
                        continue;
                    }
                    let Some(context_id) = info.browser_context_id.as_ref() else {
                        continue;
                    };
                    if !lock(&watcher_slot.contexts).contains(context_id) {
                        continue;
                    }
                    let task_slot = watcher_slot.clone();
                    let target_id = info.target_id.clone();
                    let initial_url = info.url.clone();
                    tokio::spawn(async move {
                        let deadline = Instant::now()
                            .checked_add(Duration::from_secs(1))
                            .unwrap_or_else(Instant::now);
                        let page = loop {
                            let attempt = tokio::time::timeout(Duration::from_millis(250), async {
                                let guard = task_slot.browser.lock().await;
                                match guard.as_ref() {
                                    Some(browser) => {
                                        Some(browser.get_page(target_id.clone()).await)
                                    }
                                    None => None,
                                }
                            })
                            .await;
                            match attempt {
                                Ok(Some(Ok(page))) => break Some(page),
                                Ok(None) => return,
                                Ok(Some(Err(_))) => {
                                    if Instant::now() >= deadline {
                                        break None;
                                    }
                                    tokio::time::sleep(Duration::from_millis(10)).await;
                                }
                                Err(_) => {
                                    if Instant::now() >= deadline {
                                        break None;
                                    }
                                }
                            }
                        };
                        let Some(page) = page else {
                            return;
                        };
                        if let Err(error) = install_document_policy(&task_slot, &page).await {
                            logging::debug!(owner_id = %task_slot.owner, phase = "popup", code = %error.code(), "connectors.browser_popup_policy_failed");
                        }
                        let current_url = page.url().await.ok().flatten();
                        let disallowed = !is_internal_popup_document(
                            Some(initial_url.as_str()),
                            task_slot.allow_loopback,
                        ) || !is_internal_popup_document(
                            current_url.as_deref(),
                            task_slot.allow_loopback,
                        );
                        if disallowed && let Err(error) = page.close().await {
                            logging::debug!(owner_id = %task_slot.owner, phase = "popup", code = %map_backend_error(error).code(), "connectors.browser_popup_close_failed");
                        }
                    });
                }
            });
            *lock(&slot.target_watcher) = Some(watcher);
        }
        Ok(slot)
    }

    async fn stop_slot(&self, slot: &Arc<BrowserSlot>) {
        let started = Instant::now();
        slot.disconnected.store(true, Ordering::SeqCst);
        let browser = match tokio::time::timeout(CLEANUP_TIMEOUT, slot.browser.lock()).await {
            Ok(mut guard) => guard.take(),
            Err(_) => {
                logging::debug!(
                    phase = "shutdown",
                    "connectors.browser_close_lock_timed_out"
                );
                None
            }
        };
        if let Some(mut browser) = browser
            && tokio::time::timeout(CLEANUP_TIMEOUT, browser.close())
                .await
                .is_err()
        {
            logging::debug!(phase = "shutdown", "connectors.browser_close_timed_out");
        }
        let process = lock(&slot.process).take();
        if let Some(mut process) = process {
            match tokio::time::timeout(CLEANUP_TIMEOUT, Box::into_pin(process.kill())).await {
                Ok(Ok(())) => {}
                Ok(Err(_error)) => {
                    logging::debug!(phase = "shutdown", "connectors.browser_process_kill_failed");
                }
                Err(_error) => {
                    logging::debug!(
                        phase = "shutdown",
                        "connectors.browser_process_kill_timed_out"
                    );
                }
            }
        }
        if let Some(handler) = lock(&slot.handler).take() {
            handler.abort();
        }
        if let Some(watcher) = lock(&slot.target_watcher).take() {
            watcher.abort();
        }
        for (_, handle) in lock(&slot.policy_tasks).drain() {
            handle.abort();
        }
        lock(&slot.policies).clear();
        let proxy = lock(&slot.proxy).take();
        if let Some(proxy) = proxy {
            proxy.stop().await;
        }
        remove_profile_directory(&slot.profile).await;
        self.forget_slot(slot.id).await;
        logging::info!(
            owner_id = %slot.owner,
            phase = "reclaim",
            duration_ms = started.elapsed().as_millis() as u64,
            "connectors.browser_process_reclaimed"
        );
    }

    async fn forget_slot(&self, slot_id: u64) {
        let contexts: Vec<ContextKey> = lock(&self.context_slots)
            .iter()
            .filter(|(_, slot)| slot.id == slot_id)
            .map(|(context, _)| *context)
            .collect();
        for context in contexts {
            lock(&self.context_slots).remove(&context);
            lock(&self.contexts).remove(&context);
            let pages: Vec<PageKey> = lock(&self.page_contexts)
                .iter()
                .filter(|(_, value)| **value == context)
                .map(|(key, _)| *key)
                .collect();
            for key in pages {
                self.remove_page(key).await;
            }
        }
        lock(&self.targets).retain(|(slot, _), _| *slot != slot_id);
    }

    fn context_id(&self, context: ContextKey) -> Result<BrowserContextId, ConnectorError> {
        lock(&self.contexts)
            .get(&context)
            .cloned()
            .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserSessionUnavailable))
    }

    async fn install_page(
        &self,
        slot: &Arc<BrowserSlot>,
        page: &Page,
        context: ContextKey,
    ) -> Result<PageKey, ConnectorError> {
        page.execute(PageEnableParams {
            enable_file_chooser_opened_event: None,
        })
        .await
        .map_err(map_backend_error)?;
        page.execute(DomEnableParams {
            include_whitespace: None,
        })
        .await
        .map_err(map_backend_error)?;
        page.execute(SetInterceptFileChooserDialogParams {
            enabled: true,
            cancel: Some(true),
        })
        .await
        .map_err(map_backend_error)?;
        page.execute(
            chromiumoxide::cdp::browser_protocol::emulation::SetDeviceMetricsOverrideParams::new(
                1_280, 800, 1.0, false,
            ),
        )
        .await
        .map_err(map_backend_error)?;
        install_document_policy(slot, page).await?;
        let key = PageKey(self.next_page.fetch_add(1, Ordering::SeqCst));
        let target = page.target_id().as_ref().to_owned();
        lock(&self.pages).insert(key, page.clone());
        lock(&self.page_contexts).insert(key, context);
        lock(&self.page_targets).insert(key, (slot.id, target.clone()));
        lock(&self.targets).insert((slot.id, target), key);
        Ok(key)
    }

    async fn remove_page(&self, key: PageKey) {
        lock(&self.pages).remove(&key);
        let slot = lock(&self.page_contexts)
            .remove(&key)
            .and_then(|context| self.context_slot(context));
        if let Some((slot_id, target)) = lock(&self.page_targets).remove(&key) {
            lock(&self.targets).remove(&(slot_id, target.clone()));
            if let Some(slot) = slot {
                lock(&slot.policies).remove(&target);
                if let Some(handle) = lock(&slot.policy_tasks).remove(&target) {
                    handle.abort();
                }
            }
        }
        if let Some(handle) = lock(&self.streams).remove(&key) {
            handle.abort();
        }
    }
}

impl BrowserBackend for RealBackend {
    fn ensure_started(&self, owner: TaskId) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let started = Instant::now();
            let mut reservation = loop {
                enum SlotLookup<'a> {
                    Ready,
                    Wait(tokio::sync::watch::Receiver<bool>),
                    Reserved(SlotReservation<'a>),
                    Busy,
                }
                let (stale_slots, outcome) = {
                    let mut slots = lock(&self.slots);
                    let stale_owners: Vec<TaskId> = slots
                        .iter()
                        .filter_map(|(owner, entry)| match entry {
                            SlotEntry::Ready(slot) if slot.disconnected.load(Ordering::SeqCst) => {
                                Some(owner.clone())
                            }
                            SlotEntry::Ready(_) | SlotEntry::Launching(_, _) => None,
                        })
                        .collect();
                    let mut stale_slots = Vec::with_capacity(stale_owners.len());
                    for stale_owner in stale_owners {
                        if let Some(SlotEntry::Ready(slot)) = slots.remove(&stale_owner) {
                            stale_slots.push(slot);
                        }
                    }
                    let outcome = match slots.get(&owner) {
                        Some(SlotEntry::Ready(slot))
                            if !slot.disconnected.load(Ordering::SeqCst) =>
                        {
                            SlotLookup::Ready
                        }
                        Some(SlotEntry::Launching(_, receiver)) => {
                            SlotLookup::Wait(receiver.clone())
                        }
                        Some(SlotEntry::Ready(_)) | None => {
                            if slots.len() >= MAX_BROWSER_PROCESSES {
                                logging::warn!(
                                    owner_id = %owner,
                                    count = slots.len(),
                                    code = %ConnectorErrorCode::BrowserBusy.code(),
                                    "connectors.browser_process_limit_reached"
                                );
                                SlotLookup::Busy
                            } else {
                                let token = self.next_slot.fetch_add(1, Ordering::Relaxed);
                                let (sender, receiver) = tokio::sync::watch::channel(false);
                                slots.insert(owner.clone(), SlotEntry::Launching(token, receiver));
                                SlotLookup::Reserved(SlotReservation {
                                    slots: &self.slots,
                                    owner: owner.clone(),
                                    token,
                                    sender,
                                    armed: true,
                                })
                            }
                        }
                    };
                    (stale_slots, outcome)
                };
                for slot in stale_slots {
                    self.stop_slot(&slot).await;
                }
                match outcome {
                    SlotLookup::Ready => return Ok(()),
                    SlotLookup::Busy => {
                        return Err(connector_error(ConnectorErrorCode::BrowserBusy));
                    }
                    SlotLookup::Reserved(reservation) => break reservation,
                    SlotLookup::Wait(mut receiver) => {
                        if receiver.wait_for(|done| *done).await.is_err() {
                            logging::debug!(owner_id = %owner, "connectors.browser_launch_waiter_channel_closed");
                        }
                    }
                }
            };
            let profile_root = self
                .options
                .profile_root
                .clone()
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserLaunchFailed))?;
            let candidates = match self.options.executable_path.clone() {
                Some(path) => vec![path],
                None => candidate_executables(),
            };
            let mut last_error = connector_error(ConnectorErrorCode::BrowserMissing);
            for candidate in candidates {
                if !is_executable_file(&candidate) {
                    continue;
                }
                match self.launch(&owner, &candidate, &profile_root).await {
                    Ok(slot) => {
                        let inserted = {
                            let mut slots = lock(&self.slots);
                            let still_reserved = matches!(
                                slots.get(&owner),
                                Some(SlotEntry::Launching(existing, _))
                                    if *existing == reservation.token
                            );
                            if still_reserved {
                                slots.insert(owner.clone(), SlotEntry::Ready(slot.clone()));
                                Some(slots.len())
                            } else {
                                None
                            }
                        };
                        reservation.armed = false;
                        reservation.sender.send_replace(true);
                        if let Some(count) = inserted {
                            logging::info!(
                                owner_id = %owner,
                                count,
                                phase = "launch",
                                duration_ms = started.elapsed().as_millis() as u64,
                                "connectors.browser_process_started"
                            );
                            return Ok(());
                        }
                        self.stop_slot(&slot).await;
                        return Err(connector_error(ConnectorErrorCode::BrowserDisconnected));
                    }
                    Err(error) => last_error = error,
                }
            }
            Err(last_error)
        })
    }

    fn release_owner(&self, owner: TaskId) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let entry = lock(&self.slots).remove(&owner);
            if let Some(SlotEntry::Ready(slot)) = entry {
                self.stop_slot(&slot).await;
            }
            Ok(())
        })
    }

    fn shutdown(&self) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let slots: Vec<Arc<BrowserSlot>> = {
                let mut slots = lock(&self.slots);
                slots
                    .drain()
                    .filter_map(|(_, entry)| match entry {
                        SlotEntry::Ready(slot) => Some(slot),
                        SlotEntry::Launching(_, _) => None,
                    })
                    .collect()
            };
            for slot in slots {
                self.stop_slot(&slot).await;
            }
            let keys: Vec<PageKey> = lock(&self.pages).keys().copied().collect();
            for key in keys {
                self.remove_page(key).await;
            }
            lock(&self.contexts).clear();
            lock(&self.context_slots).clear();
            lock(&self.page_contexts).clear();
            lock(&self.page_targets).clear();
            lock(&self.targets).clear();
            Ok(())
        })
    }

    fn create_context(&self, owner: TaskId) -> BackendFuture<'_, ContextKey> {
        Box::pin(async move {
            let slot = self.owner_slot(&owner).await?;
            let id = {
                let guard = slot.browser.lock().await;
                let browser = guard
                    .as_ref()
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserDisconnected))?;
                let id = browser
                    .create_browser_context(
                        CreateBrowserContextParams::builder()
                            .dispose_on_detach(true)
                            .build(),
                    )
                    .await
                    .map_err(map_backend_error)?;
                browser
                    .execute(SetDownloadBehaviorParams {
                        behavior: SetDownloadBehaviorBehavior::Deny,
                        browser_context_id: Some(id.clone()),
                        download_path: None,
                        events_enabled: None,
                    })
                    .await
                    .map_err(map_backend_error)?;
                id
            };
            lock(&slot.contexts).insert(id.clone());
            let key = ContextKey(self.next_context.fetch_add(1, Ordering::SeqCst));
            lock(&self.contexts).insert(key, id);
            lock(&self.context_slots).insert(key, slot);
            Ok(key)
        })
    }

    fn dispose_context(&self, context: ContextKey) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let id = lock(&self.contexts).remove(&context);
            let page_keys: Vec<PageKey> = lock(&self.page_contexts)
                .iter()
                .filter(|(_, value)| **value == context)
                .map(|(key, _)| *key)
                .collect();
            for key in page_keys {
                self.remove_page(key).await;
            }
            let slot = lock(&self.context_slots).remove(&context);
            let (Some(id), Some(slot)) = (id, slot) else {
                return Ok(());
            };
            lock(&slot.contexts).remove(&id);
            let guard = match tokio::time::timeout(CLEANUP_TIMEOUT, slot.browser.lock()).await {
                Ok(guard) => guard,
                Err(_) => return Err(ConnectorError::timeout()),
            };
            let Some(browser) = guard.as_ref() else {
                return Ok(());
            };
            match tokio::time::timeout(CLEANUP_TIMEOUT, browser.dispose_browser_context(id)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(CdpError::Chrome(error))) if error.code == -32000 => Ok(()),
                Ok(Err(error)) => Err(map_backend_error(error)),
                Err(_) => Err(ConnectorError::timeout()),
            }
        })
    }

    fn new_page(&self, context: ContextKey) -> BackendFuture<'_, PageKey> {
        Box::pin(async move {
            let context_id = self.context_id(context)?;
            let slot = self
                .context_slot(context)
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserDisconnected))?;
            let page = {
                let guard = slot.browser.lock().await;
                let browser = guard
                    .as_ref()
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserDisconnected))?;
                let mut params = CreateTargetParams::new("about:blank");
                params.browser_context_id = Some(context_id);
                browser.new_page(params).await.map_err(map_backend_error)?
            };
            match self.install_page(&slot, &page, context).await {
                Ok(key) => Ok(key),
                Err(error) => {
                    if let Err(_close) = page.close().await {
                        logging::debug!(phase = "page", "connectors.browser_page_close_failed");
                    }
                    Err(error)
                }
            }
        })
    }

    fn close_page(&self, page: PageKey) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let key = page;
            let page = lock(&self.pages).remove(&key);
            let slot = lock(&self.page_contexts)
                .remove(&key)
                .and_then(|context| self.context_slot(context));
            if let Some((slot_id, target)) = lock(&self.page_targets).remove(&key) {
                lock(&self.targets).remove(&(slot_id, target.clone()));
                if let Some(slot) = slot {
                    lock(&slot.policies).remove(&target);
                    if let Some(handle) = lock(&slot.policy_tasks).remove(&target) {
                        handle.abort();
                    }
                }
            }
            if let Some(handle) = lock(&self.streams).remove(&key) {
                handle.abort();
            }
            if let Some(page) = page
                && let Err(error) = page.close().await
            {
                logging::debug!(phase = "page", code = %map_backend_error(error).code(), "connectors.browser_page_close_failed");
            }
            Ok(())
        })
    }

    fn context_pages(&self, context: ContextKey) -> BackendFuture<'_, Vec<PageDescriptor>> {
        Box::pin(async move {
            let context_id = self.context_id(context)?;
            let slot = self
                .context_slot(context)
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserDisconnected))?;
            let guard = slot.browser.lock().await;
            let browser = guard
                .as_ref()
                .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserDisconnected))?;
            let targets = browser
                .execute(GetTargetsParams { filter: None })
                .await
                .map_err(map_backend_error)?
                .result
                .target_infos;
            let mut result = Vec::new();
            for target in targets {
                if target.r#type != "page"
                    || target.browser_context_id.as_ref() != Some(&context_id)
                {
                    continue;
                }
                let target_key = (slot.id, target.target_id.as_ref().to_owned());
                let existing = { lock(&self.targets).get(&target_key).copied() };
                let key = match existing {
                    Some(key) => key,
                    None => {
                        let deadline = Instant::now()
                            .checked_add(Duration::from_secs(1))
                            .unwrap_or_else(Instant::now);
                        let page = loop {
                            match browser.get_page(target.target_id.clone()).await {
                                Ok(value) => break value,
                                Err(_) if Instant::now() < deadline => {
                                    tokio::time::sleep(Duration::from_millis(25)).await;
                                }
                                Err(error) => return Err(map_backend_error(error)),
                            }
                        };
                        self.install_page(&slot, &page, context).await?
                    }
                };
                let opener = target.opener_id.as_ref().and_then(|id| {
                    lock(&self.targets)
                        .get(&(slot.id, id.as_ref().to_owned()))
                        .copied()
                });
                result.push(PageDescriptor { page: key, opener });
            }
            Ok(result)
        })
    }

    fn activate(&self, page: PageKey) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let page = self.page(page)?;
            page.bring_to_front().await.map_err(map_backend_error)?;
            Ok(())
        })
    }

    fn navigate(&self, page: PageKey, url: &str) -> BackendFuture<'_, ()> {
        let url = url.to_owned();
        Box::pin(async move {
            let page = self.page(page)?;
            page.goto(NavigateParams::new(url))
                .await
                .map_err(map_navigation_error)?;
            wait_for_document(&page).await
        })
    }

    fn history(&self, page: PageKey, direction: HistoryDirection) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let page = self.page(page)?;
            let expected_url = match direction {
                HistoryDirection::Reload => {
                    page.reload().await.map_err(map_navigation_error)?;
                    None
                }
                HistoryDirection::Back | HistoryDirection::Forward => {
                    let history = page
                        .execute(GetNavigationHistoryParams {})
                        .await
                        .map_err(map_backend_error)?
                        .result;
                    let index = match direction {
                        HistoryDirection::Back => history.current_index - 1,
                        HistoryDirection::Forward => history.current_index + 1,
                        HistoryDirection::Reload => history.current_index,
                    };
                    let entry = usize::try_from(index)
                        .ok()
                        .and_then(|index| history.entries.get(index))
                        .ok_or_else(|| {
                            connector_error(ConnectorErrorCode::BrowserNavigationFailed)
                        })?;
                    let expected = entry.url.clone();
                    page.execute(NavigateToHistoryEntryParams::new(entry.id))
                        .await
                        .map_err(map_navigation_error)?;
                    Some(expected)
                }
            };
            if let Some(expected) = expected_url {
                wait_for_url(&page, &expected).await?;
            }
            wait_for_document(&page).await
        })
    }

    fn page_info(&self, page: PageKey) -> BackendFuture<'_, PageInfo> {
        Box::pin(async move {
            let page = self.page(page)?;
            let raw_url = page.url().await.map_err(map_backend_error)?;
            let title = match page.get_title().await {
                Ok(Some(title)) => title,
                Ok(None) | Err(_) => String::new(),
            };
            let history = page
                .execute(GetNavigationHistoryParams {})
                .await
                .map_err(map_backend_error)?
                .result;
            let history_url = usize::try_from(history.current_index)
                .ok()
                .and_then(|index| history.entries.get(index))
                .map(|entry| entry.url.clone());
            let allow_loopback = self.options.allow_loopback;
            let url = raw_url
                .clone()
                .filter(|value| allowed_document_url_with_policy(value, allow_loopback))
                .or_else(|| {
                    history_url
                        .filter(|value| allowed_document_url_with_policy(value, allow_loopback))
                });
            Ok(PageInfo {
                url,
                raw_url,
                title,
                can_go_back: history.current_index > 0,
                can_go_forward: usize::try_from(history.current_index)
                    .ok()
                    .is_some_and(|index| index + 1 < history.entries.len()),
            })
        })
    }

    fn snapshot(&self, page: PageKey) -> BackendFuture<'_, Vec<AxSnapshotNode>> {
        Box::pin(async move {
            let page = self.page(page)?;
            let tree = page
                .execute(GetFrameTreeParams {})
                .await
                .map_err(map_backend_error)?
                .result
                .frame_tree;
            let mut frames = Vec::new();
            collect_frames(&tree, 0, &mut frames);
            frames.truncate(MAX_SNAPSHOT_FRAMES);
            let mut result = Vec::new();
            for (index, (frame, level)) in frames.into_iter().enumerate() {
                if result.len() >= MAX_SNAPSHOT_NODES {
                    break;
                }
                let params = GetFullAxTreeParams {
                    depth: None,
                    frame_id: (index > 0).then_some(frame),
                };
                match page.execute(params).await {
                    Ok(response) => {
                        flatten_ax_nodes(&response.result.nodes, level, &mut result);
                    }
                    Err(CdpError::Chrome(_)) if index > 0 => {}
                    Err(error) => return Err(map_backend_error(error)),
                }
            }
            Ok(result)
        })
    }

    fn text(&self, page: PageKey) -> BackendFuture<'_, String> {
        Box::pin(async move {
            let page = self.page(page)?;
            let expression = format!(
                "(document.body && typeof document.body.innerText === 'string') ? document.body.innerText.slice(0, {MAX_READ_TEXT_UTF16}) : ''"
            );
            let result = page.evaluate(expression).await.map_err(map_backend_error)?;
            Ok(result
                .value()
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_owned())
        })
    }

    fn screenshot(&self, page: PageKey) -> BackendFuture<'_, Arc<[u8]>> {
        Box::pin(async move {
            let page = self.page(page)?;
            let bytes = page
                .screenshot(
                    ScreenshotParams::builder()
                        .format(CaptureScreenshotFormat::Jpeg)
                        .quality(SCREENSHOT_QUALITY)
                        .build(),
                )
                .await
                .map_err(map_backend_error)?;
            if bytes.len() > MAX_SCREENSHOT_BYTES {
                return Err(connector_error(ConnectorErrorCode::TooLarge));
            }
            Ok(Arc::from(bytes))
        })
    }

    fn click(&self, page: PageKey, backend_node_id: i64) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let page = self.page(page)?;
            let (x, y) = node_center(&page, backend_node_id).await?;
            dispatch_mouse(
                &page,
                &MouseSpec {
                    event: MouseDispatch::Move,
                    x,
                    y,
                    button: BrowserMouseButton::Left,
                    click_count: 1,
                    modifiers: Vec::new(),
                },
            )
            .await?;
            for event in [MouseDispatch::Down, MouseDispatch::Up] {
                dispatch_mouse(
                    &page,
                    &MouseSpec {
                        event,
                        x,
                        y,
                        button: BrowserMouseButton::Left,
                        click_count: 1,
                        modifiers: Vec::new(),
                    },
                )
                .await?;
            }
            Ok(())
        })
    }

    fn hover(&self, page: PageKey, backend_node_id: i64) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let page = self.page(page)?;
            let (x, y) = node_center(&page, backend_node_id).await?;
            dispatch_mouse(
                &page,
                &MouseSpec {
                    event: MouseDispatch::Move,
                    x,
                    y,
                    button: BrowserMouseButton::Left,
                    click_count: 1,
                    modifiers: Vec::new(),
                },
            )
            .await
        })
    }

    fn type_text(&self, page: PageKey, backend_node_id: i64, text: &str) -> BackendFuture<'_, ()> {
        let text = text.to_owned();
        Box::pin(async move {
            let page = self.page(page)?;
            page.execute(FocusParams {
                node_id: None,
                backend_node_id: Some(BackendNodeId::new(backend_node_id)),
                object_id: None,
            })
            .await
            .map_err(map_reference_error)?;
            page.evaluate_expression(
                EvaluateParams::builder()
                    .expression(
                        "(document.activeElement && document.activeElement.select) ? document.activeElement.select() : null",
                    )
                    .build()
                    .map_err(|_| ConnectorError::protocol_error())?,
            )
            .await
            .map_err(map_reference_error)?;
            page.execute(InputInsertTextParams::new(text))
                .await
                .map_err(map_backend_error)?;
            Ok(())
        })
    }

    fn press_key(&self, page: PageKey, chord: &KeyChord) -> BackendFuture<'_, ()> {
        let chord = chord.clone();
        Box::pin(async move {
            let page = self.page(page)?;
            let mut active = Vec::new();
            for modifier in &chord.modifiers {
                let spec = key_spec(modifier_name(*modifier))
                    .ok_or_else(ConnectorError::invalid_request)?;
                dispatch_key(
                    &page,
                    &KeyStroke {
                        event: KeyDispatch::Down,
                        key: spec,
                        modifiers: active.clone(),
                    },
                )
                .await?;
                active.push(*modifier);
            }
            dispatch_key(
                &page,
                &KeyStroke {
                    event: KeyDispatch::Down,
                    key: chord.key.clone(),
                    modifiers: active.clone(),
                },
            )
            .await?;
            dispatch_key(
                &page,
                &KeyStroke {
                    event: KeyDispatch::Up,
                    key: chord.key,
                    modifiers: active.clone(),
                },
            )
            .await?;
            for modifier in chord.modifiers.iter().rev() {
                active.pop();
                let spec = key_spec(modifier_name(*modifier))
                    .ok_or_else(ConnectorError::invalid_request)?;
                dispatch_key(
                    &page,
                    &KeyStroke {
                        event: KeyDispatch::Up,
                        key: spec,
                        modifiers: active.clone(),
                    },
                )
                .await?;
            }
            Ok(())
        })
    }

    fn scroll(
        &self,
        page: PageKey,
        direction: WheelDirection,
        amount: f64,
    ) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let page = self.page(page)?;
            let (delta_x, delta_y) = match direction {
                WheelDirection::Up => (0.0, -amount),
                WheelDirection::Down => (0.0, amount),
                WheelDirection::Left => (-amount, 0.0),
                WheelDirection::Right => (amount, 0.0),
            };
            page.move_mouse(chromiumoxide::layout::Point::new(640.0, 400.0))
                .await
                .map_err(map_backend_error)?;
            dispatch_wheel(&page, 640.0, 400.0, delta_x, delta_y, &[]).await
        })
    }

    fn mouse(&self, page: PageKey, spec: &MouseSpec) -> BackendFuture<'_, ()> {
        let spec = spec.clone();
        Box::pin(async move {
            let page = self.page(page)?;
            dispatch_mouse(&page, &spec).await
        })
    }

    fn wheel(&self, page: PageKey, spec: &WheelSpec) -> BackendFuture<'_, ()> {
        let spec = spec.clone();
        Box::pin(async move {
            let page = self.page(page)?;
            dispatch_wheel(
                &page,
                spec.x,
                spec.y,
                spec.delta_x,
                spec.delta_y,
                &spec.modifiers,
            )
            .await
        })
    }

    fn key(&self, page: PageKey, stroke: &KeyStroke) -> BackendFuture<'_, ()> {
        let stroke = stroke.clone();
        Box::pin(async move {
            let page = self.page(page)?;
            dispatch_key(&page, &stroke).await
        })
    }

    fn insert_text(&self, page: PageKey, text: &str) -> BackendFuture<'_, ()> {
        let text = text.to_owned();
        Box::pin(async move {
            let page = self.page(page)?;
            page.execute(InputInsertTextParams::new(text))
                .await
                .map_err(map_backend_error)?;
            Ok(())
        })
    }

    fn start_screencast(
        &self,
        page: PageKey,
        sink: mpsc::UnboundedSender<RawFrame>,
    ) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            let key = page;
            let page = self.page(key)?;
            if let Some(handle) = lock(&self.streams).remove(&key) {
                handle.abort();
            }
            let mut events = page
                .event_listener::<EventScreencastFrame>()
                .await
                .map_err(map_backend_error)?;
            page.execute(StartScreencastParams {
                format: Some(StartScreencastFormat::Jpeg),
                quality: Some(FRAME_QUALITY),
                max_width: Some(i64::from(FRAME_MAX_WIDTH)),
                max_height: Some(i64::from(FRAME_MAX_HEIGHT)),
                every_nth_frame: Some(1),
            })
            .await
            .map_err(map_backend_error)?;
            let frame_page = page.clone();
            let handle = tokio::spawn(async move {
                while let Some(event) = events.next().await {
                    if frame_page
                        .execute(ScreencastFrameAckParams::new(event.session_id))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    let encoded: &str = event.data.as_ref();
                    if encoded.len() > FRAME_MAX_BYTES {
                        continue;
                    }
                    let Some(jpeg) = decode_base64(encoded) else {
                        continue;
                    };
                    let frame = RawFrame {
                        jpeg: Arc::from(jpeg),
                        width: event.metadata.device_width.round().max(0.0) as u32,
                        height: event.metadata.device_height.round().max(0.0) as u32,
                    };
                    if sink.send(frame).is_err() {
                        break;
                    }
                }
            });
            lock(&self.streams).insert(key, handle);
            Ok(())
        })
    }

    fn stop_screencast(&self, page: PageKey) -> BackendFuture<'_, ()> {
        Box::pin(async move {
            if let Some(handle) = lock(&self.streams).remove(&page) {
                handle.abort();
            }
            let page = self.page(page)?;
            page.execute(StopScreencastParams {})
                .await
                .map_err(map_backend_error)?;
            Ok(())
        })
    }

    fn disconnect_events(&self) -> Option<mpsc::UnboundedReceiver<TaskId>> {
        lock(&self.disconnect_receiver).take()
    }
}

pub(crate) fn devtools_websocket(contents: &str) -> Option<String> {
    let mut lines = contents.lines();
    let port: u16 = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim();
    if !path.starts_with("/devtools/browser/") {
        return None;
    }
    Some(format!("ws://127.0.0.1:{port}{path}"))
}

fn map_backend_error(error: CdpError) -> ConnectorError {
    match error {
        CdpError::Timeout => ConnectorError::timeout(),
        CdpError::NotFound | CdpError::FrameNotFound(_) => {
            connector_error(ConnectorErrorCode::BrowserTabUnavailable)
        }
        CdpError::Ws(_)
        | CdpError::Io(_)
        | CdpError::ChannelSendError(_)
        | CdpError::NoResponse
        | CdpError::UnexpectedWsMessage(_) => {
            connector_error(ConnectorErrorCode::BrowserDisconnected)
        }
        CdpError::LaunchExit(_, _) | CdpError::LaunchTimeout(_) | CdpError::LaunchIo(_, _) => {
            connector_error(ConnectorErrorCode::BrowserLaunchFailed)
        }
        CdpError::Chrome(_)
        | CdpError::Serde(_)
        | CdpError::ChromeMessage(_)
        | CdpError::DecodeError(_)
        | CdpError::ScrollingFailed(_)
        | CdpError::JavascriptException(_)
        | CdpError::Url(_)
        | CdpError::InvalidMessage(_, _) => ConnectorError::protocol_error(),
    }
}

fn map_navigation_error(error: CdpError) -> ConnectorError {
    match error {
        CdpError::ChromeMessage(_) | CdpError::Chrome(_) | CdpError::Timeout => {
            connector_error(ConnectorErrorCode::BrowserNavigationFailed)
        }
        other => map_backend_error(other),
    }
}

fn map_reference_error(error: CdpError) -> ConnectorError {
    match error {
        CdpError::NotFound | CdpError::Chrome(_) | CdpError::ChromeMessage(_) => {
            connector_error(ConnectorErrorCode::BrowserReferenceStale)
        }
        other => map_backend_error(other),
    }
}

fn collect_frames(
    tree: &chromiumoxide::cdp::browser_protocol::page::FrameTree,
    level: usize,
    output: &mut Vec<(chromiumoxide::cdp::browser_protocol::page::FrameId, usize)>,
) {
    output.push((tree.frame.id.clone(), level));
    if let Some(children) = tree.child_frames.as_ref() {
        for child in children {
            collect_frames(child, level.saturating_add(1), output);
        }
    }
}

fn flatten_ax_nodes(nodes: &[AxNode], depth_offset: usize, output: &mut Vec<AxSnapshotNode>) {
    let mut by_id: HashMap<&str, &AxNode> = HashMap::new();
    for node in nodes {
        by_id.insert(node.node_id.as_ref(), node);
    }
    let mut roots: Vec<&AxNode> = nodes
        .iter()
        .filter(|node| {
            node.parent_id
                .as_ref()
                .is_none_or(|parent| !by_id.contains_key(parent.as_ref()))
        })
        .collect();
    if roots.is_empty() {
        roots = nodes.iter().collect();
    }
    let mut visited: HashSet<&str> = HashSet::new();
    let mut stack: Vec<(&AxNode, usize)> = roots
        .into_iter()
        .rev()
        .map(|node| (node, depth_offset))
        .collect();
    while let Some((node, depth)) = stack.pop() {
        if output.len() >= MAX_SNAPSHOT_NODES {
            break;
        }
        if !visited.insert(node.node_id.as_ref()) {
            continue;
        }
        let children = node
            .child_ids
            .as_ref()
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| by_id.get(id.as_ref()).copied())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !node.ignored {
            let role = ax_text(node.role.as_ref()).unwrap_or_default();
            let name = ax_text(node.name.as_ref()).unwrap_or_default();
            let value = ax_text(node.value.as_ref());
            let mut disabled = false;
            let mut checked = None;
            if let Some(properties) = node.properties.as_ref() {
                for property in properties {
                    match property.name {
                        AxPropertyName::Disabled => {
                            disabled = property
                                .value
                                .value
                                .as_ref()
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false);
                        }
                        AxPropertyName::Checked => {
                            checked = ax_text(Some(&property.value)).map(|value| {
                                if value == "true" {
                                    "true".to_owned()
                                } else if value == "false" {
                                    "false".to_owned()
                                } else {
                                    value
                                }
                            });
                        }
                        _ => {}
                    }
                }
            }
            output.push(AxSnapshotNode {
                depth,
                role,
                name,
                value,
                disabled,
                checked,
                backend_node_id: node.backend_dom_node_id.map(|id| *id.inner()),
            });
            for child in children.into_iter().rev() {
                stack.push((child, depth.saturating_add(1)));
            }
        } else {
            for child in children.into_iter().rev() {
                stack.push((child, depth));
            }
        }
    }
}

fn ax_text(value: Option<&AxValue>) -> Option<String> {
    let value = value?.value.as_ref()?;
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Bool(boolean) => Some(boolean.to_string()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Null => None,
        other => Some(other.to_string()),
    }
}

async fn wait_for_url(page: &Page, expected: &str) -> Result<(), ConnectorError> {
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(5))
        .unwrap_or_else(Instant::now);
    loop {
        if let Ok(Some(url)) = page.url().await
            && url == expected
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn wait_for_document(page: &Page) -> Result<(), ConnectorError> {
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(5))
        .unwrap_or_else(Instant::now);
    loop {
        match page.evaluate("document.readyState").await {
            Ok(result) => {
                if result
                    .value()
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|state| matches!(state, "interactive" | "complete"))
                {
                    return Ok(());
                }
            }
            Err(CdpError::Chrome(_)) | Err(CdpError::JavascriptException(_)) => {}
            Err(error) => return Err(map_navigation_error(error)),
        }
        if Instant::now() >= deadline {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn node_center(page: &Page, backend_node_id: i64) -> Result<(f64, f64), ConnectorError> {
    page.execute(ScrollIntoViewIfNeededParams {
        node_id: None,
        backend_node_id: Some(BackendNodeId::new(backend_node_id)),
        object_id: None,
        rect: None,
    })
    .await
    .map_err(map_reference_error)?;
    let model = page
        .execute(GetBoxModelParams {
            node_id: None,
            backend_node_id: Some(BackendNodeId::new(backend_node_id)),
            object_id: None,
        })
        .await
        .map_err(map_reference_error)?
        .result
        .model;
    let quad = model.content.inner();
    if quad.len() < 8 {
        return Err(connector_error(ConnectorErrorCode::BrowserReferenceStale));
    }
    let x = (quad[0] + quad[2] + quad[4] + quad[6]) / 4.0;
    let y = (quad[1] + quad[3] + quad[5] + quad[7]) / 4.0;
    Ok((x, y))
}

async fn dispatch_mouse(page: &Page, spec: &MouseSpec) -> Result<(), ConnectorError> {
    let event = dispatch_mouse_event(spec.event);
    let button = match spec.event {
        MouseDispatch::Move => None,
        MouseDispatch::Down | MouseDispatch::Up => Some(mouse_button_value(spec.button)),
    };
    let buttons = match spec.event {
        MouseDispatch::Down => mouse_button_mask(spec.button),
        MouseDispatch::Move | MouseDispatch::Up => 0,
    };
    let mut builder = DispatchMouseEventParams::builder()
        .r#type(event)
        .x(spec.x)
        .y(spec.y)
        .modifiers(modifier_bits(&spec.modifiers))
        .buttons(buttons)
        .click_count(i64::from(spec.click_count));
    if let Some(button) = button {
        builder = builder.button(button);
    }
    let params = builder
        .build()
        .map_err(|_| ConnectorError::protocol_error())?;
    page.execute(params).await.map_err(map_backend_error)?;
    Ok(())
}

async fn dispatch_wheel(
    page: &Page,
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
    modifiers: &[BrowserModifier],
) -> Result<(), ConnectorError> {
    let params = DispatchMouseEventParams::builder()
        .r#type(DispatchMouseEventType::MouseWheel)
        .x(x)
        .y(y)
        .modifiers(modifier_bits(modifiers))
        .delta_x(delta_x)
        .delta_y(delta_y)
        .build()
        .map_err(|_| ConnectorError::protocol_error())?;
    page.execute(params).await.map_err(map_backend_error)?;
    Ok(())
}

async fn dispatch_key(page: &Page, stroke: &KeyStroke) -> Result<(), ConnectorError> {
    let mut builder = DispatchKeyEventParams::builder()
        .r#type(dispatch_key_event(stroke.event))
        .modifiers(modifier_bits(&stroke.modifiers))
        .key(stroke.key.key.clone())
        .windows_virtual_key_code(stroke.key.virtual_key)
        .native_virtual_key_code(stroke.key.virtual_key);
    if let Some(code) = stroke.key.code.as_ref() {
        builder = builder.code(code.clone());
    }
    if matches!(stroke.event, KeyDispatch::Down)
        && let Some(text) = stroke.key.text.as_ref()
    {
        builder = builder.text(text.clone()).unmodified_text(text.clone());
    }
    let params = builder
        .build()
        .map_err(|_| ConnectorError::protocol_error())?;
    page.execute(params).await.map_err(map_backend_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::sync::Notify;

    struct FakePage {
        context: ContextKey,
        url: Option<String>,
        title: String,
        history: Vec<Option<String>>,
        index: usize,
        opener: Option<PageKey>,
        closed: bool,
        snapshot: Vec<AxSnapshotNode>,
        text: String,
        popup: Option<String>,
    }

    struct Gate {
        entered: Arc<Notify>,
        release: Arc<Notify>,
    }

    struct FakeState {
        contexts: HashMap<ContextKey, Vec<PageKey>>,
        pages: HashMap<PageKey, FakePage>,
        next_context: u64,
        next_page: u64,
        started: usize,
        stopped: usize,
        screenshot: Arc<[u8]>,
        frames: HashMap<PageKey, mpsc::UnboundedSender<RawFrame>>,
        started_streams: usize,
        stopped_streams: usize,
        navigations: Vec<String>,
        navigated_pages: Vec<(PageKey, String)>,
        clicks: Vec<i64>,
        hovers: Vec<i64>,
        typed: Vec<(i64, String)>,
        keys: Vec<KeyStroke>,
        mouse: Vec<MouseSpec>,
        wheels: Vec<WheelSpec>,
        inserts: Vec<String>,
        activated: Vec<PageKey>,
        disposed: Vec<ContextKey>,
        closed_pages: Vec<PageKey>,
        released: Vec<TaskId>,
        owners: HashSet<TaskId>,
        owner_limit: Option<usize>,
        policy_installed: HashSet<PageKey>,
        block_next: bool,
        navigation_fails: bool,
        gate: Option<Gate>,
    }

    struct FakeBackend {
        state: Mutex<FakeState>,
        disconnect: mpsc::UnboundedSender<TaskId>,
        disconnect_receiver: Mutex<Option<mpsc::UnboundedReceiver<TaskId>>>,
    }

    impl FakeBackend {
        fn new() -> Self {
            let (disconnect, receiver) = mpsc::unbounded_channel();
            Self {
                state: Mutex::new(FakeState {
                    contexts: HashMap::new(),
                    pages: HashMap::new(),
                    next_context: 1,
                    next_page: 1,
                    started: 0,
                    stopped: 0,
                    screenshot: Arc::from(vec![0xff, 0xd8, 0xff, 0xd9]),
                    frames: HashMap::new(),
                    started_streams: 0,
                    stopped_streams: 0,
                    navigations: Vec::new(),
                    navigated_pages: Vec::new(),
                    clicks: Vec::new(),
                    hovers: Vec::new(),
                    typed: Vec::new(),
                    keys: Vec::new(),
                    mouse: Vec::new(),
                    wheels: Vec::new(),
                    inserts: Vec::new(),
                    activated: Vec::new(),
                    disposed: Vec::new(),
                    closed_pages: Vec::new(),
                    released: Vec::new(),
                    owners: HashSet::new(),
                    owner_limit: None,
                    policy_installed: HashSet::new(),
                    block_next: false,
                    navigation_fails: false,
                    gate: None,
                }),
                disconnect,
                disconnect_receiver: Mutex::new(Some(receiver)),
            }
        }

        fn set_owner_limit(&self, limit: usize) {
            lock(&self.state).owner_limit = Some(limit);
        }

        fn policy_installed(&self, page: PageKey) -> bool {
            lock(&self.state).policy_installed.contains(&page)
        }

        fn disconnect(&self, owner: &TaskId) {
            lock(&self.state).owners.remove(owner);
            self.disconnect
                .send(owner.clone())
                .expect("fake disconnect");
        }

        fn page_key(&self) -> PageKey {
            let state = lock(&self.state);
            *state.pages.keys().next().expect("fake page")
        }

        fn set_snapshot(&self, nodes: Vec<AxSnapshotNode>) {
            let key = self.page_key();
            let mut state = lock(&self.state);
            if let Some(page) = state.pages.get_mut(&key) {
                page.snapshot = nodes;
            }
        }

        fn set_text(&self, text: &str) {
            let key = self.page_key();
            let mut state = lock(&self.state);
            if let Some(page) = state.pages.get_mut(&key) {
                page.text = text.to_owned();
            }
        }

        fn set_popup(&self, url: &str) {
            let key = self.page_key();
            let mut state = lock(&self.state);
            if let Some(page) = state.pages.get_mut(&key) {
                page.popup = Some(url.to_owned());
            }
        }

        fn fail_navigation(&self) {
            lock(&self.state).navigation_fails = true;
        }

        fn block_next(&self) -> (Arc<Notify>, Arc<Notify>) {
            let entered = Arc::new(Notify::new());
            let release = Arc::new(Notify::new());
            let mut state = lock(&self.state);
            state.block_next = true;
            state.gate = Some(Gate {
                entered: entered.clone(),
                release: release.clone(),
            });
            (entered, release)
        }

        async fn maybe_block(&self) {
            let gate = {
                let mut state = lock(&self.state);
                if state.block_next {
                    state.block_next = false;
                    state.gate.take()
                } else {
                    None
                }
            };
            if let Some(gate) = gate {
                gate.entered.notify_one();
                gate.release.notified().await;
            }
        }

        fn send_frame(&self, page: PageKey, frame: RawFrame) {
            let sender = lock(&self.state).frames.get(&page).cloned();
            if let Some(sender) = sender {
                sender.send(frame).ok();
            }
        }

        fn create_page(
            state: &mut FakeState,
            context: ContextKey,
            opener: Option<PageKey>,
            url: Option<String>,
        ) -> PageKey {
            let key = PageKey(state.next_page);
            state.next_page += 1;
            let history = vec![url.clone()];
            state.pages.insert(
                key,
                FakePage {
                    context,
                    url,
                    title: String::new(),
                    history,
                    index: 0,
                    opener,
                    closed: false,
                    snapshot: Vec::new(),
                    text: String::new(),
                    popup: None,
                },
            );
            state.contexts.entry(context).or_default().push(key);
            state.policy_installed.insert(key);
            key
        }
    }

    impl BrowserBackend for FakeBackend {
        fn ensure_started(&self, owner: TaskId) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.owners.contains(&owner) {
                    if let Some(limit) = state.owner_limit
                        && state.owners.len() >= limit
                    {
                        return Err(connector_error(ConnectorErrorCode::BrowserBusy));
                    }
                    state.owners.insert(owner);
                }
                state.started += 1;
                Ok(())
            })
        }

        fn release_owner(&self, owner: TaskId) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                state.owners.remove(&owner);
                state.released.push(owner);
                Ok(())
            })
        }

        fn shutdown(&self) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                state.stopped += 1;
                state.owners.clear();
                state.frames.clear();
                Ok(())
            })
        }

        fn create_context(&self, _owner: TaskId) -> BackendFuture<'_, ContextKey> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                let key = ContextKey(state.next_context);
                state.next_context += 1;
                state.contexts.insert(key, Vec::new());
                Ok(key)
            })
        }

        fn dispose_context(&self, context: ContextKey) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                state.disposed.push(context);
                if let Some(pages) = state.contexts.remove(&context) {
                    for page in pages {
                        state.pages.remove(&page);
                        state.frames.remove(&page);
                    }
                }
                Ok(())
            })
        }

        fn new_page(&self, context: ContextKey) -> BackendFuture<'_, PageKey> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.contexts.contains_key(&context) {
                    return Err(connector_error(
                        ConnectorErrorCode::BrowserSessionUnavailable,
                    ));
                }
                Ok(Self::create_page(&mut state, context, None, None))
            })
        }

        fn close_page(&self, page: PageKey) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                if let Some(entry) = state.pages.get_mut(&page) {
                    entry.closed = true;
                }
                state.closed_pages.push(page);
                Ok(())
            })
        }

        fn context_pages(&self, context: ContextKey) -> BackendFuture<'_, Vec<PageDescriptor>> {
            Box::pin(async move {
                let state = lock(&self.state);
                let pages = state.contexts.get(&context).cloned().unwrap_or_default();
                Ok(pages
                    .into_iter()
                    .filter(|page| state.pages.get(page).is_some_and(|entry| !entry.closed))
                    .map(|page| PageDescriptor {
                        page,
                        opener: state.pages.get(&page).and_then(|entry| entry.opener),
                    })
                    .collect())
            })
        }

        fn activate(&self, page: PageKey) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                lock(&self.state).activated.push(page);
                Ok(())
            })
        }

        fn navigate(&self, page: PageKey, url: &str) -> BackendFuture<'_, ()> {
            let url = url.to_owned();
            Box::pin(async move {
                self.maybe_block().await;
                let mut state = lock(&self.state);
                if state.navigation_fails {
                    state.navigation_fails = false;
                    return Err(connector_error(ConnectorErrorCode::BrowserNavigationFailed));
                }
                let entry = state
                    .pages
                    .get_mut(&page)
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                entry.history.truncate(entry.index + 1);
                entry.history.push(Some(url.clone()));
                entry.index = entry.history.len() - 1;
                entry.url = Some(url.clone());
                entry.title = "Navigated".to_owned();
                state.navigations.push(url.clone());
                state.navigated_pages.push((page, url));
                Ok(())
            })
        }

        fn history(&self, page: PageKey, direction: HistoryDirection) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                let entry = state
                    .pages
                    .get_mut(&page)
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                match direction {
                    HistoryDirection::Back => {
                        entry.index = entry.index.saturating_sub(1);
                    }
                    HistoryDirection::Forward => {
                        if entry.index + 1 < entry.history.len() {
                            entry.index += 1;
                        }
                    }
                    HistoryDirection::Reload => {}
                }
                entry.url = entry.history.get(entry.index).cloned().flatten();
                Ok(())
            })
        }

        fn page_info(&self, page: PageKey) -> BackendFuture<'_, PageInfo> {
            Box::pin(async move {
                let state = lock(&self.state);
                let entry = state
                    .pages
                    .get(&page)
                    .filter(|entry| !entry.closed)
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                Ok(PageInfo {
                    url: entry
                        .url
                        .clone()
                        .filter(|url| allowed_document_url_with_policy(url, true)),
                    raw_url: entry.url.clone(),
                    title: entry.title.clone(),
                    can_go_back: entry.index > 0,
                    can_go_forward: entry.index + 1 < entry.history.len(),
                })
            })
        }

        fn snapshot(&self, page: PageKey) -> BackendFuture<'_, Vec<AxSnapshotNode>> {
            Box::pin(async move {
                let state = lock(&self.state);
                let entry = state
                    .pages
                    .get(&page)
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                Ok(entry.snapshot.clone())
            })
        }

        fn text(&self, page: PageKey) -> BackendFuture<'_, String> {
            Box::pin(async move {
                let state = lock(&self.state);
                let entry = state
                    .pages
                    .get(&page)
                    .ok_or_else(|| connector_error(ConnectorErrorCode::BrowserTabUnavailable))?;
                Ok(entry.text.clone())
            })
        }

        fn screenshot(&self, page: PageKey) -> BackendFuture<'_, Arc<[u8]>> {
            Box::pin(async move {
                self.maybe_block().await;
                let jpeg = {
                    let state = lock(&self.state);
                    if !state.pages.contains_key(&page) {
                        return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                    }
                    state.screenshot.clone()
                };
                Ok(jpeg)
            })
        }

        fn click(&self, page: PageKey, backend_node_id: i64) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                self.maybe_block().await;
                let mut state = lock(&self.state);
                state.clicks.push(backend_node_id);
                let popup = state.pages.get(&page).and_then(|entry| entry.popup.clone());
                if let Some(url) = popup {
                    let context = state
                        .pages
                        .get(&page)
                        .map(|entry| entry.context)
                        .ok_or_else(|| {
                            connector_error(ConnectorErrorCode::BrowserTabUnavailable)
                        })?;
                    Self::create_page(&mut state, context, Some(page), Some(url));
                }
                Ok(())
            })
        }

        fn hover(&self, page: PageKey, backend_node_id: i64) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.hovers.push(backend_node_id);
                Ok(())
            })
        }

        fn type_text(
            &self,
            page: PageKey,
            backend_node_id: i64,
            text: &str,
        ) -> BackendFuture<'_, ()> {
            let text = text.to_owned();
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.typed.push((backend_node_id, text));
                Ok(())
            })
        }

        fn press_key(&self, page: PageKey, chord: &KeyChord) -> BackendFuture<'_, ()> {
            let chord = chord.clone();
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.keys.push(KeyStroke {
                    event: KeyDispatch::Down,
                    key: chord.key,
                    modifiers: chord.modifiers,
                });
                Ok(())
            })
        }

        fn scroll(
            &self,
            page: PageKey,
            direction: WheelDirection,
            amount: f64,
        ) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                let (delta_x, delta_y) = match direction {
                    WheelDirection::Up => (0.0, -amount),
                    WheelDirection::Down => (0.0, amount),
                    WheelDirection::Left => (-amount, 0.0),
                    WheelDirection::Right => (amount, 0.0),
                };
                state.wheels.push(WheelSpec {
                    x: 640.0,
                    y: 400.0,
                    delta_x,
                    delta_y,
                    modifiers: Vec::new(),
                });
                Ok(())
            })
        }

        fn mouse(&self, page: PageKey, spec: &MouseSpec) -> BackendFuture<'_, ()> {
            let spec = spec.clone();
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.mouse.push(spec);
                Ok(())
            })
        }

        fn wheel(&self, page: PageKey, spec: &WheelSpec) -> BackendFuture<'_, ()> {
            let spec = spec.clone();
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.wheels.push(spec);
                Ok(())
            })
        }

        fn key(&self, page: PageKey, stroke: &KeyStroke) -> BackendFuture<'_, ()> {
            let stroke = stroke.clone();
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.keys.push(stroke);
                Ok(())
            })
        }

        fn insert_text(&self, page: PageKey, text: &str) -> BackendFuture<'_, ()> {
            let text = text.to_owned();
            Box::pin(async move {
                let mut state = lock(&self.state);
                if !state.pages.contains_key(&page) {
                    return Err(connector_error(ConnectorErrorCode::BrowserTabUnavailable));
                }
                state.inserts.push(text);
                Ok(())
            })
        }

        fn start_screencast(
            &self,
            page: PageKey,
            sink: mpsc::UnboundedSender<RawFrame>,
        ) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                state.started_streams += 1;
                state.frames.insert(page, sink);
                Ok(())
            })
        }

        fn stop_screencast(&self, page: PageKey) -> BackendFuture<'_, ()> {
            Box::pin(async move {
                let mut state = lock(&self.state);
                state.stopped_streams += 1;
                state.frames.remove(&page);
                Ok(())
            })
        }

        fn disconnect_events(&self) -> Option<mpsc::UnboundedReceiver<TaskId>> {
            lock(&self.disconnect_receiver).take()
        }
    }

    fn test_client() -> (BrowserClient, Arc<FakeBackend>) {
        let backend = Arc::new(FakeBackend::new());
        (BrowserClient::with_backend(backend.clone()), backend)
    }

    fn context(seconds: u64) -> RequestContext {
        RequestContext::new(
            Instant::now()
                .checked_add(Duration::from_secs(seconds))
                .expect("deadline"),
            CancellationToken::new(),
        )
    }

    async fn open(client: &BrowserClient, owner: &TaskId) -> BrowserState {
        client
            .execute(
                owner,
                BrowserRequest::new(BrowserAction::Open { url: None }),
                context(5),
            )
            .await
            .expect("open")
            .state()
            .clone()
    }

    fn session(client: &BrowserClient, state: &BrowserState) -> Arc<Session> {
        lock(&client.runtime.state)
            .sessions
            .get(state.session_id())
            .cloned()
            .expect("session")
    }

    fn input_target(state: &BrowserState) -> BrowserInputTarget {
        BrowserInputTarget::new(
            state.session_id().clone(),
            state.tab_id().expect("tab").clone(),
            state.input_generation(),
        )
    }

    fn node(index: usize, name: &str) -> AxSnapshotNode {
        AxSnapshotNode {
            depth: index % 3,
            role: "button".to_owned(),
            name: name.to_owned(),
            value: None,
            disabled: false,
            checked: None,
            backend_node_id: Some(index as i64 + 1),
        }
    }

    #[test]
    fn browser_ids_require_uuid_text() {
        let session = BrowserSessionId::new();
        assert_eq!(
            BrowserSessionId::parse(session.as_str()).expect("session"),
            session
        );
        let tab = BrowserTabId::new();
        assert_eq!(BrowserTabId::parse(tab.as_str()).expect("tab"), tab);
        assert!(BrowserSessionId::parse("not-a-uuid").is_err());
        assert!(BrowserTabId::parse("").is_err());
    }

    #[tokio::test]
    async fn open_creates_and_reuses_session() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let first = open(&client, &owner).await;
        let second = open(&client, &owner).await;
        assert_eq!(first.session_id(), second.session_id());
        assert_eq!(first.status(), BrowserStatus::Running);
        assert_eq!(lock(&backend.state).started, 1);
        assert_eq!(lock(&backend.state).contexts.len(), 1);
        client.shutdown().await.expect("shutdown");
        assert_eq!(lock(&backend.state).stopped, 1);
    }

    #[tokio::test]
    async fn cross_owner_access_is_invisible() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let other = TaskId::new();
        let state = open(&client, &owner).await;
        let error = client
            .execute(
                &other,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 })
                    .with_session(state.session_id().clone()),
                context(5),
            )
            .await
            .expect_err("cross owner execute");
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserSessionUnavailable);
        let error = client
            .input(
                &other,
                input_target(&state),
                BrowserInput::Text {
                    text: "hidden".to_owned(),
                },
                context(5),
            )
            .await
            .expect_err("cross owner input");
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserSessionUnavailable);
        assert!(client.subscribe(&other, state.session_id()).is_err());
        assert!(lock(&backend.state).inserts.is_empty());
        client.close_owner(&other).await.expect("close other");
        assert!(lock(&backend.state).disposed.is_empty());
        client.close_owner(&owner).await.expect("close owner");
        assert_eq!(lock(&backend.state).disposed.len(), 1);
    }

    #[tokio::test]
    async fn action_fields_are_validated_before_dispatch() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let session_id = state.session_id().clone();
        let invalid = vec![
            BrowserAction::Open {
                url: Some("file:///tmp/page".to_owned()),
            },
            BrowserAction::Navigate {
                url: "http://user:secret@127.0.0.1/".to_owned(),
            },
            BrowserAction::Navigate {
                url: "javascript:alert(1)".to_owned(),
            },
            BrowserAction::Navigate {
                url: "about:blank".to_owned(),
            },
            BrowserAction::Click {
                reference: "x".repeat(101),
            },
            BrowserAction::Type {
                reference: "r1".to_owned(),
                text: "a".repeat(20_001),
            },
            BrowserAction::PressKey {
                key: "Control+NotAKey".to_owned(),
            },
            BrowserAction::Scroll {
                direction: ScrollDirection::Down,
                amount: 0,
            },
            BrowserAction::Scroll {
                direction: ScrollDirection::Up,
                amount: 10_001,
            },
        ];
        for action in invalid {
            let error = client
                .execute(
                    &owner,
                    BrowserRequest::new(action).with_session(session_id.clone()),
                    context(5),
                )
                .await
                .expect_err("invalid action");
            assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
        }
        assert!(lock(&backend.state).navigations.is_empty());
        assert!(lock(&backend.state).clicks.is_empty());
        let invalid_inputs = vec![
            BrowserInput::Mouse {
                event: BrowserMouseEvent::Down,
                x: f64::NAN,
                y: 1.0,
                button: BrowserMouseButton::Left,
                click_count: 1,
                modifiers: Vec::new(),
            },
            BrowserInput::Click {
                x: 1.0,
                y: 1.0,
                button: BrowserMouseButton::Left,
                click_count: 3,
                modifiers: Vec::new(),
            },
            BrowserInput::Wheel {
                x: 1.0,
                y: 1.0,
                delta_x: 10_001.0,
                delta_y: 0.0,
                modifiers: Vec::new(),
            },
            BrowserInput::Key {
                event: BrowserKeyEvent::Down,
                key: "NotAKey".to_owned(),
                modifiers: Vec::new(),
            },
            BrowserInput::Text {
                text: String::new(),
            },
            BrowserInput::Navigate {
                url: "ftp://127.0.0.1/file".to_owned(),
            },
        ];
        for input in invalid_inputs {
            let error = client
                .input(&owner, input_target(&state), input, context(5))
                .await
                .expect_err("invalid input");
            assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
        }
        assert!(lock(&backend.state).mouse.is_empty());
        assert!(lock(&backend.state).keys.is_empty());
        assert!(lock(&backend.state).inserts.is_empty());
    }

    #[tokio::test]
    async fn tls_errors_fail_navigation() {
        assert!(!handler_config().ignore_https_errors);
        let error = map_navigation_error(CdpError::ChromeMessage(
            "net::ERR_CERT_AUTHORITY_INVALID".to_owned(),
        ));
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserNavigationFailed);
        let (client, backend) = test_client();
        let owner = TaskId::new();
        open(&client, &owner).await;
        backend.fail_navigation();
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Navigate {
                    url: "https://127.0.0.1/private".to_owned(),
                }),
                context(5),
            )
            .await
            .expect_err("certificate navigation");
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserNavigationFailed);
        assert!(error.external_message().is_none());
        client.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn snapshot_paginates_and_tracks_reference_generation() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        open(&client, &owner).await;
        backend.set_snapshot((0..130).map(|index| node(index, "action")).collect());
        let first = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("snapshot");
        let BrowserOutput::Snapshot { snapshot, page } = first.output() else {
            panic!("snapshot output");
        };
        assert_eq!(page.total(), 130);
        assert_eq!(page.offset(), 0);
        assert_eq!(page.next_offset(), Some(60));
        assert_eq!(snapshot.lines().count(), 60);
        let reference = snapshot
            .lines()
            .next()
            .and_then(|line| line.split_once(']'))
            .map(|(prefix, _)| prefix.trim_start_matches('[').to_owned())
            .expect("reference");
        let second = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 60 }),
                context(5),
            )
            .await
            .expect("snapshot continuation");
        let BrowserOutput::Snapshot { page, .. } = second.output() else {
            panic!("snapshot output");
        };
        assert_eq!(page.next_offset(), Some(120));
        let third = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 120 }),
                context(5),
            )
            .await
            .expect("snapshot tail");
        let BrowserOutput::Snapshot { page, .. } = third.output() else {
            panic!("snapshot output");
        };
        assert_eq!(page.next_offset(), None);
        client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Click {
                    reference: reference.clone(),
                }),
                context(5),
            )
            .await
            .expect("click");
        assert_eq!(lock(&backend.state).clicks, vec![1]);
        client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Navigate {
                    url: "http://127.0.0.1/next".to_owned(),
                }),
                context(5),
            )
            .await
            .expect("navigate");
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Click {
                    reference: reference.clone(),
                }),
                context(5),
            )
            .await
            .expect_err("stale reference");
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserReferenceStale);
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 60 }),
                context(5),
            )
            .await
            .expect_err("stale continuation");
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserReferenceStale);
        client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("fresh snapshot");
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 200 }),
                context(5),
            )
            .await
            .expect_err("out of range snapshot");
        assert_eq!(error.kind(), ConnectorError::invalid_request().kind());
    }

    #[tokio::test]
    async fn snapshot_name_and_value_are_limited() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        open(&client, &owner).await;
        backend.set_snapshot(vec![AxSnapshotNode {
            depth: 0,
            role: "textbox".to_owned(),
            name: "n".repeat(600),
            value: Some("v".repeat(600)),
            disabled: true,
            checked: Some("mixed".to_owned()),
            backend_node_id: Some(7),
        }]);
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("snapshot");
        let BrowserOutput::Snapshot { snapshot, .. } = result.output() else {
            panic!("snapshot output");
        };
        assert!(snapshot.contains(&"n".repeat(500)));
        assert!(!snapshot.contains(&"n".repeat(501)));
        assert!(snapshot.contains(&format!("value=\"{}\"", "v".repeat(500))));
        assert!(snapshot.contains("disabled"));
        assert!(snapshot.contains("checked=mixed"));
    }

    #[tokio::test]
    async fn read_paginates_utf16_without_splitting_surrogates() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        open(&client, &owner).await;
        let text = format!("{}😀{}", "a".repeat(11_999), "b".repeat(10));
        backend.set_text(&text);
        let first = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Read { offset: 0 }),
                context(5),
            )
            .await
            .expect("read");
        let BrowserOutput::Text { text, page } = first.output() else {
            panic!("text output");
        };
        assert_eq!(text.encode_utf16().count(), 11_999);
        assert_eq!(page.total(), 12_011);
        assert_eq!(page.next_offset(), Some(11_999));
        let second = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Read {
                    offset: page.next_offset().expect("next"),
                }),
                context(5),
            )
            .await
            .expect("read continuation");
        let BrowserOutput::Text { text, page } = second.output() else {
            panic!("text output");
        };
        assert!(text.starts_with('😀'));
        assert_eq!(page.next_offset(), None);
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Read { offset: 12_000 }),
                context(5),
            )
            .await
            .expect_err("split surrogate");
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Read { offset: 20_000 }),
                context(5),
            )
            .await
            .expect_err("out of range read");
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }

    #[tokio::test]
    async fn tabs_paginate_and_truncate_urls_and_titles() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        open(&client, &owner).await;
        for _ in 0..20 {
            client
                .execute(
                    &owner,
                    BrowserRequest::new(BrowserAction::NewTab { url: None }),
                    context(5),
                )
                .await
                .expect("new tab");
        }
        let key = backend.page_key();
        {
            let mut fake = lock(&backend.state);
            if let Some(page) = fake.pages.get_mut(&key) {
                page.url = Some(format!("http://127.0.0.1/{}", "u".repeat(3_000)));
                page.title = "t".repeat(400);
            }
        }
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Tabs { offset: 0 }),
                context(5),
            )
            .await
            .expect("tabs");
        let BrowserOutput::Tabs { tabs, page } = result.output() else {
            panic!("tabs output");
        };
        assert_eq!(page.total(), 21);
        assert_eq!(page.next_offset(), Some(20));
        assert_eq!(tabs.len(), 20);
        assert!(tabs[0].url().encode_utf16().count() <= 2_000);
        assert!(tabs[0].title().encode_utf16().count() <= 300);
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Tabs { offset: 20 }),
                context(5),
            )
            .await
            .expect("tabs tail");
        let BrowserOutput::Tabs { tabs, page } = result.output() else {
            panic!("tabs output");
        };
        assert_eq!(tabs.len(), 1);
        assert_eq!(page.next_offset(), None);
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Tabs { offset: 30 }),
                context(5),
            )
            .await
            .expect_err("tabs offset");
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }

    #[tokio::test]
    async fn release_is_accepted_when_queue_is_full_and_respects_generation() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        client
            .input(
                &owner,
                input_target(&state),
                BrowserInput::Key {
                    event: BrowserKeyEvent::Down,
                    key: "Control".to_owned(),
                    modifiers: Vec::new(),
                },
                context(5),
            )
            .await
            .expect("control down");
        let session = session(&client, &state);
        let (entered, release_gate) = backend.block_next();
        let block = tokio::spawn({
            let client = client.clone();
            let owner = owner.clone();
            async move {
                client
                    .execute(
                        &owner,
                        BrowserRequest::new(BrowserAction::Screenshot),
                        context(10),
                    )
                    .await
            }
        });
        entered.notified().await;
        let mut queued = Vec::new();
        for _ in 0..QUEUE_LIMIT {
            queued.push(tokio::spawn({
                let client = client.clone();
                let owner = owner.clone();
                async move {
                    client
                        .execute(
                            &owner,
                            BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                            context(10),
                        )
                        .await
                }
            }));
        }
        for _ in 0..200 {
            if session.waiting.load(Ordering::SeqCst) == QUEUE_LIMIT {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(session.waiting.load(Ordering::SeqCst), QUEUE_LIMIT);
        let target = input_target(&state);
        let mut release = tokio::spawn({
            let client = client.clone();
            let owner = owner.clone();
            async move {
                client
                    .input(&owner, target, BrowserInput::Release, context(10))
                    .await
            }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut release)
                .await
                .is_err()
        );
        release_gate.notify_one();
        block.await.expect("blocked action").expect("screenshot");
        for task in queued {
            task.await.expect("queued").expect("snapshot");
        }
        let released = release.await.expect("release task").expect("release");
        assert_eq!(released.input_generation(), state.input_generation() + 1);
        let keys = lock(&backend.state).keys.clone();
        assert!(
            keys.iter()
                .any(|stroke| { stroke.event == KeyDispatch::Up && stroke.key.key == "Control" })
        );
        let stale = client
            .input(
                &owner,
                input_target(&state),
                BrowserInput::Key {
                    event: BrowserKeyEvent::Down,
                    key: "Shift".to_owned(),
                    modifiers: Vec::new(),
                },
                context(5),
            )
            .await
            .expect_err("stale target");
        assert_eq!(stale.kind(), ConnectorErrorCode::BrowserInputStale);
    }

    #[tokio::test]
    async fn queued_cancel_keeps_session_running() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let (entered, release_gate) = backend.block_next();
        let first = tokio::spawn({
            let client = client.clone();
            let owner = owner.clone();
            async move {
                client
                    .execute(
                        &owner,
                        BrowserRequest::new(BrowserAction::Navigate {
                            url: "http://127.0.0.1/first".to_owned(),
                        }),
                        context(10),
                    )
                    .await
            }
        });
        entered.notified().await;
        let cancel = CancellationToken::new();
        let second_context = RequestContext::new(
            Instant::now()
                .checked_add(Duration::from_secs(10))
                .expect("deadline"),
            cancel.clone(),
        );
        let second = tokio::spawn({
            let client = client.clone();
            let owner = owner.clone();
            async move {
                client
                    .execute(
                        &owner,
                        BrowserRequest::new(BrowserAction::Navigate {
                            url: "http://127.0.0.1/second".to_owned(),
                        }),
                        second_context,
                    )
                    .await
            }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel.cancel();
        let error = second.await.expect("join").expect_err("queued cancel");
        assert_eq!(error.kind(), ConnectorErrorCode::Cancelled);
        release_gate.notify_one();
        first.await.expect("join").expect("first");
        let after = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("session still running");
        assert_eq!(after.state().status(), BrowserStatus::Running);
        assert_eq!(state.session_id(), after.state().session_id());
    }

    #[tokio::test]
    async fn dispatched_cancel_closes_session() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let (entered, release_gate) = backend.block_next();
        let cancel = CancellationToken::new();
        let request_context = RequestContext::new(
            Instant::now()
                .checked_add(Duration::from_secs(10))
                .expect("deadline"),
            cancel.clone(),
        );
        let task = tokio::spawn({
            let client = client.clone();
            let owner = owner.clone();
            async move {
                client
                    .execute(
                        &owner,
                        BrowserRequest::new(BrowserAction::Navigate {
                            url: "http://127.0.0.1/slow".to_owned(),
                        }),
                        request_context,
                    )
                    .await
            }
        });
        entered.notified().await;
        cancel.cancel();
        let error = task.await.expect("join").expect_err("cancel");
        assert_eq!(error.kind(), ConnectorErrorCode::Cancelled);
        release_gate.notify_one();
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect_err("session closed");
        assert_eq!(error.kind(), ConnectorErrorCode::BrowserSessionUnavailable);
        assert_eq!(lock(&backend.state).disposed.len(), 1);
        assert!(client.subscribe(&owner, state.session_id()).is_err());
    }

    #[tokio::test]
    async fn slow_subscriber_keeps_latest_frame_and_resize_bumps_generation() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let mut events = client
            .subscribe(&owner, state.session_id())
            .expect("subscribe");
        let initial = events.next().await.expect("state");
        assert!(matches!(initial, BrowserEvent::State(_)));
        let page = backend.page_key();
        backend.send_frame(
            page,
            RawFrame {
                jpeg: Arc::from(vec![1_u8, 2, 3]),
                width: 100,
                height: 100,
            },
        );
        backend.send_frame(
            page,
            RawFrame {
                jpeg: Arc::from(vec![4_u8; 8]),
                width: 200,
                height: 150,
            },
        );
        let mut frame = None;
        let mut state_after = None;
        for _ in 0..4 {
            match events.next().await.expect("event") {
                BrowserEvent::State(state) => state_after = Some(state),
                BrowserEvent::Frame(value) => frame = Some(value),
                other => panic!("unexpected event {other:?}"),
            }
            if frame.is_some() && state_after.is_some() {
                break;
            }
        }
        let frame = frame.expect("frame");
        assert_eq!(frame.width(), 200);
        assert_eq!(frame.height(), 150);
        assert_eq!(frame.jpeg().as_ref(), &[4_u8; 8]);
        let state_after = state_after.expect("state after resize");
        assert!(state_after.input_generation() > state.input_generation());
        backend.send_frame(
            page,
            RawFrame {
                jpeg: Arc::from(vec![9_u8; FRAME_MAX_BYTES + 1]),
                width: 10,
                height: 10,
            },
        );
        backend.send_frame(
            page,
            RawFrame {
                jpeg: Arc::from(vec![5_u8; 4]),
                width: 201,
                height: 151,
            },
        );
        let mut latest = None;
        for _ in 0..4 {
            match events.next().await {
                Some(BrowserEvent::Frame(frame)) => {
                    latest = Some(frame);
                    break;
                }
                Some(_) => continue,
                None => break,
            }
        }
        assert_eq!(latest.expect("latest frame").jpeg().as_ref(), &[5_u8; 4]);
    }

    #[tokio::test]
    async fn resubscribe_returns_state_and_latest_frame() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let mut events = client
            .subscribe(&owner, state.session_id())
            .expect("subscribe");
        assert!(matches!(
            events.next().await.expect("state"),
            BrowserEvent::State(_)
        ));
        let page = backend.page_key();
        backend.send_frame(
            page,
            RawFrame {
                jpeg: Arc::from(vec![7_u8; 16]),
                width: 320,
                height: 240,
            },
        );
        let frame = loop {
            match events.next().await.expect("event") {
                BrowserEvent::Frame(frame) => break frame,
                BrowserEvent::State(_) => continue,
                other => panic!("unexpected event {other:?}"),
            }
        };
        assert_eq!(frame.jpeg().as_ref(), &[7_u8; 16]);
        drop(events);
        for _ in 0..100 {
            if lock(&backend.state).stopped_streams > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(lock(&backend.state).stopped_streams > 0);
        let mut events = client
            .subscribe(&owner, state.session_id())
            .expect("resubscribe");
        assert!(matches!(
            events.next().await.expect("state"),
            BrowserEvent::State(_)
        ));
        let frame = loop {
            match events.next().await.expect("event") {
                BrowserEvent::Frame(frame) => break frame,
                BrowserEvent::State(_) => continue,
                other => panic!("unexpected event {other:?}"),
            }
        };
        assert_eq!(frame.width(), 320);
        assert_eq!(frame.input_generation(), state.input_generation());
    }

    #[tokio::test]
    async fn owner_exit_closes_only_its_context() {
        let (client, _backend) = test_client();
        let owner = TaskId::new();
        let other = TaskId::new();
        let first = open(&client, &owner).await;
        let second = open(&client, &other).await;
        client.close_owner(&owner).await.expect("close owner");
        assert!(client.subscribe(&owner, first.session_id()).is_err());
        let result = client
            .execute(
                &other,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("other owner");
        assert_eq!(result.state().session_id(), second.session_id());
        client.close_owner(&owner).await.expect("repeat close");
    }

    #[tokio::test]
    async fn owner_disconnect_closes_only_that_owner() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let other = TaskId::new();
        let first = open(&client, &owner).await;
        let second = open(&client, &other).await;
        backend.disconnect(&owner);
        let deadline = Instant::now()
            .checked_add(Duration::from_secs(5))
            .expect("deadline");
        loop {
            let closed = client.subscribe(&owner, first.session_id()).is_err();
            let released = lock(&backend.state).released.clone();
            if closed && released.contains(&owner) {
                break;
            }
            assert!(Instant::now() < deadline, "disconnect was not applied");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let result = client
            .execute(
                &other,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("other owner");
        assert_eq!(result.state().session_id(), second.session_id());
        assert!(!lock(&backend.state).released.contains(&other));
        client.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn terminal_events_are_kept_until_read() {
        let (client, _backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let mut events = client
            .subscribe(&owner, state.session_id())
            .expect("subscribe");
        let request = BrowserRequest::new(BrowserAction::CloseTab { tab_id: None });
        let result = client
            .execute(&owner, request, context(5))
            .await
            .expect("close last tab");
        assert_eq!(result.state().status(), BrowserStatus::Closed);
        let closed_state = match events.next().await.expect("closed state") {
            BrowserEvent::State(state) => state,
            other => panic!("unexpected event {other:?}"),
        };
        assert_eq!(closed_state.status(), BrowserStatus::Closed);
        assert!(matches!(
            events.next().await.expect("closed terminal"),
            BrowserEvent::Closed(_)
        ));
        assert!(events.next().await.is_none());
    }

    #[tokio::test]
    async fn popup_joins_context_and_activates() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        backend.set_snapshot(vec![node(0, "open popup")]);
        let snapshot = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("snapshot");
        let BrowserOutput::Snapshot { snapshot, .. } = snapshot.output() else {
            panic!("snapshot output");
        };
        let reference = snapshot
            .split_once(']')
            .map(|(prefix, _)| prefix.trim_start_matches('[').to_owned())
            .expect("reference");
        backend.set_popup("http://127.0.0.1/popup");
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Click { reference }),
                context(5),
            )
            .await
            .expect("click popup");
        assert_ne!(result.state().tab_id(), state.tab_id());
        let tabs = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Tabs { offset: 0 }),
                context(5),
            )
            .await
            .expect("tabs");
        let BrowserOutput::Tabs { tabs, .. } = tabs.output() else {
            panic!("tabs output");
        };
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.iter().filter(|tab| tab.active()).count(), 1);
    }

    #[tokio::test]
    async fn subscriptions_are_independent() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let mut first = client
            .subscribe(&owner, state.session_id())
            .expect("first subscription");
        let mut second = client
            .subscribe(&owner, state.session_id())
            .expect("second subscription");
        assert!(matches!(
            first.next().await.expect("first state"),
            BrowserEvent::State(_)
        ));
        assert!(matches!(
            second.next().await.expect("second state"),
            BrowserEvent::State(_)
        ));
        drop(first);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(lock(&backend.state).stopped_streams, 0);
        let page = backend.page_key();
        backend.send_frame(
            page,
            RawFrame {
                jpeg: Arc::from(vec![3_u8; 8]),
                width: 640,
                height: 480,
            },
        );
        let frame = loop {
            match second.next().await.expect("event") {
                BrowserEvent::Frame(frame) => break frame,
                BrowserEvent::State(_) => continue,
                other => panic!("unexpected event {other:?}"),
            }
        };
        assert_eq!(frame.width(), 640);
        drop(second);
        for _ in 0..100 {
            if lock(&backend.state).stopped_streams > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(lock(&backend.state).stopped_streams > 0);
    }

    #[tokio::test]
    async fn blank_popup_stays_open_and_can_navigate() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let state = open(&client, &owner).await;
        let initial_page = backend.page_key();
        backend.set_snapshot(vec![node(0, "open popup")]);
        let snapshot = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("snapshot");
        let BrowserOutput::Snapshot { snapshot, .. } = snapshot.output() else {
            panic!("snapshot output");
        };
        let reference = snapshot
            .split_once(']')
            .map(|(prefix, _)| prefix.trim_start().trim_start_matches('[').to_owned())
            .expect("reference");
        backend.set_popup("about:blank");
        let clicked = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Click { reference }),
                context(5),
            )
            .await
            .expect("click popup");
        assert_ne!(clicked.state().tab_id(), state.tab_id());
        let popup_page = {
            let fake = lock(&backend.state);
            fake.pages
                .iter()
                .find(|(key, page)| {
                    **key != initial_page && page.url.as_deref() == Some("about:blank")
                })
                .map(|(key, _)| *key)
                .expect("popup page")
        };
        let tabs = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Tabs { offset: 0 }),
                context(5),
            )
            .await
            .expect("tabs");
        let BrowserOutput::Tabs { tabs, .. } = tabs.output() else {
            panic!("tabs output");
        };
        assert_eq!(tabs.len(), 2);
        let url = "http://127.0.0.1/popup".to_owned();
        let navigated = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Navigate { url: url.clone() }),
                context(5),
            )
            .await
            .expect("navigate popup");
        assert_eq!(navigated.state().url(), Some(url.as_str()));
        assert_eq!(
            lock(&backend.state).navigated_pages.last(),
            Some(&(popup_page, url))
        );
    }

    #[tokio::test]
    async fn screenshot_returns_bounded_attachment() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        open(&client, &owner).await;
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Screenshot),
                context(5),
            )
            .await
            .expect("screenshot");
        let BrowserOutput::Screenshot { jpeg } = result.output() else {
            panic!("screenshot output");
        };
        assert_eq!(jpeg.as_ref(), lock(&backend.state).screenshot.as_ref());
    }

    #[tokio::test]
    async fn per_owner_isolation_and_process_limit_enforced_with_fake_backend() {
        let (client, backend) = test_client();
        backend.set_owner_limit(MAX_BROWSER_PROCESSES);
        let mut owners = Vec::new();
        let mut states = Vec::new();
        for _ in 0..MAX_BROWSER_PROCESSES {
            let owner = TaskId::new();
            let state = open(&client, &owner).await;
            owners.push(owner);
            states.push(state);
        }
        let extra = TaskId::new();
        let busy = client
            .execute(
                &extra,
                BrowserRequest::new(BrowserAction::Open {
                    url: Some("http://127.0.0.1/".to_owned()),
                }),
                context(5),
            )
            .await
            .expect_err("limit should reject extra owner");
        assert_eq!(busy.kind(), ConnectorErrorCode::BrowserBusy);

        backend.disconnect(&owners[0]);
        for _ in 0..100 {
            if client
                .subscribe(&owners[0], states[0].session_id())
                .is_err()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            client
                .subscribe(&owners[0], states[0].session_id())
                .is_err()
        );
        for (owner, state) in owners[1..].iter().zip(&states[1..]) {
            let snapshot = client
                .execute(
                    owner,
                    BrowserRequest::new(BrowserAction::Snapshot { offset: 0 })
                        .with_session(state.session_id().clone()),
                    context(5),
                )
                .await
                .expect("other owners remain isolated and running");
            assert_eq!(snapshot.state().session_id(), state.session_id());
        }

        let recovered = open(&client, &extra).await;
        assert_eq!(recovered.status(), BrowserStatus::Running);
        client.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn popup_target_creation_installs_policy_and_blocks_forbidden_navigation() {
        let (client, backend) = test_client();
        let owner = TaskId::new();
        let initial = open(&client, &owner).await;
        let initial_page = backend.page_key();
        backend.set_snapshot(vec![node(0, "open popup")]);
        let snapshot = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset: 0 }),
                context(5),
            )
            .await
            .expect("snapshot");
        let BrowserOutput::Snapshot { snapshot, .. } = snapshot.output() else {
            panic!("snapshot output");
        };
        let reference = snapshot
            .split_once(']')
            .map(|(prefix, _)| prefix.trim_start().trim_start_matches('[').to_owned())
            .expect("reference");
        backend.set_popup("http://127.0.0.1/popup");
        let clicked = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Click { reference }),
                context(5),
            )
            .await
            .expect("click popup");
        assert_ne!(clicked.state().tab_id(), initial.tab_id());
        let popup_page = {
            let fake = lock(&backend.state);
            fake.pages
                .keys()
                .copied()
                .find(|key| *key != initial_page)
                .expect("popup page")
        };
        assert!(
            backend.policy_installed(popup_page),
            "policy must be installed on popup target creation"
        );
        let forbidden = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Navigate {
                    url: "http://user:secret@127.0.0.1/forbidden".to_owned(),
                }),
                context(5),
            )
            .await
            .expect_err("forbidden navigation on popup must fail");
        assert_eq!(forbidden.kind(), ConnectorErrorCode::InvalidRequest);
        client.shutdown().await.expect("shutdown");
    }

    #[test]
    fn browser_url_policy_blocks_loopback_private_and_metadata_hosts_by_default() {
        for blocked in [
            "http://127.0.0.1/",
            "http://127.0.0.1:8080/admin",
            "http://[::1]/",
            "http://localhost/",
            "http://api.localhost/",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.1/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://100.64.0.1/",
        ] {
            assert!(
                !allowed_document_url_with_policy(blocked, false),
                "{blocked}"
            );
            let error = validate_web_url(blocked, false).unwrap_err();
            assert_eq!(
                error.kind(),
                ConnectorErrorCode::PermissionDenied,
                "{blocked}"
            );
        }
        assert!(allowed_document_url_with_policy(
            "https://example.com/",
            false
        ));
        assert!(allowed_document_url_with_policy(
            "http://127.0.0.1:8080/",
            true
        ));
        assert!(allowed_document_url_with_policy(
            "http://localhost:8080/",
            true
        ));
        assert!(!allowed_document_url_with_policy(
            "http://169.254.169.254/",
            true
        ));
        assert!(!allowed_document_url_with_policy("http://10.0.0.1/", true));
    }

    #[tokio::test]
    async fn egress_proxy_rejects_loopback_when_disabled() {
        let target = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = target.local_addr().expect("addr").port();
        let proxy = BrowserEgressProxy::start(false).await.expect("proxy");

        let mut client = TcpStream::connect(proxy.address).await.expect("connect");
        let request =
            format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        client.write_all(request.as_bytes()).await.expect("write");
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.expect("read");
        assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 403 Forbidden"));

        let mut client = TcpStream::connect(proxy.address)
            .await
            .expect("connect http");
        let request = format!(
            "GET http://127.0.0.1:{port}/secret HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        );
        client.write_all(request.as_bytes()).await.expect("write");
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.expect("read");
        assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 403 Forbidden"));

        proxy.stop().await;
    }

    #[tokio::test]
    async fn default_policy_blocks_loopback_navigation_through_client() {
        let backend = Arc::new(FakeBackend::new());
        let client = BrowserClient::with_backend_policy(backend, false);
        let owner = TaskId::new();
        let error = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Open {
                    url: Some("http://127.0.0.1:8080/".to_owned()),
                }),
                context(5),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
        client.shutdown().await.expect("shutdown");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_unresponsive_address_leaves_time_for_the_next_one() {
        let socket = tokio::net::TcpSocket::new_v4().expect("socket");
        socket
            .bind("127.0.0.1:0".parse().expect("address"))
            .expect("bind");
        let full = socket.listen(1).expect("listen");
        let unresponsive = full.local_addr().expect("address");
        let mut queued = Vec::new();
        while let Ok(stream) =
            tokio::time::timeout(Duration::from_millis(200), TcpStream::connect(unresponsive)).await
        {
            queued.push(stream.expect("queued connection"));
            assert!(queued.len() < 16, "the backlog never filled");
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let reachable = listener.local_addr().expect("address");
        let stream = connect_before_deadline(
            &[unresponsive, reachable],
            Instant::now() + Duration::from_secs(2),
        )
        .await
        .expect("connect to the reachable address");
        assert_eq!(stream.peer_addr().expect("peer"), reachable);
    }
}
