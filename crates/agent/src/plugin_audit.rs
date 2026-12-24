use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const DEFAULT_SESSION_BLOB_QUOTA_BYTES: u64 = 64 * 1024 * 1024;
pub const PLUGIN_AUDIT_SCHEMA_VERSION: u32 = 1;
pub const PLUGIN_VIEW_ESTIMATE_METADATA_KEY: &str = "openflowPluginViewEstimate";
pub const PLUGIN_REPLAY_METADATA_KEY: &str = "openflowPluginReplay";
pub const PLUGIN_AUDIT_REF_METADATA_KEY: &str = "openflowPluginAuditRef";

const PLUGIN_AUDIT_DIRECTORY: &str = "plugin-audit";
const SESSIONS_DIRECTORY: &str = "sessions";
const BLOBS_DIRECTORY: &str = "blobs";
const EVENTS_FILE: &str = "events.jsonl";
const INDEX_FILE: &str = "index.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditSessionIndex {
    pub schema_version: u32,
    pub session_id: String,
    pub file_stem: String,
    #[serde(default)]
    pub parent_session_id: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobWriteOutcome {
    pub sha256: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditTokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditPromptSection {
    pub id: String,
    pub label: String,
    pub source: String,
    pub sha256: String,
    pub chars: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditOverlayEdit {
    pub message_id: String,
    pub field: String,
    pub original_sha256: Option<String>,
    pub rewritten_sha256: Option<String>,
    pub chars: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditInsertedMessage {
    pub id: String,
    pub role: String,
    pub sha256: String,
    pub chars: usize,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestSnapshotKind {
    RequestBase,
    RequestEffective,
    Overlay,
    Context,
    Params,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DroppedExtensionKind {
    Context,
    Overlay,
    Parameters,
    Prompt,
    Hook,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginAuditEvent {
    PluginPromptLayout {
        request_id: String,
        build: String,
        suppressed: Vec<String>,
        sections: Vec<AuditPromptSection>,
    },
    PluginRequestContext {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        plugin_id: String,
        plugin_version: String,
        id: String,
        position: u32,
        label: String,
        text_sha256: String,
    },
    PluginRequestParams {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        plugin_id: String,
        plugin_version: String,
        id: String,
        requested_value: Value,
        effective_value: Value,
        clamped: bool,
        applied: bool,
        reason: Option<String>,
    },
    PluginViewEstimate {
        request_id: String,
        build: String,
        message_id: Option<String>,
        sent: bool,
        base_estimated: u64,
        effective_estimated: u64,
        provider_prompt_tokens: u64,
        provider_delta_tokens: u64,
    },
    PluginRequestOverlay {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        plugin_id: String,
        plugin_version: String,
        submitted: bool,
        applied: bool,
        reason: Option<String>,
        edits: Vec<AuditOverlayEdit>,
        inserted_ids: Vec<AuditInsertedMessage>,
        tools_before: Vec<String>,
        tools_after: Vec<String>,
        drop_tool_messages: bool,
        repairs: Vec<String>,
        base_sha256: Option<String>,
        effective_sha256: Option<String>,
    },
    PluginRequestSnapshot {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        sha256: String,
        kind: RequestSnapshotKind,
        body_sha256: Option<String>,
        summary: Value,
        truncated: bool,
    },
    PluginTextSnapshot {
        sha256: String,
        chars: usize,
        truncated: bool,
    },
    PluginRequestDropped {
        request_id: String,
        build: String,
        attempt: u32,
        plugin_id: String,
        kind: DroppedExtensionKind,
        reason: String,
    },
    PluginStreamDecision {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        plugin_id: String,
        decision: String,
        held_sha256: Option<String>,
        reason: Option<String>,
        gate_delay_ms: u64,
    },
    PluginRetryAttempt {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        trigger: String,
        plugin_id: String,
        reason: String,
        discarded_sha256: Option<String>,
        parameters: Value,
        contexts_sha256: Option<String>,
        overlay_sha256: Option<String>,
        usage: AuditTokenUsage,
    },
    PluginRetryDiscarded {
        request_id: String,
        build: String,
        attempt: u32,
        plugin_id: String,
        sha256: Option<String>,
        chars: usize,
        tool_call_summaries: Vec<String>,
        usage: AuditTokenUsage,
    },
    PluginRetryFallback {
        request_id: String,
        build: String,
        attempt: u32,
        provider_attempt: u32,
        plugin_id: String,
        outcome: String,
        source_attempt: u32,
        replayed_sha256: Option<String>,
        usage_ref: Option<String>,
        reason: Option<String>,
    },
    PluginToolResultRewrite {
        tool_call_id: String,
        plugin_id: String,
        plugin_version: String,
        turn: u32,
        original_sha256: String,
        rewritten_sha256: String,
    },
    PluginPolicyState {
        plugin_id: String,
        limits: Value,
        confirmed_at_ms: u64,
    },
    PluginUsageExtra {
        request_id: String,
        build: String,
        attempt: u32,
        plugin_id: String,
        reason: String,
        usage: AuditTokenUsage,
    },
    PluginAssetAccess {
        plugin_id: String,
        path_summary: String,
        bytes: u64,
        denied_reason: Option<String>,
    },
    PluginWorkspaceRead {
        plugin_id: String,
        path_summary: String,
        bytes: u64,
        denied_reason: Option<String>,
    },
    PluginAuditUnavailable {
        detail: String,
    },
}

impl PluginAuditEvent {
    pub fn referenced_blobs(&self) -> Vec<&str> {
        let mut blobs = Vec::new();
        match self {
            Self::PluginPromptLayout { sections, .. } => {
                for section in sections {
                    blobs.push(section.sha256.as_str());
                }
            }
            Self::PluginRequestContext { text_sha256, .. } => {
                blobs.push(text_sha256.as_str());
            }
            Self::PluginRequestParams { .. }
            | Self::PluginViewEstimate { .. }
            | Self::PluginRequestDropped { .. }
            | Self::PluginPolicyState { .. }
            | Self::PluginUsageExtra { .. }
            | Self::PluginAssetAccess { .. }
            | Self::PluginWorkspaceRead { .. }
            | Self::PluginAuditUnavailable { .. } => {}
            Self::PluginRequestOverlay {
                edits,
                inserted_ids,
                base_sha256,
                effective_sha256,
                ..
            } => {
                for edit in edits {
                    if let Some(sha256) = &edit.original_sha256 {
                        blobs.push(sha256.as_str());
                    }
                    if let Some(sha256) = &edit.rewritten_sha256 {
                        blobs.push(sha256.as_str());
                    }
                }
                for message in inserted_ids {
                    blobs.push(message.sha256.as_str());
                }
                if let Some(sha256) = base_sha256 {
                    blobs.push(sha256.as_str());
                }
                if let Some(sha256) = effective_sha256 {
                    blobs.push(sha256.as_str());
                }
            }
            Self::PluginRequestSnapshot {
                sha256,
                body_sha256,
                ..
            } => {
                blobs.push(sha256.as_str());
                if let Some(sha256) = body_sha256 {
                    blobs.push(sha256.as_str());
                }
            }
            Self::PluginTextSnapshot { sha256, .. } => {
                blobs.push(sha256.as_str());
            }
            Self::PluginStreamDecision { held_sha256, .. } => {
                if let Some(sha256) = held_sha256 {
                    blobs.push(sha256.as_str());
                }
            }
            Self::PluginRetryAttempt {
                discarded_sha256,
                contexts_sha256,
                overlay_sha256,
                ..
            } => {
                if let Some(sha256) = discarded_sha256 {
                    blobs.push(sha256.as_str());
                }
                if let Some(sha256) = contexts_sha256 {
                    blobs.push(sha256.as_str());
                }
                if let Some(sha256) = overlay_sha256 {
                    blobs.push(sha256.as_str());
                }
            }
            Self::PluginRetryDiscarded { sha256, .. } => {
                if let Some(sha256) = sha256 {
                    blobs.push(sha256.as_str());
                }
            }
            Self::PluginRetryFallback {
                replayed_sha256, ..
            } => {
                if let Some(sha256) = replayed_sha256 {
                    blobs.push(sha256.as_str());
                }
            }
            Self::PluginToolResultRewrite {
                original_sha256,
                rewritten_sha256,
                ..
            } => {
                blobs.push(original_sha256.as_str());
                blobs.push(rewritten_sha256.as_str());
            }
        }
        blobs
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::PluginPromptLayout { request_id, .. }
            | Self::PluginRequestContext { request_id, .. }
            | Self::PluginRequestParams { request_id, .. }
            | Self::PluginViewEstimate { request_id, .. }
            | Self::PluginRequestOverlay { request_id, .. }
            | Self::PluginRequestSnapshot { request_id, .. }
            | Self::PluginRequestDropped { request_id, .. }
            | Self::PluginStreamDecision { request_id, .. }
            | Self::PluginRetryAttempt { request_id, .. }
            | Self::PluginRetryDiscarded { request_id, .. }
            | Self::PluginRetryFallback { request_id, .. }
            | Self::PluginUsageExtra { request_id, .. } => Some(request_id.as_str()),
            Self::PluginTextSnapshot { .. }
            | Self::PluginToolResultRewrite { .. }
            | Self::PluginPolicyState { .. }
            | Self::PluginAssetAccess { .. }
            | Self::PluginWorkspaceRead { .. }
            | Self::PluginAuditUnavailable { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginAuditRecord {
    pub audit_id: String,
    pub schema_version: u32,
    pub timestamp_ms: u64,
    pub truncated: bool,
    pub event: PluginAuditEvent,
}

impl PluginAuditRecord {
    pub fn referenced_blobs(&self) -> Vec<&str> {
        self.event.referenced_blobs()
    }

    pub fn request_id(&self) -> Option<&str> {
        self.event.request_id()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginViewEstimateRecord {
    pub base_estimated: u64,
    pub effective_estimated: u64,
    pub provider_prompt_tokens: u64,
    pub provider_delta_tokens: u64,
    #[serde(default)]
    pub sent: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginReplayMeta {
    pub plugin_id: String,
    pub attempt: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAuditRef {
    pub request_id: String,
    pub audit_id: String,
}

#[derive(Clone)]
pub struct PluginAuditStore {
    inner: Arc<PluginAuditStoreInner>,
}

type SharedStores = Mutex<HashMap<(PathBuf, u64), Weak<PluginAuditStoreInner>>>;

struct PluginAuditStoreInner {
    root: PathBuf,
    blob_quota_bytes: u64,
    sessions: Mutex<HashMap<String, Arc<Mutex<SessionState>>>>,
    temporary_sequence: AtomicU64,
}

#[derive(Default)]
struct SessionState {
    pending_gap: Option<String>,
    truncated: bool,
    blob_tracking: Option<BlobTracking>,
}

#[derive(Default)]
struct BlobTracking {
    references: HashMap<String, u64>,
    total_bytes: u64,
}

impl PluginAuditStore {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self::with_blob_quota(root, DEFAULT_SESSION_BLOB_QUOTA_BYTES)
    }

    pub fn with_blob_quota(root: impl AsRef<Path>, blob_quota_bytes: u64) -> Self {
        static STORES: OnceLock<SharedStores> = OnceLock::new();
        let root = root.as_ref().join(PLUGIN_AUDIT_DIRECTORY);
        let mut stores = STORES
            .get_or_init(SharedStores::default)
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        stores.retain(|_, store| store.strong_count() > 0);
        let key = (root.clone(), blob_quota_bytes);
        if let Some(inner) = stores.get(&key).and_then(Weak::upgrade) {
            return Self { inner };
        }
        let inner = Arc::new(PluginAuditStoreInner {
            root,
            blob_quota_bytes,
            sessions: Mutex::new(HashMap::new()),
            temporary_sequence: AtomicU64::new(1),
        });
        stores.insert(key, Arc::downgrade(&inner));
        Self { inner }
    }

    pub fn append_event(
        &self,
        session_id: &str,
        file_stem: Option<&str>,
        parent_session_id: Option<&str>,
        event: &PluginAuditEvent,
    ) -> Option<String> {
        if validate_component(session_id, "session_id").is_err() {
            log_unavailable("invalid_session_id");
            return None;
        }
        if let Some(file_stem) = file_stem
            && validate_component(file_stem, "file_stem").is_err()
        {
            log_unavailable("invalid_file_stem");
            return None;
        }
        if let Some(parent_session_id) = parent_session_id
            && validate_component(parent_session_id, "parent_session_id").is_err()
        {
            log_unavailable("invalid_parent_session_id");
            return None;
        }
        let state_arc = self.state_for(session_id);
        let mut state = lock_session_state(&state_arc);
        match self.append_event_locked(session_id, file_stem, parent_session_id, event, &mut state)
        {
            Ok(audit_id) => Some(audit_id),
            Err(error) => {
                state.pending_gap = Some(format!("append failed: {error}"));
                state.truncated = true;
                log_unavailable("io_error");
                None
            }
        }
    }

    pub fn session_truncated(&self, session_id: &str) -> bool {
        if validate_component(session_id, "session_id").is_err() {
            log_unavailable("invalid_session_id");
            return false;
        }
        let state_arc = self.state_for(session_id);
        let state = lock_session_state(&state_arc);
        if state.truncated {
            return true;
        }
        let session_dir = self.inner.session_dir_unchecked(session_id);
        read_index(&session_dir.join(INDEX_FILE)).is_some_and(|index| index.truncated)
    }

    pub fn read_events(&self, session_id: &str) -> Vec<PluginAuditRecord> {
        if validate_component(session_id, "session_id").is_err() {
            log_unavailable("invalid_session_id");
            return Vec::new();
        }
        let state_arc = self.state_for(session_id);
        let _state = lock_session_state(&state_arc);
        let events_path = self
            .inner
            .session_dir_unchecked(session_id)
            .join(EVENTS_FILE);
        match read_text_lossily(&events_path) {
            Ok(text) => parse_records(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => {
                log_unavailable("io_error");
                Vec::new()
            }
        }
    }

    pub fn store_blob(&self, session_id: &str, bytes: &[u8]) -> io::Result<BlobWriteOutcome> {
        if let Err(error) = validate_component(session_id, "session_id") {
            log_unavailable("invalid_session_id");
            return Err(error);
        }
        let sha256 = sha256_hex(bytes);
        let state_arc = self.state_for(session_id);
        let mut state = lock_session_state(&state_arc);
        let blob_path = self.inner.blobs_dir().join(&sha256);
        let size = bytes.len() as u64;
        let accepted = {
            let tracking = state
                .blob_tracking
                .get_or_insert_with(|| self.load_blob_tracking(session_id));
            if let Some(existing_size) = tracking.references.get(&sha256).copied() {
                if blob_path.is_file() {
                    return Ok(BlobWriteOutcome {
                        sha256,
                        truncated: false,
                    });
                }
                tracking.references.remove(&sha256);
                tracking.total_bytes = tracking.total_bytes.saturating_sub(existing_size);
            }
            tracking.total_bytes.saturating_add(size) <= self.inner.blob_quota_bytes
        };
        if !accepted {
            state.truncated = true;
            self.persist_truncated_index(session_id, &mut state);
            return Ok(BlobWriteOutcome {
                sha256,
                truncated: true,
            });
        }
        if let Err(error) = self.inner.write_blob_atomic(&sha256, bytes) {
            state.truncated = true;
            state.pending_gap = Some(format!("blob write failed: {error}"));
            log_unavailable("io_error");
            return Err(error);
        }
        if let Some(tracking) = state.blob_tracking.as_mut() {
            tracking.references.insert(sha256.clone(), size);
            tracking.total_bytes = tracking.total_bytes.saturating_add(size);
        }
        Ok(BlobWriteOutcome {
            sha256,
            truncated: false,
        })
    }

    pub fn read_blob(&self, sha256: &str) -> io::Result<Option<Vec<u8>>> {
        if !is_valid_sha256(sha256) {
            log_unavailable("invalid_sha256");
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid blob sha256",
            ));
        }
        let blob_path = self.inner.blobs_dir().join(sha256);
        match fs::read(&blob_path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => {
                log_unavailable("io_error");
                Err(error)
            }
        }
    }

    pub fn update_file_stem(&self, session_id: &str, new_file_stem: &str) -> io::Result<()> {
        if let Err(error) = validate_component(session_id, "session_id")
            .and_then(|()| validate_component(new_file_stem, "file_stem"))
        {
            log_unavailable("invalid_input");
            return Err(error);
        }
        let state_arc = self.state_for(session_id);
        let mut state = lock_session_state(&state_arc);
        match self.update_file_stem_locked(session_id, new_file_stem, &mut state) {
            Ok(()) => Ok(()),
            Err(error) => {
                state.pending_gap = Some(format!("file stem update failed: {error}"));
                state.truncated = true;
                log_unavailable("io_error");
                Err(error)
            }
        }
    }

    pub fn fork_session(
        &self,
        source_session_id: &str,
        target_session_id: &str,
        target_file_stem: &str,
        retained_request_ids: Option<&HashSet<String>>,
    ) -> io::Result<()> {
        if let Err(error) = validate_component(source_session_id, "source_session_id")
            .and_then(|()| validate_component(target_session_id, "target_session_id"))
            .and_then(|()| validate_component(target_file_stem, "file_stem"))
        {
            log_unavailable("invalid_input");
            return Err(error);
        }
        if source_session_id == target_session_id {
            log_unavailable("invalid_input");
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fork target matches source",
            ));
        }
        let source_state_arc = self.state_for(source_session_id);
        let target_state_arc = self.state_for(target_session_id);
        let (mut target_state, _source_state) = if source_session_id < target_session_id {
            let source_state = lock_session_state(&source_state_arc);
            let target_state = lock_session_state(&target_state_arc);
            (target_state, source_state)
        } else {
            let target_state = lock_session_state(&target_state_arc);
            let source_state = lock_session_state(&source_state_arc);
            (target_state, source_state)
        };
        match self.fork_session_locked(
            source_session_id,
            target_session_id,
            target_file_stem,
            retained_request_ids,
        ) {
            Ok(target_truncated) => {
                target_state.pending_gap = None;
                target_state.truncated = target_truncated;
                target_state.blob_tracking = None;
                Ok(())
            }
            Err(error) => {
                target_state.pending_gap = Some(format!("fork failed: {error}"));
                target_state.truncated = true;
                log_unavailable("io_error");
                Err(error)
            }
        }
    }

    pub fn delete_session(&self, session_id: &str) -> io::Result<()> {
        if let Err(error) = validate_component(session_id, "session_id") {
            log_unavailable("invalid_session_id");
            return Err(error);
        }
        let previous_state = {
            let mut sessions = lock_sessions(&self.inner.sessions);
            sessions.remove(session_id)
        };
        if let Some(previous_state) = previous_state {
            let mut state = lock_session_state(&previous_state);
            state.pending_gap = None;
        }
        let session_dir = self.inner.session_dir_unchecked(session_id);
        match fs::remove_dir_all(&session_dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                log_unavailable("io_error");
                return Err(error);
            }
        }
        if let Err(error) = self.gc_blobs() {
            log_unavailable("io_error");
            return Err(error);
        }
        Ok(())
    }

    pub fn gc_blobs(&self) -> io::Result<()> {
        let blobs_dir = self.inner.blobs_dir();
        let entries = match fs::read_dir(&blobs_dir) {
            Ok(entries) => entries.collect::<Vec<_>>(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                log_unavailable("io_error");
                return Err(error);
            }
        };
        let live = self.live_blob_references()?;
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    log_unavailable("io_error");
                    return Err(error);
                }
            };
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    log_unavailable("io_error");
                    return Err(error);
                }
            };
            if !file_type.is_file() {
                continue;
            }
            let path = entry.path();
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                if let Err(error) = remove_if_exists(&path) {
                    log_unavailable("io_error");
                    return Err(error);
                }
                continue;
            };
            let stale_temporary = name.contains(".tmp.") || name.starts_with(".tmp.");
            let live_blob = is_valid_sha256(name) && live.contains(name);
            if (stale_temporary || !live_blob)
                && let Err(error) = remove_if_exists(&path)
            {
                log_unavailable("io_error");
                return Err(error);
            }
        }
        Ok(())
    }

    fn state_for(&self, session_id: &str) -> Arc<Mutex<SessionState>> {
        let mut sessions = lock_sessions(&self.inner.sessions);
        sessions
            .entry(session_id.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(SessionState::default())))
            .clone()
    }

    fn append_event_locked(
        &self,
        session_id: &str,
        file_stem: Option<&str>,
        parent_session_id: Option<&str>,
        event: &PluginAuditEvent,
        state: &mut SessionState,
    ) -> io::Result<String> {
        let session_dir = self.inner.session_dir_unchecked(session_id);
        fs::create_dir_all(&session_dir)?;
        let events_path = session_dir.join(EVENTS_FILE);
        let index_path = session_dir.join(INDEX_FILE);
        let existing_index = read_index(&index_path);
        if existing_index.as_ref().is_some_and(|index| index.truncated) {
            state.truncated = true;
        }
        let gap_detail = state.pending_gap.clone();
        let truncated_record = state.truncated || gap_detail.is_some();
        let mut payload = String::new();
        if let Some(detail) = &gap_detail {
            let gap_record = PluginAuditRecord {
                audit_id: Uuid::new_v4().to_string(),
                schema_version: PLUGIN_AUDIT_SCHEMA_VERSION,
                timestamp_ms: now_ms(),
                truncated: true,
                event: PluginAuditEvent::PluginAuditUnavailable {
                    detail: detail.clone(),
                },
            };
            payload.push_str(&record_line(&gap_record)?);
        }
        let record = PluginAuditRecord {
            audit_id: Uuid::new_v4().to_string(),
            schema_version: PLUGIN_AUDIT_SCHEMA_VERSION,
            timestamp_ms: now_ms(),
            truncated: truncated_record,
            event: event.clone(),
        };
        payload.push_str(&record_line(&record)?);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&events_path)?;
        file.write_all(payload.as_bytes())?;
        file.flush()?;
        state.pending_gap = None;
        state.truncated = truncated_record;
        let mut index = existing_index.unwrap_or(AuditSessionIndex {
            schema_version: PLUGIN_AUDIT_SCHEMA_VERSION,
            session_id: session_id.to_owned(),
            file_stem: session_id.to_owned(),
            parent_session_id: parent_session_id.map(str::to_owned),
            truncated: truncated_record,
            updated_at_ms: 0,
        });
        index.schema_version = PLUGIN_AUDIT_SCHEMA_VERSION;
        index.session_id = session_id.to_owned();
        if let Some(file_stem) = file_stem {
            index.file_stem = file_stem.to_owned();
        } else if index.file_stem.is_empty() {
            index.file_stem = session_id.to_owned();
        }
        if let Some(parent_session_id) = parent_session_id {
            index.parent_session_id = Some(parent_session_id.to_owned());
        }
        index.truncated = truncated_record;
        index.updated_at_ms = now_ms();
        self.write_index(&index_path, &index)?;
        Ok(record.audit_id)
    }

    fn update_file_stem_locked(
        &self,
        session_id: &str,
        new_file_stem: &str,
        state: &mut SessionState,
    ) -> io::Result<()> {
        let session_dir = self.inner.session_dir_unchecked(session_id);
        match fs::metadata(&session_dir) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "plugin audit session path is not a directory",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        let index_path = session_dir.join(INDEX_FILE);
        let mut index = read_index(&index_path).unwrap_or(AuditSessionIndex {
            schema_version: PLUGIN_AUDIT_SCHEMA_VERSION,
            session_id: session_id.to_owned(),
            file_stem: new_file_stem.to_owned(),
            parent_session_id: None,
            truncated: state.truncated,
            updated_at_ms: 0,
        });
        index.schema_version = PLUGIN_AUDIT_SCHEMA_VERSION;
        index.session_id = session_id.to_owned();
        index.file_stem = new_file_stem.to_owned();
        index.truncated = index.truncated || state.truncated;
        state.truncated = index.truncated;
        index.updated_at_ms = now_ms();
        self.write_index(&index_path, &index)
    }

    fn fork_session_locked(
        &self,
        source_session_id: &str,
        target_session_id: &str,
        target_file_stem: &str,
        retained_request_ids: Option<&HashSet<String>>,
    ) -> io::Result<bool> {
        let source_dir = self.inner.session_dir_unchecked(source_session_id);
        let source_events = match read_text_lossily(&source_dir.join(EVENTS_FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let source_index = read_index(&source_dir.join(INDEX_FILE));
        let source_truncated = source_index.as_ref().is_some_and(|index| index.truncated);
        let copied: Vec<PluginAuditRecord> = parse_records(&source_events)
            .into_iter()
            .filter(|record| match retained_request_ids {
                None => true,
                Some(retained) => record
                    .request_id()
                    .is_some_and(|request_id| retained.contains(request_id)),
            })
            .collect();
        let target_truncated = source_truncated || copied.iter().any(|record| record.truncated);
        let target_dir = self.inner.session_dir_unchecked(target_session_id);
        fs::create_dir_all(&target_dir)?;
        let mut payload = String::new();
        for record in &copied {
            payload.push_str(&record_line(record)?);
        }
        self.inner
            .write_atomic(&target_dir.join(EVENTS_FILE), payload.as_bytes())?;
        let index = AuditSessionIndex {
            schema_version: PLUGIN_AUDIT_SCHEMA_VERSION,
            session_id: target_session_id.to_owned(),
            file_stem: target_file_stem.to_owned(),
            parent_session_id: Some(source_session_id.to_owned()),
            truncated: target_truncated,
            updated_at_ms: now_ms(),
        };
        self.write_index(&target_dir.join(INDEX_FILE), &index)?;
        Ok(target_truncated)
    }

    fn persist_truncated_index(&self, session_id: &str, state: &mut SessionState) {
        let session_dir = self.inner.session_dir_unchecked(session_id);
        let result = (|| -> io::Result<()> {
            fs::create_dir_all(&session_dir)?;
            let index_path = session_dir.join(INDEX_FILE);
            let mut index = read_index(&index_path).unwrap_or(AuditSessionIndex {
                schema_version: PLUGIN_AUDIT_SCHEMA_VERSION,
                session_id: session_id.to_owned(),
                file_stem: session_id.to_owned(),
                parent_session_id: None,
                truncated: true,
                updated_at_ms: 0,
            });
            index.schema_version = PLUGIN_AUDIT_SCHEMA_VERSION;
            index.session_id = session_id.to_owned();
            if index.file_stem.is_empty() {
                index.file_stem = session_id.to_owned();
            }
            index.truncated = true;
            index.updated_at_ms = now_ms();
            self.write_index(&index_path, &index)
        })();
        if let Err(error) = result {
            state.pending_gap = Some(format!("index update failed: {error}"));
            log_unavailable("io_error");
        }
    }

    fn write_index(&self, path: &Path, index: &AuditSessionIndex) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(index)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        self.inner.write_atomic(path, &bytes)
    }

    fn load_blob_tracking(&self, session_id: &str) -> BlobTracking {
        let events_path = self
            .inner
            .session_dir_unchecked(session_id)
            .join(EVENTS_FILE);
        let mut tracking = BlobTracking::default();
        let text = match read_text_lossily(&events_path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return tracking,
            Err(_) => {
                log_unavailable("io_error");
                return tracking;
            }
        };
        let mut seen = HashSet::new();
        for record in parse_records(&text) {
            for sha256 in record.referenced_blobs() {
                if !is_valid_sha256(sha256) || !seen.insert(sha256.to_owned()) {
                    continue;
                }
                let blob_path = self.inner.blobs_dir().join(sha256);
                if let Ok(metadata) = fs::metadata(&blob_path)
                    && metadata.is_file()
                {
                    let size = metadata.len();
                    tracking.references.insert(sha256.to_owned(), size);
                    tracking.total_bytes = tracking.total_bytes.saturating_add(size);
                }
            }
        }
        tracking
    }

    fn live_blob_references(&self) -> io::Result<HashSet<String>> {
        let mut live = HashSet::new();
        let active_sessions: Vec<Arc<Mutex<SessionState>>> = {
            let sessions = lock_sessions(&self.inner.sessions);
            sessions.values().cloned().collect()
        };
        for state_arc in active_sessions {
            let state = lock_session_state(&state_arc);
            if let Some(tracking) = state.blob_tracking.as_ref() {
                for sha256 in tracking.references.keys() {
                    if is_valid_sha256(sha256) {
                        live.insert(sha256.clone());
                    }
                }
            }
        }
        let sessions_dir = self.inner.sessions_dir();
        let entries = match fs::read_dir(&sessions_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(live),
            Err(error) => {
                log_unavailable("io_error");
                return Err(error);
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    log_unavailable("io_error");
                    return Err(error);
                }
            };
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    log_unavailable("io_error");
                    return Err(error);
                }
            };
            if !file_type.is_dir() {
                continue;
            }
            let events_path = entry.path().join(EVENTS_FILE);
            let text = match read_text_lossily(&events_path) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    log_unavailable("io_error");
                    return Err(error);
                }
            };
            for record in parse_records(&text) {
                for sha256 in record.referenced_blobs() {
                    if is_valid_sha256(sha256) {
                        live.insert(sha256.to_owned());
                    }
                }
            }
        }
        Ok(live)
    }
}

impl PluginAuditStoreInner {
    fn sessions_dir(&self) -> PathBuf {
        self.root.join(SESSIONS_DIRECTORY)
    }

    fn blobs_dir(&self) -> PathBuf {
        self.root.join(BLOBS_DIRECTORY)
    }

    fn session_dir_unchecked(&self, session_id: &str) -> PathBuf {
        self.sessions_dir().join(session_id)
    }

    fn create_temporary_file(&self, directory: &Path, prefix: &str) -> io::Result<(File, PathBuf)> {
        for _ in 0..1024 {
            let sequence = self.temporary_sequence.fetch_add(1, Ordering::Relaxed);
            let path = directory.join(format!("{prefix}.tmp.{}.{sequence}", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((file, path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "plugin audit temporary file limit reached",
        ))
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "plugin audit path has no parent",
            )
        })?;
        let prefix = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "plugin audit path has no file name",
                )
            })?;
        fs::create_dir_all(parent)?;
        let (mut file, temporary) = self.create_temporary_file(parent, prefix)?;
        let write_result = file.write_all(bytes).and_then(|()| file.flush());
        drop(file);
        if let Err(error) = write_result {
            if remove_if_exists(&temporary).is_err() {
                log_unavailable("io_error");
            }
            return Err(error);
        }
        match fs::rename(&temporary, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                if remove_if_exists(&temporary).is_err() {
                    log_unavailable("io_error");
                }
                Err(error)
            }
        }
    }

    fn write_blob_atomic(&self, sha256: &str, bytes: &[u8]) -> io::Result<()> {
        let blobs_dir = self.blobs_dir();
        fs::create_dir_all(&blobs_dir)?;
        let target = blobs_dir.join(sha256);
        let (mut file, temporary) = self.create_temporary_file(&blobs_dir, sha256)?;
        let write_result = file.write_all(bytes).and_then(|()| file.flush());
        drop(file);
        if let Err(error) = write_result {
            if remove_if_exists(&temporary).is_err() {
                log_unavailable("io_error");
            }
            return Err(error);
        }
        if target.exists() {
            if remove_if_exists(&temporary).is_err() {
                log_unavailable("io_error");
            }
            return Ok(());
        }
        match fs::rename(&temporary, &target) {
            Ok(()) => Ok(()),
            Err(error) => {
                if target.exists() {
                    if remove_if_exists(&temporary).is_err() {
                        log_unavailable("io_error");
                    }
                    Ok(())
                } else {
                    if remove_if_exists(&temporary).is_err() {
                        log_unavailable("io_error");
                    }
                    Err(error)
                }
            }
        }
    }
}

fn validate_component(value: &str, field: &str) -> io::Result<()> {
    if value.is_empty()
        || value == "."
        || value.contains("..")
        || value.contains('/')
        || value.contains('\\')
        || value.contains('\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid plugin audit {field}"),
        ));
    }
    Ok(())
}

fn is_valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        text.push(HEX[usize::from(byte >> 4)] as char);
        text.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    text
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

fn read_text_lossily(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse_records(text: &str) -> Vec<PluginAuditRecord> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                None
            } else {
                serde_json::from_str::<PluginAuditRecord>(line).ok()
            }
        })
        .collect()
}

fn record_line(record: &PluginAuditRecord) -> io::Result<String> {
    let mut line = serde_json::to_string(record)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    line.push('\n');
    Ok(line)
}

fn read_index(path: &Path) -> Option<AuditSessionIndex> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn lock_sessions(
    sessions: &Mutex<HashMap<String, Arc<Mutex<SessionState>>>>,
) -> MutexGuard<'_, HashMap<String, Arc<Mutex<SessionState>>>> {
    match sessions.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log_unavailable("lock_error");
            poisoned.into_inner()
        }
    }
}

fn lock_session_state(state: &Mutex<SessionState>) -> MutexGuard<'_, SessionState> {
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log_unavailable("lock_error");
            let mut guard = poisoned.into_inner();
            guard.pending_gap = Some("lock_error".to_owned());
            guard.truncated = true;
            guard
        }
    }
}

fn log_unavailable(reason: &'static str) {
    logging::warn!(reason = %reason, "agent.plugin_audit_unavailable");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_decision(request_id: &str, held_sha256: Option<&str>) -> PluginAuditEvent {
        PluginAuditEvent::PluginStreamDecision {
            request_id: request_id.to_owned(),
            build: "build-1".to_owned(),
            attempt: 1,
            provider_attempt: 1,
            plugin_id: "plugin.test".to_owned(),
            decision: "allow".to_owned(),
            held_sha256: held_sha256.map(str::to_owned),
            reason: None,
            gate_delay_ms: 0,
        }
    }

    fn read_index_from_disk(root: &tempfile::TempDir, session_id: &str) -> AuditSessionIndex {
        let path = root
            .path()
            .join("plugin-audit")
            .join("sessions")
            .join(session_id)
            .join("index.json");
        serde_json::from_slice(&fs::read(path).expect("index file")).expect("index json")
    }

    #[test]
    fn append_and_read_events_tolerates_corrupt_lines() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let session_id = "session-1";
        let first = PluginAuditEvent::PluginPolicyState {
            plugin_id: "acme".to_owned(),
            limits: serde_json::json!({"requests": 2}),
            confirmed_at_ms: 10,
        };
        let second = stream_decision("req-1", None);
        store.append_event(session_id, Some("chat_1.jsonl"), Some("parent-1"), &first);
        store.append_event(session_id, None, None, &second);
        let events_dir = root
            .path()
            .join("plugin-audit")
            .join("sessions")
            .join(session_id);
        assert!(events_dir.join("events.jsonl").is_file());
        let index = read_index_from_disk(&root, session_id);
        assert_eq!(index.schema_version, PLUGIN_AUDIT_SCHEMA_VERSION);
        assert_eq!(index.session_id, session_id);
        assert_eq!(index.file_stem, "chat_1.jsonl");
        assert_eq!(index.parent_session_id.as_deref(), Some("parent-1"));
        assert!(!index.truncated);
        let records = store.read_events(session_id);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].event, first);
        assert_eq!(records[1].event, second);
        assert_eq!(records[0].schema_version, PLUGIN_AUDIT_SCHEMA_VERSION);
        assert!(!records[0].audit_id.is_empty());
        assert!(records[0].timestamp_ms > 0);
        let mut file = OpenOptions::new()
            .append(true)
            .open(events_dir.join("events.jsonl"))
            .expect("open events");
        file.write_all(b"{not json\n{\"truncated\":true}\n")
            .expect("corrupt lines");
        let records = store.read_events(session_id);
        assert_eq!(records.len(), 2);
    }

    #[test]
    fn append_event_returns_the_persisted_audit_id() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let event = stream_decision("req-1", None);
        let first = store.append_event("session-1", Some("chat.jsonl"), None, &event);
        let second = store.append_event("session-1", None, None, &event);
        let persisted: Vec<Option<String>> = store
            .read_events("session-1")
            .into_iter()
            .map(|record| Some(record.audit_id))
            .collect();
        assert_eq!(persisted, vec![first, second]);
        assert_eq!(store.append_event("a/b", None, None, &event), None);

        let blocked = tempfile::tempdir().expect("tempdir");
        fs::write(blocked.path().join("plugin-audit"), b"file").expect("blocking file");
        let store = PluginAuditStore::new(blocked.path());
        assert_eq!(store.append_event("session-1", None, None, &event), None);
    }

    #[test]
    fn read_events_keeps_valid_records_around_invalid_utf8_lines() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        store.append_event(
            "session-utf8",
            Some("utf8.jsonl"),
            None,
            &stream_decision("req-1", None),
        );
        let events_path = root
            .path()
            .join("plugin-audit")
            .join("sessions")
            .join("session-utf8")
            .join("events.jsonl");
        let mut file = OpenOptions::new()
            .append(true)
            .open(&events_path)
            .expect("open events");
        file.write_all(b"{\"truncated\":true,\"value\":\"\xff\xfe\"}\n")
            .expect("invalid utf8 line");
        let records = store.read_events("session-utf8");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].request_id(), Some("req-1"));
    }

    #[test]
    fn gc_preserves_blobs_when_a_session_events_cannot_be_read() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let payload = b"keep me";
        let outcome = store.store_blob("session-live", payload).expect("blob");
        store.append_event(
            "session-live",
            Some("live.jsonl"),
            None,
            &stream_decision("req-1", Some(&outcome.sha256)),
        );
        let broken_dir = root
            .path()
            .join("plugin-audit")
            .join("sessions")
            .join("session-broken");
        fs::create_dir_all(broken_dir.join("events.jsonl")).expect("broken events directory");
        assert!(store.delete_session("session-missing").is_err());
        assert_eq!(
            store.read_blob(&outcome.sha256).expect("read"),
            Some(payload.to_vec())
        );
    }

    #[test]
    fn failed_append_records_gap_on_next_success() {
        let root = tempfile::tempdir().expect("tempdir");
        let blocker = root.path().join("plugin-audit");
        fs::write(&blocker, b"block").expect("blocker");
        let store = PluginAuditStore::new(root.path());
        store.append_event(
            "session-gap",
            Some("session-gap.jsonl"),
            None,
            &stream_decision("req-1", None),
        );
        fs::remove_file(&blocker).expect("remove blocker");
        store.append_event(
            "session-gap",
            Some("session-gap.jsonl"),
            None,
            &stream_decision("req-2", None),
        );
        let records = store.read_events("session-gap");
        assert_eq!(records.len(), 2);
        assert!(matches!(
            &records[0].event,
            PluginAuditEvent::PluginAuditUnavailable { .. }
        ));
        assert!(records[0].truncated);
        assert_eq!(records[1].request_id(), Some("req-2"));
        assert!(records[1].truncated);
        assert!(read_index_from_disk(&root, "session-gap").truncated);
    }

    #[test]
    fn invalid_session_id_and_file_stem_are_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        for invalid in ["", "a/b", "a\\b", "..", "x..y", "bad\0id", "."] {
            assert!(store.store_blob(invalid, b"data").is_err(), "{invalid:?}");
            assert!(store.read_events(invalid).is_empty(), "{invalid:?}");
            store.append_event(
                invalid,
                Some("ok"),
                None,
                &PluginAuditEvent::PluginAuditUnavailable {
                    detail: "x".to_owned(),
                },
            );
            assert!(store.update_file_stem(invalid, "ok").is_err());
            assert!(
                store
                    .fork_session(invalid, "target", "target.jsonl", None)
                    .is_err()
            );
            assert!(store.delete_session(invalid).is_err());
        }
        for invalid_stem in ["", "a/b", "a\\b", "..", "x..y", "bad\0stem", "."] {
            assert!(store.update_file_stem("session-1", invalid_stem).is_err());
            assert!(
                store
                    .fork_session("source", "target", invalid_stem, None)
                    .is_err()
            );
        }
        let sessions_dir = root.path().join("plugin-audit").join("sessions");
        let entries: Vec<_> = match fs::read_dir(&sessions_dir) {
            Ok(entries) => entries.filter_map(|entry| entry.ok()).collect(),
            Err(_) => Vec::new(),
        };
        assert!(entries.is_empty());
        assert!(store.read_blob("not-a-sha").is_err());
        let uppercase = "A".repeat(64);
        assert!(store.read_blob(&uppercase).is_err());
    }

    #[test]
    fn blobs_are_content_addressed_deduplicated_and_atomically_written() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let payload = b"same plugin output";
        let first = store.store_blob("session-1", payload).expect("first blob");
        let second = store.store_blob("session-1", payload).expect("second blob");
        assert_eq!(first.sha256, second.sha256);
        assert!(!first.truncated);
        assert!(!second.truncated);
        assert_eq!(first.sha256.len(), 64);
        assert!(
            first
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert_eq!(
            store.read_blob(&first.sha256).expect("read"),
            Some(payload.to_vec())
        );
        let blobs_dir = root.path().join("plugin-audit").join("blobs");
        let names: Vec<String> = fs::read_dir(&blobs_dir)
            .expect("blobs dir")
            .filter_map(|entry| {
                entry
                    .ok()
                    .and_then(|entry| entry.file_name().into_string().ok())
            })
            .collect();
        assert_eq!(names, vec![first.sha256.clone()]);
        let missing = "0".repeat(64);
        assert_eq!(store.read_blob(&missing).expect("missing"), None);
        assert!(store.read_blob("xyz").is_err());
    }

    #[test]
    fn session_blob_quota_truncates_without_writing_and_marks_session() {
        assert_eq!(DEFAULT_SESSION_BLOB_QUOTA_BYTES, 64 * 1024 * 1024);
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::with_blob_quota(root.path(), 12);
        let first = store
            .store_blob("session-1", b"12345678")
            .expect("first blob");
        assert!(!first.truncated);
        let second = store
            .store_blob("session-1", b"abcdefgh")
            .expect("second blob");
        assert!(second.truncated);
        assert_eq!(store.read_blob(&second.sha256).expect("read"), None);
        assert!(read_index_from_disk(&root, "session-1").truncated);
        let duplicate = store
            .store_blob("session-1", b"12345678")
            .expect("duplicate blob");
        assert!(!duplicate.truncated);
        store.append_event(
            "session-1",
            Some("session-1.jsonl"),
            None,
            &stream_decision("req-1", None),
        );
        let records = store.read_events("session-1");
        assert_eq!(records.len(), 1);
        assert!(records[0].truncated);
    }

    #[test]
    fn default_quota_rejects_blob_larger_than_sixty_four_mebibytes() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let oversized = vec![0u8; (DEFAULT_SESSION_BLOB_QUOTA_BYTES + 1) as usize];
        let outcome = store
            .store_blob("session-1", &oversized)
            .expect("store result");
        assert!(outcome.truncated);
        assert_eq!(store.read_blob(&outcome.sha256).expect("read"), None);
    }

    #[test]
    fn update_file_stem_does_not_create_an_audit_session_without_audit_data() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        store
            .update_file_stem("session-1", "chat_new.jsonl")
            .expect("no-op update");
        assert!(!root.path().join("plugin-audit").exists());
    }

    #[test]
    fn update_file_stem_preserves_session_directory_and_index_fields() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        store.append_event(
            "session-1",
            Some("chat_old.jsonl"),
            Some("parent"),
            &stream_decision("req-1", None),
        );
        store
            .update_file_stem("session-1", "chat_new.jsonl")
            .expect("update");
        let session_dir = root
            .path()
            .join("plugin-audit")
            .join("sessions")
            .join("session-1");
        assert!(session_dir.join("events.jsonl").is_file());
        let index = read_index_from_disk(&root, "session-1");
        assert_eq!(index.file_stem, "chat_new.jsonl");
        assert_eq!(index.parent_session_id.as_deref(), Some("parent"));
        assert_eq!(store.read_events("session-1").len(), 1);
    }

    #[test]
    fn fork_copies_retained_events_shares_blobs_and_delete_gc_cleans_orphans() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let payload = b"shared snapshot body";
        let outcome = store.store_blob("session-source", payload).expect("blob");
        let keep = stream_decision("req-keep", Some(&outcome.sha256));
        let drop_event = stream_decision("req-drop", None);
        store.append_event("session-source", Some("source.jsonl"), None, &keep);
        store.append_event("session-source", None, None, &drop_event);
        let retained: HashSet<String> = ["req-keep".to_owned()].into_iter().collect();
        store
            .fork_session(
                "session-source",
                "session-fork",
                "fork.jsonl",
                Some(&retained),
            )
            .expect("fork");
        let fork_records = store.read_events("session-fork");
        assert_eq!(fork_records.len(), 1);
        assert_eq!(fork_records[0].event, keep);
        let fork_index = read_index_from_disk(&root, "session-fork");
        assert_eq!(
            fork_index.parent_session_id.as_deref(),
            Some("session-source")
        );
        assert_eq!(fork_index.file_stem, "fork.jsonl");
        assert_eq!(
            store.read_blob(&outcome.sha256).expect("read"),
            Some(payload.to_vec())
        );
        store
            .delete_session("session-source")
            .expect("delete source");
        assert_eq!(
            store.read_blob(&outcome.sha256).expect("read after delete"),
            Some(payload.to_vec())
        );
        let blobs_dir = root.path().join("plugin-audit").join("blobs");
        fs::write(
            blobs_dir.join(format!("{}.tmp.1.2", outcome.sha256)),
            b"partial",
        )
        .expect("stale temporary");
        fs::write(blobs_dir.join("f".repeat(64)), b"orphan").expect("orphan blob");
        store.delete_session("session-fork").expect("delete fork");
        assert_eq!(
            store
                .read_blob(&outcome.sha256)
                .expect("read after fork delete"),
            None
        );
        let remaining: Vec<String> = fs::read_dir(&blobs_dir)
            .expect("blobs dir")
            .filter_map(|entry| {
                entry
                    .ok()
                    .and_then(|entry| entry.file_name().into_string().ok())
            })
            .collect();
        assert!(remaining.is_empty(), "{remaining:?}");
    }

    #[test]
    fn referenced_blobs_collects_every_sha256_field() {
        let event = PluginAuditEvent::PluginRetryAttempt {
            request_id: "req".to_owned(),
            build: "build".to_owned(),
            attempt: 1,
            provider_attempt: 2,
            trigger: "fail".to_owned(),
            plugin_id: "p".to_owned(),
            reason: "r".to_owned(),
            discarded_sha256: Some("discard".to_owned()),
            parameters: serde_json::json!({"x": 1}),
            contexts_sha256: Some("contexts".to_owned()),
            overlay_sha256: Some("overlay".to_owned()),
            usage: AuditTokenUsage {
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4,
            },
        };
        assert_eq!(
            event.referenced_blobs(),
            vec!["discard", "contexts", "overlay"]
        );
        let snapshot = PluginAuditEvent::PluginRequestSnapshot {
            request_id: "req".to_owned(),
            build: "build".to_owned(),
            attempt: 1,
            provider_attempt: 1,
            sha256: "snapshot".to_owned(),
            kind: RequestSnapshotKind::RequestBase,
            body_sha256: Some("body".to_owned()),
            summary: serde_json::json!({}),
            truncated: false,
        };
        assert_eq!(snapshot.referenced_blobs(), vec!["snapshot", "body"]);
        let overlay = PluginAuditEvent::PluginRequestOverlay {
            request_id: "req".to_owned(),
            build: "build".to_owned(),
            attempt: 1,
            provider_attempt: 1,
            plugin_id: "p".to_owned(),
            plugin_version: "1".to_owned(),
            submitted: true,
            applied: true,
            reason: None,
            edits: vec![AuditOverlayEdit {
                message_id: "m1".to_owned(),
                field: "text".to_owned(),
                original_sha256: Some("orig".to_owned()),
                rewritten_sha256: Some("rewrite".to_owned()),
                chars: 3,
                truncated: false,
            }],
            inserted_ids: vec![AuditInsertedMessage {
                id: "m2".to_owned(),
                role: "user".to_owned(),
                sha256: "inserted".to_owned(),
                chars: 4,
                truncated: false,
            }],
            tools_before: Vec::new(),
            tools_after: Vec::new(),
            drop_tool_messages: false,
            repairs: Vec::new(),
            base_sha256: Some("base".to_owned()),
            effective_sha256: Some("effective".to_owned()),
        };
        assert_eq!(
            overlay.referenced_blobs(),
            vec!["orig", "rewrite", "inserted", "base", "effective"]
        );
    }

    #[test]
    fn assistant_metadata_records_round_trip() {
        let estimate = PluginViewEstimateRecord {
            base_estimated: 10,
            effective_estimated: 12,
            provider_prompt_tokens: 8,
            provider_delta_tokens: 2,
            sent: true,
        };
        let value = serde_json::to_value(&estimate).expect("serialize estimate");
        let round_trip: PluginViewEstimateRecord =
            serde_json::from_value(value).expect("deserialize estimate");
        assert_eq!(round_trip, estimate);
        let replay = PluginReplayMeta {
            plugin_id: "p".to_owned(),
            attempt: 2,
        };
        assert_eq!(
            serde_json::to_value(&replay).expect("serialize replay"),
            serde_json::json!({"plugin_id": "p", "attempt": 2})
        );
        let audit_ref = PluginAuditRef {
            request_id: "req".to_owned(),
            audit_id: "audit".to_owned(),
        };
        assert_eq!(
            serde_json::from_value::<PluginAuditRef>(
                serde_json::to_value(&audit_ref).expect("serialize audit ref")
            )
            .expect("deserialize audit ref"),
            audit_ref
        );
    }

    #[test]
    fn store_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PluginAuditStore>();
    }

    #[test]
    fn deleting_another_session_keeps_a_blob_stored_before_its_event() {
        let root = tempfile::tempdir().expect("tempdir");
        let store = PluginAuditStore::new(root.path());
        let payload = b"unflushed snapshot payload";
        let outcome = store
            .store_blob("session-live", payload)
            .expect("store blob");
        PluginAuditStore::new(root.path())
            .delete_session("session-other")
            .expect("delete other session");
        assert_eq!(
            store.read_blob(&outcome.sha256).expect("read blob"),
            Some(payload.to_vec())
        );
    }
}
