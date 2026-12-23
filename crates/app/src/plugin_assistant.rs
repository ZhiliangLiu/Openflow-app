use std::collections::{HashMap, HashSet};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use agent::SessionStore as _;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::adapters::plugin_host::plugin_segment;
use crate::adapters::run_admission::AgentManager;
use crate::adapters::session_store::WorkspaceSessionStore;
use crate::plugins_runtime::{
    ActivationBinding, BINDING_PUBLISHED, PluginCoordinator, plugin_error_to_app_error,
};
use crate::*;

const MAX_TRANSCRIPT_TEXT_BYTES: usize = 64 * 1024;
const DEFAULT_TOOL_OUTPUT_BYTES: u64 = 64 * 1024;
const HARD_TOOL_OUTPUT_BYTES: u64 = 512 * 1024;
const DEFAULT_FILE_READ_BYTES: u64 = 64 * 1024;
const HARD_FILE_READ_BYTES: u64 = 1024 * 1024;
const DEFAULT_REQUEST_CONTEXT_CHARS: u32 = 8192;
const HARD_REQUEST_CONTEXT_CHARS: u32 = 32768;
pub(crate) const DEFAULT_MAX_SYSTEM_PROMPT_CHARS: usize = 100_000;
pub(crate) const MIN_MAX_SYSTEM_PROMPT_CHARS: usize = 8_000;
pub(crate) const MAX_MAX_SYSTEM_PROMPT_CHARS: usize = 100_000;
const POLICY_AUDIT_SESSION_ID: &str = "host-policy";

const ALL_CONTRIBUTIONS: [plugins::AssistantContribution; 12] = [
    plugins::AssistantContribution::Skills,
    plugins::AssistantContribution::Teams,
    plugins::AssistantContribution::Sections,
    plugins::AssistantContribution::ReplaceAll,
    plugins::AssistantContribution::Tools,
    plugins::AssistantContribution::Commands,
    plugins::AssistantContribution::BeforeTurn,
    plugins::AssistantContribution::AfterAssistant,
    plugins::AssistantContribution::Request,
    plugins::AssistantContribution::StreamGate,
    plugins::AssistantContribution::ToolResults,
    plugins::AssistantContribution::Surfaces,
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RegistryAssistant {
    #[serde(default)]
    pub(crate) skills: bool,
    #[serde(default)]
    pub(crate) teams: bool,
    #[serde(default)]
    pub(crate) sections: bool,
    #[serde(default)]
    pub(crate) replace_all: bool,
    #[serde(default)]
    pub(crate) tools: bool,
    #[serde(default)]
    pub(crate) commands: bool,
    #[serde(default)]
    pub(crate) before_turn: bool,
    #[serde(default)]
    pub(crate) after_assistant: bool,
    #[serde(default)]
    pub(crate) request: bool,
    #[serde(default)]
    pub(crate) stream_gate: bool,
    #[serde(default)]
    pub(crate) tool_results: bool,
    #[serde(default)]
    pub(crate) surfaces: bool,
    #[serde(default)]
    pub(crate) retry_enabled: bool,
    #[serde(default)]
    pub(crate) policy_enabled: bool,
    #[serde(default)]
    pub(crate) order: u32,
}

impl RegistryAssistant {
    pub(crate) fn get(&self, kind: plugins::AssistantContribution) -> bool {
        match kind {
            plugins::AssistantContribution::Skills => self.skills,
            plugins::AssistantContribution::Teams => self.teams,
            plugins::AssistantContribution::Sections => self.sections,
            plugins::AssistantContribution::ReplaceAll => self.replace_all,
            plugins::AssistantContribution::Tools => self.tools,
            plugins::AssistantContribution::Commands => self.commands,
            plugins::AssistantContribution::BeforeTurn => self.before_turn,
            plugins::AssistantContribution::AfterAssistant => self.after_assistant,
            plugins::AssistantContribution::Request => self.request,
            plugins::AssistantContribution::StreamGate => self.stream_gate,
            plugins::AssistantContribution::ToolResults => self.tool_results,
            plugins::AssistantContribution::Surfaces => self.surfaces,
        }
    }

    pub(crate) fn set(&mut self, kind: plugins::AssistantContribution, enabled: bool) {
        match kind {
            plugins::AssistantContribution::Skills => self.skills = enabled,
            plugins::AssistantContribution::Teams => self.teams = enabled,
            plugins::AssistantContribution::Sections => self.sections = enabled,
            plugins::AssistantContribution::ReplaceAll => self.replace_all = enabled,
            plugins::AssistantContribution::Tools => self.tools = enabled,
            plugins::AssistantContribution::Commands => self.commands = enabled,
            plugins::AssistantContribution::BeforeTurn => self.before_turn = enabled,
            plugins::AssistantContribution::AfterAssistant => self.after_assistant = enabled,
            plugins::AssistantContribution::Request => self.request = enabled,
            plugins::AssistantContribution::StreamGate => self.stream_gate = enabled,
            plugins::AssistantContribution::ToolResults => self.tool_results = enabled,
            plugins::AssistantContribution::Surfaces => self.surfaces = enabled,
        }
    }

    pub(crate) fn install(
        contributions: &plugins::AssistantContributions,
        grants: &plugins::PermissionGrants,
        order: u32,
    ) -> Self {
        let mut assistant = Self {
            order,
            ..Self::default()
        };
        for kind in ALL_CONTRIBUTIONS {
            if assistant_declares(contributions, kind) {
                let authorized = assistant_kind_authorized(contributions, grants, kind);
                assistant.set(kind, default_switch(kind, authorized));
            }
        }
        assistant
    }

    pub(crate) fn upgrade(
        old: Option<&Self>,
        old_contributions: Option<&plugins::AssistantContributions>,
        new_contributions: &plugins::AssistantContributions,
        new_grants: &plugins::PermissionGrants,
        order: u32,
    ) -> Self {
        let mut assistant = Self {
            order,
            ..Self::default()
        };
        for kind in ALL_CONTRIBUTIONS {
            if !assistant_declares(new_contributions, kind) {
                continue;
            }
            let authorized = assistant_kind_authorized(new_contributions, new_grants, kind);
            let value = match old {
                None => default_switch(kind, authorized),
                Some(old) => {
                    let previously_declared = old_contributions
                        .is_none_or(|contributions| assistant_declares(contributions, kind));
                    if previously_declared {
                        old.get(kind)
                    } else {
                        default_switch(kind, authorized)
                    }
                }
            };
            assistant.set(kind, value && authorized);
        }
        if let Some(old) = old {
            assistant.retry_enabled = old.retry_enabled;
            assistant.policy_enabled = old.policy_enabled;
        }
        assistant.sanitize(new_contributions, new_grants);
        assistant
    }

    pub(crate) fn sanitize(
        &mut self,
        contributions: &plugins::AssistantContributions,
        grants: &plugins::PermissionGrants,
    ) {
        for kind in ALL_CONTRIBUTIONS {
            let enabled = self.get(kind)
                && assistant_declares(contributions, kind)
                && assistant_kind_authorized(contributions, grants, kind);
            self.set(kind, enabled);
        }
        self.retry_enabled = self.retry_enabled && grants.assistant_retry();
        self.policy_enabled = self.policy_enabled && grants.assistant_policy();
    }

    pub(crate) fn revoke_permissions(&mut self) {
        self.sections = false;
        self.replace_all = false;
        self.tools = false;
        self.commands = false;
        self.before_turn = false;
        self.after_assistant = false;
        self.request = false;
        self.stream_gate = false;
        self.tool_results = false;
        self.surfaces = false;
        self.retry_enabled = false;
        self.policy_enabled = false;
    }
}

pub(crate) fn is_assistant_manifest(manifest: &plugins::PluginManifest) -> bool {
    manifest.world() == plugins::PluginWorld::Interactive
        && (*manifest.wit_version() == semver::Version::new(1, 4, 0)
            || *manifest.wit_version() == semver::Version::new(1, 5, 0))
}

pub(crate) fn assistant_declares(
    contributions: &plugins::AssistantContributions,
    kind: plugins::AssistantContribution,
) -> bool {
    match kind {
        plugins::AssistantContribution::Skills => contributions.skills(),
        plugins::AssistantContribution::Teams => contributions.teams(),
        plugins::AssistantContribution::Sections => contributions.sections().is_some(),
        plugins::AssistantContribution::ReplaceAll => contributions
            .sections()
            .is_some_and(|sections| sections.replace_all()),
        plugins::AssistantContribution::Tools => !contributions.tools().is_empty(),
        plugins::AssistantContribution::Commands => !contributions.commands().is_empty(),
        plugins::AssistantContribution::BeforeTurn => contributions.before_turn().is_some(),
        plugins::AssistantContribution::AfterAssistant => contributions.after_assistant().is_some(),
        plugins::AssistantContribution::Request => contributions.request().is_some(),
        plugins::AssistantContribution::StreamGate => contributions.stream().is_some(),
        plugins::AssistantContribution::ToolResults => contributions.tool_results().is_some(),
        plugins::AssistantContribution::Surfaces => !contributions.surfaces().is_empty(),
    }
}

pub(crate) fn assistant_kind_authorized(
    contributions: &plugins::AssistantContributions,
    grants: &plugins::PermissionGrants,
    kind: plugins::AssistantContribution,
) -> bool {
    if !assistant_declares(contributions, kind) {
        return false;
    }
    match kind {
        plugins::AssistantContribution::Skills | plugins::AssistantContribution::Teams => true,
        plugins::AssistantContribution::Sections => grants.assistant_prompt(),
        plugins::AssistantContribution::ReplaceAll => grants.assistant_prompt_replace(),
        plugins::AssistantContribution::Tools => grants.assistant_tools(),
        plugins::AssistantContribution::Commands => grants.assistant_commands(),
        plugins::AssistantContribution::BeforeTurn => grants.assistant_input(),
        plugins::AssistantContribution::AfterAssistant => grants.assistant_observe(),
        plugins::AssistantContribution::Request => grants.assistant_step(),
        plugins::AssistantContribution::StreamGate => grants.assistant_stream(),
        plugins::AssistantContribution::ToolResults => grants.assistant_tool_results(),
        plugins::AssistantContribution::Surfaces => grants.assistant_surface(),
    }
}

fn default_switch(kind: plugins::AssistantContribution, authorized: bool) -> bool {
    kind != plugins::AssistantContribution::ReplaceAll && authorized
}

/// Effective contribution switches after declaration and grant filtering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AssistantSwitches {
    skills: bool,
    teams: bool,
    sections: bool,
    replace_all: bool,
    tools: bool,
    commands: bool,
    before_turn: bool,
    after_assistant: bool,
    request: bool,
    stream_gate: bool,
    tool_results: bool,
    surfaces: bool,
}

impl AssistantSwitches {
    /// Returns whether one contribution kind is declared, authorized and on.
    pub(crate) fn enabled(&self, kind: plugins::AssistantContribution) -> bool {
        match kind {
            plugins::AssistantContribution::Skills => self.skills,
            plugins::AssistantContribution::Teams => self.teams,
            plugins::AssistantContribution::Sections => self.sections,
            plugins::AssistantContribution::ReplaceAll => self.replace_all,
            plugins::AssistantContribution::Tools => self.tools,
            plugins::AssistantContribution::Commands => self.commands,
            plugins::AssistantContribution::BeforeTurn => self.before_turn,
            plugins::AssistantContribution::AfterAssistant => self.after_assistant,
            plugins::AssistantContribution::Request => self.request,
            plugins::AssistantContribution::StreamGate => self.stream_gate,
            plugins::AssistantContribution::ToolResults => self.tool_results,
            plugins::AssistantContribution::Surfaces => self.surfaces,
        }
    }

    fn set(&mut self, kind: plugins::AssistantContribution, enabled: bool) {
        match kind {
            plugins::AssistantContribution::Skills => self.skills = enabled,
            plugins::AssistantContribution::Teams => self.teams = enabled,
            plugins::AssistantContribution::Sections => self.sections = enabled,
            plugins::AssistantContribution::ReplaceAll => self.replace_all = enabled,
            plugins::AssistantContribution::Tools => self.tools = enabled,
            plugins::AssistantContribution::Commands => self.commands = enabled,
            plugins::AssistantContribution::BeforeTurn => self.before_turn = enabled,
            plugins::AssistantContribution::AfterAssistant => self.after_assistant = enabled,
            plugins::AssistantContribution::Request => self.request = enabled,
            plugins::AssistantContribution::StreamGate => self.stream_gate = enabled,
            plugins::AssistantContribution::ToolResults => self.tool_results = enabled,
            plugins::AssistantContribution::Surfaces => self.surfaces = enabled,
        }
    }

    /// Returns whether at least one hook-instance contribution is enabled.
    pub(crate) fn hook_required(&self) -> bool {
        self.sections || self.replace_all || self.before_turn || self.after_assistant
    }

    pub(crate) fn runtime_required(&self) -> bool {
        self.sections
            || self.replace_all
            || self.request
            || self.stream_gate
            || self.tool_results
    }
}

pub(crate) fn effective_switches(
    assistant: Option<&RegistryAssistant>,
    contributions: &plugins::AssistantContributions,
    grants: &plugins::PermissionGrants,
) -> AssistantSwitches {
    let mut switches = AssistantSwitches::default();
    let Some(assistant) = assistant else {
        return switches;
    };
    for kind in ALL_CONTRIBUTIONS {
        if assistant.get(kind) && assistant_kind_authorized(contributions, grants, kind) {
            switches.set(kind, true);
        }
    }
    switches
}

pub(crate) fn contribution_states(
    assistant: Option<&RegistryAssistant>,
    contributions: &plugins::AssistantContributions,
    grants: &plugins::PermissionGrants,
) -> Vec<plugins::ContributionState> {
    ALL_CONTRIBUTIONS
        .into_iter()
        .filter(|kind| assistant_declares(contributions, *kind))
        .map(|kind| contribution_state(assistant, contributions, grants, kind))
        .collect()
}

fn contribution_state(
    assistant: Option<&RegistryAssistant>,
    contributions: &plugins::AssistantContributions,
    grants: &plugins::PermissionGrants,
    kind: plugins::AssistantContribution,
) -> plugins::ContributionState {
    let authorized = assistant_kind_authorized(contributions, grants, kind);
    let enabled = assistant.is_some_and(|assistant| assistant.get(kind)) && authorized;
    plugins::ContributionState::new(kind, authorized, enabled)
}

pub(crate) fn assistant_team_roots(
    handle: &AppHandle,
) -> Vec<crate::adapters::team_catalog::PluginTeamRoot> {
    handle
        .0
        .plugins
        .assistant_plugin_snapshot()
        .into_iter()
        .filter(|snapshot| {
            snapshot
                .switches
                .enabled(plugins::AssistantContribution::Teams)
        })
        .filter_map(|snapshot| {
            let unpacked = snapshot.unpacked_dir?;
            Some(crate::adapters::team_catalog::PluginTeamRoot::new(
                snapshot.plugin_id.as_str().to_owned(),
                snapshot.plugin.name.clone(),
                snapshot.plugin.version.clone(),
                snapshot.plugin.package_digest.clone(),
                unpacked.join("teams"),
            )
            .with_allowed_teams(
                snapshot
                    .content_selection
                    .as_ref()
                    .map(|selection| selection.teams.iter().cloned().collect()),
            ))
        })
        .collect()
}

/// One enabled, active 1.4.0 assistant plugin in extension order.
#[derive(Clone, Debug)]
pub(crate) struct AssistantPluginSnapshot {
    /// Identity used in session records and model-facing metadata.
    pub(crate) plugin: agent::extensions::PluginRef,
    /// Plugin id for typed calls and registry lookups.
    pub(crate) plugin_id: plugins::PluginId,
    /// Command namespace short name declared by the manifest.
    pub(crate) short_name: Option<String>,
    /// Assistant contributions declared by the active manifest.
    pub(crate) contributions: plugins::AssistantContributions,
    /// Effective grants after intersecting approved and declared permissions.
    pub(crate) grants: plugins::PermissionGrants,
    /// Effective contribution switches after authorization filtering.
    pub(crate) switches: AssistantSwitches,
    /// Revision bumped by `host-assistant.sections-changed`.
    pub(crate) sections_revision: u64,
    /// Revision bumped when this plugin's switches or order change.
    pub(crate) switches_revision: u64,
    /// Read-only unpacked resource directory for skills, teams and tool schemas.
    pub(crate) unpacked_dir: Option<PathBuf>,
    /// Current hook instance state.
    pub(crate) hook_status: PluginAssistantHookStatus,
    pub(crate) wit_version: semver::Version,
    pub(crate) runtime_status: PluginAssistantHookStatus,
    pub(crate) content_selection: Option<plugins::ContentSelection>,
    pub(crate) policy_limits: Option<plugins::RuntimeLimits>,
    pub(crate) retry_enabled: bool,
    pub(crate) policy_enabled: bool,
}

impl AssistantPluginSnapshot {
    pub(crate) fn content_allows_skill(&self, name: &str) -> bool {
        self.content_selection
            .as_ref()
            .is_none_or(|selection| selection.skills.iter().any(|skill| skill == name))
    }

    pub(crate) fn content_allows_team(&self, name: &str) -> bool {
        self.content_selection
            .as_ref()
            .is_none_or(|selection| selection.teams.iter().any(|team| team == name))
    }

    pub(crate) fn content_allows_tool(&self, name: &str) -> bool {
        self.content_selection
            .as_ref()
            .is_none_or(|selection| selection.tools.iter().any(|tool| tool == name))
    }

    pub(crate) fn content_allows_command(&self, name: &str) -> bool {
        self.content_selection
            .as_ref()
            .is_none_or(|selection| selection.commands.iter().any(|command| command == name))
    }
}

pub(crate) struct PendingAssistantConfirmation {
    pub(crate) plugin: plugins::PluginId,
    pub(crate) sender: oneshot::Sender<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SurfaceCacheKey {
    plugin_id: plugins::PluginId,
    surface_id: String,
    slot: plugins::AssistantSurfaceSlot,
    scope: Option<plugins::RunScope>,
    session_id: Option<String>,
    message_id: Option<String>,
    locale: String,
    assistant_revision: u64,
}

#[derive(Clone)]
struct SurfaceCacheEntry {
    revision: u64,
    tree: plugins::UiTree,
}

#[derive(Default)]
pub(crate) struct SurfaceCache {
    entries: HashMap<SurfaceCacheKey, SurfaceCacheEntry>,
    revisions: HashMap<(plugins::PluginId, String), (u64, u64)>,
    next_revision: u64,
}

impl SurfaceCache {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.revisions.clear();
    }

    fn clear_plugin(&mut self, plugin: &plugins::PluginId) {
        self.entries.retain(|key, _| &key.plugin_id != plugin);
        self.revisions.retain(|(owner, _), _| owner != plugin);
    }

    fn current_revision(
        &self,
        plugin: &plugins::PluginId,
        surface_id: &str,
        assistant_revision: u64,
    ) -> Option<u64> {
        self.revisions
            .get(&(plugin.clone(), surface_id.to_owned()))
            .and_then(|(revision, generation)| {
                (*generation == assistant_revision).then_some(*revision)
            })
    }

    fn next_revision(&mut self) -> u64 {
        self.next_revision = self.next_revision.saturating_add(1);
        self.next_revision
    }
}

fn ensure_available(handle: &AppHandle) -> Result<(), plugins::PluginError> {
    handle
        .state()
        .available()
        .map_err(|_| plugins::PluginError::new(plugins::PluginErrorCode::Cancelled))
}

fn stale_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::StaleHandle)
}

fn capability_unavailable() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)
}

fn permission_denied() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::PermissionDenied)
}

fn cancelled_error() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::Cancelled)
}

fn invalid_input() -> plugins::PluginError {
    plugins::PluginError::new(plugins::PluginErrorCode::InvalidInput)
}

/// Model-facing tool name prefix `plg_<sha256(plugin-id)[..8]>_`.
pub(crate) fn tool_prefix(plugin: &plugins::PluginId) -> String {
    let digest = plugins::PackageDigest::from_bytes(plugin.as_str().as_bytes()).to_hex();
    let prefix: String = digest.chars().take(8).collect();
    format!("plg_{prefix}_")
}

/// Model-facing tool name for one declared assistant tool.
pub(crate) fn tool_model_name(plugin: &plugins::PluginId, name: &str) -> String {
    format!("{}{}", tool_prefix(plugin), name)
}

fn collision_error(locale: &str, english: String, chinese: String) -> AppError {
    let message = if locale.starts_with("zh") {
        chinese
    } else {
        english
    };
    plugins::PluginError::new(plugins::PluginErrorCode::InvalidPackage)
        .into_app_error(Some(&message))
}

pub(crate) fn emit_plugin_assistant_changed(
    handle: &AppHandle,
    plugin: plugins::PluginId,
) {
    handle
        .state()
        .emit(AppEvent::PluginAssistantChanged { plugin });
}

enum AssistantInstance {
    Hook,
    Main,
    Runtime,
}

impl PluginCoordinator {
    /// Monotonic counter bumped on any assistant-visible state change.
    #[cfg(test)]
    pub(crate) fn assistant_revision(&self) -> u64 {
        self.assistant_revision.load(Ordering::SeqCst)
    }

    pub(crate) fn bump_assistant_revision(&self) -> u64 {
        self.assistant_revision
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1)
    }

    pub(crate) fn assistant_plugin_text(
        &self,
        plugin: &plugins::PluginId,
        locale: &str,
        key: &str,
    ) -> String {
        let state = self.state();
        state
            .plugins
            .get(plugin)
            .and_then(|record| record.handle.as_ref())
            .and_then(|handle| handle.translate(locale, key))
            .unwrap_or_else(|| key.to_owned())
    }

    /// Returns enabled, active 1.4.0 assistant plugins in extension order.
    pub(crate) fn assistant_plugin_snapshot(&self) -> Vec<AssistantPluginSnapshot> {
        let state = self.state();
        let mut entries = Vec::new();
        for record in state.plugins.values() {
            if !record.enabled || !matches!(&record.status, PluginRuntimeStatus::Active) {
                continue;
            }
            let Some(assistant) = record.assistant.as_ref() else {
                continue;
            };
            let Some(binding) = record.binding.as_ref() else {
                continue;
            };
            if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                continue;
            }
            let Some(handle) = record.handle.as_ref() else {
                continue;
            };
            if handle.state() != plugins::PluginState::Active {
                continue;
            }
            let contributions = binding.manifest.contributions().assistant().clone();
            let grants = binding.effective_grants();
            let switches = effective_switches(Some(assistant), &contributions, &grants);
            let short_name = contributions.short_name().map(str::to_owned);
            let snapshot = AssistantPluginSnapshot {
                plugin: agent::extensions::PluginRef {
                    id: record.plugin.as_str().to_owned(),
                    name: record.name.clone(),
                    version: record.version.to_string(),
                    package_digest: record.digest.to_hex(),
                },
                plugin_id: record.plugin.clone(),
                short_name,
                contributions,
                grants,
                switches,
                sections_revision: record.sections_revision,
                switches_revision: record.assistant_revision,
                unpacked_dir: record.unpacked_dir.clone(),
                hook_status: record.hook_status.clone(),
                wit_version: binding.manifest.wit_version().clone(),
                runtime_status: record.runtime_status.clone(),
                content_selection: record.content_selection.clone(),
                policy_limits: record.policy_limits,
                retry_enabled: assistant.retry_enabled,
                policy_enabled: assistant.policy_enabled,
            };
            entries.push((assistant.order, record.plugin.clone(), snapshot));
        }
        entries.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        entries.into_iter().map(|(_, _, snapshot)| snapshot).collect()
    }

    async fn assistant_instance(
        &self,
        plugin: &plugins::PluginId,
        instance: AssistantInstance,
    ) -> Result<(plugins::PluginHandle, Arc<ActivationBinding>), plugins::PluginError> {
        if matches!(instance, AssistantInstance::Runtime) {
            let reconcile = {
                let state = self.state();
                let record = state.plugins.get(plugin).ok_or_else(stale_error)?;
                if !record.enabled || !matches!(&record.status, PluginRuntimeStatus::Active) {
                    return Err(stale_error());
                }
                let binding = record.binding.clone().ok_or_else(stale_error)?;
                if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                    return Err(stale_error());
                }
                let switches = effective_switches(
                    record.assistant.as_ref(),
                    binding.manifest.contributions().assistant(),
                    &binding.effective_grants(),
                );
                matches!(&record.runtime_status, PluginAssistantHookStatus::Inactive)
                    && switches.runtime_required()
            };
            if reconcile && let Ok(handle) = self.handle() {
                self.reconcile_assistant_runtime(&handle, plugin).await;
            }
        }
        let state = self.state();
        let record = state.plugins.get(plugin).ok_or_else(stale_error)?;
        if !record.enabled || !matches!(&record.status, PluginRuntimeStatus::Active) {
            return Err(stale_error());
        }
        let binding = record.binding.clone().ok_or_else(stale_error)?;
        if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
            return Err(stale_error());
        }
        match instance {
            AssistantInstance::Hook => {
                let handle = match (&record.hook_status, &record.hook_handle) {
                    (PluginAssistantHookStatus::ResourceLimited, _) => {
                        return Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::ResourceLimit,
                        ));
                    }
                    (PluginAssistantHookStatus::Active, Some(handle)) => handle.clone(),
                    _ => return Err(stale_error()),
                };
                if binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .as_ref()
                    != Some(&handle.generation())
                {
                    return Err(stale_error());
                }
                Ok((handle, binding))
            }
            AssistantInstance::Main => {
                let handle = record.handle.clone().ok_or_else(stale_error)?;
                Ok((handle, binding))
            }
            AssistantInstance::Runtime => {
                let handle = match (&record.runtime_status, &record.runtime_handle) {
                    (PluginAssistantHookStatus::ResourceLimited, _) => {
                        return Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::ResourceLimit,
                        ));
                    }
                    (PluginAssistantHookStatus::Active, Some(handle)) => handle.clone(),
                    _ => return Err(stale_error()),
                };
                if binding
                    .runtime_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .as_ref()
                    != Some(&handle.generation())
                {
                    return Err(stale_error());
                }
                Ok((handle, binding))
            }
        }
    }

    fn observe_assistant_error(&self, target: &plugins::PluginHandle, error: &plugins::PluginError) {
        if target.state() != plugins::PluginState::Faulted {
            return;
        }
        let Ok(handle) = self.handle() else {
            return;
        };
        let app_error = plugin_error_to_app_error(target, error.clone());
        self.mark_runtime_fault(&handle, target, &app_error);
    }

    fn ensure_assistant_main_available(
        &self,
        plugin: &plugins::PluginId,
        handle: &plugins::PluginHandle,
    ) -> Result<(), plugins::PluginError> {
        if self.plugin_action_running(plugin, handle.generation()) {
            return Err(plugins::PluginError::new(
                plugins::PluginErrorCode::PluginBusy,
            ));
        }
        Ok(())
    }

    /// Calls `guest-assistant.prompt-sections` on the plugin's hook instance.
    pub(crate) async fn assistant_prompt_sections(
        &self,
        plugin: &plugins::PluginId,
        request: plugins::PromptRequest,
        cancel: CancellationToken,
    ) -> Result<Vec<plugins::PromptSection>, plugins::PluginError> {
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Hook).await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .sections()
            .map(|sections| Duration::from_secs(u64::from(sections.timeout_secs())));
        let result = handle.prompt_sections(request, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    /// Calls `guest-assistant.before-turn` on the plugin's hook instance.
    pub(crate) async fn assistant_before_turn(
        &self,
        plugin: &plugins::PluginId,
        input: plugins::TurnInput,
        cancel: CancellationToken,
    ) -> Result<plugins::TurnDecision, plugins::PluginError> {
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Hook).await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .before_turn()
            .map(|before_turn| Duration::from_secs(u64::from(before_turn.timeout_secs())));
        let result = handle.before_turn(input, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    /// Calls `guest-assistant.after-assistant` on the plugin's hook instance.
    pub(crate) async fn assistant_after_assistant(
        &self,
        plugin: &plugins::PluginId,
        reply: plugins::AssistantReply,
        cancel: CancellationToken,
    ) -> Result<plugins::ReplyDecision, plugins::PluginError> {
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Hook).await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .after_assistant()
            .map(|after_assistant| {
                Duration::from_secs(u64::from(after_assistant.timeout_secs()))
            });
        let result = handle.after_assistant(reply, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_prompt_layout(
        &self,
        plugin: &plugins::PluginId,
        request: plugins::PromptRequestV15,
        cancel: CancellationToken,
    ) -> Result<plugins::PromptLayoutResult, plugins::PluginError> {
        let (handle, binding) = self
            .assistant_instance(plugin, AssistantInstance::Runtime)
            .await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .sections()
            .and_then(|sections| sections.timeout_ms())
            .map(|timeout_ms| Duration::from_millis(u64::from(timeout_ms)));
        let result = handle.prompt_layout(request, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_before_model_request(
        &self,
        plugin: &plugins::PluginId,
        request: plugins::ModelRequest,
        cancel: CancellationToken,
    ) -> Result<plugins::RequestExtension, plugins::PluginError> {
        let (handle, binding) = self
            .assistant_instance(plugin, AssistantInstance::Runtime)
            .await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .request()
            .map(|request| Duration::from_millis(u64::from(request.timeout_ms())));
        let result = handle.before_model_request(request, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_stream_gate(
        &self,
        plugin: &plugins::PluginId,
        event: plugins::StreamEvent,
        cancel: CancellationToken,
    ) -> Result<plugins::StreamDecision, plugins::PluginError> {
        let (handle, binding) = self
            .assistant_instance(plugin, AssistantInstance::Runtime)
            .await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .stream()
            .map(|stream| Duration::from_millis(u64::from(stream.call_timeout_ms())));
        let result = handle.stream_gate(event, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_after_tool_result(
        &self,
        plugin: &plugins::PluginId,
        value: plugins::ToolResultInput,
        cancel: CancellationToken,
    ) -> Result<plugins::ToolResultDecision, plugins::PluginError> {
        let (handle, binding) = self
            .assistant_instance(plugin, AssistantInstance::Runtime)
            .await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .tool_results()
            .map(|tool_results| Duration::from_millis(u64::from(tool_results.timeout_ms())));
        let result = handle.after_tool_result(value, cancel, timeout).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_render_surface(
        &self,
        plugin: &plugins::PluginId,
        request: plugins::SurfaceRequest,
        cancel: CancellationToken,
    ) -> Result<String, plugins::PluginError> {
        let (handle, _) = self.assistant_instance(plugin, AssistantInstance::Main).await?;
        self.ensure_assistant_main_available(plugin, &handle)?;
        let result = handle.render_assistant_surface(request, cancel).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_surface_event(
        &self,
        plugin: &plugins::PluginId,
        surface_id: String,
        event_json: String,
        cancel: CancellationToken,
    ) -> Result<String, plugins::PluginError> {
        let (handle, _) = self.assistant_instance(plugin, AssistantInstance::Main).await?;
        self.ensure_assistant_main_available(plugin, &handle)?;
        let result = handle
            .on_assistant_surface_event(surface_id, event_json, cancel)
            .await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    /// Calls `guest-assistant.invoke-tool` on the main instance.
    /// Fails fast with `plugins.plugin_busy` while the plugin runs a node action.
    pub(crate) async fn assistant_invoke_tool(
        &self,
        plugin: &plugins::PluginId,
        name: &str,
        arguments_json: &str,
        cancel: CancellationToken,
    ) -> Result<plugins::ToolOutput, plugins::PluginError> {
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Main).await?;
        let timeout = binding
            .manifest
            .contributions()
            .assistant()
            .tools()
            .iter()
            .find(|tool| tool.name() == name)
            .map(|tool| Duration::from_secs(u64::from(tool.timeout_secs())))
            .ok_or_else(capability_unavailable)?;
        self.ensure_assistant_main_available(plugin, &handle)?;
        let result = handle
            .invoke_tool(name, arguments_json, cancel, Some(timeout))
            .await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    /// Calls `guest-assistant.run-command` on the main instance.
    /// Fails fast with `plugins.plugin_busy` while the plugin runs a node action.
    pub(crate) async fn assistant_run_command(
        &self,
        plugin: &plugins::PluginId,
        name: &str,
        args: &str,
        session_id: &str,
        cancel: CancellationToken,
    ) -> Result<plugins::CommandResult, plugins::PluginError> {
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Main).await?;
        if !binding
            .manifest
            .contributions()
            .assistant()
            .commands()
            .iter()
            .any(|command| command.name() == name)
        {
            return Err(capability_unavailable());
        }
        self.ensure_assistant_main_available(plugin, &handle)?;
        let result = handle.run_command(name, args, session_id, cancel, None).await;
        if let Err(error) = &result {
            self.observe_assistant_error(&handle, error);
        }
        result
    }

    pub(crate) async fn assistant_sections_changed_for_call(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        self.binding_for_call(call)?;
        let plugin = call.plugin().clone();
        let changed = {
            let mut state = self.state_mut();
            match state.plugins.get_mut(&plugin) {
                Some(record) if record.enabled => {
                    record.sections_revision = record.sections_revision.saturating_add(1);
                    true
                }
                Some(_) | None => false,
            }
        };
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(handle, plugin);
        }
        Ok(())
    }

    pub(crate) async fn assistant_contribution_states_for_call(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
    ) -> Result<Vec<plugins::ContributionState>, plugins::PluginError> {
        ensure_available(handle)?;
        let binding = self.binding_for_call(call)?;
        let state = self.state();
        let record = state.plugins.get(call.plugin()).ok_or_else(stale_error)?;
        let contributions = binding.manifest.contributions().assistant();
        let grants = binding.effective_grants();
        Ok(contribution_states(
            record.assistant.as_ref(),
            contributions,
            &grants,
        ))
    }

    pub(crate) async fn assistant_set_contributions_for_call(
        &self,
        handle: &AppHandle,
        call: &plugins::CallContext,
        kinds: Vec<plugins::AssistantContribution>,
        enabled: bool,
    ) -> Result<Vec<plugins::ContributionState>, plugins::PluginError> {
        ensure_available(handle)?;
        let hook_instance = {
            let state = self.state();
            state
                .plugins
                .get(call.plugin())
                .and_then(|record| record.binding.as_ref())
                .and_then(|binding| {
                    *binding
                        .hook_generation
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                })
                .is_some_and(|generation| generation == call.generation())
        };
        if hook_instance
            || !matches!(
                call.purpose(),
                plugins::CallPurpose::SettingsEvent | plugins::CallPurpose::AssistantCommand
            )
        {
            return Err(permission_denied());
        }
        let binding = self.binding_for_call(call)?;
        let contributions = binding.manifest.contributions().assistant().clone();
        let grants = binding.effective_grants();
        for kind in &kinds {
            if !assistant_declares(&contributions, *kind) {
                return Err(capability_unavailable());
            }
        }
        for kind in &kinds {
            if !assistant_kind_authorized(&contributions, &grants, *kind) {
                return Err(permission_denied());
            }
        }
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        let plugin = call.plugin().clone();
        if !enabled {
            let changed = self
                .persist_assistant_switches(handle, &plugin, &kinds, false)
                .await?;
            if changed {
                self.reconcile_assistant_hook(handle, &plugin).await;
                self.reconcile_assistant_runtime(handle, &plugin).await;
            }
            return self.assistant_states_for_kinds(handle, &plugin, &kinds);
        }
        let all_enabled = {
            let state = self.state();
            let record = state.plugins.get(&plugin).ok_or_else(stale_error)?;
            record.assistant.as_ref().is_some_and(|assistant| {
                kinds
                    .iter()
                    .all(|kind| assistant.get(*kind) && assistant_kind_authorized(&contributions, &grants, *kind))
            })
        };
        if all_enabled {
            return self.assistant_states_for_kinds(handle, &plugin, &kinds);
        }
        let request_id = uuid::Uuid::new_v4().simple().to_string();
        let mut requested: Vec<plugins::AssistantContribution> = Vec::new();
        for kind in &kinds {
            if !requested.contains(kind) {
                requested.push(*kind);
            }
        }
        let (sender, receiver) = oneshot::channel();
        {
            let mut pending = self
                .pending_assistant_confirmations
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            pending.insert(
                request_id.clone(),
                PendingAssistantConfirmation {
                    plugin: plugin.clone(),
                    sender,
                },
            );
        }
        let listening = {
            let mut state = handle.state();
            if state
                .events
                .as_ref()
                .is_none_or(|events| events.receiver_count() == 0)
            {
                false
            } else {
                state.emit(AppEvent::PluginContributionConfirmRequested {
                    request_id: request_id.clone(),
                    plugin: plugin.clone(),
                    plugin_name: binding.manifest.name().to_owned(),
                    kinds: requested,
                });
                true
            }
        };
        if !listening {
            self.remove_pending_contribution_confirmation(&request_id);
            return Err(permission_denied());
        }
        let approved = {
            let _suspension = call.suspend_deadline();
            tokio::select! {
                biased;
                () = call.cancellation().cancelled() => {
                    self.remove_pending_contribution_confirmation(&request_id);
                    return Err(cancelled_error());
                }
                reply = receiver => match reply {
                    Ok(approved) => approved,
                    Err(_) => return Err(cancelled_error()),
                },
            }
        };
        if approved {
            self.binding_for_call(call)?;
            let changed = self
                .persist_assistant_switches(handle, &plugin, &kinds, true)
                .await?;
            if changed {
                self.reconcile_assistant_hook(handle, &plugin).await;
                self.reconcile_assistant_runtime(handle, &plugin).await;
            }
        }
        self.assistant_states_for_kinds(handle, &plugin, &kinds)
    }

    pub(crate) async fn assistant_set_content_selection_for_call(
        &self,
        call: &plugins::CallContext,
        selection: plugins::ContentSelection,
    ) -> Result<plugins::ContentSelection, plugins::PluginError> {
        let handle = self.handle().map_err(|_| cancelled_error())?;
        ensure_available(&handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        if !call_is_main(&binding, call)
            || !matches!(
                call.purpose(),
                plugins::CallPurpose::SettingsEvent | plugins::CallPurpose::AssistantCommand
            )
        {
            return Err(permission_denied());
        }
        let (unpacked_dir, enabled) = {
            let state = self.state();
            let record = state.plugins.get(call.plugin()).ok_or_else(stale_error)?;
            (record.unpacked_dir.clone(), record.enabled)
        };
        if !enabled {
            return Err(stale_error());
        }
        let declared = declared_content_names(
            unpacked_dir.as_deref(),
            binding.manifest.contributions().assistant(),
        );
        validate_content_selection(&selection, &declared)?;
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        let Some(entry) = registry.find_mut(call.plugin()) else {
            return Err(stale_error());
        };
        entry.content_selection = Some(selection.clone());
        self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
            .await
            .map_err(|error| {
                if error.code() == plugins::PluginErrorCode::StaleHandle {
                    stale_error()
                } else {
                    error
                }
            })?;
        drop(guard);
        let changed = {
            let mut state = self.state_mut();
            if let Some(record) = state.plugins.get_mut(call.plugin()) {
                record.content_selection = Some(selection.clone());
                record.assistant_revision = record.assistant_revision.saturating_add(1);
                true
            } else {
                false
            }
        };
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(&handle, call.plugin().clone());
        }
        Ok(selection)
    }

    pub(crate) async fn assistant_surfaces_changed_for_call(
        &self,
        call: &plugins::CallContext,
    ) -> Result<(), plugins::PluginError> {
        let handle = self.handle().map_err(|_| cancelled_error())?;
        ensure_available(&handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        if !call_is_main(&binding, call) {
            return Err(permission_denied());
        }
        let changed = {
            let mut state = self.state_mut();
            match state.plugins.get_mut(call.plugin()) {
                Some(record) if record.enabled => {
                    record.assistant_revision = record.assistant_revision.saturating_add(1);
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(&handle, call.plugin().clone());
        }
        Ok(())
    }

    pub(crate) async fn assistant_request_policy_for_call(
        &self,
        call: &plugins::CallContext,
        changes: Vec<plugins::PolicyChange>,
    ) -> Result<plugins::RuntimeLimits, plugins::PluginError> {
        let handle = self.handle().map_err(|_| cancelled_error())?;
        ensure_available(&handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        if !call_is_main(&binding, call)
            || !matches!(
                call.purpose(),
                plugins::CallPurpose::SettingsEvent | plugins::CallPurpose::AssistantCommand
            )
        {
            return Err(permission_denied());
        }
        let grants = binding.effective_grants();
        if !grants.assistant_policy() {
            return Err(permission_denied());
        }
        let (policy_enabled, stored_limits) = {
            let state = self.state();
            let record = state.plugins.get(call.plugin()).ok_or_else(stale_error)?;
            (
                record
                    .assistant
                    .as_ref()
                    .is_some_and(|assistant| assistant.policy_enabled),
                record.policy_limits,
            )
        };
        if !policy_enabled {
            return Err(permission_denied());
        }
        let base_limits = normalized_runtime_limits(stored_limits);
        if changes.is_empty() {
            return Ok(base_limits);
        }
        let (_, confirmation_changes) = build_policy_confirmation(base_limits, &changes)?;
        let confirmation_id = uuid::Uuid::new_v4().simple().to_string();
        let plugin = call.plugin().clone();
        let (sender, receiver) = oneshot::channel();
        {
            let mut pending = self
                .pending_policy_confirmations
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            pending.insert(
                confirmation_id.clone(),
                PendingAssistantConfirmation {
                    plugin: plugin.clone(),
                    sender,
                },
            );
        }
        let listening = {
            let mut state = handle.state();
            if state
                .events
                .as_ref()
                .is_none_or(|events| events.receiver_count() == 0)
            {
                false
            } else {
                state.emit(AppEvent::PluginPolicyConfirmRequested {
                    confirmation_id: confirmation_id.clone(),
                    plugin_id: plugin.as_str().to_owned(),
                    plugin_name: binding.manifest.name().to_owned(),
                    changes: confirmation_changes,
                });
                true
            }
        };
        if !listening {
            self.remove_pending_policy_confirmation(&confirmation_id);
            return Err(permission_denied());
        }
        let approved = {
            let _suspension = call.suspend_deadline();
            tokio::select! {
                biased;
                () = call.cancellation().cancelled() => {
                    self.remove_pending_policy_confirmation(&confirmation_id);
                    return Err(cancelled_error());
                }
                reply = receiver => match reply {
                    Ok(approved) => approved,
                    Err(_) => return Err(cancelled_error()),
                },
            }
        };
        if !approved {
            return Err(permission_denied());
        }
        self.binding_for_call(call)?;
        call.check()?;
        let latest_stored = {
            let state = self.state();
            let record = state.plugins.get(&plugin).ok_or_else(stale_error)?;
            if !record
                .assistant
                .as_ref()
                .is_some_and(|assistant| assistant.policy_enabled)
            {
                return Err(permission_denied());
            }
            record.policy_limits
        };
        let mut limits = normalized_runtime_limits(latest_stored);
        for change in &changes {
            apply_policy_change(&mut limits, change.key, change.value)?;
        }
        let cancel = CancellationToken::new();
        let storage = self.storage()?;
        let guard = self.registry_lock.lock().await;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        let Some(entry) = registry.find_mut(&plugin) else {
            return Err(stale_error());
        };
        entry.policy_limits = Some(limits);
        self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
            .await
            .map_err(|error| {
                if error.code() == plugins::PluginErrorCode::StaleHandle {
                    stale_error()
                } else {
                    error
                }
            })?;
        drop(guard);
        let changed = {
            let mut state = self.state_mut();
            if let Some(record) = state.plugins.get_mut(&plugin) {
                record.policy_limits = Some(limits);
                record.assistant_revision = record.assistant_revision.saturating_add(1);
                true
            } else {
                false
            }
        };
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(&handle, plugin.clone());
        }
        self.record_policy_state_audit(&handle, &plugin, limits);
        Ok(limits)
    }

    pub(crate) async fn assistant_read_transcript_for_call(
        &self,
        call: &plugins::CallContext,
        query: plugins::TranscriptQuery,
    ) -> Result<plugins::TranscriptPage, plugins::PluginError> {
        let handle = self.handle().map_err(|_| cancelled_error())?;
        ensure_available(&handle)?;
        call.check()?;
        let binding = self.binding_for_call(call)?;
        if !binding.effective_grants().assistant_history() {
            return Err(permission_denied());
        }
        if query.session_id.is_empty()
            || query.limit == 0
            || query.limit > 100
            || query
                .before_entry_id
                .as_deref()
                .is_some_and(|cursor| cursor.is_empty())
        {
            return Err(invalid_input());
        }
        let session_id = SessionId::parse(&query.session_id).map_err(|_| invalid_input())?;
        let manager = AgentManager::for_handle(&handle).map_err(|_| permission_denied())?;
        let (_, _, workspace_id, _) = manager
            .ensure_current_project()
            .map_err(|_| permission_denied())?;
        let summaries = manager
            .runtime()
            .list_sessions(&workspace_id)
            .await
            .map_err(|_| permission_denied())?;
        let Some(summary) = summaries
            .into_iter()
            .find(|summary| summary.session_id == session_id)
        else {
            return Err(permission_denied());
        };
        let root = {
            let state = handle.state();
            state
                .project()
                .map_err(|_| permission_denied())?
                .root
                .clone()
        };
        let store = WorkspaceSessionStore::new(root, workspace_id.clone());
        let stored = store
            .load(workspace_id, summary.file)
            .await
            .map_err(|error| match error {
                agent::AgentError::Cancelled => cancelled_error(),
                _ => permission_denied(),
            })?;
        call.check()?;
        let entries = transcript_entries_from_session(&stored.bytes, &query)?;
        paginate_transcript(entries, query.limit as usize, query.before_entry_id.as_deref())
    }

    fn remove_pending_contribution_confirmation(&self, request_id: &str) {
        self.pending_assistant_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(request_id);
    }

    fn remove_pending_policy_confirmation(&self, confirmation_id: &str) {
        self.pending_policy_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(confirmation_id);
    }

    fn assistant_states_for_kinds(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        kinds: &[plugins::AssistantContribution],
    ) -> Result<Vec<plugins::ContributionState>, plugins::PluginError> {
        ensure_available(handle)?;
        let state = self.state();
        let record = state.plugins.get(plugin).ok_or_else(stale_error)?;
        let binding = record.binding.clone().ok_or_else(stale_error)?;
        let contributions = binding.manifest.contributions().assistant();
        let grants = binding.effective_grants();
        Ok(kinds
            .iter()
            .map(|kind| {
                contribution_state(
                    record.assistant.as_ref(),
                    contributions,
                    &grants,
                    *kind,
                )
            })
            .collect())
    }

    async fn persist_assistant_switches(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        kinds: &[plugins::AssistantContribution],
        enabled: bool,
    ) -> Result<bool, plugins::PluginError> {
        ensure_available(handle)?;
        let cancel = CancellationToken::new();
        let guard = self.registry_lock.lock().await;
        let storage = self.storage()?;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        let Some(entry) = registry.find_mut(plugin) else {
            return Err(stale_error());
        };
        let Some(assistant) = entry.assistant.as_mut() else {
            return Err(capability_unavailable());
        };
        let mut changed = false;
        for kind in kinds {
            if assistant.get(*kind) != enabled {
                assistant.set(*kind, enabled);
                changed = true;
            }
        }
        if changed {
            self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
                .await
                .map_err(|error| {
                    if error.code() == plugins::PluginErrorCode::StaleHandle {
                        stale_error()
                    } else {
                        error
                    }
                })?;
            {
                let mut state = self.state_mut();
                if let Some(record) = state.plugins.get_mut(plugin)
                    && let Some(assistant) = record.assistant.as_mut()
                {
                    for kind in kinds {
                        assistant.set(*kind, enabled);
                    }
                    record.assistant_revision = record.assistant_revision.saturating_add(1);
                }
            }
            self.bump_assistant_revision();
        }
        drop(guard);
        if changed {
            emit_plugin_assistant_changed(handle, plugin.clone());
        }
        Ok(changed)
    }

    pub(crate) fn cancel_pending_contributions_for_plugin(
        &self,
        plugin: &plugins::PluginId,
    ) {
        let mut pending = self
            .pending_assistant_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let ids: Vec<String> = pending
            .iter()
            .filter(|(_, entry)| &entry.plugin == plugin)
            .map(|(request_id, _)| request_id.clone())
            .collect();
        for request_id in ids {
            pending.remove(&request_id);
        }
    }

    pub(crate) fn answer_contribution_confirmation(
        &self,
        request_id: &str,
        approved: bool,
    ) -> Result<(), AppError> {
        let pending = self
            .pending_assistant_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(request_id)
            .ok_or_else(|| app_error("app.not_found"))?;
        pending
            .sender
            .send(approved)
            .map_err(|_| app_error("app.request_expired"))
    }

    pub(crate) fn cancel_pending_policy_confirmations_for_plugin(
        &self,
        plugin: &plugins::PluginId,
    ) {
        {
            let mut pending = self
                .pending_policy_confirmations
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let ids: Vec<String> = pending
                .iter()
                .filter(|(_, entry)| &entry.plugin == plugin)
                .map(|(confirmation_id, _)| confirmation_id.clone())
                .collect();
            for confirmation_id in ids {
                pending.remove(&confirmation_id);
            }
        }
        self.surface_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear_plugin(plugin);
    }

    pub(crate) fn answer_policy_confirmation(
        &self,
        confirmation_id: &str,
        approved: bool,
    ) -> Result<(), AppError> {
        let pending = self
            .pending_policy_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(confirmation_id)
            .ok_or_else(|| app_error("app.not_found"))?;
        pending
            .sender
            .send(approved)
            .map_err(|_| app_error("app.request_expired"))
    }

    fn assistant_setting_grants(
        &self,
        plugin: &plugins::PluginId,
    ) -> Result<plugins::PermissionGrants, AppError> {
        let state = self.state();
        let record = state
            .plugins
            .get(plugin)
            .ok_or_else(|| app_error("app.not_found"))?;
        if record.assistant.is_none() {
            return Err(capability_unavailable().into());
        }
        Ok(match record.binding.as_ref() {
            Some(binding) => binding.effective_grants(),
            None => record.assistant_grants.clone(),
        })
    }

    async fn persist_assistant_options(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        retry_enabled: Option<bool>,
        policy_enabled: Option<bool>,
        reset_policy_limits: bool,
    ) -> Result<bool, plugins::PluginError> {
        ensure_available(handle)?;
        let cancel = CancellationToken::new();
        let guard = self.registry_lock.lock().await;
        let storage = self.storage()?;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        let Some(entry) = registry.find_mut(plugin) else {
            return Err(stale_error());
        };
        if entry.assistant.is_none() {
            return Err(capability_unavailable());
        }
        let mut changed = false;
        if let Some(assistant) = entry.assistant.as_mut() {
            if let Some(value) = retry_enabled
                && assistant.retry_enabled != value
            {
                assistant.retry_enabled = value;
                changed = true;
            }
            if let Some(value) = policy_enabled
                && assistant.policy_enabled != value
            {
                assistant.policy_enabled = value;
                changed = true;
            }
        }
        if reset_policy_limits && entry.policy_limits.take().is_some() {
            changed = true;
        }
        if changed {
            self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
                .await
                .map_err(|error| {
                    if error.code() == plugins::PluginErrorCode::StaleHandle {
                        stale_error()
                    } else {
                        error
                    }
                })?;
            let mut state = self.state_mut();
            if let Some(record) = state.plugins.get_mut(plugin) {
                if let Some(value) = retry_enabled
                    && let Some(assistant) = record.assistant.as_mut()
                {
                    assistant.retry_enabled = value;
                }
                if let Some(value) = policy_enabled
                    && let Some(assistant) = record.assistant.as_mut()
                {
                    assistant.policy_enabled = value;
                }
                if reset_policy_limits {
                    record.policy_limits = None;
                }
                record.assistant_revision = record.assistant_revision.saturating_add(1);
            }
        }
        drop(guard);
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(handle, plugin.clone());
        }
        Ok(changed)
    }

    pub(crate) async fn set_plugin_assistant_retry_enabled_inner(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        enabled: bool,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        let grants = self.assistant_setting_grants(plugin)?;
        if enabled && !grants.assistant_retry() {
            return Err(permission_denied().into());
        }
        self.persist_assistant_options(handle, plugin, Some(enabled), None, false)
            .await?;
        Ok(())
    }

    pub(crate) async fn set_plugin_assistant_policy_enabled_inner(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        enabled: bool,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        let grants = self.assistant_setting_grants(plugin)?;
        if enabled && !grants.assistant_policy() {
            return Err(permission_denied().into());
        }
        self.persist_assistant_options(handle, plugin, None, Some(enabled), false)
            .await?;
        Ok(())
    }

    pub(crate) async fn reset_plugin_policy_limits_inner(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        self.assistant_setting_grants(plugin)?;
        self.persist_assistant_options(handle, plugin, None, None, true)
            .await?;
        Ok(())
    }

    pub(crate) fn assistant_surfaces_for(
        &self,
        slot: plugins::AssistantSurfaceSlot,
        scope: Option<plugins::RunScope>,
    ) -> Vec<AssistantSurfaceDescriptor> {
        let locale = rust_i18n::locale().to_string();
        let mut descriptors = Vec::new();
        for snapshot in self.assistant_plugin_snapshot() {
            if snapshot.wit_version != semver::Version::new(1, 5, 0)
                || !snapshot.grants.assistant_surface()
                || !snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::Surfaces)
            {
                continue;
            }
            for surface in snapshot.contributions.surfaces() {
                if surface.slot() != slot {
                    continue;
                }
                if let Some(scope) = scope
                    && !surface.scopes().contains(&scope)
                {
                    continue;
                }
                descriptors.push(AssistantSurfaceDescriptor {
                    plugin_id: snapshot.plugin_id.as_str().to_owned(),
                    plugin_name: snapshot.plugin.name.clone(),
                    surface_id: surface.id().to_owned(),
                    slot: surface.slot(),
                    title: self.assistant_plugin_text(
                        &snapshot.plugin_id,
                        &locale,
                        surface.title_key(),
                    ),
                    scopes: surface.scopes().iter().copied().collect(),
                });
            }
        }
        descriptors
    }

    fn resolve_assistant_surface(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        surface_id: &str,
        slot: Option<plugins::AssistantSurfaceSlot>,
        scope: Option<plugins::RunScope>,
    ) -> Result<plugins::PluginHandle, AppError> {
        handle.state().available()?;
        let state = self.state();
        let record = state
            .plugins
            .get(plugin)
            .ok_or_else(|| app_error("app.not_found"))?;
        if !record.enabled || !matches!(&record.status, PluginRuntimeStatus::Active) {
            return Err(stale_error().into());
        }
        let binding = record
            .binding
            .as_ref()
            .ok_or_else(|| AppError::from(stale_error()))?;
        if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
            return Err(stale_error().into());
        }
        let main_handle = record
            .handle
            .clone()
            .ok_or_else(|| AppError::from(stale_error()))?;
        if main_handle.state() != plugins::PluginState::Active {
            return Err(stale_error().into());
        }
        if binding.manifest.wit_version() != &semver::Version::new(1, 5, 0) {
            return Err(capability_unavailable().into());
        }
        let assistant = record
            .assistant
            .as_ref()
            .ok_or_else(|| AppError::from(capability_unavailable()))?;
        let contributions = binding.manifest.contributions().assistant();
        let grants = binding.effective_grants();
        if !assistant_kind_authorized(
            contributions,
            &grants,
            plugins::AssistantContribution::Surfaces,
        ) || !assistant.get(plugins::AssistantContribution::Surfaces)
        {
            return Err(permission_denied().into());
        }
        let surface = contributions
            .surfaces()
            .iter()
            .find(|surface| surface.id() == surface_id)
            .ok_or_else(|| AppError::from(capability_unavailable()))?;
        if let Some(slot) = slot
            && surface.slot() != slot
        {
            return Err(capability_unavailable().into());
        }
        if let Some(scope) = scope
            && !surface.scopes().contains(&scope)
        {
            return Err(permission_denied().into());
        }
        Ok(main_handle)
    }

    fn surface_revision(&self, plugin: &plugins::PluginId, surface_id: &str) -> Option<u64> {
        let assistant_revision = self.assistant_revision.load(Ordering::SeqCst);
        let cache = self
            .surface_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.current_revision(plugin, surface_id, assistant_revision)
    }

    pub(crate) async fn render_assistant_surface_view(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        request: plugins::SurfaceRequest,
        cancel: CancellationToken,
    ) -> Result<AssistantSurfaceView, AppError> {
        let main_handle = self.resolve_assistant_surface(
            handle,
            plugin,
            &request.surface_id,
            Some(request.slot),
            request.scope,
        )?;
        let plugin_id = plugin.as_str().to_owned();
        let surface_id = request.surface_id.clone();
        if self.plugin_action_running(plugin, main_handle.generation()) {
            return Ok(AssistantSurfaceView {
                plugin_id,
                surface_id: surface_id.clone(),
                revision: self.surface_revision(plugin, &surface_id).unwrap_or(0),
                tree: None,
                busy: true,
                error: None,
            });
        }
        let assistant_revision = self.assistant_revision.load(Ordering::SeqCst);
        let key = SurfaceCacheKey {
            plugin_id: plugin.clone(),
            surface_id: surface_id.clone(),
            slot: request.slot,
            scope: request.scope,
            session_id: request.session_id.clone(),
            message_id: request.message_id.clone(),
            locale: request.locale.clone(),
            assistant_revision,
        };
        let cached = {
            let cache = self
                .surface_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            cache
                .entries
                .get(&key)
                .map(|entry| (entry.revision, entry.tree.clone()))
        };
        if let Some((revision, tree)) = cached {
            return Ok(AssistantSurfaceView {
                plugin_id,
                surface_id,
                revision,
                tree: Some(tree),
                busy: false,
                error: None,
            });
        }
        let json = match self.assistant_render_surface(plugin, request, cancel).await {
            Ok(json) => json,
            Err(error) if error.code() == plugins::PluginErrorCode::PluginBusy => {
                return Ok(AssistantSurfaceView {
                    plugin_id,
                    surface_id: surface_id.clone(),
                    revision: self.surface_revision(plugin, &surface_id).unwrap_or(0),
                    tree: None,
                    busy: true,
                    error: None,
                });
            }
            Err(error) => return Err(plugin_error_to_app_error(&main_handle, error)),
        };
        let tree = plugins::UiTree::parse(&json)
            .map_err(|error| plugin_error_to_app_error(&main_handle, error))?;
        let revision = {
            let mut cache = self
                .surface_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            cache
                .entries
                .retain(|cached, _| cached.assistant_revision == assistant_revision);
            let revision = cache.next_revision();
            cache.revisions.insert(
                (plugin.clone(), surface_id.clone()),
                (revision, assistant_revision),
            );
            cache.entries.insert(
                key,
                SurfaceCacheEntry {
                    revision,
                    tree: tree.clone(),
                },
            );
            revision
        };
        Ok(AssistantSurfaceView {
            plugin_id,
            surface_id,
            revision,
            tree: Some(tree),
            busy: false,
            error: None,
        })
    }

    pub(crate) async fn send_assistant_surface_event_view(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        surface_id: &str,
        expected_revision: u64,
        event_json: String,
        cancel: CancellationToken,
    ) -> Result<AssistantSurfaceView, AppError> {
        let main_handle =
            self.resolve_assistant_surface(handle, plugin, surface_id, None, None)?;
        let current_revision = self
            .surface_revision(plugin, surface_id)
            .ok_or_else(|| AppError::from(stale_error()))?;
        if expected_revision != current_revision {
            return Err(stale_error().into());
        }
        if self.plugin_action_running(plugin, main_handle.generation()) {
            return Err(plugins::PluginError::new(plugins::PluginErrorCode::PluginBusy).into());
        }
        let json = self
            .assistant_surface_event(plugin, surface_id.to_owned(), event_json, cancel)
            .await
            .map_err(|error| plugin_error_to_app_error(&main_handle, error))?;
        let tree = plugins::UiTree::parse(&json)
            .map_err(|error| plugin_error_to_app_error(&main_handle, error))?;
        let assistant_revision = self.assistant_revision.load(Ordering::SeqCst);
        let revision = {
            let mut cache = self
                .surface_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            cache
                .entries
                .retain(|cached, _| cached.assistant_revision == assistant_revision);
            let revision = cache.next_revision();
            cache.revisions.insert(
                (plugin.clone(), surface_id.to_owned()),
                (revision, assistant_revision),
            );
            for (key, entry) in cache.entries.iter_mut() {
                if &key.plugin_id == plugin && key.surface_id.as_str() == surface_id {
                    entry.revision = revision;
                    entry.tree = tree.clone();
                }
            }
            revision
        };
        Ok(AssistantSurfaceView {
            plugin_id: plugin.as_str().to_owned(),
            surface_id: surface_id.to_owned(),
            revision,
            tree: Some(tree),
            busy: false,
            error: None,
        })
    }

    fn record_policy_state_audit(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        limits: plugins::RuntimeLimits,
    ) {
        let confirmed_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
            .unwrap_or(0);
        let event = agent::plugin_audit::PluginAuditEvent::PluginPolicyState {
            plugin_id: plugin.as_str().to_owned(),
            limits: serde_json::json!({
                "tool_output_bytes": limits.tool_output_bytes,
                "file_read_bytes": limits.file_read_bytes,
                "request_context_chars": limits.request_context_chars,
                "hard_tool_output_bytes": limits.hard_tool_output_bytes,
                "hard_file_read_bytes": limits.hard_file_read_bytes,
                "hard_request_context_chars": limits.hard_request_context_chars,
            }),
            confirmed_at_ms,
        };
        agent::plugin_audit::PluginAuditStore::new(handle.0.data_directory.clone()).append_event(
            POLICY_AUDIT_SESSION_ID,
            None,
            None,
            &event,
        );
    }

    pub(crate) fn assistant_extension_order(&self) -> Vec<plugins::PluginId> {
        let state = self.state();
        let mut entries: Vec<(u32, plugins::PluginId)> = state
            .plugins
            .values()
            .filter_map(|record| {
                record
                    .assistant
                    .as_ref()
                    .map(|assistant| (assistant.order, record.plugin.clone()))
            })
            .collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        entries.into_iter().map(|(_, plugin)| plugin).collect()
    }

    pub(crate) async fn set_assistant_extension_order(
        &self,
        handle: &AppHandle,
        order: &[plugins::PluginId],
    ) -> Result<(), plugins::PluginError> {
        ensure_available(handle)?;
        let cancel = CancellationToken::new();
        let guard = self.registry_lock.lock().await;
        let storage = self.storage()?;
        let read = self.read_registry(&storage, &cancel).await?;
        let mut registry = read.document;
        let expected: Vec<plugins::PluginId> = registry
            .plugins
            .iter()
            .filter(|entry| entry.assistant.is_some())
            .map(|entry| plugins::PluginId::parse(&entry.id))
            .collect::<Result<_, _>>()?;
        let mut seen: Vec<plugins::PluginId> = Vec::new();
        for plugin in order {
            if !expected.contains(plugin) || seen.contains(plugin) {
                return Err(invalid_input());
            }
            seen.push(plugin.clone());
        }
        if seen.len() != expected.len() {
            return Err(invalid_input());
        }
        let mut changed_ids: Vec<plugins::PluginId> = Vec::new();
        for (index, plugin) in order.iter().enumerate() {
            let Some(entry) = registry.find_mut(plugin) else {
                return Err(invalid_input());
            };
            let Some(assistant) = entry.assistant.as_mut() else {
                return Err(invalid_input());
            };
            let next_order = index as u32;
            if assistant.order != next_order {
                assistant.order = next_order;
                changed_ids.push(plugin.clone());
            }
        }
        if !changed_ids.is_empty() {
            self.write_registry(&storage, &registry, read.revision.as_deref(), &cancel)
                .await
                .map_err(|error| {
                    if error.code() == plugins::PluginErrorCode::StaleHandle {
                        stale_error()
                    } else {
                        error
                    }
                })?;
            {
                let mut state = self.state_mut();
                for (index, plugin) in order.iter().enumerate() {
                    if let Some(record) = state.plugins.get_mut(plugin)
                        && let Some(assistant) = record.assistant.as_mut()
                        && assistant.order != index as u32
                    {
                        assistant.order = index as u32;
                        record.assistant_revision = record.assistant_revision.saturating_add(1);
                    }
                }
            }
            self.bump_assistant_revision();
        }
        drop(guard);
        for plugin in changed_ids {
            emit_plugin_assistant_changed(handle, plugin);
        }
        Ok(())
    }

    pub(crate) async fn reconcile_assistant_hook(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) {
        let _guard = self.assistant_hook_lock.lock().await;
        self.reconcile_assistant_hook_locked(handle, plugin).await;
    }

    async fn reconcile_assistant_hook_locked(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) {
        enum Action {
            None,
            Release {
                main_generation: plugins::PluginGeneration,
                keep_faulted: bool,
            },
            Create {
                main_generation: plugins::PluginGeneration,
                binding: Arc<ActivationBinding>,
            },
        }
        loop {
            let action = {
                let state = self.state();
                let Some(record) = state.plugins.get(plugin) else {
                    return;
                };
                if !record.enabled || !matches!(&record.status, PluginRuntimeStatus::Active) {
                    return;
                }
                let Some(binding) = record.binding.clone() else {
                    return;
                };
                if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                    return;
                }
                let Some(main_handle) = record.handle.clone() else {
                    return;
                };
                let contributions = binding.manifest.contributions().assistant();
                let grants = binding.effective_grants();
                let switches = effective_switches(record.assistant.as_ref(), contributions, &grants);
                let main_generation = main_handle.generation();
                let existing_generation = *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if !switches.hook_required() {
                    if matches!(&record.hook_status, PluginAssistantHookStatus::Faulted { .. }) {
                        if record.hook_handle.is_some() || existing_generation.is_some() {
                            Action::Release {
                                main_generation,
                                keep_faulted: true,
                            }
                        } else {
                            Action::None
                        }
                    } else if record.hook_handle.is_some()
                        || existing_generation.is_some()
                        || !matches!(&record.hook_status, PluginAssistantHookStatus::Inactive)
                    {
                        Action::Release {
                            main_generation,
                            keep_faulted: false,
                        }
                    } else {
                        Action::None
                    }
                } else if matches!(&record.hook_status, PluginAssistantHookStatus::Active)
                    && record
                        .hook_handle
                        .as_ref()
                        .is_some_and(|hook| existing_generation == Some(hook.generation()))
                {
                    Action::None
                } else if matches!(&record.hook_status, PluginAssistantHookStatus::Faulted { .. }) {
                    Action::None
                } else if !main_handle.supports_assistant_exports() {
                    Action::None
                } else {
                    Action::Create {
                        main_generation,
                        binding,
                    }
                }
            };
            match action {
                Action::None => return,
                Action::Release {
                    main_generation,
                    keep_faulted,
                } => {
                    let (changed, should_release) = {
                        let mut state = self.state_mut();
                        let Some(record) = state.plugins.get_mut(plugin) else {
                            return;
                        };
                        if record.handle.as_ref().map(plugins::PluginHandle::generation)
                            != Some(main_generation)
                        {
                            continue;
                        }
                        let Some(binding) = record.binding.clone() else {
                            return;
                        };
                        let contributions = binding.manifest.contributions().assistant();
                        let grants = binding.effective_grants();
                        let switches =
                            effective_switches(record.assistant.as_ref(), contributions, &grants);
                        if switches.hook_required() {
                            continue;
                        }
                        let had_hook = record.hook_handle.take().is_some();
                        let had_generation = {
                            let mut generation = binding
                                .hook_generation
                                .lock()
                                .unwrap_or_else(|error| error.into_inner());
                            generation.take().is_some()
                        };
                        let preserve_fault = keep_faulted
                            || matches!(
                                &record.hook_status,
                                PluginAssistantHookStatus::Faulted { .. }
                            );
                        let status_changed = !preserve_fault
                            && !matches!(
                                &record.hook_status,
                                PluginAssistantHookStatus::Inactive
                            );
                        if !preserve_fault {
                            record.hook_status = PluginAssistantHookStatus::Inactive;
                        }
                        (had_hook || had_generation || status_changed, had_hook || had_generation)
                    };
                    if changed {
                        self.bump_assistant_revision();
                        emit_plugin_assistant_changed(handle, plugin.clone());
                    }
                    if should_release {
                        self.release_created_hook(plugin, main_generation).await;
                    }
                    continue;
                }
                Action::Create {
                    main_generation,
                    binding,
                } => {
                    let created = match self.host() {
                        Ok(host) => host.create_hook_instance(plugin, main_generation).await,
                        Err(_) => Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::CapabilityUnavailable,
                        )),
                    };
                    match created {
                        Ok(hook) => {
                            let outcome = {
                                let mut state = self.state_mut();
                                match state.plugins.get_mut(plugin) {
                                    Some(record) => match record.binding.clone() {
                                        Some(current_binding) => {
                                            let contributions = current_binding
                                                .manifest
                                                .contributions()
                                                .assistant();
                                            let grants = current_binding.effective_grants();
                                            let switches = effective_switches(
                                                record.assistant.as_ref(),
                                                contributions,
                                                &grants,
                                            );
                                            let still_desired = record.enabled
                                                && matches!(
                                                    &record.status,
                                                    PluginRuntimeStatus::Active
                                                )
                                                && record
                                                    .handle
                                                    .as_ref()
                                                    .map(plugins::PluginHandle::generation)
                                                    == Some(main_generation)
                                                && current_binding.generation == binding.generation
                                                && switches.hook_required()
                                                && !matches!(
                                                    &record.hook_status,
                                                    PluginAssistantHookStatus::Faulted { .. }
                                                );
                                            if still_desired {
                                                *current_binding
                                                    .hook_generation
                                                    .lock()
                                                    .unwrap_or_else(|error| error.into_inner()) =
                                                    Some(hook.generation());
                                                let changed = record
                                                    .hook_handle
                                                    .as_ref()
                                                    .map(plugins::PluginHandle::generation)
                                                    != Some(hook.generation())
                                                    || !matches!(
                                                        &record.hook_status,
                                                        PluginAssistantHookStatus::Active
                                                    );
                                                record.hook_handle = Some(hook);
                                                record.hook_status =
                                                    PluginAssistantHookStatus::Active;
                                                Some(changed)
                                            } else {
                                                None
                                            }
                                        }
                                        None => None,
                                    },
                                    None => None,
                                }
                            };
                            match outcome {
                                Some(changed) => {
                                    if changed {
                                        self.bump_assistant_revision();
                                        emit_plugin_assistant_changed(handle, plugin.clone());
                                    }
                                    continue;
                                }
                                None => {
                                    self.release_created_hook(plugin, main_generation).await;
                                    continue;
                                }
                            }
                        }
                        Err(error) => {
                            let next_status = hook_status_for_creation_error(&error);
                            let changed = {
                                let mut state = self.state_mut();
                                let Some(record) = state.plugins.get_mut(plugin) else {
                                    return;
                                };
                                if record.handle.as_ref().map(plugins::PluginHandle::generation)
                                    != Some(main_generation)
                                {
                                    continue;
                                }
                                let hook_required = record.binding.as_ref().is_some_and(|binding| {
                                    let contributions =
                                        binding.manifest.contributions().assistant();
                                    let grants = binding.effective_grants();
                                    effective_switches(
                                        record.assistant.as_ref(),
                                        contributions,
                                        &grants,
                                    )
                                    .hook_required()
                                });
                                let next_status = if hook_required {
                                    next_status
                                } else {
                                    PluginAssistantHookStatus::Inactive
                                };
                                let changed = !same_hook_status(&record.hook_status, &next_status);
                                record.hook_handle = None;
                                if let Some(current) = record.binding.as_ref() {
                                    *current
                                        .hook_generation
                                        .lock()
                                        .unwrap_or_else(|error| error.into_inner()) = None;
                                }
                                record.hook_status = next_status;
                                changed
                            };
                            if changed {
                                self.bump_assistant_revision();
                                emit_plugin_assistant_changed(handle, plugin.clone());
                            }
                            return;
                        }
                    }
                }
            }
        }
    }

    async fn release_created_hook(
        &self,
        plugin: &plugins::PluginId,
        main_generation: plugins::PluginGeneration,
    ) {
        if let Some(host) = self.host.get() {
            match host.release_hook_instance(plugin, main_generation).await {
                Ok(()) => {}
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code().as_str(),
                        "app.plugin_generation_unload_failed"
                    );
                }
            }
        }
    }

    pub(crate) async fn reconcile_assistant_runtime(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) {
        let _guard = self.assistant_runtime_lock.lock().await;
        self.reconcile_assistant_runtime_locked(handle, plugin).await;
    }

    async fn reconcile_assistant_runtime_locked(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) {
        enum Action {
            None,
            Release {
                main_generation: plugins::PluginGeneration,
                keep_faulted: bool,
            },
            Create {
                main_generation: plugins::PluginGeneration,
                binding: Arc<ActivationBinding>,
            },
        }
        loop {
            let action = {
                let state = self.state();
                let Some(record) = state.plugins.get(plugin) else {
                    return;
                };
                if !record.enabled || !matches!(&record.status, PluginRuntimeStatus::Active) {
                    return;
                }
                let Some(binding) = record.binding.clone() else {
                    return;
                };
                if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                    return;
                }
                let Some(main_handle) = record.handle.clone() else {
                    return;
                };
                let contributions = binding.manifest.contributions().assistant();
                let grants = binding.effective_grants();
                let switches =
                    effective_switches(record.assistant.as_ref(), contributions, &grants);
                let main_generation = main_handle.generation();
                let existing_generation = *binding
                    .runtime_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if !switches.runtime_required() {
                    if matches!(&record.runtime_status, PluginAssistantHookStatus::Faulted { .. }) {
                        if record.runtime_handle.is_some() || existing_generation.is_some() {
                            Action::Release {
                                main_generation,
                                keep_faulted: true,
                            }
                        } else {
                            Action::None
                        }
                    } else if record.runtime_handle.is_some()
                        || existing_generation.is_some()
                        || !matches!(&record.runtime_status, PluginAssistantHookStatus::Inactive)
                    {
                        Action::Release {
                            main_generation,
                            keep_faulted: false,
                        }
                    } else {
                        Action::None
                    }
                } else if matches!(&record.runtime_status, PluginAssistantHookStatus::Active)
                    && record
                        .runtime_handle
                        .as_ref()
                        .is_some_and(|runtime| existing_generation == Some(runtime.generation()))
                {
                    Action::None
                } else if matches!(
                    &record.runtime_status,
                    PluginAssistantHookStatus::Faulted { .. }
                ) {
                    Action::None
                } else if !main_handle.supports_v1_5_assistant_exports() {
                    Action::None
                } else {
                    Action::Create {
                        main_generation,
                        binding,
                    }
                }
            };
            match action {
                Action::None => return,
                Action::Release {
                    main_generation,
                    keep_faulted,
                } => {
                    let (changed, should_release) = {
                        let mut state = self.state_mut();
                        let Some(record) = state.plugins.get_mut(plugin) else {
                            return;
                        };
                        if record.handle.as_ref().map(plugins::PluginHandle::generation)
                            != Some(main_generation)
                        {
                            continue;
                        }
                        let Some(binding) = record.binding.clone() else {
                            return;
                        };
                        let contributions = binding.manifest.contributions().assistant();
                        let grants = binding.effective_grants();
                        let switches =
                            effective_switches(record.assistant.as_ref(), contributions, &grants);
                        if switches.runtime_required() {
                            continue;
                        }
                        let had_runtime = record.runtime_handle.take().is_some();
                        let had_generation = {
                            let mut generation = binding
                                .runtime_generation
                                .lock()
                                .unwrap_or_else(|error| error.into_inner());
                            generation.take().is_some()
                        };
                        let preserve_fault = keep_faulted
                            || matches!(
                                &record.runtime_status,
                                PluginAssistantHookStatus::Faulted { .. }
                            );
                        let status_changed = !preserve_fault
                            && !matches!(
                                &record.runtime_status,
                                PluginAssistantHookStatus::Inactive
                            );
                        if !preserve_fault {
                            record.runtime_status = PluginAssistantHookStatus::Inactive;
                        }
                        (
                            had_runtime || had_generation || status_changed,
                            had_runtime || had_generation,
                        )
                    };
                    if changed {
                        self.bump_assistant_revision();
                        emit_plugin_assistant_changed(handle, plugin.clone());
                    }
                    if should_release {
                        self.release_created_runtime(plugin, main_generation).await;
                    }
                    continue;
                }
                Action::Create {
                    main_generation,
                    binding,
                } => {
                    let created = match self.host() {
                        Ok(host) => host.create_runtime_instance(plugin, main_generation).await,
                        Err(_) => Err(plugins::PluginError::new(
                            plugins::PluginErrorCode::CapabilityUnavailable,
                        )),
                    };
                    match created {
                        Ok(runtime) => {
                            let outcome = {
                                let mut state = self.state_mut();
                                match state.plugins.get_mut(plugin) {
                                    Some(record) => match record.binding.clone() {
                                        Some(current_binding) => {
                                            let contributions = current_binding
                                                .manifest
                                                .contributions()
                                                .assistant();
                                            let grants = current_binding.effective_grants();
                                            let switches = effective_switches(
                                                record.assistant.as_ref(),
                                                contributions,
                                                &grants,
                                            );
                                            let still_desired = record.enabled
                                                && matches!(
                                                    &record.status,
                                                    PluginRuntimeStatus::Active
                                                )
                                                && record
                                                    .handle
                                                    .as_ref()
                                                    .map(plugins::PluginHandle::generation)
                                                    == Some(main_generation)
                                                && current_binding.generation == binding.generation
                                                && switches.runtime_required()
                                                && !matches!(
                                                    &record.runtime_status,
                                                    PluginAssistantHookStatus::Faulted { .. }
                                                );
                                            if still_desired {
                                                *current_binding
                                                    .runtime_generation
                                                    .lock()
                                                    .unwrap_or_else(|error| error.into_inner()) =
                                                    Some(runtime.generation());
                                                let changed = record
                                                    .runtime_handle
                                                    .as_ref()
                                                    .map(plugins::PluginHandle::generation)
                                                    != Some(runtime.generation())
                                                    || !matches!(
                                                        &record.runtime_status,
                                                        PluginAssistantHookStatus::Active
                                                    );
                                                record.runtime_handle = Some(runtime);
                                                record.runtime_status =
                                                    PluginAssistantHookStatus::Active;
                                                Some(changed)
                                            } else {
                                                None
                                            }
                                        }
                                        None => None,
                                    },
                                    None => None,
                                }
                            };
                            match outcome {
                                Some(changed) => {
                                    if changed {
                                        self.bump_assistant_revision();
                                        emit_plugin_assistant_changed(handle, plugin.clone());
                                    }
                                    continue;
                                }
                                None => {
                                    self.release_created_runtime(plugin, main_generation).await;
                                    continue;
                                }
                            }
                        }
                        Err(error) => {
                            let next_status = hook_status_for_creation_error(&error);
                            let changed = {
                                let mut state = self.state_mut();
                                let Some(record) = state.plugins.get_mut(plugin) else {
                                    return;
                                };
                                if record.handle.as_ref().map(plugins::PluginHandle::generation)
                                    != Some(main_generation)
                                {
                                    continue;
                                }
                                let runtime_required =
                                    record.binding.as_ref().is_some_and(|binding| {
                                        let contributions =
                                            binding.manifest.contributions().assistant();
                                        let grants = binding.effective_grants();
                                        effective_switches(
                                            record.assistant.as_ref(),
                                            contributions,
                                            &grants,
                                        )
                                        .runtime_required()
                                    });
                                let next_status = if runtime_required {
                                    next_status
                                } else {
                                    PluginAssistantHookStatus::Inactive
                                };
                                let changed = !same_hook_status(&record.runtime_status, &next_status);
                                record.runtime_handle = None;
                                if let Some(current) = record.binding.as_ref() {
                                    *current
                                        .runtime_generation
                                        .lock()
                                        .unwrap_or_else(|error| error.into_inner()) = None;
                                }
                                record.runtime_status = next_status;
                                changed
                            };
                            if changed {
                                self.bump_assistant_revision();
                                emit_plugin_assistant_changed(handle, plugin.clone());
                            }
                            return;
                        }
                    }
                }
            }
        }
    }

    async fn release_created_runtime(
        &self,
        plugin: &plugins::PluginId,
        main_generation: plugins::PluginGeneration,
    ) {
        if let Some(host) = self.host.get() {
            host.release_runtime_instance(plugin, main_generation).await;
        }
    }

    pub(crate) fn check_install_collisions(
        &self,
        manifest: &plugins::PluginManifest,
        locale: &str,
    ) -> Result<(), AppError> {
        if !is_assistant_manifest(manifest) {
            return Ok(());
        }
        let plugin = manifest.id();
        let contributions = manifest.contributions().assistant();
        let prefix = tool_prefix(plugin);
        let short_name = contributions.short_name();
        let state = self.state();
        for record in state.plugins.values() {
            if &record.plugin == plugin {
                continue;
            }
            let Some(other_contributions) = record.assistant_contributions.as_ref() else {
                continue;
            };
            if tool_prefix(&record.plugin) == prefix {
                return Err(collision_error(
                    locale,
                    format!(
                        "Tool name prefix {prefix} is already used by plugin {} ({}).",
                        record.name, record.plugin
                    ),
                    format!(
                        "工具名前缀 {prefix} 已被插件 {}（{}）占用。",
                        record.name, record.plugin
                    ),
                ));
            }
            if let (Some(short_name), Some(other_short_name)) =
                (short_name, other_contributions.short_name())
                && short_name == other_short_name
            {
                return Err(collision_error(
                    locale,
                    format!(
                        "Short name '{short_name}' is already used by plugin {} ({}).",
                        record.name, record.plugin
                    ),
                    format!(
                        "短名“{short_name}”已被插件 {}（{}）占用。",
                        record.name, record.plugin
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(crate) async fn re_enable_assistant_hooks_inner(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        let _guard = self.assistant_hook_lock.lock().await;
        let (changed, hook_release, runtime_release) = {
            let mut state = self.state_mut();
            let Some(record) = state.plugins.get_mut(plugin) else {
                return Err(app_error("app.not_found"));
            };
            if record.assistant.is_none() {
                return Err(app_error("app.not_found"));
            }
            let main_generation = record.handle.as_ref().map(plugins::PluginHandle::generation);
            let hook_generation = record.binding.as_ref().and_then(|binding| {
                *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
            });
            let hook_handle_generation = record
                .hook_handle
                .as_ref()
                .map(plugins::PluginHandle::generation);
            let runtime_generation = record.binding.as_ref().and_then(|binding| {
                *binding
                    .runtime_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
            });
            let runtime_handle_generation = record
                .runtime_handle
                .as_ref()
                .map(plugins::PluginHandle::generation);
            let changed = record.hook_handle.is_some()
                || hook_generation.is_some()
                || !matches!(&record.hook_status, PluginAssistantHookStatus::Inactive)
                || record.runtime_handle.is_some()
                || runtime_generation.is_some()
                || !matches!(&record.runtime_status, PluginAssistantHookStatus::Inactive);
            record.hook_handle = None;
            record.runtime_handle = None;
            if let Some(binding) = record.binding.as_ref() {
                *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = None;
                *binding
                    .runtime_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = None;
            }
            record.hook_status = PluginAssistantHookStatus::Inactive;
            record.runtime_status = PluginAssistantHookStatus::Inactive;
            let hook_release = if record.handle.is_some() {
                main_generation
            } else {
                hook_handle_generation.or(hook_generation)
            };
            let runtime_release = if record.handle.is_some() {
                main_generation
            } else {
                runtime_handle_generation.or(runtime_generation)
            };
            (changed, hook_release, runtime_release)
        };
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(handle, plugin.clone());
        }
        if let Some(release_generation) = hook_release {
            self.release_created_hook(plugin, release_generation).await;
        }
        if let Some(release_generation) = runtime_release {
            self.release_created_runtime(plugin, release_generation).await;
        }
        self.reconcile_assistant_hook_locked(handle, plugin).await;
        self.reconcile_assistant_runtime(handle, plugin).await;
        Ok(())
    }

    pub(crate) fn plugin_assistant_view_inner(
        &self,
        plugin: &plugins::PluginId,
    ) -> Result<PluginAssistantView, AppError> {
        let state = self.state();
        let record = state
            .plugins
            .get(plugin)
            .ok_or_else(|| app_error("app.not_found"))?;
        let (contributions, grants) = match record.binding.as_ref() {
            Some(binding) => (
                binding.manifest.contributions().assistant().clone(),
                binding.effective_grants(),
            ),
            None => (
                record.assistant_contributions.clone().unwrap_or_default(),
                record.assistant_grants.clone(),
            ),
        };
        let states = contribution_states(record.assistant.as_ref(), &contributions, &grants);
        let own_replace_all = record.enabled
            && record.assistant.as_ref().is_some_and(|assistant| {
                assistant.get(plugins::AssistantContribution::ReplaceAll)
                    && assistant_kind_authorized(
                        &contributions,
                        &grants,
                        plugins::AssistantContribution::ReplaceAll,
                    )
            });
        let own_order = record
            .assistant
            .as_ref()
            .map_or(u32::MAX, |assistant| assistant.order);
        let replace_all_conflicts = own_replace_all
            && state.plugins.values().any(|other| {
                if &other.plugin == plugin || !other.enabled || other.assistant.is_none() {
                    return false;
                }
                let Some(binding) = other.binding.as_ref() else {
                    return false;
                };
                if binding.status.load(Ordering::SeqCst) != BINDING_PUBLISHED {
                    return false;
                }
                if other
                    .handle
                    .as_ref()
                    .is_none_or(|handle| handle.state() != plugins::PluginState::Active)
                {
                    return false;
                }
                let other_contributions = binding.manifest.contributions().assistant();
                let other_grants = binding.effective_grants();
                let other_assistant = other.assistant.as_ref();
                let other_replace_all = other_assistant.is_some_and(|assistant| {
                    assistant.get(plugins::AssistantContribution::ReplaceAll)
                }) && assistant_kind_authorized(
                    other_contributions,
                    &other_grants,
                    plugins::AssistantContribution::ReplaceAll,
                );
                let other_order = other_assistant.map_or(u32::MAX, |assistant| assistant.order);
                other_replace_all
                    && (other_order < own_order
                        || (other_order == own_order && &other.plugin < plugin))
            });
        let locale = rust_i18n::locale().to_string();
        let surfaces_authorized = assistant_kind_authorized(
            &contributions,
            &grants,
            plugins::AssistantContribution::Surfaces,
        );
        let surfaces_enabled = surfaces_authorized
            && record.assistant.as_ref().is_some_and(|assistant| {
                assistant.get(plugins::AssistantContribution::Surfaces)
            });
        let surfaces = contributions
            .surfaces()
            .iter()
            .map(|surface| {
                let title_key = surface.title_key().to_owned();
                let title = record
                    .handle
                    .as_ref()
                    .and_then(|handle| handle.translate(&locale, &title_key))
                    .unwrap_or_else(|| title_key.clone());
                PluginAssistantSurfaceSummary::new(
                    surface.id().to_owned(),
                    surface.slot(),
                    title_key,
                    title,
                    surface.scopes().iter().copied().collect(),
                    surfaces_authorized,
                    surfaces_enabled,
                )
            })
            .collect();
        let retry_enabled = record
            .assistant
            .as_ref()
            .is_some_and(|assistant| assistant.retry_enabled);
        let policy_enabled = record
            .assistant
            .as_ref()
            .is_some_and(|assistant| assistant.policy_enabled);
        Ok(PluginAssistantView::new(
            plugin.clone(),
            states,
            record.hook_status.clone(),
            record.runtime_status.clone(),
            replace_all_conflicts,
            retry_enabled,
            policy_enabled,
            record.policy_limits,
            record.content_selection.clone(),
            surfaces,
        ))
    }

    pub(crate) async fn set_plugin_assistant_contribution_inner(
        &self,
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        kind: plugins::AssistantContribution,
        enabled: bool,
    ) -> Result<(), AppError> {
        handle.state().available()?;
        let (contributions, grants) = {
            let state = self.state();
            let record = state
                .plugins
                .get(plugin)
                .ok_or_else(|| app_error("app.not_found"))?;
            match record.binding.as_ref() {
                Some(binding) => (
                    binding.manifest.contributions().assistant().clone(),
                    binding.effective_grants(),
                ),
                None => (
                    record.assistant_contributions.clone().unwrap_or_default(),
                    record.assistant_grants.clone(),
                ),
            }
        };
        if !assistant_declares(&contributions, kind) {
            return Err(capability_unavailable().into());
        }
        let authorized = assistant_kind_authorized(&contributions, &grants, kind);
        if enabled && !authorized {
            return Err(permission_denied().into());
        }
        if record_assistant_missing(self, plugin)? {
            return Err(capability_unavailable().into());
        }
        let changed = self
            .persist_assistant_switches(handle, plugin, &[kind], enabled)
            .await?;
        if changed {
            self.reconcile_assistant_hook(handle, plugin).await;
            self.reconcile_assistant_runtime(handle, plugin).await;
        }
        Ok(())
    }
}

fn call_is_main(binding: &ActivationBinding, call: &plugins::CallContext) -> bool {
    binding.main_generation.get().copied() == Some(call.generation())
}

struct DeclaredContent {
    skills: HashSet<String>,
    teams: HashSet<String>,
    tools: HashSet<String>,
    commands: HashSet<String>,
}

fn direct_subdirectory_names(path: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    let Ok(entries) = fs::read_dir(path) else {
        return names;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Ok(name) = entry.file_name().into_string()
        {
            names.insert(name);
        }
    }
    names
}

fn declared_content_names(
    unpacked_dir: Option<&Path>,
    contributions: &plugins::AssistantContributions,
) -> DeclaredContent {
    let (skills, teams) = match unpacked_dir {
        Some(root) => (
            direct_subdirectory_names(&root.join("skills")),
            direct_subdirectory_names(&root.join("teams")),
        ),
        None => (HashSet::new(), HashSet::new()),
    };
    DeclaredContent {
        skills,
        teams,
        tools: contributions
            .tools()
            .iter()
            .map(|tool| tool.name().to_owned())
            .collect(),
        commands: contributions
            .commands()
            .iter()
            .map(|command| command.name().to_owned())
            .collect(),
    }
}

fn validate_content_selection(
    selection: &plugins::ContentSelection,
    declared: &DeclaredContent,
) -> Result<(), plugins::PluginError> {
    for (names, allowed) in [
        (&selection.skills, &declared.skills),
        (&selection.teams, &declared.teams),
        (&selection.tools, &declared.tools),
        (&selection.commands, &declared.commands),
    ] {
        let mut seen = HashSet::new();
        for name in names {
            if !seen.insert(name.as_str()) || !allowed.contains(name) {
                return Err(invalid_input());
            }
        }
    }
    Ok(())
}

fn default_runtime_limits() -> plugins::RuntimeLimits {
    plugins::RuntimeLimits {
        tool_output_bytes: DEFAULT_TOOL_OUTPUT_BYTES,
        file_read_bytes: DEFAULT_FILE_READ_BYTES,
        request_context_chars: DEFAULT_REQUEST_CONTEXT_CHARS,
        hard_tool_output_bytes: HARD_TOOL_OUTPUT_BYTES,
        hard_file_read_bytes: HARD_FILE_READ_BYTES,
        hard_request_context_chars: HARD_REQUEST_CONTEXT_CHARS,
    }
}

fn normalized_runtime_limits(stored: Option<plugins::RuntimeLimits>) -> plugins::RuntimeLimits {
    let mut limits = stored.unwrap_or_else(default_runtime_limits);
    limits.hard_tool_output_bytes = HARD_TOOL_OUTPUT_BYTES;
    limits.hard_file_read_bytes = HARD_FILE_READ_BYTES;
    limits.hard_request_context_chars = HARD_REQUEST_CONTEXT_CHARS;
    limits
}

fn policy_hard_limit(key: plugins::PolicyKey) -> u64 {
    match key {
        plugins::PolicyKey::ToolOutputBytes => HARD_TOOL_OUTPUT_BYTES,
        plugins::PolicyKey::FileReadBytes => HARD_FILE_READ_BYTES,
        plugins::PolicyKey::RequestContextChars => u64::from(HARD_REQUEST_CONTEXT_CHARS),
    }
}

fn policy_effective_value(limits: &plugins::RuntimeLimits, key: plugins::PolicyKey) -> u64 {
    match key {
        plugins::PolicyKey::ToolOutputBytes => limits.tool_output_bytes,
        plugins::PolicyKey::FileReadBytes => limits.file_read_bytes,
        plugins::PolicyKey::RequestContextChars => u64::from(limits.request_context_chars),
    }
}

fn apply_policy_change(
    limits: &mut plugins::RuntimeLimits,
    key: plugins::PolicyKey,
    value: u64,
) -> Result<(), plugins::PluginError> {
    if value == 0 || value > policy_hard_limit(key) {
        return Err(invalid_input());
    }
    match key {
        plugins::PolicyKey::ToolOutputBytes => limits.tool_output_bytes = value,
        plugins::PolicyKey::FileReadBytes => limits.file_read_bytes = value,
        plugins::PolicyKey::RequestContextChars => {
            limits.request_context_chars = u32::try_from(value).map_err(|_| invalid_input())?;
        }
    }
    Ok(())
}

fn build_policy_confirmation(
    base: plugins::RuntimeLimits,
    changes: &[plugins::PolicyChange],
) -> Result<(plugins::RuntimeLimits, Vec<PluginPolicyConfirmChange>), plugins::PluginError> {
    let mut limits = base;
    let mut confirmation = Vec::with_capacity(changes.len());
    for change in changes {
        let old_value = policy_effective_value(&limits, change.key);
        apply_policy_change(&mut limits, change.key, change.value)?;
        confirmation.push(PluginPolicyConfirmChange {
            key: change.key,
            old_value,
            new_value: change.value,
            hard_limit: policy_hard_limit(change.key),
        });
    }
    Ok((limits, confirmation))
}

fn parse_plugin_id(plugin_id: &str) -> Result<plugins::PluginId, AppError> {
    plugins::PluginId::parse(plugin_id).map_err(|_| invalid_input().into())
}

struct RawTranscriptEntry {
    id: String,
    raw: serde_json::Map<String, serde_json::Value>,
    custom_type: Option<String>,
    role: Option<String>,
    is_compaction: bool,
    known: bool,
}

fn parse_session_entries(
    bytes: &[u8],
    expected_session_id: &str,
) -> Result<Vec<RawTranscriptEntry>, plugins::PluginError> {
    let text = std::str::from_utf8(bytes).map_err(|_| permission_denied())?;
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let header = lines.next().ok_or_else(permission_denied)?;
    let header: serde_json::Value =
        serde_json::from_str(header).map_err(|_| permission_denied())?;
    let Some(header) = header.as_object() else {
        return Err(permission_denied());
    };
    if header.get("format").and_then(serde_json::Value::as_str)
        != Some("openflow-session")
        || header
            .get("version")
            .and_then(serde_json::Value::as_u64)
            != Some(1)
        || header
            .get("id")
            .and_then(serde_json::Value::as_str)
            != Some(expected_session_id)
    {
        return Err(permission_denied());
    }
    let mut entries = Vec::new();
    for line in lines {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            break;
        };
        let serde_json::Value::Object(raw) = value else {
            break;
        };
        if raw.get("format").and_then(serde_json::Value::as_str) == Some("openflow-session") {
            continue;
        }
        let Some(id) = raw
            .get("id")
            .and_then(serde_json::Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
        else {
            break;
        };
        let custom_type = raw
            .get("customType")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let role = raw
            .get("item")
            .and_then(serde_json::Value::as_object)
            .and_then(|item| item.get("role"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let is_compaction = raw
            .get("replacement")
            .is_some_and(serde_json::Value::is_array);
        let known = raw.get("item").is_some_and(serde_json::Value::is_object)
            || custom_type.is_some()
            || is_compaction;
        entries.push(RawTranscriptEntry {
            id,
            raw,
            custom_type,
            role,
            is_compaction,
            known,
        });
    }
    Ok(entries)
}

fn session_deleted_ids(entry: &RawTranscriptEntry, include_self: bool) -> HashSet<String> {
    let mut ids = HashSet::new();
    if include_self {
        ids.insert(entry.id.clone());
    }
    if let Some(data) = entry.raw.get("data") {
        if let Some(items) = data
            .get("entryIds")
            .and_then(serde_json::Value::as_array)
        {
            for item in items {
                if let Some(id) = item.as_str() {
                    ids.insert(id.to_owned());
                }
            }
        }
        for key in ["messageId", "entryId"] {
            if let Some(id) = data.get(key).and_then(serde_json::Value::as_str) {
                ids.insert(id.to_owned());
            }
        }
    }
    ids
}

fn project_session_branch(entries: &[RawTranscriptEntry]) -> Vec<usize> {
    let mut effective: Vec<usize> = Vec::new();
    for (position, entry) in entries.iter().enumerate() {
        match entry.custom_type.as_deref() {
            Some("openflowRewind") => {
                let target = entry
                    .raw
                    .get("data")
                    .and_then(|data| data.get("entryId"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let keep = effective
                    .iter()
                    .position(|index| entries[*index].id == target)
                    .map_or(0, |position| position + 1);
                let pending: Vec<usize> = effective
                    .iter()
                    .skip(keep)
                    .copied()
                    .filter(|index| {
                        let candidate = &entries[*index];
                        if candidate.custom_type.as_deref() != Some("plugin_context") {
                            return false;
                        }
                        let Some(data) = candidate.raw.get("data") else {
                            return false;
                        };
                        let consumed = data
                            .get("consumedBy")
                            .and_then(serde_json::Value::as_str);
                        consumed.is_none()
                            || consumed.is_some_and(|consumer| {
                                entries[position + 1..]
                                    .iter()
                                    .any(|later| later.id == consumer)
                            })
                    })
                    .collect();
                effective.truncate(keep);
                effective.extend(pending);
            }
            Some("openflowDeleted") => {
                let ids = session_deleted_ids(entry, false);
                effective.retain(|index| !ids.contains(&entries[*index].id));
                effective.push(position);
            }
            Some("openflowDeletedUser" | "openflowDeletedEntry") => {
                let ids = session_deleted_ids(entry, true);
                effective.retain(|index| !ids.contains(&entries[*index].id));
                effective.push(position);
            }
            Some("openflowRetriedMessage") => {
                if let Some(message_id) = entry
                    .raw
                    .get("data")
                    .and_then(|data| data.get("messageId"))
                    .and_then(serde_json::Value::as_str)
                {
                    effective.retain(|index| entries[*index].id != message_id);
                }
                effective.push(position);
            }
            _ => {
                if entry.known {
                    effective.push(position);
                }
            }
        }
    }
    effective
}

fn active_session_branch(entries: &[RawTranscriptEntry], branch: &[usize]) -> Vec<usize> {
    let Some(compaction_position) = branch
        .iter()
        .rposition(|index| entries[*index].is_compaction)
    else {
        return branch.to_vec();
    };
    let compaction = &entries[branch[compaction_position]];
    let start = if let Some(first_kept) = compaction
        .raw
        .get("firstKeptEntryId")
        .and_then(serde_json::Value::as_str)
    {
        if let Some(found) = branch.iter().position(|index| entries[*index].id == first_kept) {
            found
        } else if let Some(raw_position) = entries.iter().position(|entry| entry.id == first_kept) {
            branch
                .iter()
                .position(|index| *index > raw_position)
                .unwrap_or(branch.len())
        } else {
            (compaction_position + 1).min(branch.len())
        }
    } else {
        (compaction_position + 1).min(branch.len())
    };
    branch[start..]
        .iter()
        .copied()
        .filter(|index| !entries[*index].is_compaction)
        .collect()
}

fn session_content_text(content: Option<&serde_json::Value>) -> String {
    match content {
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| {
                let part = part.as_object()?;
                if part.get("type").and_then(serde_json::Value::as_str) == Some("text") {
                    part.get("text")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn assistant_content(content: Option<&serde_json::Value>) -> (String, Vec<String>) {
    match content {
        Some(serde_json::Value::String(text)) => (text.clone(), Vec::new()),
        Some(serde_json::Value::Array(parts)) => {
            let mut texts = Vec::new();
            let mut tool_names = Vec::new();
            for part in parts {
                let Some(part) = part.as_object() else {
                    continue;
                };
                match part.get("type").and_then(serde_json::Value::as_str) {
                    Some("text") => {
                        if let Some(text) = part.get("text").and_then(serde_json::Value::as_str)
                            && !text.is_empty()
                        {
                            texts.push(text.to_owned());
                        }
                    }
                    Some("toolCall") => {
                        if let Some(name) =
                            part.get("name").and_then(serde_json::Value::as_str)
                                .filter(|name| !name.is_empty())
                            && !tool_names.iter().any(|existing| existing == name)
                        {
                            tool_names.push(name.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            (texts.join("\n\n"), tool_names)
        }
        _ => (String::new(), Vec::new()),
    }
}

fn session_timestamp_ms(raw: &serde_json::Map<String, serde_json::Value>) -> u64 {
    raw.get("timestamp")
        .and_then(serde_json::Value::as_str)
        .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
        .map(|timestamp| u64::try_from(timestamp.timestamp_millis()).unwrap_or(0))
        .unwrap_or(0)
}

fn transcript_entries_from_session(
    bytes: &[u8],
    query: &plugins::TranscriptQuery,
) -> Result<Vec<plugins::TranscriptEntry>, plugins::PluginError> {
    let entries = parse_session_entries(bytes, &query.session_id)?;
    let branch = project_session_branch(&entries);
    let active = active_session_branch(&entries, &branch);
    let mut metadata: HashMap<String, String> = HashMap::new();
    for index in &branch {
        let entry = &entries[*index];
        if entry.custom_type.as_deref() == Some("openflowUserMessage")
            && let Some(data) = entry.raw.get("data")
            && let Some(message_id) = data.get("messageId").and_then(serde_json::Value::as_str)
            && let Some(content) = data.get("content").and_then(serde_json::Value::as_str)
        {
            metadata.insert(message_id.to_owned(), content.to_owned());
        }
    }
    let retried: HashSet<String> = branch
        .iter()
        .filter_map(|index| {
            let entry = &entries[*index];
            if entry.custom_type.as_deref() != Some("openflowRetriedMessage") {
                return None;
            }
            entry
                .raw
                .get("data")
                .and_then(|data| data.get("messageId"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let mut tool_call_names: HashMap<String, String> = HashMap::new();
    for index in &branch {
        let entry = &entries[*index];
        let Some(item) = entry.raw.get("item").and_then(serde_json::Value::as_object) else {
            continue;
        };
        let Some(parts) = item.get("content").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for part in parts {
            let Some(part) = part.as_object() else {
                continue;
            };
            if part.get("type").and_then(serde_json::Value::as_str) != Some("toolCall") {
                continue;
            }
            if let (Some(id), Some(name)) = (
                part.get("id").and_then(serde_json::Value::as_str),
                part.get("name").and_then(serde_json::Value::as_str),
            ) {
                tool_call_names.insert(id.to_owned(), name.to_owned());
            }
        }
    }
    let mut transcript = Vec::new();
    for index in active {
        let entry = &entries[index];
        if let Some(custom_type) = entry.custom_type.as_deref() {
            if custom_type == "plugin_context"
                && query.include_plugin_context
                && let Some(data) = entry.raw.get("data")
            {
                transcript.push(plugins::TranscriptEntry {
                    id: entry.id.clone(),
                    role: plugins::TranscriptRole::PluginContext,
                    plugin_id: data
                        .get("pluginId")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                    text: data
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    truncated: false,
                    tool_names: Vec::new(),
                    created_at_ms: session_timestamp_ms(&entry.raw),
                });
            }
            continue;
        }
        let Some(item) = entry.raw.get("item").and_then(serde_json::Value::as_object) else {
            continue;
        };
        match entry.role.as_deref() {
            Some("user") => {
                let text = metadata
                    .get(&entry.id)
                    .cloned()
                    .unwrap_or_else(|| session_content_text(item.get("content")));
                if text.is_empty() {
                    continue;
                }
                transcript.push(plugins::TranscriptEntry {
                    id: entry.id.clone(),
                    role: plugins::TranscriptRole::User,
                    plugin_id: None,
                    text,
                    truncated: false,
                    tool_names: Vec::new(),
                    created_at_ms: session_timestamp_ms(&entry.raw),
                });
            }
            Some("assistant") => {
                let stop_reason = item
                    .get("stopReason")
                    .and_then(serde_json::Value::as_str);
                if stop_reason == Some("error") && retried.contains(&entry.id) {
                    continue;
                }
                let (text, tool_names) = assistant_content(item.get("content"));
                if text.is_empty() && tool_names.is_empty() {
                    continue;
                }
                transcript.push(plugins::TranscriptEntry {
                    id: entry.id.clone(),
                    role: plugins::TranscriptRole::Assistant,
                    plugin_id: None,
                    text,
                    truncated: false,
                    tool_names,
                    created_at_ms: session_timestamp_ms(&entry.raw),
                });
            }
            Some("toolResult") => {
                if !query.include_tool_results {
                    continue;
                }
                let text = session_content_text(item.get("content"));
                let mut tool_names = Vec::new();
                if let Some(name) = item
                    .get("toolName")
                    .and_then(serde_json::Value::as_str)
                    .filter(|name| !name.is_empty())
                {
                    tool_names.push(name.to_owned());
                } else if let Some(id) = item
                    .get("toolCallId")
                    .and_then(serde_json::Value::as_str)
                    && let Some(name) = tool_call_names.get(id)
                {
                    tool_names.push(name.clone());
                }
                transcript.push(plugins::TranscriptEntry {
                    id: entry.id.clone(),
                    role: plugins::TranscriptRole::Tool,
                    plugin_id: None,
                    text,
                    truncated: false,
                    tool_names,
                    created_at_ms: session_timestamp_ms(&entry.raw),
                });
            }
            _ => {}
        }
    }
    Ok(transcript)
}

fn truncate_transcript_text(text: &mut String, max_bytes: usize) {
    if text.len() <= max_bytes {
        return;
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

fn paginate_transcript(
    entries: Vec<plugins::TranscriptEntry>,
    limit: usize,
    before_entry_id: Option<&str>,
) -> Result<plugins::TranscriptPage, plugins::PluginError> {
    let end = match before_entry_id {
        Some(cursor) => entries
            .iter()
            .position(|entry| entry.id == cursor)
            .ok_or_else(invalid_input)?,
        None => entries.len(),
    };
    let mut selected: Vec<plugins::TranscriptEntry> = Vec::new();
    let mut total_bytes = 0usize;
    let mut index = end;
    let mut capped_by_bytes = false;
    let mut oldest_index = None;
    while index > 0 && selected.len() < limit {
        index -= 1;
        let mut entry = entries[index].clone();
        let entry_bytes = entry.text.len();
        if total_bytes.saturating_add(entry_bytes) > MAX_TRANSCRIPT_TEXT_BYTES {
            if selected.is_empty() {
                let remaining = MAX_TRANSCRIPT_TEXT_BYTES.saturating_sub(total_bytes);
                truncate_transcript_text(&mut entry.text, remaining);
                entry.truncated = true;
                total_bytes = total_bytes.saturating_add(entry.text.len());
                selected.push(entry);
                oldest_index = Some(index);
            }
            capped_by_bytes = true;
            break;
        }
        total_bytes = total_bytes.saturating_add(entry_bytes);
        selected.push(entry);
        oldest_index = Some(index);
    }
    let older_exist = oldest_index.is_some_and(|index| index > 0);
    let entry_truncated = selected.iter().any(|entry| entry.truncated);
    selected.reverse();
    let next_before_id = if older_exist {
        selected.first().map(|entry| entry.id.clone())
    } else {
        None
    };
    Ok(plugins::TranscriptPage {
        entries: selected,
        next_before_id,
        truncated: capped_by_bytes || entry_truncated,
    })
}

fn record_assistant_missing(
    coordinator: &PluginCoordinator,
    plugin: &plugins::PluginId,
) -> Result<bool, AppError> {
    let state = coordinator.state();
    let record = state
        .plugins
        .get(plugin)
        .ok_or_else(|| app_error("app.not_found"))?;
    Ok(record.assistant.is_none())
}

fn hook_status_for_creation_error(error: &plugins::PluginError) -> PluginAssistantHookStatus {
    match error.code() {
        plugins::PluginErrorCode::ResourceLimit => PluginAssistantHookStatus::ResourceLimited,
        _ => PluginAssistantHookStatus::Inactive,
    }
}

fn hook_status_tag(status: &PluginAssistantHookStatus) -> u8 {
    match status {
        PluginAssistantHookStatus::Inactive => 0,
        PluginAssistantHookStatus::Active => 1,
        PluginAssistantHookStatus::Faulted { .. } => 2,
        PluginAssistantHookStatus::ResourceLimited => 3,
    }
}

fn same_hook_status(
    left: &PluginAssistantHookStatus,
    right: &PluginAssistantHookStatus,
) -> bool {
    hook_status_tag(left) == hook_status_tag(right)
}

pub(crate) fn unpacked_root(handle: &AppHandle) -> PathBuf {
    handle.0.data_directory.join("plugins").join("unpacked")
}

pub(crate) fn unpacked_plugin_root(
    handle: &AppHandle,
    plugin: &plugins::PluginId,
) -> PathBuf {
    unpacked_root(handle).join(plugin_segment(plugin))
}

pub(crate) fn unpacked_digest_root(
    handle: &AppHandle,
    plugin: &plugins::PluginId,
    digest: &plugins::PackageDigest,
) -> PathBuf {
    unpacked_plugin_root(handle, plugin).join(digest.to_hex())
}

fn unpack_io_error(error: std::io::Error) -> AppError {
    AppError::builder(ErrorCode::from_static("app.io"))
        .source(error)
        .build()
}

fn protect_tree_entries(path: &Path) -> std::io::Result<()> {
    let entries = fs::read_dir(path)?;
    for entry in entries {
        let entry = entry?;
        let entry_path = entry.path();
        let metadata = fs::symlink_metadata(&entry_path)?;
        if metadata.is_dir() {
            protect_tree_entries(&entry_path)?;
            #[cfg(unix)]
            fs::set_permissions(&entry_path, fs::Permissions::from_mode(0o555))?;
        } else {
            #[cfg(unix)]
            fs::set_permissions(&entry_path, fs::Permissions::from_mode(0o444))?;
        }
    }
    Ok(())
}

fn make_writable_tree(path: &Path) -> std::io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        #[cfg(unix)]
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            make_writable_tree(&entry.path())?;
        }
    }
    Ok(())
}

fn remove_readonly_tree(path: &Path) -> Result<(), AppError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            make_writable_tree(path).map_err(unpack_io_error)?;
            fs::remove_dir_all(path).map_err(unpack_io_error)
        }
        Ok(_) => fs::remove_file(path).map_err(unpack_io_error),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(unpack_io_error(error)),
    }
}

fn write_unpacked_tree(temp: &Path, verified: &plugins::VerifiedPackage) -> Result<(), AppError> {
    fs::create_dir_all(temp).map_err(unpack_io_error)?;
    let mut wrote_any = false;
    for (path, bytes) in verified
        .skills()
        .chain(verified.teams())
        .chain(verified.tools())
    {
        wrote_any = true;
        let mut destination = temp.to_path_buf();
        for segment in path.as_str().split('/') {
            destination.push(segment);
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(unpack_io_error)?;
        }
        fs::write(&destination, bytes).map_err(unpack_io_error)?;
    }
    if !wrote_any {
        return Ok(());
    }
    protect_tree_entries(temp).map_err(unpack_io_error)
}

pub(crate) fn ensure_unpacked_resources(
    handle: &AppHandle,
    verified: &plugins::VerifiedPackage,
) -> Result<Option<PathBuf>, AppError> {
    if !is_assistant_manifest(verified.manifest()) {
        return Ok(None);
    }
    let has_resources = verified.skills().next().is_some()
        || verified.teams().next().is_some()
        || verified.tools().next().is_some();
    if !has_resources {
        return Ok(None);
    }
    let plugin = verified.manifest().id();
    let target = unpacked_digest_root(handle, plugin, verified.digest());
    if target.is_dir() {
        return Ok(Some(target));
    }
    let parent = unpacked_plugin_root(handle, plugin);
    fs::create_dir_all(&parent).map_err(unpack_io_error)?;
    let temp = parent.join(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
    if let Err(error) = write_unpacked_tree(&temp, verified) {
        if let Err(cleanup_error) = remove_readonly_tree(&temp) {
            logging::warn!(
                error.code = %cleanup_error.code().as_str(),
                "app.failed_to_remove_bundle_directory"
            );
        }
        return Err(error);
    }
    match fs::rename(&temp, &target) {
        Ok(()) => {
            // macOS refuses to rename a read-only directory, so the root is protected last.
            #[cfg(unix)]
            fs::set_permissions(&target, fs::Permissions::from_mode(0o555))
                .map_err(unpack_io_error)?;
            Ok(Some(target))
        }
        Err(_) if target.is_dir() => {
            if let Err(cleanup_error) = remove_readonly_tree(&temp) {
                logging::warn!(
                    error.code = %cleanup_error.code().as_str(),
                    "app.failed_to_remove_bundle_directory"
                );
            }
            Ok(Some(target))
        }
        Err(error) => {
            if let Err(cleanup_error) = remove_readonly_tree(&temp) {
                logging::warn!(
                    error.code = %cleanup_error.code().as_str(),
                    "app.failed_to_remove_bundle_directory"
                );
            }
            Err(unpack_io_error(error))
        }
    }
}

pub(crate) fn remove_unpacked_plugin(
    handle: &AppHandle,
    plugin: &plugins::PluginId,
) -> Result<(), AppError> {
    remove_readonly_tree(&unpacked_plugin_root(handle, plugin))
}

pub(crate) fn remove_unpacked_digest(
    handle: &AppHandle,
    plugin: &plugins::PluginId,
    digest: &plugins::PackageDigest,
) {
    if let Err(error) = remove_readonly_tree(&unpacked_digest_root(handle, plugin, digest)) {
        logging::warn!(
            error.code = %error.code().as_str(),
            "app.plugin_storage_operation_failed"
        );
    }
}

pub(crate) fn cleanup_unpacked_digests(
    handle: &AppHandle,
    plugin: &plugins::PluginId,
    keep: Option<&plugins::PackageDigest>,
) {
    let root = unpacked_plugin_root(handle, plugin);
    let keep_name = keep.map(plugins::PackageDigest::to_hex);
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            logging::warn!("app.plugin_package_sweep_failed");
            return;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            logging::warn!("app.plugin_package_sweep_failed");
            continue;
        };
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if keep_name.as_deref().is_some_and(|keep| keep == name.as_ref()) {
            continue;
        }
        if let Err(error) = remove_readonly_tree(&entry.path()) {
            logging::warn!(
                error.code = %error.code().as_str(),
                "app.plugin_package_sweep_failed"
            );
        }
    }
}

impl AppHandle {
    pub fn plugin_assistant_view(
        &self,
        plugin: &plugins::PluginId,
    ) -> Result<PluginAssistantView, AppError> {
        self.0.plugins.plugin_assistant_view_inner(plugin)
    }

    pub async fn set_plugin_assistant_contribution(
        &self,
        plugin: &plugins::PluginId,
        kind: plugins::AssistantContribution,
        enabled: bool,
    ) -> Result<PluginAssistantView, AppError> {
        let handle = self.clone();
        let plugin = plugin.clone();
        let view_plugin = plugin.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .set_plugin_assistant_contribution_inner(&handle, &plugin, kind, enabled)
                .await
        })
        .await?;
        self.0.plugins.plugin_assistant_view_inner(&view_plugin)
    }

    pub fn plugin_assistant_order(&self) -> Result<Vec<plugins::PluginId>, AppError> {
        Ok(self.0.plugins.assistant_extension_order())
    }

    pub async fn set_plugin_assistant_order(
        &self,
        order: Vec<plugins::PluginId>,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .set_assistant_extension_order(&handle, &order)
                .await
                .map_err(AppError::from)
        })
        .await
    }

    pub async fn re_enable_plugin_assistant_hooks(
        &self,
        plugin: &plugins::PluginId,
    ) -> Result<PluginAssistantView, AppError> {
        let handle = self.clone();
        let plugin = plugin.clone();
        let view_plugin = plugin.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .re_enable_assistant_hooks_inner(&handle, &plugin)
                .await
        })
        .await?;
        self.0.plugins.plugin_assistant_view_inner(&view_plugin)
    }

    pub fn answer_plugin_contribution_confirm(
        &self,
        request_id: &str,
        approved: bool,
    ) -> Result<(), AppError> {
        self.0
            .plugins
            .answer_contribution_confirmation(request_id, approved)
    }

    pub fn answer_plugin_policy_confirmation(
        &self,
        confirmation_id: impl AsRef<str>,
        approved: bool,
    ) -> Result<(), AppError> {
        self.0
            .plugins
            .answer_policy_confirmation(confirmation_id.as_ref(), approved)
    }

    pub async fn reset_plugin_policy_limits(
        &self,
        plugin_id: impl AsRef<str> + Send,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let plugin_id = plugin_id.as_ref().to_owned();
        self.on_runtime(async move {
            let plugin = parse_plugin_id(&plugin_id)?;
            handle
                .0
                .plugins
                .reset_plugin_policy_limits_inner(&handle, &plugin)
                .await
        })
        .await
    }

    pub async fn set_plugin_assistant_retry_enabled(
        &self,
        plugin_id: impl AsRef<str> + Send,
        enabled: bool,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let plugin_id = plugin_id.as_ref().to_owned();
        self.on_runtime(async move {
            let plugin = parse_plugin_id(&plugin_id)?;
            handle
                .0
                .plugins
                .set_plugin_assistant_retry_enabled_inner(&handle, &plugin, enabled)
                .await
        })
        .await
    }

    pub async fn set_plugin_assistant_policy_enabled(
        &self,
        plugin_id: impl AsRef<str> + Send,
        enabled: bool,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let plugin_id = plugin_id.as_ref().to_owned();
        self.on_runtime(async move {
            let plugin = parse_plugin_id(&plugin_id)?;
            handle
                .0
                .plugins
                .set_plugin_assistant_policy_enabled_inner(&handle, &plugin, enabled)
                .await
        })
        .await
    }

    pub fn assistant_surfaces(
        &self,
        slot: plugins::AssistantSurfaceSlot,
        scope: Option<plugins::RunScope>,
    ) -> Vec<AssistantSurfaceDescriptor> {
        self.0.plugins.assistant_surfaces_for(slot, scope)
    }

    pub async fn render_assistant_surface(
        &self,
        plugin_id: impl AsRef<str> + Send,
        request: plugins::SurfaceRequest,
        cancel: CancellationToken,
    ) -> Result<AssistantSurfaceView, AppError> {
        let handle = self.clone();
        let plugin_id = plugin_id.as_ref().to_owned();
        self.on_runtime(async move {
            let plugin = parse_plugin_id(&plugin_id)?;
            handle
                .0
                .plugins
                .render_assistant_surface_view(&handle, &plugin, request, cancel)
                .await
        })
        .await
    }

    pub async fn send_assistant_surface_event(
        &self,
        plugin_id: impl AsRef<str> + Send,
        surface_id: impl AsRef<str> + Send,
        expected_revision: u64,
        event_json: impl AsRef<str> + Send,
        cancel: CancellationToken,
    ) -> Result<AssistantSurfaceView, AppError> {
        let handle = self.clone();
        let plugin_id = plugin_id.as_ref().to_owned();
        let surface_id = surface_id.as_ref().to_owned();
        let event_json = event_json.as_ref().to_owned();
        self.on_runtime(async move {
            let plugin = parse_plugin_id(&plugin_id)?;
            handle
                .0
                .plugins
                .send_assistant_surface_event_view(
                    &handle,
                    &plugin,
                    &surface_id,
                    expected_revision,
                    event_json,
                    cancel,
                )
                .await
        })
        .await
    }

    pub fn max_system_prompt_chars(&self) -> usize {
        self.0.plugins.max_system_prompt_chars()
    }

    pub async fn set_max_system_prompt_chars(&self, chars: usize) -> Result<usize, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .0
                .plugins
                .set_max_system_prompt_chars(&handle, chars)
                .await
        })
        .await
    }

    pub fn default_sensitive_workspace_patterns(&self) -> &'static [&'static str] {
        crate::adapters::plugin_workspace_read::default_sensitive_workspace_patterns()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_MANIFEST: &str = r#"schema_version = 1
id = "example.full"
name = "Example Full"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
assistant_prompt = true
assistant_prompt_replace = true
assistant_input = true
assistant_observe = true
assistant_tools = true
assistant_commands = true

[contributions.assistant]
short_name = "full"
skills = true
teams = true

[contributions.assistant.sections]
replace_all = true

[contributions.assistant.before_turn]

[contributions.assistant.after_assistant]

[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup.description"
parameters_schema = "tools/lookup.schema.json"
access = "read"

[[contributions.assistant.commands]]
name = "mode"
label_key = "commands.mode.label"
description_key = "commands.mode.description"
"#;

    const OLD_UPGRADE_MANIFEST: &str = r#"schema_version = 1
id = "example.upgrade"
name = "Example Upgrade"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
assistant_prompt = true
assistant_prompt_replace = true
assistant_tools = true
assistant_commands = true

[contributions.assistant]
short_name = "upgrade"

[contributions.assistant.sections]
replace_all = true

[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup.description"
parameters_schema = "tools/lookup.schema.json"
access = "read"

[[contributions.assistant.commands]]
name = "mode"
label_key = "commands.mode.label"
description_key = "commands.mode.description"
"#;

    const NEW_UPGRADE_MANIFEST: &str = r#"schema_version = 1
id = "example.upgrade"
name = "Example Upgrade"
version = "2.0.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
assistant_prompt = true
assistant_input = true

[contributions.assistant]
short_name = "upgrade"
skills = true
teams = true

[contributions.assistant.sections]

[contributions.assistant.before_turn]
"#;

    fn contributions_and_grants(
        manifest_toml: &str,
    ) -> (plugins::AssistantContributions, plugins::PermissionGrants) {
        let manifest = plugins::parse_manifest(manifest_toml).expect("manifest");
        let grants = plugins::PermissionGrants::approve_all(manifest.permissions());
        (manifest.contributions().assistant().clone(), grants)
    }

    #[test]
    fn registry_assistant_defaults_and_old_registry_round_trip() {
        let (contributions, grants) = contributions_and_grants(FULL_MANIFEST);
        let assistant = RegistryAssistant::install(&contributions, &grants, 3);
        assert_eq!(assistant.order, 3);
        assert!(assistant.skills);
        assert!(assistant.teams);
        assert!(assistant.sections);
        assert!(!assistant.replace_all);
        assert!(assistant.tools);
        assert!(assistant.commands);
        assert!(assistant.before_turn);
        assert!(assistant.after_assistant);
        let serialized = serde_json::to_value(&assistant).expect("assistant json");
        assert_eq!(serialized["replace_all"], serde_json::json!(false));
        assert_eq!(serialized["before_turn"], serde_json::json!(true));
        assert_eq!(serialized["after_assistant"], serde_json::json!(true));
        assert_eq!(serialized["order"], serde_json::json!(3));

        let old = br#"{
            "schema_version": 1,
            "plugins": [
                {
                    "id": "example.old",
                    "active_digest": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "version": "1.3.0",
                    "enabled": true,
                    "approved_permissions": {"node_read": true},
                    "installed_at_ms": 1760000000000,
                    "config_bound": true,
                    "future_entry": "kept"
                }
            ]
        }"#;
        let document: crate::plugins_runtime::RegistryDocument =
            serde_json::from_slice(old).expect("old registry");
        let plugin = plugins::PluginId::parse("example.old").expect("id");
        let entry = document.find(&plugin).expect("entry");
        assert!(entry.assistant.is_none());
        let written = document.to_bytes().expect("bytes");
        let text = String::from_utf8(written).expect("utf8");
        assert!(!text.contains("\"assistant\""));
        assert!(text.contains("future_entry"));
    }

    #[test]
    fn registry_assistant_upgrade_preserves_switches_drops_removed_and_defaults_new() {
        let (old_contributions, old_grants) = contributions_and_grants(OLD_UPGRADE_MANIFEST);
        let mut old_assistant = RegistryAssistant::install(&old_contributions, &old_grants, 5);
        old_assistant.set(plugins::AssistantContribution::Sections, false);
        old_assistant.set(plugins::AssistantContribution::Commands, true);

        let (new_contributions, new_grants) = contributions_and_grants(NEW_UPGRADE_MANIFEST);
        let upgraded = RegistryAssistant::upgrade(
            Some(&old_assistant),
            Some(&old_contributions),
            &new_contributions,
            &new_grants,
            5,
        );
        assert_eq!(upgraded.order, 5);
        assert!(!upgraded.sections);
        assert!(!upgraded.tools);
        assert!(!upgraded.commands);
        assert!(!upgraded.replace_all);
        assert!(upgraded.before_turn);
        assert!(upgraded.skills);
        assert!(upgraded.teams);

        let fresh = RegistryAssistant::upgrade(
            None,
            None,
            &new_contributions,
            &new_grants,
            9,
        );
        assert_eq!(fresh.order, 9);
        assert!(fresh.sections);
        assert!(!fresh.replace_all);
        assert!(fresh.before_turn);
        assert!(fresh.skills);
        assert!(fresh.teams);

        let mut all = RegistryAssistant::install(&old_contributions, &old_grants, 0);
        all.set(plugins::AssistantContribution::Skills, true);
        all.set(plugins::AssistantContribution::Teams, true);
        all.revoke_permissions();
        assert!(all.skills);
        assert!(all.teams);
        assert!(!all.sections);
        assert!(!all.replace_all);
        assert!(!all.tools);
        assert!(!all.commands);
        assert!(!all.before_turn);
        assert!(!all.after_assistant);
    }

    #[test]
    fn policy_confirmation_builds_changes_and_rejects_out_of_range_values() {
        let base = default_runtime_limits();
        let changes = vec![
            plugins::PolicyChange {
                key: plugins::PolicyKey::ToolOutputBytes,
                value: 128 * 1024,
            },
            plugins::PolicyChange {
                key: plugins::PolicyKey::RequestContextChars,
                value: 16_384,
            },
        ];
        let (limits, confirmation) =
            build_policy_confirmation(base, &changes).expect("confirmation");
        assert_eq!(limits.tool_output_bytes, 128 * 1024);
        assert_eq!(limits.request_context_chars, 16_384);
        assert_eq!(confirmation.len(), 2);
        assert_eq!(confirmation[0].key, plugins::PolicyKey::ToolOutputBytes);
        assert_eq!(confirmation[0].old_value, DEFAULT_TOOL_OUTPUT_BYTES);
        assert_eq!(confirmation[0].new_value, 128 * 1024);
        assert_eq!(confirmation[0].hard_limit, HARD_TOOL_OUTPUT_BYTES);
        assert_eq!(
            confirmation[1].key,
            plugins::PolicyKey::RequestContextChars
        );
        assert_eq!(
            confirmation[1].old_value,
            u64::from(DEFAULT_REQUEST_CONTEXT_CHARS)
        );
        assert_eq!(confirmation[1].new_value, 16_384);
        assert_eq!(
            confirmation[1].hard_limit,
            u64::from(HARD_REQUEST_CONTEXT_CHARS)
        );
        for invalid in [
            plugins::PolicyChange {
                key: plugins::PolicyKey::ToolOutputBytes,
                value: 0,
            },
            plugins::PolicyChange {
                key: plugins::PolicyKey::ToolOutputBytes,
                value: HARD_TOOL_OUTPUT_BYTES + 1,
            },
            plugins::PolicyChange {
                key: plugins::PolicyKey::FileReadBytes,
                value: 0,
            },
            plugins::PolicyChange {
                key: plugins::PolicyKey::RequestContextChars,
                value: u64::from(HARD_REQUEST_CONTEXT_CHARS) + 1,
            },
        ] {
            let error = build_policy_confirmation(base, &[invalid]).expect_err("invalid value");
            assert_eq!(error.code(), plugins::PluginErrorCode::InvalidInput);
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
pub(crate) mod app_tests {
    use std::time::{Duration, Instant};

    use agent::{SkillCatalog, TeamCatalog, ToolProvider, ToolRequest, WorkspaceId};
    use workspace::WorkspaceRoot;

    use super::*;
    use crate::test_support::TestAppHarness;
    use plugins::test_support::{
        INTERACTIVE_V1_4_LOCALE_EN, INTERACTIVE_V1_4_TOOL_SCHEMA,
        interactive_v1_4_host_assistant_probe, interactive_v1_4_minimal,
        interactive_v1_4_package,
    };

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                let mask = if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
                crc = (crc >> 1) ^ mask;
            }
        }
        !crc
    }

    pub(crate) fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let offset = out.len() as u32;
            let name = name.as_bytes();
            let crc = crc32(data);
            let size = data.len() as u32;
            out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
            out.extend_from_slice(&20_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0_u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(data);

            central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
            central.extend_from_slice(&20_u16.to_le_bytes());
            central.extend_from_slice(&20_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&(0o100_644_u32 << 16).to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name);
        }
        let central_offset = out.len() as u32;
        let central_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&central_size.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out
    }

    pub(crate) fn manifest(id: &str, name: &str, version: &str, permissions: &str, assistant: &str) -> String {
        format!(
            "schema_version = 1\nid = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\nworld = \"interactive-plugin\"\nwit_version = \"1.4.0\"\n\n[permissions]\n{permissions}\n\n[contributions.assistant]\n{assistant}\n"
        )
    }

    pub(crate) fn package_with_files(
        manifest_toml: &str,
        component: &[u8],
        extra_files: &[(&str, &[u8])],
    ) -> Vec<u8> {
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("plugin.toml", manifest_toml.as_bytes()),
            ("plugin.wasm", component),
            ("i18n/en.json", INTERACTIVE_V1_4_LOCALE_EN.as_bytes()),
        ];
        entries.extend_from_slice(extra_files);
        stored_zip(&entries)
    }

    pub(crate) fn v1_4_package(manifest_toml: &str, extra_files: &[(&str, &[u8])]) -> Vec<u8> {
        package_with_files(manifest_toml, &interactive_v1_4_minimal(), extra_files)
    }

    fn call_context(
        handle: &AppHandle,
        plugin: &plugins::PluginId,
        purpose: plugins::CallPurpose,
        hook: bool,
    ) -> (plugins::CallContext, CancellationToken) {
        let (digest, main_generation, hook_generation) = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(plugin).expect("record");
            let binding = record.binding.as_ref().expect("binding");
            let hook_generation = *binding
                .hook_generation
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            (
                binding.digest.clone(),
                binding.main_generation.get().copied().expect("main generation"),
                hook_generation,
            )
        };
        let generation = if hook {
            hook_generation.expect("hook generation")
        } else {
            main_generation
        };
        let cancel = CancellationToken::new();
        let call = plugins::CallContext::new(
            plugin.clone(),
            digest,
            generation,
            purpose,
            Instant::now() + Duration::from_secs(30),
            cancel.clone(),
        );
        (call, cancel)
    }

    async fn wait_contribution_changed(
        events: &mut AppEvents,
        expected: &plugins::PluginId,
    ) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let delivery = tokio::time::timeout(remaining, events.next())
                .await
                .expect("event timeout")
                .expect("event stream");
            if let AppEventDelivery::Event {
                event: AppEvent::PluginAssistantChanged { plugin },
                ..
            } = delivery
                && &plugin == expected
            {
                return;
            }
        }
    }

    async fn wait_confirm_requested(
        events: &mut AppEvents,
    ) -> (String, plugins::PluginId, String, Vec<plugins::AssistantContribution>) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let delivery = tokio::time::timeout(remaining, events.next())
                .await
                .expect("event timeout")
                .expect("event stream");
            if let AppEventDelivery::Event {
                event:
                    AppEvent::PluginContributionConfirmRequested {
                        request_id,
                        plugin,
                        plugin_name,
                        kinds,
                    },
                ..
            } = delivery
            {
                return (request_id, plugin, plugin_name, kinds);
            }
        }
    }

    #[tokio::test]
    async fn host_assistant_states_sections_changed_and_immediate_disable() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let services = handle.0.plugins.services().expect("services");
        let (_, mut events) = handle.subscribe();

        let (main_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::AssistantCommand,
            false,
        );
        let states = services
            .assistant_contribution_states(&main_call)
            .await
            .expect("states");
        assert_eq!(states.len(), 6);
        let expected = [
            (plugins::AssistantContribution::Sections, true),
            (plugins::AssistantContribution::ReplaceAll, false),
            (plugins::AssistantContribution::Tools, true),
            (plugins::AssistantContribution::Commands, true),
            (plugins::AssistantContribution::BeforeTurn, true),
            (plugins::AssistantContribution::AfterAssistant, true),
        ];
        for (state, (kind, enabled)) in states.iter().zip(expected) {
            assert_eq!(state.kind(), kind);
            assert!(state.authorized());
            assert_eq!(state.enabled(), enabled);
        }

        let before = handle.0.plugins.assistant_revision();
        let (hook_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::AssistantPrompt,
            true,
        );
        services
            .assistant_sections_changed(&hook_call)
            .await
            .expect("sections changed");
        wait_contribution_changed(&mut events, &plugin).await;
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].sections_revision, 1);
        assert!(handle.0.plugins.assistant_revision() > before);

        let (settings_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::SettingsEvent,
            false,
        );
        let updated = services
            .assistant_set_contributions(
                &settings_call,
                vec![plugins::AssistantContribution::BeforeTurn],
                false,
            )
            .await
            .expect("immediate disable");
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].kind(), plugins::AssistantContribution::BeforeTurn);
        assert!(updated[0].authorized());
        assert!(!updated[0].enabled());
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert!(!snapshot[0].switches.enabled(plugins::AssistantContribution::BeforeTurn));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn host_assistant_enable_requires_single_confirmation_and_rejects_without_listener() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let services = handle.0.plugins.services().expect("services");
        let (settings_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::SettingsEvent,
            false,
        );
        let denied = services
            .assistant_set_contributions(
                &settings_call,
                vec![plugins::AssistantContribution::ReplaceAll],
                true,
            )
            .await
            .expect_err("no listener");
        assert_eq!(denied.code(), plugins::PluginErrorCode::PermissionDenied);
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert!(!snapshot[0].switches.enabled(plugins::AssistantContribution::ReplaceAll));

        let (_, mut events) = handle.subscribe();
        let running_services = Arc::clone(&services);
        let running_call = settings_call.clone();
        let request = tokio::spawn(async move {
            running_services
                .assistant_set_contributions(
                    &running_call,
                    vec![plugins::AssistantContribution::ReplaceAll],
                    true,
                )
                .await
        });
        let (request_id, event_plugin, plugin_name, kinds) =
            wait_confirm_requested(&mut events).await;
        assert_eq!(event_plugin, plugin);
        assert_eq!(plugin_name, "Example Assistant");
        assert_eq!(kinds, vec![plugins::AssistantContribution::ReplaceAll]);
        handle
            .answer_plugin_contribution_confirm(&request_id, false)
            .expect("answer denied");
        assert!(handle
            .answer_plugin_contribution_confirm(&request_id, true)
            .is_err());
        let states = request.await.expect("join").expect("set result");
        assert_eq!(states[0].kind(), plugins::AssistantContribution::ReplaceAll);
        assert!(!states[0].enabled());
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert!(!snapshot[0].switches.enabled(plugins::AssistantContribution::ReplaceAll));

        services
            .assistant_set_contributions(
                &settings_call,
                vec![plugins::AssistantContribution::Commands],
                false,
            )
            .await
            .expect("disable command");
        wait_contribution_changed(&mut events, &plugin).await;
        let running_services = Arc::clone(&services);
        let running_call = settings_call.clone();
        let request = tokio::spawn(async move {
            running_services
                .assistant_set_contributions(
                    &running_call,
                    vec![
                        plugins::AssistantContribution::ReplaceAll,
                        plugins::AssistantContribution::Commands,
                    ],
                    true,
                )
                .await
        });
        let (request_id, _, _, kinds) = wait_confirm_requested(&mut events).await;
        assert_eq!(
            kinds,
            vec![
                plugins::AssistantContribution::ReplaceAll,
                plugins::AssistantContribution::Commands,
            ]
        );
        handle
            .answer_plugin_contribution_confirm(&request_id, true)
            .expect("answer approved");
        let states = request.await.expect("join").expect("set result");
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].kind(), plugins::AssistantContribution::ReplaceAll);
        assert!(states[0].enabled());
        assert_eq!(states[1].kind(), plugins::AssistantContribution::Commands);
        assert!(states[1].enabled());
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert!(snapshot[0].switches.enabled(plugins::AssistantContribution::ReplaceAll));
        assert!(snapshot[0].switches.enabled(plugins::AssistantContribution::Commands));
        wait_contribution_changed(&mut events, &plugin).await;
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn pending_contribution_confirmation_is_cleaned_up_when_plugin_disabled() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let services = handle.0.plugins.services().expect("services");
        let (_, mut events) = handle.subscribe();
        let (settings_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::SettingsEvent,
            false,
        );
        let running_services = Arc::clone(&services);
        let running_call = settings_call.clone();
        let request = tokio::spawn(async move {
            running_services
                .assistant_set_contributions(
                    &running_call,
                    vec![plugins::AssistantContribution::ReplaceAll],
                    true,
                )
                .await
        });
        let (request_id, _, _, _) = wait_confirm_requested(&mut events).await;
        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .set_plugin_enabled(PluginEnableRequest::new(plugin.clone(), generation, false))
            .await
            .expect("disable plugin");
        let error = request.await.expect("join").expect_err("pending cancelled");
        assert_eq!(error.code(), plugins::PluginErrorCode::Cancelled);
        assert!(handle
            .answer_plugin_contribution_confirm(&request_id, true)
            .is_err());
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn host_assistant_rejects_undeclared_and_unauthorized_kinds_without_changes() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let services = handle.0.plugins.services().expect("services");
        let (settings_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::SettingsEvent,
            false,
        );
        let undeclared = services
            .assistant_set_contributions(
                &settings_call,
                vec![
                    plugins::AssistantContribution::ReplaceAll,
                    plugins::AssistantContribution::Skills,
                ],
                true,
            )
            .await
            .expect_err("undeclared");
        assert_eq!(
            undeclared.code(),
            plugins::PluginErrorCode::CapabilityUnavailable
        );
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert!(!snapshot[0].switches.enabled(plugins::AssistantContribution::ReplaceAll));

        let unauthorized_manifest = manifest(
            "example.unauthorized",
            "Example Unauthorized",
            "1.0.0",
            "assistant_prompt_replace = true\n",
            "short_name = \"lonely\"\n\n[contributions.assistant.sections]\nreplace_all = true\n",
        );
        let installed = harness
            .install_plugin_package(v1_4_package(&unauthorized_manifest, &[]))
            .await
            .expect("install unauthorized");
        let unauthorized_plugin = installed.plugin().clone();
        let services = handle.0.plugins.services().expect("services");
        let (main_call, _) = call_context(
            &handle,
            &unauthorized_plugin,
            plugins::CallPurpose::SettingsEvent,
            false,
        );
        let states = services
            .assistant_contribution_states(&main_call)
            .await
            .expect("states");
        let sections = states
            .iter()
            .find(|state| state.kind() == plugins::AssistantContribution::Sections)
            .expect("sections state");
        assert!(!sections.authorized());
        assert!(!sections.enabled());
        let replace_all = states
            .iter()
            .find(|state| state.kind() == plugins::AssistantContribution::ReplaceAll)
            .expect("replace state");
        assert!(replace_all.authorized());
        assert!(!replace_all.enabled());
        let rejected = services
            .assistant_set_contributions(
                &main_call,
                vec![plugins::AssistantContribution::Sections],
                false,
            )
            .await
            .expect_err("unauthorized");
        assert_eq!(rejected.code(), plugins::PluginErrorCode::PermissionDenied);
        let rejected_undeclared = services
            .assistant_set_contributions(
                &main_call,
                vec![plugins::AssistantContribution::Tools],
                true,
            )
            .await
            .expect_err("undeclared tool");
        assert_eq!(
            rejected_undeclared.code(),
            plugins::PluginErrorCode::CapabilityUnavailable
        );
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn hook_purpose_and_generation_are_checked_against_the_right_instance() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let services = handle.0.plugins.services().expect("services");
        let (main_digest, main_generation, hook_generation) = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(&plugin).expect("record");
            let binding = record.binding.as_ref().expect("binding");
            (
                binding.digest.clone(),
                binding.main_generation.get().copied().expect("main"),
                *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .as_ref()
                    .expect("hook generation"),
            )
        };
        let make_call = |purpose, generation| {
            plugins::CallContext::new(
                plugin.clone(),
                main_digest.clone(),
                generation,
                purpose,
                Instant::now() + Duration::from_secs(30),
                CancellationToken::new(),
            )
        };
        let hook_purpose_main_generation = make_call(
            plugins::CallPurpose::AssistantPrompt,
            main_generation,
        );
        let error = services
            .assistant_sections_changed(&hook_purpose_main_generation)
            .await
            .expect_err("main instance cannot use hook purpose");
        assert_eq!(error.code(), plugins::PluginErrorCode::StaleHandle);
        let hook_generation_main_purpose = make_call(
            plugins::CallPurpose::SettingsEvent,
            hook_generation,
        );
        let error = services
            .assistant_contribution_states(&hook_generation_main_purpose)
            .await
            .expect_err("hook instance cannot use main purpose");
        assert_eq!(error.code(), plugins::PluginErrorCode::StaleHandle);
        let (hook_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::AssistantPrompt,
            true,
        );
        let (main_call, _) = call_context(
            &handle,
            &plugin,
            plugins::CallPurpose::NodeAction,
            false,
        );
        services
            .assistant_sections_changed(&main_call)
            .await
            .expect("main may call sections changed");
        services
            .assistant_contribution_states(&hook_call)
            .await
            .expect("hook may query states");
        let tool_call = make_call(plugins::CallPurpose::AssistantTool, main_generation);
        let tool_denied = services
            .assistant_set_contributions(
                &tool_call,
                vec![plugins::AssistantContribution::ReplaceAll],
                false,
            )
            .await
            .expect_err("tool purpose cannot set contributions");
        assert_eq!(tool_denied.code(), plugins::PluginErrorCode::PermissionDenied);
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn hook_lifecycle_follows_switches_and_re_enable_recovers_from_fault() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].short_name.as_deref(), Some("helper"));
        assert!(snapshot[0].hook_status.is_active());
        assert!(snapshot[0].unpacked_dir.is_some());
        let first_hook_generation = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(&plugin).expect("record");
            record.hook_handle.as_ref().expect("hook handle").generation()
        };

        handle
            .set_plugin_assistant_contribution(
                &plugin,
                plugins::AssistantContribution::Sections,
                false,
            )
            .await
            .expect("disable sections");
        handle
            .set_plugin_assistant_contribution(
                &plugin,
                plugins::AssistantContribution::BeforeTurn,
                false,
            )
            .await
            .expect("disable before turn");
        handle
            .set_plugin_assistant_contribution(
                &plugin,
                plugins::AssistantContribution::AfterAssistant,
                false,
            )
            .await
            .expect("disable after assistant");
        let view = handle.plugin_assistant_view(&plugin).expect("view");
        assert!(matches!(view.hook_status(), PluginAssistantHookStatus::Inactive));
        handle
            .set_plugin_assistant_contribution(
                &plugin,
                plugins::AssistantContribution::Sections,
                true,
            )
            .await
            .expect("enable sections");
        let view = handle.plugin_assistant_view(&plugin).expect("view");
        assert!(matches!(view.hook_status(), PluginAssistantHookStatus::Active));
        let second_hook_generation = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(&plugin).expect("record");
            record.hook_handle.as_ref().expect("hook handle").generation()
        };
        assert_ne!(first_hook_generation, second_hook_generation);

        let hook_handle = {
            let state = handle.0.plugins.state();
            state
                .plugins
                .get(&plugin)
                .and_then(|record| record.hook_handle.clone())
                .expect("hook")
        };
        let trap = app_error("plugins.trap");
        handle.0.plugins.mark_runtime_fault(&handle, &hook_handle, &trap);
        assert!(matches!(
            handle
                .plugin_assistant_view(&plugin)
                .expect("view")
                .hook_status(),
            PluginAssistantHookStatus::Active
        ));
        handle.0.plugins.apply_runtime_fault(&handle, &hook_handle, &trap);
        let view = handle.plugin_assistant_view(&plugin).expect("view");
        assert!(matches!(view.hook_status(), PluginAssistantHookStatus::Faulted { .. }));
        assert_eq!(
            view.hook_status().fault_reason().map(|error| error.code().as_str()),
            Some("plugins.trap")
        );
        let hook_error = handle
            .0
            .plugins
            .assistant_prompt_sections(
                &plugin,
                plugins::PromptRequest::new(
                    "session-1",
                    plugins::RunScope::Main,
                    plugins::RunSource::User,
                    "model-1",
                    0,
                    "en",
                    1_000,
                    1_000,
                ),
                CancellationToken::new(),
            )
            .await
            .expect_err("faulted hook");
        assert_eq!(hook_error.code(), plugins::PluginErrorCode::StaleHandle);
        let status = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(&plugin).expect("record");
            assert!(matches!(&record.status, PluginRuntimeStatus::Active));
            assert!(record.hook_handle.is_some());
            record.hook_status.clone()
        };
        assert!(matches!(status, PluginAssistantHookStatus::Faulted { .. }));
        handle
            .set_plugin_assistant_contribution(
                &plugin,
                plugins::AssistantContribution::Tools,
                false,
            )
            .await
            .expect("main tools still switch");
        let view = handle
            .re_enable_plugin_assistant_hooks(&plugin)
            .await
            .expect("re-enable");
        assert!(matches!(view.hook_status(), PluginAssistantHookStatus::Active));
        let third_hook_generation = {
            let state = handle.0.plugins.state();
            let record = state.plugins.get(&plugin).expect("record");
            record.hook_handle.as_ref().expect("hook handle").generation()
        };
        assert_ne!(second_hook_generation, third_hook_generation);
        let result = handle
            .0
            .plugins
            .assistant_prompt_sections(
                &plugin,
                plugins::PromptRequest::new(
                    "session-1",
                    plugins::RunScope::Main,
                    plugins::RunSource::User,
                    "model-1",
                    0,
                    "en",
                    1_000,
                    1_000,
                ),
                CancellationToken::new(),
            )
            .await;
        assert!(result.is_ok());

        let main_handle = {
            let state = handle.0.plugins.state();
            state
                .plugins
                .get(&plugin)
                .and_then(|record| record.handle.clone())
                .expect("main")
        };
        handle
            .0
            .plugins
            .apply_runtime_fault(&handle, &main_handle, &trap);
        let view = handle.plugin_assistant_view(&plugin).expect("view");
        assert!(matches!(view.hook_status(), PluginAssistantHookStatus::Inactive));
        let state = handle.0.plugins.state();
        let record = state.plugins.get(&plugin).expect("record");
        assert!(matches!(&record.status, PluginRuntimeStatus::Faulted { .. }));
        assert!(record.hook_handle.is_none());
        drop(state);
        assert!(matches!(
            hook_status_for_creation_error(&plugins::PluginError::new(
                plugins::PluginErrorCode::ResourceLimit
            )),
            PluginAssistantHookStatus::ResourceLimited
        ));
        assert!(matches!(
            hook_status_for_creation_error(&plugins::PluginError::new(
                plugins::PluginErrorCode::CapabilityUnavailable
            )),
            PluginAssistantHookStatus::Inactive
        ));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn extension_order_rejects_invalid_lists_and_marks_replace_all_conflicts() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let first_manifest = manifest(
            "example.order-a",
            "Order A",
            "1.0.0",
            "assistant_prompt = true\nassistant_prompt_replace = true\n",
            "short_name = \"alpha\"\n\n[contributions.assistant.sections]\nreplace_all = true\n",
        );
        let second_manifest = manifest(
            "example.order-b",
            "Order B",
            "1.0.0",
            "assistant_prompt = true\nassistant_prompt_replace = true\n",
            "short_name = \"beta\"\n\n[contributions.assistant.sections]\nreplace_all = true\n",
        );
        let first = harness
            .install_plugin_package(v1_4_package(&first_manifest, &[]))
            .await
            .expect("first");
        let second = harness
            .install_plugin_package(v1_4_package(&second_manifest, &[]))
            .await
            .expect("second");
        let first_id = first.plugin().clone();
        let second_id = second.plugin().clone();
        assert_eq!(
            handle.plugin_assistant_order().expect("order"),
            vec![first_id.clone(), second_id.clone()]
        );
        handle
            .set_plugin_assistant_contribution(
                &first_id,
                plugins::AssistantContribution::ReplaceAll,
                true,
            )
            .await
            .expect("enable first replace");
        handle
            .set_plugin_assistant_contribution(
                &second_id,
                plugins::AssistantContribution::ReplaceAll,
                true,
            )
            .await
            .expect("enable second replace");
        assert!(
            !handle
                .plugin_assistant_view(&first_id)
                .expect("first view")
                .replace_all_conflicts()
        );
        assert!(
            handle
                .plugin_assistant_view(&second_id)
                .expect("second view")
                .replace_all_conflicts()
        );
        let unknown = plugins::PluginId::parse("example.unknown").expect("id");
        assert!(
            handle
                .set_plugin_assistant_order(vec![first_id.clone(), unknown])
                .await
                .is_err()
        );
        assert!(
            handle
                .set_plugin_assistant_order(vec![first_id.clone()])
                .await
                .is_err()
        );
        assert!(
            handle
                .set_plugin_assistant_order(vec![first_id.clone(), first_id.clone()])
                .await
                .is_err()
        );
        let (_, mut events) = handle.subscribe();
        handle
            .set_plugin_assistant_order(vec![second_id.clone(), first_id.clone()])
            .await
            .expect("reorder");
        assert_eq!(
            handle.plugin_assistant_order().expect("order"),
            vec![second_id.clone(), first_id.clone()]
        );
        assert!(
            !handle
                .plugin_assistant_view(&second_id)
                .expect("second view")
                .replace_all_conflicts()
        );
        assert!(
            handle
                .plugin_assistant_view(&first_id)
                .expect("first view")
                .replace_all_conflicts()
        );
        wait_contribution_changed(&mut events, &first_id).await;
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn install_rejects_tool_prefix_and_short_name_collisions_but_allows_self_upgrade() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let first_manifest = manifest(
            "example.clash89358",
            "Clash One",
            "1.0.0",
            "assistant_tools = true\n",
            "short_name = \"clash-one\"\n\n[[contributions.assistant.tools]]\nname = \"lookup\"\ndescription_key = \"tools.lookup.description\"\nparameters_schema = \"tools/lookup.schema.json\"\naccess = \"read\"\n",
        );
        let second_manifest = manifest(
            "example.clash110920",
            "Clash Two",
            "1.0.0",
            "assistant_tools = true\n",
            "short_name = \"clash-two\"\n\n[[contributions.assistant.tools]]\nname = \"lookup\"\ndescription_key = \"tools.lookup.description\"\nparameters_schema = \"tools/lookup.schema.json\"\naccess = \"read\"\n",
        );
        let schema = INTERACTIVE_V1_4_TOOL_SCHEMA.as_bytes();
        let first = harness
            .install_plugin_package(v1_4_package(&first_manifest, &[("tools/lookup.schema.json", schema)]))
            .await
            .expect("first prefix plugin");
        assert_eq!(
            tool_model_name(first.plugin(), "lookup"),
            "plg_f4e288e0_lookup"
        );
        let prefix_error = harness
            .install_plugin_package(v1_4_package(&second_manifest, &[("tools/lookup.schema.json", schema)]))
            .await
            .expect_err("prefix collision");
        assert_eq!(prefix_error.code().as_str(), "plugins.invalid_package");
        assert!(
            prefix_error
                .external_message()
                .is_some_and(|message| message.as_str().contains("plg_f4e288e0_"))
        );

        let short_a = manifest(
            "example.short-a",
            "Short A",
            "1.0.0",
            "",
            "short_name = \"same\"\n",
        );
        let short_b = manifest(
            "example.short-b",
            "Short B",
            "1.0.0",
            "",
            "short_name = \"same\"\n",
        );
        harness
            .install_plugin_package(v1_4_package(&short_a, &[]))
            .await
            .expect("short a");
        let short_error = harness
            .install_plugin_package(v1_4_package(&short_b, &[]))
            .await
            .expect_err("short name collision");
        assert_eq!(short_error.code().as_str(), "plugins.invalid_package");
        assert!(
            short_error
                .external_message()
                .is_some_and(|message| message.as_str().contains("same"))
        );
        let incoming = harness.data_directory().join("collision-check.ofplugin");
        std::fs::write(&incoming, v1_4_package(&short_b, &[])).expect("write package");
        let localized = handle
            .inspect_plugin_package(incoming, "zh-CN".to_owned(), CancellationToken::new())
            .await
            .expect_err("localized collision");
        assert_eq!(localized.code().as_str(), "plugins.invalid_package");
        assert!(
            localized
                .external_message()
                .is_some_and(|message| message.as_str().contains("短名"))
        );

        let same_v1 = manifest(
            "example.self-upgrade",
            "Self Upgrade",
            "1.0.0",
            "",
            "short_name = \"self\"\n",
        );
        let same_v2 = manifest(
            "example.self-upgrade",
            "Self Upgrade",
            "2.0.0",
            "",
            "short_name = \"self\"\n",
        );
        harness
            .install_plugin_package(v1_4_package(&same_v1, &[]))
            .await
            .expect("v1 self");
        harness
            .install_plugin_package(v1_4_package(&same_v2, &[]))
            .await
            .expect("self upgrade does not clash");
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn unpacked_resources_switch_on_upgrade_and_are_removed_on_uninstall_and_delete() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let v1_manifest = manifest(
            "example.resource",
            "Resource Plugin",
            "1.0.0",
            "assistant_commands = true\n",
            "short_name = \"res\"\nskills = true\n\n[[contributions.assistant.commands]]\nname = \"mode\"\nlabel_key = \"commands.mode.label\"\ndescription_key = \"commands.mode.description\"\n",
        );
        let skill_v1: &[u8] = b"# Skill\nold\n";
        let installed_v1 = harness
            .install_plugin_package(v1_4_package(
                &v1_manifest,
                &[("skills/demo/SKILL.md", skill_v1)],
            ))
            .await
            .expect("install v1");
        let plugin = installed_v1.plugin().clone();
        let digest_v1 = installed_v1.digest().clone();
        let root_v1 = unpacked_digest_root(&handle, &plugin, &digest_v1);
        assert_eq!(
            std::fs::read(root_v1.join("skills/demo/SKILL.md")).expect("skill v1"),
            skill_v1
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&root_v1)
                    .expect("root metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o555
            );
            assert_eq!(
                std::fs::metadata(root_v1.join("skills/demo/SKILL.md"))
                    .expect("file metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o444
            );
        }
        handle
            .set_plugin_assistant_contribution(
                &plugin,
                plugins::AssistantContribution::Skills,
                false,
            )
            .await
            .expect("disable skills");
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert_eq!(snapshot[0].unpacked_dir.as_deref(), Some(root_v1.as_path()));
        assert!(!snapshot[0].switches.enabled(plugins::AssistantContribution::Skills));
        assert!(snapshot[0].switches.enabled(plugins::AssistantContribution::Commands));

        let v2_manifest = manifest(
            "example.resource",
            "Resource Plugin",
            "2.0.0",
            "",
            "short_name = \"res\"\nskills = true\nteams = true\n",
        );
        let skill_v2: &[u8] = b"# Skill\nnew\n";
        let team_v2: &[u8] = b"{\"name\":\"demo\"}\n";
        let installed_v2 = harness
            .install_plugin_package(v1_4_package(
                &v2_manifest,
                &[
                    ("skills/demo/SKILL.md", skill_v2),
                    ("teams/demo/team.json", team_v2),
                ],
            ))
            .await
            .expect("upgrade v2");
        let digest_v2 = installed_v2.digest().clone();
        let root_v2 = unpacked_digest_root(&handle, &plugin, &digest_v2);
        assert!(!root_v1.exists());
        assert_eq!(
            std::fs::read(root_v2.join("skills/demo/SKILL.md")).expect("skill v2"),
            skill_v2
        );
        assert_eq!(
            std::fs::read(root_v2.join("teams/demo/team.json")).expect("team v2"),
            team_v2
        );
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert_eq!(snapshot[0].unpacked_dir.as_deref(), Some(root_v2.as_path()));
        assert!(!snapshot[0].switches.enabled(plugins::AssistantContribution::Skills));
        assert!(snapshot[0].switches.enabled(plugins::AssistantContribution::Teams));
        assert!(snapshot[0].contributions.commands().is_empty());
        assert_eq!(
            handle.plugin_assistant_order().expect("order"),
            vec![plugin.clone()]
        );

        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .uninstall_plugin(PluginUninstallRequest::new(plugin.clone(), generation))
            .await
            .expect("uninstall");
        let plugin_root = unpacked_plugin_root(&handle, &plugin);
        assert!(!plugin_root.exists());
        let leftover = plugin_root.join("leftover");
        std::fs::create_dir_all(&leftover).expect("leftover directory");
        std::fs::write(leftover.join("file.bin"), b"leftover").expect("leftover file");
        let target = handle
            .plugin_deletion_target(&plugin)
            .await
            .expect("deletion target");
        handle
            .delete_plugin_data(target.confirmed_by_user())
            .await
            .expect("delete data");
        assert!(!plugin_root.exists());
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn model_tool_schema_unpacks_read_only_and_busy_main_calls_fail_fast() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_minimal());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let digest = installed.digest().clone();
        let root = unpacked_digest_root(&handle, &plugin, &digest);
        assert_eq!(
            std::fs::read(root.join("tools/lookup.schema.json")).expect("schema"),
            INTERACTIVE_V1_4_TOOL_SCHEMA.as_bytes()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&root)
                    .expect("root metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o555
            );
            assert_eq!(
                std::fs::metadata(root.join("tools/lookup.schema.json"))
                    .expect("schema metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o444
            );
        }
        let snapshot = handle.0.plugins.assistant_plugin_snapshot();
        assert_eq!(snapshot[0].unpacked_dir.as_deref(), Some(root.as_path()));

        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("shot").expect("symbol");
        handle
            .test_reserve_running_action(&plugin, installed.generation(), &canvas, &symbol)
            .expect("reserve action");
        let busy_tool = handle
            .0
            .plugins
            .assistant_invoke_tool(&plugin, "lookup", "{}", CancellationToken::new())
            .await
            .expect_err("busy tool");
        assert_eq!(busy_tool.code(), plugins::PluginErrorCode::PluginBusy);
        let busy_command = handle
            .0
            .plugins
            .assistant_run_command(&plugin, "mode", "", "session-1", CancellationToken::new())
            .await
            .expect_err("busy command");
        assert_eq!(busy_command.code(), plugins::PluginErrorCode::PluginBusy);
        handle
            .test_release_running_action(&plugin, &canvas, &symbol)
            .expect("release action");
        let output = handle
            .0
            .plugins
            .assistant_invoke_tool(&plugin, "lookup", "{}", CancellationToken::new())
            .await
            .expect("tool call");
        assert_eq!(output.text(), "tool result");
        let command = handle
            .0
            .plugins
            .assistant_run_command(&plugin, "mode", "", "session-1", CancellationToken::new())
            .await
            .expect("command call");
        assert_eq!(command, plugins::CommandResult::Toast("done".to_owned()));
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn revoking_grants_turns_off_dependent_switches() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let package = interactive_v1_4_package(&interactive_v1_4_host_assistant_probe());
        let installed = harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .revoke_plugin_grants(PluginRevokeRequest::new(plugin.clone(), generation))
            .await
            .expect("revoke");
        let view = handle.plugin_assistant_view(&plugin).expect("view");
        for state in view.contributions() {
            assert!(!state.authorized());
            assert!(!state.enabled());
        }
        assert!(matches!(view.hook_status(), PluginAssistantHookStatus::Inactive));
        let registry_assistant = {
            let state = handle.0.plugins.state();
            state
                .plugins
                .get(&plugin)
                .and_then(|record| record.assistant.clone())
                .expect("assistant")
        };
        assert!(!registry_assistant.sections);
        assert!(!registry_assistant.replace_all);
        assert!(!registry_assistant.tools);
        assert!(!registry_assistant.commands);
        assert!(!registry_assistant.before_turn);
        assert!(!registry_assistant.after_assistant);
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn plugin_teams_are_listed_loaded_read_only_and_follow_switches() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let manifest_toml = manifest(
            "example.teams",
            "Teams Plugin",
            "1.0.0",
            "",
            "teams = true\n",
        );
        let team_json: &[u8] = br#"{
            "name": "plugin-team",
            "displayName": "Plugin Team",
            "description": "Plugin team description",
            "version": "1.0.0",
            "entry": "lead",
            "members": {
                "lead": {
                    "description": "Leads",
                    "instructions": "members/lead.md",
                    "knowledge": ["notes.md"],
                    "skills": ["helper"]
                }
            }
        }"#;
        let shared_plugin_json: &[u8] = br#"{
            "name": "shared-team",
            "displayName": "Plugin Shared",
            "description": "Plugin copy",
            "version": "1.0.0",
            "entry": "lead",
            "members": {
                "lead": {
                    "description": "Leads",
                    "instructions": "members/lead.md"
                }
            }
        }"#;
        let lead_instructions: &[u8] = b"Lead instructions\n";
        let team_notes: &[u8] = b"Team notes\n";
        let helper_skill: &[u8] = b"Helper skill\n";
        let shared_plugin_lead: &[u8] = b"Plugin shared instructions\n";
        let installed = harness
            .install_plugin_package(v1_4_package(
                &manifest_toml,
                &[
                    ("teams/plugin-team/team.json", team_json),
                    ("teams/plugin-team/members/lead.md", lead_instructions),
                    ("teams/plugin-team/knowledge/notes.md", team_notes),
                    (
                        "teams/plugin-team/skills/helper/SKILL.md",
                        helper_skill,
                    ),
                    ("teams/shared-team/team.json", shared_plugin_json),
                    ("teams/shared-team/members/lead.md", shared_plugin_lead),
                ],
            ))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();

        let project_directory = tempfile::tempdir().expect("project dir");
        let project_team = project_directory.path().join("shared-team");
        std::fs::create_dir_all(project_team.join("members")).expect("project team dir");
        std::fs::write(
            project_team.join("team.json"),
            br#"{
                "name": "shared-team",
                "displayName": "Project Shared",
                "description": "Project copy",
                "version": "1.0.0",
                "entry": "lead",
                "members": {
                    "lead": {
                        "description": "Leads",
                        "instructions": "members/lead.md"
                    }
                }
            }"#,
        )
        .expect("project team manifest");
        std::fs::write(project_team.join("members/lead.md"), "Project instructions")
            .expect("project team member");
        let workspace_id = WorkspaceId::new();
        let root = WorkspaceRoot::open(project_directory.path())
            .await
            .expect("workspace root");
        let roots = assistant_team_roots(&handle);
        assert_eq!(roots.len(), 1);
        let catalog =
            crate::adapters::team_catalog::WorkspaceTeamCatalog::new(root, workspace_id.clone())
                .with_plugin_teams(roots);
        let summaries = catalog
            .list(workspace_id.clone(), CancellationToken::new())
            .await
            .expect("list teams");
        assert_eq!(summaries.len(), 2);
        let plugin_team = summaries
            .iter()
            .find(|summary| summary.name == "plugin-team")
            .expect("plugin team");
        assert_eq!(plugin_team.display_name, "Plugin Team");
        assert_eq!(plugin_team.description, "Plugin team description");
        assert_eq!(
            plugin_team.source,
            ResourceSource::Plugin {
                id: plugin.as_str().to_owned(),
                name: "Teams Plugin".to_owned(),
                version: "1.0.0".to_owned(),
                package_digest: installed.digest().to_hex(),
                sha256: crate::adapters::attachment_store::sha256_hex(team_json),
            }
        );
        let shared_team = summaries
            .iter()
            .find(|summary| summary.name == "shared-team")
            .expect("shared team");
        assert_eq!(shared_team.source, ResourceSource::Project);
        assert_eq!(shared_team.display_name, "Project Shared");

        let definition = catalog
            .load(
                workspace_id.clone(),
                "plugin-team".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect("load plugin team");
        let lead = definition.members.get("lead").expect("lead member");
        assert_eq!(lead.instructions_content, "Lead instructions");
        assert_eq!(
            definition.resources.get("knowledge/notes.md"),
            Some(&vec!["Team notes".to_owned()])
        );
        assert!(definition.resources.contains_key("skills/helper/SKILL.md"));
        let read_only = catalog
            .write_resource(
                workspace_id.clone(),
                "plugin-team".to_owned(),
                "knowledge/notes.md".to_owned(),
                "changed".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect_err("plugin team is read-only");
        assert_eq!(read_only.code(), "agent.invalid_command");
        assert!(read_only.to_string().contains("plugins.read_only"));

        handle
            .set_plugin_assistant_contribution(
                &plugin,
                AssistantContribution::Teams,
                false,
            )
            .await
            .expect("disable teams");
        assert!(assistant_team_roots(&handle).is_empty());
        let catalog =
            crate::adapters::team_catalog::WorkspaceTeamCatalog::new(
                WorkspaceRoot::open(project_directory.path())
                    .await
                    .expect("workspace root"),
                workspace_id.clone(),
            )
            .with_plugin_teams(assistant_team_roots(&handle));
        let summaries = catalog
            .list(workspace_id.clone(), CancellationToken::new())
            .await
            .expect("list teams after disable");
        assert!(
            !summaries
                .iter()
                .any(|summary| summary.name == "plugin-team")
        );
        let hidden = catalog
            .load(
                workspace_id.clone(),
                "plugin-team".to_owned(),
                CancellationToken::new(),
            )
            .await
            .expect_err("plugin team hidden");
        assert_eq!(hidden.code(), "agent.invalid_command");
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn disabling_plugin_hides_tools_commands_skills_and_teams() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let manifest_toml = manifest(
            "example.all",
            "All Plugin",
            "1.0.0",
            "assistant_tools = true\nassistant_commands = true\n",
            "short_name = \"all\"\nskills = true\nteams = true\n\n[[contributions.assistant.tools]]\nname = \"lookup\"\ndescription_key = \"tools.lookup.description\"\nparameters_schema = \"tools/lookup.schema.json\"\naccess = \"read\"\nscopes = [\"main\"]\n\n[[contributions.assistant.commands]]\nname = \"mode\"\nlabel_key = \"commands.mode.label\"\ndescription_key = \"commands.mode.description\"\n",
        );
        let skill_file: &[u8] =
            b"---\nname: plugin-only\ndescription: Plugin skill.\n---\n\n# Plugin skill\n";
        let team_json: &[u8] = br#"{
            "name": "plugin-team",
            "displayName": "Plugin Team",
            "description": "Plugin team description",
            "version": "1.0.0",
            "entry": "lead",
            "members": {
                "lead": {
                    "description": "Leads",
                    "instructions": "members/lead.md"
                }
            }
        }"#;
        let team_member: &[u8] = b"Lead instructions\n";
        let installed = harness
            .install_plugin_package(v1_4_package(
                &manifest_toml,
                &[
                    (
                        "tools/lookup.schema.json",
                        INTERACTIVE_V1_4_TOOL_SCHEMA.as_bytes(),
                    ),
                    ("skills/plugin-only/SKILL.md", skill_file),
                    ("teams/plugin-team/team.json", team_json),
                    ("teams/plugin-team/members/lead.md", team_member),
                ],
            ))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let tool_provider =
            crate::adapters::plugin_tool_provider::PluginToolProvider::new(
                Arc::downgrade(&handle.0),
            );
        let main_tools = tool_provider
            .tools(
                ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect("tools");
        assert_eq!(main_tools.len(), 1);
        assert_eq!(handle.assistant_commands().len(), 1);
        let catalog =
            crate::adapters::skill_catalog::AppSkillCatalog::new(Arc::downgrade(&handle.0));
        let resources = catalog
            .load(WorkspaceId::new(), CancellationToken::new())
            .await
            .expect("skills");
        assert!(
            resources
                .skills
                .iter()
                .any(|skill| skill.name == "plugin-only")
        );
        assert_eq!(assistant_team_roots(&handle).len(), 1);

        let generation = handle.plugin_inventory().expect("inventory").generation();
        handle
            .set_plugin_enabled(PluginEnableRequest::new(plugin, generation, false))
            .await
            .expect("disable plugin");
        let main_tools = tool_provider
            .tools(
                ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect("tools after disable");
        assert!(main_tools.is_empty());
        assert!(handle.assistant_commands().is_empty());
        let resources = catalog
            .load(WorkspaceId::new(), CancellationToken::new())
            .await
            .expect("skills after disable");
        assert!(
            !resources
                .skills
                .iter()
                .any(|skill| skill.name == "plugin-only")
        );
        assert!(assistant_team_roots(&handle).is_empty());
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn max_system_prompt_chars_setting_validates_range_and_updates_handle() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        assert_eq!(
            handle.max_system_prompt_chars(),
            DEFAULT_MAX_SYSTEM_PROMPT_CHARS
        );
        assert!(
            handle
                .default_sensitive_workspace_patterns()
                .contains(&".env")
        );
        assert_eq!(
            handle
                .set_max_system_prompt_chars(MIN_MAX_SYSTEM_PROMPT_CHARS)
                .await
                .expect("minimum"),
            MIN_MAX_SYSTEM_PROMPT_CHARS
        );
        assert_eq!(
            handle.max_system_prompt_chars(),
            MIN_MAX_SYSTEM_PROMPT_CHARS
        );
        assert_eq!(
            handle
                .set_max_system_prompt_chars(MAX_MAX_SYSTEM_PROMPT_CHARS)
                .await
                .expect("maximum"),
            MAX_MAX_SYSTEM_PROMPT_CHARS
        );
        for invalid in [
            0,
            MIN_MAX_SYSTEM_PROMPT_CHARS - 1,
            MAX_MAX_SYSTEM_PROMPT_CHARS + 1,
            usize::MAX,
        ] {
            let error = handle
                .set_max_system_prompt_chars(invalid)
                .await
                .expect_err("out of range");
            assert_eq!(error.code().as_str(), "plugins.invalid_input");
        }
        assert_eq!(
            handle.max_system_prompt_chars(),
            MAX_MAX_SYSTEM_PROMPT_CHARS
        );
        harness.shutdown().await.expect("shutdown");
    }
}
