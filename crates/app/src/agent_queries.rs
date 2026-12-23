use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;
use std::sync::Weak;

use agent::{
    AgentMention, FrozenProjectContext, ImageReference, MentionSource, MessagePart,
    ModelResolveRequest, ModelResolver, ProjectAgentContext, SessionHandle, SessionMessageRole,
    SkillCatalog, SkillEntry, UserMessage, WorkspaceId,
};
use agent::plugin_audit::{PluginAuditEvent, PluginAuditStore};
use canvas::{CanvasNode, CanvasNodeData, MediaNodeKind};
use project_model::{
    Consumer, Diagnostic, ModelSchema, SearchForms, SearchMatcher, SearchQuery, SymbolId,
    SymbolScope, Target, parse_target, reference_effect, resolve, resolve_in_scope,
    scan_references,
};
use serde_json::{Value, json};
use types::CancellationToken;
use workspace::{EntryType, WorkspaceError, WorkspacePath};

use crate::adapters::model_resolver::SettingsModelResolver;
use crate::adapters::model_stream::provider_values_from_settings;
use crate::adapters::run_admission::AgentManager;
use crate::*;

fn read_plugin_audit_blob(store: &PluginAuditStore, sha256: &str) -> Option<String> {
    store
        .read_blob(sha256)
        .ok()
        .flatten()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

fn merge_retry_summary(summary: &mut SessionPluginAuditSummary, entry: PluginRetrySummaryView) {
    if let Some(existing) = summary.retries.iter_mut().find(|existing| {
        existing.request_id == entry.request_id
            && existing.attempt == entry.attempt
            && existing.plugin_id == entry.plugin_id
            && existing.reason == entry.reason
    }) {
        existing.extra_input_tokens = existing.extra_input_tokens.max(entry.extra_input_tokens);
        existing.extra_output_tokens = existing.extra_output_tokens.max(entry.extra_output_tokens);
        return;
    }
    summary.retries.push(entry);
}

impl AppHandle {
    pub async fn list_agent_sessions(&self) -> Result<Vec<SessionSummary>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.list_agent_sessions_in_runtime().await })
            .await
    }

    pub async fn delete_agent_session(&self, file: &SessionFile) -> Result<(), AppError> {
        let handle = self.clone();
        let file = file.clone();
        self.on_runtime(async move { handle.delete_agent_session_in_runtime(&file).await })
            .await
    }

    pub async fn list_skills(&self) -> Result<Vec<SkillEntry>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.list_skills_in_runtime().await })
            .await
    }

    pub async fn automations(&self) -> Result<Vec<Automation>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.automations_in_runtime().await })
            .await
    }

    pub async fn update_automation(
        &self,
        command: AutomationCommand,
    ) -> Result<Vec<Automation>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.update_automation_in_runtime(command).await })
            .await
    }

    pub async fn mention_candidates(&self, query: MentionQuery) -> Result<MentionPage, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.mention_candidates_in_runtime(query).await })
            .await
    }

    pub async fn resolve_mention(
        &self,
        candidate: MentionCandidateRef,
    ) -> Result<AgentMention, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.resolve_mention_in_runtime(candidate).await })
            .await
    }

    pub fn session_plugin_audit_summary(&self, session_id: &str) -> SessionPluginAuditSummary {
        let store = PluginAuditStore::new(self.0.data_directory.clone());
        let mut summary = SessionPluginAuditSummary {
            truncated: store.session_truncated(session_id),
            ..SessionPluginAuditSummary::default()
        };
        for record in store.read_events(session_id) {
            if record.truncated {
                summary.truncated = true;
            }
            match record.event {
                PluginAuditEvent::PluginRequestOverlay {
                    request_id,
                    build,
                    attempt,
                    plugin_id,
                    applied,
                    edits,
                    inserted_ids,
                    tools_before,
                    tools_after,
                    drop_tool_messages,
                    repairs,
                    base_sha256,
                    effective_sha256,
                    ..
                } => {
                    summary.overlays.push(PluginOverlayBadgeView {
                        request_id,
                        build,
                        attempt,
                        plugin_id,
                        applied,
                        edits_count: edits.len(),
                        inserted_count: inserted_ids.len(),
                        tools_before,
                        tools_after,
                        drop_tool_messages,
                        repairs,
                        base_sha256,
                        effective_sha256,
                    });
                }
                PluginAuditEvent::PluginRequestParams {
                    request_id,
                    plugin_id,
                    id,
                    requested_value,
                    effective_value,
                    clamped,
                    applied,
                    reason,
                    ..
                } => {
                    summary.param_adjustments.push(PluginParamAdjustmentView {
                        request_id,
                        plugin_id,
                        id,
                        requested_value,
                        effective_value,
                        clamped,
                        applied,
                        reason,
                    });
                }
                PluginAuditEvent::PluginToolResultRewrite {
                    tool_call_id,
                    plugin_id,
                    turn,
                    original_sha256,
                    rewritten_sha256,
                    ..
                } => {
                    let original_text = read_plugin_audit_blob(&store, &original_sha256);
                    let rewritten_text = read_plugin_audit_blob(&store, &rewritten_sha256);
                    summary.tool_rewrites.push(PluginToolRewriteView {
                        tool_call_id,
                        plugin_id,
                        turn,
                        original_sha256,
                        rewritten_sha256,
                        original_text,
                        rewritten_text,
                    });
                }
                PluginAuditEvent::PluginRetryAttempt {
                    request_id,
                    attempt,
                    plugin_id,
                    reason,
                    usage,
                    ..
                } => {
                    merge_retry_summary(
                        &mut summary,
                        PluginRetrySummaryView {
                            request_id,
                            attempt,
                            plugin_id,
                            reason,
                            extra_input_tokens: usage.input,
                            extra_output_tokens: usage.output,
                        },
                    );
                }
                PluginAuditEvent::PluginUsageExtra {
                    request_id,
                    attempt,
                    plugin_id,
                    reason,
                    usage,
                    ..
                } => {
                    merge_retry_summary(
                        &mut summary,
                        PluginRetrySummaryView {
                            request_id,
                            attempt,
                            plugin_id,
                            reason,
                            extra_input_tokens: usage.input,
                            extra_output_tokens: usage.output,
                        },
                    );
                }
                PluginAuditEvent::PluginRetryFallback {
                    request_id,
                    attempt,
                    plugin_id,
                    source_attempt,
                    outcome,
                    ..
                } => {
                    summary.replays.push(PluginReplayBadgeView {
                        request_id,
                        attempt,
                        plugin_id,
                        source_attempt,
                        outcome,
                    });
                }
                _ => {}
            }
        }
        summary.extra_input_tokens = summary
            .retries
            .iter()
            .fold(0u64, |total, retry| {
                total.saturating_add(retry.extra_input_tokens)
            });
        summary.extra_output_tokens = summary
            .retries
            .iter()
            .fold(0u64, |total, retry| {
                total.saturating_add(retry.extra_output_tokens)
            });
        summary
    }

    pub fn session_plugin_audit_blob(&self, sha256: &str) -> Option<String> {
        let store = PluginAuditStore::new(self.0.data_directory.clone());
        read_plugin_audit_blob(&store, sha256)
    }

    async fn list_agent_sessions_in_runtime(&self) -> Result<Vec<SessionSummary>, AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (_, _, workspace_id, _) = manager.ensure_current_project()?;
        Ok(manager.runtime().list_sessions(&workspace_id).await?)
    }

    async fn delete_agent_session_in_runtime(&self, file: &SessionFile) -> Result<(), AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (project_id, _, workspace_id, workspace) = manager.ensure_current_project()?;
        let sessions = manager.runtime().list_sessions(&workspace_id).await?;
        let Some(session) = sessions.iter().find(|session| &session.file == file) else {
            if manager
                .runtime()
                .discard_draft_session(&workspace_id, file)
                .await?
            {
                manager.close_session_by_file(project_id, file).await?;
                logging::info!(project_id = %project_id, "app.agent_session_deleted");
                return Ok(());
            }
            return Err(app_error("app.not_found"));
        };
        if session.running {
            return Err(app_error("app.session_running"));
        }
        if sessions.len() <= 1 {
            return Err(app_error("app.last_session"));
        }
        let session_id = session.session_id.clone();
        let (current_id, file_ops) = {
            let state = self.state();
            let project = state.project()?;
            if project.id != project_id {
                return Err(app_error("app.no_project"));
            }
            (project.id, Arc::clone(&project.file_ops))
        };
        let _file_ops = file_ops.lock().await;
        let (current_id_now, _) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, ())
        };
        if current_id_now != current_id {
            return Err(app_error("app.no_project"));
        }
        manager.close_session_by_file(project_id, file).await?;
        let path = WorkspacePath::parse(&format!(".openflow/sessions/{}", file.as_str()))?;
        let target = workspace.prepare_deletion(&path, false).await?;
        workspace.remove(target.confirmed_by_user()).await?;
        let _ = agent::plugin_audit::PluginAuditStore::new(self.0.data_directory.clone())
            .delete_session(session_id.as_str());
        logging::info!(project_id = %project_id, "app.agent_session_deleted");
        Ok(())
    }

    async fn list_skills_in_runtime(&self) -> Result<Vec<SkillEntry>, AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (_, _, workspace_id, _) = manager.ensure_current_project()?;
        let catalog = crate::adapters::skill_catalog::AppSkillCatalog::new(Arc::downgrade(&self.0));
        let resources = catalog
            .load(workspace_id, CancellationToken::new())
            .await
            .map_err(AppError::from)?;
        Ok(resources.skills)
    }

    async fn resolve_automation_protocol(&self, input: &mut AutomationInput) {
        if input.protocol.is_some() {
            return;
        }
        let values = provider_values_from_settings(self);
        let Ok(resolver) = SettingsModelResolver::from_settings(&values) else {
            return;
        };
        let request = ModelResolveRequest::new(input.provider_id.clone(), input.model_id.clone());
        if let Ok(selection) = resolver.resolve(request, CancellationToken::new()).await {
            input.protocol = Some(selection.protocol);
        }
    }

    async fn backfill_automation_protocols(&self, tasks: &mut [Automation]) {
        if !tasks.iter().any(|task| task.input.protocol.is_none()) {
            return;
        }
        let values = provider_values_from_settings(self);
        let Ok(resolver) = SettingsModelResolver::from_settings(&values) else {
            return;
        };
        for task in tasks {
            if task.input.protocol.is_some() {
                continue;
            }
            let request = ModelResolveRequest::new(
                task.input.provider_id.clone(),
                task.input.model_id.clone(),
            );
            if let Ok(selection) = resolver.resolve(request, CancellationToken::new()).await {
                task.input.protocol = Some(selection.protocol);
            }
        }
    }

    async fn automations_in_runtime(&self) -> Result<Vec<Automation>, AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (_, _, workspace_id, _) = manager.ensure_current_project()?;
        manager.start_automations().await?;
        let mut tasks = manager.runtime().automations(workspace_id).await?;
        self.backfill_automation_protocols(&mut tasks).await;
        Ok(tasks)
    }

    async fn update_automation_in_runtime(
        &self,
        mut command: AutomationCommand,
    ) -> Result<Vec<Automation>, AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (_, _, workspace_id, _) = manager.ensure_current_project()?;
        manager.start_automations().await?;
        if let AutomationCommand::Save { input, .. } = &mut command {
            self.resolve_automation_protocol(input).await;
        }
        let mut tasks = manager
            .runtime()
            .update_automation(workspace_id, command)
            .await?;
        self.backfill_automation_protocols(&mut tasks).await;
        Ok(tasks)
    }

    async fn mention_candidates_in_runtime(
        &self,
        query: MentionQuery,
    ) -> Result<MentionPage, AppError> {
        self.state().available()?;
        let limit = query.limit.unwrap_or(20).clamp(1, 50);
        let text = query
            .text
            .as_deref()
            .map(|value| value.trim().to_lowercase())
            .unwrap_or_default();
        match query.scope {
            MentionScope::ProjectCanvases => {
                self.mention_project_canvases(&text, limit, query.cursor.as_ref())
                    .await
            }
            MentionScope::CanvasFile { path } => {
                self.mention_canvas_file(&path, &text, limit, query.cursor.as_ref())
                    .await
            }
            MentionScope::Assets { directory } => {
                let parsed_cursor = query
                    .cursor
                    .as_ref()
                    .map(|cursor| AssetCursor(cursor.as_str().to_owned()));
                let request = AssetQuery {
                    text: if text.is_empty() {
                        None
                    } else {
                        Some(text.clone())
                    },
                    types: AssetTypeFilter::All,
                    sort: AssetSort::Name,
                    cursor: parsed_cursor,
                };
                let page = self.list_assets(&directory, request).await?;
                let items = page
                    .entries()
                    .iter()
                    .map(|entry| MentionCandidate {
                        reference: if entry.asset_type() == AssetType::Directory {
                            MentionCandidateRef::AssetDirectory {
                                path: entry.path().clone(),
                            }
                        } else {
                            MentionCandidateRef::AssetFile {
                                path: entry.path().clone(),
                            }
                        },
                        label: entry.name().to_owned(),
                        detail: entry.mime_type().map(str::to_owned),
                        data_type: Some(asset_data_type(entry.asset_type()).to_owned()),
                        available: entry.asset_type() != AssetType::Directory,
                        thumbnail: None,
                    })
                    .collect();
                let next = page
                    .next()
                    .map(|cursor| MentionCursor(cursor.as_str().to_owned()));
                Ok(MentionPage { items, next })
            }
            MentionScope::Templates => {
                let offset = parse_cursor(query.cursor.as_ref(), "templates", &text, 0)?;
                let templates = self.list_templates_in_runtime().await?;
                let search_query = SearchQuery::new(&text);
                let mut matcher = SearchMatcher::new();
                let filtered: Vec<_> = if search_query.is_empty() {
                    templates
                } else {
                    let mut matched = Vec::new();
                    for (index, entry) in templates.into_iter().enumerate() {
                        let id = entry.id().to_owned();
                        let forms = SearchForms::for_candidate(
                            entry.display_name(),
                            &[id.clone()],
                            &id,
                            Some(entry.description()),
                        );
                        if let Some(result) = matcher.match_forms(&forms, &search_query) {
                            matched.push((result.score(), index, entry));
                        }
                    }
                    matched.sort_by(|left, right| {
                        right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1))
                    });
                    matched.into_iter().map(|(_, _, entry)| entry).collect()
                };
                let items: Vec<_> = filtered
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|entry| MentionCandidate {
                        reference: MentionCandidateRef::Template {
                            id: entry.id().to_owned(),
                            kind: entry.kind(),
                            scope: entry.scope(),
                        },
                        label: format!("template:{}", entry.id()),
                        detail: Some(entry.display_name().to_owned()),
                        data_type: Some("TEMPLATE".to_owned()),
                        available: true,
                        thumbnail: None,
                    })
                    .collect();
                let next_offset = offset.saturating_add(items.len());
                let next = if next_offset < filtered.len() {
                    Some(make_cursor("templates", &text, 0, next_offset))
                } else {
                    None
                };
                Ok(MentionPage { items, next })
            }
        }
    }

    async fn mention_project_canvases(
        &self,
        text: &str,
        limit: usize,
        cursor: Option<&MentionCursor>,
    ) -> Result<MentionPage, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let revision = semantic.snapshot().version();
        let offset = parse_cursor(cursor, "canvases", text, revision)?;
        let search_query = SearchQuery::new(text);
        let mut matcher = SearchMatcher::new();
        let mut canvases = Vec::new();
        let root = WorkspacePath::parse("canvases")?;
        let mut directories = vec![root];
        let mut inspected = 0usize;
        'scan: while let Some(directory) = directories.pop() {
            if inspected >= 2000 {
                break;
            }
            let entries = match workspace.list(&directory).await {
                Ok(entries) => entries,
                Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
                Err(_) => continue,
            };
            for entry in entries {
                if inspected >= 2000 {
                    break 'scan;
                }
                inspected += 1;
                if entry.entry_type() == EntryType::Directory {
                    directories.push(entry.path().clone());
                    continue;
                }
                let path = entry.path().clone();
                if !path.as_str().to_ascii_lowercase().ends_with(".json") {
                    continue;
                }
                if !search_query.is_empty() {
                    let path_text = path.as_str();
                    let file_name = path_text.rsplit('/').next().unwrap_or(path_text);
                    let forms = SearchForms::for_candidate(
                        file_name,
                        &[path_text.to_owned()],
                        "",
                        Some(path_text),
                    );
                    if matcher.match_forms(&forms, &search_query).is_none() {
                        continue;
                    }
                }
                let Ok(snapshot) = workspace
                    .read_limited(&path, 2 * 1024 * 1024, &CancellationToken::new())
                    .await
                else {
                    continue;
                };
                let (bytes, _) = snapshot.into_parts();
                if canvas::CanvasDocument::parse(&bytes).is_err() {
                    continue;
                }
                canvases.push(path);
            }
        }
        canvases.sort_by(|left, right| {
            let left = left.as_str().to_lowercase();
            let right = right.as_str().to_lowercase();
            left.cmp(&right)
        });
        let items = canvases
            .iter()
            .skip(offset)
            .take(limit)
            .map(|path| MentionCandidate {
                reference: MentionCandidateRef::CanvasFile { path: path.clone() },
                label: path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(path.as_str())
                    .chars()
                    .take(255)
                    .collect(),
                detail: Some(path.as_str().to_owned()),
                data_type: Some("CANVAS".to_owned()),
                available: true,
                thumbnail: None,
            })
            .collect::<Vec<_>>();
        let next_offset = offset.saturating_add(items.len());
        let next = if next_offset < canvases.len() {
            Some(make_cursor("canvases", text, revision, next_offset))
        } else {
            None
        };
        Ok(MentionPage { items, next })
    }

    async fn mention_canvas_file(
        &self,
        path: &WorkspacePath,
        text: &str,
        limit: usize,
        cursor: Option<&MentionCursor>,
    ) -> Result<MentionPage, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let content = workspace
            .read_limited(path, 2 * 1024 * 1024, &CancellationToken::new())
            .await
            .map_err(|_| app_error("app.not_found"))?;
        let (bytes, _) = content.into_parts();
        let document = canvas::CanvasDocument::parse(&bytes)
            .map_err(|_| app_error("agent.mention_invalid"))?;
        let revision = snapshot.version();
        let cursor_scope = format!("canvas:{}", path.as_str());
        let offset = parse_cursor(cursor, &cursor_scope, text, revision)?;
        let search_query = SearchQuery::new(text);
        let mut matcher = SearchMatcher::new();
        let canvas_scope = crate::semantic_canvas::canvas_scope(path)
            .ok_or_else(|| app_error("app.invalid_path"))?;
        let mut generation_rows: Vec<&project_model::SymbolRow> = snapshot
            .core()
            .rows_in_scope(&canvas_scope)
            .filter(|row| {
                row.category() == project_model::SymbolCategory::GenerationNode
                    && row.members().is_empty()
            })
            .collect();
        generation_rows.sort_by(|left, right| left.root().as_str().cmp(right.root().as_str()));
        let total = document.nodes().len() + generation_rows.len();
        let mut items = Vec::new();
        let mut scanned = offset;
        let end = offset.saturating_add(2000).min(total);
        for index in offset.min(end)..end {
            scanned += 1;
            let (node_id, label, type_name, data_type, available, thumbnail) =
                if let Some(node) = document.nodes().get(index) {
                    let label = semantic_node_label(&snapshot, node);
                    let (data_type, available, thumbnail) =
                        semantic_node_candidate(&snapshot, node);
                    (
                        node.id().clone(),
                        label,
                        semantic_node_type_name(node).to_owned(),
                        data_type.to_owned(),
                        available,
                        thumbnail,
                    )
                } else {
                    let row_index = index.saturating_sub(document.nodes().len());
                    let Some(row) = generation_rows.get(row_index).copied() else {
                        continue;
                    };
                    let node_id = NodeId::parse(row.root().as_str())
                        .map_err(|_| app_error("agent.mention_invalid"))?;
                    (
                        node_id,
                        row.display_name().chars().take(255).collect::<String>(),
                        "generation".to_owned(),
                        "REFERENCE".to_owned(),
                        true,
                        None,
                    )
                };
            if !search_query.is_empty() {
                let node_id_text = node_id.as_str().to_owned();
                let forms = SearchForms::for_candidate(&label, &[node_id_text], "", None);
                if matcher.match_forms(&forms, &search_query).is_none() {
                    continue;
                }
            }
            items.push(MentionCandidate {
                reference: MentionCandidateRef::CanvasOutput {
                    canvas: path.clone(),
                    node: node_id,
                    output_id: None,
                },
                label,
                detail: Some(type_name),
                data_type: Some(data_type),
                available,
                thumbnail,
            });
            if items.len() >= limit {
                break;
            }
        }
        let next = if scanned < total {
            Some(make_cursor(&cursor_scope, text, revision, scanned))
        } else {
            None
        };
        Ok(MentionPage { items, next })
    }

    async fn resolve_mention_in_runtime(
        &self,
        candidate: MentionCandidateRef,
    ) -> Result<AgentMention, AppError> {
        match candidate {
            MentionCandidateRef::CanvasFile { .. } | MentionCandidateRef::AssetDirectory { .. } => {
                Err(agent::AgentError::MentionInvalid.into())
            }
            MentionCandidateRef::CanvasOutput {
                canvas,
                node,
                output_id,
            } => {
                self.resolve_canvas_mention(&canvas, &node, output_id.as_deref())
                    .await
            }
            MentionCandidateRef::AssetFile { path } => self.resolve_asset_mention(&path).await,
            MentionCandidateRef::Template { id, .. } => self.resolve_template_mention(&id).await,
        }
    }

    async fn resolve_template_mention(&self, id: &str) -> Result<AgentMention, AppError> {
        let document = self.read_template_in_runtime(id).await?;
        let entry = document.entry();
        Ok(AgentMention {
            id: uuid::Uuid::new_v4().to_string(),
            label: format!("template:{}", entry.id()),
            source: MentionSource::Template {
                id: entry.id().to_owned(),
                template_kind: entry.kind().as_str().to_owned(),
            },
            data_type: "STRING".to_owned(),
            value: Value::String(document.body().to_owned()),
        })
    }

    async fn resolve_canvas_mention(
        &self,
        canvas_path: &WorkspacePath,
        node_id: &NodeId,
        output_id: Option<&str>,
    ) -> Result<AgentMention, AppError> {
        if output_id.is_some() {
            return Err(app_error("app.node_input_missing"));
        }
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let content = workspace
            .read(canvas_path, &CancellationToken::new())
            .await
            .map_err(|_| app_error("app.not_found"))?;
        let (bytes, _) = content.into_parts();
        let document = canvas::CanvasDocument::parse(&bytes)
            .map_err(|_| app_error("agent.mention_invalid"))?;
        let canvas_name = canvas_path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or(canvas_path.as_str())
            .trim_end_matches(".json")
            .chars()
            .take(255)
            .collect::<String>();
        if let Some(node) = document.nodes().iter().find(|node| node.id() == node_id) {
            let name = semantic_node_label(&snapshot, node);
            let source = MentionSource::Canvas {
                canvas_id: canvas_path.as_str().to_owned(),
                canvas_name,
                node_id: node.id().as_str().to_owned(),
                node_name: name.clone(),
                output_id: None,
                output_name: None,
            };
            let (data_type, _, _) = semantic_node_candidate(&snapshot, node);
            let value = semantic_node_value(&snapshot, node)?;
            return Ok(AgentMention {
                id: uuid::Uuid::new_v4().to_string(),
                label: name.chars().take(500).collect(),
                source,
                data_type: data_type.to_owned(),
                value,
            });
        }
        let scope = crate::semantic_canvas::canvas_scope(canvas_path)
            .ok_or_else(|| app_error("app.invalid_path"))?;
        let symbol = SymbolId::parse(node_id.as_str()).map_err(|_| app_error("app.not_found"))?;
        let row = snapshot
            .core()
            .row_in_scope(&scope, symbol.as_str())
            .filter(|row| {
                row.category() == project_model::SymbolCategory::GenerationNode
                    && row.root() == &symbol
                    && row.members().is_empty()
            })
            .ok_or_else(|| app_error("app.not_found"))?;
        let name = row.display_name().chars().take(500).collect::<String>();
        let source = MentionSource::Canvas {
            canvas_id: canvas_path.as_str().to_owned(),
            canvas_name,
            node_id: node_id.as_str().to_owned(),
            node_name: name.clone(),
            output_id: None,
            output_name: None,
        };
        Ok(AgentMention {
            id: uuid::Uuid::new_v4().to_string(),
            label: name,
            source,
            data_type: "REFERENCE".to_owned(),
            value: Value::String(row.address().to_owned()),
        })
    }

    async fn resolve_asset_mention(&self, path: &AssetPath) -> Result<AgentMention, AppError> {
        let source = self.asset_file_source(path).await?;
        if source.size() == 0 {
            return Err(agent::AgentError::MentionInvalid.into());
        }
        if source.size() > 100 * 1024 * 1024 {
            return Err(app_error("app.file_too_large"));
        }
        let data_type = if source.mime_type().starts_with("text/") {
            "STRING"
        } else {
            asset_data_type(asset_type_for_mime(source.mime_type()))
        };
        let name = path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or(path.as_str())
            .chars()
            .take(500)
            .collect::<String>();
        let workspace_path = path.workspace_path()?;
        let value = if data_type == "STRING" {
            let workspace = self.current_project()?.0;
            let snapshot = workspace
                .read_limited(&workspace_path, 400_000, &CancellationToken::new())
                .await?;
            let (bytes, _) = snapshot.into_parts();
            let text = String::from_utf8(bytes).map_err(|_| app_error("app.invalid_utf8"))?;
            if text.chars().count() > 100_000 {
                return Err(app_error("app.file_too_large"));
            }
            Value::String(text)
        } else {
            serde_json::json!({
                "url": workspace_path.as_str(),
                "mimeType": source.mime_type(),
            })
        };
        Ok(AgentMention {
            id: uuid::Uuid::new_v4().to_string(),
            label: name,
            source: MentionSource::Asset {
                path: path.as_str().to_owned(),
            },
            data_type: data_type.to_owned(),
            value,
        })
    }
}

fn semantic_node_label(_snapshot: &SemanticSnapshot, node: &CanvasNode) -> String {
    let text = match node.data() {
        CanvasNodeData::Media(media) => match media.label() {
            Some(label) => label.to_owned(),
            None if media.is_empty() => media.inferred_kind().as_str().to_owned(),
            None => media.src().to_owned(),
        },
        CanvasNodeData::Note(note) => note
            .text()
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("note")
            .to_owned(),
        CanvasNodeData::Previz(scene) => scene
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| scene.src().to_owned()),
        _ => "node".to_owned(),
    };
    text.chars().take(255).collect()
}

fn semantic_node_type_name(node: &CanvasNode) -> &'static str {
    match node.data() {
        CanvasNodeData::Media(_) => "media",
        CanvasNodeData::Note(_) => "note",
        CanvasNodeData::Previz(_) => "previz",
        _ => "node",
    }
}

fn semantic_node_candidate(
    _snapshot: &SemanticSnapshot,
    node: &CanvasNode,
) -> (&'static str, bool, Option<MentionThumbnail>) {
    match node.data() {
        CanvasNodeData::Media(media) if media.is_empty() => {
            let data_type = match media.inferred_kind() {
                MediaNodeKind::Image => "IMAGE",
                MediaNodeKind::Video => "VIDEO",
                MediaNodeKind::Audio => "AUDIO",
            };
            (data_type, false, None)
        }
        CanvasNodeData::Media(media) => {
            let (data_type, mime_type) = media_type(media.src());
            (
                data_type,
                true,
                Some(MentionThumbnail {
                    path: media.src().to_owned(),
                    mime_type: mime_type.to_owned(),
                }),
            )
        }
        CanvasNodeData::Note(note) => ("STRING", !note.text().trim().is_empty(), None),
        CanvasNodeData::Previz(scene) => (
            "FILE",
            true,
            Some(MentionThumbnail {
                path: scene.src().to_owned(),
                mime_type: "application/json".to_owned(),
            }),
        ),
        _ => ("NODE", true, None),
    }
}

fn semantic_node_value(_snapshot: &SemanticSnapshot, node: &CanvasNode) -> Result<Value, AppError> {
    match node.data() {
        CanvasNodeData::Media(media) if media.is_empty() => Err(app_error("app.not_found")),
        CanvasNodeData::Media(media) => {
            let (_, mime_type) = media_type(media.src());
            Ok(json!({
                "url": media.src(),
                "mimeType": mime_type,
            }))
        }
        CanvasNodeData::Note(note) => Ok(Value::String(note.text().to_owned())),
        CanvasNodeData::Previz(scene) => Ok(json!({
            "url": scene.src(),
            "mimeType": "application/json",
        })),
        _ => Ok(Value::Null),
    }
}

fn media_type(path: &str) -> (&'static str, &'static str) {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => ("IMAGE", "image/png"),
        "jpg" | "jpeg" => ("IMAGE", "image/jpeg"),
        "webp" => ("IMAGE", "image/webp"),
        "gif" => ("IMAGE", "image/gif"),
        "avif" => ("IMAGE", "image/avif"),
        "bmp" => ("IMAGE", "image/bmp"),
        "tiff" | "tif" => ("IMAGE", "image/tiff"),
        "mp4" => ("VIDEO", "video/mp4"),
        "webm" => ("VIDEO", "video/webm"),
        "mov" => ("VIDEO", "video/quicktime"),
        "ogv" => ("VIDEO", "video/ogg"),
        "mp3" => ("AUDIO", "audio/mpeg"),
        "wav" => ("AUDIO", "audio/wav"),
        "ogg" => ("AUDIO", "audio/ogg"),
        "weba" => ("AUDIO", "audio/webm"),
        "flac" => ("AUDIO", "audio/flac"),
        "aac" => ("AUDIO", "audio/aac"),
        "m4a" => ("AUDIO", "audio/mp4"),
        "opus" => ("AUDIO", "audio/opus"),
        "pcm" => ("AUDIO", "audio/pcm"),
        _ => ("FILE", "application/octet-stream"),
    }
}

fn parse_cursor(
    cursor: Option<&MentionCursor>,
    scope: &str,
    query: &str,
    revision: u64,
) -> Result<usize, AppError> {
    let Some(cursor) = cursor else {
        return Ok(0);
    };
    let value: Value =
        serde_json::from_str(cursor.as_str()).map_err(|_| app_error("app.stale_cursor"))?;
    let items = value
        .as_array()
        .ok_or_else(|| app_error("app.stale_cursor"))?;
    if items.len() != 4
        || items[0].as_str() != Some(scope)
        || items[1].as_str() != Some(query)
        || items[2].as_u64() != Some(revision)
    {
        return Err(app_error("app.stale_cursor"));
    }
    let offset = items[3]
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| app_error("app.stale_cursor"))?;
    Ok(offset)
}

fn make_cursor(scope: &str, query: &str, revision: u64, offset: usize) -> MentionCursor {
    MentionCursor(serde_json::json!([scope, query, revision, offset]).to_string())
}

fn asset_data_type(asset_type: AssetType) -> &'static str {
    match asset_type {
        AssetType::Image => "IMAGE",
        AssetType::Video => "VIDEO",
        AssetType::Audio => "AUDIO",
        AssetType::Document | AssetType::Model3d | AssetType::Other | AssetType::Directory => {
            "FILE"
        }
    }
}

fn asset_type_for_mime(mime: &str) -> AssetType {
    if mime.starts_with("image/") {
        AssetType::Image
    } else if mime.starts_with("video/") {
        AssetType::Video
    } else if mime.starts_with("audio/") {
        AssetType::Audio
    } else if mime.starts_with("text/") || mime.contains("json") || mime.contains("xml") {
        AssetType::Document
    } else {
        AssetType::Other
    }
}

pub(crate) const CHEAT_SHEET: &str = "V3: entities/*.xml, docs/*.md, canvases/<c>/{canvas.json,nodes,results}, .openflow/scratch/<s>, openflow.toml. @{id}; one <variant id=\"default\">. Global=entities/docs; a canvas sees global+own nodes only, never another canvas. semantic_query/semantic_rename take canvas; write with expectedRevision; fix diagnostics.";
const MAX_CARD_DESCRIPTION_BYTES: usize = 512;
const MAX_CARD_TEXT_BYTES: usize = 2_000;
const MAX_CARDS: usize = 20;

pub(crate) struct AppProjectAgentContext {
    handle: Weak<Shared>,
}

impl AppProjectAgentContext {
    pub(crate) fn new(handle: &AppHandle) -> Self {
        Self {
            handle: Arc::downgrade(&handle.0),
        }
    }
}

impl AppHandle {
    pub fn agent_project_context(&self) -> Arc<dyn ProjectAgentContext> {
        Arc::new(AppProjectAgentContext::new(self))
    }
}

impl ProjectAgentContext for AppProjectAgentContext {
    fn freeze<'a>(
        &'a self,
        session: SessionHandle,
        message: UserMessage,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Option<FrozenProjectContext>, agent::AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(agent::AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(None);
            };
            let expected_workspace = {
                let state = handle.state();
                let project = state.project().map_err(|_| agent::AgentError::ToolFailed)?;
                WorkspaceId::parse(&format!("project-{}", project.id))
                    .map_err(|_| agent::AgentError::ToolFailed)?
            };
            if session.workspace() != &expected_workspace {
                return Err(agent::AgentError::SessionNotFound);
            }
            if let Some(node_id) = session.file().prompt_help_node() {
                return crate::prompt_help::freeze_prompt_help_context(
                    &handle,
                    &session,
                    node_id,
                    message,
                    cancel,
                )
                .await;
            }
            let Ok(semantic) = handle.semantic_project() else {
                return Ok(None);
            };
            let snapshot = semantic.snapshot();
            let overview = project_overview_value(&snapshot);
            let mut cards = agent_cards(&snapshot, &message);
            annotate_media_cards(&handle, &mut cards).await;
            let images = frozen_images(&handle, &message).await;
            let epoch = format!(
                "{}:{}:{}",
                semantic.epoch().project().as_str(),
                semantic.epoch().session(),
                session.session_id().as_str()
            );
            Ok(Some(
                FrozenProjectContext::new(CHEAT_SHEET.to_owned(), overview, cards)
                    .with_epoch(epoch)
                    .with_images(images),
            ))
        })
    }

    fn finish_turn<'a>(
        &'a self,
        session: SessionHandle,
        run: types::RunId,
        message_id: String,
    ) -> PortFuture<'a, Result<(), agent::AgentError>> {
        Box::pin(async move {
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(());
            };
            let (epoch, expected_workspace) = {
                let state = handle.state();
                let Ok(project) = state.project() else {
                    return Ok(());
                };
                let Ok(workspace_id) = WorkspaceId::parse(&format!("project-{}", project.id))
                else {
                    return Ok(());
                };
                (project.semantic.epoch().clone(), workspace_id)
            };
            if session.workspace() != &expected_workspace {
                return Ok(());
            }
            let turn = AgentTurnKey::new(run, message_id);
            handle
                .finish_agent_turn(&epoch, &turn)
                .await
                .map_err(|_| agent::AgentError::ToolFailed)
        })
    }

    fn diagnose_reply<'a>(
        &'a self,
        session: SessionHandle,
        text: String,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Option<Value>, agent::AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(agent::AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Ok(None);
            };
            let (semantic, expected_workspace) = {
                let state = handle.state();
                let Ok(project) = state.project() else {
                    return Ok(None);
                };
                let Ok(workspace_id) = WorkspaceId::parse(&format!("project-{}", project.id))
                else {
                    return Ok(None);
                };
                (Arc::clone(&project.semantic), workspace_id)
            };
            if session.workspace() != &expected_workspace {
                return Ok(None);
            }
            let snapshot = semantic.snapshot();
            let diagnostics = reply_reference_diagnostics(&snapshot, &text);
            if diagnostics.is_empty() {
                return Ok(None);
            }
            Ok(Some(json!({
                "diagnostics": diagnostics_value(&diagnostics),
            })))
        })
    }
}

impl AppHandle {
    pub async fn agent_reply_diagnostics(
        &self,
        session: &SessionHandle,
        message_id: &str,
    ) -> Result<Vec<SemanticAgentDiagnostic>, AppError> {
        let handle = self.clone();
        let session = session.clone();
        let message_id = message_id.to_owned();
        self.on_runtime(async move {
            let manager = AgentManager::for_handle(&handle)?;
            let (_, _, workspace_id, _) = manager.ensure_current_project()?;
            if session.workspace() != &workspace_id {
                return Err(agent::AgentError::SessionNotFound.into());
            }
            let (snapshot, _stream) = manager.runtime().subscribe(&session).await?;
            let Some(message) = snapshot.messages.iter().find(|entry| {
                entry.id == message_id && entry.role == SessionMessageRole::Assistant
            }) else {
                return Err(app_error("app.not_found"));
            };
            let text = message_text(message);
            let semantic = handle.semantic_snapshot()?;
            Ok(reply_reference_diagnostics(&semantic, &text))
        })
        .await
    }

    pub fn session_auto_approves_sandboxed(&self, session: &SessionHandle) -> bool {
        AgentManager::for_handle(self)
            .is_ok_and(|manager| manager.runtime().sandboxed_commands_allowed(session))
    }

    pub fn revoke_sandboxed_auto_approval(&self, session: &SessionHandle) -> Result<(), AppError> {
        let manager = AgentManager::for_handle(self)?;
        manager.runtime().revoke_sandboxed_commands(session);
        Ok(())
    }
}

fn message_text(message: &SessionMessage) -> String {
    if !message.content.is_empty() {
        return message.content.clone();
    }
    message
        .parts
        .iter()
        .filter_map(|part| match part {
            MessagePart::Text { content, .. } => Some(content.as_str()),
            MessagePart::Thinking { .. } | MessagePart::Tool { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

pub(crate) fn project_overview_value(snapshot: &SemanticSnapshot) -> Value {
    let mut counts = BTreeMap::new();
    for row in snapshot.core().root_symbols() {
        let entry = counts
            .entry(row.category().as_str().to_owned())
            .or_insert(0u64);
        *entry += 1;
    }
    let overview = snapshot.manifest_overview();
    json!({
        "name": overview.name(),
        "description": overview.description().map(bounded_text),
        "counts": counts,
        "totalSymbols": snapshot.core().symbols().count(),
    })
}

pub(crate) async fn annotate_media_cards(handle: &AppHandle, cards: &mut [Value]) {
    let Ok((workspace, _)) = handle.semantic_workspace() else {
        return;
    };
    for card in cards.iter_mut() {
        let Some(path) = card.get("mediaPath").and_then(Value::as_str) else {
            continue;
        };
        let Ok(path) = WorkspacePath::parse(path) else {
            continue;
        };
        let missing = !matches!(workspace.stat(&path).await, Ok(Some(_)));
        if missing && let Some(object) = card.as_object_mut() {
            object.insert(
                "diagnostics".to_owned(),
                json!([{
                    "path": path.as_str(),
                    "revision": "",
                    "line": 1,
                    "column": 1,
                    "code": "project_model.ref.media_missing",
                    "message": "the media file is unavailable",
                    "severity": "error",
                    "range": Value::Null,
                    "pending": false,
                }]),
            );
        }
    }
}

pub(crate) async fn frozen_images(handle: &AppHandle, message: &UserMessage) -> Vec<ImageReference> {
    let Ok((workspace, _)) = handle.semantic_workspace() else {
        return Vec::new();
    };
    let mut images = Vec::new();
    for attachment in message
        .attachments
        .iter()
        .filter(|attachment| attachment.mime_type.starts_with("image/"))
    {
        let Ok(path) = WorkspacePath::parse(&attachment.path) else {
            continue;
        };
        let Ok(Some(info)) = workspace.stat(&path).await else {
            continue;
        };
        if info.entry_type() != EntryType::File || info.size() == 0 {
            continue;
        }
        let id = path
            .as_str()
            .rsplit('/')
            .next()
            .and_then(|name| name.split('.').next())
            .unwrap_or(path.as_str())
            .to_owned();
        images.push(ImageReference {
            id,
            path: path.as_str().to_owned(),
            source_path: attachment.name.clone(),
            mime_type: attachment.mime_type.clone(),
            bytes: info.size(),
            note: None,
        });
    }
    images
}

pub(crate) fn agent_cards(snapshot: &SemanticSnapshot, message: &UserMessage) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut cards = Vec::new();
    let mut text_budget = MAX_CARD_TEXT_BYTES;
    for (target, span) in message_targets(&message.content) {
        let key = target.as_str().to_owned();
        if !seen.insert(key) {
            continue;
        }
        let card = target_card(snapshot, &message.content, &target, &span);
        if !push_card(&mut cards, &mut text_budget, card) {
            break;
        }
    }
    for mention in &message.mentions {
        let (key, card) = mention_card(snapshot, mention);
        if !seen.insert(key) {
            continue;
        }
        if !push_card(&mut cards, &mut text_budget, card) {
            break;
        }
    }
    cards
}

fn push_card(cards: &mut Vec<Value>, text_budget: &mut usize, card: Value) -> bool {
    if cards.len() >= MAX_CARDS {
        return false;
    }
    let length = card
        .get("description")
        .and_then(Value::as_str)
        .map_or(0, str::len);
    if length > *text_budget && !cards.is_empty() {
        return false;
    }
    *text_budget = text_budget.saturating_sub(length);
    cards.push(card);
    true
}

fn message_targets(text: &str) -> Vec<(Target, Range<usize>)> {
    let range = 0..text.len();
    let code = code_ranges(text);
    let mut targets = Vec::new();
    for reference in scan_references(text, std::slice::from_ref(&range)) {
        if reference.error().is_some() {
            continue;
        }
        let span = reference.span();
        if code.iter().any(|range| range.contains(&span.start)) {
            continue;
        }
        let Ok(target) = parse_target(reference.text()) else {
            continue;
        };
        targets.push((canonicalize_target(&target), span));
    }
    targets
}

fn code_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut fence_start = None;
    let mut inline_start = None;
    let mut index = 0;
    while index < text.len() {
        if text[index..].starts_with("```") {
            match fence_start.take() {
                Some(start) => {
                    ranges.push(start..index.saturating_add(3));
                }
                None => fence_start = Some(index),
            }
            index = index.saturating_add(3);
            continue;
        }
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        if character == '`' && fence_start.is_none() {
            match inline_start.take() {
                Some(start) => {
                    ranges.push(start..index.saturating_add(character.len_utf8()));
                }
                None => inline_start = Some(index),
            }
        }
        index = index.saturating_add(character.len_utf8());
    }
    if let Some(start) = fence_start {
        ranges.push(start..text.len());
    }
    if let Some(start) = inline_start {
        ranges.push(start..text.len());
    }
    ranges
}

fn canonicalize_target(target: &Target) -> Target {
    let Some(root) = target.root() else {
        return target.clone();
    };
    let mut members = target.members().to_vec();
    if members.last().is_some_and(SymbolId::is_base_variant) {
        members.pop();
    }
    let canonical = Target::symbol(root.clone(), members);
    match target.selector() {
        Some(selector) => canonical.with_selector(selector),
        None => canonical,
    }
}

fn target_card(
    snapshot: &SemanticSnapshot,
    text: &str,
    target: &Target,
    span: &Range<usize>,
) -> Value {
    match resolve(snapshot.core(), target) {
        Ok(resolved) => {
            let effect = reference_effect(
                &resolved,
                target,
                Consumer::Chat,
                &ModelSchema::new("chat", "chat"),
            );
            let description = bounded_text(&reference_description(&resolved, &effect));
            json!({
                "name": resolved.display_name(),
                "id": resolved.address(),
                "category": resolved.category().as_str(),
                "address": target.as_braced(),
                "description": description,
                "mediaPath": resolved.media().map(|media| media.path()),
                "diagnostics": [],
            })
        }
        Err(diagnostic) => json!({
            "name": target.as_braced(),
            "id": Value::Null,
            "category": "unresolved",
            "address": target.as_braced(),
            "description": bounded_text(&diagnostic_message(&diagnostic)),
            "diagnostics": [diagnostic_json_at(text, span, &diagnostic)],
        }),
    }
}

fn reference_description(
    resolved: &project_model::ResolvedTarget,
    effect: &project_model::ReferenceEffect,
) -> String {
    if let Some(description) = resolved.description() {
        return description.to_owned();
    }
    if let Some(summary) = resolved.summary() {
        return summary.to_owned();
    }
    if let Some(output) = resolved.output_text() {
        return output.to_owned();
    }
    effect
        .fragments()
        .iter()
        .filter_map(|fragment| match fragment {
            project_model::EffectFragment::Text(text) => Some(text.as_str()),
            project_model::EffectFragment::DocumentBody { .. }
            | project_model::EffectFragment::Slot(_) => None,
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn mention_card(snapshot: &SemanticSnapshot, mention: &AgentMention) -> (String, Value) {
    let mention_scope = match &mention.source {
        MentionSource::Canvas { canvas_id, .. } => WorkspacePath::parse(canvas_id)
            .ok()
            .and_then(|path| crate::semantic_canvas::canvas_scope(&path))
            .unwrap_or(SymbolScope::Global),
        MentionSource::Asset { .. } | MentionSource::Template { .. } => SymbolScope::Global,
    };
    let (address, category) = match &mention.source {
        MentionSource::Canvas {
            canvas_id,
            node_id,
            output_id,
            ..
        } => {
            let address = match output_id {
                Some(output) => format!("canvas:{canvas_id}#{node_id}/{output}"),
                None => format!("canvas:{canvas_id}#{node_id}"),
            };
            (address, "canvas")
        }
        MentionSource::Asset { path } => (format!("media:{path}"), "media"),
        MentionSource::Template { id, .. } => (format!("template:{id}"), "template"),
    };
    let category = match mention.data_type.as_str() {
        "REFERENCE" => mention
            .value
            .as_str()
            .and_then(|value| parse_target(value).ok())
            .and_then(|target| resolve_in_scope(snapshot.core(), &mention_scope, &target).ok())
            .map_or("unresolved", |resolved| resolved.category().as_str()),
        _ => category,
    };
    let description = match &mention.source {
        MentionSource::Template { id, template_kind } => {
            format!("template {id} ({template_kind})")
        }
        _ => match &mention.value {
            Value::String(text) => bounded_text(text),
            Value::Null => String::new(),
            other => bounded_text(&other.to_string()),
        },
    };
    (
        address.clone(),
        json!({
            "name": mention.label,
            "id": address,
            "category": category,
            "address": address,
            "description": description,
            "diagnostics": [],
            "explicit": true,
        }),
    )
}

fn reply_reference_diagnostics(
    snapshot: &SemanticSnapshot,
    text: &str,
) -> Vec<SemanticAgentDiagnostic> {
    let range = 0..text.len();
    let code = code_ranges(text);
    let mut diagnostics = Vec::new();
    let mut seen = BTreeSet::new();
    for reference in scan_references(text, std::slice::from_ref(&range)) {
        let span = reference.span();
        if code.iter().any(|range| range.contains(&span.start)) {
            continue;
        }
        if let Some(error) = reference.error() {
            let (line, column) = line_column(text, span.start);
            let diagnostic = SemanticAgentDiagnostic::new(
                String::new(),
                String::new(),
                line,
                column,
                error.code().code().to_owned(),
                format!("invalid reference {}", reference.text()),
            )
            .with_byte_range(span.start, span.end)
            .with_severity("error");
            if seen.insert((diagnostic.code().to_owned(), span.start)) {
                diagnostics.push(diagnostic);
            }
            continue;
        }
        let Ok(target) = parse_target(reference.text()) else {
            continue;
        };
        let target = canonicalize_target(&target);
        if let Err(error) = resolve(snapshot.core(), &target)
            && seen.insert((error.code().as_str().to_owned(), span.start))
        {
            diagnostics.push(convert_diagnostic_at(text, span, &error));
        }
    }
    diagnostics
}

fn convert_diagnostic_at(
    text: &str,
    span: Range<usize>,
    diagnostic: &Diagnostic,
) -> SemanticAgentDiagnostic {
    let (line, column) = line_column(text, span.start);
    SemanticAgentDiagnostic::new(
        String::new(),
        String::new(),
        line,
        column,
        diagnostic.code().as_str().to_owned(),
        diagnostic_message(diagnostic),
    )
    .with_byte_range(span.start, span.end)
    .with_severity(diagnostic.severity().as_str())
}

fn diagnostic_json_at(text: &str, span: &Range<usize>, diagnostic: &Diagnostic) -> Value {
    let (line, column) = line_column(text, span.start);
    json!({
        "path": "",
        "revision": "",
        "line": line,
        "column": column,
        "code": diagnostic.code().as_str(),
        "message": diagnostic_message(diagnostic),
        "severity": diagnostic.severity().as_str(),
        "range": [span.start, span.end],
        "hint": crate::adapters::semantic_tools::scope_violation_hint(diagnostic.code().as_str()),
    })
}

fn diagnostics_value(diagnostics: &[SemanticAgentDiagnostic]) -> Value {
    Value::Array(
        diagnostics
            .iter()
            .map(|diagnostic| {
                json!({
                    "path": diagnostic.path(),
                    "revision": diagnostic.revision(),
                    "line": diagnostic.line(),
                    "column": diagnostic.column(),
                    "code": diagnostic.code(),
                    "message": diagnostic.message(),
                    "severity": diagnostic.severity(),
                    "range": diagnostic.byte_range().map(|(start, end)| json!([start, end])),
                    "pending": diagnostic.pending(),
                    "hint": crate::adapters::semantic_tools::scope_violation_hint(diagnostic.code()),
                })
            })
            .collect(),
    )
}

pub(crate) fn diagnostic_message(diagnostic: &Diagnostic) -> String {
    match (diagnostic.field(), diagnostic.expected()) {
        (Some(field), Some(expected)) => format!("field {field}: expected {expected}"),
        (Some(field), None) => format!("field {field}"),
        (None, Some(expected)) => format!("expected {expected}"),
        (None, None) => diagnostic.code().as_str().to_owned(),
    }
}

fn bounded_text(text: &str) -> String {
    let text = text.trim();
    if text.len() <= MAX_CARD_DESCRIPTION_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_CARD_DESCRIPTION_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let mut safe = offset.min(text.len());
    while safe > 0 && !text.is_char_boundary(safe) {
        safe -= 1;
    }
    let prefix = &text[..safe];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = prefix
        .rsplit('\n')
        .next()
        .map_or(1, |tail| tail.chars().count() + 1);
    (line, column)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use agent::plugin_audit::{
        AuditInsertedMessage, AuditOverlayEdit, AuditTokenUsage, PluginAuditEvent, PluginAuditStore,
    };

    use super::*;
    use crate::test_support::TestAppHarness;

    #[tokio::test]
    async fn session_plugin_audit_summary_collects_badges_and_blob_text() {
        let harness = TestAppHarness::start().await.expect("harness");
        let store = PluginAuditStore::new(harness.data_directory());
        let session_id = "session-audit";
        let original = store
            .store_blob(session_id, b"original tool output")
            .expect("original blob");
        let rewritten = store
            .store_blob(session_id, b"rewritten tool output")
            .expect("rewritten blob");
        store.append_event(
            session_id,
            Some("session-audit.jsonl"),
            None,
            &PluginAuditEvent::PluginRequestOverlay {
                request_id: "req-1".to_owned(),
                build: "build-1".to_owned(),
                attempt: 1,
                provider_attempt: 1,
                plugin_id: "example.assistant-v15".to_owned(),
                plugin_version: "1.5.0".to_owned(),
                submitted: true,
                applied: true,
                reason: None,
                edits: vec![AuditOverlayEdit {
                    message_id: "message-1".to_owned(),
                    field: "text".to_owned(),
                    original_sha256: None,
                    rewritten_sha256: None,
                    chars: 4,
                    truncated: false,
                }],
                inserted_ids: vec![AuditInsertedMessage {
                    id: "message-2".to_owned(),
                    role: "user".to_owned(),
                    sha256: "inserted".to_owned(),
                    chars: 3,
                    truncated: false,
                }],
                tools_before: vec!["lookup".to_owned()],
                tools_after: vec!["lookup".to_owned(), "extra".to_owned()],
                drop_tool_messages: true,
                repairs: vec!["orphan_tool_result".to_owned()],
                base_sha256: Some("base".to_owned()),
                effective_sha256: Some("effective".to_owned()),
            },
        );
        store.append_event(
            session_id,
            None,
            None,
            &PluginAuditEvent::PluginRequestParams {
                request_id: "req-1".to_owned(),
                build: "build-1".to_owned(),
                attempt: 1,
                provider_attempt: 1,
                plugin_id: "example.assistant-v15".to_owned(),
                plugin_version: "1.5.0".to_owned(),
                id: "thinking".to_owned(),
                requested_value: serde_json::json!("high"),
                effective_value: serde_json::json!("medium"),
                clamped: true,
                applied: true,
                reason: Some("clamped".to_owned()),
            },
        );
        store.append_event(
            session_id,
            None,
            None,
            &PluginAuditEvent::PluginToolResultRewrite {
                tool_call_id: "call-1".to_owned(),
                plugin_id: "example.assistant-v15".to_owned(),
                plugin_version: "1.5.0".to_owned(),
                turn: 2,
                original_sha256: original.sha256.clone(),
                rewritten_sha256: rewritten.sha256.clone(),
            },
        );
        store.append_event(
            session_id,
            None,
            None,
            &PluginAuditEvent::PluginRetryAttempt {
                request_id: "req-1".to_owned(),
                build: "build-1".to_owned(),
                attempt: 2,
                provider_attempt: 2,
                trigger: "stream_gate".to_owned(),
                plugin_id: "example.assistant-v15".to_owned(),
                reason: "retry_requested".to_owned(),
                discarded_sha256: None,
                parameters: serde_json::json!({}),
                contexts_sha256: None,
                overlay_sha256: None,
                usage: AuditTokenUsage {
                    input: 10,
                    output: 4,
                    cache_read: 0,
                    cache_write: 0,
                },
            },
        );
        store.append_event(
            session_id,
            None,
            None,
            &PluginAuditEvent::PluginUsageExtra {
                request_id: "req-1".to_owned(),
                build: "build-1".to_owned(),
                attempt: 2,
                plugin_id: "example.assistant-v15".to_owned(),
                reason: "retry_requested".to_owned(),
                usage: AuditTokenUsage {
                    input: 10,
                    output: 4,
                    cache_read: 0,
                    cache_write: 0,
                },
            },
        );
        store.append_event(
            session_id,
            None,
            None,
            &PluginAuditEvent::PluginRetryFallback {
                request_id: "req-1".to_owned(),
                build: "build-1".to_owned(),
                attempt: 2,
                provider_attempt: 3,
                plugin_id: "example.assistant-v15".to_owned(),
                outcome: "replayed".to_owned(),
                source_attempt: 1,
                replayed_sha256: None,
                usage_ref: None,
                reason: None,
            },
        );

        let handle = harness.handle();
        let summary = handle.session_plugin_audit_summary(session_id);
        assert_eq!(summary.overlays.len(), 1);
        assert_eq!(summary.overlays[0].request_id, "req-1");
        assert_eq!(summary.overlays[0].edits_count, 1);
        assert_eq!(summary.overlays[0].inserted_count, 1);
        assert!(summary.overlays[0].applied);
        assert_eq!(summary.overlays[0].tools_after.len(), 2);
        assert!(summary.overlays[0].drop_tool_messages);
        assert_eq!(summary.param_adjustments.len(), 1);
        assert_eq!(summary.param_adjustments[0].id, "thinking");
        assert!(summary.param_adjustments[0].clamped);
        assert_eq!(summary.tool_rewrites.len(), 1);
        assert_eq!(
            summary.tool_rewrites[0].original_text.as_deref(),
            Some("original tool output")
        );
        assert_eq!(
            summary.tool_rewrites[0].rewritten_text.as_deref(),
            Some("rewritten tool output")
        );
        assert_eq!(summary.retries.len(), 1);
        assert_eq!(summary.retries[0].extra_input_tokens, 10);
        assert_eq!(summary.retries[0].extra_output_tokens, 4);
        assert_eq!(summary.replays.len(), 1);
        assert_eq!(summary.replays[0].source_attempt, 1);
        assert_eq!(summary.replays[0].outcome, "replayed");
        assert_eq!(summary.extra_input_tokens, 10);
        assert_eq!(summary.extra_output_tokens, 4);
        assert!(!summary.truncated);
        assert_eq!(
            handle.session_plugin_audit_blob(&rewritten.sha256).as_deref(),
            Some("rewritten tool output")
        );
        assert!(handle.session_plugin_audit_blob("invalid").is_none());
        let truncated = PluginAuditStore::with_blob_quota(harness.data_directory(), 1)
            .store_blob(session_id, b"tool")
            .expect("truncated blob");
        assert!(truncated.truncated);
        assert!(handle.session_plugin_audit_summary(session_id).truncated);
        harness.shutdown().await.expect("shutdown");
    }
}
