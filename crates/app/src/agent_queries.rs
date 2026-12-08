use std::collections::BTreeMap;
use std::sync::Arc;

use agent::{AgentMention, MentionSource, SkillCatalog, SkillEntry};
use serde_json::Value;
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspacePath};

use crate::adapters::run_admission::AgentManager;
use crate::*;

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
            return Err(app_error("app.not_found"));
        };
        if session.running {
            return Err(app_error("app.session_running"));
        }
        if sessions.len() <= 1 {
            return Err(app_error("app.last_session"));
        }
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
        let path = WorkspacePath::parse(&format!(".agent/sessions/{}", file.as_str()))?;
        let target = workspace.prepare_deletion(&path, false).await?;
        workspace.remove(target.confirmed_by_user()).await?;
        logging::info!(session_file = %file, "agent session deleted");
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

    async fn automations_in_runtime(&self) -> Result<Vec<Automation>, AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (_, _, workspace_id, _) = manager.ensure_current_project()?;
        Ok(manager.runtime().automations(workspace_id).await?)
    }

    async fn update_automation_in_runtime(
        &self,
        command: AutomationCommand,
    ) -> Result<Vec<Automation>, AppError> {
        let manager = AgentManager::for_handle(self)?;
        let (_, _, workspace_id, _) = manager.ensure_current_project()?;
        Ok(manager
            .runtime()
            .update_automation(workspace_id, command)
            .await?)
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
            MentionScope::CurrentCanvas { canvas } => {
                let view = self.canvas_view(&canvas)?;
                self.mention_canvas_nodes(&view, &text, limit, query.cursor.as_ref())
            }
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
        }
    }

    fn mention_canvas_nodes(
        &self,
        view: &CanvasView,
        text: &str,
        limit: usize,
        cursor: Option<&MentionCursor>,
    ) -> Result<MentionPage, AppError> {
        let revision = view.edit_revision();
        let offset = parse_cursor(cursor, &format!("canvas:{}", view.path()), text, revision)?;
        let mut items = Vec::new();
        let mut scanned = offset;
        let end = (offset + 2000).min(view.document().nodes().len());
        for node in &view.document().nodes()[offset.min(end)..end] {
            scanned += 1;
            let name = node_name(node);
            if !text.is_empty()
                && !format!("{} {}", node.id(), name)
                    .to_lowercase()
                    .contains(text)
            {
                continue;
            }
            let outputs = node_outputs(node);
            if outputs.is_empty() {
                items.push(MentionCandidate {
                    reference: MentionCandidateRef::CanvasOutput {
                        canvas: view.path().clone(),
                        node: node.id().clone(),
                        output_id: None,
                    },
                    label: name.clone(),
                    detail: None,
                    data_type: None,
                    available: false,
                    thumbnail: None,
                });
            } else {
                for output in outputs {
                    items.push(MentionCandidate {
                        reference: MentionCandidateRef::CanvasOutput {
                            canvas: view.path().clone(),
                            node: node.id().clone(),
                            output_id: Some(output.id.clone()),
                        },
                        label: name.clone(),
                        detail: Some(output.name.clone()),
                        data_type: Some(output.data_type.clone()),
                        available: output.available,
                        thumbnail: output.thumbnail.clone(),
                    });
                    if items.len() >= limit {
                        break;
                    }
                }
            }
            if items.len() >= limit {
                break;
            }
        }
        let next = if scanned < view.document().nodes().len() {
            Some(make_cursor(
                &format!("canvas:{}", view.path()),
                text,
                revision,
                scanned,
            ))
        } else {
            None
        };
        Ok(MentionPage { items, next })
    }

    async fn mention_project_canvases(
        &self,
        text: &str,
        limit: usize,
        cursor: Option<&MentionCursor>,
    ) -> Result<MentionPage, AppError> {
        let (project_id, workspace) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.workspace.clone())
        };
        let offset = parse_cursor(cursor, "canvases", text, project_id)?;
        let mut canvases = Vec::new();
        let root = WorkspacePath::parse("")?;
        let mut directories = vec![root];
        let mut inspected = 0usize;
        while let Some(directory) = directories.pop() {
            let entries = match workspace.list(&directory).await {
                Ok(entries) => entries,
                Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
                Err(_) => continue,
            };
            for entry in entries {
                if inspected >= 2000 {
                    break;
                }
                inspected += 1;
                let path = entry.path().clone();
                let leaf = path.as_str().rsplit('/').next().unwrap_or_default();
                if leaf.eq_ignore_ascii_case("assets") || leaf.eq_ignore_ascii_case(".agent") {
                    continue;
                }
                if entry.entry_type() == EntryType::Directory {
                    directories.push(path);
                    continue;
                }
                if !leaf.to_ascii_lowercase().ends_with(".json") {
                    continue;
                }
                if !text.is_empty() && !path.as_str().to_lowercase().contains(text) {
                    continue;
                }
                let Ok(snapshot) = workspace
                    .read_limited(&path, 2 * 1024 * 1024, &CancellationToken::new())
                    .await
                else {
                    continue;
                };
                let (bytes, _) = snapshot.into_parts();
                if !matches!(
                    canvas::is_canvas_header(&bytes, true),
                    canvas::CanvasHeader::Candidate
                ) {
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
        let next = if offset + items.len() < canvases.len() {
            Some(make_cursor(
                "canvases",
                text,
                project_id,
                offset + items.len(),
            ))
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
        self.state().project()?;
        let slot = {
            let state = self.state();
            state
                .project
                .as_ref()
                .and_then(|project| {
                    project
                        .canvases
                        .values()
                        .find(|canvas| &canvas.path == path)
                })
                .cloned()
        };
        let view = match slot {
            Some(slot) => slot.view(),
            None => {
                let workspace = {
                    let state = self.state();
                    state.project()?.workspace.clone()
                };
                let snapshot = workspace
                    .read(path, &CancellationToken::new())
                    .await
                    .map_err(|_| app_error("app.not_found"))?;
                let (bytes, _) = snapshot.into_parts();
                let document = canvas::CanvasDocument::parse(&bytes)
                    .map_err(|_| app_error("agent.mention_invalid"))?;
                let id = CanvasId(0);
                crate::contracts::CanvasView {
                    id,
                    path: path.clone(),
                    document: Arc::new(document),
                    edit_revision: 0,
                    content_revision: 0,
                    can_undo: false,
                    can_redo: false,
                }
            }
        };
        self.mention_canvas_nodes(&view, text, limit, cursor)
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
        }
    }

    async fn resolve_canvas_mention(
        &self,
        canvas_path: &WorkspacePath,
        node_id: &NodeId,
        output_id: Option<&str>,
    ) -> Result<AgentMention, AppError> {
        let document = {
            let open = {
                let state = self.state();
                state.project.as_ref().and_then(|project| {
                    project
                        .canvases
                        .values()
                        .find(|canvas| &canvas.path == canvas_path)
                        .map(|canvas| canvas.shared_view().shared_document())
                })
            };
            match open {
                Some(document) => document,
                None => {
                    let workspace = {
                        let state = self.state();
                        state.project()?.workspace.clone()
                    };
                    let snapshot = workspace
                        .read(canvas_path, &CancellationToken::new())
                        .await
                        .map_err(|_| app_error("app.not_found"))?;
                    let (bytes, _) = snapshot.into_parts();
                    Arc::new(
                        canvas::CanvasDocument::parse(&bytes)
                            .map_err(|_| app_error("agent.mention_invalid"))?,
                    )
                }
            }
        };
        let node = document
            .node(node_id)
            .ok_or_else(|| app_error("app.not_found"))?;
        let name = node_name(node);
        let canvas_name = canvas_path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or(canvas_path.as_str())
            .trim_end_matches(".json")
            .chars()
            .take(255)
            .collect::<String>();
        let source = MentionSource::Canvas {
            canvas_id: canvas_path.as_str().to_owned(),
            canvas_name,
            node_id: node.id().as_str().to_owned(),
            node_name: name.clone(),
            output_id: output_id.map(str::to_owned),
            output_name: None,
        };
        match output_id {
            None => Ok(AgentMention {
                id: uuid::Uuid::new_v4().to_string(),
                label: name.chars().take(500).collect(),
                source,
                data_type: "NODE".to_owned(),
                value: Value::Null,
            }),
            Some(output_id) => {
                let output = node_outputs(node)
                    .into_iter()
                    .find(|output| output.id == output_id)
                    .ok_or_else(|| app_error("app.node_input_missing"))?;
                if !output.available {
                    return Err(app_error("app.node_input_missing"));
                }
                let value = match output.value.clone() {
                    Some(value) => value,
                    None => {
                        let text_path = output
                            .text_path
                            .clone()
                            .ok_or_else(|| app_error("app.node_input_missing"))?;
                        let workspace = {
                            let state = self.state();
                            state.project()?.workspace.clone()
                        };
                        let path = WorkspacePath::parse(&text_path)?;
                        let snapshot = workspace
                            .read_limited(&path, 400_000, &CancellationToken::new())
                            .await?;
                        let (bytes, _) = snapshot.into_parts();
                        let text =
                            String::from_utf8(bytes).map_err(|_| app_error("app.invalid_utf8"))?;
                        if text.chars().count() > 100_000 {
                            return Err(app_error("app.file_too_large"));
                        }
                        Value::String(text)
                    }
                };
                let output_name = output.name.clone();
                let mut source = source;
                if let MentionSource::Canvas {
                    output_name: slot, ..
                } = &mut source
                {
                    *slot = Some(output_name.clone());
                }
                Ok(AgentMention {
                    id: uuid::Uuid::new_v4().to_string(),
                    label: format!("{} · {}", name, output_name)
                        .chars()
                        .take(500)
                        .collect(),
                    source,
                    data_type: output.data_type,
                    value,
                })
            }
        }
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
        let value = if data_type == "STRING" {
            let workspace_path = path.workspace_path()?;
            let root = WorkspaceRoot::open(&self.0.data_directory).await?;
            let workspace = Workspace::new(root);
            let snapshot = workspace
                .read_limited(
                    &WorkspacePath::parse(&format!("assets/{}", workspace_path.as_str()))?,
                    400_000,
                    &CancellationToken::new(),
                )
                .await?;
            let (bytes, _) = snapshot.into_parts();
            let text = String::from_utf8(bytes).map_err(|_| app_error("app.invalid_utf8"))?;
            if text.chars().count() > 100_000 {
                return Err(app_error("app.file_too_large"));
            }
            Value::String(text)
        } else {
            serde_json::json!({
                "url": format!("assets/{}", path.as_str()),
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

#[derive(Clone)]
struct MentionOutputInfo {
    id: String,
    name: String,
    data_type: String,
    available: bool,
    value: Option<Value>,
    text_path: Option<String>,
    thumbnail: Option<MentionThumbnail>,
}

fn node_name(node: &canvas::Node) -> String {
    let label = node.label().unwrap_or_default().trim();
    let name = if label.is_empty() {
        node.id().as_str()
    } else {
        label
    };
    name.chars().take(255).collect()
}

fn node_outputs(node: &canvas::Node) -> Vec<MentionOutputInfo> {
    let mut outputs: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Some(data) = node.data().and_then(Value::as_object) {
        if let Some(handles) = data.get("handles").and_then(Value::as_array) {
            for handle in handles {
                let Some(handle) = handle.as_object() else {
                    continue;
                };
                if handle.get("type").and_then(Value::as_str) != Some("source") {
                    continue;
                }
                let Some(id) = handle.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let name = handle
                    .get("label")
                    .and_then(Value::as_str)
                    .map(|label| label.chars().take(160).collect())
                    .unwrap_or_else(|| id.to_owned());
                let data_type = handle
                    .get("dataType")
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| {
                                value
                                    .as_array()
                                    .and_then(|items| items.first())
                                    .and_then(Value::as_str)
                                    .map(str::to_owned)
                            })
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                outputs.insert(id.to_owned(), (name, data_type));
            }
        }
        if let Some(values) = data.get("outputs").and_then(Value::as_object) {
            for (id, output) in values {
                if id == "toJSON" || outputs.contains_key(id) {
                    continue;
                }
                let data_type = output
                    .get("dataType")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                outputs.insert(id.clone(), (id.clone(), data_type));
            }
        }
        if outputs.is_empty()
            && node.node_type() == Some("remote-textNode")
            && (data.get("textPath").is_some() || data.get("textSnapshot").is_some())
        {
            outputs.insert(
                "text".to_owned(),
                ("文本输出".to_owned(), "STRING".to_owned()),
            );
        }
    }
    let mut result = Vec::new();
    for (id, (name, data_type)) in outputs {
        let value = mention_output_value(node, &id);
        let text_path = value.as_ref().and_then(|(_, text_path)| text_path.clone());
        let value = value.map(|(value, _)| value);
        let available = value
            .as_ref()
            .map(|value| match value {
                Value::String(text) => !text.trim().is_empty(),
                Value::Null => false,
                _ => true,
            })
            .unwrap_or(false)
            || text_path.is_some();
        let thumbnail = if matches!(data_type.as_str(), "IMAGE" | "MASK" | "VIDEO") {
            value.as_ref().and_then(|value| {
                let object = value.as_object()?;
                let url = object.get("url").and_then(Value::as_str)?;
                let mime = object.get("mimeType").and_then(Value::as_str)?;
                if url.len() <= 4096 && mime.len() <= 128 {
                    Some(MentionThumbnail {
                        path: url.to_owned(),
                        mime_type: mime.to_owned(),
                    })
                } else {
                    None
                }
            })
        } else {
            None
        };
        result.push(MentionOutputInfo {
            id,
            name,
            data_type,
            available,
            value,
            text_path,
            thumbnail,
        });
    }
    result
}

fn mention_output_value(node: &canvas::Node, output_id: &str) -> Option<(Value, Option<String>)> {
    let data = node.data()?.as_object()?;
    if let Some(output) = data
        .get("outputs")
        .and_then(Value::as_object)
        .and_then(|outputs| outputs.get(output_id))
        .and_then(Value::as_object)
    {
        let data_type = output.get("dataType").and_then(Value::as_str);
        let value = output.get("value")?;
        let valid = match data_type {
            Some("STRING") => value.is_string(),
            Some("BOOLEAN") => value.is_boolean(),
            Some("INT") | Some("FLOAT") => value.is_number(),
            Some("IMAGE") | Some("MASK") | Some("VIDEO") | Some("AUDIO") | Some("FILE") => {
                value
                    .get("url")
                    .and_then(Value::as_str)
                    .is_some_and(|url| !url.trim().is_empty())
                    && value.get("mimeType").and_then(Value::as_str).is_some()
            }
            _ => false,
        };
        if valid {
            return Some((value.clone(), None));
        }
    }
    if node.node_type() == Some("remote-textNode") && output_id == "text" {
        if let Some(text) = data.get("textSnapshot").and_then(Value::as_str) {
            return Some((Value::String(text.to_owned()), None));
        }
        if let Some(path) = data.get("textPath").and_then(Value::as_str) {
            return Some((Value::Null, Some(path.to_owned())));
        }
    }
    None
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
