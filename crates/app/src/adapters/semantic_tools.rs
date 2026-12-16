use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContent, ToolContext, ToolDefinition, ToolError,
    ToolInvocation, ToolOutput, WorkspaceFileEdit,
};
use canvas::{
    CanvasDocumentV2, CanvasNode, CanvasNodeData, CanvasNodeType, GroupContent, GroupStyle,
    MediaContent, NodeId, NoteContent, Point, PrevizContent, ReferenceView, ViewPatch, Viewport,
};
use project_model::{
    Diagnostic, RenameSubject, ResolvedTarget, SearchForms, SymbolCategory, SymbolId, SymbolRow,
    Target, generate_id, normalize_search_text, parse_id, parse_target, resolve,
};
use serde_json::{Map, Value, json};
use types::{CancellationToken, RunId};
use workspace::{EntryType, FileContent, FileRevision, Workspace, WorkspaceError, WorkspacePath};

use crate::project_library::LegacyMigrationSource;
use crate::project_transaction::{AgentEditError, AgentTurnKey, ProjectEpoch};
use crate::{
    AppHandle, PortFuture, SemanticAgentDiagnostic, SemanticAgentFix, SemanticSnapshot, Shared,
    StateMutex,
};

const LEGACY_MOUNT: &str = "legacy";
const MAX_MIGRATION_MEDIA_BYTES: u64 = 100 * 1024 * 1024;
const MAX_READ_BYTES: usize = 256 * 1024;
const MAX_FIND_RESULTS: usize = 500;
const MAX_GREP_RESULTS: usize = 200;
const MAX_CACHED_BASES: usize = 128;
const MAX_CACHED_BASE_BYTES: usize = 2 * 1024 * 1024;
const MAX_CACHED_RESULTS: usize = 64;
const DEFAULT_QUERY_LIMIT: usize = 20;
const MAXIMUM_QUERY_LIMIT: usize = 50;
const MAX_DIAGNOSTICS: usize = 20;
const MAX_CONFLICT_FRAGMENT_BYTES: usize = 4_000;
const PRIVATE_SEGMENTS: [&str; 3] = [".agent", ".git", ".openflow"];
const RESERVED_WRITE_SEGMENTS: [&str; 3] = [".git", ".agent", ".openflow"];
pub(crate) const AGENT_PATH_HINT: &str = "path: use a path relative to the project root (e.g. \"scripts/ep1.md\"); \".\" or \"\" is the project root; \"..\" and paths outside the project are not allowed";
const PATH_DESCRIPTION: &str = "Path relative to the project root. Use \".\" or \"\" for the root.";
const MAX_AGENT_PATH_BYTES: usize = 4_096;

#[derive(Clone)]
struct ObservedBase {
    bytes: Arc<[u8]>,
    revision: FileRevision,
}

#[derive(Clone)]
struct CachedResult {
    arguments: Value,
    output: ToolOutput,
}

pub(crate) struct SemanticToolRun {
    handle: Weak<Shared>,
    project_id: u64,
    run_id: RunId,
    epoch: ProjectEpoch,
    read_only: bool,
    default_canvas: Option<String>,
    migration_source: Option<Arc<LegacyMigrationSource>>,
    bases: StateMutex<BTreeMap<String, ObservedBase>>,
    results: StateMutex<BTreeMap<String, CachedResult>>,
}

impl SemanticToolRun {
    pub(crate) fn new(
        handle: Weak<Shared>,
        project_id: u64,
        run_id: RunId,
        epoch: ProjectEpoch,
        read_only: bool,
        default_canvas: Option<String>,
        migration_source: Option<Arc<LegacyMigrationSource>>,
    ) -> Self {
        Self {
            handle,
            project_id,
            run_id,
            epoch,
            read_only,
            default_canvas,
            migration_source,
            bases: StateMutex::new(BTreeMap::new()),
            results: StateMutex::new(BTreeMap::new()),
        }
    }

    fn migration_source(&self) -> Option<Arc<LegacyMigrationSource>> {
        self.migration_source.clone()
    }

    fn resolve_read(
        &self,
        path: &WorkspacePath,
    ) -> Result<(Workspace, WorkspacePath, bool), ToolError> {
        if let Some(relative) = migration_relative(path)? {
            let source = self.migration_source().ok_or_else(|| {
                ToolError::Denied("agent.migration_source_unavailable".to_owned())
            })?;
            return Ok((source.workspace.clone(), relative, true));
        }
        Ok((self.workspace()?, path.clone(), false))
    }

    fn deny_migration_path(&self, path: &WorkspacePath) -> Result<(), ToolError> {
        if migration_relative(path)?.is_some() {
            return Err(ToolError::Denied(
                "agent.migration_source_read_only".to_owned(),
            ));
        }
        Ok(())
    }

    fn app_handle(&self) -> Result<AppHandle, ToolError> {
        self.handle
            .upgrade()
            .map(AppHandle)
            .ok_or_else(|| ToolError::Failed("app.shutdown_in_progress".to_owned()))
    }

    fn verify_active(&self, context: &ToolContext, mutating: bool) -> Result<(), ToolError> {
        if context.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if context.run_id != self.run_id {
            return Err(ToolError::Denied("agent.run_changed".to_owned()));
        }
        if mutating && (self.read_only || context.plan_active()) {
            return Err(ToolError::Denied("agent.plan_readonly".to_owned()));
        }
        let handle = self.app_handle()?;
        let current = {
            let state = handle.state();
            state
                .project
                .as_ref()
                .map(|project| project.id)
                .ok_or_else(|| ToolError::Failed("app.no_project".to_owned()))?
        };
        if current != self.project_id {
            return Err(ToolError::Denied("app.project_changed".to_owned()));
        }
        let project = handle
            .semantic_project()
            .map_err(|_| ToolError::Denied("app.semantic_project_unavailable".to_owned()))?;
        if project.epoch() != &self.epoch {
            return Err(ToolError::Denied("project_model.stale_plan".to_owned()));
        }
        Ok(())
    }

    fn snapshot(&self) -> Result<Arc<SemanticSnapshot>, ToolError> {
        let handle = self.app_handle()?;
        let semantic = handle
            .semantic_project()
            .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
        if semantic.epoch() != &self.epoch {
            return Err(ToolError::Denied("project_model.stale_plan".to_owned()));
        }
        Ok(semantic.snapshot())
    }

    fn turn_key(context: &ToolContext) -> AgentTurnKey {
        let message = context
            .turn_id()
            .map(str::to_owned)
            .unwrap_or_else(|| context.run_id.as_str().to_owned());
        AgentTurnKey::new(context.run_id.clone(), message)
    }

    fn workspace(&self) -> Result<Workspace, ToolError> {
        let handle = self.app_handle()?;
        let (workspace, _) = handle
            .semantic_workspace()
            .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
        Ok(workspace)
    }

    fn project_root(&self) -> Result<PathBuf, ToolError> {
        let handle = self.app_handle()?;
        let state = handle.state();
        state
            .project
            .as_ref()
            .map(|project| project.root.path().to_path_buf())
            .ok_or_else(|| ToolError::Failed("app.no_project".to_owned()))
    }

    fn parse_path(&self, arguments: &Value) -> Result<WorkspacePath, ToolError> {
        let text = arguments
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("");
        normalize_agent_path(text, &self.project_root()?).map_err(|_| agent_path_error())
    }

    fn required_path(&self, arguments: &Value) -> Result<WorkspacePath, ToolError> {
        let text = arguments
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(agent_path_error)?;
        normalize_agent_path(text, &self.project_root()?).map_err(|_| agent_path_error())
    }

    async fn observe(
        &self,
        workspace: &Workspace,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<ObservedBase, ToolError> {
        let content = workspace
            .read_limited(path, MAX_CACHED_BASE_BYTES as u64, cancel)
            .await
            .map_err(|error| match error {
                WorkspaceError::FileTooLarge => ToolError::Failed("app.file_too_large".to_owned()),
                other => workspace_tool_error(other),
            })?;
        self.cache_content(path, content)
    }

    fn cache_content(
        &self,
        path: &WorkspacePath,
        content: FileContent,
    ) -> Result<ObservedBase, ToolError> {
        let (bytes, revision) = content.into_parts();
        let base = ObservedBase {
            bytes: Arc::from(bytes),
            revision,
        };
        if base.bytes.len() > MAX_CACHED_BASE_BYTES {
            return Ok(base);
        }
        let mut bases = self.bases.lock().unwrap_or_else(|error| error.into_inner());
        if bases.len() >= MAX_CACHED_BASES
            && !bases.contains_key(path.as_str())
            && let Some(first) = bases.keys().next().cloned()
        {
            bases.remove(&first);
        }
        bases.insert(path.as_str().to_owned(), base.clone());
        Ok(base)
    }

    fn cached(&self, path: &WorkspacePath, expected: &str) -> Result<ObservedBase, ToolError> {
        let bases = self.bases.lock().unwrap_or_else(|error| error.into_inner());
        match bases.get(path.as_str()) {
            Some(base) if base.revision.as_str() == expected => Ok(base.clone()),
            _ => Err(ToolError::Failed("semantic_edit.read_required".to_owned())),
        }
    }

    async fn refresh_observed(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<(), ToolError> {
        let workspace = self.workspace()?;
        self.observe(&workspace, path, cancel).await?;
        Ok(())
    }

    fn forget(&self, path: &WorkspacePath) {
        let mut bases = self.bases.lock().unwrap_or_else(|error| error.into_inner());
        bases.remove(path.as_str());
    }

    fn check_deduplicated(&self, call: &ToolInvocation) -> Result<Option<ToolOutput>, ToolError> {
        let results = self
            .results
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(cached) = results.get(&call.call_id) {
            if cached.arguments == call.arguments {
                return Ok(Some(cached.output.clone()));
            }
            return Err(ToolError::Denied("agent.tool_arguments_changed".to_owned()));
        }
        Ok(None)
    }

    fn deduplicated(
        &self,
        call: &ToolInvocation,
        output: ToolOutput,
    ) -> Result<ToolOutput, ToolError> {
        let mut results = self
            .results
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(cached) = results.get(&call.call_id) {
            if cached.arguments == call.arguments {
                return Ok(cached.output.clone());
            }
            return Err(ToolError::Denied("agent.tool_arguments_changed".to_owned()));
        }
        if results.len() >= MAX_CACHED_RESULTS
            && let Some(first) = results.keys().next().cloned()
        {
            results.remove(&first);
        }
        results.insert(
            call.call_id.clone(),
            CachedResult {
                arguments: call.arguments.clone(),
                output: output.clone(),
            },
        );
        Ok(output)
    }
}

pub(crate) fn build_semantic_tools(run: Arc<SemanticToolRun>) -> Vec<Arc<dyn Tool>> {
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(SemanticReadTool::new(Arc::clone(&run))),
        Arc::new(SemanticListTool::new(Arc::clone(&run))),
        Arc::new(SemanticFindTool::new(Arc::clone(&run))),
        Arc::new(SemanticGrepTool::new(Arc::clone(&run))),
        Arc::new(SemanticQueryTool::new(Arc::clone(&run))),
        Arc::new(SemanticCanvasQueryTool::new(Arc::clone(&run))),
    ];
    if !run.read_only {
        tools.extend([
            Arc::new(SemanticWriteTool::new(Arc::clone(&run))) as Arc<dyn Tool>,
            Arc::new(SemanticEditTool::new(Arc::clone(&run))),
            Arc::new(SemanticRenameTool::new(Arc::clone(&run))),
            Arc::new(SemanticCanvasTool::new(
                Arc::clone(&run),
                SemanticCanvasOperation::AddNode,
            )),
            Arc::new(SemanticCanvasTool::new(
                Arc::clone(&run),
                SemanticCanvasOperation::UpdateNode,
            )),
            Arc::new(SemanticCanvasTool::new(
                Arc::clone(&run),
                SemanticCanvasOperation::DeleteNodes,
            )),
            Arc::new(SemanticCanvasTool::new(
                Arc::clone(&run),
                SemanticCanvasOperation::MoveNodes,
            )),
            Arc::new(SemanticCanvasTool::new(
                Arc::clone(&run),
                SemanticCanvasOperation::SetViewport,
            )),
        ]);
    }
    tools
}

struct SemanticReadTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticReadTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticReadTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "read",
            "Read a semantic source file with its exact revision.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "offset": { "type": "integer", "minimum": 1 },
                    "limit": { "type": "integer", "minimum": 1 }
                },
                "required": ["path"]
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let path = self.run.required_path(&call.arguments)?;
            deny_private_read(&path)?;
            let (workspace, read_path, is_source) = self.run.resolve_read(&path)?;
            let (bytes, revision) = if is_source {
                let content = workspace
                    .read_limited(&read_path, MAX_CACHED_BASE_BYTES as u64, &context.cancel)
                    .await
                    .map_err(|error| match error {
                        WorkspaceError::FileTooLarge => {
                            ToolError::Failed("app.file_too_large".to_owned())
                        }
                        other => workspace_tool_error(other),
                    })?;
                content.into_parts()
            } else {
                let observed = self
                    .run
                    .observe(&workspace, &read_path, &context.cancel)
                    .await?;
                (observed.bytes.to_vec(), observed.revision)
            };
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))?;
            let offset = call
                .arguments
                .get("offset")
                .and_then(Value::as_u64)
                .map(|value| value.saturating_sub(1) as usize)
                .unwrap_or(0);
            let limit = call
                .arguments
                .get("limit")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            let slice = slice_lines(text, offset, limit);
            let details = json!({
                "path": path.as_str(),
                "revision": revision.as_str(),
                "text": slice,
            });
            let output = ToolOutput::text(slice).with_details(details);
            self.run.deduplicated(&call, output)
        })
    }
}

struct SemanticListTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticListTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticListTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "ls",
            "List entries in a workspace directory.",
            json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": PATH_DESCRIPTION } }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let path = self.run.parse_path(&call.arguments)?;
            deny_private_read(&path)?;
            let (workspace, list_path, is_source) = self.run.resolve_read(&path)?;
            let entries = workspace
                .list(&list_path)
                .await
                .map_err(workspace_tool_error)?;
            let mut lines = Vec::new();
            for entry in entries {
                if is_private_path(entry.path().as_str()) {
                    continue;
                }
                let suffix = if entry.entry_type() == EntryType::Directory {
                    "/"
                } else {
                    ""
                };
                let shown = if is_source {
                    migration_display(entry.path())
                } else {
                    entry.path().as_str().to_owned()
                };
                lines.push(format!("{shown}{suffix}"));
            }
            lines.sort();
            self.run
                .deduplicated(&call, ToolOutput::text(lines.join("\n")))
        })
    }
}

struct SemanticFindTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticFindTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticFindTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "find",
            "Find files in the workspace matching a pattern.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "pattern": { "type": "string", "description": "Case-insensitive file path substring; \"*\" matches every file." }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let root = self.run.parse_path(&call.arguments)?;
            deny_private_read(&root)?;
            let pattern = call
                .arguments
                .get("pattern")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let (workspace, root, is_source) = self.run.resolve_read(&root)?;
            let mut queue = vec![root];
            let mut matches = Vec::new();
            while let Some(directory) = queue.pop() {
                if context.cancel.is_cancelled() {
                    return Err(ToolError::Cancelled);
                }
                let entries = match workspace.list(&directory).await {
                    Ok(entries) => entries,
                    Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
                    Err(error) => return Err(workspace_tool_error(error)),
                };
                for entry in entries {
                    let relative = entry.path().as_str();
                    if is_private_path(relative) {
                        continue;
                    }
                    if entry.entry_type() == EntryType::Directory {
                        queue.push(entry.path().clone());
                    } else if pattern.is_empty()
                        || pattern == "*"
                        || relative.to_ascii_lowercase().contains(&pattern)
                    {
                        let shown = if is_source {
                            migration_display(entry.path())
                        } else {
                            relative.to_owned()
                        };
                        matches.push(shown);
                        if matches.len() >= MAX_FIND_RESULTS {
                            break;
                        }
                    }
                }
                if matches.len() >= MAX_FIND_RESULTS {
                    break;
                }
            }
            matches.sort();
            self.run
                .deduplicated(&call, ToolOutput::text(matches.join("\n")))
        })
    }
}

struct SemanticGrepTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticGrepTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticGrepTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "grep",
            "Search text files in the workspace for a substring.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "ignoreCase": { "type": "boolean" }
                },
                "required": ["pattern"]
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let pattern = call
                .arguments
                .get("pattern")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| ToolError::InvalidArguments("pattern".to_owned()))?;
            let ignore_case = call
                .arguments
                .get("ignoreCase")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let needle = if ignore_case {
                pattern.to_ascii_lowercase()
            } else {
                pattern.to_owned()
            };
            let root = self.run.parse_path(&call.arguments)?;
            deny_private_read(&root)?;
            let (workspace, root, is_source) = self.run.resolve_read(&root)?;
            let mut queue = vec![root];
            let mut hits = Vec::new();
            while let Some(directory) = queue.pop() {
                if context.cancel.is_cancelled() {
                    return Err(ToolError::Cancelled);
                }
                let entries = match workspace.list(&directory).await {
                    Ok(entries) => entries,
                    Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
                    Err(error) => return Err(workspace_tool_error(error)),
                };
                for entry in entries {
                    let relative = entry.path().as_str();
                    if is_private_path(relative) {
                        continue;
                    }
                    if entry.entry_type() == EntryType::Directory {
                        queue.push(entry.path().clone());
                        continue;
                    }
                    if entry.entry_type() != EntryType::File {
                        continue;
                    }
                    let content = match workspace
                        .read_limited(entry.path(), MAX_READ_BYTES as u64, &context.cancel)
                        .await
                    {
                        Ok(content) => content,
                        Err(WorkspaceError::Cancelled) => return Err(ToolError::Cancelled),
                        Err(_) => continue,
                    };
                    let (bytes, _) = content.into_parts();
                    let Ok(text) = String::from_utf8(bytes) else {
                        continue;
                    };
                    for (index, line) in text.lines().enumerate() {
                        let matched = if ignore_case {
                            line.to_ascii_lowercase().contains(&needle)
                        } else {
                            line.contains(&needle)
                        };
                        if matched {
                            let shown = if is_source {
                                migration_display(entry.path())
                            } else {
                                relative.to_owned()
                            };
                            hits.push(format!("{shown}:{}:{line}", index + 1));
                            if hits.len() >= MAX_GREP_RESULTS {
                                break;
                            }
                        }
                    }
                    if hits.len() >= MAX_GREP_RESULTS {
                        break;
                    }
                }
                if hits.len() >= MAX_GREP_RESULTS {
                    break;
                }
            }
            self.run
                .deduplicated(&call, ToolOutput::text(hits.join("\n")))
        })
    }
}

struct SemanticWriteTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticWriteTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticWriteTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "write",
            "Write a semantic source file using an observed revision or an absence claim. During a legacy migration, sourcePath copies a read-only legacy file into media/imports/ instead of taking content.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "content": { "type": "string" },
                    "sourcePath": { "type": "string" },
                    "expectedRevision": { "type": ["string", "null"] }
                },
                "required": ["path", "expectedRevision"]
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            if let Some(cached) = self.run.check_deduplicated(&call)? {
                return Ok(cached);
            }
            let path = self.run.required_path(&call.arguments)?;
            deny_reserved_write(&path)?;
            self.run.deny_migration_path(&path)?;
            let source_path = call
                .arguments
                .get("sourcePath")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty());
            let bytes = match source_path {
                Some(source_text) => {
                    if !path.as_str().starts_with("media/imports/") {
                        return Err(ToolError::InvalidArguments(
                            "path: sourcePath requires the path to be under media/imports/"
                                .to_owned(),
                        ));
                    }
                    let source_path = normalize_agent_path(source_text, &self.run.project_root()?)
                        .map_err(|_| ToolError::InvalidArguments("sourcePath".to_owned()))?;
                    let relative = migration_relative(&source_path)?
                        .ok_or_else(|| ToolError::InvalidArguments("sourcePath".to_owned()))?;
                    let relative_text = relative.as_str();
                    if is_private_path(relative_text)
                        || !(relative_text.starts_with("assets/")
                            || relative_text.starts_with("media/"))
                    {
                        return Err(ToolError::Denied(
                            "agent.migration_media_source_invalid".to_owned(),
                        ));
                    }
                    let source = self.run.migration_source().ok_or_else(|| {
                        ToolError::Denied("agent.migration_source_unavailable".to_owned())
                    })?;
                    let content = source
                        .workspace
                        .read_limited(&relative, MAX_MIGRATION_MEDIA_BYTES, &context.cancel)
                        .await
                        .map_err(|error| match error {
                            WorkspaceError::FileTooLarge => {
                                ToolError::Failed("app.file_too_large".to_owned())
                            }
                            other => workspace_tool_error(other),
                        })?;
                    content.into_parts().0
                }
                None => call
                    .arguments
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::InvalidArguments("content".to_owned()))?
                    .as_bytes()
                    .to_vec(),
            };
            let expected = call
                .arguments
                .get("expectedRevision")
                .ok_or_else(|| ToolError::InvalidArguments("expectedRevision".to_owned()))?;
            let edit = match expected {
                Value::Null => {
                    let workspace = self.run.workspace()?;
                    match workspace.stat(&path).await {
                        Ok(Some(_)) => {
                            let current = match workspace
                                .read_limited(&path, MAX_CACHED_BASE_BYTES as u64, &context.cancel)
                                .await
                            {
                                Ok(content) => Some(content),
                                Err(WorkspaceError::Cancelled) => return Err(ToolError::Cancelled),
                                Err(_) => None,
                            };
                            return Ok(create_collision_output(&path, current));
                        }
                        Ok(None) | Err(WorkspaceError::NotFound) => WorkspaceFileEdit::Create {
                            path: path.as_str().to_owned(),
                            bytes,
                        },
                        Err(error) => return Err(workspace_tool_error(error)),
                    }
                }
                Value::String(revision) => {
                    if source_path.is_some() {
                        return Err(ToolError::InvalidArguments("expectedRevision".to_owned()));
                    }
                    let observed = self.run.cached(&path, revision)?;
                    WorkspaceFileEdit::Replace {
                        path: path.as_str().to_owned(),
                        base: observed.bytes.to_vec(),
                        observed_revision: observed.revision.as_str().to_owned(),
                        bytes,
                    }
                }
                _ => return Err(ToolError::InvalidArguments("expectedRevision".to_owned())),
            };
            let handle = self.run.app_handle()?;
            let turn = SemanticToolRun::turn_key(&context);
            let output = handle
                .apply_agent_file_batch(
                    self.run.epoch.clone(),
                    turn,
                    vec![edit],
                    context.cancel.clone(),
                )
                .await?;
            if self
                .run
                .refresh_observed(&path, &context.cancel)
                .await
                .is_err()
            {
                self.run.forget(&path);
            }
            let output = augment_repair_token(&handle, output, &path);
            self.run.deduplicated(&call, output)
        })
    }
}

struct SemanticEditTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticEditTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticEditTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "edit",
            "Replace one unique exact text span inside a semantic source file.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "oldText": { "type": "string" },
                    "newText": { "type": "string" },
                    "expectedRevision": { "type": "string" }
                },
                "required": ["path", "oldText", "newText", "expectedRevision"]
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            if let Some(cached) = self.run.check_deduplicated(&call)? {
                return Ok(cached);
            }
            let path = self.run.required_path(&call.arguments)?;
            deny_reserved_write(&path)?;
            self.run.deny_migration_path(&path)?;
            let old_text = call
                .arguments
                .get("oldText")
                .or_else(|| call.arguments.get("old_text"))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| ToolError::InvalidArguments("oldText".to_owned()))?;
            let new_text = call
                .arguments
                .get("newText")
                .or_else(|| call.arguments.get("new_text"))
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("newText".to_owned()))?;
            let revision = call
                .arguments
                .get("expectedRevision")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("expectedRevision".to_owned()))?;
            let observed = self.run.cached(&path, revision)?;
            let text = std::str::from_utf8(&observed.bytes)
                .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))?;
            match overlapping_match_count(text, old_text) {
                0 => {
                    return Ok(ToolOutput::failure(
                        "app.edit_target_not_found: read the file again and retry",
                    ));
                }
                1 => {}
                _ => {
                    return Ok(ToolOutput::failure(
                        "app.edit_target_ambiguous: include more surrounding text",
                    ));
                }
            }
            let updated = text.replacen(old_text, new_text, 1);
            let edit = WorkspaceFileEdit::Replace {
                path: path.as_str().to_owned(),
                base: observed.bytes.to_vec(),
                observed_revision: observed.revision.as_str().to_owned(),
                bytes: updated.into_bytes(),
            };
            let handle = self.run.app_handle()?;
            let turn = SemanticToolRun::turn_key(&context);
            let output = handle
                .apply_agent_file_batch(
                    self.run.epoch.clone(),
                    turn,
                    vec![edit],
                    context.cancel.clone(),
                )
                .await?;
            if self
                .run
                .refresh_observed(&path, &context.cancel)
                .await
                .is_err()
            {
                self.run.forget(&path);
            }
            let output = augment_repair_token(&handle, output, &path);
            self.run.deduplicated(&call, output)
        })
    }
}

struct SemanticRenameTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticRenameTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticRenameTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "semantic_rename",
            "Rename a semantic symbol or repair references after a hand-edited root id.",
            json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "canvas": { "type": "string" },
                    "repairLast": {
                        "type": "object",
                        "properties": {
                            "path": { "type": "string", "description": PATH_DESCRIPTION },
                            "revision": { "type": "string" }
                        },
                        "required": ["path", "revision"]
                    }
                }
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            if let Some(cached) = self.run.check_deduplicated(&call)? {
                return Ok(cached);
            }
            let request = parse_rename_request(&call.arguments, &self.run)?;
            let repair_path = match &request {
                crate::SemanticRenameRequest::RepairLast { path, .. } => Some(path.clone()),
                crate::SemanticRenameRequest::Rename { .. } => None,
            };
            let handle = self.run.app_handle()?;
            let turn = SemanticToolRun::turn_key(&context);
            match handle
                .rename_for_agent(
                    self.run.epoch.clone(),
                    turn,
                    request,
                    context.cancel.clone(),
                )
                .await
            {
                Ok((receipt, snapshot)) => {
                    let details = mutation_details(&handle, &snapshot, &receipt, &[]);
                    let omitted = details
                        .get("diagnosticsOmitted")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let mut summary = format!(
                        "renamed in transaction {} at snapshot {}",
                        receipt.transaction().as_str(),
                        snapshot.version()
                    );
                    if omitted > 0 {
                        summary.push_str(&format!(
                            "\n{omitted} more diagnostics; run semantic_query with diagnosticsPath to list them"
                        ));
                    }
                    let output = ToolOutput::text(summary).with_details(details);
                    self.run.deduplicated(&call, output)
                }
                Err(AgentEditError::Conflict(conflict)) => {
                    let details = json!({
                        "status": "conflict",
                        "code": "project_model.revision_conflict",
                        "path": conflict.path().as_str(),
                        "revision": conflict.revision().map(|revision| revision.as_str().to_owned()),
                        "ranges": conflict.ranges().iter().map(|range| json!([range.start, range.end])).collect::<Vec<_>>(),
                        "fragment": conflict.fragment(),
                        "hint": "read the file again and retry",
                    });
                    let output = ToolOutput::failure(format!(
                        "project_model.revision_conflict: {}",
                        conflict.path().as_str()
                    ))
                    .with_details(details);
                    self.run.deduplicated(&call, output)
                }
                Err(AgentEditError::Manifest(diagnostics)) => {
                    let details = json!({
                        "status": "failed",
                        "code": "project_model.invalid_manifest",
                        "diagnostics": diagnostics.iter().map(|diagnostic| json!({
                            "code": diagnostic.code().as_str(),
                            "severity": diagnostic.severity().as_str(),
                            "range": [diagnostic.range().start, diagnostic.range().end],
                            "field": diagnostic.field(),
                            "expected": diagnostic.expected(),
                        })).collect::<Vec<_>>(),
                    });
                    let output = ToolOutput::failure(
                        "project_model.invalid_manifest: the manifest cannot be read",
                    )
                    .with_details(details);
                    self.run.deduplicated(&call, output)
                }
                Err(AgentEditError::Error(error)) => {
                    if context.cancel.is_cancelled() {
                        Err(ToolError::Cancelled)
                    } else if let Some(path) = repair_path {
                        let details = repair_failure_details(&handle, &path, &error);
                        let output = ToolOutput::failure(format!(
                            "{}: {}",
                            error.code().as_str(),
                            path.as_str()
                        ))
                        .with_details(details);
                        self.run.deduplicated(&call, output)
                    } else {
                        Err(ToolError::Failed(error.code().as_str().to_owned()))
                    }
                }
            }
        })
    }
}

fn parse_rename_request(
    arguments: &Value,
    run: &SemanticToolRun,
) -> Result<crate::SemanticRenameRequest, ToolError> {
    let repair = arguments.get("repairLast").filter(|value| !value.is_null());
    let has_rename = arguments.get("from").is_some() || arguments.get("to").is_some();
    match (repair, has_rename) {
        (Some(repair), false) => {
            let path = repair
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("repairLast.path".to_owned()))?;
            let path = normalize_agent_path(path, &run.project_root()?)
                .map_err(|_| ToolError::InvalidArguments("repairLast.path".to_owned()))?;
            let provided = repair
                .get("revision")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("repairLast.revision".to_owned()))?;
            let handle = run.app_handle()?;
            let current = handle
                .semantic_source_revision(&path)
                .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?
                .ok_or_else(|| ToolError::Failed("project_model.revision_conflict".to_owned()))?;
            if current.as_str() != provided {
                return Err(ToolError::Failed(
                    "project_model.revision_conflict".to_owned(),
                ));
            }
            Ok(crate::SemanticRenameRequest::repair_last(path, current))
        }
        (None, true) => {
            let to = arguments
                .get("to")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("to".to_owned()))?;
            let to = parse_id(to).map_err(|_| ToolError::InvalidArguments("to".to_owned()))?;
            let from = match arguments.get("canvas").and_then(Value::as_str) {
                Some(canvas) => {
                    if arguments.get("from").is_some() {
                        return Err(ToolError::InvalidArguments("canvas".to_owned()));
                    }
                    RenameSubject::Canvas(
                        parse_id(canvas)
                            .map_err(|_| ToolError::InvalidArguments("canvas".to_owned()))?,
                    )
                }
                None => {
                    let from = arguments
                        .get("from")
                        .and_then(Value::as_str)
                        .ok_or_else(|| ToolError::InvalidArguments("from".to_owned()))?;
                    match parse_target(from) {
                        Ok(target) => RenameSubject::Reference(target),
                        Err(_) => RenameSubject::Reference(Target::symbol(
                            parse_id(from)
                                .map_err(|_| ToolError::InvalidArguments("from".to_owned()))?,
                            Vec::new(),
                        )),
                    }
                }
            };
            Ok(crate::SemanticRenameRequest::rename(from, to))
        }
        (Some(_), true) => Err(ToolError::InvalidArguments("from".to_owned())),
        (None, false) => Err(ToolError::InvalidArguments("from".to_owned())),
    }
}

struct SemanticQueryTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticQueryTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

struct QueryArguments {
    search: Option<String>,
    category: Option<String>,
    target: Option<String>,
    suggest_id_for: Option<String>,
    diagnostics_path: Option<String>,
    limit: usize,
    cursor: Option<String>,
}

impl QueryArguments {
    fn parse(value: &Value) -> Result<Self, ToolError> {
        let object = value
            .as_object()
            .ok_or_else(|| ToolError::InvalidArguments("query".to_owned()))?;
        let limit = object
            .get("limit")
            .and_then(Value::as_u64)
            .map(|limit| usize::try_from(limit).unwrap_or(DEFAULT_QUERY_LIMIT))
            .unwrap_or(DEFAULT_QUERY_LIMIT)
            .clamp(1, MAXIMUM_QUERY_LIMIT);
        Ok(Self {
            search: string_field(object, "search"),
            category: string_field(object, "category"),
            target: string_field(object, "target"),
            suggest_id_for: string_field(object, "suggestIdFor"),
            diagnostics_path: string_field(object, "diagnosticsPath"),
            limit,
            cursor: string_field(object, "cursor"),
        })
    }

    fn signature(&self) -> String {
        json!([
            self.search,
            self.category,
            self.target,
            self.suggest_id_for,
            self.diagnostics_path,
        ])
        .to_string()
    }
}

impl Tool for SemanticQueryTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "semantic_query",
            "Query symbols, ids, aliases and diagnostics in the project model.",
            json!({
                "type": "object",
                "properties": {
                    "search": { "type": "string" },
                    "category": { "type": "string" },
                    "target": { "type": "string" },
                    "suggestIdFor": { "type": "string" },
                    "diagnosticsPath": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 },
                    "cursor": { "type": "string" }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let arguments = QueryArguments::parse(&call.arguments)?;
            let snapshot = self.run.snapshot()?;
            let offset = query_offset(&arguments, &snapshot, &self.run.epoch)?;
            let value = if let Some(path) = &arguments.diagnostics_path {
                diagnostics_query(&snapshot, &self.run.epoch, path, &arguments, offset)?
            } else if let Some(target) = &arguments.target {
                target_query(&snapshot, target)?
            } else if let Some(name) = &arguments.suggest_id_for {
                suggest_query(&snapshot, name, &arguments)?
            } else {
                symbol_query(&snapshot, &self.run.epoch, &arguments, offset)?
            };
            let output = ToolOutput::text(value.to_string()).with_details(value);
            self.run.deduplicated(&call, output)
        })
    }
}

struct SemanticCanvasQueryTool {
    run: Arc<SemanticToolRun>,
}

impl SemanticCanvasQueryTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for SemanticCanvasQueryTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "getCanvas",
            "Get a semantic canvas overview and its node layout.",
            json!({
                "type": "object",
                "properties": { "canvasId": { "type": "string" } }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let path = resolve_semantic_canvas(&self.run, &call.arguments, &context.cancel).await?;
            let workspace = self.run.workspace()?;
            let observed = self.run.observe(&workspace, &path, &context.cancel).await?;
            let document = CanvasDocumentV2::parse(&observed.bytes)
                .map_err(|_| ToolError::Failed("agent.canvas_invalid".to_owned()))?;
            let nodes = document
                .nodes()
                .iter()
                .map(|node| {
                    json!({
                        "id": node.id().as_str(),
                        "type": canvas_node_type_name(node.node_type()),
                        "x": node.position().x(),
                        "y": node.position().y(),
                    })
                })
                .collect::<Vec<_>>();
            let value = json!({
                "path": path.as_str(),
                "revision": observed.revision.as_str(),
                "id": document.id(),
                "name": document.name(),
                "canvasId": document.id(),
                "nodeCount": nodes.len(),
                "nodes": nodes,
            });
            self.run.deduplicated(
                &call,
                ToolOutput::text(value.to_string()).with_details(value),
            )
        })
    }
}

#[derive(Clone, Copy)]
enum SemanticCanvasOperation {
    AddNode,
    UpdateNode,
    DeleteNodes,
    MoveNodes,
    SetViewport,
}

struct SemanticCanvasTool {
    run: Arc<SemanticToolRun>,
    operation: SemanticCanvasOperation,
}

impl SemanticCanvasTool {
    fn new(run: Arc<SemanticToolRun>, operation: SemanticCanvasOperation) -> Self {
        Self { run, operation }
    }
}

impl Tool for SemanticCanvasTool {
    fn definition(&self) -> ToolDefinition {
        let (name, parameters) = match self.operation {
            SemanticCanvasOperation::AddNode => (
                "addCanvasNode",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "id": { "type": "string" },
                        "nodeType": { "type": "string" },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "data": { "type": "object" }
                    },
                    "required": ["id", "nodeType"]
                }),
            ),
            SemanticCanvasOperation::UpdateNode => (
                "updateCanvasNode",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "id": { "type": "string" },
                        "nodeType": { "type": "string" },
                        "data": { "type": "object" }
                    },
                    "required": ["id", "nodeType", "data"]
                }),
            ),
            SemanticCanvasOperation::DeleteNodes => (
                "deleteCanvasNodes",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["ids"]
                }),
            ),
            SemanticCanvasOperation::MoveNodes => (
                "moveCanvasNodes",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "moves": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string" },
                                    "x": { "type": "number" },
                                    "y": { "type": "number" }
                                },
                                "required": ["id", "x", "y"]
                            }
                        }
                    },
                    "required": ["moves"]
                }),
            ),
            SemanticCanvasOperation::SetViewport => (
                "setCanvasViewport",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "zoom": { "type": "number" }
                    },
                    "required": ["x", "y", "zoom"]
                }),
            ),
        };
        ToolDefinition::new(
            name,
            "Apply a layout change to a semantic canvas.",
            parameters,
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            if let Some(cached) = self.run.check_deduplicated(&call)? {
                return Ok(cached);
            }
            let path = resolve_semantic_canvas(&self.run, &call.arguments, &context.cancel).await?;
            let output = match self.operation {
                SemanticCanvasOperation::SetViewport => {
                    set_canvas_viewport(&self.run, &path, &call.arguments).await?
                }
                SemanticCanvasOperation::AddNode
                | SemanticCanvasOperation::UpdateNode
                | SemanticCanvasOperation::DeleteNodes
                | SemanticCanvasOperation::MoveNodes => {
                    apply_canvas_patch(&self.run, &context, &path, self.operation, &call.arguments)
                        .await?
                }
            };
            self.run.deduplicated(&call, output)
        })
    }
}

async fn apply_canvas_patch(
    run: &SemanticToolRun,
    context: &ToolContext,
    path: &WorkspacePath,
    operation: SemanticCanvasOperation,
    arguments: &Value,
) -> Result<ToolOutput, ToolError> {
    let workspace = run.workspace()?;
    let observed = run.observe(&workspace, path, &context.cancel).await?;
    let document = CanvasDocumentV2::parse(&observed.bytes)
        .map_err(|_| ToolError::Failed("agent.canvas_invalid".to_owned()))?;
    let mut patches = Vec::new();
    match operation {
        SemanticCanvasOperation::AddNode => {
            let id = canvas_node_id(arguments)?;
            let data = canvas_node_data(arguments)?;
            let position = canvas_point(arguments)?;
            let index = document.nodes().len();
            patches.push(ViewPatch::AddNode {
                index,
                node: CanvasNode::new(id, data, position),
            });
        }
        SemanticCanvasOperation::UpdateNode => {
            let id = canvas_node_id(arguments)?;
            let data = canvas_node_data(arguments)?;
            patches.push(ViewPatch::SetData { node: id, data });
        }
        SemanticCanvasOperation::DeleteNodes => {
            let items = arguments
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
                patches.push(ViewPatch::RemoveNode {
                    node: NodeId::parse(text)
                        .map_err(|_| ToolError::InvalidArguments("ids".to_owned()))?,
                });
            }
        }
        SemanticCanvasOperation::MoveNodes => {
            let items = arguments
                .get("moves")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("moves".to_owned()))?;
            for item in items {
                let id = canvas_node_id(item)?;
                let position = canvas_point(item)?;
                patches.push(ViewPatch::MoveNode { node: id, position });
            }
        }
        SemanticCanvasOperation::SetViewport => {}
    }
    let snapshot = run.snapshot()?;
    let scope = crate::semantic_canvas::canvas_scope(&path)
        .ok_or_else(|| ToolError::Failed("app.invalid_path".to_owned()))?;
    crate::semantic_canvas::validate_canvas_patches(&snapshot, &scope, &patches)
        .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
    let (bytes, _) = crate::semantic_canvas::encode_canvas_patches(&document, &patches)
        .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
    let edit = WorkspaceFileEdit::Replace {
        path: path.as_str().to_owned(),
        base: observed.bytes.to_vec(),
        observed_revision: observed.revision.as_str().to_owned(),
        bytes,
    };
    let handle = run.app_handle()?;
    let turn = SemanticToolRun::turn_key(context);
    let output = handle
        .apply_agent_file_batch(run.epoch.clone(), turn, vec![edit], context.cancel.clone())
        .await?;
    if run.refresh_observed(path, &context.cancel).await.is_err() {
        run.forget(path);
    }
    Ok(output)
}

async fn set_canvas_viewport(
    run: &SemanticToolRun,
    path: &WorkspacePath,
    arguments: &Value,
) -> Result<ToolOutput, ToolError> {
    let viewport = canvas_viewport(arguments)?;
    let handle = run.app_handle()?;
    let canvas = path.clone();
    handle
        .update_local_project_state(move |state| {
            state.set_viewport(canvas.as_str(), viewport);
            Ok(())
        })
        .await
        .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
    let details = json!({
        "canvas": path.as_str(),
        "viewportChanged": true,
        "x": viewport.x(),
        "y": viewport.y(),
        "zoom": viewport.zoom(),
    });
    Ok(ToolOutput::text(details.to_string()).with_details(details))
}

async fn resolve_semantic_canvas(
    run: &SemanticToolRun,
    arguments: &Value,
    cancel: &CancellationToken,
) -> Result<WorkspacePath, ToolError> {
    let requested = arguments.get("canvasId").and_then(Value::as_str);
    let workspace = run.workspace()?;
    let last = run
        .app_handle()
        .ok()
        .and_then(|handle| handle.local_project_state().ok())
        .and_then(|state| state.last_canvas().map(str::to_owned));
    crate::semantic_canvas::resolve_canvas_path(
        &workspace,
        requested,
        run.default_canvas.as_deref(),
        last.as_deref(),
        cancel,
    )
    .await
    .map_err(|error| {
        if error.code().as_str() == "app.cancelled" {
            ToolError::Cancelled
        } else {
            ToolError::Failed(error.code().as_str().to_owned())
        }
    })
}

fn canvas_node_type_name(node_type: CanvasNodeType) -> &'static str {
    match node_type {
        CanvasNodeType::Reference => "ref",
        CanvasNodeType::Media => "media",
        CanvasNodeType::Note => "note",
        CanvasNodeType::Group => "group",
        CanvasNodeType::Previz => "previz",
        _ => "unknown",
    }
}

fn canvas_node_id(arguments: &Value) -> Result<NodeId, ToolError> {
    let text = arguments
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArguments("id".to_owned()))?;
    NodeId::parse(text).map_err(|_| ToolError::InvalidArguments("id".to_owned()))
}

fn canvas_point(arguments: &Value) -> Result<Point, ToolError> {
    let x = arguments.get("x").and_then(Value::as_f64).unwrap_or(0.0);
    let y = arguments.get("y").and_then(Value::as_f64).unwrap_or(0.0);
    Point::new(x, y).map_err(|_| ToolError::InvalidArguments("position".to_owned()))
}

fn canvas_viewport(arguments: &Value) -> Result<Viewport, ToolError> {
    let x = arguments
        .get("x")
        .and_then(Value::as_f64)
        .ok_or_else(|| ToolError::InvalidArguments("x".to_owned()))?;
    let y = arguments
        .get("y")
        .and_then(Value::as_f64)
        .ok_or_else(|| ToolError::InvalidArguments("y".to_owned()))?;
    let zoom = arguments
        .get("zoom")
        .and_then(Value::as_f64)
        .ok_or_else(|| ToolError::InvalidArguments("zoom".to_owned()))?;
    Viewport::new(x, y, zoom).map_err(|_| ToolError::InvalidArguments("viewport".to_owned()))
}

fn canvas_node_data(arguments: &Value) -> Result<CanvasNodeData, ToolError> {
    let node_type = arguments
        .get("nodeType")
        .or_else(|| arguments.get("type"))
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::InvalidArguments("nodeType".to_owned()))?;
    let data = arguments
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| ToolError::InvalidArguments("data".to_owned()))?;
    match node_type {
        "ref" | "reference" => {
            let target = required_text(data, "target")?;
            let mut view = ReferenceView::new(target)
                .map_err(|_| ToolError::InvalidArguments("data.target".to_owned()))?;
            if let Some(active_variant) = data
                .get("view")
                .and_then(Value::as_object)
                .and_then(|view| view.get("activeVariant"))
                .and_then(Value::as_str)
            {
                view = view
                    .with_active_variant(active_variant.to_owned())
                    .map_err(|_| ToolError::InvalidArguments("data.view".to_owned()))?;
            }
            if let Some(collapsed) = data
                .get("view")
                .and_then(Value::as_object)
                .and_then(|view| view.get("collapsed"))
                .and_then(Value::as_bool)
            {
                view = view.with_collapsed(collapsed);
            }
            Ok(CanvasNodeData::Reference(view))
        }
        "media" => {
            let src = required_text(data, "src")?;
            let mut media = MediaContent::new(src)
                .map_err(|_| ToolError::InvalidArguments("data.src".to_owned()))?;
            if let Some(label) = data.get("label").and_then(Value::as_str) {
                media = media
                    .with_label(label.to_owned())
                    .map_err(|_| ToolError::InvalidArguments("data.label".to_owned()))?;
            }
            Ok(CanvasNodeData::Media(media))
        }
        "note" => {
            let text = data
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("data.text".to_owned()))?;
            Ok(CanvasNodeData::Note(NoteContent::new(text.to_owned())))
        }
        "group" => {
            let mut group = GroupContent::new();
            if let Some(name) = data.get("name").and_then(Value::as_str) {
                group = group
                    .with_name(name.to_owned())
                    .map_err(|_| ToolError::InvalidArguments("data.name".to_owned()))?;
            }
            if let Some(style) = data.get("style").and_then(Value::as_object) {
                group = group.with_style(GroupStyle::new(style.clone()));
            }
            Ok(CanvasNodeData::Group(group))
        }
        "previz" => {
            let src = required_text(data, "src")?;
            let mut scene = PrevizContent::new(src)
                .map_err(|_| ToolError::InvalidArguments("data.src".to_owned()))?;
            if let Some(name) = data.get("name").and_then(Value::as_str) {
                scene = scene
                    .with_name(name.to_owned())
                    .map_err(|_| ToolError::InvalidArguments("data.name".to_owned()))?;
            }
            Ok(CanvasNodeData::Previz(scene))
        }
        _ => Err(ToolError::InvalidArguments("nodeType".to_owned())),
    }
}

fn required_text(object: &Map<String, Value>, field: &str) -> Result<String, ToolError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| ToolError::InvalidArguments(format!("data.{field}")))
}

fn string_field(object: &Map<String, Value>, field: &str) -> Option<String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
}

fn symbol_query(
    snapshot: &SemanticSnapshot,
    epoch: &ProjectEpoch,
    arguments: &QueryArguments,
    offset: usize,
) -> Result<Value, ToolError> {
    let category = arguments
        .category
        .as_deref()
        .map(parse_category)
        .transpose()?;
    let needle = arguments
        .search
        .as_deref()
        .map(normalize_search_text)
        .unwrap_or_default();
    let rows = if arguments.search.is_some() {
        snapshot.symbols().collect()
    } else {
        collect_rows(snapshot, category)
    };
    let valid_roots = snapshot
        .core()
        .root_symbols()
        .map(|row| row.root().clone())
        .collect::<BTreeSet<_>>();
    let matched = rows
        .into_iter()
        .filter(|row| valid_roots.contains(row.root()))
        .filter(|row| category.is_none_or(|category| row.category() == category))
        .filter(|row| needle.is_empty() || row_matches(row, &needle))
        .collect::<Vec<_>>();
    let total = matched.len();
    let items = matched
        .iter()
        .skip(offset)
        .take(arguments.limit)
        .map(|row| symbol_value(snapshot, row))
        .collect::<Vec<_>>();
    let next = offset.saturating_add(items.len()) < total;
    let cursor = next.then(|| query_cursor(snapshot, epoch, arguments, offset + items.len()));
    Ok(json!({
        "project": snapshot.project_id(),
        "snapshotVersion": snapshot.version(),
        "total": total,
        "items": items,
        "nextCursor": cursor,
    }))
}

fn collect_rows(snapshot: &SemanticSnapshot, category: Option<SymbolCategory>) -> Vec<&SymbolRow> {
    match category {
        None
        | Some(SymbolCategory::Project)
        | Some(SymbolCategory::Entity)
        | Some(SymbolCategory::Media)
        | Some(SymbolCategory::GenerationNode)
        | Some(SymbolCategory::Document) => snapshot.core().root_symbols().collect(),
        Some(SymbolCategory::Variant)
        | Some(SymbolCategory::Section)
        | Some(SymbolCategory::TimeMarker) => snapshot.symbols().collect(),
        Some(_) => snapshot.symbols().collect(),
    }
}

fn parse_category(text: &str) -> Result<SymbolCategory, ToolError> {
    let normalized = text.trim().to_ascii_lowercase();
    Ok(match normalized.as_str() {
        "project" => SymbolCategory::Project,
        "entity" => SymbolCategory::Entity,
        "variant" => SymbolCategory::Variant,
        "media" => SymbolCategory::Media,
        "generation_node" | "generationnode" | "node" => SymbolCategory::GenerationNode,
        "document" => SymbolCategory::Document,
        "section" => SymbolCategory::Section,
        "time_marker" | "timemarker" | "marker" => SymbolCategory::TimeMarker,
        _ => return Err(ToolError::InvalidArguments("category".to_owned())),
    })
}

fn row_matches(row: &SymbolRow, needle: &str) -> bool {
    row_matches_forms(row.search(), needle)
}

fn row_matches_forms(forms: &SearchForms, needle: &str) -> bool {
    forms.normalized_name().contains(needle)
        || forms.aliases().iter().any(|alias| alias.contains(needle))
        || forms.pinyin().contains(needle)
        || forms.initials().contains(needle)
        || forms.id().contains(needle)
}

fn symbol_value(snapshot: &SemanticSnapshot, row: &SymbolRow) -> Value {
    let mut children = snapshot
        .symbols()
        .filter(|candidate| {
            candidate.root() == row.root()
                && candidate.members().len() == row.members().len() + 1
                && candidate.members().starts_with(row.members())
        })
        .collect::<Vec<_>>();
    children.sort_by(|left, right| {
        let left_default = left.members().last().is_some_and(SymbolId::is_base_variant);
        let right_default = right
            .members()
            .last()
            .is_some_and(SymbolId::is_base_variant);
        right_default
            .cmp(&left_default)
            .then_with(|| left.address().cmp(right.address()))
    });
    let members = children
        .into_iter()
        .map(|member| {
            json!({
                "id": member.root().as_str(),
                "name": member.display_name(),
                "address": member.address(),
                "canonicalAddress": member.address(),
                "category": member.category().as_str(),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "id": row.root().as_str(),
        "name": row.display_name(),
        "aliases": row.aliases(),
        "category": row.category().as_str(),
        "address": row.address(),
        "canonicalAddress": row.address(),
        "file": row.file(),
        "revision": row.revision(),
        "summary": row.summary(),
        "selectors": symbol_selectors(row.category()),
        "members": members,
    })
}

fn symbol_selectors(category: SymbolCategory) -> Vec<&'static str> {
    match category {
        SymbolCategory::GenerationNode => {
            vec!["first", "last", "image", "name", "summary", "desc"]
        }
        SymbolCategory::Entity | SymbolCategory::Variant => {
            vec!["name", "summary", "desc", "image"]
        }
        SymbolCategory::TimeMarker => vec!["name", "image"],
        SymbolCategory::Project
        | SymbolCategory::Media
        | SymbolCategory::Document
        | SymbolCategory::Section => vec!["name", "summary", "desc"],
        _ => vec!["name", "summary", "desc"],
    }
}

fn target_query(snapshot: &SemanticSnapshot, target: &str) -> Result<Value, ToolError> {
    let target =
        parse_target(target).map_err(|_| ToolError::InvalidArguments("target".to_owned()))?;
    match resolve(snapshot.core(), &target) {
        Ok(resolved) => Ok(json!({
            "project": snapshot.project_id(),
            "snapshotVersion": snapshot.version(),
            "target": target.as_str(),
            "item": resolved_value(snapshot, &resolved),
            "diagnostics": [],
        })),
        Err(diagnostic) => {
            let path = diagnostic
                .related()
                .iter()
                .find_map(|related| related.path())
                .unwrap_or("");
            Ok(json!({
                "project": snapshot.project_id(),
                "snapshotVersion": snapshot.version(),
                "target": target.as_str(),
                "item": Value::Null,
                "diagnostics": [diagnostic_value(snapshot, path, &diagnostic)],
            }))
        }
    }
}

fn resolved_value(snapshot: &SemanticSnapshot, resolved: &ResolvedTarget) -> Value {
    let root = resolved.target().root();
    let row = root.and_then(|root| snapshot.row(root.as_str()));
    json!({
        "id": root.map_or_else(|| resolved.address().to_owned(), |root| root.as_str().to_owned()),
        "name": resolved.display_name(),
        "aliases": row.map(|row| row.aliases().to_vec()).unwrap_or_default(),
        "category": resolved.category().as_str(),
        "address": resolved.target().as_str(),
        "canonicalAddress": resolved.address(),
        "summary": resolved.summary(),
        "description": resolved.description(),
        "selectors": symbol_selectors(resolved.category()),
    })
}

fn suggest_query(
    snapshot: &SemanticSnapshot,
    name: &str,
    arguments: &QueryArguments,
) -> Result<Value, ToolError> {
    let category = arguments
        .category
        .clone()
        .unwrap_or_else(|| "object".to_owned());
    let mut occupied = BTreeSet::new();
    for row in snapshot.symbols() {
        occupied.insert(row.root().clone());
    }
    let suggested = generate_id(name, &category, &occupied);
    Ok(json!({
        "project": snapshot.project_id(),
        "snapshotVersion": snapshot.version(),
        "suggestedId": suggested.as_str(),
        "category": category,
    }))
}

fn diagnostics_query(
    snapshot: &SemanticSnapshot,
    epoch: &ProjectEpoch,
    path: &str,
    arguments: &QueryArguments,
    offset: usize,
) -> Result<Value, ToolError> {
    let mut source = snapshot.diagnostics(path).to_vec();
    source.sort_by(|left, right| {
        left.range()
            .start
            .cmp(&right.range().start)
            .then_with(|| left.range().end.cmp(&right.range().end))
            .then_with(|| left.code().as_str().cmp(right.code().as_str()))
    });
    let diagnostics = source
        .iter()
        .map(|diagnostic| diagnostic_value(snapshot, path, diagnostic))
        .collect::<Vec<_>>();
    let total = diagnostics.len();
    let items = diagnostics
        .into_iter()
        .skip(offset)
        .take(arguments.limit)
        .collect::<Vec<_>>();
    let next = offset.saturating_add(items.len()) < total;
    let cursor = next.then(|| query_cursor(snapshot, epoch, arguments, offset + items.len()));
    Ok(json!({
        "project": snapshot.project_id(),
        "snapshotVersion": snapshot.version(),
        "path": path,
        "total": total,
        "items": items,
        "nextCursor": cursor,
    }))
}

fn query_cursor(
    snapshot: &SemanticSnapshot,
    epoch: &ProjectEpoch,
    arguments: &QueryArguments,
    offset: usize,
) -> String {
    json!([
        snapshot.project_id(),
        epoch.session(),
        snapshot.version(),
        arguments.signature(),
        offset,
    ])
    .to_string()
}

fn query_offset(
    arguments: &QueryArguments,
    snapshot: &SemanticSnapshot,
    epoch: &ProjectEpoch,
) -> Result<usize, ToolError> {
    let Some(cursor) = &arguments.cursor else {
        return Ok(0);
    };
    let value: Value = serde_json::from_str(cursor)
        .map_err(|_| ToolError::Failed("app.stale_cursor".to_owned()))?;
    let items = value
        .as_array()
        .ok_or_else(|| ToolError::Failed("app.stale_cursor".to_owned()))?;
    let signature = arguments.signature();
    if items.len() != 5
        || items[0].as_str() != Some(snapshot.project_id())
        || items[1].as_u64() != Some(epoch.session())
        || items[2].as_u64() != Some(snapshot.version())
        || items[3].as_str() != Some(signature.as_str())
    {
        return Err(ToolError::Failed("app.stale_cursor".to_owned()));
    }
    items[4]
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| ToolError::Failed("app.stale_cursor".to_owned()))
}

fn diagnostic_value(snapshot: &SemanticSnapshot, path: &str, diagnostic: &Diagnostic) -> Value {
    let converted = convert_diagnostic(snapshot, path, diagnostic);
    json!({
        "path": converted.path(),
        "revision": converted.revision(),
        "line": converted.line(),
        "column": converted.column(),
        "code": converted.code(),
        "message": converted.message(),
        "severity": converted.severity(),
        "range": converted.byte_range().map(|(start, end)| json!([start, end])),
        "fix": converted.fix().map(|fix| json!({
            "start": fix.start(),
            "end": fix.end(),
            "replacement": fix.replacement(),
        })),
        "pending": converted.pending(),
        "summary": converted.summary_line(),
    })
}

fn convert_diagnostic(
    snapshot: &SemanticSnapshot,
    path: &str,
    diagnostic: &Diagnostic,
) -> SemanticAgentDiagnostic {
    let (line, column) = line_column(
        snapshot.text(path).unwrap_or_default(),
        diagnostic.range().start,
    );
    let mut converted = SemanticAgentDiagnostic::new(
        path.to_owned(),
        diagnostic.revision().to_owned(),
        line,
        column,
        diagnostic.code().as_str().to_owned(),
        diagnostic_message(diagnostic),
    )
    .with_byte_range(diagnostic.range().start, diagnostic.range().end)
    .with_severity(diagnostic.severity().as_str());
    if let Some(fix) = diagnostic.fix() {
        converted = converted.with_fix(SemanticAgentFix::new(
            fix.range().start,
            fix.range().end,
            fix.replacement(),
        ));
    }
    converted
}

fn diagnostic_message(diagnostic: &Diagnostic) -> String {
    match (diagnostic.field(), diagnostic.expected()) {
        (Some(field), Some(expected)) => format!("field {field}: expected {expected}"),
        (Some(field), None) => format!("field {field}"),
        (None, Some(expected)) => format!("expected {expected}"),
        (None, None) => diagnostic.code().as_str().to_owned(),
    }
}

fn converted_diagnostics_value(diagnostics: &[SemanticAgentDiagnostic]) -> Value {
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
                    "fix": diagnostic.fix().map(|fix| json!({
                        "start": fix.start(),
                        "end": fix.end(),
                        "replacement": fix.replacement(),
                    })),
                    "summary": diagnostic.summary_line(),
                    "pending": diagnostic.pending(),
                })
            })
            .collect(),
    )
}

fn mutation_details(
    handle: &AppHandle,
    snapshot: &SemanticSnapshot,
    receipt: &crate::TransactionReceipt,
    changed: &[WorkspacePath],
) -> Value {
    let mut details = json!({
        "status": "committed",
        "transaction": receipt.transaction().as_str(),
        "version": receipt.version(),
        "snapshotVersion": snapshot.version(),
        "canUndo": receipt.can_undo(),
        "canRedo": receipt.can_redo(),
        "published": published_files(snapshot, receipt, changed),
    });
    let (diagnostics, omitted) = dependent_diagnostics(snapshot, receipt, changed);
    if let Some(object) = details.as_object_mut() {
        object.insert(
            "diagnostics".to_owned(),
            converted_diagnostics_value(&diagnostics),
        );
        object.insert("diagnosticsOmitted".to_owned(), Value::from(omitted));
        if let Some(token) = repair_token(handle, receipt, changed) {
            object.insert("repairLast".to_owned(), token);
        }
    }
    details
}

fn published_files(
    snapshot: &SemanticSnapshot,
    receipt: &crate::TransactionReceipt,
    changed: &[WorkspacePath],
) -> Vec<Value> {
    let mut paths = if changed.is_empty() {
        receipt.paths().to_vec()
    } else {
        changed.to_vec()
    };
    paths.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    paths.dedup();
    paths
        .into_iter()
        .map(|path| {
            let revision = snapshot
                .text(path.as_str())
                .map(|text| FileRevision::from_bytes(text.as_bytes()));
            json!({
                "path": path.as_str(),
                "revision": revision.map(|revision| revision.as_str().to_owned()),
            })
        })
        .collect()
}

fn dependent_diagnostics(
    snapshot: &SemanticSnapshot,
    receipt: &crate::TransactionReceipt,
    changed: &[WorkspacePath],
) -> (Vec<SemanticAgentDiagnostic>, usize) {
    let mut priority = BTreeMap::new();
    for path in changed {
        priority.insert(path.as_str().to_owned(), 0usize);
    }
    for path in receipt.paths() {
        priority.entry(path.as_str().to_owned()).or_insert(0);
    }
    let mut paths = priority.keys().cloned().collect::<Vec<_>>();
    let mut seen = priority.keys().cloned().collect::<BTreeSet<_>>();
    for row in snapshot.symbols() {
        if seen.insert(row.file().to_owned()) {
            paths.push(row.file().to_owned());
        }
    }
    let mut collected = Vec::new();
    for path in &paths {
        for diagnostic in snapshot.diagnostics(path) {
            collected.push((
                priority.get(path).copied().unwrap_or(1),
                convert_diagnostic(snapshot, path, diagnostic),
            ));
        }
    }
    order_diagnostics(collected)
}

fn order_diagnostics(
    mut collected: Vec<(usize, SemanticAgentDiagnostic)>,
) -> (Vec<SemanticAgentDiagnostic>, usize) {
    collected.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.path().cmp(right.1.path()))
            .then_with(|| {
                left.1
                    .byte_range()
                    .map(|range| range.0)
                    .cmp(&right.1.byte_range().map(|range| range.0))
            })
            .then_with(|| {
                left.1
                    .byte_range()
                    .map(|range| range.1)
                    .cmp(&right.1.byte_range().map(|range| range.1))
            })
            .then_with(|| left.1.code().cmp(right.1.code()))
    });
    let omitted = collected.len().saturating_sub(MAX_DIAGNOSTICS);
    let diagnostics = collected
        .into_iter()
        .take(MAX_DIAGNOSTICS)
        .map(|(_, diagnostic)| diagnostic)
        .collect();
    (diagnostics, omitted)
}

fn repair_failure_details(
    handle: &AppHandle,
    path: &WorkspacePath,
    error: &crate::AppError,
) -> Value {
    let mut details = json!({
        "status": "failed",
        "code": error.code().as_str(),
        "path": path.as_str(),
        "readHint": format!("Read {} again before retrying.", path.as_str()),
    });
    if let Some(relink) = relink_candidates(handle, path)
        && let Some(object) = details.as_object_mut()
    {
        object.insert("relink".to_owned(), relink);
    }
    details
}

fn relink_candidates(handle: &AppHandle, path: &WorkspacePath) -> Option<Value> {
    let semantic = handle.semantic_project().ok()?;
    let evidence = semantic.repair_evidence(path)?;
    let old_root = crate::semantic::root_identity(path, &evidence.before)?;
    let new_root = crate::semantic::root_identity(path, &evidence.after)?;
    if old_root == new_root {
        return None;
    }
    let snapshot = semantic.snapshot();
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    for (role, root) in [("old", &old_root), ("new", &new_root)] {
        for row in snapshot.symbols().filter(|row| row.root() == root) {
            if !seen.insert((role, row.address().to_owned())) {
                continue;
            }
            candidates.push(json!({
                "role": role,
                "id": row.root().as_str(),
                "name": row.display_name(),
                "category": row.category().as_str(),
                "address": row.address(),
                "file": row.file(),
                "revision": row.revision(),
                "range": [row.definition().start, row.definition().end],
            }));
        }
    }
    let mut related_paths = BTreeSet::new();
    related_paths.insert(path.as_str().to_owned());
    for row in snapshot.symbols() {
        if row.root() == &old_root || row.root() == &new_root {
            related_paths.insert(row.file().to_owned());
        }
    }
    for related_path in &related_paths {
        for diagnostic in snapshot.diagnostics(related_path) {
            for related in diagnostic.related() {
                let Some(related_path) = related.path() else {
                    continue;
                };
                let key = ("related", format!("{related_path}:{:?}", related.range()));
                if !seen.insert(key) {
                    continue;
                }
                candidates.push(json!({
                    "role": "related",
                    "id": Value::Null,
                    "name": Value::Null,
                    "category": Value::Null,
                    "address": Value::Null,
                    "file": related_path,
                    "revision": related.revision(),
                    "range": [related.range().start, related.range().end],
                }));
            }
        }
    }
    let repairs = snapshot
        .diagnostics(path.as_str())
        .iter()
        .flat_map(|diagnostic| project_model::code_actions(snapshot.core(), diagnostic))
        .flat_map(|repair| {
            let action = format!("{:?}", repair.action());
            repair
                .edits()
                .iter()
                .map(move |file| {
                    json!({
                        "action": action,
                        "path": file.path(),
                        "revision": file.revision(),
                        "edits": file.edits().iter().map(|edit| json!({
                            "range": [edit.range().start, edit.range().end],
                            "replacement": edit.replacement(),
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let diagnostics = snapshot
        .diagnostics(path.as_str())
        .iter()
        .map(|diagnostic| diagnostic_value(&snapshot, path.as_str(), diagnostic))
        .collect::<Vec<_>>();
    Some(json!({
        "oldId": old_root.as_str(),
        "newId": new_root.as_str(),
        "candidates": candidates,
        "diagnostics": diagnostics,
        "repairs": repairs,
    }))
}

fn repair_token(
    handle: &AppHandle,
    receipt: &crate::TransactionReceipt,
    changed: &[WorkspacePath],
) -> Option<Value> {
    let semantic = handle.semantic_project().ok()?;
    for path in changed.iter().chain(receipt.paths().iter()) {
        let Some(evidence) = semantic.repair_evidence(path) else {
            continue;
        };
        if semantic.source_revision(path).as_ref() == Some(&evidence.after_revision) {
            return Some(json!({
                "path": path.as_str(),
                "revision": evidence.after_revision.as_str(),
            }));
        }
    }
    None
}

fn augment_repair_token(
    handle: &AppHandle,
    mut output: ToolOutput,
    path: &WorkspacePath,
) -> ToolOutput {
    let Ok(semantic) = handle.semantic_project() else {
        return output;
    };
    let Some(evidence) = semantic.repair_evidence(path) else {
        return output;
    };
    if semantic.source_revision(path).as_ref() != Some(&evidence.after_revision) {
        return output;
    }
    let token = json!({
        "path": path.as_str(),
        "revision": evidence.after_revision.as_str(),
    });
    match output.details.as_mut() {
        Some(Value::Object(details)) => {
            details.insert("repairLast".to_owned(), token);
        }
        _ => {
            output.details = Some(json!({ "repairLast": token }));
        }
    }
    if let Some(ToolContent::Text(text)) = output.content.first_mut() {
        text.push_str(&format!(
            "\nrepairLast {} {}",
            path.as_str(),
            evidence.after_revision.as_str()
        ));
    }
    output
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

fn slice_lines(text: &str, offset: usize, limit: Option<usize>) -> String {
    let lines = text.split_inclusive('\n').collect::<Vec<_>>();
    if offset >= lines.len() {
        return String::new();
    }
    let end = limit
        .map(|count| offset.saturating_add(count).min(lines.len()))
        .unwrap_or(lines.len());
    let mut result = String::new();
    for line in &lines[offset..end] {
        if result.len() >= MAX_READ_BYTES {
            break;
        }
        let remaining = MAX_READ_BYTES.saturating_sub(result.len());
        let mut end = line.len().min(remaining);
        while end > 0 && !line.is_char_boundary(end) {
            end -= 1;
        }
        result.push_str(&line[..end]);
        if end < line.len() {
            break;
        }
    }
    result
}

fn overlapping_match_count(text: &str, needle: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while start < text.len() {
        let Some(found) = text[start..].find(needle) else {
            break;
        };
        count += 1;
        let position = start.saturating_add(found);
        let advance = text[position..].chars().next().map_or(1, char::len_utf8);
        start = position.saturating_add(advance);
    }
    count
}

fn agent_path_error() -> ToolError {
    ToolError::InvalidArguments(AGENT_PATH_HINT.to_owned())
}

pub(crate) fn normalize_agent_path(
    text: &str,
    project_root: &Path,
) -> Result<WorkspacePath, WorkspaceError> {
    if text.len() > MAX_AGENT_PATH_BYTES {
        return Err(WorkspaceError::InvalidPath);
    }
    let trimmed = text.trim();
    let segments = if Path::new(trimmed).is_absolute() {
        project_relative_segments(Path::new(trimmed), project_root)?
    } else {
        let mut segments = Vec::new();
        for segment in trimmed.split('/') {
            if segment.is_empty() || segment == "." {
                continue;
            }
            if segment == ".." {
                return Err(WorkspaceError::InvalidPath);
            }
            segments.push(segment.to_owned());
        }
        segments
    };
    WorkspacePath::parse(&segments.join("/"))
}

fn project_relative_segments(
    path: &Path,
    project_root: &Path,
) -> Result<Vec<String>, WorkspaceError> {
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(WorkspaceError::InvalidPath);
    }
    let root =
        std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let canonical = canonicalize_existing_prefix(path);
    let rest = match canonical.strip_prefix(&root) {
        Ok(rest) => rest.to_path_buf(),
        Err(_) => case_insensitive_relative(&canonical, &root)
            .ok_or(WorkspaceError::InvalidPath)?,
    };
    let mut segments = Vec::new();
    for component in rest.components() {
        match component {
            Component::Normal(part) => {
                segments.push(part.to_str().ok_or(WorkspaceError::InvalidPath)?.to_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(WorkspaceError::InvalidPath);
            }
        }
    }
    Ok(segments)
}

fn canonicalize_existing_prefix(path: &Path) -> PathBuf {
    for existing in path.ancestors() {
        if let Ok(canonical) = std::fs::canonicalize(existing) {
            return match path.strip_prefix(existing) {
                Ok(suffix) if !suffix.as_os_str().is_empty() => canonical.join(suffix),
                _ => canonical,
            };
        }
    }
    path.to_path_buf()
}

fn case_insensitive_relative(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut path_components = path.components();
    let mut matched = PathBuf::new();
    for root_component in root.components() {
        let path_component = path_components.next()?;
        if !components_match(path_component, root_component) {
            return None;
        }
        matched.push(path_component.as_os_str());
    }
    same_directory(&matched, root).then(|| path_components.as_path().to_path_buf())
}

fn components_match(left: Component<'_>, right: Component<'_>) -> bool {
    match (left, right) {
        (Component::Normal(left), Component::Normal(right)) => {
            match (left.to_str(), right.to_str()) {
                (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
                _ => left == right,
            }
        }
        (left, right) => left == right,
    }
}

#[cfg(unix)]
fn same_directory(left: &Path, right: &Path) -> bool {
    match (std::fs::metadata(left), std::fs::metadata(right)) {
        (Ok(left), Ok(right)) => left.dev() == right.dev() && left.ino() == right.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_directory(left: &Path, right: &Path) -> bool {
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn migration_relative(path: &WorkspacePath) -> Result<Option<WorkspacePath>, ToolError> {
    let text = path.as_str();
    if text == LEGACY_MOUNT {
        let root = WorkspacePath::parse("").map_err(|_| agent_path_error())?;
        return Ok(Some(root));
    }
    let Some(rest) = text.strip_prefix("legacy/") else {
        return Ok(None);
    };
    WorkspacePath::parse(rest)
        .map(Some)
        .map_err(|_| agent_path_error())
}

fn migration_display(path: &WorkspacePath) -> String {
    if path.as_str().is_empty() {
        format!("{LEGACY_MOUNT}/")
    } else {
        format!("{LEGACY_MOUNT}/{}", path.as_str())
    }
}

fn is_private_path(relative: &str) -> bool {
    relative.split('/').any(|segment| {
        PRIVATE_SEGMENTS
            .iter()
            .any(|private| segment.eq_ignore_ascii_case(private))
    })
}

fn deny_private_read(path: &WorkspacePath) -> Result<(), ToolError> {
    if is_private_path(path.as_str()) {
        return Err(ToolError::Denied("protected_path".to_owned()));
    }
    Ok(())
}

fn deny_reserved_write(path: &WorkspacePath) -> Result<(), ToolError> {
    let text = path.as_str();
    if text.is_empty() {
        return Err(ToolError::InvalidArguments(
            "path: the project root cannot be written".to_owned(),
        ));
    }
    let segments = text.split('/').collect::<Vec<_>>();
    let root_reserved = segments.first().is_some_and(|segment| {
        RESERVED_WRITE_SEGMENTS
            .iter()
            .any(|reserved| segment.eq_ignore_ascii_case(reserved))
    });
    let private = segments.iter().any(|segment| {
        PRIVATE_SEGMENTS
            .iter()
            .any(|private| segment.eq_ignore_ascii_case(private))
    });
    let scoped_results = segments.len() >= 4
        && segments[0].eq_ignore_ascii_case("canvases")
        && segments[2].eq_ignore_ascii_case("results");
    if root_reserved || private || scoped_results {
        return Err(ToolError::Denied("protected_path".to_owned()));
    }
    Ok(())
}

fn create_collision_output(path: &WorkspacePath, content: Option<FileContent>) -> ToolOutput {
    let (revision, fragment, truncated) = match content {
        Some(content) => {
            let (bytes, revision) = content.into_parts();
            let (fragment, truncated) = bounded_fragment(&bytes);
            (Some(revision.as_str().to_owned()), fragment, truncated)
        }
        None => (None, String::new(), false),
    };
    let mut summary = format!(
        "Revision conflict for {}: the path already exists.",
        path.as_str()
    );
    if let Some(revision) = &revision {
        summary.push_str(&format!(" Current revision {revision}."));
    }
    summary.push_str(" Read the file before replacing it.");
    if !fragment.is_empty() {
        summary.push_str("\nCurrent content:\n");
        summary.push_str(&fragment);
    }
    ToolOutput::failure(summary).with_details(json!({
        "status": "conflict",
        "code": "project_model.revision_conflict",
        "path": path.as_str(),
        "revision": revision,
        "ranges": [],
        "fragment": {
            "text": fragment,
            "truncated": truncated,
        },
        "readHint": format!("Read {} again before retrying.", path.as_str()),
    }))
}

fn bounded_fragment(bytes: &[u8]) -> (String, bool) {
    let text = String::from_utf8_lossy(bytes);
    if text.len() <= MAX_CONFLICT_FRAGMENT_BYTES {
        return (text.into_owned(), false);
    }
    let mut end = MAX_CONFLICT_FRAGMENT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

fn workspace_tool_error(error: WorkspaceError) -> ToolError {
    match error {
        WorkspaceError::Cancelled => ToolError::Cancelled,
        other => ToolError::Failed(other.code().as_str().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project_model::{
        CompileResult, MediaFacts, ModelSchema, SemanticSnapshot, SemanticUpdate, SourceFile,
        SymbolScope, parse_source_in_scope, update_snapshot,
    };
    use std::sync::Arc;

    fn node_diagnostics(
        snapshot: &SemanticSnapshot,
        path: &str,
        id: &str,
        schema: &ModelSchema,
        priority: usize,
        collected: &mut Vec<(usize, SemanticAgentDiagnostic)>,
    ) {
        let node = SymbolId::parse(id).expect("node id");
        let diagnostics = match project_model::compile(snapshot, &node, schema, &MediaFacts::new())
        {
            CompileResult::Invalid(diagnostics) => diagnostics,
            CompileResult::Pending(_) | CompileResult::Ready(_) => return,
            _ => return,
        };
        for diagnostic in diagnostics {
            collected.push((
                priority,
                SemanticAgentDiagnostic::new(
                    path.to_owned(),
                    diagnostic.revision().to_owned(),
                    1,
                    1,
                    diagnostic.code().as_str().to_owned(),
                    diagnostic_message(&diagnostic),
                )
                .with_byte_range(diagnostic.range().start, diagnostic.range().end),
            ));
        }
    }

    #[test]
    fn invalid_schema_diagnostics_are_ordered_changed_first_and_bounded() {
        let alpha = "<text-gen id=\"alpha\" name=\"Alpha\"><params provider=\"studio\" model=\"text-preview\" seed=\"7\" /><prompt>plain</prompt></text-gen>";
        let beta = "<text-gen id=\"beta\" name=\"Beta\"><params provider=\"studio\" model=\"text-preview\" seed=\"9\" /><prompt>plain</prompt></text-gen>";
        let mut update = SemanticUpdate::new();
        for (path, source) in [("canvases/main/nodes/alpha.xml", alpha), ("canvases/main/nodes/beta.xml", beta)] {
            let revision = FileRevision::from_bytes(source.as_bytes())
                .as_str()
                .to_owned();
            update = update.with_file(parse_source_in_scope(
                SourceFile::new(path.to_owned(), revision, Arc::from(source.as_bytes())),
                None,
                SymbolScope::Global,
            ));
        }
        let snapshot = update_snapshot(None, update);
        let schema = ModelSchema::new("studio", "text-preview");
        let mut collected = Vec::new();
        node_diagnostics(
            &snapshot,
            "canvases/main/nodes/beta.xml",
            "beta",
            &schema,
            0,
            &mut collected,
        );
        node_diagnostics(
            &snapshot,
            "canvases/main/nodes/alpha.xml",
            "alpha",
            &schema,
            1,
            &mut collected,
        );
        assert!(
            collected
                .iter()
                .any(|(_, diagnostic)| diagnostic.code().contains("invalid_parameter"))
        );
        for index in 0..25 {
            collected.push((
                1,
                SemanticAgentDiagnostic::new(
                    "canvases/main/nodes/extra.xml".to_owned(),
                    String::new(),
                    1,
                    index + 1,
                    "project_model.invalid_parameter".to_owned(),
                    "invalid".to_owned(),
                )
                .with_byte_range(index, index + 1),
            ));
        }
        let (ordered, omitted) = order_diagnostics(collected);
        assert_eq!(ordered.len(), MAX_DIAGNOSTICS);
        assert!(omitted > 0);
        assert_eq!(
            ordered.first().map(SemanticAgentDiagnostic::path),
            Some("canvases/main/nodes/beta.xml")
        );
        let ties = vec![
            (
                0,
                SemanticAgentDiagnostic::new(
                    "canvases/main/nodes/tie.xml".to_owned(),
                    String::new(),
                    1,
                    1,
                    "project_model.zeta".to_owned(),
                    "z".to_owned(),
                )
                .with_byte_range(4, 5),
            ),
            (
                0,
                SemanticAgentDiagnostic::new(
                    "canvases/main/nodes/tie.xml".to_owned(),
                    String::new(),
                    1,
                    1,
                    "project_model.alpha".to_owned(),
                    "a".to_owned(),
                )
                .with_byte_range(4, 5),
            ),
        ];
        let (ordered, omitted) = order_diagnostics(ties);
        assert_eq!(omitted, 0);
        assert_eq!(
            ordered
                .iter()
                .map(SemanticAgentDiagnostic::code)
                .collect::<Vec<_>>(),
            vec!["project_model.alpha", "project_model.zeta"]
        );
    }

    #[test]
    fn previz_node_arguments_keep_scene_source_and_name() {
        let arguments = json!({
            "nodeType": "previz",
            "data": {
                "src": "scenes/street/scene.json",
                "name": "Street"
            }
        });
        let data = canvas_node_data(&arguments).expect("previz node data");
        assert_eq!(canvas_node_type_name(data.node_type()), "previz");
        let expected = CanvasNodeData::Previz(
            PrevizContent::new("scenes/street/scene.json".to_owned())
                .expect("scene source")
                .with_name("Street".to_owned())
                .expect("scene name"),
        );
        assert_eq!(data, expected);
    }

    #[test]
    fn agent_paths_normalize_dot_forms_and_project_absolute_paths() {
        let temp = tempfile::tempdir().expect("temp");
        let project = temp.path().join("project");
        std::fs::create_dir_all(project.join("a")).expect("project directory");
        let project = std::fs::canonicalize(&project).expect("canonical project");
        for (text, expected) in [
            ("", ""),
            (".", ""),
            ("./", ""),
            ("  ./  ", ""),
            ("./a", "a"),
            ("a/./b", "a/b"),
            ("a//b/", "a/b"),
        ] {
            let normalized = normalize_agent_path(text, &project).expect(text);
            assert_eq!(normalized.as_str(), expected, "{text}");
        }
        let existing = project.join("a");
        assert_eq!(
            normalize_agent_path(existing.to_str().expect("path"), &project)
                .expect("existing absolute path")
                .as_str(),
            "a"
        );
        let missing = project.join("new").join("ep1.md");
        assert_eq!(
            normalize_agent_path(missing.to_str().expect("path"), &project)
                .expect("missing absolute path below the root")
                .as_str(),
            "new/ep1.md"
        );
        assert_eq!(
            normalize_agent_path(project.to_str().expect("path"), &project)
                .expect("project root")
                .as_str(),
            ""
        );
        let outside = temp.path().join("elsewhere").join("a");
        assert!(normalize_agent_path(outside.to_str().expect("path"), &project).is_err());
        let sibling = format!("{}-other/a", project.display());
        assert!(normalize_agent_path(&sibling, &project).is_err());
        assert!(normalize_agent_path("../a", &project).is_err());
        assert!(normalize_agent_path("a/../b", &project).is_err());
        assert!(
            normalize_agent_path(&format!("{}/../a", project.display()), &project).is_err()
        );
        for invalid in [
            "..",
            "./../a",
            "a/..",
            "a\\b",
            "..\\a",
            "C:\\a",
            "C:/a",
            "a\u{0}b",
        ] {
            assert!(
                normalize_agent_path(invalid, &project).is_err(),
                "{invalid:?}"
            );
        }
        assert!(normalize_agent_path(&"a".repeat(256), &project).is_err());
        assert!(
            normalize_agent_path(&format!("{}/a", "b".repeat(4_096)), &project).is_err()
        );
        let long_absolute = project.join("a".repeat(4_096));
        assert!(normalize_agent_path(long_absolute.to_str().expect("path"), &project).is_err());
    }

    #[test]
    fn agent_paths_do_not_treat_a_case_variant_directory_as_the_project_root() {
        let temp = tempfile::tempdir().expect("temp");
        let project = temp.path().join("project");
        std::fs::create_dir_all(project.join("a")).expect("project directory");
        let variant = temp.path().join("PROJECT");
        if std::fs::create_dir(&variant).is_err() {
            return;
        }
        std::fs::create_dir_all(variant.join("a")).expect("variant directory");
        let project = std::fs::canonicalize(&project).expect("canonical project");
        let variant = std::fs::canonicalize(&variant).expect("canonical variant");
        if variant == project {
            return;
        }
        let outside = variant.join("a").join("ep1.md");
        assert!(normalize_agent_path(outside.to_str().expect("path"), &project).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn case_insensitive_root_matching_keeps_the_relative_tail() {
        let temp = tempfile::tempdir().expect("temp");
        let project = temp.path().join("project");
        std::fs::create_dir_all(project.join("a")).expect("project directory");
        let project = std::fs::canonicalize(&project).expect("canonical project");
        if crate::project_checks::case_insensitive_root(&project) {
            return;
        }
        let alias = temp.path().join("Project");
        std::os::unix::fs::symlink(&project, &alias).expect("root alias");
        assert_eq!(
            case_insensitive_relative(&alias.join("a"), &project).as_deref(),
            Some(std::path::Path::new("a"))
        );
        assert_eq!(
            case_insensitive_relative(&alias.join(".OPENFLOW").join("secret"), &project).as_deref(),
            Some(std::path::Path::new(".OPENFLOW/secret"))
        );
    }

    #[test]
    fn agent_paths_accept_case_variant_roots_on_case_insensitive_volumes() {
        let temp = tempfile::tempdir().expect("temp");
        let project = temp.path().join("project");
        std::fs::create_dir_all(project.join("a")).expect("project directory");
        let project = std::fs::canonicalize(&project).expect("canonical project");
        if !crate::project_checks::case_insensitive_root(&project) {
            return;
        }
        let variant = project.with_file_name("PROJECT");
        assert_eq!(
            normalize_agent_path(variant.to_str().expect("path"), &project)
                .expect("case variant root")
                .as_str(),
            ""
        );
        assert_eq!(
            normalize_agent_path(variant.join("a").to_str().expect("path"), &project)
                .expect("case variant root")
                .as_str(),
            "a"
        );
        let normalized = normalize_agent_path(
            variant.join(".OPENFLOW").join("secret").to_str().expect("path"),
            &project,
        )
        .expect("case variant root");
        assert_eq!(normalized.as_str(), ".OPENFLOW/secret");
        assert!(deny_private_read(&normalized).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn agent_paths_match_a_symlinked_project_root_and_reject_escapes() {
        let temp = tempfile::tempdir().expect("temp");
        let real = temp.path().join("real");
        std::fs::create_dir_all(real.join("scenes")).expect("project directory");
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("root link");
        let inside = real.join("scenes").join("ep1.md");
        std::fs::write(&inside, "scene").expect("scene file");
        assert_eq!(
            normalize_agent_path(inside.to_str().expect("path"), &link)
                .expect("absolute path below the symlinked root")
                .as_str(),
            "scenes/ep1.md"
        );
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).expect("outside directory");
        std::os::unix::fs::symlink(&outside, real.join("escape")).expect("escape link");
        let escaped = real.join("escape").join("secret.md");
        std::fs::write(&escaped, "secret").expect("secret file");
        assert!(normalize_agent_path(escaped.to_str().expect("path"), &link).is_err());
        let missing = real.join("escape").join("new.md");
        assert!(normalize_agent_path(missing.to_str().expect("path"), &link).is_err());
    }
}
