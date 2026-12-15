use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::contracts::{
    CaptureBinding, CaptureLease, DownloadBinding, DownloadHandle, MediaBinding, MediaHandle,
    MediaLease, NodeBinding, NodeLease, PackageDigest, PermissionGrants, PluginError,
    PluginErrorCode, PluginGeneration, PluginId, ProjectScope, TabBinding, TabLease,
};

pub const MAX_SCOPE_ENTRIES: usize = 4096;
pub const NODE_LEASE_TTL: Duration = Duration::from_secs(600);
pub const MEDIA_HANDLE_TTL: Duration = Duration::from_secs(1800);
pub const TAB_LEASE_TTL: Duration = Duration::from_secs(3600);
pub const CAPTURE_LEASE_TTL: Duration = Duration::from_secs(1800);
pub const DOWNLOAD_HANDLE_TTL: Duration = Duration::from_secs(1800);
pub const MAX_MEDIA_LEASE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_LEASED_MEDIA_BYTES: u64 = 512 * 1024 * 1024;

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
    leased: HashMap<String, LeaseEntry>,
    tabs: HashMap<String, TabEntry>,
    captures: HashMap<String, CaptureEntry>,
    downloads: HashMap<String, DownloadEntry>,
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

struct LeaseEntry {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    expires_at: Instant,
    lease: MediaLease,
}

struct TabEntry {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    expires_at: Instant,
    binding: TabBinding,
}

struct CaptureEntry {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    expires_at: Instant,
    binding: CaptureBinding,
}

struct DownloadEntry {
    plugin: PluginId,
    digest: PackageDigest,
    generation: PluginGeneration,
    expires_at: Instant,
    binding: DownloadBinding,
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
        let previous = state.project;
        let project_changed = match (previous, project) {
            (Some(previous), Some(next)) => {
                previous.project_id() != next.project_id() || previous.epoch() != next.epoch()
            }
            (None, None) => false,
            (Some(_), None) | (None, Some(_)) => true,
        };
        state.project = project;
        if project_changed {
            state.media.clear();
            state.leased.clear();
            state.tabs.clear();
            state.downloads.clear();
        }
        match project {
            Some(project) => {
                state.nodes.retain(|_, entry| {
                    entry.binding.project_id() == project.project_id()
                        && entry.binding.epoch() == project.epoch()
                });
                state.captures.retain(|_, entry| {
                    entry.binding.node().project_id() == project.project_id()
                        && entry.binding.node().epoch() == project.epoch()
                });
            }
            None => {
                state.nodes.clear();
                state.captures.clear();
                state.downloads.clear();
            }
        }
    }

    pub fn project(&self) -> Option<ProjectScope> {
        self.lock_state().project
    }

    pub fn issue_node(&self, binding: NodeBinding) -> Result<NodeLease, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if total_entries(&state) >= MAX_SCOPE_ENTRIES {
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
        if total_entries(&state) >= MAX_SCOPE_ENTRIES {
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

    pub fn lease_media(&self, leases: Vec<MediaLease>) -> Result<MediaLeaseGuard, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if total_entries(&state).saturating_add(leases.len()) > MAX_SCOPE_ENTRIES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let mut leased_bytes = state.lease_bytes();
        for lease in &leases {
            let bytes = lease.bytes().len() as u64;
            if bytes > MAX_MEDIA_LEASE_BYTES {
                return Err(PluginError::new(PluginErrorCode::ResourceLimit));
            }
            leased_bytes = leased_bytes.saturating_add(bytes);
        }
        if leased_bytes > MAX_LEASED_MEDIA_BYTES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let mut handles = Vec::with_capacity(leases.len());
        for lease in leases {
            let token = new_token();
            handles.push(MediaHandle::new(token.clone()));
            state.leased.insert(
                token,
                LeaseEntry {
                    plugin: self.inner.plugin.clone(),
                    digest: self.inner.digest.clone(),
                    generation: self.inner.generation,
                    expires_at: now + MEDIA_HANDLE_TTL,
                    lease,
                },
            );
        }
        Ok(MediaLeaseGuard {
            scope: self.clone(),
            handles,
        })
    }

    pub fn resolve_leased_media(&self, handle: &MediaHandle) -> Result<MediaLease, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        let Some(entry) = state.leased.get(handle.token()) else {
            return Err(stale_handle());
        };
        if entry.plugin != self.inner.plugin
            || entry.digest != self.inner.digest
            || entry.generation != self.inner.generation
        {
            return Err(stale_handle());
        }
        Ok(entry.lease.clone())
    }

    pub fn revoke_leased_media(&self, handle: &MediaHandle) {
        let mut state = self.lock_state();
        state.leased.remove(handle.token());
    }

    pub fn issue_tab(&self, binding: TabBinding) -> Result<TabLease, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if total_entries(&state) >= MAX_SCOPE_ENTRIES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let token = new_token();
        state.tabs.insert(
            token.clone(),
            TabEntry {
                plugin: self.inner.plugin.clone(),
                digest: self.inner.digest.clone(),
                generation: self.inner.generation,
                expires_at: now + TAB_LEASE_TTL,
                binding,
            },
        );
        Ok(TabLease::new(token))
    }

    pub fn resolve_tab(&self, lease: &TabLease) -> Result<TabBinding, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        let Some(entry) = state.tabs.get(lease.token()) else {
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

    pub fn issue_capture(&self, binding: CaptureBinding) -> Result<CaptureLease, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if total_entries(&state) >= MAX_SCOPE_ENTRIES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let token = new_token();
        state.captures.insert(
            token.clone(),
            CaptureEntry {
                plugin: self.inner.plugin.clone(),
                digest: self.inner.digest.clone(),
                generation: self.inner.generation,
                expires_at: now + CAPTURE_LEASE_TTL,
                binding,
            },
        );
        Ok(CaptureLease::new(token))
    }

    pub fn resolve_capture(&self, lease: &CaptureLease) -> Result<CaptureBinding, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        let Some(entry) = state.captures.get(lease.token()) else {
            return Err(stale_handle());
        };
        if entry.plugin != self.inner.plugin
            || entry.digest != self.inner.digest
            || entry.generation != self.inner.generation
        {
            return Err(stale_handle());
        }
        if let Some(project) = state.project {
            let mismatched = entry.binding.node().project_id() != project.project_id()
                || entry.binding.node().epoch() != project.epoch();
            if mismatched {
                return Err(stale_handle());
            }
        }
        Ok(entry.binding.clone())
    }

    pub fn find_capture_lease_by_id(&self, capture_id: &str) -> Option<CaptureLease> {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        state.captures.iter().find_map(|(token, entry)| {
            (entry.binding.capture_id() == capture_id).then(|| CaptureLease::new(token.clone()))
        })
    }

    pub fn has_capture_for_node(&self, binding: &NodeBinding) -> bool {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        state
            .captures
            .values()
            .any(|entry| entry.binding.node() == binding)
    }

    pub fn take_captures(&self) -> Vec<(CaptureLease, CaptureBinding)> {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        std::mem::take(&mut state.captures)
            .into_iter()
            .map(|(token, entry)| (CaptureLease::new(token), entry.binding))
            .collect()
    }

    pub fn take_captures_for_node(
        &self,
        binding: &NodeBinding,
    ) -> Vec<(CaptureLease, CaptureBinding)> {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        let tokens: Vec<String> = state
            .captures
            .iter()
            .filter(|(_, entry)| entry.binding.node() == binding)
            .map(|(token, _)| token.clone())
            .collect();
        tokens
            .into_iter()
            .filter_map(|token| {
                state
                    .captures
                    .remove(&token)
                    .map(|entry| (CaptureLease::new(token), entry.binding))
            })
            .collect()
    }

    pub fn revoke_tab(&self, lease: &TabLease) {
        let mut state = self.lock_state();
        state.tabs.remove(lease.token());
    }

    pub fn revoke_capture(&self, lease: &CaptureLease) {
        let mut state = self.lock_state();
        state.captures.remove(lease.token());
    }

    pub fn issue_download(&self, binding: DownloadBinding) -> Result<DownloadHandle, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        if total_entries(&state) >= MAX_SCOPE_ENTRIES {
            return Err(PluginError::new(PluginErrorCode::ResourceLimit));
        }
        let token = new_token();
        state.downloads.insert(
            token.clone(),
            DownloadEntry {
                plugin: self.inner.plugin.clone(),
                digest: self.inner.digest.clone(),
                generation: self.inner.generation,
                expires_at: now + DOWNLOAD_HANDLE_TTL,
                binding,
            },
        );
        Ok(DownloadHandle::new(token))
    }

    pub fn resolve_download(
        &self,
        handle: &DownloadHandle,
    ) -> Result<DownloadBinding, PluginError> {
        let mut state = self.lock_state();
        let now = Instant::now();
        purge_expired(&mut state, now);
        let Some(entry) = state.downloads.get(handle.token()) else {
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

    pub fn revoke_download(&self, handle: &DownloadHandle) {
        let mut state = self.lock_state();
        state.downloads.remove(handle.token());
    }

    pub fn revoke_browser_handles(&self) {
        let mut state = self.lock_state();
        state.tabs.clear();
        state.captures.clear();
        state.downloads.clear();
    }

    pub fn revoke_all(&self) {
        let mut state = self.lock_state();
        state.nodes.clear();
        state.media.clear();
        state.leased.clear();
        state.tabs.clear();
        state.captures.clear();
        state.downloads.clear();
    }

    pub fn len(&self) -> usize {
        let mut state = self.lock_state();
        purge_expired(&mut state, Instant::now());
        total_entries(&state)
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

impl ScopeState {
    fn lease_bytes(&self) -> u64 {
        self.leased.values().fold(0_u64, |total, entry| {
            total.saturating_add(entry.lease.bytes().len() as u64)
        })
    }
}

fn total_entries(state: &ScopeState) -> usize {
    state.nodes.len()
        + state.media.len()
        + state.leased.len()
        + state.tabs.len()
        + state.captures.len()
        + state.downloads.len()
}

fn purge_expired(state: &mut ScopeState, now: Instant) {
    state.nodes.retain(|_, entry| entry.expires_at > now);
    state.media.retain(|_, entry| entry.expires_at > now);
    state.leased.retain(|_, entry| entry.expires_at > now);
    state.tabs.retain(|_, entry| entry.expires_at > now);
    state.captures.retain(|_, entry| entry.expires_at > now);
    state.downloads.retain(|_, entry| entry.expires_at > now);
}

pub struct MediaLeaseGuard {
    scope: PluginScope,
    handles: Vec<MediaHandle>,
}

impl std::ops::Deref for MediaLeaseGuard {
    type Target = [MediaHandle];

    fn deref(&self) -> &[MediaHandle] {
        &self.handles
    }
}

impl Drop for MediaLeaseGuard {
    fn drop(&mut self) {
        for handle in &self.handles {
            self.scope.revoke_leased_media(handle);
        }
    }
}

fn stale_handle() -> PluginError {
    PluginError::new(PluginErrorCode::StaleHandle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{MediaBinding, NodeBinding, PermissionSet, PluginMediaType};

    fn browser_scope() -> PluginScope {
        PluginScope::new(
            PluginId::parse("acme.browser").expect("plugin"),
            PackageDigest::from_bytes(b"package"),
            PluginGeneration::new(1),
            PermissionGrants::approve_all(&PermissionSet::default()),
        )
    }

    fn capture_binding(project: ProjectScope) -> CaptureBinding {
        CaptureBinding::new(
            "capture-1".to_owned(),
            "tab-1".to_owned(),
            NodeBinding::new(
                project,
                "canvas.md",
                1,
                1,
                "image-1",
                "revision-1",
                PluginMediaType::Image,
            ),
        )
    }

    #[test]
    fn project_switch_revokes_tabs_downloads_and_foreign_captures() {
        let scope = browser_scope();
        let tab = scope
            .issue_tab(TabBinding::new(
                "tab-1".to_owned(),
                "https://example.com".to_owned(),
            ))
            .expect("tab");
        let capture = scope
            .issue_capture(capture_binding(ProjectScope::new(1, 1, 1)))
            .expect("capture");
        let download = scope
            .issue_download(DownloadBinding::new(
                "download-1".to_owned(),
                "capture-1".to_owned(),
                PluginMediaType::Image,
                4,
                "digest".to_owned(),
                false,
            ))
            .expect("download");
        assert!(scope.resolve_tab(&tab).is_ok());
        assert!(scope.resolve_capture(&capture).is_ok());
        assert!(scope.resolve_download(&download).is_ok());

        scope.set_project(Some(ProjectScope::new(1, 1, 1)));
        assert!(scope.resolve_tab(&tab).is_err());
        assert!(scope.resolve_download(&download).is_err());
        assert!(scope.resolve_capture(&capture).is_ok());

        scope.set_project(Some(ProjectScope::new(2, 2, 2)));
        assert!(scope.resolve_capture(&capture).is_err());
        assert!(scope.is_empty());
    }

    #[test]
    fn same_project_snapshot_revision_keeps_browser_handles() {
        let scope = browser_scope();
        scope.set_project(Some(ProjectScope::new(1, 1, 1)));
        let tab = scope
            .issue_tab(TabBinding::new(
                "tab-1".to_owned(),
                "https://example.com".to_owned(),
            ))
            .expect("tab");
        let download = scope
            .issue_download(DownloadBinding::new(
                "download-1".to_owned(),
                "capture-1".to_owned(),
                PluginMediaType::Image,
                4,
                "digest".to_owned(),
                false,
            ))
            .expect("download");
        let media = scope
            .issue_media(MediaBinding::new("media-1", PluginMediaType::Image))
            .expect("media");
        scope.set_project(Some(ProjectScope::new(1, 1, 2)));
        assert!(scope.resolve_tab(&tab).is_ok());
        assert!(scope.resolve_download(&download).is_ok());
        assert!(scope.resolve_media(&media).is_ok());
        scope.set_project(None);
        assert!(scope.resolve_tab(&tab).is_err());
        assert!(scope.resolve_download(&download).is_err());
        assert!(scope.resolve_media(&media).is_err());
    }

    #[test]
    fn revoke_all_clears_browser_handles() {
        let scope = browser_scope();
        let tab = scope
            .issue_tab(TabBinding::new(
                "tab-1".to_owned(),
                "https://example.com".to_owned(),
            ))
            .expect("tab");
        let capture = scope
            .issue_capture(capture_binding(ProjectScope::new(1, 1, 1)))
            .expect("capture");
        let download = scope
            .issue_download(DownloadBinding::new(
                "download-1".to_owned(),
                "capture-1".to_owned(),
                PluginMediaType::Image,
                4,
                "digest".to_owned(),
                false,
            ))
            .expect("download");
        scope.revoke_all();
        assert!(scope.resolve_tab(&tab).is_err());
        assert!(scope.resolve_capture(&capture).is_err());
        assert!(scope.resolve_download(&download).is_err());
        assert!(scope.is_empty());
    }
}
