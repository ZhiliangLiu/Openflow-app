use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::adapters::plugin_host::plugin_segment;
use crate::plugins_runtime::{
    ActivationBinding, BINDING_PUBLISHED, PluginCoordinator, plugin_error_to_app_error,
};
use crate::*;

const ALL_CONTRIBUTIONS: [plugins::AssistantContribution; 8] = [
    plugins::AssistantContribution::Skills,
    plugins::AssistantContribution::Teams,
    plugins::AssistantContribution::Sections,
    plugins::AssistantContribution::ReplaceAll,
    plugins::AssistantContribution::Tools,
    plugins::AssistantContribution::Commands,
    plugins::AssistantContribution::BeforeTurn,
    plugins::AssistantContribution::AfterAssistant,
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
    }

    pub(crate) fn revoke_permissions(&mut self) {
        self.sections = false;
        self.replace_all = false;
        self.tools = false;
        self.commands = false;
        self.before_turn = false;
        self.after_assistant = false;
    }
}

pub(crate) fn is_assistant_manifest(manifest: &plugins::PluginManifest) -> bool {
    manifest.world() == plugins::PluginWorld::Interactive
        && manifest.wit_version() == &semver::Version::new(1, 4, 0)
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
        }
    }

    /// Returns whether at least one hook-instance contribution is enabled.
    pub(crate) fn hook_required(&self) -> bool {
        self.sections || self.replace_all || self.before_turn || self.after_assistant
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
}

pub(crate) struct PendingAssistantConfirmation {
    pub(crate) plugin: plugins::PluginId,
    pub(crate) sender: oneshot::Sender<bool>,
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
}

impl PluginCoordinator {
    /// Monotonic counter bumped on any assistant-visible state change.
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

    fn assistant_instance(
        &self,
        plugin: &plugins::PluginId,
        instance: AssistantInstance,
    ) -> Result<(plugins::PluginHandle, Arc<ActivationBinding>), plugins::PluginError> {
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
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Hook)?;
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
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Hook)?;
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
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Hook)?;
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

    /// Calls `guest-assistant.invoke-tool` on the main instance.
    /// Fails fast with `plugins.plugin_busy` while the plugin runs a node action.
    pub(crate) async fn assistant_invoke_tool(
        &self,
        plugin: &plugins::PluginId,
        name: &str,
        arguments_json: &str,
        cancel: CancellationToken,
    ) -> Result<plugins::ToolOutput, plugins::PluginError> {
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Main)?;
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
        let (handle, binding) = self.assistant_instance(plugin, AssistantInstance::Main)?;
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
            }
        }
        self.assistant_states_for_kinds(handle, &plugin, &kinds)
    }

    fn remove_pending_contribution_confirmation(&self, request_id: &str) {
        self.pending_assistant_confirmations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(request_id);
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

    pub(crate) fn assistant_hook_status_for_creation_error(
        error: &plugins::PluginError,
    ) -> PluginAssistantHookStatus {
        hook_status_for_creation_error(error)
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
        let (changed, release_generation) = {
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
            let changed = record.hook_handle.is_some()
                || hook_generation.is_some()
                || !matches!(&record.hook_status, PluginAssistantHookStatus::Inactive);
            record.hook_handle = None;
            if let Some(binding) = record.binding.as_ref() {
                *binding
                    .hook_generation
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = None;
            }
            record.hook_status = PluginAssistantHookStatus::Inactive;
            let release = if record.handle.is_some() {
                main_generation
            } else {
                hook_handle_generation.or(hook_generation)
            };
            (changed, release)
        };
        if changed {
            self.bump_assistant_revision();
            emit_plugin_assistant_changed(handle, plugin.clone());
        }
        if let Some(release_generation) = release_generation {
            self.release_created_hook(plugin, release_generation).await;
        }
        self.reconcile_assistant_hook_locked(handle, plugin).await;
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
        Ok(PluginAssistantView::new(
            plugin.clone(),
            states,
            record.hook_status.clone(),
            replace_all_conflicts,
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
        }
        Ok(())
    }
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

fn protect_readonly_tree(path: &Path) -> std::io::Result<()> {
    let entries = fs::read_dir(path)?;
    for entry in entries {
        let entry = entry?;
        let entry_path = entry.path();
        let metadata = fs::symlink_metadata(&entry_path)?;
        if metadata.is_dir() {
            protect_readonly_tree(&entry_path)?;
            #[cfg(unix)]
            fs::set_permissions(&entry_path, fs::Permissions::from_mode(0o555))?;
        } else {
            #[cfg(unix)]
            fs::set_permissions(&entry_path, fs::Permissions::from_mode(0o444))?;
        }
    }
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o555))?;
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
    protect_readonly_tree(temp).map_err(unpack_io_error)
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
        Ok(()) => Ok(Some(target)),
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
}

#[cfg(all(test, feature = "test-support"))]
pub(crate) mod app_tests {
    use std::time::{Duration, Instant};

    use agent::{TeamCatalog, ToolProvider, ToolRequest, WorkspaceId};
    use workspace::WorkspaceRoot;

    use super::*;
    use crate::*;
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
            PluginCoordinator::assistant_hook_status_for_creation_error(
                &plugins::PluginError::new(plugins::PluginErrorCode::ResourceLimit)
            ),
            PluginAssistantHookStatus::ResourceLimited
        ));
        assert!(matches!(
            PluginCoordinator::assistant_hook_status_for_creation_error(
                &plugins::PluginError::new(plugins::PluginErrorCode::CapabilityUnavailable)
            ),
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
}
