use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use std::time::Duration;

use agent::extensions::{
    mention_markers_preserved, AgentExtensions, AnchorPositionV15, AssistantReply, BlockAnchorV15,
    ContributedContext, ContextBlockV15, ContextPositionV15, DeliveryKind, FailurePolicyV15,
    HostPromptBlockV15, InsertPositionV15, InsertRoleV15, MessageAppendV15, MessageOriginV15,
    MessageTextEditV15, ModelParameterDescriptorV15, ModelParameterKindV15, ModelParameterValueV15,
    ModelRequestV15, ParameterValueV15, PluginPrompt, PluginPromptLayoutBatch,
    PluginPromptLayoutContribution, PluginRequestHookMeta, PluginRewrite, PluginStreamHookMeta,
    PluginToolResultHookMeta, PromptBlockInfoV15, PromptBudgetV15, PromptDrop, PromptDropReason,
    PromptDropReasonV15, PromptDropV15, PromptLayoutRequestV15, PromptPart, PromptSectionRequest,
    PromptSectionV15, RebuildReasonV15, ReplyOutcome, ReplacePart, RequestEditV15,
    RequestExtensionV15, RequestInsertV15, RequestMessageInfoV15, RequestMessageV15,
    RequestOverlayV15, RequestRoleV15, RequestToolInfoV15, RequestToolSetV15, RequestTriggerV15,
    RetryDirectiveV15, RetryErrorFallbackV15, SectionPlacementV15, StreamChannelV15,
    StreamDecisionV15, StreamEventV15, StreamPartV15, ToolResultDecisionV15, ToolResultInputV15,
    TurnInput, TurnOutcome,
};
use agent::{AgentError, RunSource, ToolScope};
use futures::future::BoxFuture;
use plugins::{PluginError, PluginId};
use serde_json::Value;
use tokio::sync::broadcast;
use types::{CancellationToken, RunId};

use crate::plugin_assistant::AssistantPluginSnapshot;
use crate::plugins_runtime::PluginCoordinator;
use crate::{AppEvent, AppHandle, Shared, StateMutex};

const MAX_SYSTEM_PROMPT_CHARS: usize = 50_000;
const MAX_PLUGIN_SECTIONS_CHARS: usize = 32_000;
const MAX_REPLACE_CHARS: usize = 40_000;
const SECTION_RESERVE_CHARS: usize = 1_000;
const BEFORE_TURN_TOTAL_BUDGET: Duration = Duration::from_secs(20);
const PROMPT_LAYOUT_STAGE_BUDGET: Duration = Duration::from_millis(2_000);
const PROMPT_CACHE_MAX_ENTRIES: usize = 256;
const PROMPT_CACHE_MAX_SESSIONS: usize = 64;

trait ExtensionRuntime: Send + Sync {
    fn prompt_sections<'a>(
        &'a self,
        plugin: &'a PluginId,
        request: plugins::PromptRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<plugins::PromptSection>, PluginError>>;

    fn before_turn<'a>(
        &'a self,
        plugin: &'a PluginId,
        input: plugins::TurnInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::TurnDecision, PluginError>>;

    fn after_assistant<'a>(
        &'a self,
        plugin: &'a PluginId,
        reply: plugins::AssistantReply,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::ReplyDecision, PluginError>>;

    fn assistant_prompt_layout<'a>(
        &'a self,
        plugin: &'a PluginId,
        request: plugins::PromptRequestV15,
        timeout: Duration,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::PromptLayoutResult, PluginError>>;

    fn assistant_before_model_request<'a>(
        &'a self,
        plugin: &'a PluginId,
        request: plugins::ModelRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::RequestExtension, PluginError>>;

    fn assistant_stream_gate<'a>(
        &'a self,
        plugin: &'a PluginId,
        event: plugins::StreamEvent,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::StreamDecision, PluginError>>;

    fn assistant_after_tool_result<'a>(
        &'a self,
        plugin: &'a PluginId,
        value: plugins::ToolResultInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::ToolResultDecision, PluginError>>;
}

impl ExtensionRuntime for PluginCoordinator {
    fn prompt_sections<'a>(
        &'a self,
        plugin: &'a PluginId,
        request: plugins::PromptRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<Vec<plugins::PromptSection>, PluginError>> {
        Box::pin(async move {
            self.assistant_prompt_sections(plugin, request, cancel)
                .await
        })
    }

    fn before_turn<'a>(
        &'a self,
        plugin: &'a PluginId,
        input: plugins::TurnInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::TurnDecision, PluginError>> {
        Box::pin(async move { self.assistant_before_turn(plugin, input, cancel).await })
    }

    fn after_assistant<'a>(
        &'a self,
        plugin: &'a PluginId,
        reply: plugins::AssistantReply,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::ReplyDecision, PluginError>> {
        Box::pin(async move {
            self.assistant_after_assistant(plugin, reply, cancel)
                .await
        })
    }

    fn assistant_prompt_layout<'a>(
        &'a self,
        plugin: &'a PluginId,
        request: plugins::PromptRequestV15,
        timeout: Duration,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::PromptLayoutResult, PluginError>> {
        Box::pin(async move {
            let call_cancel = cancel.child_token();
            match tokio::time::timeout(
                timeout,
                self.assistant_prompt_layout(plugin, request, call_cancel.clone()),
            )
            .await
            {
                Ok(result) => result,
                Err(_) => {
                    call_cancel.cancel();
                    Err(PluginError::new(plugins::PluginErrorCode::Timeout))
                }
            }
        })
    }

    fn assistant_before_model_request<'a>(
        &'a self,
        plugin: &'a PluginId,
        request: plugins::ModelRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::RequestExtension, PluginError>> {
        Box::pin(async move {
            self.assistant_before_model_request(plugin, request, cancel)
                .await
        })
    }

    fn assistant_stream_gate<'a>(
        &'a self,
        plugin: &'a PluginId,
        event: plugins::StreamEvent,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::StreamDecision, PluginError>> {
        Box::pin(async move { self.assistant_stream_gate(plugin, event, cancel).await })
    }

    fn assistant_after_tool_result<'a>(
        &'a self,
        plugin: &'a PluginId,
        value: plugins::ToolResultInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<plugins::ToolResultDecision, PluginError>> {
        Box::pin(async move {
            self.assistant_after_tool_result(plugin, value, cancel)
                .await
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PromptCacheKey {
    plugin_id: String,
    plugin_version: String,
    package_digest: String,
    session_id: String,
    scope: plugins::RunScope,
    source: plugins::RunSource,
    model_id: String,
    locale: String,
    sections_revision: u64,
    switches_revision: u64,
}

struct CachedPromptSections {
    sections: Vec<plugins::PromptSection>,
    dynamic: bool,
    run_id: Option<RunId>,
    last_used: u64,
}

#[derive(Default)]
struct PromptCache {
    entries: HashMap<PromptCacheKey, CachedPromptSections>,
    sessions: HashMap<String, u64>,
    inflight: HashMap<PromptCacheKey, Weak<tokio::sync::Mutex<()>>>,
    clock: u64,
}

impl PromptCache {
    fn clear(&mut self) {
        self.entries.clear();
        self.sessions.clear();
    }

    fn lock_for(&mut self, key: &PromptCacheKey) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        self.inflight.retain(|_, weak| weak.strong_count() > 0);
        if let Some(existing) = self.inflight.get(key).and_then(|weak| weak.upgrade()) {
            return existing;
        }
        let lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
        self.inflight.insert(key.clone(), std::sync::Arc::downgrade(&lock));
        lock
    }

    fn invalidate_plugin(&mut self, plugin_id: &str) {
        self.entries.retain(|key, _| key.plugin_id != plugin_id);
        self.retain_live_sessions();
    }

    fn prune(&mut self, snapshots: &[AssistantPluginSnapshot]) {
        let allowed: Vec<(&str, &str, &str)> = snapshots
            .iter()
            .filter(|snapshot| {
                snapshot.hook_status.is_active()
                    && (snapshot
                        .switches
                        .enabled(plugins::AssistantContribution::Sections)
                        || snapshot
                            .switches
                            .enabled(plugins::AssistantContribution::ReplaceAll))
            })
            .map(|snapshot| {
                (
                    snapshot.plugin.id.as_str(),
                    snapshot.plugin.version.as_str(),
                    snapshot.plugin.package_digest.as_str(),
                )
            })
            .collect();
        self.entries.retain(|key, _| {
            allowed.iter().any(|(id, version, digest)| {
                *id == key.plugin_id
                    && *version == key.plugin_version
                    && *digest == key.package_digest
            })
        });
        self.retain_live_sessions();
    }

    fn retain_live_sessions(&mut self) {
        let live: HashSet<String> = self
            .entries
            .keys()
            .map(|key| key.session_id.clone())
            .collect();
        self.sessions.retain(|session, _| live.contains(session));
    }

    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.wrapping_add(1);
        self.clock
    }

    fn get(&mut self, key: &PromptCacheKey, run_id: &RunId) -> Option<Vec<plugins::PromptSection>> {
        let tick = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        if entry.dynamic && entry.run_id.as_ref() != Some(run_id) {
            return None;
        }
        entry.last_used = tick;
        let sections = entry.sections.clone();
        self.sessions.insert(key.session_id.clone(), tick);
        Some(sections)
    }

    fn insert(
        &mut self,
        key: PromptCacheKey,
        sections: Vec<plugins::PromptSection>,
        dynamic: bool,
        run_id: Option<RunId>,
    ) {
        let tick = self.next_tick();
        let session_id = key.session_id.clone();
        let inserted_key = key.clone();
        self.sessions.insert(session_id.clone(), tick);
        self.entries.insert(
            key,
            CachedPromptSections {
                sections,
                dynamic,
                run_id,
                last_used: tick,
            },
        );
        while self.entries.len() > PROMPT_CACHE_MAX_ENTRIES
            || self.sessions.len() > PROMPT_CACHE_MAX_SESSIONS
        {
            let victim_session = if self.sessions.len() > PROMPT_CACHE_MAX_SESSIONS {
                self.sessions
                    .iter()
                    .filter(|(session, _)| session.as_str() != session_id.as_str())
                    .min_by_key(|(_, used)| **used)
                    .map(|(session, _)| session.clone())
            } else {
                None
            };
            if let Some(victim) = victim_session {
                self.entries.retain(|key, _| key.session_id != victim);
                self.sessions.remove(&victim);
                continue;
            }
            if self.entries.len() > PROMPT_CACHE_MAX_ENTRIES {
                let victim = self
                    .entries
                    .iter()
                    .filter_map(|(key, entry)| {
                        (key != &inserted_key).then_some((entry.last_used, key.clone()))
                    })
                    .min_by_key(|(used, _)| *used)
                    .map(|(_, key)| key);
                if let Some(victim) = victim {
                    self.entries.remove(&victim);
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        self.retain_live_sessions();
    }
}

pub(crate) struct PluginAgentExtensions {
    handle: Weak<Shared>,
    cache: StateMutex<PromptCache>,
    events: StateMutex<Option<broadcast::Receiver<(u64, AppEvent)>>>,
}

impl PluginAgentExtensions {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self {
            handle,
            cache: StateMutex::new(PromptCache::default()),
            events: StateMutex::new(None),
        }
    }

    fn sync_prompt_cache(&self, handle: &AppHandle, snapshots: &[AssistantPluginSnapshot]) {
        let mut invalidated = Vec::new();
        let mut clear = false;
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if events.is_none() {
            let state = handle.state();
            if let Some(sender) = state.events.as_ref() {
                *events = Some(sender.subscribe());
            }
        }
        let mut closed = false;
        if let Some(receiver) = events.as_mut() {
            loop {
                match receiver.try_recv() {
                    Ok((_, AppEvent::PluginAssistantChanged { plugin })) => {
                        invalidated.push(plugin.as_str().to_owned());
                    }
                    Ok((_, _)) => {}
                    Err(broadcast::error::TryRecvError::Empty) => break,
                    Err(broadcast::error::TryRecvError::Lagged(_)) => {
                        clear = true;
                    }
                    Err(broadcast::error::TryRecvError::Closed) => {
                        closed = true;
                        clear = true;
                        break;
                    }
                }
            }
        }
        if closed {
            *events = None;
        }
        drop(events);
        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if clear {
            cache.clear();
        }
        for plugin in invalidated {
            cache.invalidate_plugin(&plugin);
        }
        cache.prune(snapshots);
    }
}

impl AgentExtensions for PluginAgentExtensions {
    fn prompt_sections<'a>(
        &'a self,
        request: PromptSectionRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<PluginPrompt, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(shared) = self.handle.upgrade() else {
                return Err(AgentError::Cancelled);
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            self.sync_prompt_cache(&handle, &snapshots);
            let locale = app_locale(&handle);
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            prompt_sections_with_runtime(
                &request,
                &snapshots,
                runtime,
                &self.cache,
                &locale,
                &cancel,
            )
            .await
        })
    }

    fn before_turn<'a>(
        &'a self,
        input: TurnInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<TurnOutcome, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(shared) = self.handle.upgrade() else {
                return Err(AgentError::Cancelled);
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let locale = app_locale(&handle);
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            before_turn_with_runtime(
                &input,
                &snapshots,
                runtime,
                &locale,
                &cancel,
                BEFORE_TURN_TOTAL_BUDGET,
            )
            .await
        })
    }

    fn after_assistant<'a>(
        &'a self,
        reply: AssistantReply,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<ContributedContext>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Vec::new();
            }
            let Some(shared) = self.handle.upgrade() else {
                return Vec::new();
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let locale = app_locale(&handle);
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            after_assistant_with_runtime(&reply, &snapshots, runtime, &locale, &cancel).await
        })
    }

    fn has_v1_5_assistant_contributions(&self, scope: ToolScope) -> bool {
        let Some(scope) = plugin_scope(scope) else {
            return false;
        };
        let Some(shared) = self.handle.upgrade() else {
            return false;
        };
        let handle = AppHandle(shared);
        let snapshots = handle.0.plugins.assistant_plugin_snapshot();
        has_v1_5_contributions(&snapshots, scope)
    }

    fn prompt_layout_v1_5<'a>(
        &'a self,
        request: PromptLayoutRequestV15,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<PluginPromptLayoutBatch, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(shared) = self.handle.upgrade() else {
                return Err(AgentError::Cancelled);
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let locale = app_locale(&handle);
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            prompt_layout_v1_5_with_runtime(
                &request,
                &snapshots,
                runtime,
                &locale,
                &cancel,
                PROMPT_LAYOUT_STAGE_BUDGET,
            )
            .await
        })
    }

    fn v1_5_request_plugins(&self, scope: ToolScope) -> Vec<PluginRequestHookMeta> {
        let Some(scope) = plugin_scope(scope) else {
            return Vec::new();
        };
        let Some(shared) = self.handle.upgrade() else {
            return Vec::new();
        };
        let handle = AppHandle(shared);
        let snapshots = handle.0.plugins.assistant_plugin_snapshot();
        v1_5_request_plugin_metas(&snapshots, scope)
    }

    fn invoke_before_model_request<'a>(
        &'a self,
        plugin_id: &'a str,
        request: ModelRequestV15,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<RequestExtensionV15, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(shared) = self.handle.upgrade() else {
                return Err(AgentError::Cancelled);
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let locale = app_locale(&handle);
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            invoke_before_model_request_with_runtime(
                plugin_id,
                request,
                &snapshots,
                runtime,
                &locale,
                &cancel,
            )
            .await
        })
    }

    fn v1_5_stream_plugins(&self, scope: ToolScope) -> Vec<PluginStreamHookMeta> {
        let Some(scope) = plugin_scope(scope) else {
            return Vec::new();
        };
        let Some(shared) = self.handle.upgrade() else {
            return Vec::new();
        };
        let handle = AppHandle(shared);
        let snapshots = handle.0.plugins.assistant_plugin_snapshot();
        v1_5_stream_plugin_metas(&snapshots, scope)
    }

    fn invoke_stream_gate<'a>(
        &'a self,
        plugin_id: &'a str,
        event: StreamEventV15,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<StreamDecisionV15, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(shared) = self.handle.upgrade() else {
                return Err(AgentError::Cancelled);
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            invoke_stream_gate_with_runtime(plugin_id, event, &snapshots, runtime, &cancel).await
        })
    }

    fn v1_5_tool_result_plugins(&self, scope: ToolScope) -> Vec<PluginToolResultHookMeta> {
        let Some(scope) = plugin_scope(scope) else {
            return Vec::new();
        };
        let Some(shared) = self.handle.upgrade() else {
            return Vec::new();
        };
        let handle = AppHandle(shared);
        let snapshots = handle.0.plugins.assistant_plugin_snapshot();
        v1_5_tool_result_plugin_metas(&snapshots, scope)
    }

    fn invoke_after_tool_result<'a>(
        &'a self,
        plugin_id: &'a str,
        input: ToolResultInputV15,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<ToolResultDecisionV15, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(shared) = self.handle.upgrade() else {
                return Err(AgentError::Cancelled);
            };
            let handle = AppHandle(shared);
            let snapshots = handle.0.plugins.assistant_plugin_snapshot();
            let coordinator = handle.0.plugins.clone();
            let runtime: &dyn ExtensionRuntime = coordinator.as_ref();
            invoke_after_tool_result_with_runtime(plugin_id, input, &snapshots, runtime, &cancel)
                .await
        })
    }

    fn model_parameter_descriptors(&self, model_id: &str) -> Vec<ModelParameterDescriptorV15> {
        let Some(shared) = self.handle.upgrade() else {
            return Vec::new();
        };
        match crate::adapters::plugin_model_catalog::model_parameters_for_model(
            shared.as_ref(),
            model_id,
        ) {
            Ok(descriptors) => descriptors
                .into_iter()
                .map(model_parameter_descriptor_from_plugins)
                .collect(),
            Err(error) => {
                logging::warn!(
                    error.code = %error.code().as_str(),
                    "app.plugin_model_parameters_unavailable"
                );
                Vec::new()
            }
        }
    }
}

fn app_locale(handle: &AppHandle) -> String {
    let snapshot = handle
        .0
        .settings
        .as_ref()
        .map(workspace::SettingsStore::snapshot)
        .unwrap_or_default();
    let root = snapshot
        .get("settings")
        .and_then(Value::as_object)
        .unwrap_or(&snapshot);
    let language = root
        .get("ui")
        .and_then(|ui| ui.get("language"))
        .and_then(Value::as_str)
        .unwrap_or("system");
    match language.to_ascii_lowercase().as_str() {
        "en" => "en".to_owned(),
        "zh-cn" | "zhcn" | "zh" => "zh-CN".to_owned(),
        _ => {
            if rust_i18n::locale().starts_with("zh") {
                "zh-CN".to_owned()
            } else {
                "en".to_owned()
            }
        }
    }
}

fn plugin_scope(scope: ToolScope) -> Option<plugins::RunScope> {
    match scope {
        ToolScope::Main => Some(plugins::RunScope::Main),
        ToolScope::Child => Some(plugins::RunScope::Child),
        ToolScope::Scheduled => Some(plugins::RunScope::Scheduled),
        ToolScope::PromptHelp => Some(plugins::RunScope::PromptHelp),
        ToolScope::Temporary => None,
        _ => None,
    }
}

fn plugin_source(source: &RunSource) -> plugins::RunSource {
    match source {
        RunSource::User => plugins::RunSource::User,
        RunSource::SubAgent { .. } => plugins::RunSource::SubAgent,
        RunSource::Automation { .. } => plugins::RunSource::Automation,
    }
}

fn plugin_delivery(delivery: DeliveryKind) -> plugins::DeliveryKind {
    match delivery {
        DeliveryKind::Immediate => plugins::DeliveryKind::Immediate,
        DeliveryKind::Steer => plugins::DeliveryKind::Steer,
        DeliveryKind::FollowUp => plugins::DeliveryKind::FollowUp,
    }
}

fn is_v1_5_snapshot(snapshot: &AssistantPluginSnapshot) -> bool {
    snapshot.wit_version == semver::Version::new(1, 5, 0)
}

fn v1_5_sections_authorization(
    snapshot: &AssistantPluginSnapshot,
    scope: plugins::RunScope,
) -> Option<bool> {
    let sections = snapshot.contributions.sections()?;
    if !sections.scopes().contains(&scope) {
        return None;
    }
    let sections_on = snapshot
        .switches
        .enabled(plugins::AssistantContribution::Sections)
        && snapshot.grants.assistant_prompt();
    let replace_on = sections.replace_all()
        && scope != plugins::RunScope::PromptHelp
        && snapshot
            .switches
            .enabled(plugins::AssistantContribution::ReplaceAll)
        && snapshot.grants.assistant_prompt_replace();
    (sections_on || replace_on).then_some(replace_on)
}

fn has_v1_5_contributions(
    snapshots: &[AssistantPluginSnapshot],
    scope: plugins::RunScope,
) -> bool {
    snapshots
        .iter()
        .filter(|snapshot| is_v1_5_snapshot(snapshot))
        .any(|snapshot| {
            let sections_active = v1_5_sections_authorization(snapshot, scope).is_some();
            let request_active =
                snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::Request)
                    && snapshot.grants.assistant_step()
                    && snapshot
                        .contributions
                        .request()
                        .is_some_and(|request| request.scopes().contains(&scope));
            let stream_active =
                snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::StreamGate)
                    && snapshot.grants.assistant_stream()
                    && snapshot.contributions.stream().is_some_and(|stream| {
                        stream.hold_chars() > 0 && stream.scopes().contains(&scope)
                    });
            let tool_results_active =
                snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::ToolResults)
                    && snapshot.grants.assistant_tool_results()
                    && snapshot
                        .contributions
                        .tool_results()
                        .is_some_and(|tool_results| tool_results.scopes().contains(&scope));
            let before_turn_active =
                snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::BeforeTurn)
                    && snapshot.grants.assistant_input()
                    && snapshot
                        .contributions
                        .before_turn()
                        .is_some_and(|before_turn| before_turn.scopes().contains(&scope));
            let after_assistant_active =
                snapshot
                    .switches
                    .enabled(plugins::AssistantContribution::AfterAssistant)
                    && snapshot.grants.assistant_observe()
                    && snapshot
                        .contributions
                        .after_assistant()
                        .is_some_and(|after_assistant| after_assistant.scopes().contains(&scope));
            sections_active
                || request_active
                || stream_active
                || tool_results_active
                || before_turn_active
                || after_assistant_active
        })
}

fn failure_policy_from_plugins(policy: plugins::AssistantFailurePolicy) -> FailurePolicyV15 {
    match policy {
        plugins::AssistantFailurePolicy::Skip => FailurePolicyV15::Skip,
        plugins::AssistantFailurePolicy::Block => FailurePolicyV15::Block,
    }
}

fn v1_5_request_plugin_metas(
    snapshots: &[AssistantPluginSnapshot],
    scope: plugins::RunScope,
) -> Vec<PluginRequestHookMeta> {
    if scope == plugins::RunScope::PromptHelp {
        return Vec::new();
    }
    snapshots
        .iter()
        .filter(|snapshot| is_v1_5_snapshot(snapshot))
        .filter_map(|snapshot| {
            if !snapshot
                .switches
                .enabled(plugins::AssistantContribution::Request)
                || !snapshot.grants.assistant_step()
            {
                return None;
            }
            let request = snapshot.contributions.request()?;
            if !request.scopes().contains(&scope) {
                return None;
            }
            Some(PluginRequestHookMeta {
                plugin: snapshot.plugin.clone(),
                overlay_enabled: request.overlay(),
                overlay_authorized: snapshot.grants.assistant_request_view()
                    && snapshot.grants.assistant_step(),
                params_authorized: snapshot.grants.assistant_model_params(),
                on_failure: failure_policy_from_plugins(request.on_failure()),
                max_context_chars: request.max_context_chars(),
                timeout_ms: request.timeout_ms(),
            })
        })
        .collect()
}

fn v1_5_stream_plugin_metas(
    snapshots: &[AssistantPluginSnapshot],
    scope: plugins::RunScope,
) -> Vec<PluginStreamHookMeta> {
    snapshots
        .iter()
        .filter(|snapshot| is_v1_5_snapshot(snapshot))
        .filter_map(|snapshot| {
            if !snapshot
                .switches
                .enabled(plugins::AssistantContribution::StreamGate)
                || !snapshot.grants.assistant_stream()
            {
                return None;
            }
            let stream = snapshot.contributions.stream()?;
            if stream.hold_chars() == 0 || !stream.scopes().contains(&scope) {
                return None;
            }
            let request = snapshot.contributions.request();
            let request_enabled = snapshot
                .switches
                .enabled(plugins::AssistantContribution::Request);
            let overlay_enabled =
                request_enabled && request.is_some_and(|request| request.overlay());
            let request_scope_matches = request.is_some_and(|request| request.scopes().contains(&scope));
            Some(PluginStreamHookMeta {
                plugin: snapshot.plugin.clone(),
                hold_chars: stream.hold_chars(),
                batch_chars: stream.batch_chars(),
                call_timeout_ms: stream.call_timeout_ms(),
                max_hold_ms: stream.max_hold_ms(),
                on_failure: failure_policy_from_plugins(stream.on_failure()),
                max_retries: stream.max_retries(),
                max_retries_per_turn: stream.max_retries_per_turn(),
                retry_authorized: snapshot.grants.assistant_retry(),
                retry_enabled: snapshot.retry_enabled,
                overlay_authorized: snapshot.grants.assistant_request_view()
                    && snapshot.grants.assistant_step(),
                overlay_enabled,
                params_authorized: snapshot.grants.assistant_model_params(),
                request_scope_matches,
            })
        })
        .collect()
}

fn v1_5_tool_result_plugin_metas(
    snapshots: &[AssistantPluginSnapshot],
    scope: plugins::RunScope,
) -> Vec<PluginToolResultHookMeta> {
    snapshots
        .iter()
        .filter(|snapshot| is_v1_5_snapshot(snapshot))
        .filter_map(|snapshot| {
            if !snapshot
                .switches
                .enabled(plugins::AssistantContribution::ToolResults)
                || !snapshot.grants.assistant_tool_results()
            {
                return None;
            }
            let tool_results = snapshot.contributions.tool_results()?;
            if !tool_results.scopes().contains(&scope) {
                return None;
            }
            Some(PluginToolResultHookMeta {
                plugin: snapshot.plugin.clone(),
                timeout_ms: tool_results.timeout_ms(),
                on_failure: failure_policy_from_plugins(tool_results.on_failure()),
            })
        })
        .collect()
}

fn apply_prompt_layout_failure(
    snapshot: &AssistantPluginSnapshot,
    policy: plugins::AssistantFailurePolicy,
    detail: String,
    dropped: &mut Vec<PromptDropV15>,
) -> Result<(), AgentError> {
    match policy {
        plugins::AssistantFailurePolicy::Skip => {
            dropped.push(PromptDropV15 {
                plugin: snapshot.plugin.clone(),
                reason: PromptDropReasonV15::Failed,
                detail: Some(detail),
            });
            Ok(())
        }
        plugins::AssistantFailurePolicy::Block => Err(AgentError::PluginBlocked {
            plugin_id: snapshot.plugin_id.as_str().to_owned(),
            plugin_name: snapshot.plugin.name.clone(),
        }),
    }
}

async fn prompt_layout_v1_5_with_runtime(
    request: &PromptLayoutRequestV15,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    locale: &str,
    cancel: &CancellationToken,
    stage_budget: Duration,
) -> Result<PluginPromptLayoutBatch, AgentError> {
    let Some(scope) = plugin_scope(request.scope) else {
        return Ok(PluginPromptLayoutBatch {
            contributions: Vec::new(),
            dropped: Vec::new(),
        });
    };
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let source = plugin_source(&request.source);
    let deadline = tokio::time::Instant::now() + stage_budget;
    let mut contributions = Vec::new();
    let mut dropped = Vec::new();
    for snapshot in snapshots {
        if !is_v1_5_snapshot(snapshot) {
            continue;
        }
        let Some(sections_contribution) = snapshot.contributions.sections() else {
            continue;
        };
        let Some(replace_all_authorized) = v1_5_sections_authorization(snapshot, scope) else {
            continue;
        };
        let policy = sections_contribution.on_failure();
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            apply_prompt_layout_failure(
                snapshot,
                policy,
                plugins::PluginErrorCode::Timeout.as_str().to_owned(),
                &mut dropped,
            )?;
            continue;
        }
        let manifest_timeout = sections_contribution
            .timeout_ms()
            .map(|timeout_ms| Duration::from_millis(u64::from(timeout_ms)))
            .unwrap_or(remaining);
        let timeout = manifest_timeout.min(remaining);
        let plugin_request = plugins::PromptRequestV15 {
            session_id: request.session_id.clone(),
            scope,
            source,
            model_id: request.model_id.clone(),
            sections_revision: snapshot.sections_revision,
            locale: locale.to_owned(),
            budget: prompt_budget_to_plugins(&request.budget),
            blocks: request
                .blocks
                .iter()
                .map(prompt_block_info_to_plugins)
                .collect(),
        };
        let call_cancel = cancel.child_token();
        let mut call = runtime.assistant_prompt_layout(
            &snapshot.plugin_id,
            plugin_request,
            timeout,
            call_cancel.clone(),
        );
        let outcome = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                call_cancel.cancel();
                return Err(AgentError::Cancelled);
            }
            result = tokio::time::timeout(timeout, &mut call) => result.ok(),
        };
        let Some(outcome) = outcome else {
            call_cancel.cancel();
            apply_prompt_layout_failure(
                snapshot,
                policy,
                plugins::PluginErrorCode::Timeout.as_str().to_owned(),
                &mut dropped,
            )?;
            continue;
        };
        match outcome {
            Ok(layout) => contributions.push(PluginPromptLayoutContribution {
                plugin: snapshot.plugin.clone(),
                replace_all_authorized,
                on_failure: failure_policy_from_plugins(policy),
                sections: layout
                    .sections
                    .into_iter()
                    .map(prompt_section_from_plugins)
                    .collect(),
                suppress_blocks: layout
                    .suppress_blocks
                    .into_iter()
                    .map(host_prompt_block_from_plugins)
                    .collect(),
            }),
            Err(error) => {
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                apply_prompt_layout_failure(
                    snapshot,
                    policy,
                    error.code().as_str().to_owned(),
                    &mut dropped,
                )?;
            }
        }
    }
    Ok(PluginPromptLayoutBatch {
        contributions,
        dropped,
    })
}

fn plugin_snapshot<'a>(
    snapshots: &'a [AssistantPluginSnapshot],
    plugin_id: &str,
) -> Option<&'a AssistantPluginSnapshot> {
    snapshots
        .iter()
        .find(|snapshot| snapshot.plugin_id.as_str() == plugin_id)
}

fn runtime_error_to_agent(
    snapshots: &[AssistantPluginSnapshot],
    plugin_id: &str,
    policy: plugins::AssistantFailurePolicy,
    error: PluginError,
) -> AgentError {
    if error.code() == plugins::PluginErrorCode::Cancelled {
        return AgentError::Cancelled;
    }
    match policy {
        plugins::AssistantFailurePolicy::Skip => AgentError::RunFailed,
        plugins::AssistantFailurePolicy::Block => {
            let plugin_name = plugin_snapshot(snapshots, plugin_id)
                .map(|snapshot| snapshot.plugin.name.clone())
                .unwrap_or_else(|| plugin_id.to_owned());
            AgentError::PluginBlocked {
                plugin_id: plugin_id.to_owned(),
                plugin_name,
            }
        }
    }
}

async fn invoke_before_model_request_with_runtime(
    plugin_id: &str,
    request: ModelRequestV15,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    locale: &str,
    cancel: &CancellationToken,
) -> Result<RequestExtensionV15, AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let Ok(plugin) = PluginId::parse(plugin_id) else {
        return Err(AgentError::RunFailed);
    };
    let Some(scope) = plugin_scope(request.scope) else {
        return Err(AgentError::RunFailed);
    };
    let plugin_request = model_request_to_plugins(&request, scope, locale);
    let policy = plugin_snapshot(snapshots, plugin_id)
        .and_then(|snapshot| snapshot.contributions.request())
        .map(|request| request.on_failure())
        .unwrap_or(plugins::AssistantFailurePolicy::Skip);
    let call_cancel = cancel.child_token();
    let mut call =
        runtime.assistant_before_model_request(&plugin, plugin_request, call_cancel.clone());
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => {
            call_cancel.cancel();
            return Err(AgentError::Cancelled);
        }
        result = &mut call => result,
    };
    match result {
        Ok(extension) => Ok(request_extension_from_plugins(extension)),
        Err(error) => Err(runtime_error_to_agent(
            snapshots, plugin_id, policy, error,
        )),
    }
}

async fn invoke_stream_gate_with_runtime(
    plugin_id: &str,
    event: StreamEventV15,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    cancel: &CancellationToken,
) -> Result<StreamDecisionV15, AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let Ok(plugin) = PluginId::parse(plugin_id) else {
        return Err(AgentError::RunFailed);
    };
    let plugin_event = stream_event_to_plugins(&event);
    let policy = plugin_snapshot(snapshots, plugin_id)
        .and_then(|snapshot| snapshot.contributions.stream())
        .map(|stream| stream.on_failure())
        .unwrap_or(plugins::AssistantFailurePolicy::Skip);
    let call_cancel = cancel.child_token();
    let mut call = runtime.assistant_stream_gate(&plugin, plugin_event, call_cancel.clone());
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => {
            call_cancel.cancel();
            return Err(AgentError::Cancelled);
        }
        result = &mut call => result,
    };
    match result {
        Ok(decision) => Ok(stream_decision_from_plugins(decision)),
        Err(error) => Err(runtime_error_to_agent(
            snapshots, plugin_id, policy, error,
        )),
    }
}

async fn invoke_after_tool_result_with_runtime(
    plugin_id: &str,
    input: ToolResultInputV15,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    cancel: &CancellationToken,
) -> Result<ToolResultDecisionV15, AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let Ok(plugin) = PluginId::parse(plugin_id) else {
        return Err(AgentError::RunFailed);
    };
    let plugin_input = tool_result_input_to_plugins(&input);
    let policy = plugin_snapshot(snapshots, plugin_id)
        .and_then(|snapshot| snapshot.contributions.tool_results())
        .map(|tool_results| tool_results.on_failure())
        .unwrap_or(plugins::AssistantFailurePolicy::Skip);
    let call_cancel = cancel.child_token();
    let mut call =
        runtime.assistant_after_tool_result(&plugin, plugin_input, call_cancel.clone());
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => {
            call_cancel.cancel();
            return Err(AgentError::Cancelled);
        }
        result = &mut call => result,
    };
    match result {
        Ok(decision) => Ok(tool_result_decision_from_plugins(decision)),
        Err(error) => Err(runtime_error_to_agent(
            snapshots, plugin_id, policy, error,
        )),
    }
}

fn replace_all_eligible(snapshot: &AssistantPluginSnapshot, scope: plugins::RunScope) -> bool {
    !is_v1_5_snapshot(snapshot)
        && scope != plugins::RunScope::PromptHelp
        && snapshot
            .switches
            .enabled(plugins::AssistantContribution::ReplaceAll)
        && snapshot.grants.assistant_prompt_replace()
        && snapshot.contributions.sections().is_some_and(|sections| {
            sections.replace_all() && sections.scopes().contains(&scope)
        })
}

fn prompt_budget_to_plugins(budget: &PromptBudgetV15) -> plugins::PromptBudget {
    plugins::PromptBudget {
        total_chars: budget.total_chars,
        fixed_chars: budget.fixed_chars,
        available_chars: budget.available_chars,
        plugin_cap_chars: budget.plugin_cap_chars,
        replace_cap_chars: budget.replace_cap_chars,
        model_context_tokens: budget.model_context_tokens,
        output_reserve_tokens: budget.output_reserve_tokens,
        conversation_tokens: budget.conversation_tokens,
        system_token_budget: budget.system_token_budget,
    }
}

fn host_prompt_block_to_plugins(block: HostPromptBlockV15) -> plugins::HostPromptBlock {
    match block {
        HostPromptBlockV15::Base => plugins::HostPromptBlock::Base,
        HostPromptBlockV15::ReplyLanguage => plugins::HostPromptBlock::ReplyLanguage,
        HostPromptBlockV15::PromptHelp => plugins::HostPromptBlock::PromptHelp,
        HostPromptBlockV15::GlobalInstructions => plugins::HostPromptBlock::GlobalInstructions,
        HostPromptBlockV15::ProjectInstructions => plugins::HostPromptBlock::ProjectInstructions,
        HostPromptBlockV15::Skills => plugins::HostPromptBlock::Skills,
        HostPromptBlockV15::MemoryIndex => plugins::HostPromptBlock::MemoryIndex,
        HostPromptBlockV15::GlobalMemory => plugins::HostPromptBlock::GlobalMemory,
        HostPromptBlockV15::CheatSheet => plugins::HostPromptBlock::CheatSheet,
        HostPromptBlockV15::Plan => plugins::HostPromptBlock::Plan,
        HostPromptBlockV15::Scheduled => plugins::HostPromptBlock::Scheduled,
        HostPromptBlockV15::SubAgent => plugins::HostPromptBlock::SubAgent,
    }
}

fn host_prompt_block_from_plugins(block: plugins::HostPromptBlock) -> HostPromptBlockV15 {
    match block {
        plugins::HostPromptBlock::Base => HostPromptBlockV15::Base,
        plugins::HostPromptBlock::ReplyLanguage => HostPromptBlockV15::ReplyLanguage,
        plugins::HostPromptBlock::PromptHelp => HostPromptBlockV15::PromptHelp,
        plugins::HostPromptBlock::GlobalInstructions => HostPromptBlockV15::GlobalInstructions,
        plugins::HostPromptBlock::ProjectInstructions => HostPromptBlockV15::ProjectInstructions,
        plugins::HostPromptBlock::Skills => HostPromptBlockV15::Skills,
        plugins::HostPromptBlock::MemoryIndex => HostPromptBlockV15::MemoryIndex,
        plugins::HostPromptBlock::GlobalMemory => HostPromptBlockV15::GlobalMemory,
        plugins::HostPromptBlock::CheatSheet => HostPromptBlockV15::CheatSheet,
        plugins::HostPromptBlock::Plan => HostPromptBlockV15::Plan,
        plugins::HostPromptBlock::Scheduled => HostPromptBlockV15::Scheduled,
        plugins::HostPromptBlock::SubAgent => HostPromptBlockV15::SubAgent,
    }
}

fn prompt_block_info_to_plugins(info: &PromptBlockInfoV15) -> plugins::PromptBlockInfo {
    plugins::PromptBlockInfo {
        block: host_prompt_block_to_plugins(info.block),
        chars: info.chars,
        optional: info.optional,
    }
}

fn request_trigger_to_plugins(trigger: RequestTriggerV15) -> plugins::RequestTrigger {
    match trigger {
        RequestTriggerV15::Initial => plugins::RequestTrigger::Initial,
        RequestTriggerV15::AfterTool => plugins::RequestTrigger::AfterTool,
        RequestTriggerV15::Retry => plugins::RequestTrigger::Retry,
        RequestTriggerV15::Rebuilt => plugins::RequestTrigger::Rebuilt,
    }
}

fn rebuild_reason_to_plugins(reason: RebuildReasonV15) -> plugins::RebuildReason {
    match reason {
        RebuildReasonV15::Prune => plugins::RebuildReason::Prune,
        RebuildReasonV15::Compaction => plugins::RebuildReason::Compaction,
        RebuildReasonV15::ImageOffload => plugins::RebuildReason::ImageOffload,
        RebuildReasonV15::ContextOverflow => plugins::RebuildReason::ContextOverflow,
        RebuildReasonV15::ProviderRetry => plugins::RebuildReason::ProviderRetry,
        RebuildReasonV15::Steer => plugins::RebuildReason::Steer,
    }
}

fn request_role_to_plugins(role: RequestRoleV15) -> plugins::RequestRole {
    match role {
        RequestRoleV15::User => plugins::RequestRole::User,
        RequestRoleV15::Assistant => plugins::RequestRole::Assistant,
        RequestRoleV15::Tool => plugins::RequestRole::Tool,
        RequestRoleV15::Context => plugins::RequestRole::Context,
    }
}

fn message_origin_to_plugins(origin: MessageOriginV15) -> plugins::MessageOrigin {
    match origin {
        MessageOriginV15::Conversation => plugins::MessageOrigin::Conversation,
        MessageOriginV15::HostGenerated => plugins::MessageOrigin::HostGenerated,
        MessageOriginV15::PluginContext => plugins::MessageOrigin::PluginContext,
        MessageOriginV15::PluginInserted => plugins::MessageOrigin::PluginInserted,
    }
}

fn request_message_info_to_plugins(
    info: &RequestMessageInfoV15,
) -> plugins::RequestMessageInfo {
    plugins::RequestMessageInfo {
        id: info.id.clone(),
        role: request_role_to_plugins(info.role),
        origin: message_origin_to_plugins(info.origin),
        source_plugin: info.source_plugin.clone(),
        text_chars: info.text_chars,
        tool_names: info.tool_names.clone(),
        plugin_context: info.plugin_context.clone(),
    }
}

fn request_tool_info_to_plugins(info: &RequestToolInfoV15) -> plugins::RequestToolInfo {
    plugins::RequestToolInfo {
        name: info.name.clone(),
        description_chars: info.description_chars,
    }
}

fn model_request_to_plugins(
    request: &ModelRequestV15,
    scope: plugins::RunScope,
    locale: &str,
) -> plugins::ModelRequest {
    plugins::ModelRequest {
        session_id: request.session_id.clone(),
        run_id: request.run_id.clone(),
        request_id: request.request_id.clone(),
        turn: request.turn,
        build: request.build,
        attempt: request.attempt,
        provider_attempt: request.provider_attempt,
        trigger: request_trigger_to_plugins(request.trigger),
        rebuild_reason: request.rebuild_reason.map(rebuild_reason_to_plugins),
        scope,
        source: plugin_source(&request.source),
        model_id: request.model_id.clone(),
        budget: prompt_budget_to_plugins(&request.budget),
        locale: locale.to_owned(),
        messages: request
            .messages
            .iter()
            .map(request_message_info_to_plugins)
            .collect(),
        tools: request
            .tools
            .iter()
            .map(request_tool_info_to_plugins)
            .collect(),
    }
}

fn stream_channel_to_plugins(channel: StreamChannelV15) -> plugins::StreamChannel {
    match channel {
        StreamChannelV15::Thinking => plugins::StreamChannel::Thinking,
        StreamChannelV15::Answer => plugins::StreamChannel::Answer,
    }
}

fn stream_part_to_plugins(part: &StreamPartV15) -> plugins::StreamPart {
    plugins::StreamPart {
        block_id: part.block_id.clone(),
        channel: stream_channel_to_plugins(part.channel),
        text: part.text.clone(),
    }
}

fn stream_event_to_plugins(event: &StreamEventV15) -> plugins::StreamEvent {
    plugins::StreamEvent {
        session_id: event.session_id.clone(),
        run_id: event.run_id.clone(),
        request_id: event.request_id.clone(),
        turn: event.turn,
        build: event.build,
        attempt: event.attempt,
        provider_attempt: event.provider_attempt,
        held_parts: event.held_parts.iter().map(stream_part_to_plugins).collect(),
        new_parts: event.new_parts.iter().map(stream_part_to_plugins).collect(),
        hold_limit: event.hold_limit,
        contains_tool_call: event.contains_tool_call,
        is_final: event.is_final,
    }
}

fn tool_result_input_to_plugins(input: &ToolResultInputV15) -> plugins::ToolResultInput {
    plugins::ToolResultInput {
        session_id: input.session_id.clone(),
        run_id: input.run_id.clone(),
        turn: input.turn,
        call_id: input.call_id.clone(),
        tool_name: input.tool_name.clone(),
        arguments_json: input.arguments_json.clone(),
        arguments_truncated: input.arguments_truncated,
        output_text: input.output_text.clone(),
        output_truncated: input.output_truncated,
        is_error: input.is_error,
    }
}

fn anchor_position_from_plugins(position: plugins::AnchorPosition) -> AnchorPositionV15 {
    match position {
        plugins::AnchorPosition::Before => AnchorPositionV15::Before,
        plugins::AnchorPosition::After => AnchorPositionV15::After,
    }
}

fn block_anchor_from_plugins(anchor: plugins::BlockAnchor) -> BlockAnchorV15 {
    BlockAnchorV15 {
        block: host_prompt_block_from_plugins(anchor.block),
        position: anchor_position_from_plugins(anchor.position),
    }
}

fn section_placement_from_plugins(
    placement: plugins::SectionPlacementV15,
) -> SectionPlacementV15 {
    match placement {
        plugins::SectionPlacementV15::ReplaceAll => SectionPlacementV15::ReplaceAll,
        plugins::SectionPlacementV15::At(anchor) => {
            SectionPlacementV15::At(block_anchor_from_plugins(anchor))
        }
        plugins::SectionPlacementV15::End => SectionPlacementV15::End,
    }
}

fn prompt_section_from_plugins(section: plugins::PromptSectionV15) -> PromptSectionV15 {
    PromptSectionV15 {
        name: section.name,
        placement: section_placement_from_plugins(section.placement),
        order: section.order,
        text: section.text,
        interpolate: section.interpolate,
    }
}

fn context_position_from_plugins(position: plugins::ContextPosition) -> ContextPositionV15 {
    match position {
        plugins::ContextPosition::SystemSuffix => ContextPositionV15::SystemSuffix,
        plugins::ContextPosition::PreMessages => ContextPositionV15::PreMessages,
        plugins::ContextPosition::PostMessages => ContextPositionV15::PostMessages,
    }
}

fn context_block_from_plugins(block: plugins::ContextBlock) -> ContextBlockV15 {
    ContextBlockV15 {
        id: block.id,
        position: context_position_from_plugins(block.position),
        label: block.label,
        text: block.text,
    }
}

fn insert_role_from_plugins(role: plugins::InsertRole) -> InsertRoleV15 {
    match role {
        plugins::InsertRole::User => InsertRoleV15::User,
        plugins::InsertRole::Assistant => InsertRoleV15::Assistant,
        plugins::InsertRole::Context => InsertRoleV15::Context,
    }
}

fn request_message_from_plugins(message: plugins::RequestMessage) -> RequestMessageV15 {
    RequestMessageV15 {
        role: insert_role_from_plugins(message.role),
        text: message.text,
    }
}

fn insert_position_from_plugins(position: plugins::InsertPosition) -> InsertPositionV15 {
    match position {
        plugins::InsertPosition::Before(id) => InsertPositionV15::Before(id),
        plugins::InsertPosition::After(id) => InsertPositionV15::After(id),
        plugins::InsertPosition::End => InsertPositionV15::End,
    }
}

fn request_insert_from_plugins(insert: plugins::RequestInsert) -> RequestInsertV15 {
    RequestInsertV15 {
        position: insert_position_from_plugins(insert.position),
        messages: insert
            .messages
            .into_iter()
            .map(request_message_from_plugins)
            .collect(),
    }
}

fn message_text_edit_from_plugins(edit: plugins::MessageTextEdit) -> MessageTextEditV15 {
    MessageTextEditV15 {
        id: edit.id,
        text: edit.text,
    }
}

fn message_append_from_plugins(append: plugins::MessageAppend) -> MessageAppendV15 {
    MessageAppendV15 {
        id: append.id,
        text: append.text,
    }
}

fn request_edit_from_plugins(edit: plugins::RequestEdit) -> RequestEditV15 {
    match edit {
        plugins::RequestEdit::RemoveMessage(id) => RequestEditV15::RemoveMessage(id),
        plugins::RequestEdit::ReplaceText(edit) => {
            RequestEditV15::ReplaceText(message_text_edit_from_plugins(edit))
        }
        plugins::RequestEdit::AppendText(append) => {
            RequestEditV15::AppendText(message_append_from_plugins(append))
        }
        plugins::RequestEdit::AppendLastUser(text) => RequestEditV15::AppendLastUser(text),
        plugins::RequestEdit::InsertMessages(insert) => {
            RequestEditV15::InsertMessages(request_insert_from_plugins(insert))
        }
    }
}

fn request_tool_set_from_plugins(tool_set: plugins::RequestToolSet) -> RequestToolSetV15 {
    match tool_set {
        plugins::RequestToolSet::Keep => RequestToolSetV15::Keep,
        plugins::RequestToolSet::None => RequestToolSetV15::None,
        plugins::RequestToolSet::Only(names) => RequestToolSetV15::Only(names),
    }
}

fn request_overlay_from_plugins(overlay: plugins::RequestOverlay) -> RequestOverlayV15 {
    RequestOverlayV15 {
        edits: overlay
            .edits
            .into_iter()
            .map(request_edit_from_plugins)
            .collect(),
        tools: overlay.tools.map(request_tool_set_from_plugins),
        drop_tool_messages: overlay.drop_tool_messages,
    }
}

fn model_parameter_kind_from_plugins(
    kind: plugins::ModelParameterKind,
) -> ModelParameterKindV15 {
    match kind {
        plugins::ModelParameterKind::Boolean => ModelParameterKindV15::Boolean,
        plugins::ModelParameterKind::Choice => ModelParameterKindV15::Choice,
        plugins::ModelParameterKind::Integer => ModelParameterKindV15::Integer,
        plugins::ModelParameterKind::Number => ModelParameterKindV15::Number,
        plugins::ModelParameterKind::Text => ModelParameterKindV15::Text,
    }
}

fn parameter_value_from_plugins(value: plugins::ParameterValue) -> ParameterValueV15 {
    match value {
        plugins::ParameterValue::Boolean(value) => ParameterValueV15::Boolean(value),
        plugins::ParameterValue::Choice(value) => ParameterValueV15::Choice(value),
        plugins::ParameterValue::Integer(value) => ParameterValueV15::Integer(value),
        plugins::ParameterValue::Number(value) => ParameterValueV15::Number(value),
        plugins::ParameterValue::Text(value) => ParameterValueV15::Text(value),
    }
}

fn model_parameter_value_from_plugins(
    value: plugins::ModelParameterValue,
) -> ModelParameterValueV15 {
    ModelParameterValueV15 {
        id: value.id,
        value: parameter_value_from_plugins(value.value),
    }
}

fn model_parameter_descriptor_from_plugins(
    descriptor: plugins::ModelParameterDescriptor,
) -> ModelParameterDescriptorV15 {
    ModelParameterDescriptorV15 {
        id: descriptor.id,
        kind: model_parameter_kind_from_plugins(descriptor.kind),
        choices: descriptor.choices,
        minimum: descriptor.minimum,
        maximum: descriptor.maximum,
        default: descriptor.default.map(parameter_value_from_plugins),
        description_key: descriptor.description_key,
    }
}

fn request_extension_from_plugins(extension: plugins::RequestExtension) -> RequestExtensionV15 {
    RequestExtensionV15 {
        contexts: extension
            .contexts
            .into_iter()
            .map(context_block_from_plugins)
            .collect(),
        parameters: extension
            .parameters
            .into_iter()
            .map(model_parameter_value_from_plugins)
            .collect(),
        overlay: extension.overlay.map(request_overlay_from_plugins),
    }
}

fn retry_error_fallback_from_plugins(
    fallback: plugins::RetryErrorFallback,
) -> RetryErrorFallbackV15 {
    match fallback {
        plugins::RetryErrorFallback::ReplayBuffered => RetryErrorFallbackV15::ReplayBuffered,
        plugins::RetryErrorFallback::Abort => RetryErrorFallbackV15::Abort,
    }
}

fn retry_directive_from_plugins(directive: plugins::RetryDirective) -> RetryDirectiveV15 {
    RetryDirectiveV15 {
        reason: directive.reason,
        contexts: directive
            .contexts
            .into_iter()
            .map(context_block_from_plugins)
            .collect(),
        parameters: directive
            .parameters
            .into_iter()
            .map(model_parameter_value_from_plugins)
            .collect(),
        overlay: directive.overlay.map(request_overlay_from_plugins),
        fallback_on_error: retry_error_fallback_from_plugins(directive.fallback_on_error),
    }
}

fn stream_decision_from_plugins(decision: plugins::StreamDecision) -> StreamDecisionV15 {
    match decision {
        plugins::StreamDecision::Allow => StreamDecisionV15::Allow,
        plugins::StreamDecision::Hold => StreamDecisionV15::Hold,
        plugins::StreamDecision::Abort(reason) => StreamDecisionV15::Abort(reason),
        plugins::StreamDecision::Retry(directive) => {
            StreamDecisionV15::Retry(retry_directive_from_plugins(directive))
        }
    }
}

fn tool_result_decision_from_plugins(
    decision: plugins::ToolResultDecision,
) -> ToolResultDecisionV15 {
    match decision {
        plugins::ToolResultDecision::Keep => ToolResultDecisionV15::Keep,
        plugins::ToolResultDecision::Replace(text) => ToolResultDecisionV15::Replace(text),
    }
}

fn apply_prompt_failure(
    snapshot: &AssistantPluginSnapshot,
    policy: plugins::AssistantFailurePolicy,
    dropped: &mut Vec<PromptDrop>,
) -> Result<(), AgentError> {
    match policy {
        plugins::AssistantFailurePolicy::Skip => {
            dropped.push(PromptDrop {
                plugin: snapshot.plugin.clone(),
                reason: PromptDropReason::Failed,
            });
            Ok(())
        }
        plugins::AssistantFailurePolicy::Block => Err(AgentError::PluginBlocked {
            plugin_id: snapshot.plugin_id.as_str().to_owned(),
            plugin_name: snapshot.plugin.name.clone(),
        }),
    }
}

async fn prompt_sections_with_runtime(
    request: &PromptSectionRequest,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    cache: &StateMutex<PromptCache>,
    locale: &str,
    cancel: &CancellationToken,
) -> Result<PluginPrompt, AgentError> {
    let Some(scope) = plugin_scope(request.scope) else {
        return Ok(PluginPrompt::default());
    };
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let source = plugin_source(&request.source);
    let first_replace = snapshots
        .iter()
        .position(|snapshot| replace_all_eligible(snapshot, scope));
    let mut result = PluginPrompt::default();
    let mut fixed = request
        .fixed_required
        .saturating_add(request.replaceable);
    let mut placed = 0usize;
    for (index, snapshot) in snapshots.iter().enumerate() {
        if is_v1_5_snapshot(snapshot) {
            continue;
        }
        let Some(sections_contribution) = snapshot.contributions.sections() else {
            continue;
        };
        if !sections_contribution.scopes().contains(&scope) {
            continue;
        }
        let sections_on = snapshot
            .switches
            .enabled(plugins::AssistantContribution::Sections)
            && snapshot.grants.assistant_prompt();
        let replace_on = replace_all_eligible(snapshot, scope);
        if !sections_on && !replace_on {
            continue;
        }
        let policy = sections_contribution.on_failure();
        if !snapshot.hook_status.is_active() {
            apply_prompt_failure(snapshot, policy, &mut result.dropped)?;
            continue;
        }
        let section_budget = if sections_on {
            MAX_SYSTEM_PROMPT_CHARS
                .saturating_sub(fixed)
                .saturating_sub(SECTION_RESERVE_CHARS)
                .saturating_sub(placed)
                .min(MAX_PLUGIN_SECTIONS_CHARS) as u32
        } else {
            0
        };
        let replace_budget = if first_replace == Some(index) {
            MAX_REPLACE_CHARS
                .min(
                    MAX_SYSTEM_PROMPT_CHARS.saturating_sub(request.fixed_required),
                ) as u32
        } else {
            0
        };
        let cache_key = PromptCacheKey {
            plugin_id: snapshot.plugin.id.clone(),
            plugin_version: snapshot.plugin.version.clone(),
            package_digest: snapshot.plugin.package_digest.clone(),
            session_id: request.session_id.clone(),
            scope,
            source,
            model_id: request.model_id.clone(),
            locale: locale.to_owned(),
            sections_revision: snapshot.sections_revision,
            switches_revision: snapshot.switches_revision,
        };
        let cached = {
            let mut cache = cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.get(&cache_key, &request.run_id)
        };
        let sections = if let Some(sections) = cached {
            sections
        } else {
            let key_lock = {
                let mut cache = cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                cache.lock_for(&cache_key)
            };
            let _key_guard = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(AgentError::Cancelled),
                guard = key_lock.lock() => guard,
            };
            let cached = {
                let mut cache = cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                cache.get(&cache_key, &request.run_id)
            };
            match cached {
                Some(sections) => sections,
                None => {
                    let plugin_request = plugins::PromptRequest::new(
                        request.session_id.clone(),
                        scope,
                        source,
                        request.model_id.clone(),
                        snapshot.sections_revision,
                        locale,
                        section_budget,
                        replace_budget,
                    );
                    let call_cancel = cancel.child_token();
                    let mut call = runtime.prompt_sections(
                        &snapshot.plugin_id,
                        plugin_request,
                        call_cancel.clone(),
                    );
                    let outcome = tokio::select! {
                        biased;
                        () = cancel.cancelled() => {
                            call_cancel.cancel();
                            return Err(AgentError::Cancelled);
                        }
                        outcome = &mut call => outcome,
                    };
                    if cancel.is_cancelled() {
                        return Err(AgentError::Cancelled);
                    }
                    match outcome {
                        Ok(sections) => {
                            let dynamic = sections.iter().any(plugins::PromptSection::dynamic);
                            let run_id = dynamic.then(|| request.run_id.clone());
                            let mut cache = cache
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            cache.insert(cache_key, sections.clone(), dynamic, run_id);
                            sections
                        }
                        Err(_) => {
                            apply_prompt_failure(snapshot, policy, &mut result.dropped)?;
                            continue;
                        }
                    }
                }
            }
        };
        let mut replace_sections: Vec<&plugins::PromptSection> = sections
            .iter()
            .filter(|section| {
                section.placement() == plugins::SectionPlacement::ReplaceAll
            })
            .collect();
        replace_sections.sort_by(|left, right| {
            left.order()
                .cmp(&right.order())
                .then_with(|| left.name().cmp(right.name()))
        });
        if let Some(candidate) = replace_sections.first()
            && replace_on
        {
            if result.replace_all.is_none() && first_replace == Some(index) {
                let replace_length = request.interpolator.replace_len(candidate.text());
                let fits = replace_length <= replace_budget as usize
                    && request
                        .fixed_required
                        .saturating_add(replace_length)
                        .saturating_add(placed)
                        <= MAX_SYSTEM_PROMPT_CHARS;
                if fits {
                    result.replace_all = Some(ReplacePart {
                        plugin: snapshot.plugin.clone(),
                        name: candidate.name().to_owned(),
                        text: candidate.text().to_owned(),
                        interpolate: candidate.interpolate(),
                    });
                    fixed = request.fixed_required;
                    placed = placed.saturating_add(replace_length);
                } else {
                    result.dropped.push(PromptDrop {
                        plugin: snapshot.plugin.clone(),
                        reason: PromptDropReason::Budget,
                    });
                }
            } else {
                result.dropped.push(PromptDrop {
                    plugin: snapshot.plugin.clone(),
                    reason: PromptDropReason::Budget,
                });
            }
        }
        if sections_on {
            let mut prefix_parts: Vec<(i32, String, PromptPart)> = Vec::new();
            let mut suffix_parts: Vec<(i32, String, PromptPart)> = Vec::new();
            let mut total_chars = 0usize;
            for section in &sections {
                let is_prefix = match section.placement() {
                    plugins::SectionPlacement::Prefix => true,
                    plugins::SectionPlacement::Suffix => false,
                    plugins::SectionPlacement::ReplaceAll => continue,
                };
                let text = if section.interpolate() {
                    request.interpolator.interpolate(section.text())
                } else {
                    section.text().to_owned()
                };
                total_chars = total_chars.saturating_add(text.chars().count());
                let part = PromptPart {
                    plugin: snapshot.plugin.clone(),
                    name: section.name().to_owned(),
                    text,
                };
                let entry = (section.order(), section.name().to_owned(), part);
                if is_prefix {
                    prefix_parts.push(entry);
                } else {
                    suffix_parts.push(entry);
                }
            }
            prefix_parts.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
                    .then_with(|| left.1.cmp(&right.1))
            });
            suffix_parts.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
                    .then_with(|| left.1.cmp(&right.1))
            });
            if total_chars > MAX_PLUGIN_SECTIONS_CHARS {
                result.dropped.push(PromptDrop {
                    plugin: snapshot.plugin.clone(),
                    reason: PromptDropReason::PluginLimit,
                });
            } else {
                let remaining = MAX_SYSTEM_PROMPT_CHARS
                    .saturating_sub(fixed)
                    .saturating_sub(SECTION_RESERVE_CHARS)
                    .saturating_sub(placed);
                if total_chars > remaining {
                    result.dropped.push(PromptDrop {
                        plugin: snapshot.plugin.clone(),
                        reason: PromptDropReason::Budget,
                    });
                } else {
                    placed = placed.saturating_add(total_chars);
                    result
                        .prefix
                        .extend(prefix_parts.into_iter().map(|(_, _, part)| part));
                    result
                        .suffix
                        .extend(suffix_parts.into_iter().map(|(_, _, part)| part));
                }
            }
        }
    }
    Ok(result)
}

fn before_turn_failure_reason(locale: &str, plugin_name: &str) -> String {
    if locale.to_ascii_lowercase().starts_with("zh") {
        format!("插件 {plugin_name} 未能处理这条消息")
    } else {
        format!("Plugin {plugin_name} could not process this message")
    }
}

fn plugin_rejected(snapshot: &AssistantPluginSnapshot, reason: String) -> AgentError {
    AgentError::PluginRejected {
        plugin_id: snapshot.plugin_id.as_str().to_owned(),
        plugin_name: snapshot.plugin.name.clone(),
        reason,
    }
}

fn before_turn_failed(
    snapshot: &AssistantPluginSnapshot,
    policy: plugins::AssistantFailurePolicy,
    locale: &str,
) -> Result<(), AgentError> {
    match policy {
        plugins::AssistantFailurePolicy::Skip => Ok(()),
        plugins::AssistantFailurePolicy::Block => Err(plugin_rejected(
            snapshot,
            before_turn_failure_reason(locale, &snapshot.plugin.name),
        )),
    }
}

async fn before_turn_with_runtime(
    input: &TurnInput,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    locale: &str,
    cancel: &CancellationToken,
    total_budget: Duration,
) -> Result<TurnOutcome, AgentError> {
    let Some(scope) = plugin_scope(input.scope) else {
        return Ok(TurnOutcome::Continue);
    };
    if scope == plugins::RunScope::PromptHelp {
        return Ok(TurnOutcome::Continue);
    }
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    let source = plugin_source(&input.source);
    let original_text = input.text.clone();
    let mut current_text = input.text.clone();
    let mut rewrites = Vec::new();
    let deadline = tokio::time::Instant::now() + total_budget;
    for snapshot in snapshots {
        let Some(before_turn) = snapshot.contributions.before_turn() else {
            continue;
        };
        if !snapshot
            .switches
            .enabled(plugins::AssistantContribution::BeforeTurn)
            || !snapshot.grants.assistant_input()
            || !before_turn.scopes().contains(&scope)
        {
            continue;
        }
        let policy = before_turn.on_failure();
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if !snapshot.hook_status.is_active() || tokio::time::Instant::now() >= deadline {
            before_turn_failed(snapshot, policy, locale)?;
            continue;
        }
        let plugin_input = plugins::TurnInput::new(
            input.session_id.clone(),
            scope,
            source,
            plugin_delivery(input.delivery),
            current_text.clone(),
            input.attachment_count,
            locale,
        );
        let call_cancel = cancel.child_token();
        let mut call =
            runtime.before_turn(&snapshot.plugin_id, plugin_input, call_cancel.clone());
        let outcome = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                call_cancel.cancel();
                return Err(AgentError::Cancelled);
            }
            timed = tokio::time::timeout_at(deadline, &mut call) => match timed {
                Ok(result) => Some(result),
                Err(_) => {
                    call_cancel.cancel();
                    None
                }
            },
        };
        let Some(result) = outcome else {
            before_turn_failed(snapshot, policy, locale)?;
            continue;
        };
        let decision = match result {
            Ok(decision) => decision,
            Err(_) => {
                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
                before_turn_failed(snapshot, policy, locale)?;
                continue;
            }
        };
        match decision {
            plugins::TurnDecision::Continue => {}
            plugins::TurnDecision::Reject(reason) => {
                return Err(plugin_rejected(snapshot, reason));
            }
            plugins::TurnDecision::Rewrite(rewritten) => {
                if !mention_markers_preserved(&original_text, &rewritten) {
                    before_turn_failed(snapshot, policy, locale)?;
                    continue;
                }
                let received = std::mem::take(&mut current_text);
                current_text = rewritten;
                rewrites.push(PluginRewrite {
                    plugin: snapshot.plugin.clone(),
                    original: received,
                });
            }
        }
    }
    if rewrites.is_empty() {
        Ok(TurnOutcome::Continue)
    } else {
        Ok(TurnOutcome::Rewritten {
            text: current_text,
            rewrites,
        })
    }
}

async fn after_assistant_with_runtime(
    reply: &AssistantReply,
    snapshots: &[AssistantPluginSnapshot],
    runtime: &dyn ExtensionRuntime,
    locale: &str,
    cancel: &CancellationToken,
) -> Vec<ContributedContext> {
    let Some(scope) = plugin_scope(reply.scope) else {
        return Vec::new();
    };
    if scope == plugins::RunScope::PromptHelp {
        return Vec::new();
    }
    let source = plugin_source(&reply.source);
    let outcome = match reply.outcome {
        ReplyOutcome::Completed => plugins::ReplyOutcome::Completed,
        ReplyOutcome::Failed => plugins::ReplyOutcome::Failed,
    };
    let mut contexts = Vec::new();
    for snapshot in snapshots {
        let Some(after_assistant) = snapshot.contributions.after_assistant() else {
            continue;
        };
        if !snapshot
            .switches
            .enabled(plugins::AssistantContribution::AfterAssistant)
            || !snapshot.grants.assistant_observe()
            || !after_assistant.scopes().contains(&scope)
        {
            continue;
        }
        if cancel.is_cancelled() {
            break;
        }
        if !snapshot.hook_status.is_active() {
            continue;
        }
        let plugin_reply = plugins::AssistantReply::new(
            reply.session_id.clone(),
            scope,
            source,
            outcome,
            reply.text.clone(),
            reply.tool_names.clone(),
            locale,
        );
        let call_cancel = cancel.child_token();
        let mut call =
            runtime.after_assistant(&snapshot.plugin_id, plugin_reply, call_cancel.clone());
        let decision = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                call_cancel.cancel();
                break;
            }
            result = &mut call => result,
        };
        match decision {
            Ok(plugins::ReplyDecision::AddContext(text)) => {
                contexts.push(ContributedContext {
                    plugin: snapshot.plugin.clone(),
                    text,
                });
            }
            Ok(plugins::ReplyDecision::Continue) => {}
            Err(_) => {}
        }
    }
    contexts
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::time::Duration;

    use agent::extensions::{
        AnchorPositionV15, AssistantReply, BlockAnchorV15, ContextPositionV15, DeliveryKind,
        FailurePolicyV15, HostPromptBlockV15, InsertPositionV15, InsertRoleV15, MessageAppendV15,
        MessageOriginV15, MessageTextEditV15, ModelParameterKindV15,
        ModelRequestV15, ParameterValueV15, PluginRef, PromptBlockInfoV15, PromptBudgetV15,
        PromptDropReason, PromptDropReasonV15, PromptInterpolator, PromptLayoutRequestV15,
        PromptSectionRequest, RebuildReasonV15, ReplyOutcome, RequestEditV15, RequestInsertV15,
        RequestMessageInfoV15, RequestMessageV15, RequestOverlayV15, RequestRoleV15,
        RequestToolInfoV15, RequestToolSetV15, RequestTriggerV15, RetryDirectiveV15,
        RetryErrorFallbackV15, SectionPlacementV15, StreamChannelV15, StreamDecisionV15,
        StreamEventV15, StreamPartV15, ToolResultDecisionV15, ToolResultInputV15, TurnInput,
        TurnOutcome,
    };
    use agent::{AgentError, RunSource, ToolScope};
    use plugins::{PluginError, PluginErrorCode, PluginId};
    use types::{CancellationToken, RunId};

    use super::*;
    use crate::plugin_assistant::{
        AssistantPluginSnapshot, effective_switches, RegistryAssistant,
    };
    use crate::{PluginAssistantHookStatus, StateMutex};

    const ALL_PERMISSIONS: &str =
        "assistant_prompt = true\nassistant_prompt_replace = true\nassistant_input = true\nassistant_observe = true\n";
    const SECTIONS_MANIFEST: &str = "[contributions.assistant.sections]\nreplace_all = false\n";
    const SECTIONS_REPLACE_MANIFEST: &str =
        "[contributions.assistant.sections]\nreplace_all = true\n";
    const SECTIONS_CHILD_MANIFEST: &str =
        "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"main\", \"child\"]\n";
    const BEFORE_TURN_SKIP_MANIFEST: &str =
        "[contributions.assistant.before_turn]\nscopes = [\"main\"]\non_failure = \"skip\"\n";
    const BEFORE_TURN_BLOCK_MANIFEST: &str =
        "[contributions.assistant.before_turn]\nscopes = [\"main\"]\non_failure = \"block\"\n";
    const AFTER_ASSISTANT_SKIP_MANIFEST: &str =
        "[contributions.assistant.after_assistant]\nscopes = [\"main\"]\non_failure = \"skip\"\n";
    const AFTER_ASSISTANT_BLOCK_MANIFEST: &str =
        "[contributions.assistant.after_assistant]\nscopes = [\"main\"]\non_failure = \"block\"\n";
    const MAIN_ONLY_MANIFEST: &str = "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"main\"]\n\n[contributions.assistant.before_turn]\nscopes = [\"main\"]\non_failure = \"skip\"\n\n[contributions.assistant.after_assistant]\nscopes = [\"main\"]\non_failure = \"skip\"\n";
    const CHILD_ONLY_MANIFEST: &str = "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"child\", \"scheduled\"]\n\n[contributions.assistant.before_turn]\nscopes = [\"child\", \"scheduled\"]\non_failure = \"skip\"\n\n[contributions.assistant.after_assistant]\nscopes = [\"child\", \"scheduled\"]\non_failure = \"skip\"\n";
    const PROMPT_HELP_SECTIONS_MANIFEST: &str = "[contributions.assistant.sections]\nreplace_all = true\nscopes = [\"main\", \"prompt-help\"]\n";
    const ALL_PERMISSIONS_V15: &str = "assistant_prompt = true\nassistant_prompt_replace = true\nassistant_input = true\nassistant_observe = true\nassistant_step = true\nassistant_request_view = true\nassistant_stream = true\nassistant_retry = true\nassistant_model_params = true\nassistant_tool_results = true\n";
    const V1_5_ALL_MANIFEST: &str = "[contributions.assistant.sections]\nreplace_all = true\ntimeout_ms = 750\nscopes = [\"main\", \"child\"]\n\n[contributions.assistant.request]\nscopes = [\"main\", \"child\"]\ntimeout_ms = 400\non_failure = \"block\"\nmax_context_chars = 2048\noverlay = true\n\n[contributions.assistant.stream]\nscopes = [\"main\", \"child\"]\nhold_chars = 512\nbatch_chars = 32\ncall_timeout_ms = 150\nmax_hold_ms = 1200\non_failure = \"block\"\nmax_retries = 2\nmax_retries_per_turn = 3\n\n[contributions.assistant.tool_results]\nscopes = [\"main\"]\ntimeout_ms = 350\non_failure = \"block\"\n";

    struct TestInterpolator;

    impl PromptInterpolator for TestInterpolator {
        fn interpolate(&self, text: &str) -> String {
            text.replace("{{tools}}", "TOOLS")
                .replace("{{guidelines}}", "")
                .replace("{{environment}}", "")
        }

        fn replace_len(&self, text: &str) -> usize {
            text.replace("{{tools}}", "")
                .replace("{{guidelines}}", "")
                .replace("{{environment}}", "")
                .chars()
                .count()
        }
    }

    enum PromptResponse {
        Sections(Vec<plugins::PromptSection>),
        Delayed(Duration, Vec<plugins::PromptSection>),
        Error(PluginErrorCode),
    }

    enum TurnResponse {
        Decision(plugins::TurnDecision),
        Error(PluginErrorCode),
        Delay(Duration, plugins::TurnDecision),
    }

    enum ReplyResponse {
        Decision(plugins::ReplyDecision),
        Error(PluginErrorCode),
    }

    enum PromptLayoutResponse {
        Layout(plugins::PromptLayoutResult),
        Delayed(Duration, plugins::PromptLayoutResult),
        Error(PluginErrorCode),
    }

    enum ModelRequestResponse {
        Extension(plugins::RequestExtension),
        Error(PluginErrorCode),
    }

    enum StreamDecisionResponse {
        Decision(plugins::StreamDecision),
        Error(PluginErrorCode),
    }

    enum ToolResultResponse {
        Decision(plugins::ToolResultDecision),
        Error(PluginErrorCode),
    }

    #[derive(Default)]
    struct FakeRuntime {
        prompt_sections_responses: Mutex<HashMap<String, VecDeque<PromptResponse>>>,
        prompt_section_calls: Mutex<Vec<(String, plugins::PromptRequest)>>,
        before_turn_responses: Mutex<HashMap<String, VecDeque<TurnResponse>>>,
        before_turn_calls: Mutex<Vec<(String, plugins::TurnInput)>>,
        after_assistant_responses: Mutex<HashMap<String, VecDeque<ReplyResponse>>>,
        after_assistant_calls: Mutex<Vec<(String, plugins::AssistantReply)>>,
        prompt_layout_responses: Mutex<HashMap<String, VecDeque<PromptLayoutResponse>>>,
        prompt_layout_calls: Mutex<Vec<(String, plugins::PromptRequestV15, Duration)>>,
        before_model_request_responses: Mutex<HashMap<String, VecDeque<ModelRequestResponse>>>,
        before_model_request_calls: Mutex<Vec<(String, plugins::ModelRequest)>>,
        stream_gate_responses: Mutex<HashMap<String, VecDeque<StreamDecisionResponse>>>,
        stream_gate_calls: Mutex<Vec<(String, plugins::StreamEvent)>>,
        after_tool_result_responses: Mutex<HashMap<String, VecDeque<ToolResultResponse>>>,
        after_tool_result_calls: Mutex<Vec<(String, plugins::ToolResultInput)>>,
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    impl FakeRuntime {
        fn push_prompt_sections(&self, plugin: &str, response: PromptResponse) {
            lock(&self.prompt_sections_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn push_before_turn(&self, plugin: &str, response: TurnResponse) {
            lock(&self.before_turn_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn push_after_assistant(&self, plugin: &str, response: ReplyResponse) {
            lock(&self.after_assistant_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn prompt_calls(&self) -> Vec<(String, plugins::PromptRequest)> {
            lock(&self.prompt_section_calls).clone()
        }

        fn before_turn_calls(&self) -> Vec<(String, plugins::TurnInput)> {
            lock(&self.before_turn_calls).clone()
        }

        fn after_assistant_calls(&self) -> Vec<(String, plugins::AssistantReply)> {
            lock(&self.after_assistant_calls).clone()
        }

        fn prompt_call_count(&self, plugin: &str) -> usize {
            lock(&self.prompt_section_calls)
                .iter()
                .filter(|(id, _)| id == plugin)
                .count()
        }

        fn push_prompt_layout(&self, plugin: &str, response: PromptLayoutResponse) {
            lock(&self.prompt_layout_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn prompt_layout_calls(&self) -> Vec<(String, plugins::PromptRequestV15, Duration)> {
            lock(&self.prompt_layout_calls).clone()
        }

        fn push_before_model_request(&self, plugin: &str, response: ModelRequestResponse) {
            lock(&self.before_model_request_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn before_model_request_calls(&self) -> Vec<(String, plugins::ModelRequest)> {
            lock(&self.before_model_request_calls).clone()
        }

        fn push_stream_gate(&self, plugin: &str, response: StreamDecisionResponse) {
            lock(&self.stream_gate_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn stream_gate_calls(&self) -> Vec<(String, plugins::StreamEvent)> {
            lock(&self.stream_gate_calls).clone()
        }

        fn push_after_tool_result(&self, plugin: &str, response: ToolResultResponse) {
            lock(&self.after_tool_result_responses)
                .entry(plugin.to_owned())
                .or_default()
                .push_back(response);
        }

        fn after_tool_result_calls(&self) -> Vec<(String, plugins::ToolResultInput)> {
            lock(&self.after_tool_result_calls).clone()
        }
    }

    impl ExtensionRuntime for FakeRuntime {
        fn prompt_sections<'a>(
            &'a self,
            plugin: &'a PluginId,
            request: plugins::PromptRequest,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<Vec<plugins::PromptSection>, PluginError>> {
            lock(&self.prompt_section_calls)
                .push((plugin.as_str().to_owned(), request));
            let response = {
                let mut responses = lock(&self.prompt_sections_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(PromptResponse::Sections(sections)) => Ok(sections),
                    Some(PromptResponse::Delayed(duration, sections)) => {
                        tokio::time::sleep(duration).await;
                        Ok(sections)
                    }
                    Some(PromptResponse::Error(code)) => Err(PluginError::new(code)),
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }

        fn before_turn<'a>(
            &'a self,
            plugin: &'a PluginId,
            input: plugins::TurnInput,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<plugins::TurnDecision, PluginError>> {
            lock(&self.before_turn_calls).push((plugin.as_str().to_owned(), input));
            let response = {
                let mut responses = lock(&self.before_turn_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(TurnResponse::Decision(decision)) => Ok(decision),
                    Some(TurnResponse::Error(code)) => Err(PluginError::new(code)),
                    Some(TurnResponse::Delay(duration, decision)) => {
                        tokio::time::sleep(duration).await;
                        Ok(decision)
                    }
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }

        fn after_assistant<'a>(
            &'a self,
            plugin: &'a PluginId,
            reply: plugins::AssistantReply,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<plugins::ReplyDecision, PluginError>> {
            lock(&self.after_assistant_calls)
                .push((plugin.as_str().to_owned(), reply));
            let response = {
                let mut responses = lock(&self.after_assistant_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(ReplyResponse::Decision(decision)) => Ok(decision),
                    Some(ReplyResponse::Error(code)) => Err(PluginError::new(code)),
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }

        fn assistant_prompt_layout<'a>(
            &'a self,
            plugin: &'a PluginId,
            request: plugins::PromptRequestV15,
            timeout: Duration,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<plugins::PromptLayoutResult, PluginError>> {
            lock(&self.prompt_layout_calls).push((
                plugin.as_str().to_owned(),
                request,
                timeout,
            ));
            let response = {
                let mut responses = lock(&self.prompt_layout_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(PromptLayoutResponse::Layout(result)) => Ok(result),
                    Some(PromptLayoutResponse::Delayed(duration, result)) => {
                        tokio::time::sleep(duration).await;
                        Ok(result)
                    }
                    Some(PromptLayoutResponse::Error(code)) => Err(PluginError::new(code)),
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }

        fn assistant_before_model_request<'a>(
            &'a self,
            plugin: &'a PluginId,
            request: plugins::ModelRequest,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<plugins::RequestExtension, PluginError>> {
            lock(&self.before_model_request_calls)
                .push((plugin.as_str().to_owned(), request));
            let response = {
                let mut responses = lock(&self.before_model_request_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(ModelRequestResponse::Extension(extension)) => Ok(extension),
                    Some(ModelRequestResponse::Error(code)) => Err(PluginError::new(code)),
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }

        fn assistant_stream_gate<'a>(
            &'a self,
            plugin: &'a PluginId,
            event: plugins::StreamEvent,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<plugins::StreamDecision, PluginError>> {
            lock(&self.stream_gate_calls)
                .push((plugin.as_str().to_owned(), event));
            let response = {
                let mut responses = lock(&self.stream_gate_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(StreamDecisionResponse::Decision(decision)) => Ok(decision),
                    Some(StreamDecisionResponse::Error(code)) => Err(PluginError::new(code)),
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }

        fn assistant_after_tool_result<'a>(
            &'a self,
            plugin: &'a PluginId,
            value: plugins::ToolResultInput,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<plugins::ToolResultDecision, PluginError>> {
            lock(&self.after_tool_result_calls)
                .push((plugin.as_str().to_owned(), value));
            let response = {
                let mut responses = lock(&self.after_tool_result_responses);
                responses
                    .get_mut(plugin.as_str())
                    .and_then(VecDeque::pop_front)
            };
            Box::pin(async move {
                match response {
                    Some(ToolResultResponse::Decision(decision)) => Ok(decision),
                    Some(ToolResultResponse::Error(code)) => Err(PluginError::new(code)),
                    None => Err(PluginError::new(PluginErrorCode::CapabilityUnavailable)),
                }
            })
        }
    }

    fn assistant_manifest(id: &str, permissions: &str, assistant: &str) -> String {
        format!(
            "schema_version = 1\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\nworld = \"interactive-plugin\"\nwit_version = \"1.4.0\"\n\n[permissions]\n{permissions}\n\n[contributions.assistant]\n{assistant}\n"
        )
    }

    fn full_grants() -> plugins::PermissionGrants {
        plugins::PermissionGrants::default()
            .with_assistant_prompt(true)
            .with_assistant_prompt_replace(true)
            .with_assistant_input(true)
            .with_assistant_observe(true)
    }

    fn full_grants_v1_5() -> plugins::PermissionGrants {
        full_grants()
            .with_assistant_step(true)
            .with_assistant_request_view(true)
            .with_assistant_stream(true)
            .with_assistant_retry(true)
            .with_assistant_model_params(true)
            .with_assistant_tool_results(true)
    }

    fn assistant_manifest_v1_5(id: &str, permissions: &str, assistant: &str) -> String {
        format!(
            "schema_version = 1\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\nworld = \"interactive-plugin\"\nwit_version = \"1.5.0\"\n\n[permissions]\n{permissions}\n\n[contributions.assistant]\n{assistant}\n"
        )
    }

    fn make_v1_5_snapshot(
        id: &str,
        manifest_toml: &str,
        registry: RegistryAssistant,
        grants: plugins::PermissionGrants,
    ) -> AssistantPluginSnapshot {
        let manifest = plugins::parse_manifest(manifest_toml).expect("manifest");
        let contributions = manifest.contributions().assistant().clone();
        let plugin_id = manifest.id().clone();
        let retry_enabled = registry.retry_enabled;
        let policy_enabled = registry.policy_enabled;
        let switches = effective_switches(Some(&registry), &contributions, &grants);
        AssistantPluginSnapshot {
            plugin: PluginRef {
                id: plugin_id.as_str().to_owned(),
                name: id.to_owned(),
                version: "1.0.0".to_owned(),
                package_digest: format!("digest-{id}"),
            },
            plugin_id,
            short_name: None,
            contributions,
            grants,
            switches,
            sections_revision: 3,
            switches_revision: 2,
            unpacked_dir: None,
            hook_status: PluginAssistantHookStatus::Active,
            wit_version: manifest.wit_version().clone(),
            runtime_status: PluginAssistantHookStatus::Active,
            content_selection: None,
            policy_limits: None,
            retry_enabled,
            policy_enabled,
        }
    }

    fn layout_request(scope: ToolScope) -> PromptLayoutRequestV15 {
        PromptLayoutRequestV15 {
            session_id: "session-1".to_owned(),
            run_id: RunId::new(),
            scope,
            source: RunSource::User,
            model_id: "model-1".to_owned(),
            budget: PromptBudgetV15 {
                total_chars: 40_000,
                fixed_chars: 5_000,
                available_chars: 35_000,
                plugin_cap_chars: 32_000,
                replace_cap_chars: 40_000,
                model_context_tokens: 100_000,
                output_reserve_tokens: 1_000,
                conversation_tokens: 2_000,
                system_token_budget: 10_000,
            },
            blocks: vec![
                PromptBlockInfoV15 {
                    block: HostPromptBlockV15::Base,
                    chars: 5_000,
                    optional: false,
                },
                PromptBlockInfoV15 {
                    block: HostPromptBlockV15::ReplyLanguage,
                    chars: 12,
                    optional: true,
                },
            ],
        }
    }

    fn prompt_section_v15(
        name: &str,
        placement: plugins::SectionPlacementV15,
        order: i32,
        text: &str,
        interpolate: bool,
    ) -> plugins::PromptSectionV15 {
        plugins::PromptSectionV15 {
            name: name.to_owned(),
            placement,
            order,
            text: text.to_owned(),
            interpolate,
        }
    }

    fn make_snapshot(
        id: &str,
        name: &str,
        version: &str,
        manifest_toml: &str,
        switches: (bool, bool, bool, bool),
        grants: plugins::PermissionGrants,
        hook_status: PluginAssistantHookStatus,
        sections_revision: u64,
        switches_revision: u64,
    ) -> AssistantPluginSnapshot {
        let manifest = plugins::parse_manifest(manifest_toml).expect("manifest");
        let contributions = manifest.contributions().assistant().clone();
        let plugin_id = manifest.id().clone();
        let registry = RegistryAssistant {
            sections: switches.0,
            replace_all: switches.1,
            before_turn: switches.2,
            after_assistant: switches.3,
            ..RegistryAssistant::default()
        };
        let switches = effective_switches(Some(&registry), &contributions, &grants);
        AssistantPluginSnapshot {
            plugin: PluginRef {
                id: plugin_id.as_str().to_owned(),
                name: name.to_owned(),
                version: version.to_owned(),
                package_digest: format!("digest-{id}"),
            },
            plugin_id,
            short_name: None,
            contributions,
            grants,
            switches,
            sections_revision,
            switches_revision,
            unpacked_dir: None,
            hook_status,
            wit_version: manifest.wit_version().clone(),
            runtime_status: PluginAssistantHookStatus::Inactive,
            content_selection: None,
            policy_limits: None,
            retry_enabled: false,
            policy_enabled: false,
        }
    }

    fn active_snapshot(
        id: &str,
        name: &str,
        manifest_toml: &str,
        switches: (bool, bool, bool, bool),
    ) -> AssistantPluginSnapshot {
        make_snapshot(
            id,
            name,
            "1.0.0",
            manifest_toml,
            switches,
            full_grants(),
            PluginAssistantHookStatus::Active,
            0,
            0,
        )
    }

    fn prompt_request(session_id: &str, run_id: RunId, scope: ToolScope) -> PromptSectionRequest {
        PromptSectionRequest {
            session_id: session_id.to_owned(),
            run_id,
            scope,
            source: RunSource::User,
            model_id: "model-1".to_owned(),
            fixed_required: 1_000,
            replaceable: 1_000,
            interpolator: Arc::new(TestInterpolator),
        }
    }

    fn turn_input(text: &str, scope: ToolScope) -> TurnInput {
        TurnInput {
            session_id: "session-1".to_owned(),
            scope,
            source: RunSource::User,
            delivery: DeliveryKind::Immediate,
            text: text.to_owned(),
            attachment_count: 0,
        }
    }

    fn assistant_reply(text: &str) -> AssistantReply {
        AssistantReply {
            session_id: "session-1".to_owned(),
            scope: ToolScope::Main,
            source: RunSource::User,
            outcome: ReplyOutcome::Completed,
            text: text.to_owned(),
            tool_names: vec!["read".to_owned()],
        }
    }

    fn section(
        name: &str,
        placement: plugins::SectionPlacement,
        order: i32,
        text: &str,
        interpolate: bool,
        dynamic: bool,
    ) -> plugins::PromptSection {
        plugins::PromptSection::new(name, placement, order, text, interpolate, dynamic)
    }

    fn prefix_section(
        name: &str,
        order: i32,
        text: &str,
        interpolate: bool,
        dynamic: bool,
    ) -> plugins::PromptSection {
        section(
            name,
            plugins::SectionPlacement::Prefix,
            order,
            text,
            interpolate,
            dynamic,
        )
    }

    fn suffix_section(
        name: &str,
        order: i32,
        text: &str,
        interpolate: bool,
        dynamic: bool,
    ) -> plugins::PromptSection {
        section(
            name,
            plugins::SectionPlacement::Suffix,
            order,
            text,
            interpolate,
            dynamic,
        )
    }

    fn replace_section(
        name: &str,
        order: i32,
        text: &str,
        interpolate: bool,
        dynamic: bool,
    ) -> plugins::PromptSection {
        section(
            name,
            plugins::SectionPlacement::ReplaceAll,
            order,
            text,
            interpolate,
            dynamic,
        )
    }

    fn cache_key(session_id: &str) -> PromptCacheKey {
        PromptCacheKey {
            plugin_id: "example.a".to_owned(),
            plugin_version: "1.0.0".to_owned(),
            package_digest: "digest".to_owned(),
            session_id: session_id.to_owned(),
            scope: plugins::RunScope::Main,
            source: plugins::RunSource::User,
            model_id: "model-1".to_owned(),
            locale: "en".to_owned(),
            sections_revision: 0,
            switches_revision: 0,
        }
    }

    #[tokio::test]
    async fn prompt_sections_accepts_replace_with_conservative_section_budget() {
        let manifest = assistant_manifest(
            "example.replace",
            ALL_PERMISSIONS,
            SECTIONS_REPLACE_MANIFEST,
        );
        let snapshot = active_snapshot(
            "example.replace",
            "Replace",
            &manifest,
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        let replace_text = "R".repeat(5_000);
        let prefix_text = "P".repeat(20_000);
        runtime.push_prompt_sections(
            "example.replace",
            PromptResponse::Sections(vec![
                replace_section("main", 0, &replace_text, true, false),
                prefix_section("pre", 1, &prefix_text, false, false),
            ]),
        );
        let request = PromptSectionRequest {
            fixed_required: 10_000,
            replaceable: 20_000,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert_eq!(
            result.replace_all.as_ref().map(|part| part.text.len()),
            Some(5_000)
        );
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].text.len(), 20_000);
        assert!(result.dropped.is_empty());
        let calls = runtime.prompt_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1.section_budget(), 19_000);
        assert_eq!(calls[0].1.replace_budget(), 40_000);
        assert_eq!(calls[0].1.locale(), "en");
    }

    #[tokio::test]
    async fn prompt_sections_accounts_for_replace_length_in_remaining_budget() {
        let manifest = assistant_manifest(
            "example.replace-budget",
            ALL_PERMISSIONS,
            SECTIONS_REPLACE_MANIFEST,
        );
        let snapshot = active_snapshot(
            "example.replace-budget",
            "Replace Budget",
            &manifest,
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.replace-budget",
            PromptResponse::Sections(vec![
                replace_section("main", 0, &"R".repeat(30_000), false, false),
                prefix_section("pre", 0, &"P".repeat(10_000), false, false),
            ]),
        );
        let request = PromptSectionRequest {
            fixed_required: 10_000,
            replaceable: 5_000,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert_eq!(
            result.replace_all.as_ref().map(|part| part.text.len()),
            Some(30_000)
        );
        assert!(result.prefix.is_empty());
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
    }

    #[tokio::test]
    async fn prompt_sections_without_replace_uses_conservative_fixed_and_drops_over_budget() {
        let manifest = assistant_manifest("example.static", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let snapshot = active_snapshot(
            "example.static",
            "Static",
            &manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        let text = "P".repeat(20_000);
        runtime.push_prompt_sections(
            "example.static",
            PromptResponse::Sections(vec![prefix_section("pre", 0, &text, false, false)]),
        );
        let request = PromptSectionRequest {
            fixed_required: 10_000,
            replaceable: 20_000,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.prefix.is_empty());
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        let calls = runtime.prompt_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1.section_budget(), 19_000);
        assert_eq!(calls[0].1.replace_budget(), 0);
    }

    #[tokio::test]
    async fn prompt_sections_section_budget_tracks_remaining_chars_after_earlier_plugins() {
        let first_manifest =
            assistant_manifest("example.first-budget", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let second_manifest = assistant_manifest(
            "example.second-budget",
            ALL_PERMISSIONS,
            SECTIONS_MANIFEST,
        );
        let first = active_snapshot(
            "example.first-budget",
            "First Budget",
            &first_manifest,
            (true, false, false, false),
        );
        let second = active_snapshot(
            "example.second-budget",
            "Second Budget",
            &second_manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.first-budget",
            PromptResponse::Sections(vec![prefix_section(
                "pre",
                0,
                &"P".repeat(10_000),
                false,
                false,
            )]),
        );
        runtime.push_prompt_sections(
            "example.second-budget",
            PromptResponse::Sections(vec![suffix_section(
                "suf",
                0,
                &"S".repeat(10_000),
                false,
                false,
            )]),
        );
        let request = PromptSectionRequest {
            fixed_required: 20_000,
            replaceable: 10_000,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[first, second],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].text.len(), 10_000);
        assert!(result.suffix.is_empty());
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].plugin.id, "example.second-budget");
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        let calls = runtime.prompt_calls();
        assert_eq!(calls[0].1.section_budget(), 19_000);
        assert_eq!(calls[1].1.section_budget(), 9_000);
        assert_eq!(calls[1].1.replace_budget(), 0);
    }

    #[tokio::test]
    async fn prompt_sections_rejects_replace_that_does_not_fit_with_earlier_sections() {
        let first_manifest =
            assistant_manifest("example.earlier", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let second_manifest = assistant_manifest(
            "example.replace-late",
            ALL_PERMISSIONS,
            SECTIONS_REPLACE_MANIFEST,
        );
        let first = active_snapshot(
            "example.earlier",
            "Earlier",
            &first_manifest,
            (true, false, false, false),
        );
        let second = active_snapshot(
            "example.replace-late",
            "Replace Late",
            &second_manifest,
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.earlier",
            PromptResponse::Sections(vec![prefix_section(
                "pre",
                0,
                &"P".repeat(30_000),
                false,
                false,
            )]),
        );
        runtime.push_prompt_sections(
            "example.replace-late",
            PromptResponse::Sections(vec![
                replace_section("main", 0, &"R".repeat(15_000), false, false),
                prefix_section("pre", 1, "ok", false, false),
            ]),
        );
        let request = PromptSectionRequest {
            fixed_required: 10_000,
            replaceable: 5_000,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[first, second],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.replace_all.is_none());
        assert_eq!(result.prefix.len(), 2);
        assert_eq!(result.prefix[1].text, "ok");
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].plugin.id, "example.replace-late");
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        let calls = runtime.prompt_calls();
        assert_eq!(calls[0].1.section_budget(), 32_000);
        assert_eq!(calls[1].1.section_budget(), 4_000);
        assert_eq!(calls[1].1.replace_budget(), 40_000);
    }

    #[tokio::test]
    async fn prompt_sections_concurrent_same_key_calls_plugin_once() {
        let manifest =
            assistant_manifest("example.singleflight", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let snapshot = active_snapshot(
            "example.singleflight",
            "Single Flight",
            &manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.singleflight",
            PromptResponse::Delayed(
                Duration::from_millis(20),
                vec![suffix_section("s", 0, "shared", false, false)],
            ),
        );
        let cache = StateMutex::new(PromptCache::default());
        let cancel = CancellationToken::new();
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let snapshots = [snapshot];
        let first = prompt_sections_with_runtime(
            &request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        );
        let second = prompt_sections_with_runtime(
            &request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        );
        let (first, second) = tokio::join!(first, second);
        assert_eq!(first.expect("first").suffix[0].text, "shared");
        assert_eq!(second.expect("second").suffix[0].text, "shared");
        assert_eq!(runtime.prompt_call_count("example.singleflight"), 1);
    }

    #[tokio::test]
    async fn prompt_sections_drops_whole_plugin_by_limit_and_by_budget() {
        let limit_manifest =
            assistant_manifest("example.limit", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let limit_snapshot = active_snapshot(
            "example.limit",
            "Limit",
            &limit_manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.limit",
            PromptResponse::Sections(vec![
                prefix_section("pre", 0, &"P".repeat(20_000), false, false),
                suffix_section("suf", 0, &"S".repeat(13_000), false, false),
            ]),
        );
        let request = PromptSectionRequest {
            fixed_required: 0,
            replaceable: 0,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[limit_snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.prefix.is_empty());
        assert!(result.suffix.is_empty());
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::PluginLimit);
        assert_eq!(runtime.prompt_calls()[0].1.section_budget(), 32_000);

        let budget_manifest =
            assistant_manifest("example.budget", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let budget_snapshot = active_snapshot(
            "example.budget",
            "Budget",
            &budget_manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.budget",
            PromptResponse::Sections(vec![
                prefix_section("pre", 0, &"P".repeat(5_000), false, false),
                suffix_section("suf", 0, &"S".repeat(5_000), false, false),
            ]),
        );
        let request = PromptSectionRequest {
            fixed_required: 40_000,
            replaceable: 0,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let result = prompt_sections_with_runtime(
            &request,
            &[budget_snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.prefix.is_empty());
        assert!(result.suffix.is_empty());
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        assert_eq!(runtime.prompt_calls()[0].1.section_budget(), 9_000);
    }

    #[tokio::test]
    async fn prompt_sections_replace_over_budget_is_ignored_and_dropped() {
        let manifest = assistant_manifest(
            "example.over",
            ALL_PERMISSIONS,
            SECTIONS_REPLACE_MANIFEST,
        );
        let snapshot = active_snapshot(
            "example.over",
            "Over",
            &manifest,
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.over",
            PromptResponse::Sections(vec![
                replace_section("main", 0, &"R".repeat(30_001), false, false),
                prefix_section("pre", 0, "ok", false, false),
            ]),
        );
        let request = PromptSectionRequest {
            fixed_required: 20_000,
            replaceable: 20_000,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.replace_all.is_none());
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].text, "ok");
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        let calls = runtime.prompt_calls();
        assert_eq!(calls[0].1.section_budget(), 9_000);
        assert_eq!(calls[0].1.replace_budget(), 30_000);
    }

    #[tokio::test]
    async fn prompt_sections_only_first_replace_plugin_gets_replace_budget() {
        let first_manifest =
            assistant_manifest("example.first", ALL_PERMISSIONS, SECTIONS_REPLACE_MANIFEST);
        let second_manifest = assistant_manifest(
            "example.second",
            ALL_PERMISSIONS,
            SECTIONS_REPLACE_MANIFEST,
        );
        let first = active_snapshot(
            "example.first",
            "First",
            &first_manifest,
            (true, true, false, false),
        );
        let second = active_snapshot(
            "example.second",
            "Second",
            &second_manifest,
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.first",
            PromptResponse::Sections(vec![prefix_section("pre", 0, "a", false, false)]),
        );
        runtime.push_prompt_sections(
            "example.second",
            PromptResponse::Sections(vec![replace_section(
                "main", 0, "second", false, false,
            )]),
        );
        let request = PromptSectionRequest {
            fixed_required: 10_000,
            replaceable: 0,
            ..prompt_request("session-1", RunId::new(), ToolScope::Main)
        };
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[first, second],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.replace_all.is_none());
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].text, "a");
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].plugin.id, "example.second");
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        let calls = runtime.prompt_calls();
        assert_eq!(calls[0].1.replace_budget(), 40_000);
        assert_eq!(calls[1].1.replace_budget(), 0);
    }

    #[tokio::test]
    async fn prompt_sections_filters_unauthorized_placements_and_prompt_help() {
        let manifest = assistant_manifest(
            "example.filter",
            ALL_PERMISSIONS,
            SECTIONS_REPLACE_MANIFEST,
        );
        let grants = plugins::PermissionGrants::default().with_assistant_prompt(true);
        let snapshot = make_snapshot(
            "example.filter",
            "Filter",
            "1.0.0",
            &manifest,
            (true, true, false, false),
            grants,
            PluginAssistantHookStatus::Active,
            0,
            0,
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.filter",
            PromptResponse::Sections(vec![
                replace_section("main", 0, "replacement", false, false),
                prefix_section("pre", 0, "kept", false, false),
            ]),
        );
        let cache = StateMutex::new(PromptCache::default());
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert!(result.replace_all.is_none());
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].text, "kept");
        assert!(result.dropped.is_empty());

        let replace_only_manifest = assistant_manifest(
            "example.replace-only",
            "assistant_prompt_replace = true\n",
            SECTIONS_REPLACE_MANIFEST,
        );
        let replace_only = make_snapshot(
            "example.replace-only",
            "Replace Only",
            "1.0.0",
            &replace_only_manifest,
            (true, true, false, false),
            plugins::PermissionGrants::default().with_assistant_prompt_replace(true),
            PluginAssistantHookStatus::Active,
            0,
            0,
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.replace-only",
            PromptResponse::Sections(vec![
                replace_section("main", 0, "replacement", false, false),
                prefix_section("pre", 0, "ignored", false, false),
                suffix_section("suf", 0, "ignored", false, false),
            ]),
        );
        let result = prompt_sections_with_runtime(
            &request,
            &[replace_only],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert_eq!(
            result.replace_all.as_ref().map(|part| part.text.as_str()),
            Some("replacement")
        );
        assert!(result.prefix.is_empty());
        assert!(result.suffix.is_empty());
        assert!(result.dropped.is_empty());
        assert_eq!(runtime.prompt_calls()[0].1.section_budget(), 0);

        let prompt_help_manifest = assistant_manifest(
            "example.help",
            ALL_PERMISSIONS,
            PROMPT_HELP_SECTIONS_MANIFEST,
        );
        let prompt_help = active_snapshot(
            "example.help",
            "Help",
            &prompt_help_manifest,
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.help",
            PromptResponse::Sections(vec![
                replace_section("main", 0, "replacement", false, false),
                prefix_section("pre", 0, "kept", false, false),
            ]),
        );
        let request = prompt_request("session-1", RunId::new(), ToolScope::PromptHelp);
        let result = prompt_sections_with_runtime(
            &request,
            &[prompt_help],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt help");
        assert!(result.replace_all.is_none());
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].text, "kept");
        assert!(result.dropped.is_empty());
        assert_eq!(runtime.prompt_calls()[0].1.replace_budget(), 0);
    }

    #[tokio::test]
    async fn prompt_sections_cache_hits_and_misses_across_key_fields() {
        let manifest =
            assistant_manifest("example.cache", ALL_PERMISSIONS, SECTIONS_CHILD_MANIFEST);
        let snapshot = make_snapshot(
            "example.cache",
            "Cache",
            "1.0.0",
            &manifest,
            (true, false, false, false),
            full_grants(),
            PluginAssistantHookStatus::Active,
            0,
            0,
        );
        let runtime = FakeRuntime::default();
        for index in 0..12 {
            runtime.push_prompt_sections(
                "example.cache",
                PromptResponse::Sections(vec![suffix_section(
                    "s",
                    0,
                    &format!("call-{index}"),
                    false,
                    false,
                )]),
            );
        }
        let cache = StateMutex::new(PromptCache::default());
        let cancel = CancellationToken::new();
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let snapshots = [snapshot.clone()];
        let result = prompt_sections_with_runtime(
            &request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("first");
        assert_eq!(result.suffix[0].text, "call-0");
        assert_eq!(runtime.prompt_call_count("example.cache"), 1);

        let request_again = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &request_again,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("hit");
        assert_eq!(result.suffix[0].text, "call-0");
        assert_eq!(runtime.prompt_call_count("example.cache"), 1);

        let mut different_model = prompt_request("session-1", RunId::new(), ToolScope::Main);
        different_model.model_id = "model-2".to_owned();
        let result = prompt_sections_with_runtime(
            &different_model,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("model miss");
        assert_eq!(result.suffix[0].text, "call-1");
        assert_eq!(runtime.prompt_call_count("example.cache"), 2);

        let result = prompt_sections_with_runtime(
            &request,
            &snapshots,
            &runtime,
            &cache,
            "zh-CN",
            &cancel,
        )
        .await
        .expect("locale miss");
        assert_eq!(result.suffix[0].text, "call-2");
        assert_eq!(runtime.prompt_call_count("example.cache"), 3);

        let mut child_request = prompt_request("session-1", RunId::new(), ToolScope::Child);
        child_request.source = RunSource::SubAgent {
            parent_run_id: RunId::new(),
        };
        let result = prompt_sections_with_runtime(
            &child_request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("scope and source miss");
        assert_eq!(result.suffix[0].text, "call-3");
        assert_eq!(runtime.prompt_call_count("example.cache"), 4);

        let mut different_session = prompt_request("session-2", RunId::new(), ToolScope::Main);
        different_session.source = RunSource::Automation {
            task_id: "task".to_owned(),
            run_id: "run".to_owned(),
        };
        let result = prompt_sections_with_runtime(
            &different_session,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("session and source miss");
        assert_eq!(result.suffix[0].text, "call-4");
        assert_eq!(runtime.prompt_call_count("example.cache"), 5);

        let revised = make_snapshot(
            "example.cache",
            "Cache",
            "1.0.0",
            &manifest,
            (true, false, false, false),
            full_grants(),
            PluginAssistantHookStatus::Active,
            1,
            0,
        );
        let result = prompt_sections_with_runtime(
            &request,
            &[revised],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("sections revision miss");
        assert_eq!(result.suffix[0].text, "call-5");
        assert_eq!(runtime.prompt_call_count("example.cache"), 6);

        let switched = make_snapshot(
            "example.cache",
            "Cache",
            "1.0.0",
            &manifest,
            (true, false, false, false),
            full_grants(),
            PluginAssistantHookStatus::Active,
            1,
            1,
        );
        let result = prompt_sections_with_runtime(
            &request,
            &[switched],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("switches revision miss");
        assert_eq!(result.suffix[0].text, "call-6");
        assert_eq!(runtime.prompt_call_count("example.cache"), 7);

        let upgraded = make_snapshot(
            "example.cache",
            "Cache",
            "2.0.0",
            &manifest,
            (true, false, false, false),
            full_grants(),
            PluginAssistantHookStatus::Active,
            1,
            1,
        );
        let result = prompt_sections_with_runtime(
            &request,
            &[upgraded],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("version miss");
        assert_eq!(result.suffix[0].text, "call-7");
        assert_eq!(runtime.prompt_call_count("example.cache"), 8);
    }

    #[tokio::test]
    async fn prompt_sections_dynamic_sections_are_cached_once_per_run() {
        let manifest = assistant_manifest("example.dynamic", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let snapshot = active_snapshot(
            "example.dynamic",
            "Dynamic",
            &manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        for index in 0..5 {
            runtime.push_prompt_sections(
                "example.dynamic",
                PromptResponse::Sections(vec![suffix_section(
                    "dyn",
                    0,
                    &format!("dyn-{index}"),
                    false,
                    true,
                )]),
            );
        }
        let cache = StateMutex::new(PromptCache::default());
        let cancel = CancellationToken::new();
        let run_one = RunId::new();
        let request = prompt_request("session-1", run_one.clone(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot.clone()],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("run one");
        assert_eq!(result.suffix[0].text, "dyn-0");
        assert_eq!(runtime.prompt_call_count("example.dynamic"), 1);

        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot.clone()],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("run one reuse");
        assert_eq!(result.suffix[0].text, "dyn-0");
        assert_eq!(runtime.prompt_call_count("example.dynamic"), 1);

        let mut tight = prompt_request("session-1", run_one.clone(), ToolScope::Main);
        tight.fixed_required = 49_500;
        let result = prompt_sections_with_runtime(
            &tight,
            &[snapshot.clone()],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("budget recheck");
        assert!(result.suffix.is_empty());
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Budget);
        assert_eq!(runtime.prompt_call_count("example.dynamic"), 1);

        let run_two = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &run_two,
            &[snapshot.clone()],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("run two");
        assert_eq!(result.suffix[0].text, "dyn-1");
        assert_eq!(runtime.prompt_call_count("example.dynamic"), 2);

        let result = prompt_sections_with_runtime(
            &run_two,
            &[snapshot],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("run two reuse");
        assert_eq!(result.suffix[0].text, "dyn-1");
        assert_eq!(runtime.prompt_call_count("example.dynamic"), 2);
    }

    #[tokio::test]
    async fn prompt_sections_sections_changed_and_named_plugin_invalidation() {
        let manifest = assistant_manifest("example.changed", ALL_PERMISSIONS, SECTIONS_MANIFEST);
        let snapshot = active_snapshot(
            "example.changed",
            "Changed",
            &manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.changed",
            PromptResponse::Sections(vec![suffix_section("s", 0, "v0", false, false)]),
        );
        runtime.push_prompt_sections(
            "example.changed",
            PromptResponse::Sections(vec![suffix_section("s", 0, "v1", false, false)]),
        );
        let cache = StateMutex::new(PromptCache::default());
        let cancel = CancellationToken::new();
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &request,
            &[snapshot.clone()],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("v0");
        assert_eq!(result.suffix[0].text, "v0");
        let verbose = make_snapshot(
            "example.changed",
            "Changed",
            "1.0.0",
            &manifest,
            (true, false, false, false),
            full_grants(),
            PluginAssistantHookStatus::Active,
            1,
            0,
        );
        let result = prompt_sections_with_runtime(
            &request,
            &[verbose],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("v1");
        assert_eq!(result.suffix[0].text, "v1");
        assert_eq!(runtime.prompt_call_count("example.changed"), 2);

        let first = active_snapshot(
            "example.inv-a",
            "Inv A",
            &assistant_manifest("example.inv-a", ALL_PERMISSIONS, SECTIONS_MANIFEST),
            (true, false, false, false),
        );
        let second = active_snapshot(
            "example.inv-b",
            "Inv B",
            &assistant_manifest("example.inv-b", ALL_PERMISSIONS, SECTIONS_MANIFEST),
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.inv-a",
            PromptResponse::Sections(vec![suffix_section("s", 0, "a1", false, false)]),
        );
        runtime.push_prompt_sections(
            "example.inv-a",
            PromptResponse::Sections(vec![suffix_section("s", 0, "a2", false, false)]),
        );
        runtime.push_prompt_sections(
            "example.inv-b",
            PromptResponse::Sections(vec![suffix_section("s", 0, "b1", false, false)]),
        );
        runtime.push_prompt_sections(
            "example.inv-b",
            PromptResponse::Sections(vec![suffix_section("s", 0, "b2", false, false)]),
        );
        let result = prompt_sections_with_runtime(
            &request,
            &[first.clone(), second.clone()],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("first pair");
        assert_eq!(result.suffix.len(), 2);
        cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .invalidate_plugin("example.inv-a");
        let result = prompt_sections_with_runtime(
            &request,
            &[first, second],
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("second pair");
        assert_eq!(result.suffix.len(), 2);
        assert_eq!(result.suffix[0].text, "a2");
        assert_eq!(result.suffix[1].text, "b1");
        assert_eq!(runtime.prompt_call_count("example.inv-a"), 2);
        assert_eq!(runtime.prompt_call_count("example.inv-b"), 1);
    }

    #[test]
    fn prompt_cache_bounds_entries_and_evicts_oldest_sessions() {
        let mut cache = PromptCache::default();
        for index in 0..1000 {
            let session = format!("session-{index}");
            cache.insert(
                cache_key(&session),
                Vec::new(),
                false,
                None,
            );
        }
        assert!(cache.entries.len() <= PROMPT_CACHE_MAX_ENTRIES);
        assert!(cache.sessions.len() <= PROMPT_CACHE_MAX_SESSIONS);
        assert!(!cache.entries.contains_key(&cache_key("session-0")));
        assert!(cache.entries.contains_key(&cache_key("session-999")));

        let mut cache = PromptCache::default();
        for index in 0..PROMPT_CACHE_MAX_ENTRIES + 10 {
            let mut key = cache_key("single-session");
            key.model_id = format!("model-{index}");
            cache.insert(key, Vec::new(), false, None);
        }
        assert_eq!(cache.entries.len(), PROMPT_CACHE_MAX_ENTRIES);
        let mut newest = cache_key("single-session");
        newest.model_id = format!("model-{}", PROMPT_CACHE_MAX_ENTRIES + 9);
        let mut oldest = cache_key("single-session");
        oldest.model_id = "model-0".to_owned();
        assert!(cache.entries.contains_key(&newest));
        assert!(!cache.entries.contains_key(&oldest));
    }

    #[tokio::test]
    async fn prompt_sections_applies_skip_and_block_failure_policies() {
        let skip_manifest = assistant_manifest(
            "example.skip",
            ALL_PERMISSIONS,
            "[contributions.assistant.sections]\non_failure = \"skip\"\n",
        );
        let skip = active_snapshot(
            "example.skip",
            "Skip",
            &skip_manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.skip",
            PromptResponse::Error(PluginErrorCode::Timeout),
        );
        runtime.push_prompt_sections(
            "example.skip",
            PromptResponse::Error(PluginErrorCode::Trap),
        );
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let cache = StateMutex::new(PromptCache::default());
        let result = prompt_sections_with_runtime(
            &request,
            &[skip.clone()],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("timeout skip");
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Failed);
        let result = prompt_sections_with_runtime(
            &request,
            &[skip],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("error skip");
        assert_eq!(result.dropped.len(), 1);
        assert_eq!(result.dropped[0].reason, PromptDropReason::Failed);
        assert_eq!(runtime.prompt_call_count("example.skip"), 2);

        let block_manifest = assistant_manifest(
            "example.block",
            ALL_PERMISSIONS,
            "[contributions.assistant.sections]\non_failure = \"block\"\n",
        );
        let block = active_snapshot(
            "example.block",
            "Block",
            &block_manifest,
            (true, false, false, false),
        );
        let runtime = FakeRuntime::default();
        for expected_code in [PluginErrorCode::Timeout, PluginErrorCode::Trap] {
            runtime.push_prompt_sections(
                "example.block",
                PromptResponse::Error(expected_code),
            );
            let error = prompt_sections_with_runtime(
                &request,
                &[block.clone()],
                &runtime,
                &cache,
                "en",
                &CancellationToken::new(),
            )
            .await
            .expect_err("blocked");
            if let AgentError::PluginBlocked {
                plugin_id,
                plugin_name,
            } = error
            {
                assert_eq!(plugin_id, "example.block");
                assert_eq!(plugin_name, "Block");
            } else {
                panic!("unexpected error for {expected_code:?}");
            }
        }

        let unavailable = make_snapshot(
            "example.block",
            "Block",
            "1.0.0",
            &block_manifest,
            (true, false, false, false),
            full_grants(),
            PluginAssistantHookStatus::Faulted {
                at_ms: 1,
                reason: crate::app_error("plugins.trap"),
            },
            0,
            0,
        );
        let error = prompt_sections_with_runtime(
            &request,
            &[unavailable],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect_err("hook unavailable block");
        assert!(matches!(error, AgentError::PluginBlocked { .. }));
    }

    #[tokio::test]
    async fn before_turn_chains_rewrites_and_preserves_plugin_originals() {
        let mention = "{{mention:11111111-1111-4111-8111-111111111111}}";
        let first = active_snapshot(
            "example.one",
            "One",
            &assistant_manifest("example.one", ALL_PERMISSIONS, BEFORE_TURN_SKIP_MANIFEST),
            (false, false, true, false),
        );
        let second = active_snapshot(
            "example.two",
            "Two",
            &assistant_manifest("example.two", ALL_PERMISSIONS, BEFORE_TURN_SKIP_MANIFEST),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.one",
            TurnResponse::Decision(plugins::TurnDecision::Rewrite(format!(
                "first {mention}"
            ))),
        );
        runtime.push_before_turn(
            "example.two",
            TurnResponse::Decision(plugins::TurnDecision::Rewrite(format!(
                "second {mention}"
            ))),
        );
        let mut input = turn_input(&format!("original {mention}"), ToolScope::Main);
        input.attachment_count = 2;
        let outcome = before_turn_with_runtime(
            &input,
            &[first, second],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect("before turn");
        if let TurnOutcome::Rewritten { text, rewrites } = outcome {
            assert_eq!(text, format!("second {mention}"));
            assert_eq!(rewrites.len(), 2);
            assert_eq!(rewrites[0].plugin.id, "example.one");
            assert_eq!(rewrites[0].original, format!("original {mention}"));
            assert_eq!(rewrites[1].plugin.id, "example.two");
            assert_eq!(rewrites[1].original, format!("first {mention}"));
        } else {
            panic!("expected rewritten outcome");
        }
        let calls = runtime.before_turn_calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1.text(), format!("original {mention}").as_str());
        assert_eq!(calls[0].1.locale(), "en");
        assert_eq!(calls[0].1.attachment_count(), 2);
        assert_eq!(calls[0].1.delivery(), plugins::DeliveryKind::Immediate);
        assert_eq!(calls[0].1.scope(), plugins::RunScope::Main);
        assert_eq!(calls[0].1.source(), plugins::RunSource::User);
        assert_eq!(calls[1].1.text(), format!("first {mention}").as_str());
    }

    #[tokio::test]
    async fn before_turn_reject_and_block_failures_report_host_copy() {
        let reject = active_snapshot(
            "example.reject",
            "Reject",
            &assistant_manifest("example.reject", ALL_PERMISSIONS, BEFORE_TURN_SKIP_MANIFEST),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.reject",
            TurnResponse::Decision(plugins::TurnDecision::Reject("no thanks".to_owned())),
        );
        let error = before_turn_with_runtime(
            &turn_input("hello", ToolScope::Main),
            &[reject],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect_err("rejected");
        if let AgentError::PluginRejected {
            plugin_id,
            plugin_name,
            reason,
        } = error
        {
            assert_eq!(plugin_id, "example.reject");
            assert_eq!(plugin_name, "Reject");
            assert_eq!(reason, "no thanks");
        } else {
            panic!("expected plugin rejection");
        }

        let block = active_snapshot(
            "example.block-g",
            "Blocked",
            &assistant_manifest("example.block-g", ALL_PERMISSIONS, BEFORE_TURN_BLOCK_MANIFEST),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.block-g",
            TurnResponse::Error(PluginErrorCode::Timeout),
        );
        runtime.push_before_turn(
            "example.block-g",
            TurnResponse::Error(PluginErrorCode::Trap),
        );
        for locale in ["en", "zh-CN"] {
            for _ in 0..2 {
                let error = before_turn_with_runtime(
                    &turn_input("hello", ToolScope::Main),
                    &[block.clone()],
                    &runtime,
                    locale,
                    &CancellationToken::new(),
                    Duration::from_secs(20),
                )
                .await
                .expect_err("blocked");
                if let AgentError::PluginRejected {
                    plugin_id,
                    plugin_name,
                    reason,
                } = error
                {
                    assert_eq!(plugin_id, "example.block-g");
                    assert_eq!(plugin_name, "Blocked");
                    if locale == "zh-CN" {
                        assert_eq!(reason, "插件 Blocked 未能处理这条消息");
                    } else {
                        assert_eq!(reason, "Plugin Blocked could not process this message");
                    }
                } else {
                    panic!("expected plugin rejection");
                }
            }
        }
    }

    #[tokio::test]
    async fn before_turn_resource_limited_hook_follows_failure_policy() {
        let runtime = FakeRuntime::default();
        let skip = make_snapshot(
            "example.resource-skip",
            "Resource Skip",
            "1.0.0",
            &assistant_manifest(
                "example.resource-skip",
                ALL_PERMISSIONS,
                BEFORE_TURN_SKIP_MANIFEST,
            ),
            (false, false, true, false),
            full_grants(),
            PluginAssistantHookStatus::ResourceLimited,
            0,
            0,
        );
        let outcome = before_turn_with_runtime(
            &turn_input("hello", ToolScope::Main),
            &[skip],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect("resource limited skip");
        assert_eq!(outcome, TurnOutcome::Continue);

        let block = make_snapshot(
            "example.resource-block",
            "Resource Block",
            "1.0.0",
            &assistant_manifest(
                "example.resource-block",
                ALL_PERMISSIONS,
                BEFORE_TURN_BLOCK_MANIFEST,
            ),
            (false, false, true, false),
            full_grants(),
            PluginAssistantHookStatus::ResourceLimited,
            0,
            0,
        );
        let error = before_turn_with_runtime(
            &turn_input("hello", ToolScope::Main),
            &[block],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect_err("resource limited block");
        if let AgentError::PluginRejected {
            plugin_id,
            plugin_name,
            reason,
        } = error
        {
            assert_eq!(plugin_id, "example.resource-block");
            assert_eq!(plugin_name, "Resource Block");
            assert_eq!(
                reason,
                "Plugin Resource Block could not process this message"
            );
        } else {
            panic!("expected plugin rejection");
        }
        assert!(runtime.before_turn_calls().is_empty());
    }

    #[tokio::test]
    async fn before_turn_marker_violation_follows_failure_policy() {
        let mention = "{{mention:11111111-1111-4111-8111-111111111111}}";
        let skip = active_snapshot(
            "example.marker-skip",
            "Marker Skip",
            &assistant_manifest(
                "example.marker-skip",
                ALL_PERMISSIONS,
                BEFORE_TURN_SKIP_MANIFEST,
            ),
            (false, false, true, false),
        );
        let next = active_snapshot(
            "example.marker-next",
            "Marker Next",
            &assistant_manifest(
                "example.marker-next",
                ALL_PERMISSIONS,
                BEFORE_TURN_SKIP_MANIFEST,
            ),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.marker-skip",
            TurnResponse::Decision(plugins::TurnDecision::Rewrite("removed marker".to_owned())),
        );
        runtime.push_before_turn(
            "example.marker-next",
            TurnResponse::Decision(plugins::TurnDecision::Rewrite(format!(
                "kept {mention}"
            ))),
        );
        let original = format!("original {mention}");
        let outcome = before_turn_with_runtime(
            &turn_input(&original, ToolScope::Main),
            &[skip, next],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect("marker skip");
        if let TurnOutcome::Rewritten { text, rewrites } = outcome {
            assert_eq!(text, format!("kept {mention}"));
            assert_eq!(rewrites.len(), 1);
            assert_eq!(rewrites[0].plugin.id, "example.marker-next");
            assert_eq!(rewrites[0].original, original);
        } else {
            panic!("expected rewritten outcome");
        }
        let calls = runtime.before_turn_calls();
        assert_eq!(calls[1].1.text(), original.as_str());

        let block = active_snapshot(
            "example.marker-block",
            "Marker Block",
            &assistant_manifest(
                "example.marker-block",
                ALL_PERMISSIONS,
                BEFORE_TURN_BLOCK_MANIFEST,
            ),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.marker-block",
            TurnResponse::Decision(plugins::TurnDecision::Rewrite("removed marker".to_owned())),
        );
        let error = before_turn_with_runtime(
            &turn_input(&original, ToolScope::Main),
            &[block],
            &runtime,
            "zh-CN",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect_err("marker block");
        if let AgentError::PluginRejected { reason, .. } = error {
            assert_eq!(reason, "插件 Marker Block 未能处理这条消息");
        } else {
            panic!("expected plugin rejection");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn before_turn_total_budget_handles_remaining_plugins_by_policy() {
        let first = active_snapshot(
            "example.slow",
            "Slow",
            &assistant_manifest("example.slow", ALL_PERMISSIONS, BEFORE_TURN_SKIP_MANIFEST),
            (false, false, true, false),
        );
        let second = active_snapshot(
            "example.after",
            "After",
            &assistant_manifest("example.after", ALL_PERMISSIONS, BEFORE_TURN_SKIP_MANIFEST),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.slow",
            TurnResponse::Delay(
                Duration::from_secs(30),
                plugins::TurnDecision::Rewrite("late".to_owned()),
            ),
        );
        runtime.push_before_turn(
            "example.after",
            TurnResponse::Decision(plugins::TurnDecision::Rewrite("after".to_owned())),
        );
        let outcome = before_turn_with_runtime(
            &turn_input("hello", ToolScope::Main),
            &[first.clone(), second.clone()],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect("skip after budget");
        assert_eq!(outcome, TurnOutcome::Continue);
        assert_eq!(runtime.before_turn_calls().len(), 1);

        let blocking = active_snapshot(
            "example.after-block",
            "After Block",
            &assistant_manifest(
                "example.after-block",
                ALL_PERMISSIONS,
                BEFORE_TURN_BLOCK_MANIFEST,
            ),
            (false, false, true, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_turn(
            "example.slow",
            TurnResponse::Delay(Duration::from_secs(30), plugins::TurnDecision::Continue),
        );
        let error = before_turn_with_runtime(
            &turn_input("hello", ToolScope::Main),
            &[first, blocking],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(20),
        )
        .await
        .expect_err("block after budget");
        if let AgentError::PluginRejected { plugin_id, reason, .. } = error {
            assert_eq!(plugin_id, "example.after-block");
            assert_eq!(reason, "Plugin After Block could not process this message");
        } else {
            panic!("expected plugin rejection");
        }
    }

    #[tokio::test]
    async fn extension_scope_filtering_covers_subagent_and_automation() {
        let main_snapshot = active_snapshot(
            "example.main-only",
            "Main Only",
            &assistant_manifest("example.main-only", ALL_PERMISSIONS, MAIN_ONLY_MANIFEST),
            (true, false, true, true),
        );
        let child_snapshot = active_snapshot(
            "example.child-only",
            "Child Only",
            &assistant_manifest("example.child-only", ALL_PERMISSIONS, CHILD_ONLY_MANIFEST),
            (true, false, true, true),
        );
        let snapshots = [main_snapshot, child_snapshot];
        let runtime = FakeRuntime::default();
        for plugin in ["example.main-only", "example.child-only"] {
            for _ in 0..2 {
                runtime.push_prompt_sections(
                    plugin,
                    PromptResponse::Sections(vec![prefix_section(
                        "scope",
                        0,
                        plugin,
                        false,
                        false,
                    )]),
                );
                runtime.push_before_turn(
                    plugin,
                    TurnResponse::Decision(plugins::TurnDecision::Rewrite(format!(
                        "{plugin} text"
                    ))),
                );
                runtime.push_after_assistant(
                    plugin,
                    ReplyResponse::Decision(plugins::ReplyDecision::AddContext(format!(
                        "{plugin} context"
                    ))),
                );
            }
        }
        let cache = StateMutex::new(PromptCache::default());
        let cancel = CancellationToken::new();

        let main_request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &main_request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("main prompt");
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].plugin.id, "example.main-only");

        let mut child_request = prompt_request("session-1", RunId::new(), ToolScope::Child);
        child_request.source = RunSource::SubAgent {
            parent_run_id: RunId::new(),
        };
        let result = prompt_sections_with_runtime(
            &child_request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("child prompt");
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].plugin.id, "example.child-only");
        let last_prompt_call = runtime.prompt_calls().pop().expect("prompt call");
        assert_eq!(last_prompt_call.1.scope(), plugins::RunScope::Child);
        assert_eq!(last_prompt_call.1.source(), plugins::RunSource::SubAgent);

        let mut scheduled_request =
            prompt_request("session-1", RunId::new(), ToolScope::Scheduled);
        scheduled_request.source = RunSource::Automation {
            task_id: "task".to_owned(),
            run_id: "run".to_owned(),
        };
        let result = prompt_sections_with_runtime(
            &scheduled_request,
            &snapshots,
            &runtime,
            &cache,
            "en",
            &cancel,
        )
        .await
        .expect("scheduled prompt");
        assert_eq!(result.prefix.len(), 1);
        assert_eq!(result.prefix[0].plugin.id, "example.child-only");
        let last_prompt_call = runtime.prompt_calls().pop().expect("prompt call");
        assert_eq!(last_prompt_call.1.scope(), plugins::RunScope::Scheduled);
        assert_eq!(last_prompt_call.1.source(), plugins::RunSource::Automation);

        let mut child_input = turn_input("hello", ToolScope::Child);
        child_input.source = RunSource::SubAgent {
            parent_run_id: RunId::new(),
        };
        let outcome = before_turn_with_runtime(
            &child_input,
            &snapshots,
            &runtime,
            "en",
            &cancel,
            Duration::from_secs(20),
        )
        .await
        .expect("child before turn");
        if let TurnOutcome::Rewritten { text, rewrites } = outcome {
            assert_eq!(text, "example.child-only text");
            assert_eq!(rewrites.len(), 1);
            assert_eq!(rewrites[0].plugin.id, "example.child-only");
        } else {
            panic!("expected child rewrite");
        }
        let last_before_call = runtime.before_turn_calls().pop().expect("before call");
        assert_eq!(last_before_call.1.scope(), plugins::RunScope::Child);
        assert_eq!(last_before_call.1.source(), plugins::RunSource::SubAgent);
        assert_eq!(last_before_call.1.delivery(), plugins::DeliveryKind::Immediate);

        let mut scheduled_input = turn_input("hello", ToolScope::Scheduled);
        scheduled_input.source = RunSource::Automation {
            task_id: "task".to_owned(),
            run_id: "run".to_owned(),
        };
        let outcome = before_turn_with_runtime(
            &scheduled_input,
            &snapshots,
            &runtime,
            "en",
            &cancel,
            Duration::from_secs(20),
        )
        .await
        .expect("scheduled before turn");
        if let TurnOutcome::Rewritten { rewrites, .. } = outcome {
            assert_eq!(rewrites[0].plugin.id, "example.child-only");
        } else {
            panic!("expected scheduled rewrite");
        }
        let last_before_call = runtime.before_turn_calls().pop().expect("before call");
        assert_eq!(last_before_call.1.scope(), plugins::RunScope::Scheduled);
        assert_eq!(last_before_call.1.source(), plugins::RunSource::Automation);

        let main_outcome = before_turn_with_runtime(
            &turn_input("hello", ToolScope::Main),
            &snapshots,
            &runtime,
            "en",
            &cancel,
            Duration::from_secs(20),
        )
        .await
        .expect("main before turn");
        if let TurnOutcome::Rewritten { rewrites, .. } = main_outcome {
            assert_eq!(rewrites[0].plugin.id, "example.main-only");
        } else {
            panic!("expected main rewrite");
        }

        let prompt_help_outcome = before_turn_with_runtime(
            &turn_input("hello", ToolScope::PromptHelp),
            &snapshots,
            &runtime,
            "en",
            &cancel,
            Duration::from_secs(20),
        )
        .await
        .expect("prompt help before turn");
        assert_eq!(prompt_help_outcome, TurnOutcome::Continue);

        let mut child_reply = assistant_reply("reply");
        child_reply.scope = ToolScope::Child;
        child_reply.source = RunSource::SubAgent {
            parent_run_id: RunId::new(),
        };
        let contexts =
            after_assistant_with_runtime(&child_reply, &snapshots, &runtime, "en", &cancel).await;
        assert_eq!(contexts.len(), 1);
        assert_eq!(contexts[0].plugin.id, "example.child-only");
        let last_reply_call = runtime
            .after_assistant_calls()
            .pop()
            .expect("after call");
        assert_eq!(last_reply_call.1.scope(), plugins::RunScope::Child);
        assert_eq!(last_reply_call.1.source(), plugins::RunSource::SubAgent);

        let mut scheduled_reply = assistant_reply("reply");
        scheduled_reply.scope = ToolScope::Scheduled;
        scheduled_reply.source = RunSource::Automation {
            task_id: "task".to_owned(),
            run_id: "run".to_owned(),
        };
        let contexts = after_assistant_with_runtime(
            &scheduled_reply,
            &snapshots,
            &runtime,
            "en",
            &cancel,
        )
        .await;
        assert_eq!(contexts.len(), 1);
        assert_eq!(contexts[0].plugin.id, "example.child-only");

        let main_contexts =
            after_assistant_with_runtime(&assistant_reply("reply"), &snapshots, &runtime, "en", &cancel)
                .await;
        assert_eq!(main_contexts.len(), 1);
        assert_eq!(main_contexts[0].plugin.id, "example.main-only");

        let mut help_reply = assistant_reply("reply");
        help_reply.scope = ToolScope::PromptHelp;
        assert!(
            after_assistant_with_runtime(&help_reply, &snapshots, &runtime, "en", &cancel)
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn after_assistant_returns_one_context_per_plugin_and_skips_failures() {
        let first = active_snapshot(
            "example.observe-a",
            "Observe A",
            &assistant_manifest(
                "example.observe-a",
                ALL_PERMISSIONS,
                AFTER_ASSISTANT_BLOCK_MANIFEST,
            ),
            (false, false, false, true),
        );
        let second = active_snapshot(
            "example.observe-b",
            "Observe B",
            &assistant_manifest(
                "example.observe-b",
                ALL_PERMISSIONS,
                AFTER_ASSISTANT_SKIP_MANIFEST,
            ),
            (false, false, false, true),
        );
        let runtime = FakeRuntime::default();
        runtime.push_after_assistant(
            "example.observe-a",
            ReplyResponse::Error(PluginErrorCode::Trap),
        );
        runtime.push_after_assistant(
            "example.observe-b",
            ReplyResponse::Decision(plugins::ReplyDecision::AddContext("context b".to_owned())),
        );
        let reply = assistant_reply("final reply");
        let contexts = after_assistant_with_runtime(
            &reply,
            &[first, second],
            &runtime,
            "en",
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(contexts.len(), 1);
        assert_eq!(contexts[0].plugin.id, "example.observe-b");
        assert_eq!(contexts[0].text, "context b");
        let calls = runtime.after_assistant_calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1.text(), "final reply");
        assert_eq!(calls[0].1.locale(), "en");
        assert_eq!(calls[0].1.outcome(), plugins::ReplyOutcome::Completed);
        let tool_names = calls[0].1.tool_names();
        assert_eq!(tool_names.len(), 1);
        assert_eq!(tool_names[0], "read");
        assert_eq!(calls[0].1.session_id(), "session-1");
    }

    #[test]
    fn has_v1_5_assistant_contributions_filters_version_scope_and_switches() {
        let v1_4 = active_snapshot(
            "example.v14-sections",
            "V14 Sections",
            &assistant_manifest("example.v14-sections", ALL_PERMISSIONS, SECTIONS_MANIFEST),
            (true, false, false, false),
        );
        assert!(!has_v1_5_contributions(&[v1_4], plugins::RunScope::Main));

        let sections = make_v1_5_snapshot(
            "example.v15-sections",
            &assistant_manifest_v1_5(
                "example.v15-sections",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        assert!(has_v1_5_contributions(
            &[sections.clone()],
            plugins::RunScope::Main
        ));
        assert!(!has_v1_5_contributions(&[sections], plugins::RunScope::Child));

        let request = make_v1_5_snapshot(
            "example.v15-request",
            &assistant_manifest_v1_5(
                "example.v15-request",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.request]\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                request: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        assert!(has_v1_5_contributions(
            &[request],
            plugins::RunScope::Main
        ));

        let stream = make_v1_5_snapshot(
            "example.v15-stream",
            &assistant_manifest_v1_5(
                "example.v15-stream",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.stream]\nscopes = [\"main\"]\nhold_chars = 128\n",
            ),
            RegistryAssistant {
                stream_gate: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        assert!(has_v1_5_contributions(&[stream], plugins::RunScope::Main));

        let tool_results = make_v1_5_snapshot(
            "example.v15-tool-results",
            &assistant_manifest_v1_5(
                "example.v15-tool-results",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.tool_results]\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                tool_results: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        assert!(has_v1_5_contributions(
            &[tool_results],
            plugins::RunScope::Main
        ));

        let before_turn = make_v1_5_snapshot(
            "example.v15-before-turn",
            &assistant_manifest_v1_5(
                "example.v15-before-turn",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.before_turn]\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                before_turn: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        assert!(has_v1_5_contributions(
            &[before_turn],
            plugins::RunScope::Main
        ));

        let after_assistant = make_v1_5_snapshot(
            "example.v15-after-assistant",
            &assistant_manifest_v1_5(
                "example.v15-after-assistant",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.after_assistant]\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                after_assistant: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        assert!(has_v1_5_contributions(
            &[after_assistant],
            plugins::RunScope::Main
        ));

        let disabled = make_v1_5_snapshot(
            "example.v15-disabled",
            &assistant_manifest_v1_5(
                "example.v15-disabled",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant::default(),
            full_grants_v1_5(),
        );
        assert!(!has_v1_5_contributions(
            &[disabled],
            plugins::RunScope::Main
        ));
    }

    #[tokio::test]
    async fn prompt_layout_v1_5_filters_authorized_plugins_and_converts_requests() {
        let layout_snapshot = make_v1_5_snapshot(
            "example.layout-a",
            &assistant_manifest_v1_5(
                "example.layout-a",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = true\ntimeout_ms = 750\non_failure = \"block\"\nscopes = [\"main\", \"child\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                replace_all: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let replace_only = make_v1_5_snapshot(
            "example.layout-replace",
            &assistant_manifest_v1_5(
                "example.layout-replace",
                "assistant_prompt_replace = true\n",
                "[contributions.assistant.sections]\nreplace_all = true\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                replace_all: true,
                ..RegistryAssistant::default()
            },
            plugins::PermissionGrants::default().with_assistant_prompt_replace(true),
        );
        let v1_4 = active_snapshot(
            "example.layout-v14",
            "Layout V14",
            &assistant_manifest("example.layout-v14", ALL_PERMISSIONS, SECTIONS_MANIFEST),
            (true, false, false, false),
        );
        let child_only = make_v1_5_snapshot(
            "example.layout-child",
            &assistant_manifest_v1_5(
                "example.layout-child",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"child\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let disabled = make_v1_5_snapshot(
            "example.layout-disabled",
            &assistant_manifest_v1_5(
                "example.layout-disabled",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant::default(),
            full_grants_v1_5(),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_layout(
            "example.layout-a",
            PromptLayoutResponse::Layout(plugins::PromptLayoutResult {
                sections: vec![prompt_section_v15(
                    "intro",
                    plugins::SectionPlacementV15::At(plugins::BlockAnchor {
                        block: plugins::HostPromptBlock::Base,
                        position: plugins::AnchorPosition::After,
                    }),
                    4,
                    "BODY",
                    true,
                )],
                suppress_blocks: vec![plugins::HostPromptBlock::CheatSheet],
            }),
        );
        runtime.push_prompt_layout(
            "example.layout-replace",
            PromptLayoutResponse::Layout(plugins::PromptLayoutResult::default()),
        );
        let request = layout_request(ToolScope::Main);
        let batch = prompt_layout_v1_5_with_runtime(
            &request,
            &[layout_snapshot, replace_only, v1_4, child_only, disabled],
            &runtime,
            "zh-CN",
            &CancellationToken::new(),
            Duration::from_secs(2),
        )
        .await
        .expect("layout");
        assert_eq!(batch.contributions.len(), 2);
        assert_eq!(batch.contributions[0].plugin.id, "example.layout-a");
        assert!(batch.contributions[0].replace_all_authorized);
        assert_eq!(batch.contributions[0].on_failure, FailurePolicyV15::Block);
        assert_eq!(batch.contributions[0].sections.len(), 1);
        assert_eq!(
            batch.contributions[0].sections[0].placement,
            SectionPlacementV15::At(BlockAnchorV15 {
                block: HostPromptBlockV15::Base,
                position: AnchorPositionV15::After,
            })
        );
        assert_eq!(batch.contributions[0].sections[0].text, "BODY");
        assert_eq!(
            batch.contributions[0].suppress_blocks,
            vec![HostPromptBlockV15::CheatSheet]
        );
        assert_eq!(batch.contributions[1].plugin.id, "example.layout-replace");
        assert!(batch.contributions[1].replace_all_authorized);
        assert!(batch.dropped.is_empty());

        let calls = runtime.prompt_layout_calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "example.layout-a");
        assert_eq!(calls[0].1.sections_revision, 3);
        assert_eq!(calls[0].1.locale, "zh-CN");
        assert_eq!(calls[0].1.scope, plugins::RunScope::Main);
        assert_eq!(calls[0].1.source, plugins::RunSource::User);
        assert_eq!(calls[0].1.model_id, "model-1");
        assert_eq!(calls[0].1.budget.total_chars, 40_000);
        assert_eq!(calls[0].1.blocks.len(), 2);
        assert_eq!(calls[0].1.blocks[0].block, plugins::HostPromptBlock::Base);
        assert_eq!(calls[0].2, Duration::from_millis(750));
    }

    #[tokio::test]
    async fn prompt_layout_v1_5_never_caches_while_prompt_sections_caches_dynamic_false() {
        let layout_snapshot = make_v1_5_snapshot(
            "example.layout-cache",
            &assistant_manifest_v1_5(
                "example.layout-cache",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let runtime = FakeRuntime::default();
        for index in 0..2 {
            runtime.push_prompt_layout(
                "example.layout-cache",
                PromptLayoutResponse::Layout(plugins::PromptLayoutResult {
                    sections: vec![prompt_section_v15(
                        "cache",
                        plugins::SectionPlacementV15::End,
                        0,
                        &format!("layout-{index}"),
                        false,
                    )],
                    suppress_blocks: Vec::new(),
                }),
            );
        }
        let layout_request_value = layout_request(ToolScope::Main);
        let first = prompt_layout_v1_5_with_runtime(
            &layout_request_value,
            &[layout_snapshot.clone()],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(2),
        )
        .await
        .expect("first layout");
        assert_eq!(first.contributions[0].sections[0].text, "layout-0");
        let second = prompt_layout_v1_5_with_runtime(
            &layout_request_value,
            &[layout_snapshot],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_secs(2),
        )
        .await
        .expect("second layout");
        assert_eq!(second.contributions[0].sections[0].text, "layout-1");
        assert_eq!(runtime.prompt_layout_calls().len(), 2);

        let v1_4 = active_snapshot(
            "example.v14-cache",
            "V14 Cache",
            &assistant_manifest("example.v14-cache", ALL_PERMISSIONS, SECTIONS_MANIFEST),
            (true, false, false, false),
        );
        runtime.push_prompt_sections(
            "example.v14-cache",
            PromptResponse::Sections(vec![suffix_section(
                "cached",
                0,
                "cached once",
                false,
                false,
            )]),
        );
        let cache = StateMutex::new(PromptCache::default());
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let cached_first = prompt_sections_with_runtime(
            &request,
            &[v1_4.clone()],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("cached first");
        let cached_second = prompt_sections_with_runtime(
            &request,
            &[v1_4],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("cached second");
        assert_eq!(cached_first.suffix[0].text, "cached once");
        assert_eq!(cached_second.suffix[0].text, "cached once");
        assert_eq!(runtime.prompt_call_count("example.v14-cache"), 1);
    }

    #[tokio::test]
    async fn prompt_sections_skips_v1_5_plugins_and_preserves_v1_4_replace_slot() {
        let v1_5 = make_v1_5_snapshot(
            "example.v15-skip",
            &assistant_manifest_v1_5(
                "example.v15-skip",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = true\non_failure = \"block\"\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                replace_all: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let v1_4 = active_snapshot(
            "example.v14-replace",
            "V14 Replace",
            &assistant_manifest("example.v14-replace", ALL_PERMISSIONS, SECTIONS_REPLACE_MANIFEST),
            (true, true, false, false),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_sections(
            "example.v14-replace",
            PromptResponse::Sections(vec![replace_section(
                "main", 0, "replacement", false, false,
            )]),
        );
        let cache = StateMutex::new(PromptCache::default());
        let request = prompt_request("session-1", RunId::new(), ToolScope::Main);
        let result = prompt_sections_with_runtime(
            &request,
            &[v1_5, v1_4],
            &runtime,
            &cache,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect("prompt");
        assert_eq!(
            result.replace_all.as_ref().map(|part| part.text.as_str()),
            Some("replacement")
        );
        assert_eq!(runtime.prompt_calls().len(), 1);
        assert_eq!(runtime.prompt_calls()[0].0, "example.v14-replace");
        assert_eq!(runtime.prompt_calls()[0].1.replace_budget(), 40_000);
    }

    #[test]
    fn v1_5_metadata_filters_plugins_and_populates_fields() {
        let all = make_v1_5_snapshot(
            "example.v15-all",
            &assistant_manifest_v1_5("example.v15-all", ALL_PERMISSIONS_V15, V1_5_ALL_MANIFEST),
            RegistryAssistant {
                sections: true,
                replace_all: true,
                request: true,
                stream_gate: true,
                tool_results: true,
                retry_enabled: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let scheduled_request = make_v1_5_snapshot(
            "example.v15-scheduled",
            &assistant_manifest_v1_5(
                "example.v15-scheduled",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.request]\nscopes = [\"scheduled\"]\ntimeout_ms = 600\non_failure = \"skip\"\nmax_context_chars = 1024\noverlay = false\n\n[contributions.assistant.stream]\nscopes = [\"main\"]\nhold_chars = 0\nbatch_chars = 16\ncall_timeout_ms = 100\nmax_hold_ms = 500\non_failure = \"skip\"\n",
            ),
            RegistryAssistant {
                request: true,
                stream_gate: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let no_request_switch = make_v1_5_snapshot(
            "example.v15-stream-only",
            &assistant_manifest_v1_5(
                "example.v15-stream-only",
                ALL_PERMISSIONS_V15,
                V1_5_ALL_MANIFEST,
            ),
            RegistryAssistant {
                sections: true,
                replace_all: true,
                request: false,
                stream_gate: true,
                tool_results: true,
                retry_enabled: false,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let v1_4 = active_snapshot(
            "example.v14-meta",
            "V14 Meta",
            &assistant_manifest("example.v14-meta", ALL_PERMISSIONS, SECTIONS_MANIFEST),
            (true, false, false, false),
        );
        let snapshots = [
            all,
            scheduled_request,
            no_request_switch,
            v1_4,
        ];

        let main_requests = v1_5_request_plugin_metas(&snapshots, plugins::RunScope::Main);
        assert_eq!(main_requests.len(), 1);
        assert_eq!(main_requests[0].plugin.id, "example.v15-all");
        assert!(main_requests[0].overlay_enabled);
        assert!(main_requests[0].overlay_authorized);
        assert!(main_requests[0].params_authorized);
        assert_eq!(main_requests[0].on_failure, FailurePolicyV15::Block);
        assert_eq!(main_requests[0].max_context_chars, 2048);
        assert_eq!(main_requests[0].timeout_ms, 400);

        let scheduled_requests =
            v1_5_request_plugin_metas(&snapshots, plugins::RunScope::Scheduled);
        assert_eq!(scheduled_requests.len(), 1);
        assert_eq!(scheduled_requests[0].plugin.id, "example.v15-scheduled");
        assert!(!scheduled_requests[0].overlay_enabled);
        assert_eq!(scheduled_requests[0].on_failure, FailurePolicyV15::Skip);
        assert_eq!(scheduled_requests[0].max_context_chars, 1024);
        assert_eq!(scheduled_requests[0].timeout_ms, 600);
        assert!(
            v1_5_request_plugin_metas(&snapshots, plugins::RunScope::PromptHelp).is_empty()
        );

        let main_streams = v1_5_stream_plugin_metas(&snapshots, plugins::RunScope::Main);
        assert_eq!(main_streams.len(), 2);
        assert_eq!(main_streams[0].plugin.id, "example.v15-all");
        assert_eq!(main_streams[0].hold_chars, 512);
        assert_eq!(main_streams[0].batch_chars, 32);
        assert_eq!(main_streams[0].call_timeout_ms, 150);
        assert_eq!(main_streams[0].max_hold_ms, 1200);
        assert_eq!(main_streams[0].on_failure, FailurePolicyV15::Block);
        assert_eq!(main_streams[0].max_retries, 2);
        assert_eq!(main_streams[0].max_retries_per_turn, 3);
        assert!(main_streams[0].retry_authorized);
        assert!(main_streams[0].retry_enabled);
        assert!(main_streams[0].overlay_authorized);
        assert!(main_streams[0].overlay_enabled);
        assert!(main_streams[0].params_authorized);
        assert!(main_streams[0].request_scope_matches);
        assert_eq!(main_streams[1].plugin.id, "example.v15-stream-only");
        assert!(main_streams[1].retry_authorized);
        assert!(!main_streams[1].retry_enabled);
        assert!(main_streams[1].overlay_authorized);
        assert!(!main_streams[1].overlay_enabled);
        assert!(main_streams[1].request_scope_matches);

        let main_tool_results = v1_5_tool_result_plugin_metas(&snapshots, plugins::RunScope::Main);
        assert_eq!(main_tool_results.len(), 2);
        assert_eq!(main_tool_results[0].plugin.id, "example.v15-all");
        assert_eq!(main_tool_results[0].timeout_ms, 350);
        assert_eq!(main_tool_results[0].on_failure, FailurePolicyV15::Block);
        assert!(
            v1_5_tool_result_plugin_metas(&snapshots, plugins::RunScope::Child).is_empty()
        );
    }

    #[tokio::test]
    async fn v1_5_invoke_methods_convert_payloads_and_map_failures() {
        let snapshot = make_v1_5_snapshot(
            "example.v15-invoke",
            &assistant_manifest_v1_5(
                "example.v15-invoke",
                ALL_PERMISSIONS_V15,
                V1_5_ALL_MANIFEST,
            ),
            RegistryAssistant {
                sections: true,
                replace_all: true,
                request: true,
                stream_gate: true,
                tool_results: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let runtime = FakeRuntime::default();
        runtime.push_before_model_request(
            "example.v15-invoke",
            ModelRequestResponse::Extension(plugins::RequestExtension {
                contexts: vec![plugins::ContextBlock {
                    id: "ctx".to_owned(),
                    position: plugins::ContextPosition::PreMessages,
                    label: "Context".to_owned(),
                    text: "context text".to_owned(),
                }],
                parameters: vec![plugins::ModelParameterValue {
                    id: "thinking".to_owned(),
                    value: plugins::ParameterValue::Choice("high".to_owned()),
                }],
                overlay: Some(plugins::RequestOverlay {
                    edits: vec![plugins::RequestEdit::AppendLastUser("tail".to_owned())],
                    tools: Some(plugins::RequestToolSet::Only(vec!["read".to_owned()])),
                    drop_tool_messages: true,
                }),
            }),
        );
        let request = ModelRequestV15 {
            session_id: "session-1".to_owned(),
            run_id: "run-1".to_owned(),
            request_id: "request-1".to_owned(),
            turn: 2,
            build: 3,
            attempt: 1,
            provider_attempt: 4,
            trigger: RequestTriggerV15::AfterTool,
            rebuild_reason: Some(RebuildReasonV15::ContextOverflow),
            scope: ToolScope::Main,
            source: RunSource::User,
            model_id: "model-1".to_owned(),
            budget: layout_request(ToolScope::Main).budget,
            messages: vec![RequestMessageInfoV15 {
                id: "m1".to_owned(),
                role: RequestRoleV15::User,
                origin: MessageOriginV15::Conversation,
                source_plugin: None,
                text_chars: 12,
                tool_names: vec!["read".to_owned()],
                plugin_context: vec!["ctx".to_owned()],
            }],
            tools: vec![RequestToolInfoV15 {
                name: "read".to_owned(),
                description_chars: 30,
            }],
        };
        let extension = invoke_before_model_request_with_runtime(
            "example.v15-invoke",
            request,
            &[snapshot.clone()],
            &runtime,
            "zh-CN",
            &CancellationToken::new(),
        )
        .await
        .expect("extension");
        assert_eq!(extension.contexts[0].position, ContextPositionV15::PreMessages);
        assert_eq!(
            extension.parameters[0].value,
            ParameterValueV15::Choice("high".to_owned())
        );
        assert_eq!(
            extension.overlay,
            Some(RequestOverlayV15 {
                edits: vec![RequestEditV15::AppendLastUser("tail".to_owned())],
                tools: Some(RequestToolSetV15::Only(vec!["read".to_owned()])),
                drop_tool_messages: true,
            })
        );
        let model_calls = runtime.before_model_request_calls();
        assert_eq!(model_calls.len(), 1);
        assert_eq!(model_calls[0].1.locale, "zh-CN");
        assert_eq!(model_calls[0].1.scope, plugins::RunScope::Main);
        assert_eq!(model_calls[0].1.trigger, plugins::RequestTrigger::AfterTool);
        assert_eq!(
            model_calls[0].1.rebuild_reason,
            Some(plugins::RebuildReason::ContextOverflow)
        );
        assert_eq!(model_calls[0].1.messages[0].id, "m1");
        assert_eq!(model_calls[0].1.tools[0].name, "read");

        runtime.push_before_model_request(
            "example.v15-invoke",
            ModelRequestResponse::Error(PluginErrorCode::Timeout),
        );
        let error = invoke_before_model_request_with_runtime(
            "example.v15-invoke",
            ModelRequestV15 {
                session_id: "session-1".to_owned(),
                run_id: "run-1".to_owned(),
                request_id: "request-1".to_owned(),
                turn: 0,
                build: 0,
                attempt: 0,
                provider_attempt: 0,
                trigger: RequestTriggerV15::Initial,
                rebuild_reason: None,
                scope: ToolScope::Main,
                source: RunSource::User,
                model_id: "model-1".to_owned(),
                budget: layout_request(ToolScope::Main).budget,
                messages: Vec::new(),
                tools: Vec::new(),
            },
            &[snapshot.clone()],
            &runtime,
            "en",
            &CancellationToken::new(),
        )
        .await
        .expect_err("blocked");
        assert!(matches!(
            error,
            AgentError::PluginBlocked { ref plugin_id, ref plugin_name }
                if plugin_id.as_str() == "example.v15-invoke"
                    && plugin_name == "example.v15-invoke"
        ));

        runtime.push_stream_gate(
            "example.v15-invoke",
            StreamDecisionResponse::Decision(plugins::StreamDecision::Retry(
                plugins::RetryDirective {
                    reason: "retry".to_owned(),
                    contexts: vec![plugins::ContextBlock {
                        id: "retry-ctx".to_owned(),
                        position: plugins::ContextPosition::SystemSuffix,
                        label: "Retry".to_owned(),
                        text: "again".to_owned(),
                    }],
                    parameters: vec![plugins::ModelParameterValue {
                        id: "max_output_tokens".to_owned(),
                        value: plugins::ParameterValue::Integer(2048),
                    }],
                    overlay: None,
                    fallback_on_error: plugins::RetryErrorFallback::Abort,
                },
            )),
        );
        let event = StreamEventV15 {
            session_id: "session-1".to_owned(),
            run_id: "run-1".to_owned(),
            request_id: "request-1".to_owned(),
            turn: 1,
            build: 2,
            attempt: 3,
            provider_attempt: 4,
            held_parts: vec![StreamPartV15 {
                block_id: "b1".to_owned(),
                channel: StreamChannelV15::Answer,
                text: "hello".to_owned(),
            }],
            new_parts: vec![StreamPartV15 {
                block_id: "b2".to_owned(),
                channel: StreamChannelV15::Thinking,
                text: "hmm".to_owned(),
            }],
            hold_limit: 64,
            contains_tool_call: true,
            is_final: false,
        };
        let decision = invoke_stream_gate_with_runtime(
            "example.v15-invoke",
            event,
            &[snapshot.clone()],
            &runtime,
            &CancellationToken::new(),
        )
        .await
        .expect("decision");
        match decision {
            StreamDecisionV15::Retry(directive) => {
                assert_eq!(directive.reason, "retry");
                assert_eq!(
                    directive.fallback_on_error,
                    RetryErrorFallbackV15::Abort
                );
                assert_eq!(directive.contexts[0].position, ContextPositionV15::SystemSuffix);
                assert_eq!(
                    directive.parameters[0].value,
                    ParameterValueV15::Integer(2048)
                );
            }
            other => panic!("unexpected stream decision: {other:?}"),
        }
        let stream_calls = runtime.stream_gate_calls();
        assert_eq!(stream_calls[0].1.held_parts[0].channel, plugins::StreamChannel::Answer);
        assert_eq!(stream_calls[0].1.new_parts[0].channel, plugins::StreamChannel::Thinking);
        assert!(stream_calls[0].1.contains_tool_call);

        runtime.push_after_tool_result(
            "example.v15-invoke",
            ToolResultResponse::Decision(plugins::ToolResultDecision::Replace(
                "clean".to_owned(),
            )),
        );
        let tool_input = ToolResultInputV15 {
            session_id: "session-1".to_owned(),
            run_id: "run-1".to_owned(),
            turn: 2,
            call_id: "call-1".to_owned(),
            tool_name: "read".to_owned(),
            arguments_json: "{}".to_owned(),
            arguments_truncated: false,
            output_text: "raw".to_owned(),
            output_truncated: true,
            is_error: false,
        };
        let tool_decision = invoke_after_tool_result_with_runtime(
            "example.v15-invoke",
            tool_input,
            &[snapshot.clone()],
            &runtime,
            &CancellationToken::new(),
        )
        .await
        .expect("tool decision");
        assert_eq!(tool_decision, ToolResultDecisionV15::Replace("clean".to_owned()));
        let tool_calls = runtime.after_tool_result_calls();
        assert_eq!(tool_calls[0].1.call_id, "call-1");
        assert_eq!(tool_calls[0].1.output_truncated, true);

        let skip_snapshot = make_v1_5_snapshot(
            "example.v15-skip-tool",
            &assistant_manifest_v1_5(
                "example.v15-skip-tool",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.tool_results]\nscopes = [\"main\"]\non_failure = \"skip\"\n",
            ),
            RegistryAssistant {
                tool_results: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        runtime.push_after_tool_result(
            "example.v15-skip-tool",
            ToolResultResponse::Error(PluginErrorCode::Trap),
        );
        let error = invoke_after_tool_result_with_runtime(
            "example.v15-skip-tool",
            ToolResultInputV15 {
                session_id: "session-1".to_owned(),
                run_id: "run-1".to_owned(),
                turn: 0,
                call_id: "call-2".to_owned(),
                tool_name: "read".to_owned(),
                arguments_json: "{}".to_owned(),
                arguments_truncated: false,
                output_text: "raw".to_owned(),
                output_truncated: false,
                is_error: false,
            },
            &[skip_snapshot],
            &runtime,
            &CancellationToken::new(),
        )
        .await
        .expect_err("skipped failure");
        assert_eq!(error, AgentError::RunFailed);
    }

    #[test]
    fn wit_1_5_conversions_preserve_fields_in_both_directions() {
        let budget = PromptBudgetV15 {
            total_chars: 1,
            fixed_chars: 2,
            available_chars: 3,
            plugin_cap_chars: 4,
            replace_cap_chars: 5,
            model_context_tokens: 6,
            output_reserve_tokens: 7,
            conversation_tokens: 8,
            system_token_budget: 9,
        };
        assert_eq!(
            prompt_budget_to_plugins(&budget),
            plugins::PromptBudget {
                total_chars: 1,
                fixed_chars: 2,
                available_chars: 3,
                plugin_cap_chars: 4,
                replace_cap_chars: 5,
                model_context_tokens: 6,
                output_reserve_tokens: 7,
                conversation_tokens: 8,
                system_token_budget: 9,
            }
        );
        assert_eq!(
            prompt_block_info_to_plugins(&PromptBlockInfoV15 {
                block: HostPromptBlockV15::SubAgent,
                chars: 11,
                optional: true,
            }),
            plugins::PromptBlockInfo {
                block: plugins::HostPromptBlock::SubAgent,
                chars: 11,
                optional: true,
            }
        );
        let model_request = ModelRequestV15 {
            session_id: "s".to_owned(),
            run_id: "r".to_owned(),
            request_id: "q".to_owned(),
            turn: 1,
            build: 2,
            attempt: 3,
            provider_attempt: 4,
            trigger: RequestTriggerV15::Rebuilt,
            rebuild_reason: Some(RebuildReasonV15::Steer),
            scope: ToolScope::Child,
            source: RunSource::Automation {
                task_id: "task".to_owned(),
                run_id: "run".to_owned(),
            },
            model_id: "m".to_owned(),
            budget: budget.clone(),
            messages: vec![RequestMessageInfoV15 {
                id: "m1".to_owned(),
                role: RequestRoleV15::Tool,
                origin: MessageOriginV15::PluginInserted,
                source_plugin: Some("p".to_owned()),
                text_chars: 5,
                tool_names: vec!["t".to_owned()],
                plugin_context: vec!["c".to_owned()],
            }],
            tools: vec![RequestToolInfoV15 {
                name: "tool".to_owned(),
                description_chars: 7,
            }],
        };
        let converted_request =
            model_request_to_plugins(&model_request, plugins::RunScope::Child, "zh-CN");
        assert_eq!(converted_request.locale, "zh-CN");
        assert_eq!(converted_request.scope, plugins::RunScope::Child);
        assert_eq!(converted_request.source, plugins::RunSource::Automation);
        assert_eq!(converted_request.trigger, plugins::RequestTrigger::Rebuilt);
        assert_eq!(
            converted_request.rebuild_reason,
            Some(plugins::RebuildReason::Steer)
        );
        assert_eq!(converted_request.messages[0].role, plugins::RequestRole::Tool);
        assert_eq!(
            converted_request.messages[0].origin,
            plugins::MessageOrigin::PluginInserted
        );
        assert_eq!(converted_request.tools[0].description_chars, 7);
        assert_eq!(converted_request.budget, prompt_budget_to_plugins(&budget));

        let stream_event = StreamEventV15 {
            session_id: "s".to_owned(),
            run_id: "r".to_owned(),
            request_id: "q".to_owned(),
            turn: 1,
            build: 2,
            attempt: 3,
            provider_attempt: 4,
            held_parts: vec![StreamPartV15 {
                block_id: "b".to_owned(),
                channel: StreamChannelV15::Thinking,
                text: "x".to_owned(),
            }],
            new_parts: vec![StreamPartV15 {
                block_id: "b2".to_owned(),
                channel: StreamChannelV15::Answer,
                text: "y".to_owned(),
            }],
            hold_limit: 9,
            contains_tool_call: true,
            is_final: true,
        };
        let converted_event = stream_event_to_plugins(&stream_event);
        assert_eq!(converted_event.held_parts[0].channel, plugins::StreamChannel::Thinking);
        assert_eq!(converted_event.new_parts[0].channel, plugins::StreamChannel::Answer);
        assert_eq!(converted_event.hold_limit, 9);
        assert!(converted_event.contains_tool_call);
        assert!(converted_event.is_final);

        let tool_input = ToolResultInputV15 {
            session_id: "s".to_owned(),
            run_id: "r".to_owned(),
            turn: 1,
            call_id: "c".to_owned(),
            tool_name: "t".to_owned(),
            arguments_json: "{}".to_owned(),
            arguments_truncated: true,
            output_text: "out".to_owned(),
            output_truncated: true,
            is_error: true,
        };
        let converted_tool_input = tool_result_input_to_plugins(&tool_input);
        assert_eq!(converted_tool_input.call_id, "c");
        assert_eq!(converted_tool_input.tool_name, "t");
        assert!(converted_tool_input.arguments_truncated);
        assert!(converted_tool_input.output_truncated);
        assert!(converted_tool_input.is_error);

        assert_eq!(
            host_prompt_block_from_plugins(plugins::HostPromptBlock::GlobalMemory),
            HostPromptBlockV15::GlobalMemory
        );
        let section = prompt_section_from_plugins(plugins::PromptSectionV15 {
            name: "sec".to_owned(),
            placement: plugins::SectionPlacementV15::At(plugins::BlockAnchor {
                block: plugins::HostPromptBlock::Plan,
                position: plugins::AnchorPosition::Before,
            }),
            order: -2,
            text: "body".to_owned(),
            interpolate: true,
        });
        assert_eq!(
            section.placement,
            SectionPlacementV15::At(BlockAnchorV15 {
                block: HostPromptBlockV15::Plan,
                position: AnchorPositionV15::Before,
            })
        );
        assert_eq!(section.name, "sec");
        assert_eq!(section.order, -2);
        assert!(section.interpolate);

        let extension = request_extension_from_plugins(plugins::RequestExtension {
            contexts: vec![plugins::ContextBlock {
                id: "c1".to_owned(),
                position: plugins::ContextPosition::PostMessages,
                label: "L".to_owned(),
                text: "T".to_owned(),
            }],
            parameters: vec![
                plugins::ModelParameterValue {
                    id: "p1".to_owned(),
                    value: plugins::ParameterValue::Boolean(true),
                },
                plugins::ModelParameterValue {
                    id: "p2".to_owned(),
                    value: plugins::ParameterValue::Number(1.5),
                },
                plugins::ModelParameterValue {
                    id: "p3".to_owned(),
                    value: plugins::ParameterValue::Text("text".to_owned()),
                },
            ],
            overlay: Some(plugins::RequestOverlay {
                edits: vec![
                    plugins::RequestEdit::RemoveMessage("m1".to_owned()),
                    plugins::RequestEdit::ReplaceText(plugins::MessageTextEdit {
                        id: "m2".to_owned(),
                        text: "new".to_owned(),
                    }),
                    plugins::RequestEdit::AppendText(plugins::MessageAppend {
                        id: "m3".to_owned(),
                        text: "more".to_owned(),
                    }),
                    plugins::RequestEdit::AppendLastUser("last".to_owned()),
                    plugins::RequestEdit::InsertMessages(plugins::RequestInsert {
                        position: plugins::InsertPosition::After("m4".to_owned()),
                        messages: vec![plugins::RequestMessage {
                            role: plugins::InsertRole::Assistant,
                            text: "inserted".to_owned(),
                        }],
                    }),
                ],
                tools: Some(plugins::RequestToolSet::None),
                drop_tool_messages: true,
            }),
        });
        assert_eq!(extension.contexts[0].position, ContextPositionV15::PostMessages);
        assert_eq!(
            extension.parameters[0].value,
            ParameterValueV15::Boolean(true)
        );
        assert_eq!(
            extension.parameters[1].value,
            ParameterValueV15::Number(1.5)
        );
        assert_eq!(
            extension.parameters[2].value,
            ParameterValueV15::Text("text".to_owned())
        );
        let overlay = extension.overlay.expect("overlay");
        assert_eq!(
            overlay.edits[0],
            RequestEditV15::RemoveMessage("m1".to_owned())
        );
        assert_eq!(
            overlay.edits[1],
            RequestEditV15::ReplaceText(MessageTextEditV15 {
                id: "m2".to_owned(),
                text: "new".to_owned(),
            })
        );
        assert_eq!(
            overlay.edits[2],
            RequestEditV15::AppendText(MessageAppendV15 {
                id: "m3".to_owned(),
                text: "more".to_owned(),
            })
        );
        assert_eq!(overlay.edits[3], RequestEditV15::AppendLastUser("last".to_owned()));
        assert_eq!(
            overlay.edits[4],
            RequestEditV15::InsertMessages(RequestInsertV15 {
                position: InsertPositionV15::After("m4".to_owned()),
                messages: vec![RequestMessageV15 {
                    role: InsertRoleV15::Assistant,
                    text: "inserted".to_owned(),
                }],
            })
        );
        assert_eq!(overlay.tools, Some(RequestToolSetV15::None));
        assert!(overlay.drop_tool_messages);

        let retry = stream_decision_from_plugins(plugins::StreamDecision::Retry(
            plugins::RetryDirective {
                reason: "again".to_owned(),
                contexts: Vec::new(),
                parameters: Vec::new(),
                overlay: None,
                fallback_on_error: plugins::RetryErrorFallback::ReplayBuffered,
            },
        ));
        assert!(matches!(
            retry,
            StreamDecisionV15::Retry(RetryDirectiveV15 {
                fallback_on_error: RetryErrorFallbackV15::ReplayBuffered,
                ..
            })
        ));
        assert_eq!(
            stream_decision_from_plugins(plugins::StreamDecision::Allow),
            StreamDecisionV15::Allow
        );
        assert_eq!(
            stream_decision_from_plugins(plugins::StreamDecision::Hold),
            StreamDecisionV15::Hold
        );
        assert_eq!(
            stream_decision_from_plugins(plugins::StreamDecision::Abort("stop".to_owned())),
            StreamDecisionV15::Abort("stop".to_owned())
        );
        assert_eq!(
            tool_result_decision_from_plugins(plugins::ToolResultDecision::Keep),
            ToolResultDecisionV15::Keep
        );
        assert_eq!(
            tool_result_decision_from_plugins(plugins::ToolResultDecision::Replace("new".to_owned())),
            ToolResultDecisionV15::Replace("new".to_owned())
        );

        let descriptor = model_parameter_descriptor_from_plugins(
            plugins::ModelParameterDescriptor {
                id: "thinking".to_owned(),
                kind: plugins::ModelParameterKind::Choice,
                choices: vec!["off".to_owned(), "high".to_owned()],
                minimum: None,
                maximum: None,
                default: Some(plugins::ParameterValue::Choice("off".to_owned())),
                description_key: "key".to_owned(),
            },
        );
        assert_eq!(descriptor.kind, ModelParameterKindV15::Choice);
        assert_eq!(descriptor.choices, vec!["off".to_owned(), "high".to_owned()]);
        assert_eq!(
            descriptor.default,
            Some(ParameterValueV15::Choice("off".to_owned()))
        );
        assert_eq!(descriptor.description_key, "key");

        let number_descriptor = model_parameter_descriptor_from_plugins(
            plugins::ModelParameterDescriptor {
                id: "temperature".to_owned(),
                kind: plugins::ModelParameterKind::Number,
                choices: Vec::new(),
                minimum: Some(0.0),
                maximum: Some(2.0),
                default: Some(plugins::ParameterValue::Number(1.0)),
                description_key: "number".to_owned(),
            },
        );
        assert_eq!(number_descriptor.kind, ModelParameterKindV15::Number);
        assert_eq!(number_descriptor.minimum, Some(0.0));
        assert_eq!(number_descriptor.maximum, Some(2.0));
        assert_eq!(
            number_descriptor.default,
            Some(ParameterValueV15::Number(1.0))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn prompt_layout_v1_5_applies_failure_policy_and_stage_budget() {
        let skip = make_v1_5_snapshot(
            "example.layout-skip",
            &assistant_manifest_v1_5(
                "example.layout-skip",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\non_failure = \"skip\"\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        let runtime = FakeRuntime::default();
        runtime.push_prompt_layout(
            "example.layout-skip",
            PromptLayoutResponse::Error(PluginErrorCode::Timeout),
        );
        let batch = prompt_layout_v1_5_with_runtime(
            &layout_request(ToolScope::Main),
            &[skip.clone()],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_millis(2_000),
        )
        .await
        .expect("skip");
        assert!(batch.contributions.is_empty());
        assert_eq!(batch.dropped.len(), 1);
        assert_eq!(batch.dropped[0].plugin.id, "example.layout-skip");
        assert_eq!(batch.dropped[0].reason, PromptDropReasonV15::Failed);
        assert_eq!(batch.dropped[0].detail.as_deref(), Some("plugins.timeout"));

        runtime.push_prompt_layout(
            "example.layout-skip",
            PromptLayoutResponse::Delayed(
                Duration::from_secs(1),
                plugins::PromptLayoutResult::default(),
            ),
        );
        let batch = prompt_layout_v1_5_with_runtime(
            &layout_request(ToolScope::Main),
            &[skip],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_millis(100),
        )
        .await
        .expect("stage timeout skip");
        assert!(batch.contributions.is_empty());
        assert_eq!(batch.dropped.len(), 1);
        assert_eq!(batch.dropped[0].reason, PromptDropReasonV15::Failed);
        assert_eq!(runtime.prompt_layout_calls()[1].2, Duration::from_millis(100));

        let block = make_v1_5_snapshot(
            "example.layout-block",
            &assistant_manifest_v1_5(
                "example.layout-block",
                ALL_PERMISSIONS_V15,
                "[contributions.assistant.sections]\nreplace_all = false\non_failure = \"block\"\nscopes = [\"main\"]\n",
            ),
            RegistryAssistant {
                sections: true,
                ..RegistryAssistant::default()
            },
            full_grants_v1_5(),
        );
        runtime.push_prompt_layout(
            "example.layout-block",
            PromptLayoutResponse::Error(PluginErrorCode::Trap),
        );
        let error = prompt_layout_v1_5_with_runtime(
            &layout_request(ToolScope::Main),
            &[block],
            &runtime,
            "en",
            &CancellationToken::new(),
            Duration::from_millis(2_000),
        )
        .await
        .expect_err("block");
        assert!(matches!(
            error,
            AgentError::PluginBlocked { ref plugin_id, ref plugin_name }
                if plugin_id.as_str() == "example.layout-block"
                    && plugin_name == "example.layout-block"
        ));
    }

    #[cfg(feature = "test-support")]
    mod harness_tests {
        use std::sync::Arc;
        use std::time::Duration;

        use agent::extensions::{AgentExtensions, TurnOutcome};
        use agent::{AgentError, ToolScope};
        use plugins::test_support::{
            interactive_v1_4_caps, interactive_v1_4_minimal, interactive_v1_4_package, package,
        };
        use plugins::PluginErrorCode;
        use types::{CancellationToken, RunId};

        use super::super::PluginAgentExtensions;
        use super::*;
        use crate::test_support::TestAppHarness;
        use crate::{SymbolId, WorkspacePath};

    #[tokio::test]
    async fn plugin_agent_extensions_runs_real_hooks_and_stays_available_while_main_busy() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let installed = harness
            .install_plugin_package(interactive_v1_4_package(&interactive_v1_4_minimal()))
            .await
            .expect("install");
        let plugin = installed.plugin().clone();
        let extensions = PluginAgentExtensions::new(Arc::downgrade(&handle.0));
        let prompt = extensions
            .prompt_sections(
                prompt_request("session-a", RunId::new(), ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect("prompt");
        assert_eq!(prompt.suffix.len(), 1);
        assert_eq!(prompt.suffix[0].plugin.id, "example.assistant");
        assert_eq!(prompt.suffix[0].text, "helper prompt");

        let outcome = extensions
            .before_turn(
                turn_input("hello", ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect("before turn");
        if let TurnOutcome::Rewritten { text, rewrites } = outcome {
            assert_eq!(text, "rewritten text");
            assert_eq!(rewrites.len(), 1);
            assert_eq!(rewrites[0].original, "hello");
        } else {
            panic!("expected rewrite");
        }
        let child = extensions
            .before_turn(
                turn_input("hello", ToolScope::Child),
                CancellationToken::new(),
            )
            .await
            .expect("child before turn");
        assert_eq!(child, TurnOutcome::Continue);

        let contexts = extensions
            .after_assistant(assistant_reply("reply"), CancellationToken::new())
            .await;
        assert_eq!(contexts.len(), 1);
        assert_eq!(contexts[0].text, "extra context");

        let canvas = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas");
        let symbol = SymbolId::parse("shot").expect("symbol");
        handle
            .test_reserve_running_action(&plugin, installed.generation(), &canvas, &symbol)
            .expect("reserve action");
        let busy = handle
            .0
            .plugins
            .assistant_invoke_tool(&plugin, "lookup", "{}", CancellationToken::new())
            .await
            .expect_err("busy tool");
        assert_eq!(busy.code(), PluginErrorCode::PluginBusy);
        let prompt_while_busy = tokio::time::timeout(
            Duration::from_secs(2),
            extensions.prompt_sections(
                prompt_request("session-b", RunId::new(), ToolScope::Main),
                CancellationToken::new(),
            ),
        )
        .await
        .expect("prompt timeout")
        .expect("prompt while busy");
        assert_eq!(prompt_while_busy.suffix.len(), 1);
        let rewrite_while_busy = tokio::time::timeout(
            Duration::from_secs(2),
            extensions.before_turn(
                turn_input("hello", ToolScope::Main),
                CancellationToken::new(),
            ),
        )
        .await
        .expect("before timeout")
        .expect("before while busy");
        assert!(!matches!(rewrite_while_busy, TurnOutcome::Continue));
        let contexts_while_busy = tokio::time::timeout(
            Duration::from_secs(2),
            extensions.after_assistant(assistant_reply("reply"), CancellationToken::new()),
        )
        .await
        .expect("after timeout");
        assert_eq!(contexts_while_busy.len(), 1);
        handle
            .test_release_running_action(&plugin, &canvas, &symbol)
            .expect("release action");
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn plugin_agent_extensions_maps_real_before_turn_block_failures() {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let manifest = assistant_manifest(
            "example.real-block",
            "assistant_input = true\n",
            "[contributions.assistant.before_turn]\nscopes = [\"main\"]\non_failure = \"block\"\n",
        );
        let package = package(&manifest, &interactive_v1_4_caps(), &[("en", "{}")]);
        harness
            .install_plugin_package(package)
            .await
            .expect("install");
        let extensions = PluginAgentExtensions::new(Arc::downgrade(&handle.0));
        let error = extensions
            .before_turn(
                turn_input("hello", ToolScope::Main),
                CancellationToken::new(),
            )
            .await
            .expect_err("blocked");
        if let AgentError::PluginRejected {
            plugin_id,
            plugin_name,
            reason,
        } = error
        {
            assert_eq!(plugin_id, "example.real-block");
            assert_eq!(plugin_name, "example.real-block");
            assert_eq!(
                reason,
                "Plugin example.real-block could not process this message"
            );
        } else {
            panic!("expected rejection");
        }
        harness.shutdown().await.expect("shutdown");
    }
    }
}

