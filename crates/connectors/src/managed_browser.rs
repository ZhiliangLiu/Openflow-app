use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::DirBuilder;
use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chromiumoxide::Browser;
use chromiumoxide::cdp::browser_protocol::browser::{
    DownloadProgressState, EventDownloadProgress, EventDownloadWillBegin,
    SetDownloadBehaviorBehavior, SetDownloadBehaviorParams,
};
use chromiumoxide::cdp::browser_protocol::dom::{
    DescribeNodeParams, EnableParams as DomEnableParams, FocusParams, GetBoxModelParams,
    GetDocumentParams, QuerySelectorParams, ScrollIntoViewIfNeededParams, SetFileInputFilesParams,
};
use chromiumoxide::cdp::browser_protocol::input::{
    DispatchKeyEventParams, DispatchKeyEventType, DispatchMouseEventParams, DispatchMouseEventType,
    InsertTextParams as InputInsertTextParams, MouseButton,
};
use chromiumoxide::cdp::browser_protocol::page::{
    EnableParams as PageEnableParams, EventFileChooserOpened, FrameTree, GetFrameTreeParams,
    SetInterceptFileChooserDialogParams,
};
use chromiumoxide::cdp::browser_protocol::target::{CreateTargetParams, TargetId};
use chromiumoxide::page::Page;
use futures::StreamExt;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::sync::{Mutex as AsyncMutex, broadcast};
use types::CancellationToken;
use url::Url;
use uuid::Uuid;

use crate::browser::{
    candidate_executables, devtools_websocket, free_port_file_path, handler_config,
    is_executable_file,
};
use crate::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};

pub const DEFAULT_MANAGED_DOWNLOAD_FILE_LIMIT: u64 = 512 * 1024 * 1024;
pub const DEFAULT_MANAGED_STAGING_QUOTA: u64 = 2 * 1024 * 1024 * 1024;
const MAX_SELECTOR_LENGTH: usize = 256;
const MAX_URL_LENGTH: usize = 64 * 1024;
const MAX_FILL_TEXT_LENGTH: usize = 64 * 1024;
const MAX_ATTACH_FILES: usize = 16;
const MAX_TABS_PER_SESSION: usize = 16;
const LAUNCH_POLL_INTERVAL: Duration = Duration::from_millis(50);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(15);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);
const FILE_CHOOSER_TIMEOUT: Duration = Duration::from_secs(5);
const PROXY_HEADER_LIMIT: usize = 16 * 1024;
const PROXY_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HASH_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedOriginClass {
    Control,
    External,
    SignIn,
    Denied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedPageState {
    Ready,
    SignIn,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ManagedTabId(String);

impl ManagedTabId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ManagedCaptureId(String);

impl ManagedCaptureId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn generate() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ManagedDownloadId(String);

impl ManagedDownloadId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn generate() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagedBrowserOriginPolicy {
    control_origins: BTreeSet<String>,
    external_origins: BTreeSet<String>,
    signin_origins: BTreeSet<String>,
    allow_loopback_for_testing: bool,
}

impl ManagedBrowserOriginPolicy {
    pub fn new(
        control_origins: impl IntoIterator<Item = String>,
        external_origins: impl IntoIterator<Item = String>,
        signin_origins: impl IntoIterator<Item = String>,
    ) -> Result<Self, ConnectorError> {
        Self::with_loopback(control_origins, external_origins, signin_origins, false)
    }

    pub fn with_loopback(
        control_origins: impl IntoIterator<Item = String>,
        external_origins: impl IntoIterator<Item = String>,
        signin_origins: impl IntoIterator<Item = String>,
        allow_loopback_for_testing: bool,
    ) -> Result<Self, ConnectorError> {
        let mut control = BTreeSet::new();
        for origin in control_origins {
            control.insert(canonical_origin_definition(
                &origin,
                allow_loopback_for_testing,
            )?);
        }
        let mut external = BTreeSet::new();
        for origin in external_origins {
            external.insert(canonical_origin_definition(
                &origin,
                allow_loopback_for_testing,
            )?);
        }
        let mut signin = BTreeSet::new();
        for origin in signin_origins {
            signin.insert(canonical_origin_definition(
                &origin,
                allow_loopback_for_testing,
            )?);
        }
        Ok(Self {
            control_origins: control,
            external_origins: external,
            signin_origins: signin,
            allow_loopback_for_testing,
        })
    }

    pub fn control_origins(&self) -> &BTreeSet<String> {
        &self.control_origins
    }

    pub fn external_origins(&self) -> &BTreeSet<String> {
        &self.external_origins
    }

    pub fn signin_origins(&self) -> &BTreeSet<String> {
        &self.signin_origins
    }

    pub fn allow_loopback_for_testing(&self) -> bool {
        self.allow_loopback_for_testing
    }

    pub fn classify_url(&self, raw_url: &str) -> ManagedOriginClass {
        let Ok(origin) = canonical_origin(raw_url, self.allow_loopback_for_testing) else {
            return ManagedOriginClass::Denied;
        };
        if self.control_origins.contains(&origin) {
            return ManagedOriginClass::Control;
        }
        if self.signin_origins.contains(&origin) {
            return ManagedOriginClass::SignIn;
        }
        if self.external_origins.contains(&origin) {
            return ManagedOriginClass::External;
        }
        ManagedOriginClass::Denied
    }

    pub fn allows_egress_host_port(&self, host: &str, port: u16) -> bool {
        let normalized_host = host.trim().to_ascii_lowercase();
        let candidates = [
            format_origin("https", &normalized_host, port),
            format_origin("http", &normalized_host, port),
        ];
        for candidate in candidates {
            if candidate.starts_with("http://") && !self.allow_loopback_for_testing {
                continue;
            }
            if self.control_origins.contains(&candidate)
                || self.external_origins.contains(&candidate)
                || self.signin_origins.contains(&candidate)
            {
                return true;
            }
        }
        false
    }

    pub fn allows_plain_http_url(&self, raw_url: &str) -> bool {
        if !self.allow_loopback_for_testing {
            return false;
        }
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return false;
        };
        if parsed.scheme() != "http" || !parsed.username().is_empty() || parsed.password().is_some()
        {
            return false;
        }
        !matches!(self.classify_url(raw_url), ManagedOriginClass::Denied)
    }

    pub fn allows_download_url(&self, raw_url: &str) -> bool {
        match self.classify_url(raw_url) {
            ManagedOriginClass::Control | ManagedOriginClass::External => true,
            ManagedOriginClass::SignIn | ManagedOriginClass::Denied => false,
        }
    }
}

pub fn canonical_origin(
    raw: &str,
    allow_loopback_for_testing: bool,
) -> Result<String, ConnectorError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL_LENGTH {
        return Err(ConnectorError::invalid_request());
    }
    let parsed = Url::parse(trimmed).map_err(|_| ConnectorError::invalid_request())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ConnectorError::invalid_request());
    }
    let scheme = parsed.scheme();
    let host = parsed
        .host_str()
        .ok_or_else(ConnectorError::invalid_request)?
        .to_ascii_lowercase();
    if host.contains('*') {
        return Err(ConnectorError::invalid_request());
    }
    let is_loopback =
        host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1";
    let port = match scheme {
        "https" => parsed.port().unwrap_or(443),
        "http" if allow_loopback_for_testing && is_loopback => parsed.port().unwrap_or(80),
        _ => return Err(ConnectorError::invalid_request()),
    };
    Ok(format_origin(scheme, &host, port))
}

fn canonical_origin_definition(
    raw: &str,
    allow_loopback_for_testing: bool,
) -> Result<String, ConnectorError> {
    if raw.trim().len() > MAX_URL_LENGTH {
        return Err(ConnectorError::invalid_request());
    }
    let parsed = Url::parse(raw.trim()).map_err(|_| ConnectorError::invalid_request())?;
    if parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ConnectorError::invalid_request());
    }
    canonical_origin(raw, allow_loopback_for_testing)
}

fn format_origin(scheme: &str, host: &str, port: u16) -> String {
    let default_port = (scheme == "https" && port == 443) || (scheme == "http" && port == 80);
    if default_port {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{port}")
    }
}

pub fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => is_public_ipv4(ip),
        IpAddr::V6(ip) => is_public_ipv6(ip),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || octets[0] == 0
        || (octets[0] == 100 && (octets[1] & 0b1100_0000) == 64)
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
        || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
        || octets[0] >= 240)
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    if let Some(compatible) = ip.to_ipv4() {
        return is_public_ipv4(compatible);
    }
    let segments = ip.segments();
    if (segments[0] & 0xe000) != 0x2000 {
        return false;
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || segments[0] == 0x2002
        || (segments[0] == 0x2001 && segments[1] <= 0x01ff)
        || (segments[0] == 0x2001 && segments[1] == 0x0db8)
        || (segments[0] == 0x3fff && (segments[1] & 0xf000) == 0)
        || (segments[0] == 0x0064 && segments[1] == 0xff9b))
}

pub fn validate_css_selector(selector: &str) -> Result<&str, ConnectorError> {
    let trimmed = selector.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SELECTOR_LENGTH {
        return Err(ConnectorError::invalid_request());
    }
    if trimmed
        .chars()
        .any(|character| character.is_control() || matches!(character, '{' | '}' | ';' | '@' | '<'))
    {
        return Err(ConnectorError::invalid_request());
    }
    Ok(trimmed)
}

#[derive(Clone, Debug)]
pub struct ManagedBrowserConfig {
    profile_dir: PathBuf,
    staging_downloads_dir: PathBuf,
    staging_uploads_dir: PathBuf,
    origin_policy: ManagedBrowserOriginPolicy,
    max_download_file_bytes: u64,
    max_staging_bytes: u64,
    executable_override: Option<PathBuf>,
}

impl ManagedBrowserConfig {
    pub fn new(
        profile_dir: PathBuf,
        staging_downloads_dir: PathBuf,
        staging_uploads_dir: PathBuf,
        origin_policy: ManagedBrowserOriginPolicy,
    ) -> Self {
        Self {
            profile_dir,
            staging_downloads_dir,
            staging_uploads_dir,
            origin_policy,
            max_download_file_bytes: DEFAULT_MANAGED_DOWNLOAD_FILE_LIMIT,
            max_staging_bytes: DEFAULT_MANAGED_STAGING_QUOTA,
            executable_override: None,
        }
    }

    pub fn with_max_download_file_bytes(mut self, bytes: u64) -> Self {
        self.max_download_file_bytes = bytes.min(DEFAULT_MANAGED_DOWNLOAD_FILE_LIMIT);
        self
    }

    pub fn with_max_staging_bytes(mut self, bytes: u64) -> Self {
        self.max_staging_bytes = bytes;
        self
    }

    pub fn with_executable_override(mut self, executable: Option<PathBuf>) -> Self {
        self.executable_override = executable;
        self
    }

    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }

    pub fn staging_downloads_dir(&self) -> &Path {
        &self.staging_downloads_dir
    }

    pub fn staging_uploads_dir(&self) -> &Path {
        &self.staging_uploads_dir
    }

    pub fn origin_policy(&self) -> &ManagedBrowserOriginPolicy {
        &self.origin_policy
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedDownloadRecord {
    download_id: ManagedDownloadId,
    guid: String,
    capture_id: ManagedCaptureId,
    tab_id: ManagedTabId,
    frame_id: String,
    document_generation: u64,
    origin: String,
    staged_path: PathBuf,
    size_bytes: u64,
    sha256_hex: String,
    mime_type: String,
    ambiguous: bool,
}

impl ManagedDownloadRecord {
    #[expect(
        clippy::too_many_arguments,
        reason = "the record mirrors one completed download event"
    )]
    pub fn new(
        download_id: ManagedDownloadId,
        guid: String,
        capture_id: ManagedCaptureId,
        tab_id: ManagedTabId,
        frame_id: String,
        document_generation: u64,
        origin: String,
        staged_path: PathBuf,
        size_bytes: u64,
        sha256_hex: String,
        mime_type: String,
        ambiguous: bool,
    ) -> Self {
        Self {
            download_id,
            guid,
            capture_id,
            tab_id,
            frame_id,
            document_generation,
            origin,
            staged_path,
            size_bytes,
            sha256_hex,
            mime_type,
            ambiguous,
        }
    }

    pub fn download_id(&self) -> &ManagedDownloadId {
        &self.download_id
    }

    pub fn guid(&self) -> &str {
        &self.guid
    }

    pub fn capture_id(&self) -> &ManagedCaptureId {
        &self.capture_id
    }

    pub fn tab_id(&self) -> &ManagedTabId {
        &self.tab_id
    }

    pub fn frame_id(&self) -> &str {
        &self.frame_id
    }

    pub fn document_generation(&self) -> u64 {
        self.document_generation
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn staged_path(&self) -> &Path {
        &self.staged_path
    }

    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn sha256_hex(&self) -> &str {
        &self.sha256_hex
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    pub fn ambiguous(&self) -> bool {
        self.ambiguous
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "download events are delivered one at a time over a broadcast channel"
)]
pub enum ManagedBrowserEvent {
    DownloadCompleted(ManagedDownloadRecord),
    BrowserClosed,
}

#[derive(Clone, Debug)]
struct ActiveCapture {
    capture_id: ManagedCaptureId,
    tab_id: ManagedTabId,
    main_frame_id: String,
    frame_ids: BTreeSet<String>,
    document_generation: u64,
    ambiguous: bool,
}

#[derive(Clone, Debug)]
struct PendingDownloadBegin {
    guid: String,
    capture_id: ManagedCaptureId,
    tab_id: ManagedTabId,
    frame_id: String,
    document_generation: u64,
    origin: String,
    ambiguous: bool,
}

#[derive(Default)]
pub struct DownloadAttributionTracker {
    active_capture: Option<ActiveCapture>,
    prior_uncompleted_tabs: BTreeSet<String>,
    begun: HashMap<String, PendingDownloadBegin>,
    completed_guids: HashMap<String, ManagedDownloadRecord>,
}

impl DownloadAttributionTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn arm_capture(
        &mut self,
        tab_id: ManagedTabId,
        main_frame_id: String,
        frame_ids: BTreeSet<String>,
        document_generation: u64,
    ) -> ManagedCaptureId {
        if let Some(previous) = self.active_capture.take() {
            self.prior_uncompleted_tabs
                .insert(previous.tab_id.as_str().to_owned());
        }
        let ambiguous = self.prior_uncompleted_tabs.contains(tab_id.as_str());
        let capture_id = ManagedCaptureId::generate();
        self.active_capture = Some(ActiveCapture {
            capture_id: capture_id.clone(),
            tab_id,
            main_frame_id,
            frame_ids,
            document_generation,
            ambiguous,
        });
        capture_id
    }

    pub fn disarm_capture(&mut self, capture_id: &ManagedCaptureId) {
        if self
            .active_capture
            .as_ref()
            .is_some_and(|active| &active.capture_id == capture_id)
        {
            self.active_capture = None;
        }
        self.begun
            .retain(|_, pending| &pending.capture_id != capture_id);
    }

    pub fn invalidate_all(&mut self) {
        self.active_capture = None;
        self.begun.clear();
    }

    pub fn invalidate_tab(&mut self, tab_id: &ManagedTabId) {
        if self
            .active_capture
            .as_ref()
            .is_some_and(|active| &active.tab_id == tab_id)
        {
            self.active_capture = None;
        }
        self.begun.retain(|_, pending| &pending.tab_id != tab_id);
    }

    pub fn on_download_will_begin(
        &mut self,
        guid: String,
        frame_id: String,
        url: &str,
        policy: &ManagedBrowserOriginPolicy,
    ) -> bool {
        if guid.is_empty() || !is_safe_guid(&guid) {
            return false;
        }
        if !policy.allows_download_url(url) {
            return false;
        }
        let Ok(origin) = canonical_origin(url, policy.allow_loopback_for_testing()) else {
            return false;
        };
        let Some(active) = self.active_capture.clone() else {
            return false;
        };
        if !active.frame_ids.is_empty() && !active.frame_ids.contains(&frame_id) {
            return false;
        }
        let ambiguous = active.ambiguous || active.main_frame_id != frame_id;
        self.begun.insert(
            guid.clone(),
            PendingDownloadBegin {
                guid,
                capture_id: active.capture_id,
                tab_id: active.tab_id,
                frame_id,
                document_generation: active.document_generation,
                origin,
                ambiguous,
            },
        );
        true
    }

    pub fn on_download_completed(
        &mut self,
        guid: &str,
        staging_dir: &Path,
        max_file_bytes: u64,
        max_staging_bytes: u64,
    ) -> Result<Option<ManagedDownloadRecord>, ConnectorError> {
        if !is_safe_guid(guid) {
            return Err(ConnectorError::invalid_request());
        }
        if let Some(existing) = self.completed_guids.get(guid) {
            return Ok(Some(existing.clone()));
        }
        let Some(begin) = self.begun.remove(guid) else {
            discard_staged_file(staging_dir, guid);
            return Ok(None);
        };
        let other_staged_bytes = match staged_directory_bytes(staging_dir, guid) {
            Ok(bytes) => bytes,
            Err(error) => {
                discard_staged_file(staging_dir, guid);
                return Err(error);
            }
        };
        let verified = match verify_staged_download_file(
            staging_dir,
            guid,
            max_file_bytes,
            max_staging_bytes.saturating_sub(other_staged_bytes),
        ) {
            Ok(verified) => verified,
            Err(error) => {
                discard_staged_file(staging_dir, guid);
                return Err(error);
            }
        };
        Ok(Some(self.finish_completed(guid, begin, verified)))
    }

    fn take_completed_begin(
        &mut self,
        guid: &str,
    ) -> Result<DownloadCompletionClaim, ConnectorError> {
        if !is_safe_guid(guid) {
            return Err(ConnectorError::invalid_request());
        }
        if let Some(existing) = self.completed_guids.get(guid) {
            return Ok(DownloadCompletionClaim::Existing(existing.clone()));
        }
        let Some(begin) = self.begun.remove(guid) else {
            return Ok(DownloadCompletionClaim::Unattributed);
        };
        Ok(DownloadCompletionClaim::Pending { begin })
    }

    fn finish_completed(
        &mut self,
        guid: &str,
        begin: PendingDownloadBegin,
        verified: VerifiedStagedFile,
    ) -> ManagedDownloadRecord {
        let still_active = self
            .active_capture
            .as_ref()
            .is_some_and(|active| active.capture_id == begin.capture_id);
        let ambiguous = begin.ambiguous || !still_active;
        self.prior_uncompleted_tabs.remove(begin.tab_id.as_str());
        if still_active {
            self.active_capture = None;
        }
        let record = ManagedDownloadRecord::new(
            ManagedDownloadId::generate(),
            begin.guid,
            begin.capture_id,
            begin.tab_id,
            begin.frame_id,
            begin.document_generation,
            begin.origin,
            verified.path,
            verified.size_bytes,
            verified.sha256_hex,
            verified.mime_type,
            ambiguous,
        );
        self.completed_guids.insert(guid.to_owned(), record.clone());
        record
    }

    pub fn on_download_cancelled(&mut self, guid: &str, staging_dir: &Path) {
        self.begun.remove(guid);
        discard_staged_file(staging_dir, guid);
    }

    fn take_cancelled_download_path(&mut self, guid: &str, staging_dir: &Path) -> Option<PathBuf> {
        self.begun.remove(guid);
        is_safe_guid(guid).then(|| staging_dir.join(guid))
    }
}

enum DownloadCompletionClaim {
    Existing(ManagedDownloadRecord),
    Unattributed,
    Pending { begin: PendingDownloadBegin },
}

struct VerifiedStagedFile {
    path: PathBuf,
    size_bytes: u64,
    sha256_hex: String,
    mime_type: String,
}

fn is_safe_guid(guid: &str) -> bool {
    !guid.is_empty()
        && guid.len() <= 128
        && guid
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn discard_staged_file(staging_dir: &Path, guid: &str) {
    if !is_safe_guid(guid) {
        return;
    }
    remove_staging_path(&staging_dir.join(guid));
}

fn remove_staging_path(path: &Path) {
    if std::fs::remove_file(path).is_err() {
        logging::debug!("connectors.failed_to_discard_an_unattributed_browser_download");
    }
}

fn staged_directory_bytes(staging_dir: &Path, excluded_guid: &str) -> Result<u64, ConnectorError> {
    let entries = std::fs::read_dir(staging_dir)
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserSessionUnavailable))?;
    let mut total = 0_u64;
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        if entry.file_name().to_string_lossy() == excluded_guid {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_file() {
            total = total.saturating_add(metadata.len());
        }
    }
    Ok(total)
}

fn verify_staged_download_file(
    staging_dir: &Path,
    guid: &str,
    max_file_bytes: u64,
    remaining_quota: u64,
) -> Result<VerifiedStagedFile, ConnectorError> {
    if !is_safe_guid(guid) {
        return Err(ConnectorError::invalid_request());
    }
    let path = staging_dir.join(guid);
    let symlink_meta = std::fs::symlink_metadata(&path)
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserSessionUnavailable))?;
    if symlink_meta.file_type().is_symlink() || !symlink_meta.file_type().is_file() {
        return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
    }
    let effective_limit = max_file_bytes.min(remaining_quota);
    if symlink_meta.len() > effective_limit {
        return Err(ConnectorError::new(ConnectorErrorCode::TooLarge));
    }
    let mut file = std::fs::File::open(&path)
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserSessionUnavailable))?;
    let mut hasher = Sha256::new();
    let mut header = Vec::with_capacity(64);
    let mut buffer = [0_u8; HASH_CHUNK_BYTES];
    let mut total = 0_u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserSessionUnavailable))?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > effective_limit {
            return Err(ConnectorError::new(ConnectorErrorCode::TooLarge));
        }
        if header.len() < 64 {
            let take = (64 - header.len()).min(read);
            header.extend_from_slice(&buffer[..take]);
        }
        hasher.update(&buffer[..read]);
    }
    let mime_type = sniff_media_mime(&header)
        .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::FetchUnsupportedMediaType))?;
    let digest = hex::encode(hasher.finalize());
    Ok(VerifiedStagedFile {
        path,
        size_bytes: total,
        sha256_hex: digest,
        mime_type: mime_type.to_owned(),
    })
}

pub fn sniff_media_mime(header: &[u8]) -> Option<&'static str> {
    if header.len() >= 8 && header[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return Some("image/png");
    }
    if header.len() >= 3 && header[..3] == [0xff, 0xd8, 0xff] {
        return Some("image/jpeg");
    }
    if header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    if header.len() >= 6 && (&header[..6] == b"GIF87a" || &header[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if header.len() >= 12 && &header[4..8] == b"ftyp" {
        match &header[8..12] {
            b"avif" | b"avis" => return Some("image/avif"),
            b"heic" | b"heix" | b"hevc" | b"hevx" => return Some("image/heic"),
            b"M4A " | b"M4B " | b"M4P " | b"M4R " => return Some("audio/mp4"),
            _ => return Some("video/mp4"),
        }
    }
    if header.len() >= 2 && &header[..2] == b"BM" {
        return Some("image/bmp");
    }
    if header.len() >= 4 && header[..4] == [0x1a, 0x45, 0xdf, 0xa3] {
        return Some("video/webm");
    }
    if header.len() >= 4 && &header[..4] == b"OggS" {
        return Some("audio/ogg");
    }
    if header.len() >= 4 && &header[..4] == b"fLaC" {
        return Some("audio/flac");
    }
    if header.len() >= 3 && &header[..3] == b"ID3" {
        return Some("audio/mpeg");
    }
    if header.len() >= 2 && header[0] == 0xff && (header[1] & 0xe0) == 0xe0 {
        return Some("audio/mpeg");
    }
    None
}

pub struct ManagedEgressProxy {
    address: SocketAddr,
    shutdown: CancellationToken,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl ManagedEgressProxy {
    pub async fn start(policy: ManagedBrowserOriginPolicy) -> Result<Self, ConnectorError> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?;
        let address = listener
            .local_addr()
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?;
        let shutdown = CancellationToken::new();
        let loop_shutdown = shutdown.clone();
        let policy = Arc::new(policy);
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = loop_shutdown.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            break;
                        };
                        let connection_policy = Arc::clone(&policy);
                        let connection_shutdown = loop_shutdown.clone();
                        tokio::spawn(async move {
                            tokio::select! {
                                _ = connection_shutdown.cancelled() => {}
                                result = handle_proxy_connection(
                                    stream,
                                    connection_policy,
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

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn proxy_url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub async fn stop(mut self) {
        self.shutdown.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
            if task.await.is_err() {
                logging::debug!("connectors.managed_browser_egress_proxy_task_stopped");
            }
        }
    }
}

impl Drop for ManagedEgressProxy {
    fn drop(&mut self) {
        self.shutdown.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn handle_proxy_connection(
    mut client: TcpStream,
    policy: Arc<ManagedBrowserOriginPolicy>,
    shutdown: CancellationToken,
) -> Result<(), ConnectorError> {
    let mut reader = BufReader::new((&mut client).take(PROXY_HEADER_LIMIT as u64));
    let mut request_line = String::new();
    let read = read_proxy_line(&mut reader, &mut request_line, &shutdown).await?;
    if read == 0 || request_line.len() > PROXY_HEADER_LIMIT {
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
        let count = read_proxy_line(&mut reader, &mut line, &shutdown).await?;
        if count == 0 {
            return Err(ConnectorError::new(ConnectorErrorCode::ProtocolError));
        }
        header_bytes = header_bytes.saturating_add(count);
        if header_bytes > PROXY_HEADER_LIMIT {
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
        let (host, port) = parse_authority(target, 443)?;
        if !policy.allows_egress_host_port(&host, port) {
            write_proxy_error(client, "403 Forbidden").await;
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
        let mut upstream =
            connect_validated_egress(&host, port, policy.allow_loopback_for_testing()).await?;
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
    if !policy.allows_plain_http_url(target) {
        write_proxy_error(client, "403 Forbidden").await;
        return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::ProtocolError))?
        .to_owned();
    let port = parsed.port_or_known_default().unwrap_or(80);
    let mut upstream =
        connect_validated_egress(&host, port, policy.allow_loopback_for_testing()).await?;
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

async fn read_proxy_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    buffer: &mut String,
    shutdown: &CancellationToken,
) -> Result<usize, ConnectorError> {
    tokio::select! {
        _ = shutdown.cancelled() => Err(ConnectorError::cancelled()),
        result = tokio::time::timeout(PROXY_CONNECT_TIMEOUT, reader.read_line(buffer)) => {
            match result {
                Ok(Ok(count)) => Ok(count),
                Ok(Err(_)) => Err(ConnectorError::new(ConnectorErrorCode::ProtocolError)),
                Err(_) => Err(ConnectorError::timeout()),
            }
        }
    }
}

async fn write_proxy_error(stream: &mut TcpStream, status: &str) {
    let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    if stream.write_all(response.as_bytes()).await.is_err() {
        logging::debug!("connectors.failed_to_write_egress_proxy_error_response");
    }
}

fn parse_authority(authority: &str, default_port: u16) -> Result<(String, u16), ConnectorError> {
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

async fn resolve_and_validate_egress(
    host: &str,
    port: u16,
    allow_loopback_for_testing: bool,
) -> Result<Vec<SocketAddr>, ConnectorError> {
    let trimmed = host.trim_matches(|character| character == '[' || character == ']');
    let addresses = lookup_host((trimmed, port))
        .await
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::ConnectionFailed))?;
    let mut allowed = Vec::new();
    for address in addresses {
        let permitted = if allow_loopback_for_testing && address.ip().is_loopback() {
            true
        } else {
            is_public_ip(address.ip())
        };
        if permitted {
            allowed.push(address);
        }
    }
    if allowed.is_empty() {
        return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
    }
    Ok(allowed)
}

async fn connect_validated_egress(
    host: &str,
    port: u16,
    allow_loopback_for_testing: bool,
) -> Result<TcpStream, ConnectorError> {
    let addresses = tokio::time::timeout(
        PROXY_CONNECT_TIMEOUT,
        resolve_and_validate_egress(host, port, allow_loopback_for_testing),
    )
    .await
    .map_err(|_| ConnectorError::timeout())??;
    for address in addresses {
        if let Ok(Ok(stream)) =
            tokio::time::timeout(PROXY_CONNECT_TIMEOUT, TcpStream::connect(address)).await
        {
            return Ok(stream);
        }
    }
    Err(ConnectorError::new(ConnectorErrorCode::ConnectionFailed))
}

struct ManagedTabEntry {
    page: Page,
    target_id: TargetId,
    frame_id: String,
    document_generation: u64,
    last_origin: String,
}

pub struct ManagedBrowserSession {
    config: ManagedBrowserConfig,
    browser: Arc<AsyncMutex<Option<Browser>>>,
    process: Arc<AsyncMutex<Option<Box<dyn ChildWrapper>>>>,
    proxy: Arc<AsyncMutex<Option<ManagedEgressProxy>>>,
    tabs: Arc<AsyncMutex<HashMap<ManagedTabId, ManagedTabEntry>>>,
    tracker: Arc<Mutex<DownloadAttributionTracker>>,
    events: broadcast::Sender<ManagedBrowserEvent>,
    tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    closed: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    document_generation: Arc<AtomicU64>,
}

impl Drop for ManagedBrowserSession {
    fn drop(&mut self) {
        let mut guard = match self.tasks.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        for handle in guard.drain(..) {
            handle.abort();
        }
    }
}

impl ManagedBrowserSession {
    pub async fn launch(
        config: ManagedBrowserConfig,
        context: &RequestContext,
    ) -> Result<Self, ConnectorError> {
        ensure_private_dir(&config.profile_dir)?;
        ensure_private_dir(&config.staging_downloads_dir)?;
        ensure_private_dir(&config.staging_uploads_dir)?;

        let executable = resolve_managed_executable(config.executable_override.as_deref())?;
        let download_path = config
            .staging_downloads_dir
            .to_str()
            .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?
            .to_owned();
        let user_data_path = config
            .profile_dir
            .to_str()
            .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?;
        let proxy = ManagedEgressProxy::start(config.origin_policy.clone()).await?;
        let port_file = free_port_file_path(&config.profile_dir);
        if port_file.exists() && std::fs::remove_file(&port_file).is_err() {
            logging::debug!("connectors.could_not_clear_previous_devtoolsactiveport_before_launch");
        }

        let proxy_arg = format!("--proxy-server={}", proxy.proxy_url());
        let user_data_arg = format!("--user-data-dir={user_data_path}");
        let mut command = CommandWrap::with_new(executable, |command| {
            command
                .arg(&user_data_arg)
                .arg("--remote-debugging-port=0")
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .arg("--disable-extensions")
                .arg("--disable-sync")
                .arg("--disable-background-networking")
                .arg("--disable-webrtc")
                .arg("--force-webrtc-ip-handling-policy=disable_non_proxied_udp")
                .arg("--disable-quic")
                .arg(&proxy_arg)
                .arg("--proxy-bypass-list=<-loopback>")
                .arg("about:blank");
        });
        #[cfg(unix)]
        {
            command.wrap(process_wrap::tokio::ProcessGroup::leader());
        }
        #[cfg(windows)]
        {
            command.wrap(process_wrap::tokio::JobObject);
        }
        command.wrap(KillOnDrop);
        let child = command
            .spawn()
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?;

        let websocket = match wait_for_devtools_websocket(&port_file, context).await {
            Ok(url) => url,
            Err(error) => {
                terminate_child(child).await;
                proxy.stop().await;
                return Err(error);
            }
        };

        let remaining = context
            .deadline()
            .saturating_duration_since(Instant::now())
            .min(LAUNCH_TIMEOUT);
        let connect_result = tokio::select! {
            _ = context.cancellation().cancelled() => Err(ConnectorError::cancelled()),
            result = tokio::time::timeout(
                remaining,
                Browser::connect_with_config(&websocket, handler_config()),
            ) => match result {
                Ok(Ok(pair)) => Ok(pair),
                Ok(Err(_)) => Err(ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed)),
                Err(_) => Err(ConnectorError::timeout()),
            },
        };
        let (browser, mut handler) = match connect_result {
            Ok(pair) => pair,
            Err(error) => {
                terminate_child(child).await;
                proxy.stop().await;
                return Err(error);
            }
        };

        let (events_tx, _) = broadcast::channel(256);
        let closed = Arc::new(AtomicBool::new(false));
        let tracker = Arc::new(Mutex::new(DownloadAttributionTracker::new()));

        let handler_closed = Arc::clone(&closed);
        let handler_events = events_tx.clone();
        let handler_tracker = Arc::clone(&tracker);
        let handler_task = tokio::spawn(async move {
            while let Some(result) = handler.next().await {
                if result.is_err() {
                    break;
                }
            }
            if !handler_closed.swap(true, Ordering::SeqCst) {
                lock_tracker(&handler_tracker).invalidate_all();
                if handler_events
                    .send(ManagedBrowserEvent::BrowserClosed)
                    .is_err()
                {
                    logging::debug!("connectors.no_managed_browser_event_listeners");
                }
            }
        });

        let download_behavior = SetDownloadBehaviorParams {
            behavior: SetDownloadBehaviorBehavior::AllowAndName,
            browser_context_id: None,
            download_path: Some(download_path),
            events_enabled: Some(true),
        };
        if run_bounded(context, browser.execute(download_behavior))
            .await
            .ok()
            .and_then(Result::ok)
            .is_none()
        {
            handler_task.abort();
            terminate_child(child).await;
            proxy.stop().await;
            return Err(ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed));
        }

        let mut tasks = vec![handler_task];
        let mut will_begin =
            match run_bounded(context, browser.event_listener::<EventDownloadWillBegin>())
                .await
                .ok()
                .and_then(Result::ok)
            {
                Some(listener) => listener,
                None => {
                    for task in &tasks {
                        task.abort();
                    }
                    terminate_child(child).await;
                    proxy.stop().await;
                    return Err(ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed));
                }
            };
        let begin_tracker = Arc::clone(&tracker);
        let begin_policy = config.origin_policy.clone();
        tasks.push(tokio::spawn(async move {
            while let Some(event) = will_begin.next().await {
                let frame_id = event.frame_id.inner().clone();
                let guid = event.guid.clone();
                let url = event.url.clone();
                lock_tracker(&begin_tracker).on_download_will_begin(
                    guid,
                    frame_id,
                    &url,
                    &begin_policy,
                );
            }
        }));

        let mut progress =
            match run_bounded(context, browser.event_listener::<EventDownloadProgress>())
                .await
                .ok()
                .and_then(Result::ok)
            {
                Some(listener) => listener,
                None => {
                    for task in &tasks {
                        task.abort();
                    }
                    terminate_child(child).await;
                    proxy.stop().await;
                    return Err(ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed));
                }
            };
        let progress_tracker = Arc::clone(&tracker);
        let progress_events = events_tx.clone();
        let staging_dir = config.staging_downloads_dir.clone();
        let max_file = config.max_download_file_bytes;
        let max_staging = config.max_staging_bytes;
        tasks.push(tokio::spawn(async move {
            let mut emitted_guids = HashSet::new();
            while let Some(event) = progress.next().await {
                match event.state {
                    DownloadProgressState::Completed => {
                        let claim =
                            lock_tracker(&progress_tracker).take_completed_begin(&event.guid);
                        let record = match claim {
                            Ok(DownloadCompletionClaim::Existing(record)) => Some(record),
                            Ok(DownloadCompletionClaim::Unattributed) => {
                                let staging_dir_clone = staging_dir.clone();
                                let guid_clone = event.guid.clone();
                                if tokio::task::spawn_blocking(move || {
                                    discard_staged_file(&staging_dir_clone, &guid_clone);
                                })
                                .await
                                .is_err()
                                {
                                    logging::debug!(
                                        "connectors.failed_to_discard_unattributed_download"
                                    );
                                }
                                None
                            }
                            Ok(DownloadCompletionClaim::Pending { begin }) => {
                                let staging_dir_clone = staging_dir.clone();
                                let guid_clone = event.guid.clone();
                                let verification = tokio::task::spawn_blocking(move || {
                                    let other_staged_bytes = match staged_directory_bytes(
                                        &staging_dir_clone,
                                        &guid_clone,
                                    ) {
                                        Ok(bytes) => bytes,
                                        Err(error) => {
                                            discard_staged_file(&staging_dir_clone, &guid_clone);
                                            return Err(error);
                                        }
                                    };
                                    match verify_staged_download_file(
                                        &staging_dir_clone,
                                        &guid_clone,
                                        max_file,
                                        max_staging.saturating_sub(other_staged_bytes),
                                    ) {
                                        Ok(verified) => Ok(verified),
                                        Err(error) => {
                                            discard_staged_file(&staging_dir_clone, &guid_clone);
                                            Err(error)
                                        }
                                    }
                                })
                                .await;
                                match verification {
                                    Ok(Ok(verified)) => {
                                        Some(lock_tracker(&progress_tracker).finish_completed(
                                            &event.guid,
                                            begin,
                                            verified,
                                        ))
                                    }
                                    Ok(Err(_)) | Err(_) => None,
                                }
                            }
                            Err(_) => None,
                        };
                        if let Some(record) = record
                            && emitted_guids.insert(event.guid.clone())
                            && progress_events
                                .send(ManagedBrowserEvent::DownloadCompleted(record))
                                .is_err()
                        {
                            logging::debug!("connectors.no_managed_browser_download_listeners");
                        }
                    }
                    DownloadProgressState::Canceled => {
                        let stale_path = lock_tracker(&progress_tracker)
                            .take_cancelled_download_path(&event.guid, &staging_dir);
                        if let Some(path) = stale_path {
                            if tokio::task::spawn_blocking(move || remove_staging_path(&path))
                                .await
                                .is_err()
                            {
                                logging::debug!(
                                    "connectors.failed_to_discard_an_unattributed_browser_download"
                                );
                            }
                        }
                    }
                    DownloadProgressState::InProgress => {}
                }
            }
        }));

        Ok(Self {
            config,
            browser: Arc::new(AsyncMutex::new(Some(browser))),
            process: Arc::new(AsyncMutex::new(Some(child))),
            proxy: Arc::new(AsyncMutex::new(Some(proxy))),
            tabs: Arc::new(AsyncMutex::new(HashMap::new())),
            tracker,
            events: events_tx,
            tasks: Arc::new(Mutex::new(tasks)),
            closed,
            shutting_down: Arc::new(AtomicBool::new(false)),
            document_generation: Arc::new(AtomicU64::new(1)),
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ManagedBrowserEvent> {
        self.events.subscribe()
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub async fn open_tab(
        &self,
        raw_url: &str,
        context: &RequestContext,
    ) -> Result<ManagedTabId, ConnectorError> {
        self.ensure_open(context)?;
        if raw_url.trim().len() > MAX_URL_LENGTH {
            return Err(ConnectorError::invalid_request());
        }
        let normalized =
            Url::parse(raw_url.trim()).map_err(|_| ConnectorError::invalid_request())?;
        if self.config.origin_policy.classify_url(normalized.as_str())
            != ManagedOriginClass::Control
        {
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
        let origin = canonical_origin(
            normalized.as_str(),
            self.config.origin_policy.allow_loopback_for_testing(),
        )?;
        {
            let existing = {
                let tabs = self.tabs.lock().await;
                tabs.iter()
                    .find(|(_, entry)| entry.last_origin == origin)
                    .map(|(tab_id, entry)| (tab_id.clone(), entry.page.clone()))
            };
            if let Some((tab_id, page)) = existing {
                let reusable = match run_bounded(context, page.url()).await? {
                    Ok(Some(current_url)) => {
                        match self.config.origin_policy.classify_url(&current_url) {
                            ManagedOriginClass::SignIn => true,
                            ManagedOriginClass::Control => canonical_origin(
                                &current_url,
                                self.config.origin_policy.allow_loopback_for_testing(),
                            )
                            .is_ok_and(|current_origin| current_origin == origin),
                            ManagedOriginClass::External | ManagedOriginClass::Denied => false,
                        }
                    }
                    Ok(None) | Err(_) => false,
                };
                if reusable {
                    return Ok(tab_id);
                }
                self.tabs.lock().await.remove(&tab_id);
                lock_tracker(&self.tracker).invalidate_tab(&tab_id);
                let close_result = run_bounded(context, page.close()).await;
                if close_result.is_err() || close_result.is_ok_and(|result| result.is_err()) {
                    logging::debug!("connectors.failed_to_close_a_stale_managed_tab");
                }
            }
        }
        let browser_guard = self.browser.lock().await;
        let browser = browser_guard
            .as_ref()
            .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserDisconnected))?;
        let page = run_bounded(
            context,
            browser.new_page(CreateTargetParams::new(normalized.as_str())),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        let page_enabled = run_bounded(context, page.execute(PageEnableParams::default()))
            .await
            .is_ok_and(|result| result.is_ok());
        let dom_enabled = page_enabled
            && run_bounded(context, page.execute(DomEnableParams::default()))
                .await
                .is_ok_and(|result| result.is_ok());
        if !dom_enabled {
            if tokio::time::timeout(Duration::from_secs(2), page.close())
                .await
                .ok()
                .and_then(Result::ok)
                .is_none()
            {
                logging::debug!("connectors.failed_to_close_a_partially_enabled_managed_tab");
            }
            return Err(ConnectorError::new(
                ConnectorErrorCode::BrowserNavigationFailed,
            ));
        }
        let frame_id = run_bounded(context, current_main_frame_id(&page))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let target_id = page.target_id().clone();
        let tab_id = ManagedTabId::new(Uuid::new_v4().to_string());
        let generation = self.document_generation.fetch_add(1, Ordering::SeqCst);
        {
            let mut tabs = self.tabs.lock().await;
            if tabs.len() >= MAX_TABS_PER_SESSION {
                drop(tabs);
                if tokio::time::timeout(Duration::from_secs(2), page.close())
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .is_none()
                {
                    logging::debug!(
                        "connectors.failed_to_close_a_managed_tab_over_the_session_limit"
                    );
                }
                return Err(ConnectorError::new(ConnectorErrorCode::TooLarge));
            }
            tabs.insert(
                tab_id.clone(),
                ManagedTabEntry {
                    page,
                    target_id,
                    frame_id,
                    document_generation: generation,
                    last_origin: origin,
                },
            );
        }
        Ok(tab_id)
    }

    pub async fn query_state(
        &self,
        tab_id: &ManagedTabId,
        context: &RequestContext,
    ) -> Result<ManagedPageState, ConnectorError> {
        self.ensure_open(context)?;
        let (page, last_origin) = {
            let tabs = self.tabs.lock().await;
            let entry = tabs
                .get(tab_id)
                .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserTabUnavailable))?;
            (entry.page.clone(), entry.last_origin.clone())
        };
        let current_url = match run_bounded(context, page.url()).await? {
            Ok(Some(url)) => url,
            Ok(None) | Err(_) => return Ok(ManagedPageState::Unavailable),
        };
        match self.config.origin_policy.classify_url(&current_url) {
            ManagedOriginClass::Control => {
                if let Ok(origin) = canonical_origin(
                    &current_url,
                    self.config.origin_policy.allow_loopback_for_testing(),
                ) && origin != last_origin
                {
                    let frame_id = run_bounded(context, current_main_frame_id(&page))
                        .await
                        .ok()
                        .and_then(Result::ok);
                    let generation = self.document_generation.fetch_add(1, Ordering::SeqCst);
                    let mut tabs = self.tabs.lock().await;
                    if let Some(entry) = tabs.get_mut(tab_id) {
                        entry.last_origin = origin;
                        entry.document_generation = generation;
                        if let Some(frame_id) = frame_id {
                            entry.frame_id = frame_id;
                        }
                    }
                }
                Ok(ManagedPageState::Ready)
            }
            ManagedOriginClass::SignIn => Ok(ManagedPageState::SignIn),
            ManagedOriginClass::External | ManagedOriginClass::Denied => {
                Ok(ManagedPageState::Unavailable)
            }
        }
    }

    pub async fn element_present(
        &self,
        tab_id: &ManagedTabId,
        selector: &str,
        context: &RequestContext,
    ) -> Result<bool, ConnectorError> {
        let selector = validate_css_selector(selector)?;
        let page = self.ready_page(tab_id, context).await?;
        let root = run_bounded(
            context,
            page.execute(GetDocumentParams::builder().depth(0).build()),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        let found = run_bounded(
            context,
            page.execute(QuerySelectorParams::new(root.root.node_id, selector)),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        Ok(*found.node_id.inner() != 0)
    }

    pub async fn fill_text(
        &self,
        tab_id: &ManagedTabId,
        selector: &str,
        value: &str,
        context: &RequestContext,
    ) -> Result<(), ConnectorError> {
        let selector = validate_css_selector(selector)?;
        if value.len() > MAX_FILL_TEXT_LENGTH {
            return Err(ConnectorError::new(ConnectorErrorCode::TooLarge));
        }
        let page = self.ready_page(tab_id, context).await?;
        let root = run_bounded(
            context,
            page.execute(GetDocumentParams::builder().depth(0).build()),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        let found = run_bounded(
            context,
            page.execute(QuerySelectorParams::new(root.root.node_id, selector)),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        if *found.node_id.inner() == 0 {
            return Err(ConnectorError::new(
                ConnectorErrorCode::BrowserReferenceStale,
            ));
        }
        let described = run_bounded(
            context,
            page.execute(
                DescribeNodeParams::builder()
                    .node_id(found.node_id)
                    .depth(0)
                    .build(),
            ),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserReferenceStale))?;
        if !is_editable_dom_node(&described.node) {
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
        run_bounded(
            context,
            page.execute(FocusParams::builder().node_id(found.node_id).build()),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        let modifier = if cfg!(target_os = "macos") { 4 } else { 2 };
        let mut select_all = DispatchKeyEventParams::builder()
            .r#type(DispatchKeyEventType::KeyDown)
            .key("a")
            .code("KeyA")
            .windows_virtual_key_code(65)
            .native_virtual_key_code(65)
            .modifiers(modifier);
        if cfg!(target_os = "macos") {
            select_all = select_all.commands(["selectAll".to_owned()]);
        }
        run_bounded(
            context,
            page.execute(
                select_all
                    .build()
                    .map_err(|_| ConnectorError::invalid_request())?,
            ),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        run_bounded(
            context,
            page.execute(
                DispatchKeyEventParams::builder()
                    .r#type(DispatchKeyEventType::KeyUp)
                    .key("a")
                    .code("KeyA")
                    .windows_virtual_key_code(65)
                    .native_virtual_key_code(65)
                    .modifiers(modifier)
                    .build()
                    .map_err(|_| ConnectorError::invalid_request())?,
            ),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        run_bounded(
            context,
            page.execute(
                DispatchKeyEventParams::builder()
                    .r#type(DispatchKeyEventType::KeyDown)
                    .key("Backspace")
                    .code("Backspace")
                    .windows_virtual_key_code(8)
                    .native_virtual_key_code(8)
                    .build()
                    .map_err(|_| ConnectorError::invalid_request())?,
            ),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        run_bounded(
            context,
            page.execute(
                DispatchKeyEventParams::builder()
                    .r#type(DispatchKeyEventType::KeyUp)
                    .key("Backspace")
                    .code("Backspace")
                    .windows_virtual_key_code(8)
                    .native_virtual_key_code(8)
                    .build()
                    .map_err(|_| ConnectorError::invalid_request())?,
            ),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        run_bounded(context, page.execute(InputInsertTextParams::new(value)))
            .await?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        Ok(())
    }

    pub async fn attach_files(
        &self,
        tab_id: &ManagedTabId,
        selector: &str,
        snapshot_paths: &[PathBuf],
        context: &RequestContext,
    ) -> Result<(), ConnectorError> {
        let selector = validate_css_selector(selector)?;
        if snapshot_paths.is_empty() || snapshot_paths.len() > MAX_ATTACH_FILES {
            return Err(ConnectorError::invalid_request());
        }
        let mut verified_files = Vec::with_capacity(snapshot_paths.len());
        let upload_root = std::fs::canonicalize(&self.config.staging_uploads_dir)
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::PermissionDenied))?;
        for path in snapshot_paths {
            let meta = std::fs::symlink_metadata(path)
                .map_err(|_| ConnectorError::new(ConnectorErrorCode::PermissionDenied))?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
            }
            let canonical = std::fs::canonicalize(path)
                .map_err(|_| ConnectorError::new(ConnectorErrorCode::PermissionDenied))?;
            if !canonical.starts_with(&upload_root) {
                return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
            }
            verified_files.push(canonical.to_string_lossy().into_owned());
        }
        let page = self.ready_page(tab_id, context).await?;
        let root = run_bounded(
            context,
            page.execute(GetDocumentParams::builder().depth(0).build()),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        let found = run_bounded(
            context,
            page.execute(QuerySelectorParams::new(root.root.node_id, selector)),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
        if *found.node_id.inner() == 0 {
            return Err(ConnectorError::new(
                ConnectorErrorCode::BrowserReferenceStale,
            ));
        }
        let described = run_bounded(
            context,
            page.execute(
                DescribeNodeParams::builder()
                    .node_id(found.node_id)
                    .depth(0)
                    .build(),
            ),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserReferenceStale))?;
        if is_file_input_dom_node(&described.node) {
            run_bounded(
                context,
                page.execute(
                    SetFileInputFilesParams::builder()
                        .files(verified_files)
                        .node_id(found.node_id)
                        .build()
                        .map_err(|_| ConnectorError::invalid_request())?,
                ),
            )
            .await?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
            return Ok(());
        }
        run_bounded(
            context,
            page.execute(SetInterceptFileChooserDialogParams {
                enabled: true,
                cancel: Some(false),
            }),
        )
        .await?
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
        let attach_result = async {
            let mut listener =
                run_bounded(context, page.event_listener::<EventFileChooserOpened>())
                    .await?
                    .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
            run_bounded(
                context,
                page.execute(ScrollIntoViewIfNeededParams {
                    node_id: Some(found.node_id),
                    backend_node_id: None,
                    object_id: None,
                    rect: None,
                }),
            )
            .await?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserReferenceStale))?;
            let box_model = run_bounded(
                context,
                page.execute(GetBoxModelParams {
                    node_id: Some(found.node_id),
                    backend_node_id: None,
                    object_id: None,
                }),
            )
            .await?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserReferenceStale))?;
            let quad = box_model.result.model.content.inner();
            if quad.len() < 8 || !quad.iter().all(|value| value.is_finite()) {
                return Err(ConnectorError::new(
                    ConnectorErrorCode::BrowserReferenceStale,
                ));
            }
            let min_x = quad[0].min(quad[2]).min(quad[4]).min(quad[6]);
            let max_x = quad[0].max(quad[2]).max(quad[4]).max(quad[6]);
            let min_y = quad[1].min(quad[3]).min(quad[5]).min(quad[7]);
            let max_y = quad[1].max(quad[3]).max(quad[5]).max(quad[7]);
            if max_x <= min_x || max_y <= min_y {
                return Err(ConnectorError::new(
                    ConnectorErrorCode::BrowserReferenceStale,
                ));
            }
            let x = (quad[0] + quad[2] + quad[4] + quad[6]) / 4.0;
            let y = (quad[1] + quad[3] + quad[5] + quad[7]) / 4.0;
            for (event_type, button, buttons) in [
                (DispatchMouseEventType::MouseMoved, None, 0),
                (
                    DispatchMouseEventType::MousePressed,
                    Some(MouseButton::Left),
                    1,
                ),
                (
                    DispatchMouseEventType::MouseReleased,
                    Some(MouseButton::Left),
                    0,
                ),
            ] {
                let mut builder = DispatchMouseEventParams::builder()
                    .r#type(event_type)
                    .x(x)
                    .y(y)
                    .buttons(buttons)
                    .click_count(if button.is_some() { 1 } else { 0 });
                if let Some(button) = button {
                    builder = builder.button(button);
                }
                let params = builder
                    .build()
                    .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
                run_bounded(context, page.execute(params))
                    .await?
                    .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
            }
            let chooser_deadline = context
                .deadline()
                .min(Instant::now() + FILE_CHOOSER_TIMEOUT);
            let chooser_context =
                RequestContext::new(chooser_deadline, context.cancellation().clone());
            let event = run_bounded(&chooser_context, listener.next())
                .await?
                .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
            let backend_node_id = event
                .backend_node_id
                .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserReferenceStale))?;
            let described = run_bounded(
                context,
                page.execute(
                    DescribeNodeParams::builder()
                        .backend_node_id(backend_node_id)
                        .depth(0)
                        .build(),
                ),
            )
            .await?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserReferenceStale))?;
            if !is_file_input_dom_node(&described.node) {
                return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
            }
            run_bounded(
                context,
                page.execute(
                    SetFileInputFilesParams::builder()
                        .files(verified_files)
                        .backend_node_id(backend_node_id)
                        .build()
                        .map_err(|_| ConnectorError::invalid_request())?,
                ),
            )
            .await?
            .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserInputStale))?;
            Ok(())
        }
        .await;
        if tokio::time::timeout(
            Duration::from_secs(2),
            page.execute(SetInterceptFileChooserDialogParams {
                enabled: false,
                cancel: None,
            }),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .is_none()
        {
            logging::debug!("connectors.failed_to_restore_file_chooser_interception_state");
        }
        attach_result
    }

    pub async fn arm_capture(
        &self,
        tab_id: &ManagedTabId,
        context: &RequestContext,
    ) -> Result<ManagedCaptureId, ConnectorError> {
        self.ensure_open(context)?;
        if self.query_state(tab_id, context).await? != ManagedPageState::Ready {
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
        let (page, document_generation) = {
            let tabs = self.tabs.lock().await;
            let entry = tabs
                .get(tab_id)
                .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserTabUnavailable))?;
            (entry.page.clone(), entry.document_generation)
        };
        let (main_frame_id, frame_ids) = run_bounded(context, current_frame_ids(&page)).await??;
        Ok(lock_tracker(&self.tracker).arm_capture(
            tab_id.clone(),
            main_frame_id,
            frame_ids,
            document_generation,
        ))
    }

    pub fn disarm_capture(&self, capture_id: &ManagedCaptureId) {
        lock_tracker(&self.tracker).disarm_capture(capture_id);
    }

    pub async fn close_tab(
        &self,
        tab_id: &ManagedTabId,
        context: &RequestContext,
    ) -> Result<(), ConnectorError> {
        self.ensure_open(context)?;
        let page = {
            let tabs = self.tabs.lock().await;
            tabs.get(tab_id).map(|entry| entry.page.clone())
        };
        let Some(page) = page else {
            return Err(ConnectorError::new(
                ConnectorErrorCode::BrowserTabUnavailable,
            ));
        };
        let close_result = run_bounded(context, page.close()).await;
        if close_result.is_err() || close_result.is_ok_and(|result| result.is_err()) {
            logging::debug!("connectors.failed_to_close_a_managed_browser_tab_cleanly");
        }
        self.tabs.lock().await.remove(tab_id);
        lock_tracker(&self.tracker).invalidate_tab(tab_id);
        Ok(())
    }

    pub async fn close(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        let was_closed = self.closed.swap(true, Ordering::SeqCst);
        lock_tracker(&self.tracker).invalidate_all();
        self.tabs.lock().await.clear();
        if let Some(mut browser) = self.browser.lock().await.take()
            && tokio::time::timeout(SHUTDOWN_TIMEOUT, browser.close())
                .await
                .is_err()
        {
            logging::debug!("connectors.managed_browser_graceful_close_timed_out");
        }
        if let Some(child) = self.process.lock().await.take() {
            terminate_child(child).await;
        }
        if let Some(proxy) = self.proxy.lock().await.take() {
            proxy.stop().await;
        }
        let handles = {
            let mut guard = match self.tasks.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            std::mem::take(&mut *guard)
        };
        for handle in handles {
            handle.abort();
        }
        if !was_closed
            && self
                .events
                .send(ManagedBrowserEvent::BrowserClosed)
                .is_err()
        {
            logging::debug!("connectors.no_managed_browser_close_listeners");
        }
    }

    fn ensure_open(&self, context: &RequestContext) -> Result<(), ConnectorError> {
        if context.cancellation().is_cancelled() {
            return Err(ConnectorError::cancelled());
        }
        if Instant::now() >= context.deadline() {
            return Err(ConnectorError::timeout());
        }
        if self.is_closed() {
            return Err(ConnectorError::new(ConnectorErrorCode::BrowserDisconnected));
        }
        Ok(())
    }

    async fn ready_page(
        &self,
        tab_id: &ManagedTabId,
        context: &RequestContext,
    ) -> Result<Page, ConnectorError> {
        let state = self.query_state(tab_id, context).await?;
        if state != ManagedPageState::Ready {
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
        let tabs = self.tabs.lock().await;
        let entry = tabs
            .get(tab_id)
            .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserTabUnavailable))?;
        let _target = &entry.target_id;
        Ok(entry.page.clone())
    }
}

pub async fn launch_plain_signin_browser(
    profile_dir: &Path,
    start_url: &str,
    policy: &ManagedBrowserOriginPolicy,
    executable_override: Option<&Path>,
) -> Result<Box<dyn ChildWrapper>, ConnectorError> {
    let normalized = Url::parse(start_url.trim()).map_err(|_| ConnectorError::invalid_request())?;
    match policy.classify_url(normalized.as_str()) {
        ManagedOriginClass::Control | ManagedOriginClass::SignIn => {}
        ManagedOriginClass::External | ManagedOriginClass::Denied => {
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
    }
    ensure_private_dir(profile_dir)?;
    let executable = resolve_managed_executable(executable_override)?;
    let user_data_path = profile_dir
        .to_str()
        .ok_or_else(|| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?;
    let user_data_arg = format!("--user-data-dir={user_data_path}");
    let mut command = CommandWrap::with_new(executable, |command| {
        command
            .arg(&user_data_arg)
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg(normalized.as_str());
    });
    #[cfg(unix)]
    {
        command.wrap(process_wrap::tokio::ProcessGroup::leader());
    }
    #[cfg(windows)]
    {
        command.wrap(process_wrap::tokio::JobObject);
    }
    command
        .spawn()
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))
}

async fn run_bounded<T, F>(context: &RequestContext, future: F) -> Result<T, ConnectorError>
where
    F: std::future::Future<Output = T>,
{
    if context.cancellation().is_cancelled() {
        return Err(ConnectorError::cancelled());
    }
    let now = Instant::now();
    if now >= context.deadline() {
        return Err(ConnectorError::timeout());
    }
    let remaining = context.deadline().saturating_duration_since(now);
    tokio::select! {
        biased;
        _ = context.cancellation().cancelled() => Err(ConnectorError::cancelled()),
        _ = tokio::time::sleep(remaining) => Err(ConnectorError::timeout()),
        output = future => Ok(output),
    }
}

async fn current_main_frame_id(page: &Page) -> Result<String, ConnectorError> {
    current_frame_ids(page)
        .await
        .map(|(main_frame_id, _)| main_frame_id)
}

async fn current_frame_ids(page: &Page) -> Result<(String, BTreeSet<String>), ConnectorError> {
    let tree = page
        .execute(GetFrameTreeParams::default())
        .await
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserNavigationFailed))?;
    let main_frame_id = tree.frame_tree.frame.id.inner().clone();
    let mut frame_ids = BTreeSet::new();
    collect_frame_ids(&tree.frame_tree, &mut frame_ids);
    Ok((main_frame_id, frame_ids))
}

fn collect_frame_ids(tree: &FrameTree, frame_ids: &mut BTreeSet<String>) {
    frame_ids.insert(tree.frame.id.inner().clone());
    if let Some(children) = &tree.child_frames {
        for child in children {
            collect_frame_ids(child, frame_ids);
        }
    }
}

fn is_editable_dom_node(node: &chromiumoxide::cdp::browser_protocol::dom::Node) -> bool {
    let tag = node.node_name.to_ascii_uppercase();
    if tag == "TEXTAREA" {
        return true;
    }
    if tag == "INPUT" {
        let attributes = node.attributes.as_deref().unwrap_or(&[]);
        let input_type = attributes
            .as_chunks::<2>()
            .0
            .iter()
            .find(|pair| pair[0].eq_ignore_ascii_case("type"))
            .map(|pair| pair[1].to_ascii_lowercase())
            .unwrap_or_else(|| "text".to_owned());
        return matches!(input_type.as_str(), "text" | "search" | "url" | "email");
    }
    if let Some(editable) = dom_attribute(node, "contenteditable") {
        let normalized = editable.to_ascii_lowercase();
        return normalized.is_empty() || normalized == "true" || normalized == "plaintext-only";
    }
    false
}

fn is_file_input_dom_node(node: &chromiumoxide::cdp::browser_protocol::dom::Node) -> bool {
    node.node_name.eq_ignore_ascii_case("INPUT")
        && dom_attribute(node, "type").is_some_and(|value| value.eq_ignore_ascii_case("file"))
}

fn dom_attribute<'a>(
    node: &'a chromiumoxide::cdp::browser_protocol::dom::Node,
    name: &str,
) -> Option<&'a str> {
    let attributes = node.attributes.as_ref()?;
    for pair in attributes.as_chunks::<2>().0 {
        if pair[0].eq_ignore_ascii_case(name) {
            return Some(pair[1].as_str());
        }
    }
    None
}

fn resolve_managed_executable(override_path: Option<&Path>) -> Result<PathBuf, ConnectorError> {
    if let Some(path) = override_path {
        if is_executable_file(path) {
            return Ok(path.to_path_buf());
        }
        return Err(ConnectorError::new(ConnectorErrorCode::BrowserMissing));
    }
    for candidate in candidate_executables() {
        if is_executable_file(&candidate) {
            return Ok(candidate);
        }
    }
    Err(ConnectorError::new(ConnectorErrorCode::BrowserMissing))
}

async fn wait_for_devtools_websocket(
    port_file: &Path,
    context: &RequestContext,
) -> Result<String, ConnectorError> {
    let deadline = context.deadline().min(Instant::now() + LAUNCH_TIMEOUT);
    loop {
        if context.cancellation().is_cancelled() {
            return Err(ConnectorError::cancelled());
        }
        if Instant::now() >= deadline {
            return Err(ConnectorError::timeout());
        }
        if let Ok(contents) = std::fs::read_to_string(port_file)
            && let Some(websocket) = devtools_websocket(&contents)
        {
            return Ok(websocket);
        }
        tokio::time::sleep(LAUNCH_POLL_INTERVAL).await;
    }
}

async fn terminate_child(mut child: Box<dyn ChildWrapper>) {
    if tokio::time::timeout(SHUTDOWN_TIMEOUT, Box::into_pin(child.kill()))
        .await
        .is_err()
    {
        logging::debug!("connectors.managed_browser_child_termination_timed_out");
    }
}

fn ensure_private_dir(path: &Path) -> Result<(), ConnectorError> {
    if let Ok(metadata) = std::fs::symlink_metadata(path)
        && (metadata.file_type().is_symlink() || !metadata.is_dir())
    {
        return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
    }
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::BrowserLaunchFailed))?;
    #[cfg(unix)]
    {
        let permissions = std::fs::Permissions::from_mode(0o700);
        if std::fs::set_permissions(path, permissions).is_err() {
            return Err(ConnectorError::new(ConnectorErrorCode::PermissionDenied));
        }
    }
    Ok(())
}

fn lock_tracker(
    tracker: &Arc<Mutex<DownloadAttributionTracker>>,
) -> MutexGuard<'_, DownloadAttributionTracker> {
    match tracker.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    fn frame_set() -> BTreeSet<String> {
        ["frame-1".to_owned()].into_iter().collect()
    }

    #[test]
    fn origin_policy_classifies_exact_https_and_rejects_subdomains() {
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            ["https://cdn.example.com".to_owned()],
            ["https://accounts.example.com".to_owned()],
        )
        .expect("policy");
        assert_eq!(
            policy.classify_url("https://studio.example.com/project/1"),
            ManagedOriginClass::Control
        );
        assert_eq!(
            policy.classify_url("https://sub.studio.example.com/project/1"),
            ManagedOriginClass::Denied
        );
        assert_eq!(
            policy.classify_url("https://accounts.example.com/signin"),
            ManagedOriginClass::SignIn
        );
        assert_eq!(
            policy.classify_url("https://cdn.example.com/asset.png"),
            ManagedOriginClass::External
        );
        assert_eq!(
            policy.classify_url("http://studio.example.com/project/1"),
            ManagedOriginClass::Denied
        );
    }

    #[test]
    fn origin_policy_rejects_wildcards_and_credentials() {
        assert!(canonical_origin("https://*.example.com", false).is_err());
        assert!(canonical_origin("https://user:pass@example.com", false).is_err());
        assert!(
            canonical_origin(
                &format!("https://example.com/{}", "a".repeat(MAX_URL_LENGTH)),
                false
            )
            .is_err()
        );
        assert!(
            ManagedBrowserOriginPolicy::new(
                ["https://studio.example.com/path".to_owned()],
                Vec::<String>::new(),
                Vec::<String>::new(),
            )
            .is_err()
        );
        assert!(
            ManagedBrowserOriginPolicy::new(
                ["https://studio.example.com?query=1".to_owned()],
                Vec::<String>::new(),
                Vec::<String>::new(),
            )
            .is_err()
        );
        assert!(
            ManagedBrowserOriginPolicy::new(
                ["https://studio.example.com#fragment".to_owned()],
                Vec::<String>::new(),
                Vec::<String>::new(),
            )
            .is_err()
        );
        assert!(canonical_origin("http://127.0.0.1:8080", false).is_err());
        assert_eq!(
            canonical_origin("http://127.0.0.1:8080/page", true).expect("loopback"),
            "http://127.0.0.1:8080"
        );
    }

    #[test]
    fn plain_http_is_limited_to_declared_loopback_origins() {
        let policy = ManagedBrowserOriginPolicy::with_loopback(
            ["http://127.0.0.1:8080".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
            true,
        )
        .expect("policy");
        assert!(policy.allows_plain_http_url("http://127.0.0.1:8080/page"));
        assert!(!policy.allows_plain_http_url("http://127.0.0.1:8081/page"));
        assert!(!policy.allows_plain_http_url("http://user:pass@127.0.0.1:8080/"));
        assert!(!policy.allows_plain_http_url("https://127.0.0.1:8080/page"));
    }

    #[test]
    fn origin_policy_rejects_every_private_address_class() {
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.1.2.3",
            "192.0.0.8",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "::10.0.0.1",
            "2002:0a00:0001::1",
            "64:ff9b::a00:1",
        ] {
            let parsed = address.parse().expect("ip");
            assert!(
                !is_public_ip(parsed),
                "{address} must be treated as private"
            );
        }
        for address in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
            let parsed = address.parse().expect("ip");
            assert!(is_public_ip(parsed), "{address} must be treated as public");
        }
    }

    #[test]
    fn selector_validation_rejects_empty_long_and_injection_forms() {
        assert!(validate_css_selector("").is_err());
        assert!(validate_css_selector("   ").is_err());
        assert!(validate_css_selector(&"a".repeat(MAX_SELECTOR_LENGTH + 1)).is_err());
        assert!(validate_css_selector("button;body{display:none}").is_err());
        assert!(validate_css_selector("input@import").is_err());
        assert!(validate_css_selector("div\nspan").is_err());
        assert_eq!(
            validate_css_selector(" main > button.primary ").expect("selector"),
            "main > button.primary"
        );
    }

    #[test]
    fn download_tracker_binds_begin_and_completes_verified_png() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            ["https://cdn.example.com".to_owned()],
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let tab = ManagedTabId::new("tab-1");
        let capture = tracker.arm_capture(tab.clone(), "frame-1".to_owned(), frame_set(), 1);
        assert!(tracker.on_download_will_begin(
            "guid-1".to_owned(),
            "frame-1".to_owned(),
            "https://cdn.example.com/out.png",
            &policy,
        ));
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];
        std::fs::write(dir.path().join("guid-1"), png).expect("write");
        let record = tracker
            .on_download_completed("guid-1", dir.path(), 1024, 4096)
            .expect("complete")
            .expect("record");
        assert_eq!(record.capture_id(), &capture);
        assert_eq!(record.mime_type(), "image/png");
        assert!(!record.ambiguous());
        let duplicate = tracker
            .on_download_completed("guid-1", dir.path(), 1024, 4096)
            .expect("dup")
            .expect("dup record");
        assert_eq!(duplicate.download_id(), record.download_id());
    }

    #[test]
    fn download_tracker_marks_ambiguous_after_target_switch_on_same_tab() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let tab = ManagedTabId::new("tab-1");
        let _first = tracker.arm_capture(tab.clone(), "frame-1".to_owned(), frame_set(), 1);
        let second = tracker.arm_capture(tab, "frame-1".to_owned(), frame_set(), 1);
        assert!(tracker.on_download_will_begin(
            "guid-2".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/render.png",
            &policy,
        ));
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
        std::fs::write(dir.path().join("guid-2"), png).expect("write");
        let record = tracker
            .on_download_completed("guid-2", dir.path(), 1024, 4096)
            .expect("complete")
            .expect("record");
        assert_eq!(record.capture_id(), &second);
        assert!(record.ambiguous());
    }

    #[test]
    fn download_tracker_ignores_unbegun_or_disarmed_downloads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        std::fs::write(dir.path().join("guid-unbegun"), png).expect("write");
        assert!(
            tracker
                .on_download_completed("guid-unbegun", dir.path(), 1024, 4096)
                .expect("unbegun")
                .is_none()
        );
        let capture = tracker.arm_capture(
            ManagedTabId::new("tab-1"),
            "frame-1".to_owned(),
            frame_set(),
            1,
        );
        assert!(tracker.on_download_will_begin(
            "guid-disarmed".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        tracker.disarm_capture(&capture);
        std::fs::write(dir.path().join("guid-disarmed"), png).expect("write");
        assert!(
            tracker
                .on_download_completed("guid-disarmed", dir.path(), 1024, 4096)
                .expect("disarmed")
                .is_none()
        );
    }

    #[test]
    fn download_tracker_rejects_unsafe_guid_symlink_oversize_and_unknown_mime() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let tab = ManagedTabId::new("tab-1");
        let _capture = tracker.arm_capture(tab, "frame-1".to_owned(), frame_set(), 1);
        assert!(tracker.on_download_will_begin(
            "unsafe-guid".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        std::fs::write(dir.path().join("unsafe-guid"), b"not-media").expect("write");
        assert!(matches!(
            tracker.on_download_completed("unsafe-guid", dir.path(), 1024, 4096),
            Err(error) if error.kind() == ConnectorErrorCode::FetchUnsupportedMediaType
        ));
        assert!(matches!(
            tracker.on_download_completed("../escape", dir.path(), 1024, 4096),
            Err(error) if error.kind() == ConnectorErrorCode::InvalidRequest
        ));

        let oversize = tempfile::tempdir().expect("oversize tempdir");
        std::fs::write(
            oversize.path().join("large-guid"),
            [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0],
        )
        .expect("png");
        let mut oversize_tracker = DownloadAttributionTracker::new();
        let _capture = oversize_tracker.arm_capture(
            ManagedTabId::new("tab-1"),
            "frame-1".to_owned(),
            frame_set(),
            1,
        );
        assert!(oversize_tracker.on_download_will_begin(
            "large-guid".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        assert!(matches!(
            oversize_tracker.on_download_completed("large-guid", oversize.path(), 4, 4096),
            Err(error) if error.kind() == ConnectorErrorCode::TooLarge
        ));
    }

    #[test]
    fn download_tracker_keeps_a_capture_that_completed_after_target_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let tab = ManagedTabId::new("tab-1");
        let first = tracker.arm_capture(tab.clone(), "frame-1".to_owned(), frame_set(), 1);
        assert!(tracker.on_download_will_begin(
            "guid-race".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        let second = tracker.arm_capture(tab, "frame-1".to_owned(), frame_set(), 1);
        assert_ne!(first, second);
        std::fs::write(
            dir.path().join("guid-race"),
            [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
        )
        .expect("write");
        let record = tracker
            .on_download_completed("guid-race", dir.path(), 1024, 4096)
            .expect("complete")
            .expect("record");
        assert_eq!(record.capture_id(), &first);
        assert!(record.ambiguous());
        assert!(tracker.on_download_will_begin(
            "guid-second".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/second.png",
            &policy,
        ));
        std::fs::write(
            dir.path().join("guid-second"),
            [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
        )
        .expect("write");
        let second_record = tracker
            .on_download_completed("guid-second", dir.path(), 1024, 4096)
            .expect("second")
            .expect("second record");
        assert_eq!(second_record.capture_id(), &second);
        assert!(second_record.ambiguous());
    }

    #[test]
    fn download_tracker_rejects_downloads_from_a_foreign_tab_frame() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let _capture = tracker.arm_capture(
            ManagedTabId::new("tab-1"),
            "frame-1".to_owned(),
            frame_set(),
            1,
        );
        assert!(!tracker.on_download_will_begin(
            "foreign-guid".to_owned(),
            "frame-other-tab".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        std::fs::write(dir.path().join("foreign-guid"), b"not-media").expect("write");
        assert!(
            tracker
                .on_download_completed("foreign-guid", dir.path(), 1024, 4096)
                .expect("foreign")
                .is_none()
        );
    }

    #[test]
    fn download_tracker_requires_confirmation_for_subframe_downloads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let mut tracker = DownloadAttributionTracker::new();
        let _capture = tracker.arm_capture(
            ManagedTabId::new("tab-1"),
            "frame-1".to_owned(),
            ["frame-1".to_owned(), "frame-2".to_owned()]
                .into_iter()
                .collect(),
            1,
        );
        assert!(tracker.on_download_will_begin(
            "subframe-guid".to_owned(),
            "frame-2".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        std::fs::write(
            dir.path().join("subframe-guid"),
            [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
        )
        .expect("write");
        let record = tracker
            .on_download_completed("subframe-guid", dir.path(), 1024, 4096)
            .expect("complete")
            .expect("record");
        assert!(record.ambiguous());
    }

    #[cfg(unix)]
    #[test]
    fn private_directories_reject_symbolic_links_and_set_owner_only_mode() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("tempdir");
        let real = directory.path().join("real");
        std::fs::create_dir(&real).expect("real");
        let link = directory.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        assert!(matches!(
            ensure_private_dir(&link),
            Err(error) if error.kind() == ConnectorErrorCode::PermissionDenied
        ));
        let private = directory.path().join("private");
        ensure_private_dir(&private).expect("private");
        let mode = std::fs::metadata(&private)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn download_tracker_rejects_symbolic_links() {
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://studio.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let dir = tempfile::tempdir().expect("tempdir");
        let real = dir.path().join("real.png");
        std::fs::write(&real, [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]).expect("png");
        let link = dir.path().join("symlink-guid");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        let mut tracker = DownloadAttributionTracker::new();
        let _capture = tracker.arm_capture(
            ManagedTabId::new("tab-1"),
            "frame-1".to_owned(),
            frame_set(),
            1,
        );
        assert!(tracker.on_download_will_begin(
            "symlink-guid".to_owned(),
            "frame-1".to_owned(),
            "https://studio.example.com/out.png",
            &policy,
        ));
        assert!(matches!(
            tracker.on_download_completed("symlink-guid", dir.path(), 1024, 4096),
            Err(error) if error.kind() == ConnectorErrorCode::PermissionDenied
        ));
    }

    #[tokio::test]
    async fn run_bounded_times_out_on_the_request_deadline() {
        let context = RequestContext::new(
            Instant::now() + Duration::from_millis(1),
            CancellationToken::new(),
        );
        let result = run_bounded(&context, tokio::time::sleep(Duration::from_secs(1))).await;
        assert!(matches!(
            result,
            Err(error) if error.kind() == ConnectorErrorCode::Timeout
        ));
    }

    #[tokio::test]
    async fn run_bounded_observes_cancellation() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let context = RequestContext::new(Instant::now() + Duration::from_secs(1), cancel);
        let result = run_bounded(&context, tokio::time::sleep(Duration::from_secs(1))).await;
        assert!(matches!(
            result,
            Err(error) if error.kind() == ConnectorErrorCode::Cancelled
        ));
    }

    #[tokio::test]
    async fn egress_proxy_rejects_unapproved_host() {
        let policy = ManagedBrowserOriginPolicy::with_loopback(
            ["https://allowed.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
            true,
        )
        .expect("policy");
        let proxy = ManagedEgressProxy::start(policy).await.expect("proxy");
        let mut stream = TcpStream::connect(proxy.address()).await.expect("connect");
        stream
            .write_all(b"CONNECT blocked.example.com:443 HTTP/1.1\r\nHost: blocked.example.com:443\r\n\r\n")
            .await
            .expect("write");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.expect("read");
        let text = String::from_utf8_lossy(&response);
        assert!(text.starts_with("HTTP/1.1 403 Forbidden"));
        proxy.stop().await;
    }

    #[tokio::test]
    async fn egress_proxy_rejects_plaintext_http_for_https_origin() {
        let policy = ManagedBrowserOriginPolicy::new(
            ["https://allowed.example.com".to_owned()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        )
        .expect("policy");
        let proxy = ManagedEgressProxy::start(policy).await.expect("proxy");
        let mut stream = TcpStream::connect(proxy.address()).await.expect("connect");
        stream
            .write_all(
                b"GET http://allowed.example.com:443/secret HTTP/1.1\r\nHost: allowed.example.com:443\r\n\r\n",
            )
            .await
            .expect("write");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.expect("read");
        let text = String::from_utf8_lossy(&response);
        assert!(text.starts_with("HTTP/1.1 403 Forbidden"));
        proxy.stop().await;
    }

    #[test]
    fn canonical_origin_allows_wildcard_in_query_but_rejects_wildcard_host() {
        assert_eq!(
            canonical_origin("https://app.example.com/search?filter=*.png", false)
                .ok()
                .as_deref(),
            Some("https://app.example.com")
        );
        assert!(canonical_origin("https://*.example.com/", false).is_err());
    }
}
