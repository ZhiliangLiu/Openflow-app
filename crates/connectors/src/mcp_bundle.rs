use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt};
use uuid::Uuid;
use zip::{CompressionMethod, ZipArchive, ZipReadOptions};

use crate::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};
use crate::mcp::{McpServerDraft, McpTransport, minimal_environment};

const MAX_ARCHIVE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 200 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_FIELDS: usize = 128;
const MAX_TEXT_CHARS: usize = 8192;
const MAX_ARGS: usize = 256;
const MAX_ENV_NAME_CHARS: usize = 256;
const MAX_MULTI_VALUES: usize = 256;
const MAX_PATH_CHARS: usize = 1024;
const MAX_IDENTITY_CHARS: usize = 4096;
const MAX_FIELD_KEY_CHARS: usize = 128;
const MAX_FILE_NAME_CHARS: usize = 128;
const MAX_NAME_CHARS: usize = 100;
const MAX_TITLE_CHARS: usize = 200;
const MAX_DESCRIPTION_CHARS: usize = 4000;
const MAX_AUTHOR_CHARS: usize = 200;
const MAX_RUNTIME_CONSTRAINT_CHARS: usize = 256;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_OUTPUT_LIMIT: usize = 256;
const SIGNATURE_MAGIC: &[u8] = b"MCPB_SIG_V1";
const SIGNATURE_END: &[u8] = b"MCPB_SIG_END";
const SIGNATURE_MAX_BYTES: usize = 1024 * 1024;

fn invalid_bundle() -> ConnectorError {
    ConnectorError::new(ConnectorErrorCode::McpBundleInvalidBundle)
}

fn digest_changed() -> ConnectorError {
    ConnectorError::new(ConnectorErrorCode::McpBundleDigestChanged)
}

fn runtime_missing() -> ConnectorError {
    ConnectorError::new(ConnectorErrorCode::McpBundleRuntimeMissing)
}

fn check_context(context: &RequestContext) -> Result<(), ConnectorError> {
    if context.cancellation().is_cancelled() {
        return Err(ConnectorError::cancelled());
    }
    if context.deadline() <= Instant::now() {
        return Err(ConnectorError::timeout());
    }
    Ok(())
}

fn elapsed_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn log_failure(
    bundle_id: Uuid,
    bytes: u64,
    entries: usize,
    phase: &'static str,
    started: Instant,
    error: &ConnectorError,
) {
    logging::warn!(
        bundle_id = %bundle_id,
        bytes = bytes,
        entries = entries,
        phase = phase,
        duration_ms = elapsed_millis(started),
        error.code = %error.code(),
        "connectors.mcp_bundle_operation_failed"
    );
}

fn valid_text(value: &str) -> bool {
    value.chars().count() <= MAX_TEXT_CHARS && !value.contains('\0')
}

fn valid_named_text(value: &str, limit: usize) -> bool {
    !value.is_empty() && value.chars().count() <= limit && !value.contains('\0')
}

fn valid_field_key(value: &str) -> bool {
    valid_named_text(value, MAX_FIELD_KEY_CHARS)
}

fn valid_env_name(value: &str) -> bool {
    if value.is_empty() || value.chars().count() > MAX_ENV_NAME_CHARS {
        return false;
    }
    let mut bytes = value.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn normalized_relative(value: &str, directory: bool) -> Option<String> {
    let mut path = value;
    while let Some(stripped) = path.strip_prefix("./") {
        path = stripped;
    }
    if directory && let Some(stripped) = path.strip_suffix('/') {
        path = stripped;
    }
    if path.is_empty()
        || path.chars().count() > MAX_PATH_CHARS
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.contains('\0')
    {
        return None;
    }
    let mut segments = Vec::new();
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        segments.push(segment);
    }
    Some(segments.join("/"))
}

fn relative_path_string(path: &Path) -> Result<String, ConnectorError> {
    let mut segments = Vec::new();
    for component in path.components() {
        let Component::Normal(value) = component else {
            return Err(invalid_bundle());
        };
        let value = value.to_str().ok_or_else(invalid_bundle)?;
        if normalized_relative(value, false).is_none() || value.contains('/') {
            return Err(invalid_bundle());
        }
        segments.push(value);
    }
    if segments.is_empty() {
        return Err(invalid_bundle());
    }
    Ok(segments.join("/"))
}

fn path_text(path: &Path) -> Result<&str, ConnectorError> {
    path.to_str().ok_or_else(invalid_bundle)
}

fn is_absolute_for(platform: McpBundlePlatform, path: &Path) -> bool {
    if path.is_absolute() {
        return true;
    }
    if platform != McpBundlePlatform::Win32 {
        return false;
    }
    let Some(text) = path.to_str() else {
        return false;
    };
    let bytes = text.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || text.starts_with("\\\\")
}

fn has_exe_suffix(value: &str) -> bool {
    value.to_ascii_lowercase().ends_with(".exe")
}

fn path_eq(platform: McpBundlePlatform, left: &str, right: &str) -> bool {
    if platform == McpBundlePlatform::Win32 {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

fn platform_separator(platform: McpBundlePlatform) -> &'static str {
    if platform == McpBundlePlatform::Win32 {
        "\\"
    } else {
        "/"
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathKind {
    File,
    Directory,
}

#[derive(Default)]
struct PathSet {
    kinds: HashMap<String, PathKind>,
    explicit: HashSet<String>,
}

impl PathSet {
    fn insert(&mut self, path: &str, directory: bool) -> bool {
        let key = path.to_lowercase();
        if !self.explicit.insert(key.clone()) {
            return false;
        }
        let mut current = String::new();
        let segments: Vec<&str> = path.split('/').collect();
        for segment in &segments[..segments.len().saturating_sub(1)] {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(segment);
            let ancestor = current.to_lowercase();
            match self.kinds.get(&ancestor) {
                Some(PathKind::File) => return false,
                Some(PathKind::Directory) => {}
                None => {
                    self.kinds.insert(ancestor, PathKind::Directory);
                }
            }
        }
        match self.kinds.get(&key) {
            Some(PathKind::File) => false,
            Some(PathKind::Directory) if directory => true,
            Some(PathKind::Directory) => false,
            None => {
                self.kinds.insert(
                    key,
                    if directory {
                        PathKind::Directory
                    } else {
                        PathKind::File
                    },
                );
                true
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum McpBundlePlatform {
    Darwin,
    Win32,
    Linux,
}

impl McpBundlePlatform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Darwin
        } else if cfg!(target_os = "windows") {
            Self::Win32
        } else {
            Self::Linux
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Darwin => "darwin",
            Self::Win32 => "win32",
            Self::Linux => "linux",
        }
    }

    fn from_name(value: &str) -> Option<Self> {
        match value {
            "darwin" => Some(Self::Darwin),
            "win32" => Some(Self::Win32),
            "linux" => Some(Self::Linux),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum McpBundleRuntimeKind {
    Node,
    Python,
    Uv,
}

impl McpBundleRuntimeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Python => "python",
            Self::Uv => "uv",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpBundleRuntime {
    kind: McpBundleRuntimeKind,
    version: String,
    path: PathBuf,
}

impl fmt::Debug for McpBundleRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleRuntime")
            .field("kind", &self.kind)
            .field("version", &self.version)
            .field("path", &"[redacted]")
            .finish()
    }
}

impl McpBundleRuntime {
    pub fn new(
        kind: McpBundleRuntimeKind,
        version: impl Into<String>,
        path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            kind,
            version: version.into(),
            path: path.into(),
        }
    }

    pub fn kind(&self) -> McpBundleRuntimeKind {
        self.kind
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn probe(
        kind: McpBundleRuntimeKind,
        path: impl AsRef<Path>,
    ) -> Result<Self, ConnectorError> {
        let started = Instant::now();
        let path = path.as_ref().to_path_buf();
        let result = probe_runtime(kind, &path).await;
        let status = match &result {
            Ok(_) => "success",
            Err(error) if error.kind() == ConnectorErrorCode::Timeout => "timeout",
            Err(_) => "failed",
        };
        let code = match &result {
            Ok(_) => "ok".to_owned(),
            Err(error) => error.code().to_string(),
        };
        logging::debug!(
            runtime = kind.as_str(),
            duration_ms = elapsed_millis(started),
            status = status,
            code = code,
            "connectors.mcp_bundle_runtime_probed"
        );
        result
    }
}

async fn probe_runtime(
    kind: McpBundleRuntimeKind,
    path: &Path,
) -> Result<McpBundleRuntime, ConnectorError> {
    if path.as_os_str().is_empty() || path.to_str().is_none() || !path.is_absolute() {
        return Err(runtime_missing());
    }
    let mut child = tokio::process::Command::new(path)
        .arg("--version")
        .env_clear()
        .envs(minimal_environment())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| runtime_missing())?;
    let stdout = child.stdout.take().ok_or_else(runtime_missing)?;
    let stderr = child.stderr.take().ok_or_else(runtime_missing)?;
    let version = match tokio::time::timeout(
        PROBE_TIMEOUT,
        collect_probe(&mut child, stdout, stderr),
    )
    .await
    {
        Ok(Ok(version)) => version,
        Ok(Err(error)) => return Err(error),
        Err(_) => {
            if let Err(_error) = child.kill().await {
                logging::debug!(
                    error.code = %ConnectorErrorCode::McpBundleRuntimeMissing.code(),
                    status = "failed",
                    "connectors.mcp_bundle_runtime_probe_cleanup_failed"
                );
            }
            match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
                Ok(Ok(_)) | Ok(Err(_)) | Err(_) => {}
            }
            return Err(ConnectorError::timeout());
        }
    };
    Ok(McpBundleRuntime::new(kind, version, path.to_path_buf()))
}

async fn collect_probe(
    child: &mut tokio::process::Child,
    stdout: tokio::process::ChildStdout,
    stderr: tokio::process::ChildStderr,
) -> Result<String, ConnectorError> {
    let (stdout, stderr) = tokio::join!(read_probe_output(stdout), read_probe_output(stderr));
    let status = child.wait().await.map_err(|_| runtime_missing())?;
    if !status.success() {
        return Err(runtime_missing());
    }
    let output = stdout?;
    let errors = stderr?;
    probe_version(&String::from_utf8_lossy(&output))
        .or_else(|| probe_version(&String::from_utf8_lossy(&errors)))
        .ok_or_else(runtime_missing)
}

async fn read_probe_output(mut reader: impl AsyncRead + Unpin) -> Result<Vec<u8>, ConnectorError> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 64];
    loop {
        let read = reader
            .read(&mut buffer)
            .await
            .map_err(|_| runtime_missing())?;
        if read == 0 {
            break;
        }
        let remaining = PROBE_OUTPUT_LIMIT.saturating_sub(data.len());
        if remaining > 0 {
            data.extend_from_slice(&buffer[..read.min(remaining)]);
        }
    }
    Ok(data)
}

fn probe_version(output: &str) -> Option<String> {
    for token in output.split_whitespace() {
        let token = token.trim_matches(|character: char| {
            !(character.is_ascii_alphanumeric() || character == '.' || character == 'v')
        });
        if parse_version(token).is_some() {
            return Some(token.to_owned());
        }
    }
    None
}

#[derive(Clone)]
#[non_exhaustive]
pub struct McpBundleEnvironment {
    platform: McpBundlePlatform,
    home: Option<PathBuf>,
    desktop: Option<PathBuf>,
    documents: Option<PathBuf>,
    downloads: Option<PathBuf>,
    runtimes: BTreeMap<McpBundleRuntimeKind, McpBundleRuntime>,
}

impl McpBundleEnvironment {
    pub fn new(platform: McpBundlePlatform) -> Self {
        Self {
            platform,
            home: None,
            desktop: None,
            documents: None,
            downloads: None,
            runtimes: BTreeMap::new(),
        }
    }

    pub fn with_home(mut self, path: impl Into<PathBuf>) -> Self {
        self.home = Some(path.into());
        self
    }

    pub fn with_desktop(mut self, path: impl Into<PathBuf>) -> Self {
        self.desktop = Some(path.into());
        self
    }

    pub fn with_documents(mut self, path: impl Into<PathBuf>) -> Self {
        self.documents = Some(path.into());
        self
    }

    pub fn with_downloads(mut self, path: impl Into<PathBuf>) -> Self {
        self.downloads = Some(path.into());
        self
    }

    pub fn with_runtime(mut self, runtime: McpBundleRuntime) -> Self {
        self.runtimes.insert(runtime.kind(), runtime);
        self
    }

    pub fn platform(&self) -> McpBundlePlatform {
        self.platform
    }

    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    pub fn desktop(&self) -> Option<&Path> {
        self.desktop.as_deref()
    }

    pub fn documents(&self) -> Option<&Path> {
        self.documents.as_deref()
    }

    pub fn downloads(&self) -> Option<&Path> {
        self.downloads.as_deref()
    }

    pub fn runtime(&self, kind: McpBundleRuntimeKind) -> Option<&McpBundleRuntime> {
        self.runtimes.get(&kind)
    }
}

impl fmt::Debug for McpBundleEnvironment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleEnvironment")
            .field("platform", &self.platform)
            .field("home", &self.home.is_some())
            .field("desktop", &self.desktop.is_some())
            .field("documents", &self.documents.is_some())
            .field("downloads", &self.downloads.is_some())
            .field("runtimes", &self.runtimes.len())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McpBundleServerType {
    Node,
    Python,
    Binary,
    Uv,
}

impl McpBundleServerType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Python => "python",
            Self::Binary => "binary",
            Self::Uv => "uv",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpBundlePlatformStatus {
    Supported,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpBundleRuntimeStatus {
    NotRequired,
    Available,
    Missing,
    VersionMismatch,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McpBundleFieldType {
    String,
    Number,
    Boolean,
    Directory,
    File,
}

#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum McpBundleValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    Texts(Vec<String>),
    Paths(Vec<PathBuf>),
}

impl fmt::Debug for McpBundleValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(value) => formatter
                .debug_struct("Text")
                .field("chars", &value.chars().count())
                .finish(),
            Self::Number(_) => formatter.write_str("Number([redacted])"),
            Self::Boolean(_) => formatter.write_str("Boolean([redacted])"),
            Self::Texts(values) => formatter
                .debug_struct("Texts")
                .field("items", &values.len())
                .finish(),
            Self::Paths(values) => formatter
                .debug_struct("Paths")
                .field("items", &values.len())
                .finish(),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct McpBundleValues {
    values: BTreeMap<String, McpBundleValue>,
}

impl McpBundleValues {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_value(mut self, key: impl Into<String>, value: McpBundleValue) -> Self {
        self.values.insert(key.into(), value);
        self
    }

    pub fn insert(
        &mut self,
        key: impl Into<String>,
        value: McpBundleValue,
    ) -> Option<McpBundleValue> {
        self.values.insert(key.into(), value)
    }

    pub fn get(&self, key: &str) -> Option<&McpBundleValue> {
        self.values.get(key)
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }
}

impl fmt::Debug for McpBundleValues {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleValues")
            .field("values", &self.values.len())
            .finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct McpBundleDigest([u8; 32]);

impl McpBundleDigest {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest = hasher.finalize();
        let mut value = [0u8; 32];
        value.copy_from_slice(&digest);
        Self(value)
    }

    pub fn from_sha256(value: [u8; 32]) -> Self {
        Self(value)
    }

    pub fn from_hex(value: &str) -> Result<Self, ConnectorError> {
        let decoded = hex::decode(value).map_err(|_| ConnectorError::invalid_request())?;
        let bytes: [u8; 32] = decoded
            .as_slice()
            .try_into()
            .map_err(|_| ConnectorError::invalid_request())?;
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for McpBundleDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for McpBundleDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("McpBundleDigest")
            .field(&self.to_hex())
            .finish()
    }
}

impl Serialize for McpBundleDigest {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for McpBundleDigest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::from_hex(&value).map_err(|_| D::Error::custom("invalid SHA-256 digest"))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpBundleSignatureStatus {
    #[default]
    Unsigned,
    PresentUnverified {
        block_sha256: McpBundleDigest,
    },
    Malformed,
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn signature_status(bytes: &[u8]) -> McpBundleSignatureStatus {
    if !bytes.ends_with(SIGNATURE_END) {
        return McpBundleSignatureStatus::Unsigned;
    }
    let limit = bytes.len() - SIGNATURE_END.len();
    let mut offset = 0;
    while offset < limit {
        let Some(relative) = find_bytes(&bytes[offset..limit], SIGNATURE_MAGIC) else {
            break;
        };
        let start = offset + relative;
        let length_start = start + SIGNATURE_MAGIC.len();
        if let Some(length_bytes) = bytes.get(length_start..length_start + 4) {
            let length = u32::from_le_bytes([
                length_bytes[0],
                length_bytes[1],
                length_bytes[2],
                length_bytes[3],
            ]) as usize;
            let content_start = length_start + 4;
            if length > 0
                && length <= SIGNATURE_MAX_BYTES
                && content_start
                    .checked_add(length)
                    .is_some_and(|end| end + SIGNATURE_END.len() == bytes.len())
            {
                return McpBundleSignatureStatus::PresentUnverified {
                    block_sha256: McpBundleDigest::from_bytes(&bytes[start..]),
                };
            }
        }
        offset = start + 1;
    }
    McpBundleSignatureStatus::Malformed
}

fn signature_value(status: &McpBundleSignatureStatus) -> Value {
    match status {
        McpBundleSignatureStatus::Unsigned => Value::String("unsigned".to_owned()),
        McpBundleSignatureStatus::Malformed => Value::String("malformed".to_owned()),
        McpBundleSignatureStatus::PresentUnverified { block_sha256 } => {
            let mut map = Map::new();
            map.insert(
                "status".to_owned(),
                Value::String("present_unverified".to_owned()),
            );
            map.insert(
                "block_sha256".to_owned(),
                Value::String(block_sha256.to_hex()),
            );
            Value::Object(map)
        }
    }
}

fn signature_from_value(value: Value) -> Result<McpBundleSignatureStatus, ConnectorError> {
    match value {
        Value::String(value) if value == "unsigned" => Ok(McpBundleSignatureStatus::Unsigned),
        Value::String(value) if value == "malformed" => Ok(McpBundleSignatureStatus::Malformed),
        Value::Object(mut map) => {
            let status = map
                .remove("status")
                .and_then(|value| value.as_str().map(str::to_owned))
                .ok_or_else(ConnectorError::invalid_request)?;
            if status != "present_unverified" {
                return Err(ConnectorError::invalid_request());
            }
            let digest = map
                .remove("block_sha256")
                .and_then(|value| value.as_str().map(str::to_owned))
                .ok_or_else(ConnectorError::invalid_request)?;
            if !map.is_empty() {
                return Err(ConnectorError::invalid_request());
            }
            Ok(McpBundleSignatureStatus::PresentUnverified {
                block_sha256: McpBundleDigest::from_hex(&digest)?,
            })
        }
        _ => Err(ConnectorError::invalid_request()),
    }
}

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpBundleTreeEntry {
    path: String,
    digest: McpBundleDigest,
    executable: bool,
}

impl McpBundleTreeEntry {
    pub fn new(
        path: impl Into<String>,
        digest: McpBundleDigest,
        executable: bool,
    ) -> Result<Self, ConnectorError> {
        let path = path.into();
        if normalized_relative(&path, false).as_deref() != Some(path.as_str()) {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            path,
            digest,
            executable,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn digest(&self) -> &McpBundleDigest {
        &self.digest
    }

    pub fn executable(&self) -> bool {
        self.executable
    }
}

impl fmt::Debug for McpBundleTreeEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleTreeEntry")
            .field("path", &self.path)
            .field("digest", &self.digest)
            .field("executable", &self.executable)
            .finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct McpBundleTreeDigest([u8; 32]);

impl McpBundleTreeDigest {
    pub fn from_entries(entries: &[McpBundleTreeEntry]) -> Result<Self, ConnectorError> {
        if entries.len() > MAX_ENTRIES {
            return Err(ConnectorError::too_large());
        }
        let mut paths = PathSet::default();
        for entry in entries {
            if normalized_relative(&entry.path, false).as_deref() != Some(entry.path.as_str()) {
                return Err(ConnectorError::invalid_request());
            }
            if !paths.insert(&entry.path, false) {
                return Err(ConnectorError::invalid_request());
            }
        }
        let mut sorted: Vec<&McpBundleTreeEntry> = entries.iter().collect();
        sorted.sort_by(|left, right| left.path.as_bytes().cmp(right.path.as_bytes()));
        let mut hasher = Sha256::new();
        for entry in sorted {
            let length =
                u32::try_from(entry.path.len()).map_err(|_| ConnectorError::too_large())?;
            hasher.update(length.to_be_bytes());
            hasher.update(entry.path.as_bytes());
            hasher.update(entry.digest.as_bytes());
            hasher.update([u8::from(entry.executable)]);
        }
        let digest = hasher.finalize();
        let mut value = [0u8; 32];
        value.copy_from_slice(&digest);
        Ok(Self(value))
    }

    pub fn from_sha256(value: [u8; 32]) -> Self {
        Self(value)
    }

    pub fn from_hex(value: &str) -> Result<Self, ConnectorError> {
        let decoded = hex::decode(value).map_err(|_| ConnectorError::invalid_request())?;
        let bytes: [u8; 32] = decoded
            .as_slice()
            .try_into()
            .map_err(|_| ConnectorError::invalid_request())?;
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for McpBundleTreeDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_hex())
    }
}

impl fmt::Debug for McpBundleTreeDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("McpBundleTreeDigest")
            .field(&self.to_hex())
            .finish()
    }
}

impl Serialize for McpBundleTreeDigest {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for McpBundleTreeDigest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::from_hex(&value).map_err(|_| D::Error::custom("invalid SHA-256 tree digest"))
    }
}

#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct McpBundleField {
    key: String,
    kind: McpBundleFieldType,
    title: String,
    description: Option<String>,
    required: bool,
    default: Option<McpBundleValue>,
    sensitive: bool,
    multiple: bool,
    min: Option<f64>,
    max: Option<f64>,
}

impl McpBundleField {
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn kind(&self) -> McpBundleFieldType {
        self.kind
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn required(&self) -> bool {
        self.required
    }

    pub fn default(&self) -> Option<&McpBundleValue> {
        self.default.as_ref()
    }

    pub fn sensitive(&self) -> bool {
        self.sensitive
    }

    pub fn multiple(&self) -> bool {
        self.multiple
    }

    pub fn min(&self) -> Option<f64> {
        self.min
    }

    pub fn max(&self) -> Option<f64> {
        self.max
    }
}

impl fmt::Debug for McpBundleField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleField")
            .field("key", &self.key)
            .field("kind", &self.kind)
            .field("required", &self.required)
            .field("sensitive", &self.sensitive)
            .field("multiple", &self.multiple)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpBundleToolPreview {
    name: String,
    title: Option<String>,
    description: Option<String>,
}

impl McpBundleToolPreview {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
}

impl fmt::Debug for McpBundleToolPreview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleToolPreview")
            .field("name", &self.name)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpBundlePromptPreview {
    name: String,
    title: Option<String>,
    description: Option<String>,
}

impl McpBundlePromptPreview {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
}

impl fmt::Debug for McpBundlePromptPreview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundlePromptPreview")
            .field("name", &self.name)
            .finish()
    }
}

#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct McpBundlePreview {
    format_version: String,
    name: String,
    display_name: String,
    version: String,
    description: String,
    author: String,
    server_type: McpBundleServerType,
    entry_point: String,
    platforms: Vec<McpBundlePlatform>,
    runtimes: BTreeMap<String, String>,
    platform_status: McpBundlePlatformStatus,
    runtime_status: McpBundleRuntimeStatus,
    fields: Vec<McpBundleField>,
    icon: Option<String>,
    tools: Vec<McpBundleToolPreview>,
    prompts: Vec<McpBundlePromptPreview>,
    digest: McpBundleDigest,
    signature: McpBundleSignatureStatus,
    archive_size: u64,
    unpacked_size: u64,
    entry_count: usize,
}

impl McpBundlePreview {
    pub fn format_version(&self) -> &str {
        &self.format_version
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn author(&self) -> &str {
        &self.author
    }

    pub fn server_type(&self) -> McpBundleServerType {
        self.server_type
    }

    pub fn entry_point(&self) -> &str {
        &self.entry_point
    }

    pub fn platforms(&self) -> &[McpBundlePlatform] {
        &self.platforms
    }

    pub fn runtimes(&self) -> &BTreeMap<String, String> {
        &self.runtimes
    }

    pub fn platform_status(&self) -> McpBundlePlatformStatus {
        self.platform_status
    }

    pub fn runtime_status(&self) -> McpBundleRuntimeStatus {
        self.runtime_status
    }

    pub fn fields(&self) -> &[McpBundleField] {
        &self.fields
    }

    pub fn icon(&self) -> Option<&str> {
        self.icon.as_deref()
    }

    pub fn tools(&self) -> &[McpBundleToolPreview] {
        &self.tools
    }

    pub fn prompts(&self) -> &[McpBundlePromptPreview] {
        &self.prompts
    }

    pub fn digest(&self) -> &McpBundleDigest {
        &self.digest
    }

    pub fn signature(&self) -> &McpBundleSignatureStatus {
        &self.signature
    }

    pub fn archive_size(&self) -> u64 {
        self.archive_size
    }

    pub fn unpacked_size(&self) -> u64 {
        self.unpacked_size
    }

    pub fn entry_count(&self) -> usize {
        self.entry_count
    }
}

impl fmt::Debug for McpBundlePreview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundlePreview")
            .field("name", &self.name)
            .field("display_name", &self.display_name)
            .field("version", &self.version)
            .field("server_type", &self.server_type)
            .field("fields", &self.fields.len())
            .field("digest", &self.digest)
            .field("signature", &self.signature)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpBundleDestination {
    bundle_id: Uuid,
    directory: PathBuf,
}

impl McpBundleDestination {
    pub fn new(bundle_id: Uuid, directory: impl Into<PathBuf>) -> Result<Self, ConnectorError> {
        let directory = directory.into();
        if !directory.is_absolute() {
            return Err(ConnectorError::invalid_request());
        }
        if directory
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(ConnectorError::invalid_request());
        }
        let Some(text) = directory.to_str() else {
            return Err(ConnectorError::invalid_request());
        };
        if text.contains('\0') {
            return Err(ConnectorError::invalid_request());
        }
        let Some(last) = directory.file_name().and_then(|name| name.to_str()) else {
            return Err(ConnectorError::invalid_request());
        };
        if Uuid::parse_str(last).ok() != Some(bundle_id) {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            bundle_id,
            directory,
        })
    }

    pub fn bundle_id(&self) -> Uuid {
        self.bundle_id
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }
}

impl fmt::Debug for McpBundleDestination {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleDestination")
            .field("bundle_id", &self.bundle_id)
            .field("directory", &"[redacted]")
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct McpBundlePublication {
    bundle_id: Uuid,
    directory_identity: String,
    directory: PathBuf,
    entry: String,
    tree_digest: McpBundleTreeDigest,
    entry_executable: bool,
}

impl McpBundlePublication {
    pub fn new(
        bundle_id: Uuid,
        directory_identity: impl Into<String>,
        directory: impl Into<PathBuf>,
        entry: impl Into<String>,
        tree_digest: McpBundleTreeDigest,
    ) -> Result<Self, ConnectorError> {
        let directory_identity = directory_identity.into();
        if !valid_named_text(&directory_identity, MAX_IDENTITY_CHARS) {
            return Err(ConnectorError::invalid_request());
        }
        let directory = directory.into();
        if !directory.is_absolute()
            || directory
                .components()
                .any(|component| matches!(component, Component::ParentDir))
            || directory.to_str().is_none_or(|value| value.contains('\0'))
        {
            return Err(ConnectorError::invalid_request());
        }
        let entry = entry.into();
        if normalized_relative(&entry, false).as_deref() != Some(entry.as_str()) {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            bundle_id,
            directory_identity,
            directory,
            entry,
            tree_digest,
            entry_executable: false,
        })
    }

    pub fn with_entry_executable(mut self, executable: bool) -> Self {
        self.entry_executable = executable;
        self
    }

    pub fn bundle_id(&self) -> Uuid {
        self.bundle_id
    }

    pub fn directory_identity(&self) -> &str {
        &self.directory_identity
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn entry(&self) -> &str {
        &self.entry
    }

    pub fn tree_digest(&self) -> &McpBundleTreeDigest {
        &self.tree_digest
    }

    pub fn entry_executable(&self) -> bool {
        self.entry_executable
    }
}

impl fmt::Debug for McpBundlePublication {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundlePublication")
            .field("bundle_id", &self.bundle_id)
            .field("directory_identity", &"[redacted]")
            .field("directory", &"[redacted]")
            .field("entry", &self.entry)
            .field("entry_executable", &self.entry_executable)
            .finish()
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct McpBundleInstallPlan {
    bundle_id: Uuid,
    platform: McpBundlePlatform,
    server_type: McpBundleServerType,
    name: String,
    display_name: String,
    version: String,
    format_version: String,
    directory: PathBuf,
    archive_digest: McpBundleDigest,
    signature: McpBundleSignatureStatus,
    manifest_digest: McpBundleDigest,
    tree_digest: McpBundleTreeDigest,
    executable_entries: Vec<String>,
    entry_point: String,
    executable: bool,
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    archive_size: u64,
    entry_count: usize,
}

impl McpBundleInstallPlan {
    pub fn bundle_id(&self) -> Uuid {
        self.bundle_id
    }

    pub fn server_type(&self) -> McpBundleServerType {
        self.server_type
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn format_version(&self) -> &str {
        &self.format_version
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn cwd(&self) -> &Path {
        &self.directory
    }

    pub fn archive_digest(&self) -> &McpBundleDigest {
        &self.archive_digest
    }

    pub fn signature(&self) -> &McpBundleSignatureStatus {
        &self.signature
    }

    pub fn manifest_digest(&self) -> &McpBundleDigest {
        &self.manifest_digest
    }

    pub fn tree_digest(&self) -> &McpBundleTreeDigest {
        &self.tree_digest
    }

    pub fn executable_entries(&self) -> &[String] {
        &self.executable_entries
    }

    pub fn entry_point(&self) -> &str {
        &self.entry_point
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    pub fn archive_size(&self) -> u64 {
        self.archive_size
    }

    pub fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub fn resolve_config(
        &self,
        published: &McpBundlePublication,
    ) -> Result<McpServerDraft, ConnectorError> {
        if published.bundle_id != self.bundle_id
            || published.directory != self.directory
            || published.directory_identity.is_empty()
            || published.entry != self.entry_point
        {
            return Err(invalid_bundle());
        }
        if published.tree_digest != self.tree_digest {
            return Err(digest_changed());
        }
        if self.executable {
            if self.platform == McpBundlePlatform::Win32 {
                if !has_exe_suffix(&published.entry) {
                    return Err(invalid_bundle());
                }
            } else if !published.entry_executable {
                return Err(invalid_bundle());
            }
        }
        let command = if self.server_type == McpBundleServerType::Binary || self.executable {
            let path = published.directory.join(&published.entry);
            path_text(&path)?.to_owned()
        } else {
            self.command.clone()
        };
        let transport = McpTransport::stdio(command)
            .with_args(self.args.clone())
            .with_env(self.env.clone())
            .with_cwd(published.directory.clone());
        Ok(McpServerDraft::new(self.display_name.clone(), transport).with_enabled(true))
    }
}

impl fmt::Debug for McpBundleInstallPlan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleInstallPlan")
            .field("bundle_id", &self.bundle_id)
            .field("server_type", &self.server_type)
            .field("name", &self.name)
            .field("directory", &"[redacted]")
            .field("archive_digest", &self.archive_digest)
            .field("signature", &self.signature)
            .field("tree_digest", &self.tree_digest)
            .field("executable_entries", &self.executable_entries.len())
            .field("args", &self.args.len())
            .field("env", &self.env.len())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum McpBundleState {
    PendingPublication,
    Available,
    PendingRemoval,
}

impl McpBundleState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PendingPublication => "pending_publication",
            Self::Available => "available",
            Self::PendingRemoval => "pending_removal",
        }
    }

    fn from_name(value: &str) -> Option<Self> {
        match value {
            "pending_publication" => Some(Self::PendingPublication),
            "available" => Some(Self::Available),
            "pending_removal" => Some(Self::PendingRemoval),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct McpBundleRecord {
    bundle_id: Uuid,
    server_id: crate::mcp::McpServerId,
    digest: McpBundleDigest,
    manifest_digest: McpBundleDigest,
    tree_digest: McpBundleTreeDigest,
    directory: String,
    directory_identity: Option<String>,
    state: McpBundleState,
    signature: McpBundleSignatureStatus,
    name: String,
    version: String,
    unknown: Map<String, Value>,
}

impl McpBundleRecord {
    pub fn new(
        plan: &McpBundleInstallPlan,
        server_id: crate::mcp::McpServerId,
        directory: impl Into<String>,
    ) -> Result<Self, ConnectorError> {
        let directory = directory.into();
        if normalized_relative(&directory, false).as_deref() != Some(directory.as_str()) {
            return Err(ConnectorError::invalid_request());
        }
        let Some(last) = directory.rsplit('/').next() else {
            return Err(ConnectorError::invalid_request());
        };
        if Uuid::parse_str(last).ok() != Some(plan.bundle_id) {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            bundle_id: plan.bundle_id,
            server_id,
            digest: plan.archive_digest,
            manifest_digest: plan.manifest_digest,
            tree_digest: plan.tree_digest,
            directory,
            directory_identity: None,
            state: McpBundleState::PendingPublication,
            signature: plan.signature().clone(),
            name: plan.name.clone(),
            version: plan.version.clone(),
            unknown: Map::new(),
        })
    }

    pub fn mark_available(
        mut self,
        directory_identity: impl Into<String>,
    ) -> Result<Self, ConnectorError> {
        if self.state != McpBundleState::PendingPublication {
            return Err(ConnectorError::conflict());
        }
        let directory_identity = directory_identity.into();
        if !valid_named_text(&directory_identity, MAX_IDENTITY_CHARS) {
            return Err(ConnectorError::invalid_request());
        }
        self.directory_identity = Some(directory_identity);
        self.state = McpBundleState::Available;
        Ok(self)
    }

    pub fn mark_pending_removal(mut self) -> Result<Self, ConnectorError> {
        if self.state != McpBundleState::Available {
            return Err(ConnectorError::conflict());
        }
        self.state = McpBundleState::PendingRemoval;
        Ok(self)
    }

    pub fn bundle_id(&self) -> Uuid {
        self.bundle_id
    }

    pub fn server_id(&self) -> crate::mcp::McpServerId {
        self.server_id
    }

    pub fn digest(&self) -> &McpBundleDigest {
        &self.digest
    }

    pub fn manifest_digest(&self) -> &McpBundleDigest {
        &self.manifest_digest
    }

    pub fn tree_digest(&self) -> &McpBundleTreeDigest {
        &self.tree_digest
    }

    pub fn directory(&self) -> &str {
        &self.directory
    }

    pub fn directory_identity(&self) -> Option<&str> {
        self.directory_identity.as_deref()
    }

    pub fn state(&self) -> McpBundleState {
        self.state
    }

    pub fn signature(&self) -> &McpBundleSignatureStatus {
        &self.signature
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn unknown(&self) -> &Map<String, Value> {
        &self.unknown
    }

    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "bundle_id".to_owned(),
            Value::String(self.bundle_id.to_string()),
        );
        map.insert(
            "server_id".to_owned(),
            Value::String(self.server_id.as_uuid().to_string()),
        );
        map.insert("digest".to_owned(), Value::String(self.digest.to_hex()));
        map.insert(
            "manifest_digest".to_owned(),
            Value::String(self.manifest_digest.to_hex()),
        );
        map.insert(
            "tree_digest".to_owned(),
            Value::String(self.tree_digest.to_hex()),
        );
        map.insert(
            "directory".to_owned(),
            Value::String(self.directory.clone()),
        );
        if let Some(directory_identity) = &self.directory_identity {
            map.insert(
                "directory_identity".to_owned(),
                Value::String(directory_identity.clone()),
            );
        }
        map.insert(
            "state".to_owned(),
            Value::String(self.state.as_str().to_owned()),
        );
        map.insert("signature".to_owned(), signature_value(&self.signature));
        map.insert("name".to_owned(), Value::String(self.name.clone()));
        map.insert("version".to_owned(), Value::String(self.version.clone()));
        for (key, value) in &self.unknown {
            if !map.contains_key(key) {
                map.insert(key.clone(), value.clone());
            }
        }
        Value::Object(map)
    }

    fn from_value(value: Value) -> Result<Self, ConnectorError> {
        let Value::Object(mut object) = value else {
            return Err(ConnectorError::invalid_request());
        };
        let bundle_id = object
            .remove("bundle_id")
            .and_then(|value| value.as_str().map(str::to_owned))
            .and_then(|value| Uuid::parse_str(&value).ok())
            .ok_or_else(ConnectorError::invalid_request)?;
        let server_id = object
            .remove("server_id")
            .and_then(|value| value.as_str().map(str::to_owned))
            .and_then(|value| Uuid::parse_str(&value).ok())
            .ok_or_else(ConnectorError::invalid_request)?;
        let digest = object
            .remove("digest")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(ConnectorError::invalid_request)?;
        let digest = McpBundleDigest::from_hex(&digest)?;
        let manifest_digest = object
            .remove("manifest_digest")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(ConnectorError::invalid_request)?;
        let manifest_digest = McpBundleDigest::from_hex(&manifest_digest)?;
        let tree_digest = object
            .remove("tree_digest")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(ConnectorError::invalid_request)?;
        let tree_digest = McpBundleTreeDigest::from_hex(&tree_digest)?;
        let directory = object
            .remove("directory")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(ConnectorError::invalid_request)?;
        if normalized_relative(&directory, false).as_deref() != Some(directory.as_str()) {
            return Err(ConnectorError::invalid_request());
        }
        let Some(last) = directory.rsplit('/').next() else {
            return Err(ConnectorError::invalid_request());
        };
        if Uuid::parse_str(last).ok() != Some(bundle_id) {
            return Err(ConnectorError::invalid_request());
        }
        let directory_identity = match object.remove("directory_identity") {
            Some(Value::String(value)) => Some(value),
            Some(Value::Null) | None => None,
            Some(_) => return Err(ConnectorError::invalid_request()),
        };
        if directory_identity
            .as_ref()
            .is_some_and(|value| !valid_named_text(value, MAX_IDENTITY_CHARS))
        {
            return Err(ConnectorError::invalid_request());
        }
        let state = object
            .remove("state")
            .and_then(|value| value.as_str().and_then(McpBundleState::from_name))
            .ok_or_else(ConnectorError::invalid_request)?;
        let signature = match object.remove("signature") {
            Some(value) => signature_from_value(value)?,
            None => McpBundleSignatureStatus::Unsigned,
        };
        let name = object
            .remove("name")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(ConnectorError::invalid_request)?;
        if !valid_named_text(&name, MAX_NAME_CHARS) {
            return Err(ConnectorError::invalid_request());
        }
        let version = object
            .remove("version")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(ConnectorError::invalid_request)?;
        if !valid_named_text(&version, MAX_NAME_CHARS) {
            return Err(ConnectorError::invalid_request());
        }
        if state != McpBundleState::PendingPublication && directory_identity.is_none() {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            bundle_id,
            server_id: crate::mcp::McpServerId::from_uuid(server_id),
            digest,
            manifest_digest,
            tree_digest,
            directory,
            directory_identity,
            state,
            signature,
            name,
            version,
            unknown: object,
        })
    }
}

impl fmt::Debug for McpBundleRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpBundleRecord")
            .field("bundle_id", &self.bundle_id)
            .field("server_id", &self.server_id)
            .field("state", &self.state)
            .field("signature", &self.signature)
            .field("name", &self.name)
            .field("unknown", &self.unknown.len())
            .finish()
    }
}

impl Serialize for McpBundleRecord {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.to_value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for McpBundleRecord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(value).map_err(D::Error::custom)
    }
}

#[derive(Deserialize)]
struct RawManifest {
    manifest_version: Option<String>,
    dxt_version: Option<String>,
    name: String,
    display_name: Option<String>,
    version: String,
    description: String,
    author: RawAuthor,
    server: RawServer,
    compatibility: Option<RawCompatibility>,
    user_config: Option<BTreeMap<String, RawUserField>>,
    icon: Option<String>,
    tools: Option<Vec<RawTool>>,
    prompts: Option<Vec<RawPrompt>>,
}

#[derive(Deserialize)]
struct RawAuthor {
    name: String,
}

#[derive(Deserialize)]
struct RawServer {
    #[serde(rename = "type")]
    kind: String,
    entry_point: String,
    mcp_config: Option<RawMcpConfig>,
}

#[derive(Deserialize)]
struct RawMcpConfig {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    platform_overrides: BTreeMap<String, RawOverride>,
}

#[derive(Deserialize)]
struct RawOverride {
    command: Option<String>,
    args: Option<Vec<String>>,
    env: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct RawCompatibility {
    platforms: Option<Vec<String>>,
    runtimes: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct RawUserField {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    description: Option<String>,
    required: Option<bool>,
    default: Option<Value>,
    sensitive: Option<bool>,
    multiple: Option<bool>,
    min: Option<f64>,
    max: Option<f64>,
}

#[derive(Deserialize)]
struct RawTool {
    name: String,
    title: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct RawPrompt {
    name: String,
    title: Option<String>,
    description: Option<String>,
}

struct FieldSpec {
    key: String,
    kind: McpBundleFieldType,
    title: String,
    description: Option<String>,
    required: bool,
    default: Option<Value>,
    sensitive: bool,
    multiple: bool,
    min: Option<f64>,
    max: Option<f64>,
}

impl FieldSpec {
    fn to_public(
        &self,
        environment: &McpBundleEnvironment,
    ) -> Result<McpBundleField, ConnectorError> {
        let default = match &self.default {
            None => None,
            Some(Value::String(value)) => Some(McpBundleValue::Text(expand_default_text(
                value,
                environment,
                false,
            )?)),
            Some(Value::Number(value)) => Some(McpBundleValue::Number(
                value.as_f64().ok_or_else(invalid_bundle)?,
            )),
            Some(Value::Bool(value)) => Some(McpBundleValue::Boolean(*value)),
            Some(Value::Array(values)) => {
                let mut texts = Vec::with_capacity(values.len());
                for value in values {
                    let value = value.as_str().ok_or_else(invalid_bundle)?;
                    texts.push(expand_default_text(value, environment, false)?);
                }
                Some(McpBundleValue::Texts(texts))
            }
            Some(_) => return Err(invalid_bundle()),
        };
        Ok(McpBundleField {
            key: self.key.clone(),
            kind: self.kind,
            title: self.title.clone(),
            description: self.description.clone(),
            required: self.required,
            default,
            sensitive: self.sensitive,
            multiple: self.multiple,
            min: self.min,
            max: self.max,
        })
    }
}

struct ManifestOverride {
    command: Option<String>,
    args: Option<Vec<String>>,
    env: Option<BTreeMap<String, String>>,
}

struct ManifestConfig {
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    overrides: BTreeMap<McpBundlePlatform, ManifestOverride>,
}

struct SelectedConfig {
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
}

type ResolvedConfig = (String, Vec<String>, BTreeMap<String, String>);

impl ManifestConfig {
    fn selected(&self, platform: McpBundlePlatform) -> SelectedConfig {
        match self.overrides.get(&platform) {
            Some(over) => self.merge(over),
            None => SelectedConfig {
                command: self.command.clone(),
                args: self.args.clone(),
                env: self.env.clone(),
            },
        }
    }

    fn merge(&self, over: &ManifestOverride) -> SelectedConfig {
        let mut env = self.env.clone();
        if let Some(extra) = &over.env {
            env.extend(
                extra
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        SelectedConfig {
            command: over.command.clone().unwrap_or_else(|| self.command.clone()),
            args: over.args.clone().unwrap_or_else(|| self.args.clone()),
            env,
        }
    }
}

struct ParsedManifest {
    format_version: String,
    server_type: McpBundleServerType,
    entry_point: String,
    config: ManifestConfig,
    fields: BTreeMap<String, FieldSpec>,
}

struct ParsedBundle {
    preview: McpBundlePreview,
    manifest: ParsedManifest,
    manifest_digest: McpBundleDigest,
    tree: Vec<McpBundleTreeEntry>,
}

struct ArchiveContents {
    archive_digest: McpBundleDigest,
    archive_size: u64,
    unpacked_size: u64,
    entry_count: usize,
    manifest: Vec<u8>,
    manifest_digest: McpBundleDigest,
    tree: Vec<McpBundleTreeEntry>,
}

struct ResolvedValue {
    items: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlaceholderContext {
    Command,
    Argument,
    Environment,
}

enum VarValue<'a> {
    Scalar(&'a str),
    Multi(&'a [String]),
}

struct TemplateResolver<'a> {
    dirname: Option<&'a str>,
    home: Option<&'a str>,
    desktop: Option<&'a str>,
    documents: Option<&'a str>,
    downloads: Option<&'a str>,
    separator: &'a str,
    fields: &'a BTreeMap<String, FieldSpec>,
    values: Option<&'a BTreeMap<String, ResolvedValue>>,
    strict: bool,
}

impl<'a> TemplateResolver<'a> {
    fn user_field(&self, key: &str) -> Option<&'a FieldSpec> {
        key.strip_prefix("user_config.")
            .and_then(|field| self.fields.get(field))
    }

    fn scalar_value(&self, key: &str) -> &'a str {
        match self.values {
            Some(values) => values
                .get(key)
                .and_then(|value| value.items.first())
                .map(String::as_str)
                .unwrap_or(""),
            None => "value",
        }
    }

    fn multi_items(&self, key: &str) -> &'a [String] {
        match self.values {
            Some(values) => values
                .get(key)
                .map(|value| value.items.as_slice())
                .unwrap_or(&[]),
            None => &[],
        }
    }

    fn directory(&self, value: Option<&'a str>) -> Result<Option<VarValue<'a>>, ConnectorError> {
        match value {
            Some(value) => Ok(Some(VarValue::Scalar(value))),
            None if self.strict => Err(ConnectorError::invalid_request()),
            None => Ok(Some(VarValue::Scalar(""))),
        }
    }

    fn lookup(&self, key: &str) -> Result<Option<VarValue<'a>>, ConnectorError> {
        match key {
            "__dirname" => Ok(self.dirname.map(VarValue::Scalar)),
            "HOME" => self.directory(self.home),
            "DESKTOP" => self.directory(self.desktop),
            "DOCUMENTS" => self.directory(self.documents),
            "DOWNLOADS" => self.directory(self.downloads),
            "pathSeparator" | "/" => Ok(Some(VarValue::Scalar(self.separator))),
            _ => {
                let Some(field) = self.user_field(key) else {
                    return Ok(None);
                };
                let value_key = key
                    .strip_prefix("user_config.")
                    .ok_or_else(invalid_bundle)?;
                if field.multiple {
                    Ok(Some(VarValue::Multi(self.multi_items(value_key))))
                } else {
                    Ok(Some(VarValue::Scalar(self.scalar_value(value_key))))
                }
            }
        }
    }

    fn scalar_for(
        &self,
        key: &str,
        context: PlaceholderContext,
    ) -> Result<&'a str, ConnectorError> {
        if let Some(field) = self.user_field(key) {
            if field.sensitive && context != PlaceholderContext::Environment {
                return Err(invalid_bundle());
            }
            if field.multiple {
                return Err(invalid_bundle());
            }
        }
        match self.lookup(key)? {
            Some(VarValue::Scalar(value)) => Ok(value),
            Some(VarValue::Multi(_)) => Err(invalid_bundle()),
            None => Err(invalid_bundle()),
        }
    }
}

fn placeholders(input: &str) -> Result<Vec<(usize, usize, &str)>, ConnectorError> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < input.len() {
        let rest = &input[index..];
        if let Some(stripped) = rest.strip_prefix("${") {
            let Some(relative_end) = stripped.find('}') else {
                return Err(invalid_bundle());
            };
            let key = &stripped[..relative_end];
            if key.is_empty() || key.contains('{') || key.contains('$') {
                return Err(invalid_bundle());
            }
            let end = index + 2 + relative_end + 1;
            found.push((index, end, key));
            index = end;
        } else {
            let Some(character) = rest.chars().next() else {
                break;
            };
            index += character.len_utf8();
        }
    }
    Ok(found)
}

fn expand_scalar(
    input: &str,
    resolver: &TemplateResolver<'_>,
    context: PlaceholderContext,
) -> Result<String, ConnectorError> {
    let found = placeholders(input)?;
    let mut output = String::with_capacity(input.len());
    let mut last = 0;
    for (start, end, key) in found {
        output.push_str(&input[last..start]);
        output.push_str(resolver.scalar_for(key, context)?);
        last = end;
    }
    output.push_str(&input[last..]);
    Ok(output)
}

fn expand_argument(
    argument: &str,
    resolver: &TemplateResolver<'_>,
) -> Result<Vec<String>, ConnectorError> {
    let found = placeholders(argument)?;
    if found.len() == 1 && found[0].0 == 0 && found[0].1 == argument.len() {
        let key = found[0].2;
        if let Some(field) = resolver.user_field(key) {
            if field.sensitive {
                return Err(invalid_bundle());
            }
            if field.multiple {
                return match resolver.lookup(key)? {
                    Some(VarValue::Multi(items)) => Ok(items.to_vec()),
                    _ => Err(invalid_bundle()),
                };
            }
        }
    }
    Ok(vec![expand_scalar(
        argument,
        resolver,
        PlaceholderContext::Argument,
    )?])
}

fn expand_default_text(
    input: &str,
    environment: &McpBundleEnvironment,
    strict: bool,
) -> Result<String, ConnectorError> {
    let fields = BTreeMap::new();
    let resolver = TemplateResolver {
        dirname: None,
        home: environment.home().and_then(Path::to_str),
        desktop: environment.desktop().and_then(Path::to_str),
        documents: environment.documents().and_then(Path::to_str),
        downloads: environment.downloads().and_then(Path::to_str),
        separator: platform_separator(environment.platform()),
        fields: &fields,
        values: None,
        strict,
    };
    expand_scalar(input, &resolver, PlaceholderContext::Environment)
}

fn parse_platforms(
    values: Option<&[String]>,
    current: McpBundlePlatform,
) -> Result<Vec<McpBundlePlatform>, ConnectorError> {
    let mut platforms = Vec::new();
    if let Some(values) = values {
        for value in values {
            let platform =
                McpBundlePlatform::from_name(value).ok_or_else(ConnectorError::unsupported)?;
            if platforms.contains(&platform) {
                return Err(invalid_bundle());
            }
            platforms.push(platform);
        }
        if !platforms.is_empty() && !platforms.contains(&current) {
            return Err(ConnectorError::unsupported());
        }
    }
    Ok(platforms)
}

fn parse_runtimes(
    values: Option<&BTreeMap<String, String>>,
) -> Result<BTreeMap<String, String>, ConnectorError> {
    let mut runtimes = BTreeMap::new();
    if let Some(values) = values {
        for (key, constraint) in values {
            match key.as_str() {
                "node" | "python" => {}
                _ => return Err(ConnectorError::unsupported()),
            }
            if constraint.trim().is_empty()
                || constraint.chars().count() > MAX_RUNTIME_CONSTRAINT_CHARS
                || constraint.contains('\0')
            {
                return Err(invalid_bundle());
            }
            if version_satisfies("0.0.0", constraint).is_none() {
                return Err(invalid_bundle());
            }
            runtimes.insert(key.clone(), constraint.clone());
        }
    }
    Ok(runtimes)
}

fn parse_server_type(value: &str) -> Result<McpBundleServerType, ConnectorError> {
    match value {
        "node" => Ok(McpBundleServerType::Node),
        "python" => Ok(McpBundleServerType::Python),
        "binary" => Ok(McpBundleServerType::Binary),
        "uv" => Err(ConnectorError::unsupported()),
        _ => Err(ConnectorError::unsupported()),
    }
}

fn manifest_format_version(raw: &RawManifest) -> Result<String, ConnectorError> {
    let version = match (&raw.manifest_version, &raw.dxt_version) {
        (Some(left), Some(right)) if left != right => return Err(invalid_bundle()),
        (Some(value), _) => value,
        (_, Some(value)) => value,
        (None, None) => return Err(invalid_bundle()),
    };
    if !matches!(version.as_str(), "0.1" | "0.2" | "0.3" | "0.4") {
        return Err(ConnectorError::unsupported());
    }
    Ok(version.clone())
}

fn parse_field_type(value: &str) -> Result<McpBundleFieldType, ConnectorError> {
    match value {
        "string" => Ok(McpBundleFieldType::String),
        "number" => Ok(McpBundleFieldType::Number),
        "boolean" => Ok(McpBundleFieldType::Boolean),
        "directory" => Ok(McpBundleFieldType::Directory),
        "file" => Ok(McpBundleFieldType::File),
        _ => Err(invalid_bundle()),
    }
}

fn validate_default_template(value: &str) -> Result<(), ConnectorError> {
    let fields = BTreeMap::new();
    let resolver = TemplateResolver {
        dirname: None,
        home: None,
        desktop: None,
        documents: None,
        downloads: None,
        separator: "/",
        fields: &fields,
        values: None,
        strict: false,
    };
    expand_scalar(value, &resolver, PlaceholderContext::Environment)?;
    Ok(())
}

fn validate_default(
    value: Option<&Value>,
    kind: McpBundleFieldType,
    multiple: bool,
    min: Option<f64>,
    max: Option<f64>,
) -> Result<(), ConnectorError> {
    let Some(value) = value else {
        return Ok(());
    };
    match value {
        Value::String(text) => {
            if !valid_text(text)
                || matches!(
                    kind,
                    McpBundleFieldType::Number | McpBundleFieldType::Boolean
                )
            {
                return Err(invalid_bundle());
            }
            validate_default_template(text)?;
        }
        Value::Number(number) => {
            let number = number.as_f64().ok_or_else(invalid_bundle)?;
            if !number.is_finite() || kind != McpBundleFieldType::Number {
                return Err(invalid_bundle());
            }
            if min.is_some_and(|minimum| number < minimum)
                || max.is_some_and(|maximum| number > maximum)
            {
                return Err(invalid_bundle());
            }
        }
        Value::Bool(_) => {
            if kind != McpBundleFieldType::Boolean {
                return Err(invalid_bundle());
            }
        }
        Value::Array(values) => {
            if !multiple || values.len() > MAX_MULTI_VALUES {
                return Err(invalid_bundle());
            }
            for value in values {
                let Some(text) = value.as_str() else {
                    return Err(invalid_bundle());
                };
                if !valid_text(text) {
                    return Err(invalid_bundle());
                }
                validate_default_template(text)?;
            }
        }
        _ => return Err(invalid_bundle()),
    }
    Ok(())
}

fn parse_fields(
    values: Option<&BTreeMap<String, RawUserField>>,
) -> Result<BTreeMap<String, FieldSpec>, ConnectorError> {
    let Some(values) = values else {
        return Ok(BTreeMap::new());
    };
    if values.len() > MAX_FIELDS {
        return Err(ConnectorError::too_large());
    }
    let mut fields = BTreeMap::new();
    for (key, value) in values {
        if !valid_field_key(key) {
            return Err(invalid_bundle());
        }
        let kind = parse_field_type(&value.kind)?;
        if !valid_named_text(&value.title, MAX_TITLE_CHARS) {
            return Err(invalid_bundle());
        }
        if value.description.as_ref().is_some_and(|description| {
            description.chars().count() > MAX_DESCRIPTION_CHARS || description.contains('\0')
        }) {
            return Err(invalid_bundle());
        }
        if value.min.is_some_and(|number| !number.is_finite())
            || value.max.is_some_and(|number| !number.is_finite())
        {
            return Err(invalid_bundle());
        }
        if let (Some(min), Some(max)) = (value.min, value.max)
            && min > max
        {
            return Err(invalid_bundle());
        }
        let multiple = value.multiple.unwrap_or(false);
        if multiple
            && !matches!(
                kind,
                McpBundleFieldType::Directory | McpBundleFieldType::File
            )
        {
            return Err(invalid_bundle());
        }
        validate_default(value.default.as_ref(), kind, multiple, value.min, value.max)?;
        fields.insert(
            key.clone(),
            FieldSpec {
                key: key.clone(),
                kind,
                title: value.title.clone(),
                description: value.description.clone(),
                required: value.required.unwrap_or(false),
                default: value.default.clone(),
                sensitive: value.sensitive.unwrap_or(false),
                multiple,
                min: value.min,
                max: value.max,
            },
        );
    }
    Ok(fields)
}

fn validate_config_text(value: &str) -> Result<(), ConnectorError> {
    if !valid_text(value) || value.trim().is_empty() {
        return Err(invalid_bundle());
    }
    Ok(())
}

fn validate_config_args(args: &[String]) -> Result<(), ConnectorError> {
    if args.len() > MAX_ARGS || args.iter().any(|argument| !valid_text(argument)) {
        return Err(invalid_bundle());
    }
    Ok(())
}

fn validate_config_env(env: &BTreeMap<String, String>) -> Result<(), ConnectorError> {
    for (name, value) in env {
        if !valid_env_name(name) || !valid_text(value) {
            return Err(invalid_bundle());
        }
    }
    Ok(())
}

fn parse_config(raw: &RawMcpConfig) -> Result<ManifestConfig, ConnectorError> {
    validate_config_text(&raw.command)?;
    validate_config_args(&raw.args)?;
    validate_config_env(&raw.env)?;
    let mut overrides = BTreeMap::new();
    for (name, value) in &raw.platform_overrides {
        let platform =
            McpBundlePlatform::from_name(name).ok_or_else(ConnectorError::unsupported)?;
        if overrides.contains_key(&platform) {
            return Err(invalid_bundle());
        }
        if let Some(command) = &value.command {
            validate_config_text(command)?;
        }
        if let Some(args) = &value.args {
            validate_config_args(args)?;
        }
        if let Some(env) = &value.env {
            validate_config_env(env)?;
        }
        overrides.insert(
            platform,
            ManifestOverride {
                command: value.command.clone(),
                args: value.args.clone(),
                env: value.env.clone(),
            },
        );
    }
    Ok(ManifestConfig {
        command: raw.command.clone(),
        args: raw.args.clone(),
        env: raw.env.clone(),
        overrides,
    })
}

fn resolve_selected(
    selected: &SelectedConfig,
    resolver: &TemplateResolver<'_>,
) -> Result<ResolvedConfig, ConnectorError> {
    let command = expand_scalar(&selected.command, resolver, PlaceholderContext::Command)?;
    if command.trim().is_empty() {
        return Err(ConnectorError::invalid_request());
    }
    if !valid_text(&command) {
        return Err(ConnectorError::invalid_request());
    }
    let mut args = Vec::new();
    for argument in &selected.args {
        for item in expand_argument(argument, resolver)? {
            if !valid_text(&item) {
                return Err(ConnectorError::invalid_request());
            }
            args.push(item);
        }
        if args.len() > MAX_ARGS {
            return Err(ConnectorError::invalid_request());
        }
    }
    let mut env = BTreeMap::new();
    for (name, value) in &selected.env {
        let value = expand_scalar(value, resolver, PlaceholderContext::Environment)?;
        if !valid_text(&value) {
            return Err(ConnectorError::invalid_request());
        }
        env.insert(name.clone(), value);
    }
    Ok((command, args, env))
}

fn validate_templates(
    config: &ManifestConfig,
    fields: &BTreeMap<String, FieldSpec>,
    environment: &McpBundleEnvironment,
) -> Result<(), ConnectorError> {
    let resolver = TemplateResolver {
        dirname: Some(""),
        home: environment.home().and_then(Path::to_str),
        desktop: environment.desktop().and_then(Path::to_str),
        documents: environment.documents().and_then(Path::to_str),
        downloads: environment.downloads().and_then(Path::to_str),
        separator: platform_separator(environment.platform()),
        fields,
        values: None,
        strict: false,
    };
    let base = SelectedConfig {
        command: config.command.clone(),
        args: config.args.clone(),
        env: config.env.clone(),
    };
    resolve_selected(&base, &resolver)?;
    for over in config.overrides.values() {
        resolve_selected(&config.merge(over), &resolver)?;
    }
    Ok(())
}

fn parse_tools(values: Option<&[RawTool]>) -> Result<Vec<McpBundleToolPreview>, ConnectorError> {
    let Some(values) = values else {
        return Ok(Vec::new());
    };
    let mut tools = Vec::with_capacity(values.len());
    for value in values {
        if !valid_named_text(&value.name, MAX_TITLE_CHARS) {
            return Err(invalid_bundle());
        }
        for text in [value.title.as_deref(), value.description.as_deref()]
            .into_iter()
            .flatten()
        {
            if text.chars().count() > MAX_DESCRIPTION_CHARS || text.contains('\0') {
                return Err(invalid_bundle());
            }
        }
        tools.push(McpBundleToolPreview {
            name: value.name.clone(),
            title: value.title.clone(),
            description: value.description.clone(),
        });
    }
    Ok(tools)
}

fn parse_prompts(
    values: Option<&[RawPrompt]>,
) -> Result<Vec<McpBundlePromptPreview>, ConnectorError> {
    let Some(values) = values else {
        return Ok(Vec::new());
    };
    let mut prompts = Vec::with_capacity(values.len());
    for value in values {
        if !valid_named_text(&value.name, MAX_TITLE_CHARS) {
            return Err(invalid_bundle());
        }
        for text in [value.title.as_deref(), value.description.as_deref()]
            .into_iter()
            .flatten()
        {
            if text.chars().count() > MAX_DESCRIPTION_CHARS || text.contains('\0') {
                return Err(invalid_bundle());
            }
        }
        prompts.push(McpBundlePromptPreview {
            name: value.name.clone(),
            title: value.title.clone(),
            description: value.description.clone(),
        });
    }
    Ok(prompts)
}

fn validate_manifest_text(raw: &RawManifest) -> Result<(), ConnectorError> {
    if !valid_named_text(&raw.name, MAX_NAME_CHARS)
        || !valid_named_text(&raw.version, MAX_NAME_CHARS)
        || !valid_named_text(&raw.author.name, MAX_AUTHOR_CHARS)
        || raw.description.chars().count() > MAX_DESCRIPTION_CHARS
        || raw.description.contains('\0')
    {
        return Err(invalid_bundle());
    }
    if raw
        .display_name
        .as_ref()
        .is_some_and(|value| !valid_named_text(value, MAX_NAME_CHARS))
    {
        return Err(invalid_bundle());
    }
    Ok(())
}

fn effective_entry_point(
    value: &str,
    server_type: McpBundleServerType,
    platform: McpBundlePlatform,
    tree: &[McpBundleTreeEntry],
) -> Result<String, ConnectorError> {
    let entry = normalized_relative(value, false).ok_or_else(invalid_bundle)?;
    let entry = if platform == McpBundlePlatform::Win32
        && server_type == McpBundleServerType::Binary
        && !has_exe_suffix(&entry)
    {
        format!("{entry}.exe")
    } else {
        entry
    };
    if !tree.iter().any(|item| item.path == entry) {
        return Err(invalid_bundle());
    }
    Ok(entry)
}

fn validate_icon(
    value: Option<&str>,
    tree: &[McpBundleTreeEntry],
) -> Result<Option<String>, ConnectorError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let icon = normalized_relative(value, false).ok_or_else(invalid_bundle)?;
    if !tree.iter().any(|item| item.path == icon) {
        return Err(invalid_bundle());
    }
    Ok(Some(icon))
}

fn decode_manifest(bytes: &[u8]) -> Result<RawManifest, ConnectorError> {
    let source = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = std::str::from_utf8(source).map_err(|_| invalid_bundle())?;
    serde_json::from_str(text).map_err(|_| invalid_bundle())
}

fn runtime_status_for(
    server_type: McpBundleServerType,
    runtimes: &BTreeMap<String, String>,
    environment: &McpBundleEnvironment,
) -> McpBundleRuntimeStatus {
    let kind = match server_type {
        McpBundleServerType::Node => McpBundleRuntimeKind::Node,
        McpBundleServerType::Python => McpBundleRuntimeKind::Python,
        McpBundleServerType::Binary => return McpBundleRuntimeStatus::NotRequired,
        McpBundleServerType::Uv => return McpBundleRuntimeStatus::Unsupported,
    };
    let Some(runtime) = environment.runtime(kind) else {
        return McpBundleRuntimeStatus::Missing;
    };
    if runtime.path.as_os_str().is_empty() {
        return McpBundleRuntimeStatus::Missing;
    }
    match runtimes.get(kind.as_str()) {
        Some(constraint) => match version_satisfies(runtime.version(), constraint) {
            Some(true) => McpBundleRuntimeStatus::Available,
            Some(false) | None => McpBundleRuntimeStatus::VersionMismatch,
        },
        None => McpBundleRuntimeStatus::Available,
    }
}

fn ensure_runtime<'a>(
    server_type: McpBundleServerType,
    runtimes: &BTreeMap<String, String>,
    environment: &'a McpBundleEnvironment,
) -> Result<Option<&'a McpBundleRuntime>, ConnectorError> {
    let kind = match server_type {
        McpBundleServerType::Node => McpBundleRuntimeKind::Node,
        McpBundleServerType::Python => McpBundleRuntimeKind::Python,
        McpBundleServerType::Binary => return Ok(None),
        McpBundleServerType::Uv => return Err(ConnectorError::unsupported()),
    };
    let Some(runtime) = environment.runtime(kind) else {
        return Err(runtime_missing());
    };
    if runtime.path.as_os_str().is_empty() || runtime.path.to_str().is_none() {
        return Err(runtime_missing());
    }
    if let Some(constraint) = runtimes.get(kind.as_str())
        && version_satisfies(runtime.version(), constraint) != Some(true)
    {
        return Err(runtime_missing());
    }
    Ok(Some(runtime))
}

fn parse_version(value: &str) -> Option<Vec<u64>> {
    let core = value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value);
    let core = core.split(['-', '+']).next()?;
    if core.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in core.split('.') {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        parts.push(part.parse::<u64>().ok()?);
    }
    Some(parts)
}

fn compare_versions(left: &[u64], right: &[u64]) -> Ordering {
    let length = left.len().max(right.len());
    for index in 0..length {
        let left = left.get(index).copied().unwrap_or(0);
        let right = right.get(index).copied().unwrap_or(0);
        match left.cmp(&right) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    Ordering::Equal
}

fn next_major(version: &[u64]) -> Option<Vec<u64>> {
    Some(vec![
        version.first().copied().unwrap_or(0).checked_add(1)?,
        0,
        0,
    ])
}

fn next_minor(version: &[u64]) -> Option<Vec<u64>> {
    Some(vec![
        version.first().copied().unwrap_or(0),
        version.get(1).copied().unwrap_or(0).checked_add(1)?,
        0,
    ])
}

fn next_patch(version: &[u64]) -> Option<Vec<u64>> {
    Some(vec![
        version.first().copied().unwrap_or(0),
        version.get(1).copied().unwrap_or(0),
        version.get(2).copied().unwrap_or(0).checked_add(1)?,
    ])
}

fn comparator_matches(version: &[u64], token: &str) -> Option<bool> {
    if token == "*" {
        return Some(true);
    }
    let mut explicit = true;
    let (operator, value) = if let Some(rest) = token.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = token.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = token.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = token.strip_prefix('<') {
        ("<", rest)
    } else if let Some(rest) = token.strip_prefix('=') {
        ("=", rest)
    } else if let Some(rest) = token.strip_prefix('^') {
        ("^", rest)
    } else if let Some(rest) = token.strip_prefix('~') {
        ("~", rest)
    } else {
        explicit = false;
        ("=", token)
    };
    if value.is_empty() {
        return None;
    }
    let target = parse_version(value)?;
    let ordering = compare_versions(version, &target);
    let matches = match operator {
        ">=" => ordering != Ordering::Less,
        ">" => ordering == Ordering::Greater,
        "<=" => ordering != Ordering::Greater,
        "<" => ordering == Ordering::Less,
        "=" => {
            if !explicit && target.len() < 3 {
                version
                    .iter()
                    .take(target.len())
                    .copied()
                    .collect::<Vec<u64>>()
                    == target
            } else {
                ordering == Ordering::Equal
            }
        }
        "^" => {
            let upper = if target.len() == 1 || target.first().copied().unwrap_or(0) > 0 {
                next_major(&target)?
            } else if target.get(1).copied().unwrap_or(0) > 0 {
                next_minor(&target)?
            } else {
                next_patch(&target)?
            };
            ordering != Ordering::Less && compare_versions(version, &upper) == Ordering::Less
        }
        "~" => {
            let upper = if target.len() == 1 {
                next_major(&target)?
            } else {
                next_minor(&target)?
            };
            ordering != Ordering::Less && compare_versions(version, &upper) == Ordering::Less
        }
        _ => return None,
    };
    Some(matches)
}

fn version_satisfies(version: &str, constraint: &str) -> Option<bool> {
    let version = parse_version(version)?;
    let mut any_branch = false;
    let mut matched_any = false;
    for branch in constraint.split("||") {
        let branch = branch.trim();
        if branch.is_empty() {
            return None;
        }
        let mut branch_has_tokens = false;
        let mut branch_matches = true;
        for token in branch.replace(',', " ").split_whitespace() {
            branch_has_tokens = true;
            let token_matches = comparator_matches(&version, token)?;
            branch_matches &= token_matches;
        }
        if !branch_has_tokens {
            return None;
        }
        if branch_matches {
            matched_any = true;
        }
        any_branch = true;
    }
    if any_branch { Some(matched_any) } else { None }
}

fn validate_file_name(value: &str) -> Result<(), ConnectorError> {
    if value.is_empty()
        || value.chars().count() > MAX_FILE_NAME_CHARS
        || value.contains('/')
        || value.contains('\\')
        || value.contains('\0')
    {
        return Err(ConnectorError::invalid_request());
    }
    let lower = value.to_ascii_lowercase();
    if !lower.ends_with(".mcpb") && !lower.ends_with(".dxt") {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn read_entry(
    file: &mut impl Read,
    declared_size: u64,
    context: &RequestContext,
) -> Result<Vec<u8>, ConnectorError> {
    let mut reader = file.take(declared_size.saturating_add(1));
    let mut data = Vec::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        check_context(context)?;
        let read = reader.read(&mut buffer).map_err(|_| invalid_bundle())?;
        if read == 0 {
            break;
        }
        let total = (data.len() as u64).saturating_add(read as u64);
        if total > declared_size {
            return Err(invalid_bundle());
        }
        data.extend_from_slice(&buffer[..read]);
    }
    if data.len() as u64 != declared_size {
        return Err(invalid_bundle());
    }
    Ok(data)
}

fn read_archive(
    file_name: &str,
    bytes: &[u8],
    context: &RequestContext,
    bundle_id: Uuid,
) -> Result<ArchiveContents, ConnectorError> {
    validate_file_name(file_name)?;
    if bytes.is_empty() {
        return Err(invalid_bundle());
    }
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(ConnectorError::too_large());
    }
    check_context(context)?;
    logging::debug!(
        bundle_id = %bundle_id,
        bytes = bytes.len(),
        step = "archive",
        "connectors.mcp_bundle_step"
    );
    let archive_digest = McpBundleDigest::from_bytes(bytes);
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid_bundle())?;
    let entry_count = archive.len();
    if entry_count == 0 {
        return Err(invalid_bundle());
    }
    if entry_count > MAX_ENTRIES {
        return Err(ConnectorError::too_large());
    }
    if archive.has_duplicate_names() {
        return Err(invalid_bundle());
    }
    if archive
        .has_overlapping_entries()
        .map_err(|_| invalid_bundle())?
    {
        return Err(invalid_bundle());
    }
    let mut declared_total = 0u64;
    for index in 0..entry_count {
        check_context(context)?;
        let entry = archive.by_index_data(index).map_err(|_| invalid_bundle())?;
        let size = entry.size();
        if size == u64::MAX {
            return Err(invalid_bundle());
        }
        declared_total = declared_total
            .checked_add(size)
            .ok_or_else(ConnectorError::too_large)?;
        if declared_total > MAX_UNPACKED_BYTES {
            return Err(ConnectorError::too_large());
        }
    }
    let mut paths = PathSet::default();
    let mut tree = Vec::new();
    let mut manifest = None;
    let mut total_unpacked = 0u64;
    for index in 0..entry_count {
        check_context(context)?;
        let mut file = archive
            .by_index_with_options(
                index,
                ZipReadOptions::new().enforce_header_consistency(true),
            )
            .map_err(|_| invalid_bundle())?;
        let raw_name = file.name_raw().to_vec();
        let name = std::str::from_utf8(&raw_name).map_err(|_| invalid_bundle())?;
        if file.is_symlink() || file.encrypted() {
            return Err(invalid_bundle());
        }
        let unix_mode = file.unix_mode();
        if let Some(mode) = unix_mode {
            let kind = mode & 0o170000;
            if !matches!(kind, 0 | 0o100000 | 0o40000) {
                return Err(invalid_bundle());
            }
        }
        let directory = file.is_dir()
            || name.ends_with('/')
            || file.external_attributes() & 0x10 != 0
            || unix_mode.is_some_and(|mode| mode & 0o170000 == 0o40000);
        let path = normalized_relative(name, directory).ok_or_else(invalid_bundle)?;
        if !paths.insert(&path, directory) {
            return Err(invalid_bundle());
        }
        let method = file.compression();
        if !matches!(
            method,
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(invalid_bundle());
        }
        let declared_size = file.size();
        let compressed_size = file.compressed_size();
        if declared_size == u64::MAX || compressed_size == u64::MAX {
            return Err(invalid_bundle());
        }
        if method == CompressionMethod::Stored && compressed_size != declared_size {
            return Err(invalid_bundle());
        }
        if directory && (declared_size != 0 || compressed_size != 0) {
            return Err(invalid_bundle());
        }
        total_unpacked = total_unpacked
            .checked_add(declared_size)
            .ok_or_else(ConnectorError::too_large)?;
        if total_unpacked > MAX_UNPACKED_BYTES {
            return Err(ConnectorError::too_large());
        }
        if path == "manifest.json" {
            if directory {
                return Err(invalid_bundle());
            }
            if declared_size > MAX_MANIFEST_BYTES {
                return Err(ConnectorError::too_large());
            }
        }
        let data = read_entry(&mut file, declared_size, context)?;
        if directory {
            if !data.is_empty() {
                return Err(invalid_bundle());
            }
            continue;
        }
        let is_manifest = path == "manifest.json";
        let executable = file
            .unix_mode()
            .map(|mode| mode & 0o100 != 0)
            .unwrap_or(false);
        tree.push(McpBundleTreeEntry {
            path,
            digest: McpBundleDigest::from_bytes(&data),
            executable,
        });
        if is_manifest {
            manifest = Some(data);
        }
    }
    let manifest = manifest.ok_or_else(invalid_bundle)?;
    let manifest_digest = McpBundleDigest::from_bytes(&manifest);
    logging::debug!(
        bundle_id = %bundle_id,
        entries = entry_count,
        files = tree.len(),
        step = "entries",
        "connectors.mcp_bundle_step"
    );
    Ok(ArchiveContents {
        archive_digest,
        archive_size: bytes.len() as u64,
        unpacked_size: total_unpacked,
        entry_count,
        manifest,
        manifest_digest,
        tree,
    })
}

fn parse_bundle(
    file_name: &str,
    bytes: &[u8],
    environment: &McpBundleEnvironment,
    context: &RequestContext,
    bundle_id: Uuid,
) -> Result<ParsedBundle, ConnectorError> {
    let signature = signature_status(bytes);
    let contents = read_archive(file_name, bytes, context, bundle_id)?;
    check_context(context)?;
    let raw = decode_manifest(&contents.manifest)?;
    logging::debug!(
        bundle_id = %bundle_id,
        step = "manifest",
        "connectors.mcp_bundle_step"
    );
    validate_manifest_text(&raw)?;
    let format_version = manifest_format_version(&raw)?;
    let server_type = parse_server_type(&raw.server.kind)?;
    let platform = environment.platform();
    let platforms = parse_platforms(
        raw.compatibility
            .as_ref()
            .and_then(|value| value.platforms.as_deref()),
        platform,
    )?;
    let runtimes = parse_runtimes(
        raw.compatibility
            .as_ref()
            .and_then(|value| value.runtimes.as_ref()),
    )?;
    let fields = parse_fields(raw.user_config.as_ref())?;
    let entry_point = effective_entry_point(
        &raw.server.entry_point,
        server_type,
        platform,
        &contents.tree,
    )?;
    let icon = validate_icon(raw.icon.as_deref(), &contents.tree)?;
    let config = match raw.server.mcp_config.as_ref() {
        Some(config) => parse_config(config)?,
        None => return Err(invalid_bundle()),
    };
    validate_templates(&config, &fields, environment)?;
    let mut preview_fields = Vec::with_capacity(fields.len());
    for field in fields.values() {
        preview_fields.push(field.to_public(environment)?);
    }
    let tools = parse_tools(raw.tools.as_deref())?;
    let prompts = parse_prompts(raw.prompts.as_deref())?;
    let runtime_status = runtime_status_for(server_type, &runtimes, environment);
    let name = raw.name;
    let display_name = raw.display_name.unwrap_or_else(|| name.clone());
    let preview = McpBundlePreview {
        format_version: format_version.clone(),
        name,
        display_name,
        version: raw.version,
        description: raw.description,
        author: raw.author.name,
        server_type,
        entry_point: entry_point.clone(),
        platforms,
        runtimes,
        platform_status: McpBundlePlatformStatus::Supported,
        runtime_status,
        fields: preview_fields,
        icon,
        tools,
        prompts,
        digest: contents.archive_digest,
        signature,
        archive_size: contents.archive_size,
        unpacked_size: contents.unpacked_size,
        entry_count: contents.entry_count,
    };
    check_context(context)?;
    let manifest = ParsedManifest {
        format_version,
        server_type,
        entry_point,
        config,
        fields,
    };
    Ok(ParsedBundle {
        preview,
        manifest,
        manifest_digest: contents.manifest_digest,
        tree: contents.tree,
    })
}

fn format_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        value.to_string()
    }
}

fn default_string(
    field: &FieldSpec,
    environment: &McpBundleEnvironment,
) -> Result<String, ConnectorError> {
    match &field.default {
        Some(Value::String(value)) => expand_default_text(value, environment, true),
        None if field.required => Err(ConnectorError::invalid_request()),
        None => Ok(String::new()),
        Some(_) => Err(invalid_bundle()),
    }
}

fn default_number(field: &FieldSpec) -> Result<String, ConnectorError> {
    match &field.default {
        Some(Value::Number(value)) => {
            let value = value.as_f64().ok_or_else(invalid_bundle)?;
            if field.min.is_some_and(|minimum| value < minimum)
                || field.max.is_some_and(|maximum| value > maximum)
            {
                return Err(invalid_bundle());
            }
            Ok(format_number(value))
        }
        None if field.required => Err(ConnectorError::invalid_request()),
        None => Ok(String::new()),
        Some(_) => Err(invalid_bundle()),
    }
}

fn default_boolean(field: &FieldSpec) -> Result<String, ConnectorError> {
    match &field.default {
        Some(Value::Bool(value)) => Ok(value.to_string()),
        None if field.required => Err(ConnectorError::invalid_request()),
        None => Ok(String::new()),
        Some(_) => Err(invalid_bundle()),
    }
}

fn authorized_path(path: &Path, platform: McpBundlePlatform) -> Result<String, ConnectorError> {
    let text = path.to_str().ok_or_else(ConnectorError::invalid_request)?;
    if text.is_empty() || !valid_text(text) || !is_absolute_for(platform, path) {
        return Err(ConnectorError::invalid_request());
    }
    Ok(text.to_owned())
}

fn collect_values(
    fields: &BTreeMap<String, FieldSpec>,
    values: &McpBundleValues,
    environment: &McpBundleEnvironment,
) -> Result<BTreeMap<String, ResolvedValue>, ConnectorError> {
    if values.values.len() > MAX_FIELDS {
        return Err(ConnectorError::invalid_request());
    }
    for key in values.values.keys() {
        if !valid_field_key(key) || !fields.contains_key(key) {
            return Err(ConnectorError::invalid_request());
        }
    }
    let mut resolved = BTreeMap::new();
    for field in fields.values() {
        let provided = values.values.get(&field.key);
        let value = match field.kind {
            McpBundleFieldType::String => {
                let text = match provided {
                    Some(McpBundleValue::Text(value)) => {
                        if !valid_text(value) {
                            return Err(ConnectorError::invalid_request());
                        }
                        value.clone()
                    }
                    Some(_) => return Err(ConnectorError::invalid_request()),
                    None => default_string(field, environment)?,
                };
                if field.required && text.trim().is_empty() {
                    return Err(ConnectorError::invalid_request());
                }
                ResolvedValue { items: vec![text] }
            }
            McpBundleFieldType::Number => {
                let number = match provided {
                    Some(McpBundleValue::Number(value)) => {
                        if !value.is_finite() {
                            return Err(ConnectorError::invalid_request());
                        }
                        if field.min.is_some_and(|minimum| *value < minimum)
                            || field.max.is_some_and(|maximum| *value > maximum)
                        {
                            return Err(ConnectorError::invalid_request());
                        }
                        format_number(*value)
                    }
                    Some(_) => return Err(ConnectorError::invalid_request()),
                    None => default_number(field)?,
                };
                ResolvedValue {
                    items: vec![number],
                }
            }
            McpBundleFieldType::Boolean => {
                let flag = match provided {
                    Some(McpBundleValue::Boolean(value)) => value.to_string(),
                    Some(_) => return Err(ConnectorError::invalid_request()),
                    None => default_boolean(field)?,
                };
                ResolvedValue { items: vec![flag] }
            }
            McpBundleFieldType::Directory | McpBundleFieldType::File => {
                let paths: &[PathBuf] = match provided {
                    Some(McpBundleValue::Paths(paths)) => {
                        if !field.multiple && paths.len() != 1 {
                            return Err(ConnectorError::invalid_request());
                        }
                        if paths.len() > MAX_MULTI_VALUES {
                            return Err(ConnectorError::invalid_request());
                        }
                        paths.as_slice()
                    }
                    Some(_) => return Err(ConnectorError::invalid_request()),
                    None => {
                        if field.required {
                            return Err(ConnectorError::invalid_request());
                        }
                        &[]
                    }
                };
                if field.required && paths.is_empty() {
                    return Err(ConnectorError::invalid_request());
                }
                let mut items = Vec::with_capacity(paths.len());
                for path in paths {
                    items.push(authorized_path(path, environment.platform())?);
                }
                if !field.multiple {
                    ResolvedValue {
                        items: vec![items.first().cloned().unwrap_or_default()],
                    }
                } else {
                    ResolvedValue { items }
                }
            }
        };
        resolved.insert(field.key.clone(), value);
    }
    Ok(resolved)
}

fn resolve_command(
    server_type: McpBundleServerType,
    platform: McpBundlePlatform,
    command: String,
    destination: &Path,
    runtime_path: Option<&str>,
    tree: &[McpBundleTreeEntry],
) -> Result<(String, Option<String>), ConnectorError> {
    let path = Path::new(&command);
    let absolute = is_absolute_for(platform, path);
    let separator = command.contains('/') || command.contains('\\');
    if server_type == McpBundleServerType::Binary {
        let mut command = command;
        if platform == McpBundlePlatform::Win32 && !has_exe_suffix(&command) {
            command.push_str(".exe");
        }
        let path = if is_absolute_for(platform, Path::new(&command)) {
            PathBuf::from(&command)
        } else {
            destination.join(&command)
        };
        let relative = path
            .strip_prefix(destination)
            .map_err(|_| invalid_bundle())?;
        let relative = relative_path_string(relative)?;
        if !tree
            .iter()
            .any(|item| path_eq(platform, item.path(), &relative))
        {
            return Err(invalid_bundle());
        }
        return Ok((path_text(&path)?.to_owned(), Some(relative)));
    }
    if absolute || separator {
        let path = if absolute {
            path.to_path_buf()
        } else {
            destination.join(path)
        };
        let relative = path
            .strip_prefix(destination)
            .map_err(|_| invalid_bundle())?;
        let relative = relative_path_string(relative)?;
        if !tree
            .iter()
            .any(|item| path_eq(platform, item.path(), &relative))
        {
            return Err(invalid_bundle());
        }
        return Ok((path_text(&path)?.to_owned(), Some(relative)));
    }
    let runtime = runtime_path.ok_or_else(runtime_missing)?;
    if runtime.is_empty() || runtime.contains('\0') {
        return Err(runtime_missing());
    }
    Ok((runtime.to_owned(), None))
}

impl McpBundle {
    pub fn inspect(
        file_name: &str,
        bytes: &[u8],
        environment: &McpBundleEnvironment,
        context: &RequestContext,
    ) -> Result<McpBundlePreview, ConnectorError> {
        let started = Instant::now();
        let bundle_id = Uuid::new_v4();
        match parse_bundle(file_name, bytes, environment, context, bundle_id) {
            Ok(parsed) => {
                logging::info!(
                    bundle_id = %bundle_id,
                    bytes = parsed.preview.archive_size,
                    entries = parsed.preview.entry_count,
                    phase = "inspecting",
                    duration_ms = elapsed_millis(started),
                    status = "succeeded",
                    "connectors.mcp_bundle_inspected"
                );
                Ok(parsed.preview)
            }
            Err(error) => {
                log_failure(
                    bundle_id,
                    bytes.len() as u64,
                    0,
                    "inspecting",
                    started,
                    &error,
                );
                Err(error)
            }
        }
    }

    pub fn plan_install(
        file_name: &str,
        bytes: &[u8],
        expected_digest: &McpBundleDigest,
        destination: &McpBundleDestination,
        values: &McpBundleValues,
        environment: &McpBundleEnvironment,
        context: &RequestContext,
    ) -> Result<McpBundleInstallPlan, ConnectorError> {
        let started = Instant::now();
        let bundle_id = destination.bundle_id();
        match plan_install_inner(
            file_name,
            bytes,
            expected_digest,
            destination,
            values,
            environment,
            context,
        ) {
            Ok((plan, entries)) => {
                logging::info!(
                    bundle_id = %bundle_id,
                    bytes = plan.archive_size,
                    entries = entries,
                    phase = "planning",
                    duration_ms = elapsed_millis(started),
                    status = "succeeded",
                    "connectors.mcp_bundle_install_planned"
                );
                Ok(plan)
            }
            Err(error) => {
                log_failure(
                    bundle_id,
                    bytes.len() as u64,
                    0,
                    "planning",
                    started,
                    &error,
                );
                Err(error)
            }
        }
    }
}

fn plan_install_inner(
    file_name: &str,
    bytes: &[u8],
    expected_digest: &McpBundleDigest,
    destination: &McpBundleDestination,
    values: &McpBundleValues,
    environment: &McpBundleEnvironment,
    context: &RequestContext,
) -> Result<(McpBundleInstallPlan, usize), ConnectorError> {
    check_context(context)?;
    let actual_digest = McpBundleDigest::from_bytes(bytes);
    if actual_digest != *expected_digest {
        return Err(digest_changed());
    }
    let parsed = parse_bundle(
        file_name,
        bytes,
        environment,
        context,
        destination.bundle_id(),
    )?;
    if parsed.preview.digest != actual_digest {
        return Err(digest_changed());
    }
    let runtime = ensure_runtime(
        parsed.manifest.server_type,
        parsed.preview.runtimes(),
        environment,
    )?;
    let resolved_values = collect_values(&parsed.manifest.fields, values, environment)?;
    check_context(context)?;
    let selected = parsed.manifest.config.selected(environment.platform());
    let resolver = TemplateResolver {
        dirname: Some(
            destination
                .directory()
                .to_str()
                .ok_or_else(invalid_bundle)?,
        ),
        home: environment.home().and_then(Path::to_str),
        desktop: environment.desktop().and_then(Path::to_str),
        documents: environment.documents().and_then(Path::to_str),
        downloads: environment.downloads().and_then(Path::to_str),
        separator: platform_separator(environment.platform()),
        fields: &parsed.manifest.fields,
        values: Some(&resolved_values),
        strict: true,
    };
    let (command, args, env) = resolve_selected(&selected, &resolver)?;
    let runtime_text = runtime
        .map(|runtime| runtime.path.to_str().ok_or_else(runtime_missing))
        .transpose()?;
    let (command, executable_entry) = resolve_command(
        parsed.manifest.server_type,
        environment.platform(),
        command,
        destination.directory(),
        runtime_text,
        &parsed.tree,
    )?;
    let entry_point = executable_entry
        .clone()
        .unwrap_or_else(|| parsed.manifest.entry_point.clone());
    let mut tree = parsed.tree;
    for entry in &mut tree {
        entry.executable = environment.platform() != McpBundlePlatform::Win32
            && executable_entry
                .as_deref()
                .is_some_and(|path| path_eq(environment.platform(), path, entry.path()));
    }
    let tree_digest = McpBundleTreeDigest::from_entries(&tree)?;
    check_context(context)?;
    let executable_entries = executable_entry.iter().cloned().collect();
    let entry_count = parsed.preview.entry_count;
    let signature = parsed.preview.signature().clone();
    let plan = McpBundleInstallPlan {
        bundle_id: destination.bundle_id(),
        platform: environment.platform(),
        server_type: parsed.manifest.server_type,
        name: parsed.preview.name.clone(),
        display_name: parsed.preview.display_name.clone(),
        version: parsed.preview.version.clone(),
        format_version: parsed.manifest.format_version.clone(),
        directory: destination.directory().to_path_buf(),
        archive_digest: actual_digest,
        signature,
        manifest_digest: parsed.manifest_digest,
        tree_digest,
        executable_entries,
        entry_point,
        executable: executable_entry.is_some(),
        command,
        args,
        env,
        archive_size: parsed.preview.archive_size,
        entry_count,
    };
    Ok((plan, entry_count))
}

pub struct McpBundle;
