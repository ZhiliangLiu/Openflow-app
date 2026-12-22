use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use std::time::Duration;

use agent::extensions::{
    mention_markers_preserved, AgentExtensions, AssistantReply, ContributedContext, DeliveryKind,
    PluginPrompt, PluginRewrite, PromptDrop, PromptDropReason, PromptPart, PromptSectionRequest,
    ReplyOutcome, ReplacePart, TurnInput, TurnOutcome,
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

fn replace_all_eligible(snapshot: &AssistantPluginSnapshot, scope: plugins::RunScope) -> bool {
    scope != plugins::RunScope::PromptHelp
        && snapshot
            .switches
            .enabled(plugins::AssistantContribution::ReplaceAll)
        && snapshot.grants.assistant_prompt_replace()
        && snapshot.contributions.sections().is_some_and(|sections| {
            sections.replace_all() && sections.scopes().contains(&scope)
        })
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
        AssistantReply, DeliveryKind, PluginRef, PromptDropReason, PromptInterpolator,
        PromptSectionRequest, ReplyOutcome, TurnInput, TurnOutcome,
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

    #[derive(Default)]
    struct FakeRuntime {
        prompt_sections_responses: Mutex<HashMap<String, VecDeque<PromptResponse>>>,
        prompt_section_calls: Mutex<Vec<(String, plugins::PromptRequest)>>,
        before_turn_responses: Mutex<HashMap<String, VecDeque<TurnResponse>>>,
        before_turn_calls: Mutex<Vec<(String, plugins::TurnInput)>>,
        after_assistant_responses: Mutex<HashMap<String, VecDeque<ReplyResponse>>>,
        after_assistant_calls: Mutex<Vec<(String, plugins::AssistantReply)>>,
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

