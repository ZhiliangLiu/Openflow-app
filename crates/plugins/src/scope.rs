use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::contracts::{
    MediaBinding, MediaHandle, NodeBinding, NodeLease, PackageDigest, PermissionGrants,
    PluginError, PluginErrorCode, PluginGeneration, PluginId, ProjectScope,
};

pub const MAX_SCOPE_ENTRIES: usize = 4096;
pub const NODE_LEASE_TTL: Duration = Duration::from_secs(600);
pub const MEDIA_HANDLE_TTL: Duration = Duration::from_secs(1800);

#[derive(Clone)]
pub struct PluginScope {
    inner: Arc<ScopeInner>,
}

struct ScopeInner {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    grants: PermissionGrants,
    state: Mutex<ScopeState>,
}

#[derive(Default)]
struct ScopeState {
    project: Option<ProjectScope>,
    nodes: HashMap<String, NodeEntry>,
    media: HashMap<String, MediaEntry>,
}

struct NodeEntry {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    expires_at: Instant,
    binding: NodeBinding,
}

struct MediaEntry {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    expires_at: Instant,
    binding: MediaBinding,
}

impl PluginScope {
    pub fn new(
        plugin: PluginId,
        digest: PackageDigest,
        generation: PluginGeneration,
        grants: PermissionGrants,
    ) -> Self {
        Self {
            inner: Arc::new(ScopeInner {
                plugin,
                digest,
                generation,
                grants,
                state: Mutex::new(ScopeState::default()),
            }),
        }
    }

    pub fn plugin_id(&self) -> &PluginId {
        &self.inner.plugin
    }

    pub fn package_digest(&self) -> &PackageDigest {
        &self.inner.digest
    }

    pub fn generation(&self) -> PluginGeneration {
        self.inner.generation
    }

    pub fn grants(&self) -> &PermissionGrants {
        &self.inner.grants
    }

    pub fn set_project(&self, project: Option<ProjectScope>) {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        state.project = project;
        match project {
            Some(project) => state.nodes.retain(|_, entry| {
                entry.binding.project_id() == project.project_id()
                    && entry.binding.epoch() == project.epoch()
            }),
            None => state.nodes.clear(),
        }
    }

    pub fn project(&self) -> Option<ProjectScope> {
        self.lock_state().project
    }

    pub fn issue_node(&self, binding: NodeBinding) -> Result<NodeLease, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if state.nodes.len() + state.media.len() >= MAX_SCOPE_ENTRIES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let token = new_token();
        state.nodes.insert(
            token.clone(),
            NodeEntry {
                plugin: self.inner.plugin.clone(),
                digest: self.inner.digest.clone(),
                generation: self.inner.generation,
                expires_at: now + NODE_LEASE_TTL,
                binding,
            },
        );
        Ok(NodeLease::new(token))
    }

    pub fn issue_media(&self, binding: MediaBinding) -> Result<MediaHandle, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if state.nodes.len() + state.media.len() >= MAX_SCOPE_ENTRIES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let token = new_token();
        state.media.insert(
            token.clone(),
            MediaEntry {
                plugin: self.inner.plugin.clone(),
                digest: self.inner.digest.clone(),
                generation: self.inner.generation,
                expires_at: now + MEDIA_HANDLE_TTL,
                binding,
            },
        );
        Ok(MediaHandle::new(token))
    }

    pub fn resolve_node(&self, lease: &NodeLease) -> Result<NodeBinding, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        let Some(entry) = state.nodes.get(lease.token()) else {
            return Err(stale_handle());
        };
        if entry.plugin != self.inner.plugin
            || entry.digest != self.inner.digest
            || entry.generation != self.inner.generation
        {
            return Err(stale_handle());
        }
        if let Some(project) = state.project {
            let mismatched = entry.binding.project_id() != project.project_id()
                || entry.binding.epoch() != project.epoch();
            if mismatched {
                return Err(stale_handle());
            }
        }
        Ok(entry.binding.clone())
    }

    pub fn resolve_media(&self, handle: &MediaHandle) -> Result<MediaBinding, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        let Some(entry) = state.media.get(handle.token()) else {
            return Err(stale_handle());
        };
        if entry.plugin != self.inner.plugin
            || entry.digest != self.inner.digest
            || entry.generation != self.inner.generation
        {
            return Err(stale_handle());
        }
        Ok(entry.binding.clone())
    }

    pub fn revoke_node(&self, lease: &NodeLease) {
        let mut state = self.lock_state();
        state.nodes.remove(lease.token());
    }

    pub fn revoke_all(&self) {
        let mut state = self.lock_state();
        state.nodes.clear();
        state.media.clear();
    }

    pub fn len(&self) -> usize {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        state.nodes.len() + state.media.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock_state(&self) -> MutexGuard<'_, ScopeState> {
        match self.inner.state.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn new_token() -> String {
    Uuid::new_v4().as_simple().to_string()
}

fn purge_expired(state: &mut ScopeState, now: Instant) {
    state.nodes.retain(|_, entry| entry.expires_at > now);
    state.media.retain(|_, entry| entry.expires_at > now);
}

fn stale_handle() -> PluginError {
    PluginError::new(PluginErrorCode::StaleHandle)
}
