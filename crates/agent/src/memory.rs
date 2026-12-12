use std::sync::Arc;

use futures::future::BoxFuture;
use serde_json::{Value, json};

use crate::contracts::{
    AgentError, ExecutionMode, MemoryScope, MemoryStore, MemorySummary, MemoryWrite, Tool,
    ToolAccess, ToolContext, ToolDefinition, ToolError, ToolInvocation, ToolOutput, WorkspaceId,
};

const MAX_INDEX_ENTRIES: usize = 40;
const MAX_INDEX_BYTES: usize = 4096;
const MAX_ID_LENGTH: usize = 96;
const MAX_TITLE_LENGTH: usize = 160;
const MAX_SUMMARY_LENGTH: usize = 300;
const MAX_CONTENT_LENGTH: usize = 16000;
const MAX_SEARCH_LIMIT: usize = 20;

pub(crate) fn render_memory_index(memories: &[MemorySummary]) -> String {
    if memories.is_empty() {
        return String::new();
    }
    let mut ordered: Vec<&MemorySummary> = memories.iter().collect();
    ordered.sort_by(|left, right| {
        scope_rank(left.scope)
            .cmp(&scope_rank(right.scope))
            .then_with(|| right.updated_at.cmp(&left.updated_at))
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut lines = Vec::new();
    let mut total_bytes = 0usize;
    let total_count = ordered.len();
    for entry in ordered.into_iter().take(MAX_INDEX_ENTRIES) {
        let scope_label = scope_name(entry.scope);
        let id = sanitize_index_field(&entry.id, MAX_ID_LENGTH);
        let title = sanitize_index_field(&entry.title, 120);
        let summary_text = sanitize_index_field(&entry.summary, 240);
        let line = if summary_text.is_empty() {
            format!("- [{scope_label}/{id}] {title}")
        } else {
            format!("- [{scope_label}/{id}] {title}: {summary_text}")
        };
        let added_bytes = if lines.is_empty() {
            line.len()
        } else {
            1 + line.len()
        };
        if total_bytes + added_bytes > MAX_INDEX_BYTES && !lines.is_empty() {
            break;
        }
        total_bytes += added_bytes;
        lines.push(line);
    }
    if total_count > lines.len() {
        loop {
            let remaining = total_count - lines.len();
            let note = format!(
                "- ... ({remaining} more memories available via memory_search/memory_list)"
            );
            let added_bytes = if lines.is_empty() {
                note.len()
            } else {
                1 + note.len()
            };
            if total_bytes + added_bytes <= MAX_INDEX_BYTES {
                lines.push(note);
                break;
            }
            let Some(removed) = lines.pop() else {
                break;
            };
            let removed_bytes = if lines.is_empty() {
                removed.len()
            } else {
                1 + removed.len()
            };
            total_bytes = total_bytes.saturating_sub(removed_bytes);
        }
    }
    lines.join("\n")
}

fn scope_rank(scope: MemoryScope) -> u8 {
    match scope {
        MemoryScope::Project => 0,
        MemoryScope::Global => 1,
    }
}

fn scope_name(scope: MemoryScope) -> &'static str {
    match scope {
        MemoryScope::Project => "project",
        MemoryScope::Global => "global",
    }
}

fn sanitize_index_field(text: &str, limit: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(limit).collect()
}

fn parse_scope(value: &str) -> Result<MemoryScope, ToolError> {
    match value {
        "project" => Ok(MemoryScope::Project),
        "global" => Ok(MemoryScope::Global),
        _ => Err(ToolError::InvalidArguments("scope".to_owned())),
    }
}

fn parse_optional_scope(arguments: &Value) -> Result<Option<MemoryScope>, ToolError> {
    match arguments.get("scope") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => parse_scope(text).map(Some),
        Some(_) => Err(ToolError::InvalidArguments("scope".to_owned())),
    }
}

fn validate_memory_id(id: &str) -> Result<String, ToolError> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ID_LENGTH {
        return Err(ToolError::InvalidArguments("id".to_owned()));
    }
    let valid = trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'));
    if !valid || trimmed.starts_with('.') || trimmed.ends_with('.') || trimmed.contains("..") {
        return Err(ToolError::InvalidArguments("id".to_owned()));
    }
    Ok(trimmed.to_owned())
}

fn map_store_error(error: AgentError) -> ToolError {
    match error {
        AgentError::Cancelled => ToolError::Cancelled,
        AgentError::InvalidCommand(detail) => ToolError::InvalidArguments(detail),
        other => ToolError::Failed(other.code().to_owned()),
    }
}

pub(crate) struct MemoryListTool {
    store: Arc<dyn MemoryStore>,
    workspace: WorkspaceId,
}

impl MemoryListTool {
    pub(crate) fn new(store: Arc<dyn MemoryStore>, workspace: WorkspaceId) -> Self {
        Self { store, workspace }
    }
}

impl Tool for MemoryListTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "memory_list",
            "List saved memory summaries for the current project and/or global user scope.",
            json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["project", "global"]
                    }
                },
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("列出已保存的项目或全局记忆索引")
        .with_execution_mode(ExecutionMode::Parallel)
        .with_access(ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let scope = parse_optional_scope(&call.arguments)?;
            let memories = self
                .store
                .list(self.workspace.clone(), scope, context.cancel)
                .await
                .map_err(map_store_error)?;
            let payload = serde_json::to_string(&json!({ "memories": memories }))
                .map_err(|_| ToolError::Failed("memory_serialize".to_owned()))?;
            Ok(ToolOutput::text(payload))
        })
    }
}

pub(crate) struct MemoryReadTool {
    store: Arc<dyn MemoryStore>,
    workspace: WorkspaceId,
}

impl MemoryReadTool {
    pub(crate) fn new(store: Arc<dyn MemoryStore>, workspace: WorkspaceId) -> Self {
        Self { store, workspace }
    }
}

impl Tool for MemoryReadTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "memory_read",
            "Read the full content of a saved memory by scope and id.",
            json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["project", "global"]
                    },
                    "id": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_ID_LENGTH
                    }
                },
                "required": ["scope", "id"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("按作用域与 ID 读取完整记忆内容")
        .with_execution_mode(ExecutionMode::Parallel)
        .with_access(ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let scope = call
                .arguments
                .get("scope")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("scope".to_owned()))
                .and_then(parse_scope)?;
            let id = call
                .arguments
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("id".to_owned()))
                .and_then(validate_memory_id)?;
            let entry = self
                .store
                .get(self.workspace.clone(), scope, id, context.cancel)
                .await
                .map_err(map_store_error)?;
            match entry {
                Some(entry) => {
                    let payload = serde_json::to_string(&entry)
                        .map_err(|_| ToolError::Failed("memory_serialize".to_owned()))?;
                    Ok(ToolOutput::text(payload))
                }
                None => Ok(ToolOutput::failure("未找到指定记忆")),
            }
        })
    }
}

pub(crate) struct MemorySearchTool {
    store: Arc<dyn MemoryStore>,
    workspace: WorkspaceId,
}

impl MemorySearchTool {
    pub(crate) fn new(store: Arc<dyn MemoryStore>, workspace: WorkspaceId) -> Self {
        Self { store, workspace }
    }
}

impl Tool for MemorySearchTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "memory_search",
            "Search saved project and global memories by keyword or topic.",
            json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 256
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["project", "global"]
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_SEARCH_LIMIT
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("按关键词检索项目或全局记忆")
        .with_execution_mode(ExecutionMode::Parallel)
        .with_access(ToolAccess::ReadOnly)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let query = call
                .arguments
                .get("query")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty() && value.chars().count() <= 256)
                .ok_or_else(|| ToolError::InvalidArguments("query".to_owned()))?
                .to_owned();
            let scope = parse_optional_scope(&call.arguments)?;
            let limit = call
                .arguments
                .get("limit")
                .and_then(Value::as_u64)
                .map(|value| value.clamp(1, MAX_SEARCH_LIMIT as u64) as usize)
                .unwrap_or(8);
            let matches = self
                .store
                .search(self.workspace.clone(), query, scope, limit, context.cancel)
                .await
                .map_err(map_store_error)?;
            let payload = serde_json::to_string(&json!({ "matches": matches }))
                .map_err(|_| ToolError::Failed("memory_serialize".to_owned()))?;
            Ok(ToolOutput::text(payload))
        })
    }
}

pub(crate) struct MemorySaveTool {
    store: Arc<dyn MemoryStore>,
    workspace: WorkspaceId,
}

impl MemorySaveTool {
    pub(crate) fn new(store: Arc<dyn MemoryStore>, workspace: WorkspaceId) -> Self {
        Self { store, workspace }
    }
}

impl Tool for MemorySaveTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "memory_save",
            "Create or update a durable project or global memory entry for future turns and sessions.",
            json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["project", "global"]
                    },
                    "id": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_ID_LENGTH
                    },
                    "title": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_TITLE_LENGTH
                    },
                    "summary": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_SUMMARY_LENGTH
                    },
                    "content": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_CONTENT_LENGTH
                    },
                    "tags": {
                        "type": "array",
                        "items": {
                            "type": "string",
                            "minLength": 1,
                            "maxLength": 48
                        },
                        "maxItems": 12
                    }
                },
                "required": ["scope", "id", "title", "summary", "content"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("保存或更新跨轮次、跨会话的长期记忆")
        .with_guideline("仅保存经用户确认的持久偏好、创作规则或项目决策；更新既有主题时复用原 id，避免重复碎片记忆。")
        .with_execution_mode(ExecutionMode::Sequential)
        .with_access(ToolAccess::Mutating)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let scope = call
                .arguments
                .get("scope")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("scope".to_owned()))
                .and_then(parse_scope)?;
            let id = call
                .arguments
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("id".to_owned()))
                .and_then(validate_memory_id)?;
            let title = call
                .arguments
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty() && value.chars().count() <= MAX_TITLE_LENGTH)
                .ok_or_else(|| ToolError::InvalidArguments("title".to_owned()))?
                .to_owned();
            let summary = call
                .arguments
                .get("summary")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty() && value.chars().count() <= MAX_SUMMARY_LENGTH)
                .ok_or_else(|| ToolError::InvalidArguments("summary".to_owned()))?
                .to_owned();
            let content = call
                .arguments
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty() && value.chars().count() <= MAX_CONTENT_LENGTH)
                .ok_or_else(|| ToolError::InvalidArguments("content".to_owned()))?
                .to_owned();
            let tags = match call.arguments.get("tags") {
                None => Vec::new(),
                Some(Value::Array(items)) if items.len() <= 12 => {
                    let mut tags = Vec::with_capacity(items.len());
                    for item in items {
                        let Some(tag) = item
                            .as_str()
                            .map(str::trim)
                            .filter(|tag| !tag.is_empty() && tag.chars().count() <= 48)
                        else {
                            return Err(ToolError::InvalidArguments("tags".to_owned()));
                        };
                        tags.push(tag.to_owned());
                    }
                    tags
                }
                Some(_) => return Err(ToolError::InvalidArguments("tags".to_owned())),
            };
            let mut write = MemoryWrite::new(scope, id, title, summary, content);
            write.tags = tags;
            let saved = self
                .store
                .save(self.workspace.clone(), write, context.cancel)
                .await
                .map_err(map_store_error)?;
            let payload = serde_json::to_string(&saved)
                .map_err(|_| ToolError::Failed("memory_serialize".to_owned()))?;
            Ok(ToolOutput::text(payload))
        })
    }
}

pub(crate) struct MemoryDeleteTool {
    store: Arc<dyn MemoryStore>,
    workspace: WorkspaceId,
}

impl MemoryDeleteTool {
    pub(crate) fn new(store: Arc<dyn MemoryStore>, workspace: WorkspaceId) -> Self {
        Self { store, workspace }
    }
}

impl Tool for MemoryDeleteTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "memory_delete",
            "Delete an obsolete or incorrect memory entry by scope and id.",
            json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["project", "global"]
                    },
                    "id": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MAX_ID_LENGTH
                    }
                },
                "required": ["scope", "id"],
                "additionalProperties": false
            }),
        )
        .with_prompt_snippet("删除过时或错误的记忆条目")
        .with_execution_mode(ExecutionMode::Sequential)
        .with_access(ToolAccess::Mutating)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let scope = call
                .arguments
                .get("scope")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("scope".to_owned()))
                .and_then(parse_scope)?;
            let id = call
                .arguments
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("id".to_owned()))
                .and_then(validate_memory_id)?;
            let deleted = self
                .store
                .delete(self.workspace.clone(), scope, id.clone(), context.cancel)
                .await
                .map_err(map_store_error)?;
            Ok(ToolOutput::text(
                json!({
                    "deleted": deleted,
                    "scope": scope_name(scope),
                    "id": id,
                })
                .to_string(),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use types::CancellationToken;

    use super::*;
    use crate::contracts::{
        ApprovalDecision, ApprovalRequest, MemoryEntry, QuestionAnswer, QuestionRequest,
        QuestionSink, SessionFile, SessionHandle,
    };

    struct TestQuestions;

    impl QuestionSink for TestQuestions {
        fn ask(
            &self,
            _request: QuestionRequest,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
            Box::pin(async { Err(AgentError::Cancelled) })
        }

        fn approve<'a>(
            &'a self,
            _request: ApprovalRequest,
            _cancel: CancellationToken,
        ) -> BoxFuture<'a, Result<ApprovalDecision, AgentError>> {
            Box::pin(async { Ok(ApprovalDecision::Denied) })
        }
    }

    #[derive(Default)]
    struct TestMemoryStore {
        entries: Mutex<BTreeMap<(MemoryScope, String), MemoryEntry>>,
    }

    impl MemoryStore for TestMemoryStore {
        fn list(
            &self,
            _workspace: WorkspaceId,
            scope: Option<MemoryScope>,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<Vec<MemorySummary>, AgentError>> {
            let result = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .values()
                .filter(|entry| scope.is_none_or(|expected| expected == entry.scope))
                .map(|entry| {
                    let mut summary = MemorySummary::new(
                        entry.scope,
                        entry.id.clone(),
                        entry.title.clone(),
                        entry.summary.clone(),
                    );
                    summary.updated_at = entry.updated_at.clone();
                    summary
                })
                .collect();
            Box::pin(async move { Ok(result) })
        }

        fn get(
            &self,
            _workspace: WorkspaceId,
            scope: MemoryScope,
            id: String,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<Option<MemoryEntry>, AgentError>> {
            let entry = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&(scope, id))
                .cloned();
            Box::pin(async move { Ok(entry) })
        }

        fn save(
            &self,
            _workspace: WorkspaceId,
            write: MemoryWrite,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<MemoryEntry, AgentError>> {
            let mut entry = MemoryEntry::new(
                write.scope,
                write.id.clone(),
                write.title,
                write.summary,
                write.content,
            );
            entry.tags = write.tags;
            entry.updated_at = "2026-12-10T00:00:00Z".to_owned();
            self.entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert((write.scope, write.id), entry.clone());
            Box::pin(async move { Ok(entry) })
        }

        fn delete(
            &self,
            _workspace: WorkspaceId,
            scope: MemoryScope,
            id: String,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<bool, AgentError>> {
            let removed = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&(scope, id))
                .is_some();
            Box::pin(async move { Ok(removed) })
        }

        fn search(
            &self,
            _workspace: WorkspaceId,
            query: String,
            scope: Option<MemoryScope>,
            limit: usize,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<Vec<MemorySummary>, AgentError>> {
            let needle = query.to_ascii_lowercase();
            let matches = self
                .entries
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .values()
                .filter(|entry| scope.is_none_or(|expected| expected == entry.scope))
                .filter(|entry| {
                    entry.title.to_ascii_lowercase().contains(&needle)
                        || entry.summary.to_ascii_lowercase().contains(&needle)
                        || entry.content.to_ascii_lowercase().contains(&needle)
                })
                .take(limit)
                .map(|entry| {
                    let mut summary = MemorySummary::new(
                        entry.scope,
                        entry.id.clone(),
                        entry.title.clone(),
                        entry.summary.clone(),
                    );
                    summary.updated_at = entry.updated_at.clone();
                    summary
                })
                .collect();
            Box::pin(async move { Ok(matches) })
        }
    }

    fn test_context(workspace: &WorkspaceId) -> ToolContext {
        ToolContext::new(
            types::RunId::new(),
            SessionHandle::new(
                workspace.clone(),
                SessionFile::new(),
                types::SessionId::new(),
            ),
            CancellationToken::new(),
            Arc::new(TestQuestions),
        )
    }

    #[test]
    fn render_memory_index_orders_project_before_global() {
        let mut global = MemorySummary::new(
            MemoryScope::Global,
            "tone".to_owned(),
            "Dialogue Tone".to_owned(),
            "Prefer concise dialogue".to_owned(),
        );
        global.updated_at = "2026-12-10T10:00:00Z".to_owned();
        let mut project = MemorySummary::new(
            MemoryScope::Project,
            "hero".to_owned(),
            "Protagonist Rules".to_owned(),
            "Always wears bronze pendant".to_owned(),
        );
        project.updated_at = "2026-12-09T10:00:00Z".to_owned();

        let rendered = render_memory_index(&[global, project]);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("- [project/hero]"));
        assert!(lines[1].starts_with("- [global/tone]"));
    }

    #[test]
    fn render_memory_index_caps_entry_count_and_bytes() {
        let memories = (0..80)
            .map(|index| {
                MemorySummary::new(
                    MemoryScope::Global,
                    format!("entry-{index}"),
                    format!("Entry {index}"),
                    "长为".repeat(160),
                )
            })
            .collect::<Vec<_>>();
        let rendered = render_memory_index(&memories);
        assert!(rendered.len() <= MAX_INDEX_BYTES);
        let lines: Vec<&str> = rendered.lines().collect();
        let kept_entries = lines.len() - 1;
        let expected_note = format!(
            "- ... ({} more memories available via memory_search/memory_list)",
            memories.len() - kept_entries
        );
        assert_eq!(lines.last().copied(), Some(expected_note.as_str()));
    }

    #[test]
    fn render_memory_index_flattens_multiline_fields() {
        let entry = MemorySummary::new(
            MemoryScope::Project,
            "tone".to_owned(),
            "Line 1\nLine 2".to_owned(),
            "First\r\nSecond".to_owned(),
        );
        let rendered = render_memory_index(&[entry]);
        assert_eq!(rendered.lines().count(), 1);
        assert_eq!(rendered, "- [project/tone] Line 1 Line 2: First Second");
    }

    #[test]
    fn render_memory_index_shows_at_most_forty_entries() {
        let memories = (0..80)
            .map(|index| {
                MemorySummary::new(
                    MemoryScope::Global,
                    format!("entry-{index}"),
                    format!("Entry {index}"),
                    "summary".to_owned(),
                )
            })
            .collect::<Vec<_>>();
        let rendered = render_memory_index(&memories);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), MAX_INDEX_ENTRIES + 1);
        assert!(
            lines[..MAX_INDEX_ENTRIES]
                .iter()
                .all(|line| line.starts_with("- [global/entry-"))
        );
        assert!(lines[MAX_INDEX_ENTRIES].contains("40 more memories"));
    }

    #[tokio::test]
    async fn memory_save_rejects_path_like_ids() {
        let store = Arc::new(TestMemoryStore::default());
        let workspace = WorkspaceId::new();
        let tool = MemorySaveTool::new(store, workspace.clone());
        let error = tool
            .execute(
                ToolInvocation {
                    call_id: "c1".to_owned(),
                    name: "memory_save".to_owned(),
                    arguments: json!({
                        "scope": "project",
                        "id": "../escape",
                        "title": "Title",
                        "summary": "Summary",
                        "content": "Content"
                    }),
                },
                test_context(&workspace),
            )
            .await
            .expect_err("path-like id");
        assert_eq!(error, ToolError::InvalidArguments("id".to_owned()));
    }

    #[tokio::test]
    async fn memory_save_rejects_invalid_tags() {
        let store = Arc::new(TestMemoryStore::default());
        let workspace = WorkspaceId::new();
        let tool = MemorySaveTool::new(store, workspace.clone());
        let error = tool
            .execute(
                ToolInvocation {
                    call_id: "c1".to_owned(),
                    name: "memory_save".to_owned(),
                    arguments: json!({
                        "scope": "project",
                        "id": "valid",
                        "title": "Title",
                        "summary": "Summary",
                        "content": "Content",
                        "tags": ["ok", 7]
                    }),
                },
                test_context(&workspace),
            )
            .await
            .expect_err("invalid tag");
        assert_eq!(error, ToolError::InvalidArguments("tags".to_owned()));
    }

    #[tokio::test]
    async fn memory_tools_round_trip_save_read_search_list_and_delete() {
        let store = Arc::new(TestMemoryStore::default());
        let workspace = WorkspaceId::new();
        let save_tool = MemorySaveTool::new(store.clone(), workspace.clone());
        let read_tool = MemoryReadTool::new(store.clone(), workspace.clone());
        let search_tool = MemorySearchTool::new(store.clone(), workspace.clone());
        let list_tool = MemoryListTool::new(store.clone(), workspace.clone());
        let delete_tool = MemoryDeleteTool::new(store.clone(), workspace.clone());

        let saved = save_tool
            .execute(
                ToolInvocation {
                    call_id: "c1".to_owned(),
                    name: "memory_save".to_owned(),
                    arguments: json!({
                        "scope": "project",
                        "id": "visual-style",
                        "title": "Visual Style",
                        "summary": "Ink wash wuxia palette",
                        "content": "Keep shadows high-contrast and avoid neon colors.",
                        "tags": ["style", "palette"]
                    }),
                },
                test_context(&workspace),
            )
            .await
            .expect("save");
        assert!(!saved.failed);

        let read = read_tool
            .execute(
                ToolInvocation {
                    call_id: "c2".to_owned(),
                    name: "memory_read".to_owned(),
                    arguments: json!({ "scope": "project", "id": "visual-style" }),
                },
                test_context(&workspace),
            )
            .await
            .expect("read");
        assert!(read.text_content().contains("avoid neon colors"));

        let searched = search_tool
            .execute(
                ToolInvocation {
                    call_id: "c3".to_owned(),
                    name: "memory_search".to_owned(),
                    arguments: json!({ "query": "wuxia" }),
                },
                test_context(&workspace),
            )
            .await
            .expect("search");
        assert!(searched.text_content().contains("visual-style"));

        let listed = list_tool
            .execute(
                ToolInvocation {
                    call_id: "c4".to_owned(),
                    name: "memory_list".to_owned(),
                    arguments: json!({ "scope": "project" }),
                },
                test_context(&workspace),
            )
            .await
            .expect("list");
        assert!(listed.text_content().contains("visual-style"));

        let deleted = delete_tool
            .execute(
                ToolInvocation {
                    call_id: "c5".to_owned(),
                    name: "memory_delete".to_owned(),
                    arguments: json!({ "scope": "project", "id": "visual-style" }),
                },
                test_context(&workspace),
            )
            .await
            .expect("delete");
        assert!(deleted.text_content().contains("\"deleted\":true"));
    }
}
