use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContent, ToolContext, ToolDefinition, ToolError,
    ToolInvocation, ToolOutput, WorkspaceFileEdit,
};
use canvas::{
    CanvasDocument, CanvasNode, CanvasNodeData, CanvasNodeType, MediaContent, NodeId,
    NoteContent, Point, ViewPatch, Viewport,
};
use media::contracts::{FrameLocation, MAX_FRAME_EDGE, MediaFacts as ProbedMediaFacts};
use project_model::{
    Diagnostic, MarkerTime, MediaFactEntry, MediaFactError, MediaType as SemanticMediaType,
    RenameSubject, ResolvedTarget, SearchForms, SelectorValue,
    SemanticSnapshot as CoreSemanticSnapshot, SymbolCategory, SymbolId, SymbolRow, SymbolScope,
    Target, generate_scoped_id, normalize_search_text, parse_id, parse_target, resolve,
    resolve_in_scope, selector_text, validate_media_source,
};
use serde_json::{Map, Value, json};
use types::{CancellationToken, RunId};
use workspace::{
    EntryType, FileRevision, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot,
};

use crate::adapters::continuity_tools::{
    ContinuityCheckTool, ContinuityImpactOfTool, ContinuityLedgerAppendTool, ContinuityStateAtTool,
};
use crate::adapters::creative_lint_tool::CheckCreativeDocumentTool;
use crate::adapters::execution_host::collect_agent_diagnostics;
use crate::adapters::source_import_tool::ImportNovelSourceTool;
use crate::platform_entry::{
    LANGUAGE_MODEL_FRAME_EDGE, ReferenceCrop, crop_reference_image,
    extract_reference_video_frame_within, probe_reference_video_facts,
    select_reference_video_frame,
};
use crate::project_library::LegacyMigrationSource;
use crate::project_transaction::{
    AgentEditError, AgentTurnKey, ProjectEpoch, is_reserved_agent_path,
};
use crate::{
    AppError, AppHandle, PortFuture, SemanticAgentDiagnostic, SemanticAgentFix, SemanticSnapshot,
    Shared, StateMutex, is_binary_extension,
};

const LEGACY_MOUNT: &str = "legacy";
const MAX_MIGRATION_MEDIA_BYTES: u64 = 100 * 1024 * 1024;
const MAX_VIEW_REFERENCES: usize = 8;
const MAX_VIEW_REFERENCE_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_READ_BYTES: usize = 256 * 1024;
const MAX_FIND_RESULTS: usize = 500;
const MAX_GREP_RESULTS: usize = 200;
const MAX_GREP_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_GREP_LINE_BYTES: usize = 4 * 1024;
const MAX_GREP_NOTE_SKIPPED_FILES: usize = 20;
const MAX_GREP_DETAIL_SKIPPED_FILES: usize = 50;
const MAX_CACHED_BASES: usize = 128;
const MAX_CACHED_BASE_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_QUERY_LIMIT: usize = 20;
const MAXIMUM_QUERY_LIMIT: usize = 50;
const PRIVATE_SEGMENTS: [&str; 3] = [".agent", ".git", ".openflow"];
pub(crate) const AGENT_PATH_HINT: &str = "path: use a path relative to the project root (e.g. \"scripts/ep1.md\"); \".\" or \"\" is the project root; \"..\" and paths outside the project are not allowed";
pub(crate) const SCOPE_VIOLATION_FIX_HINT: &str =
    "promote the output into an entity variant, then reference the entity";

pub(crate) fn scope_violation_hint(code: &str) -> Option<&'static str> {
    matches!(code, "project_model.ref.scope_violation" | "ref.scope_violation")
        .then_some(SCOPE_VIOLATION_FIX_HINT)
}
const PATH_DESCRIPTION: &str = "Path relative to the project root. Use \".\" or \"\" for the root.";
const MAX_AGENT_PATH_BYTES: usize = 4_096;

#[derive(Clone)]
struct ObservedBase {
    bytes: Arc<[u8]>,
    revision: FileRevision,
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

    fn app_handle(&self) -> Result<AppHandle, ToolError> {
        self.handle
            .upgrade()
            .map(AppHandle)
            .ok_or_else(|| ToolError::Failed("app.shutdown_in_progress".to_owned()))
    }

    pub(crate) fn verify_active(
        &self,
        context: &ToolContext,
        mutating: bool,
    ) -> Result<(), ToolError> {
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

    pub(crate) fn snapshot(&self) -> Result<Arc<SemanticSnapshot>, ToolError> {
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

    pub(crate) fn workspace(&self) -> Result<Workspace, ToolError> {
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
        self.path_argument(arguments, "path")
    }

    pub(crate) fn path_argument(
        &self,
        arguments: &Value,
        field: &str,
    ) -> Result<WorkspacePath, ToolError> {
        let text = arguments
            .get(field)
            .and_then(Value::as_str)
            .ok_or_else(agent_path_error)?;
        normalize_agent_path(text, &self.project_root()?).map_err(|_| agent_path_error())
    }

    pub(crate) async fn read_text(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<String, ToolError> {
        deny_private_read(path)?;
        let (workspace, read_path, _) = self.resolve_read(path)?;
        let content = workspace
            .read_limited(&read_path, MAX_CACHED_BASE_BYTES as u64, cancel)
            .await
            .map_err(|error| match error {
                WorkspaceError::FileTooLarge => ToolError::Failed("app.file_too_large".to_owned()),
                other => workspace_tool_error(other),
            })?;
        String::from_utf8(content.into_parts().0)
            .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))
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
        Ok(self.remember(path, content.into_parts().0))
    }

    fn remember(&self, path: &WorkspacePath, bytes: Vec<u8>) -> ObservedBase {
        let base = ObservedBase {
            revision: FileRevision::from_bytes(&bytes),
            bytes: Arc::from(bytes),
        };
        if base.bytes.len() > MAX_CACHED_BASE_BYTES {
            return base;
        }
        let mut bases = self.bases.lock().unwrap_or_else(|error| error.into_inner());
        if bases.len() >= MAX_CACHED_BASES
            && !bases.contains_key(path.as_str())
            && let Some(first) = bases.keys().next().cloned()
        {
            bases.remove(&first);
        }
        bases.insert(path.as_str().to_owned(), base.clone());
        base
    }

    fn last_seen(&self, path: &WorkspacePath) -> Option<ObservedBase> {
        self.bases
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(path.as_str())
            .cloned()
    }

    async fn read_for_change(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<Option<ObservedBase>, ToolError> {
        if is_reserved_agent_path(path) {
            return Err(ToolError::Denied("protected_path".to_owned()));
        }
        match self
            .workspace()?
            .read_limited(path, MAX_CACHED_BASE_BYTES as u64, cancel)
            .await
        {
            Ok(content) => {
                let (bytes, revision) = content.into_parts();
                Ok(Some(ObservedBase {
                    bytes: Arc::from(bytes),
                    revision,
                }))
            }
            Err(WorkspaceError::NotFound) => Ok(None),
            Err(WorkspaceError::FileTooLarge) => {
                Err(ToolError::Failed("app.file_too_large".to_owned()))
            }
            Err(error) => Err(workspace_tool_error(error)),
        }
    }

    async fn apply_change(
        &self,
        context: &ToolContext,
        path: &WorkspacePath,
        edit: WorkspaceFileEdit,
        seen: Vec<u8>,
    ) -> Result<ToolOutput, ToolError> {
        let handle = self.app_handle()?;
        let output = handle
            .apply_agent_file_batch(
                self.epoch.clone(),
                Self::turn_key(context),
                vec![edit],
                context.cancel.clone(),
            )
            .await?;
        if !output.failed {
            self.remember(path, seen);
        }
        Ok(augment_repair_token(&handle, output, path))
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
        Arc::new(ViewReferenceTool::new(Arc::clone(&run))),
        Arc::new(ContinuityStateAtTool::new(Arc::clone(&run))),
        Arc::new(ContinuityImpactOfTool::new(Arc::clone(&run))),
        Arc::new(ContinuityCheckTool::new(Arc::clone(&run))),
        Arc::new(CheckCreativeDocumentTool::new(Arc::clone(&run))),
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
            Arc::new(ContinuityLedgerAppendTool::new(Arc::clone(&run))),
            Arc::new(ImportNovelSourceTool::new(
                Arc::clone(&run),
                Weak::clone(&run.handle),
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
            "Read a semantic source file. The result starts with the project-relative path and line range, then the verbatim file slice; use offset and limit to continue reading.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "offset": { "type": "integer", "minimum": 1, "description": "First line to return, 1-based." },
                    "limit": { "type": "integer", "minimum": 1, "description": "Maximum number of lines to return." }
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
            let bytes = if is_source {
                let content = workspace
                    .read_limited(&read_path, MAX_CACHED_BASE_BYTES as u64, &context.cancel)
                    .await
                    .map_err(|error| match error {
                        WorkspaceError::FileTooLarge => {
                            ToolError::Failed("app.file_too_large".to_owned())
                        }
                        other => workspace_tool_error(other),
                    })?;
                content.into_parts().0
            } else {
                let observed = self
                    .run
                    .observe(&workspace, &read_path, &context.cancel)
                    .await?;
                observed.bytes.to_vec()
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
            let body = format!(
                "{}\n{}",
                read_slice_header(path.as_str(), &slice),
                slice.text
            );
            let details = json!({
                "path": path.as_str(),
                "text": slice.text,
                "range": {
                    "startLine": slice.first_line,
                    "endLine": slice.last_line,
                    "totalLines": slice.total_lines,
                    "nextOffset": slice.next_offset,
                },
            });
            let output = ToolOutput::text(body).with_details(details);
            Ok(output)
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
            Ok(ToolOutput::text(lines.join("\n")))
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
            "Find files by path substring. path may be a project directory (searched recursively) or a single file; pattern matches the project-relative file path, not file contents. Returns at most 500 paths.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "pattern": { "type": "string", "description": "Case-insensitive path substring; empty or \"*\" matches every file. This is not a content search or regular expression; use grep for contents." }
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
            let root_is_file = match workspace.stat(&root).await {
                Ok(Some(info)) => info.entry_type() == EntryType::File,
                Ok(None) | Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => false,
                Err(error) => return Err(workspace_tool_error(error)),
            };
            let mut matches = Vec::new();
            if root_is_file {
                if path_matches_find(&pattern, root.as_str()) {
                    matches.push(if is_source {
                        migration_display(&root)
                    } else {
                        root.as_str().to_owned()
                    });
                }
            } else {
                let mut queue = vec![root];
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
                        } else if path_matches_find(&pattern, relative) {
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
            }
            matches.sort();
            Ok(ToolOutput::text(matches.join("\n")))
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
            "Search text file contents for a literal substring. pattern is not a regular expression: a|b matches the three characters a, | and b. path may be a project directory (searched recursively) or a single file. Searches UTF-8 text files up to 20 MiB, never searches protected paths, and returns at most 200 matches; long matching lines are shortened around the match. Skipped files are named with a reason, and the details report scan coverage.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Literal substring, not a regular expression. Search alternatives with separate calls." },
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "ignoreCase": { "type": "boolean", "description": "Match ASCII case-insensitively." }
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
            let root_is_file = match workspace.stat(&root).await {
                Ok(Some(info)) => info.entry_type() == EntryType::File,
                Ok(None) | Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => false,
                Err(error) => return Err(workspace_tool_error(error)),
            };
            let mut scan = GrepScan::new(&workspace, &needle, ignore_case, &context.cancel);
            if root_is_file {
                scan.scan_file(&root, is_source).await?;
            } else {
                let mut queue = vec![root];
                while let Some(directory) = queue.pop() {
                    if context.cancel.is_cancelled() {
                        return Err(ToolError::Cancelled);
                    }
                    let entries = match workspace.list(&directory).await {
                        Ok(entries) => entries,
                        Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                            scan.skip(&directory, is_source, "unreadable");
                            continue;
                        }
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
                        scan.scan_file(entry.path(), is_source).await?;
                        if scan.truncated {
                            break;
                        }
                    }
                    if scan.truncated {
                        break;
                    }
                }
            }
            Ok(scan.into_output(pattern))
        })
    }
}

struct SkippedGrepFile {
    path: String,
    reason: &'static str,
}

struct GrepScan<'a> {
    workspace: &'a Workspace,
    needle: &'a str,
    ignore_case: bool,
    cancel: &'a CancellationToken,
    hits: Vec<String>,
    scanned_files: usize,
    scanned_lines: usize,
    skipped_files: Vec<SkippedGrepFile>,
    truncated: bool,
}

impl<'a> GrepScan<'a> {
    fn new(
        workspace: &'a Workspace,
        needle: &'a str,
        ignore_case: bool,
        cancel: &'a CancellationToken,
    ) -> Self {
        Self {
            workspace,
            needle,
            ignore_case,
            cancel,
            hits: Vec::new(),
            scanned_files: 0,
            scanned_lines: 0,
            skipped_files: Vec::new(),
            truncated: false,
        }
    }

    fn skip(&mut self, path: &WorkspacePath, is_source: bool, reason: &'static str) {
        self.skipped_files.push(SkippedGrepFile {
            path: grep_display(path, is_source),
            reason,
        });
    }

    async fn scan_file(
        &mut self,
        path: &WorkspacePath,
        is_source: bool,
    ) -> Result<(), ToolError> {
        if self.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if is_binary_extension(path) {
            self.skip(path, is_source, "binary");
            return Ok(());
        }
        let content = match self
            .workspace
            .read_limited(path, MAX_GREP_FILE_BYTES, self.cancel)
            .await
        {
            Ok(content) => content,
            Err(WorkspaceError::Cancelled) => return Err(ToolError::Cancelled),
            Err(WorkspaceError::FileTooLarge) => {
                self.skip(path, is_source, "too_large");
                return Ok(());
            }
            Err(_) => {
                self.skip(path, is_source, "unreadable");
                return Ok(());
            }
        };
        let (bytes, _) = content.into_parts();
        let Ok(text) = String::from_utf8(bytes) else {
            self.skip(path, is_source, "non_utf8");
            return Ok(());
        };
        self.scanned_files += 1;
        let shown = grep_display(path, is_source);
        for (index, line) in text.lines().enumerate() {
            if self.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            self.scanned_lines += 1;
            let match_start = if self.ignore_case {
                line.to_ascii_lowercase().find(self.needle)
            } else {
                line.find(self.needle)
            };
            if let Some(match_start) = match_start {
                self.hits.push(format!(
                    "{shown}:{}:{}",
                    index + 1,
                    grep_excerpt(line, match_start)
                ));
                if self.hits.len() >= MAX_GREP_RESULTS {
                    self.truncated = true;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn into_output(self, pattern: &str) -> ToolOutput {
        let mut text = self.hits.join("\n");
        if let Some(note) = grep_note(pattern, &self.hits, &self.skipped_files, self.truncated) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&note);
        }
        let skipped_files = self
            .skipped_files
            .iter()
            .take(MAX_GREP_DETAIL_SKIPPED_FILES)
            .map(|file| json!({ "path": file.path, "reason": file.reason }))
            .collect::<Vec<_>>();
        ToolOutput::text(text).with_details(json!({
            "matchCount": self.hits.len(),
            "scannedFiles": self.scanned_files,
            "scannedLines": self.scanned_lines,
            "skippedCount": self.skipped_files.len(),
            "skippedFiles": skipped_files,
            "truncated": self.truncated,
            "coverageComplete": self.skipped_files.is_empty() && !self.truncated,
        }))
    }
}

fn grep_display(path: &WorkspacePath, is_source: bool) -> String {
    if is_source {
        migration_display(path)
    } else {
        path.as_str().to_owned()
    }
}

fn grep_excerpt(line: &str, match_start: usize) -> String {
    if line.len() <= MAX_GREP_LINE_BYTES {
        return line.to_owned();
    }
    let start = line.floor_char_boundary(match_start.saturating_sub(MAX_GREP_LINE_BYTES / 4));
    let end = line.floor_char_boundary(start.saturating_add(MAX_GREP_LINE_BYTES));
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if end < line.len() { "…" } else { "" };
    format!("{prefix}{}{suffix}", &line[start..end])
}

fn path_matches_find(pattern: &str, relative: &str) -> bool {
    pattern.is_empty() || pattern == "*" || relative.to_ascii_lowercase().contains(pattern)
}

fn grep_note(
    pattern: &str,
    hits: &[String],
    skipped_files: &[SkippedGrepFile],
    truncated: bool,
) -> Option<String> {
    let mut notes = Vec::new();
    if hits.is_empty() && looks_like_regular_expression(pattern) {
        notes.push(format!(
            "grep matches literal text, not regular expressions; no literal occurrence of \"{}\" was found. Search each alternative with a separate grep call or read the file.",
            bounded_pattern(pattern)
        ));
    }
    if !skipped_files.is_empty() {
        let mut names = skipped_files
            .iter()
            .take(MAX_GREP_NOTE_SKIPPED_FILES)
            .map(|file| format!("{} ({})", escape_header_value(&file.path), file.reason))
            .collect::<Vec<_>>()
            .join(", ");
        let unnamed = skipped_files
            .len()
            .saturating_sub(MAX_GREP_NOTE_SKIPPED_FILES);
        if unnamed > 0 {
            names.push_str(&format!(" ... and {unnamed} more"));
        }
        notes.push(format!(
            "grep skipped {} path(s): {names}",
            skipped_files.len()
        ));
    }
    if truncated {
        notes.push(format!(
            "grep stopped after {MAX_GREP_RESULTS} matches; narrow path or pattern for complete results."
        ));
    }
    if notes.is_empty() {
        None
    } else {
        Some(format!("[note] {}", notes.join("\n[note] ")))
    }
}

fn looks_like_regular_expression(pattern: &str) -> bool {
    pattern.contains('|')
        || pattern.contains(".*")
        || pattern.contains(".+")
        || pattern.contains('\\')
        || pattern.contains('[')
        || pattern.contains(']')
        || pattern.contains('(')
        || pattern.contains(')')
        || pattern.starts_with('^')
        || pattern.ends_with('$')
}

fn bounded_pattern(pattern: &str) -> String {
    let mut text = pattern.chars().take(80).collect::<String>();
    if pattern.chars().count() > 80 {
        text.push('…');
    }
    text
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
            "Create a semantic source file or replace its whole content. Use edit for a partial change. During a legacy migration, sourcePath copies a read-only legacy file into media/imports/ instead of taking content.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "content": { "type": "string" },
                    "sourcePath": { "type": "string" }
                },
                "required": ["path"]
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
            let path = self.run.required_path(&call.arguments)?;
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
            let current = match source_path {
                Some(_) => None,
                None => self.run.read_for_change(&path, &context.cancel).await?,
            };
            let edit = match current {
                Some(current) => {
                    let base = self.run.last_seen(&path).unwrap_or(current);
                    WorkspaceFileEdit::Replace {
                        path: path.as_str().to_owned(),
                        base: base.bytes.to_vec(),
                        observed_revision: base.revision.as_str().to_owned(),
                        bytes: bytes.clone(),
                    }
                }
                None => WorkspaceFileEdit::Create {
                    path: path.as_str().to_owned(),
                    bytes: bytes.clone(),
                },
            };
            self.run.apply_change(&context, &path, edit, bytes).await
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
            "Replace exact text in a semantic source file. oldText must match the current file exactly and be unique unless replaceAll is true.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": PATH_DESCRIPTION },
                    "oldText": { "type": "string" },
                    "newText": { "type": "string" },
                    "replaceAll": { "type": "boolean", "description": "Replace every occurrence of oldText instead of requiring a unique match." }
                },
                "required": ["path", "oldText", "newText"]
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
            let path = self.run.required_path(&call.arguments)?;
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
            let replace_all = call
                .arguments
                .get("replaceAll")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let current = self
                .run
                .read_for_change(&path, &context.cancel)
                .await?
                .ok_or_else(|| workspace_tool_error(WorkspaceError::NotFound))?;
            let text = std::str::from_utf8(&current.bytes)
                .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))?;
            match overlapping_match_count(text, old_text) {
                0 => {
                    return Ok(ToolOutput::failure(
                        "app.edit_target_not_found: oldText does not match the current file; read it again and retry",
                    ));
                }
                1 => {}
                _ if replace_all => {}
                count => {
                    return Ok(ToolOutput::failure(format!(
                        "app.edit_target_ambiguous: oldText matches {count} places; include more surrounding text or set replaceAll"
                    )));
                }
            }
            let updated = text.replace(old_text, new_text).into_bytes();
            let seen = match self.run.last_seen(&path) {
                Some(seen) if seen.bytes != current.bytes => std::str::from_utf8(&seen.bytes)
                    .map(|seen| seen.replace(old_text, new_text).into_bytes())
                    .unwrap_or_else(|_| seen.bytes.to_vec()),
                Some(_) | None => updated.clone(),
            };
            let edit = WorkspaceFileEdit::Replace {
                path: path.as_str().to_owned(),
                base: current.bytes.to_vec(),
                observed_revision: current.revision.as_str().to_owned(),
                bytes: updated,
            };
            self.run.apply_change(&context, &path, edit, seen).await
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
            "Rename a semantic symbol, rename a node within canvas scope, rename a canvas, or repair references after a hand-edited root id. Renaming a global symbol updates references in every scope; renaming a node takes its canvas id and only updates that canvas.",
            json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string", "description": "Symbol or member address to rename, for example hero or hero/calm." },
                    "to": { "type": "string", "description": "New symbol id." },
                    "canvas": { "type": "string", "description": "Canvas id for a scoped node rename when from is set; with no from, the id of the canvas to rename." },
                    "repairLast": {
                        "type": "object",
                        "properties": {
                            "path": { "type": "string", "description": PATH_DESCRIPTION }
                        },
                        "required": ["path"]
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
            let request = parse_rename_request(&call.arguments, &self.run)?;
            let repair_path = match &request {
                crate::SemanticRenameRequest::RepairLast { path, .. } => Some(path.clone()),
                crate::SemanticRenameRequest::Rename { .. } => None,
            };
            let handle = self.run.app_handle()?;
            let before = self.run.snapshot()?;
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
                    let details = mutation_details(&handle, &before, &snapshot, &receipt, &[]);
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
                    Ok(output)
                }
                Err(AgentEditError::Conflict(conflict)) => {
                    let details = json!({
                        "status": "conflict",
                        "code": "project_model.revision_conflict",
                        "path": conflict.path().as_str(),
                        "ranges": conflict.ranges().iter().map(|range| json!([range.start, range.end])).collect::<Vec<_>>(),
                        "fragment": conflict.fragment(),
                        "hint": "read the file again and retry",
                    });
                    let output = ToolOutput::failure(format!(
                        "project_model.revision_conflict: {}",
                        conflict.path().as_str()
                    ))
                    .with_details(details);
                    Ok(output)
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
                    Ok(output)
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
                        Ok(output)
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
            let handle = run.app_handle()?;
            let current = handle
                .semantic_source_revision(&path)
                .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?
                .ok_or_else(|| ToolError::Failed("project_model.revision_conflict".to_owned()))?;
            Ok(crate::SemanticRenameRequest::repair_last(path, current))
        }
        (_, true) => {
            let to = arguments
                .get("to")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("to".to_owned()))?;
            let to = parse_id(to).map_err(|_| ToolError::InvalidArguments("to".to_owned()))?;
            let from_text = arguments.get("from").and_then(Value::as_str);
            let canvas_text = arguments.get("canvas").and_then(Value::as_str);
            let from = match (from_text, canvas_text) {
                (Some(from), Some(canvas)) => {
                    let canvas_id = parse_id(canvas)
                        .map_err(|_| ToolError::InvalidArguments("canvas".to_owned()))?;
                    let target = parse_target(from).or_else(|_| {
                        parse_id(from).map(|id| Target::symbol(id, Vec::new()))
                    })
                    .map_err(|_| ToolError::InvalidArguments("from".to_owned()))?;
                    RenameSubject::ScopedReference {
                        scope: SymbolScope::Canvas(canvas_id),
                        target,
                    }
                }
                (Some(from), None) => match parse_target(from) {
                    Ok(target) => RenameSubject::Reference(target),
                    Err(_) => RenameSubject::Reference(Target::symbol(
                        parse_id(from)
                            .map_err(|_| ToolError::InvalidArguments("from".to_owned()))?,
                        Vec::new(),
                    )),
                },
                (None, Some(canvas)) => RenameSubject::Canvas(
                    parse_id(canvas)
                        .map_err(|_| ToolError::InvalidArguments("canvas".to_owned()))?,
                ),
                (None, None) => return Err(ToolError::InvalidArguments("from".to_owned())),
            };
            Ok(crate::SemanticRenameRequest::rename(from, to))
        }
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

const QUERY_CATEGORIES: [(&str, SymbolCategory); 12] = [
    ("project", SymbolCategory::Project),
    ("entity", SymbolCategory::Entity),
    ("variant", SymbolCategory::Variant),
    ("media", SymbolCategory::Media),
    ("generation_node", SymbolCategory::GenerationNode),
    ("generationnode", SymbolCategory::GenerationNode),
    ("node", SymbolCategory::GenerationNode),
    ("document", SymbolCategory::Document),
    ("section", SymbolCategory::Section),
    ("time_marker", SymbolCategory::TimeMarker),
    ("timemarker", SymbolCategory::TimeMarker),
    ("marker", SymbolCategory::TimeMarker),
];

fn query_category_names() -> Vec<&'static str> {
    QUERY_CATEGORIES.iter().map(|(name, _)| *name).collect()
}

struct QueryArguments {
    search: Option<String>,
    category: Option<String>,
    target: Option<String>,
    suggest_id_for: Option<String>,
    diagnostics_path: Option<String>,
    canvas: Option<SymbolId>,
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
        let canvas = match string_field(object, "canvas") {
            Some(text) => Some(
                parse_id(&text)
                    .map_err(|_| ToolError::InvalidArguments("canvas".to_owned()))?,
            ),
            None => None,
        };
        Ok(Self {
            search: string_field(object, "search"),
            category: string_field(object, "category"),
            target: string_field(object, "target"),
            suggest_id_for: string_field(object, "suggestIdFor"),
            diagnostics_path: string_field(object, "diagnosticsPath"),
            canvas,
            limit,
            cursor: string_field(object, "cursor"),
        })
    }

    fn scope(&self) -> Option<SymbolScope> {
        self.canvas.clone().map(SymbolScope::Canvas)
    }

    fn signature(&self) -> String {
        json!([
            self.search,
            self.category,
            self.target,
            self.suggest_id_for,
            self.diagnostics_path,
            self.canvas.as_ref().map(SymbolId::as_str),
        ])
        .to_string()
    }
}

impl Tool for SemanticQueryTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "semantic_query",
            "Query project symbols, ids, aliases and diagnostics. Items include id, name, aliases, category, address, qualifiedAddress, scope, file, summary, selectors and members (immediate child symbols with their own address). Canvas nodes live in canvas scope: pass canvas to restrict node results to one canvas (global entities and docs remain visible); without canvas, node results from every scope are returned and qualifiedAddress disambiguates canvas:<id>::<id> from another canvas. Results are paginated with nextCursor.",
            json!({
                "type": "object",
                "properties": {
                    "search": { "type": "string", "description": "Case-insensitive substring matched against names, aliases, pinyin, initials and ids. Omit to list by category." },
                    "category": {
                        "type": "string",
                        "enum": query_category_names(),
                        "description": "Symbol category. Canonical names: project, entity, variant, media, generation_node, document, section, time_marker; generationnode/node and timemarker/marker are aliases."
                    },
                    "target": { "type": "string", "description": "Resolve one @{id} target address (for example @{hero} or @{hero/lit}) to its item and diagnostics." },
                    "suggestIdFor": { "type": "string", "description": "Suggest an unused id for a new symbol with this name." },
                    "diagnosticsPath": { "type": "string", "description": "Project-relative file path; list that file's diagnostics in reading order." },
                    "canvas": { "type": "string", "description": "Optional canvas id. Restricts node results to that canvas while keeping global symbols visible; omit to search every scope." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Page size, default 20." },
                    "cursor": { "type": "string", "description": "nextCursor from the same query; keep search, category, target, diagnosticsPath and canvas unchanged between pages." }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
        .with_guideline("Use address as an @{...} reference inside its scope; qualifiedAddress tells apart same-named nodes in different canvases. A canvas node can reference global entities and nodes of its own canvas, never another canvas; to share an output, promote it to an entity variant. Only text generation prompts may reference documents. Pass canvas when working with a canvas node.")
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
                target_query(&snapshot, target, arguments.scope().as_ref())?
            } else if let Some(name) = &arguments.suggest_id_for {
                suggest_query(&snapshot, name, &arguments)?
            } else {
                symbol_query(&snapshot, &self.run.epoch, &arguments, offset)?
            };
            let output = ToolOutput::text(value.to_string()).with_details(value);
            Ok(output)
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
            "Get a semantic canvas overview and its cards. Each generation node file under canvases/<canvas>/nodes/ is one card whose id is the node id; media and note cards come from canvas.json. There are no ref cards, and global entities used by generation nodes appear in the reference rail automatically; documents and document sections do not become rail cards.",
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
            let document = CanvasDocument::parse(&observed.bytes)
                .map_err(|_| ToolError::Failed("agent.canvas_invalid".to_owned()))?;
            let snapshot = self.run.snapshot()?;
            let scope = crate::semantic_canvas::canvas_scope(&path)
                .ok_or_else(|| ToolError::Failed("app.invalid_path".to_owned()))?;
            let mut nodes = document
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
            let generation_ids = snapshot
                .core()
                .rows_in_scope(&scope)
                .filter(|row| {
                    row.category() == SymbolCategory::GenerationNode && row.members().is_empty()
                })
                .map(|row| {
                    NodeId::parse(row.root().as_str())
                        .map_err(|_| ToolError::Failed("agent.canvas_invalid".to_owned()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut generation_cards =
                crate::semantic_canvas::generation_card_positions(&document, generation_ids);
            generation_cards.sort_by(|left, right| {
                left.0.as_str().cmp(right.0.as_str())
            });
            for (id, position) in generation_cards {
                nodes.push(json!({
                    "id": id.as_str(),
                    "type": "generation",
                    "x": position.x(),
                    "y": position.y(),
                }));
            }
            let value = json!({
                "path": path.as_str(),
                "id": document.id(),
                "name": document.name(),
                "canvasId": document.id(),
                "nodeCount": nodes.len(),
                "nodes": nodes,
            });
            Ok(ToolOutput::text(value.to_string()).with_details(value))
        })
    }
}

struct ViewReferenceTool {
    run: Arc<SemanticToolRun>,
}

impl ViewReferenceTool {
    fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for ViewReferenceTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "view_reference",
            "Inspect actual reference images from semantic media addresses. Takes 1-8 unbraced addresses such as alice/winter#image, shot07#at=80%, shot07#last, shot07#f=0, shot07#t=2.5s, shot07#first or media:imports/name.png, and returns ordered labelled images with source, version and actual frame facts. Pass canvas for canvas-local nodes; global entities and media:imports/outputs resolve without it. Video references require a frame selector and #image means the first frame. Duplicate references refer back to the first ordinal; failed items are reported without an ordinal. Pass crop to read small text or distant faces: the region is cut from the full-resolution frame instead of the 1024-pixel overview, and it applies to every reference in the call. Viewing is separate from binding media to generation.",
            json!({
                "type": "object",
                "properties": {
                    "canvas": {
                        "type": "string",
                        "description": "Canvas id required for canvas-local node addresses; global entities and media:imports/... or media:outputs/... references resolve without it."
                    },
                    "references": {
                        "type": "array",
                        "items": { "type": "string", "minLength": 1 },
                        "minItems": 1,
                        "maxItems": MAX_VIEW_REFERENCES,
                        "description": "Unbraced semantic addresses to view, in order. Supports #image, #first, #last, #f=<index>, #t=<time>, #at=<percent>, adopted generation outputs, entity/variant primary media and media:imports/... or media:outputs/... paths."
                    },
                    "crop": {
                        "type": "object",
                        "properties": {
                            "x": { "type": "number", "minimum": 0, "maximum": 1 },
                            "y": { "type": "number", "minimum": 0, "maximum": 1 },
                            "w": { "type": "number", "exclusiveMinimum": 0, "maximum": 1 },
                            "h": { "type": "number", "exclusiveMinimum": 0, "maximum": 1 }
                        },
                        "required": ["x", "y", "w", "h"],
                        "additionalProperties": false,
                        "description": "Optional region to view, as fractions of the image width and height measured from the top-left corner; x + w and y + h must not exceed 1. Omit it to view the whole image."
                    }
                },
                "required": ["references"],
                "additionalProperties": false
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
        .with_guideline("View a reference again only if it changed, its image is no longer in the conversation, or you need a crop to read a small detail.")
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let canvas = parse_view_canvas_argument(&call.arguments)?;
            let references = parse_view_reference_arguments(&call.arguments)?;
            let crop = parse_view_crop_argument(&call.arguments)?;
            let snapshot = self.run.snapshot()?;
            let handle = self.run.app_handle()?;
            let (workspace, root) = handle
                .current_project()
                .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
            let scope = match &canvas {
                Some(canvas) => SymbolScope::Canvas(canvas.clone()),
                None => SymbolScope::Global,
            };
            let canvas_text = canvas.as_ref().map(|canvas| canvas.as_str().to_owned());
            let execution = ViewReferenceExecutionContext {
                handle: &handle,
                snapshot: snapshot.as_ref(),
                workspace: &workspace,
                root: &root,
                scope: &scope,
                canvas: canvas_text.as_deref(),
                crop,
                cancel: &context.cancel,
            };
            let mut batch = ViewReferenceBatch::default();
            let mut processed = Vec::with_capacity(references.len());
            for (index, reference) in references.into_iter().enumerate() {
                self.run.verify_active(&context, false)?;
                let item = process_view_reference(
                    &execution,
                    index.saturating_add(1),
                    &reference,
                    &mut batch,
                )
                .await?;
                self.run.verify_active(&context, false)?;
                processed.push(item);
            }
            let output = build_view_reference_output(
                canvas_text.as_deref(),
                &scope,
                processed,
            )?;
            Ok(output)
        })
    }
}

fn build_view_reference_output(
    canvas: Option<&str>,
    scope: &SymbolScope,
    processed: Vec<ProcessedViewReference>,
) -> Result<ToolOutput, ToolError> {
    let reference_count = processed.len();
    let mut content = Vec::new();
    let mut ready_count = 0usize;
    let mut duplicate_count = 0usize;
    let mut omitted_count = 0usize;
    for item in processed {
        let ProcessedViewReference {
            value,
            image,
            status,
        } = item;
        let line = serde_json::to_string(&value)
            .map_err(|_| ToolError::Failed("view_reference.serialize_failed".to_owned()))?;
        content.push(ToolContent::Text(format!("{line}\n")));
        if let Some(image) = image {
            content.push(image);
        }
        match status {
            ViewReferenceStatus::Ready => {
                ready_count = ready_count.saturating_add(1);
            }
            ViewReferenceStatus::Duplicate => {
                duplicate_count = duplicate_count.saturating_add(1);
            }
            ViewReferenceStatus::Omitted => {
                omitted_count = omitted_count.saturating_add(1);
            }
        }
    }
    let details = json!({
        "canvas": canvas,
        "scope": scope.to_string(),
        "referenceCount": reference_count,
        "imageCount": ready_count,
        "duplicateCount": duplicate_count,
        "omittedCount": omitted_count,
    });
    Ok(ToolOutput {
        content,
        failed: ready_count == 0,
        details: Some(details),
        usage: None,
    })
}

fn parse_view_canvas_argument(arguments: &Value) -> Result<Option<SymbolId>, ToolError> {
    match arguments.get("canvas") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                parse_id(trimmed)
                    .map(Some)
                    .map_err(|_| ToolError::InvalidArguments("canvas".to_owned()))
            }
        }
        Some(_) => Err(ToolError::InvalidArguments("canvas".to_owned())),
    }
}

fn parse_view_reference_arguments(arguments: &Value) -> Result<Vec<String>, ToolError> {
    let items = arguments
        .get("references")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::InvalidArguments("references".to_owned()))?;
    if items.is_empty() || items.len() > MAX_VIEW_REFERENCES {
        return Err(ToolError::InvalidArguments("references".to_owned()));
    }
    let mut references = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(ToolError::InvalidArguments("references".to_owned()));
        };
        references.push(text.to_owned());
    }
    Ok(references)
}

fn parse_view_crop_argument(arguments: &Value) -> Result<Option<ReferenceCrop>, ToolError> {
    let invalid = || ToolError::InvalidArguments("crop".to_owned());
    let region = match arguments.get("crop") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(region)) => region,
        Some(_) => return Err(invalid()),
    };
    let side = |name: &str| region.get(name).and_then(Value::as_f64).ok_or_else(invalid);
    ReferenceCrop::new(side("x")?, side("y")?, side("w")?, side("h")?)
        .map(Some)
        .ok_or_else(invalid)
}

async fn crop_view_image(
    bytes: Vec<u8>,
    crop: ReferenceCrop,
) -> Result<(Vec<u8>, Value), ViewItemFailure> {
    let cropped = crop_reference_image(bytes, crop).await.map_err(|error| {
        ViewItemFailure::new(
            error.code().as_str(),
            "the image could not be decoded for cropping; view it without crop",
        )
    })?;
    let [x, y, w, h] = crop.rectangle();
    let region = json!({
        "x": x,
        "y": y,
        "w": w,
        "h": h,
        "imageWidth": cropped.width,
        "imageHeight": cropped.height,
    });
    Ok((cropped.png, region))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ViewItemFailure {
    code: String,
    message: String,
}

impl ViewItemFailure {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug)]
struct ResolvedReferenceInfo {
    reference: String,
    address: String,
    qualified_address: String,
    canvas: Option<String>,
    scope: String,
    category: String,
    display_name: String,
    source_file: Option<String>,
    media_path: WorkspacePath,
    media_type: SemanticMediaType,
    selector: Option<SelectorValue>,
}

struct ViewReferenceExecutionContext<'a> {
    handle: &'a AppHandle,
    snapshot: &'a SemanticSnapshot,
    workspace: &'a Workspace,
    root: &'a WorkspaceRoot,
    scope: &'a SymbolScope,
    canvas: Option<&'a str>,
    crop: Option<ReferenceCrop>,
    cancel: &'a CancellationToken,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MediaIdentity {
    Still(WorkspacePath),
    Video {
        path: WorkspacePath,
        frame_index: u64,
    },
}

struct VideoProbeData {
    digest: String,
    source_size: u64,
    facts: ProbedMediaFacts,
}

#[derive(Default)]
struct ViewReferenceBatch {
    video_probes: BTreeMap<WorkspacePath, Result<VideoProbeData, ViewItemFailure>>,
    failures: BTreeMap<MediaIdentity, ViewItemFailure>,
    image_ordinals: BTreeMap<MediaIdentity, u64>,
    next_ordinal: u64,
}

enum ViewReferenceStatus {
    Ready,
    Duplicate,
    Omitted,
}

struct ProcessedViewReference {
    value: Value,
    image: Option<ToolContent>,
    status: ViewReferenceStatus,
}

struct ReferenceImageFacts {
    mime_type: &'static str,
    size_bytes: u64,
    source_size_bytes: Option<u64>,
    version: String,
    width: Option<u32>,
    height: Option<u32>,
    crop: Option<Value>,
    video: Option<ReferenceVideoFacts>,
}

struct ReferenceVideoFacts {
    duration_ms: Option<u64>,
    fps: Option<f64>,
    frame_count: Option<u64>,
    variable_frame_rate: Option<bool>,
    source_mime_type: Option<String>,
    frame: ReferenceFrameFacts,
}

struct ReferenceFrameFacts {
    index: u64,
    presentation_time_ms: u64,
    media_time_ms: u64,
    timeline_origin_ms: u64,
    duration_ms: u64,
}

async fn process_view_reference(
    execution: &ViewReferenceExecutionContext<'_>,
    position: usize,
    reference: &str,
    batch: &mut ViewReferenceBatch,
) -> Result<ProcessedViewReference, ToolError> {
    let info = match resolve_view_reference(
        execution.snapshot.core(),
        execution.scope,
        execution.canvas,
        reference,
    ) {
        Ok(info) => info,
        Err(failure) => {
            let value = omitted_item_value(position, reference, None, &failure);
            return Ok(ProcessedViewReference {
                value,
                image: None,
                status: ViewReferenceStatus::Omitted,
            });
        }
    };
    if execution.cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if info.media_type.is_image() {
        process_still_reference(execution, position, info, batch).await
    } else if info.media_type.is_video() {
        process_video_reference(execution, position, info, batch).await
    } else {
        let failure = ViewItemFailure::new(
            "view_reference.not_viewable",
            format!(
                "reference resolves to {} media; view_reference only returns image frames",
                semantic_media_type_name(info.media_type)
            ),
        );
        let value = omitted_item_value(position, &info.reference, Some(&info), &failure);
        Ok(ProcessedViewReference {
            value,
            image: None,
            status: ViewReferenceStatus::Omitted,
        })
    }
}

fn resolve_view_reference(
    snapshot: &CoreSemanticSnapshot,
    scope: &SymbolScope,
    canvas: Option<&str>,
    reference: &str,
) -> Result<ResolvedReferenceInfo, ViewItemFailure> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return Err(ViewItemFailure::new(
            "project_model.ref.invalid_id",
            "reference must not be empty",
        ));
    }
    if trimmed.starts_with("@{") || trimmed.contains('{') || trimmed.contains('}') {
        return Err(ViewItemFailure::new(
            "project_model.ref.unexpected_token",
            "reference must be an unbraced semantic address such as alice/winter#image",
        ));
    }
    let target = parse_target(trimmed).map_err(|diagnostic| diagnostic_failure(&diagnostic))?;
    if matches!(
        target.selector(),
        Some(
            SelectorValue::Name
                | SelectorValue::Summary
                | SelectorValue::Desc
                | SelectorValue::Anchor
        )
    ) {
        let selector = target.selector().map(selector_text).unwrap_or_default();
        return Err(ViewItemFailure::new(
            "view_reference.not_viewable",
            format!("selector #{selector} returns text, not an image"),
        ));
    }
    let resolved = resolve_in_scope(snapshot, scope, &target).map_err(|diagnostic| {
        if canvas.is_none()
            && diagnostic.code().as_str() == "project_model.ref.scope_violation"
        {
            ViewItemFailure::new(
                diagnostic.code().as_str(),
                format!(
                    "canvas is required for canvas-local node addresses: {}",
                    diagnostic_message(&diagnostic)
                ),
            )
        } else if canvas.is_none()
            && diagnostic.code().as_str() == "project_model.ref.root_missing"
        {
            ViewItemFailure::new(
                diagnostic.code().as_str(),
                format!(
                    "{} (pass canvas for canvas-local nodes)",
                    diagnostic_message(&diagnostic)
                ),
            )
        } else {
            diagnostic_failure(&diagnostic)
        }
    })?;
    let Some(media) = resolved.media() else {
        let message = if resolved.output_text().is_some() {
            "reference resolves to a text output, not an image".to_owned()
        } else {
            format!(
                "reference resolves to {} with no adopted or primary media to view",
                resolved.category().as_str()
            )
        };
        return Err(ViewItemFailure::new(
            "project_model.ref.media_missing",
            message,
        ));
    };
    let media_path = WorkspacePath::parse(media.path()).map_err(|_| {
        ViewItemFailure::new(
            "view_reference.invalid_media_source",
            "media source must be a valid project-relative path",
        )
    })?;
    deny_private_read(&media_path).map_err(|_| {
        ViewItemFailure::new("protected_path", "media source is a protected private path")
    })?;
    validate_media_source(media_path.as_str()).map_err(|_| {
        ViewItemFailure::new(
            "view_reference.invalid_media_source",
            "media source must be under media/imports/ or media/outputs/",
        )
    })?;
    let media_type = media.media_type();
    let mut selector = media.selector();
    if media_type.is_video() && selector.is_none() {
        match resolved.marker_time() {
            Some(MarkerTime::Point(time)) => selector = Some(SelectorValue::Time(*time)),
            Some(MarkerTime::Interval { .. }) => {
                return Err(ViewItemFailure::new(
                    "view_reference.marker_interval",
                    "time marker interval does not identify a single video frame; use a point marker or a frame selector on the media",
                ));
            }
            Some(_) | None => {}
        }
    }
    if media_type.is_video() && selector.is_none() {
        return Err(ViewItemFailure::new(
            "project_model.ref.selector_required",
            "video references require a frame selector: #first, #last, #f=<index>, #t=<time>, #at=<percent>, or #image for the first frame",
        ));
    }
    let definition = resolved.definition();
    let source_file = (!definition.path().is_empty() && definition.path() != media_path.as_str())
        .then(|| definition.path().to_owned());
    let resolved_canvas = match resolved.scope() {
        SymbolScope::Canvas(canvas_id) => Some(canvas_id.as_str().to_owned()),
        _ => None,
    };
    Ok(ResolvedReferenceInfo {
        reference: trimmed.to_owned(),
        address: target.as_str().to_owned(),
        qualified_address: resolved.scope().qualified_address(target.as_str()),
        canvas: resolved_canvas,
        scope: resolved.scope().to_string(),
        category: resolved.category().as_str().to_owned(),
        display_name: resolved.display_name().to_owned(),
        source_file,
        media_path,
        media_type,
        selector,
    })
}

fn diagnostic_failure(diagnostic: &Diagnostic) -> ViewItemFailure {
    ViewItemFailure::new(diagnostic.code().as_str(), diagnostic_message(diagnostic))
}

fn app_error_failure(error: &AppError) -> ViewItemFailure {
    let code = error.code().as_str();
    let message = match code {
        "app.cancelled" => "cancelled",
        "media.capability_unavailable" => "media facts backend is unavailable for video frame selection",
        "project_model.ref.media_missing" => "media source is missing",
        "project_model.stale_plan" => {
            "media source changed since the semantic snapshot; refresh before viewing"
        }
        "project_model.ref.selector_required" => {
            "video references require a frame selector: #first, #last, #f=<index>, #t=<time>, #at=<percent>, or #image for the first frame"
        }
        "project_model.ref.selector_out_of_bounds" => {
            "frame selector is out of bounds or unavailable for this video"
        }
        "media.decode_failed" => "media backend could not decode the requested video frame",
        "media.unsupported_codec" => "media backend cannot decode this video source",
        _ => code,
    };
    ViewItemFailure::new(code, message)
}

fn fact_error_failure(error: MediaFactError, path: &str) -> ViewItemFailure {
    match error {
        MediaFactError::Missing => ViewItemFailure::new(
            "project_model.ref.media_missing",
            format!("media source {path} is missing"),
        ),
        MediaFactError::Unsupported => ViewItemFailure::new(
            "media.unsupported_codec",
            format!("media backend does not support {path}"),
        ),
        _ => ViewItemFailure::new(
            "media.decode_failed",
            format!("media source {path} is unreadable"),
        ),
    }
}

async fn process_still_reference(
    execution: &ViewReferenceExecutionContext<'_>,
    position: usize,
    info: ResolvedReferenceInfo,
    batch: &mut ViewReferenceBatch,
) -> Result<ProcessedViewReference, ToolError> {
    let identity = MediaIdentity::Still(info.media_path.clone());
    if let Some(ordinal) = batch.image_ordinals.get(&identity).copied() {
        let value = duplicate_item_value(&info, position, ordinal);
        return Ok(ProcessedViewReference {
            value,
            image: None,
            status: ViewReferenceStatus::Duplicate,
        });
    }
    if let Some(failure) = batch.failures.get(&identity).cloned() {
        let value = omitted_item_value(position, &info.reference, Some(&info), &failure);
        return Ok(ProcessedViewReference {
            value,
            image: None,
            status: ViewReferenceStatus::Omitted,
        });
    }
    let loaded = load_still_reference(execution, &info).await;
    if execution.cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let (bytes, image_facts) = match loaded {
        Ok(loaded) => loaded,
        Err(failure) if failure.code == "app.cancelled" => return Err(ToolError::Cancelled),
        Err(failure) => {
            batch.failures.insert(identity, failure.clone());
            let value = omitted_item_value(position, &info.reference, Some(&info), &failure);
            return Ok(ProcessedViewReference {
                value,
                image: None,
                status: ViewReferenceStatus::Omitted,
            });
        }
    };
    let ordinal = batch.next_ordinal.saturating_add(1);
    batch.next_ordinal = ordinal;
    let value = success_item_value(&info, position, ordinal, &image_facts);
    let image = ToolContent::Image {
        mime_type: image_facts.mime_type.to_owned(),
        bytes,
    };
    batch.image_ordinals.insert(identity, ordinal);
    Ok(ProcessedViewReference {
        value,
        image: Some(image),
        status: ViewReferenceStatus::Ready,
    })
}

async fn load_still_reference(
    execution: &ViewReferenceExecutionContext<'_>,
    info: &ResolvedReferenceInfo,
) -> Result<(Vec<u8>, ReferenceImageFacts), ViewItemFailure> {
    let fact = execution.snapshot.core().facts().get(info.media_path.as_str());
    if let Some(error) = fact.and_then(|entry| entry.error()) {
        return Err(fact_error_failure(error, info.media_path.as_str()));
    }
    let content = match execution
        .workspace
        .read_limited(
            &info.media_path,
            MAX_VIEW_REFERENCE_IMAGE_BYTES,
            execution.cancel,
        )
        .await
    {
        Ok(content) => content,
        Err(WorkspaceError::Cancelled) => {
            return Err(ViewItemFailure::new("app.cancelled", "cancelled"));
        }
        Err(WorkspaceError::FileTooLarge) => {
            return Err(ViewItemFailure::new(
                "app.file_too_large",
                format!(
                    "image source exceeds the {} MiB view limit",
                    MAX_VIEW_REFERENCE_IMAGE_BYTES / (1024 * 1024)
                ),
            ));
        }
        Err(WorkspaceError::NotFound) => {
            return Err(ViewItemFailure::new(
                "project_model.ref.media_missing",
                format!("media source {} is missing", info.media_path),
            ));
        }
        Err(error) => {
            return Err(ViewItemFailure::new(
                error.code().as_str(),
                format!("failed to read media source {}", info.media_path),
            ));
        }
    };
    let (bytes, _) = content.into_parts();
    let digest = blake3::hash(&bytes).to_hex().to_string();
    let size_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if let Some(fact) = fact {
        let stale = match fact.source_digest() {
            Some(expected) => expected != digest.as_str(),
            None => fact.size().is_some_and(|size| size != size_bytes),
        };
        if stale {
            return Err(ViewItemFailure::new(
                "project_model.stale_plan",
                format!(
                    "media source {} changed since the semantic snapshot; refresh before viewing",
                    info.media_path
                ),
            ));
        }
    }
    let Some(mime_type) = supported_still_image_mime(&bytes) else {
        return Err(ViewItemFailure::new(
            "media.unsupported_codec",
            "unsupported still image format; supported formats are PNG, JPEG, WebP and GIF",
        ));
    };
    let mut image_facts = ReferenceImageFacts {
        mime_type,
        size_bytes,
        source_size_bytes: None,
        version: digest,
        width: fact.and_then(MediaFactEntry::width),
        height: fact.and_then(MediaFactEntry::height),
        crop: None,
        video: None,
    };
    if let Some(crop) = execution.crop {
        let (cropped, region) = crop_view_image(bytes, crop).await?;
        image_facts.mime_type = "image/png";
        image_facts.size_bytes = u64::try_from(cropped.len()).unwrap_or(u64::MAX);
        image_facts.source_size_bytes = Some(size_bytes);
        image_facts.crop = Some(region);
        return Ok((cropped, image_facts));
    }
    Ok((bytes, image_facts))
}

fn supported_still_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

async fn process_video_reference(
    execution: &ViewReferenceExecutionContext<'_>,
    position: usize,
    info: ResolvedReferenceInfo,
    batch: &mut ViewReferenceBatch,
) -> Result<ProcessedViewReference, ToolError> {
    if !batch.video_probes.contains_key(&info.media_path) {
        let probe = load_video_probe(execution, &info).await;
        if execution.cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        batch.video_probes.insert(info.media_path.clone(), probe);
    }
    let (identity, location, digest, source_size, video_facts, dimensions) = {
        let Some(probe_result) = batch.video_probes.get(&info.media_path) else {
            return Err(ToolError::Failed("view_reference.internal".to_owned()));
        };
        let probe = match probe_result {
            Ok(probe) => probe,
            Err(failure) => {
                if failure.code == "app.cancelled" {
                    return Err(ToolError::Cancelled);
                }
                let value =
                    omitted_item_value(position, &info.reference, Some(&info), failure);
                return Ok(ProcessedViewReference {
                    value,
                    image: None,
                    status: ViewReferenceStatus::Omitted,
                });
            }
        };
        let location = match select_reference_video_frame(info.selector, &probe.facts) {
            Ok(location) => location,
            Err(error) => {
                if error.code().as_str() == "app.cancelled" {
                    return Err(ToolError::Cancelled);
                }
                let failure = app_error_failure(&error);
                let value =
                    omitted_item_value(position, &info.reference, Some(&info), &failure);
                return Ok(ProcessedViewReference {
                    value,
                    image: None,
                    status: ViewReferenceStatus::Omitted,
                });
            }
        };
        let identity = MediaIdentity::Video {
            path: info.media_path.clone(),
            frame_index: location.index(),
        };
        if let Some(ordinal) = batch.image_ordinals.get(&identity).copied() {
            let value = duplicate_item_value(&info, position, ordinal);
            return Ok(ProcessedViewReference {
                value,
                image: None,
                status: ViewReferenceStatus::Duplicate,
            });
        }
        if let Some(failure) = batch.failures.get(&identity).cloned() {
            let value = omitted_item_value(position, &info.reference, Some(&info), &failure);
            return Ok(ProcessedViewReference {
                value,
                image: None,
                status: ViewReferenceStatus::Omitted,
            });
        }
        let video_facts = compute_video_facts(location, &probe.facts);
        let dimensions = probe.facts.dimensions();
        (
            identity,
            location,
            probe.digest.clone(),
            probe.source_size,
            video_facts,
            dimensions,
        )
    };
    if execution.cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let extracted = extract_reference_video_frame_within(
        execution.handle,
        execution.root,
        &info.media_path,
        &digest,
        location,
        execution
            .crop
            .map_or(LANGUAGE_MODEL_FRAME_EDGE, |_| MAX_FRAME_EDGE),
        execution.cancel,
    )
    .await
    .map_err(|error| app_error_failure(&error));
    let extracted = match (extracted, execution.crop) {
        (Ok(bytes), Some(crop)) => crop_view_image(bytes, crop)
            .await
            .map(|(bytes, region)| (bytes, Some(region))),
        (Ok(bytes), None) => Ok((bytes, None)),
        (Err(failure), _) => Err(failure),
    };
    if execution.cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let (bytes, crop) = match extracted {
        Ok(extracted) => extracted,
        Err(failure) if failure.code == "app.cancelled" => {
            return Err(ToolError::Cancelled);
        }
        Err(failure) => {
            batch.failures.insert(identity, failure.clone());
            let value = omitted_item_value(position, &info.reference, Some(&info), &failure);
            return Ok(ProcessedViewReference {
                value,
                image: None,
                status: ViewReferenceStatus::Omitted,
            });
        }
    };
    let output_size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let image_facts = ReferenceImageFacts {
        mime_type: "image/png",
        size_bytes: output_size,
        source_size_bytes: Some(source_size),
        version: digest,
        width: dimensions.map(|size| size.0),
        height: dimensions.map(|size| size.1),
        crop,
        video: Some(video_facts),
    };
    let ordinal = batch.next_ordinal.saturating_add(1);
    batch.next_ordinal = ordinal;
    let value = success_item_value(&info, position, ordinal, &image_facts);
    let image = ToolContent::Image {
        mime_type: "image/png".to_owned(),
        bytes,
    };
    batch.image_ordinals.insert(identity, ordinal);
    Ok(ProcessedViewReference {
        value,
        image: Some(image),
        status: ViewReferenceStatus::Ready,
    })
}

async fn load_video_probe(
    execution: &ViewReferenceExecutionContext<'_>,
    info: &ResolvedReferenceInfo,
) -> Result<VideoProbeData, ViewItemFailure> {
    let fact = execution.snapshot.core().facts().get(info.media_path.as_str());
    if let Some(error) = fact.and_then(|entry| entry.error()) {
        return Err(fact_error_failure(error, info.media_path.as_str()));
    }
    let digest = match execution
        .workspace
        .digest_file(&info.media_path, execution.cancel)
        .await
    {
        Ok(digest) => digest,
        Err(WorkspaceError::Cancelled) => {
            return Err(ViewItemFailure::new("app.cancelled", "cancelled"));
        }
        Err(WorkspaceError::NotFound) => {
            return Err(ViewItemFailure::new(
                "project_model.ref.media_missing",
                format!("media source {} is missing", info.media_path),
            ));
        }
        Err(error) => {
            return Err(ViewItemFailure::new(
                error.code().as_str(),
                format!("failed to read media source {}", info.media_path),
            ));
        }
    };
    if let Some(fact) = fact {
        let stale = match fact.source_digest() {
            Some(expected) => expected != digest.blake3(),
            None => fact.size().is_some_and(|size| size != digest.size()),
        };
        if stale {
            return Err(ViewItemFailure::new(
                "project_model.stale_plan",
                format!(
                    "media source {} changed since the semantic snapshot; refresh before viewing",
                    info.media_path
                ),
            ));
        }
    }
    let facts = probe_reference_video_facts(
        execution.handle,
        execution.root,
        &info.media_path,
        digest.blake3(),
        execution.cancel,
    )
    .await
    .map_err(|error| app_error_failure(&error))?;
    Ok(VideoProbeData {
        digest: digest.blake3().to_owned(),
        source_size: digest.size(),
        facts,
    })
}

fn compute_video_facts(
    location: FrameLocation,
    facts: &ProbedMediaFacts,
) -> ReferenceVideoFacts {
    let schedule = facts.frame_schedule();
    let duration = facts.presentation_duration();
    let frame_count = schedule
        .map(|schedule| u64::try_from(schedule.len()).unwrap_or(u64::MAX));
    let fps = facts
        .frame_rate()
        .filter(|rate| rate.is_finite() && *rate > 0.0)
        .or_else(|| {
            let schedule = schedule?;
            let duration = duration?;
            if schedule.len() < 2 || duration.is_zero() {
                return None;
            }
            let rate = schedule.len() as f64 / duration.as_secs_f64();
            rate.is_finite().then_some(rate)
        });
    ReferenceVideoFacts {
        duration_ms: duration.map(duration_milliseconds),
        fps,
        frame_count,
        variable_frame_rate: facts.is_variable_frame_rate(),
        source_mime_type: facts.mime_type().map(str::to_owned),
        frame: ReferenceFrameFacts {
            index: location.index(),
            presentation_time_ms: duration_milliseconds(location.presentation_time()),
            media_time_ms: duration_milliseconds(location.media_time()),
            timeline_origin_ms: duration_milliseconds(location.timeline_origin()),
            duration_ms: duration_milliseconds(location.duration()),
        },
    }
}

fn duration_milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn semantic_media_type_name(media_type: SemanticMediaType) -> &'static str {
    match media_type {
        SemanticMediaType::Image => "image",
        SemanticMediaType::Video => "video",
        SemanticMediaType::Audio => "audio",
        _ => "file",
    }
}

fn reference_item_base(info: &ResolvedReferenceInfo, position: usize) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("position".to_owned(), json!(position));
    object.insert("reference".to_owned(), json!(info.reference.as_str()));
    object.insert("address".to_owned(), json!(info.address.as_str()));
    object.insert(
        "qualifiedAddress".to_owned(),
        json!(info.qualified_address.as_str()),
    );
    object.insert("canvas".to_owned(), json!(info.canvas.as_deref()));
    object.insert("scope".to_owned(), json!(info.scope.as_str()));
    object.insert("category".to_owned(), json!(info.category.as_str()));
    object.insert("displayName".to_owned(), json!(info.display_name.as_str()));
    object
}

fn success_item_value(
    info: &ResolvedReferenceInfo,
    position: usize,
    ordinal: u64,
    image: &ReferenceImageFacts,
) -> Value {
    let mut object = reference_item_base(info, position);
    object.insert("status".to_owned(), json!("ok"));
    object.insert("ordinal".to_owned(), json!(ordinal));
    object.insert("source".to_owned(), json!(info.media_path.as_str()));
    object.insert("version".to_owned(), json!(image.version.as_str()));
    object.insert(
        "mediaType".to_owned(),
        json!(semantic_media_type_name(info.media_type)),
    );
    object.insert("mimeType".to_owned(), json!(image.mime_type));
    object.insert("sizeBytes".to_owned(), json!(image.size_bytes));
    if let Some(source_size_bytes) = image.source_size_bytes {
        object.insert("sourceSizeBytes".to_owned(), json!(source_size_bytes));
    }
    if let Some(selector) = info.selector {
        object.insert("selector".to_owned(), json!(selector_text(selector)));
    }
    if let Some(width) = image.width {
        object.insert("width".to_owned(), json!(width));
    }
    if let Some(height) = image.height {
        object.insert("height".to_owned(), json!(height));
    }
    if let Some(crop) = &image.crop {
        object.insert("crop".to_owned(), crop.clone());
    }
    if let Some(file) = &info.source_file {
        object.insert("sourceFile".to_owned(), json!(file.as_str()));
    }
    if let Some(video) = &image.video {
        if let Some(duration_ms) = video.duration_ms {
            object.insert("durationMs".to_owned(), json!(duration_ms));
        }
        if let Some(fps) = video.fps {
            object.insert("fps".to_owned(), json!(fps));
        }
        if let Some(frame_count) = video.frame_count {
            object.insert("frameCount".to_owned(), json!(frame_count));
        }
        if let Some(variable) = video.variable_frame_rate {
            object.insert("variableFrameRate".to_owned(), json!(variable));
        }
        if let Some(source_mime_type) = &video.source_mime_type {
            object.insert(
                "sourceMimeType".to_owned(),
                json!(source_mime_type.as_str()),
            );
        }
        let frame = &video.frame;
        let mut frame_object = Map::new();
        frame_object.insert("index".to_owned(), json!(frame.index));
        frame_object.insert(
            "presentationTimeMs".to_owned(),
            json!(frame.presentation_time_ms),
        );
        frame_object.insert("mediaTimeMs".to_owned(), json!(frame.media_time_ms));
        frame_object.insert(
            "timelineOriginMs".to_owned(),
            json!(frame.timeline_origin_ms),
        );
        frame_object.insert("durationMs".to_owned(), json!(frame.duration_ms));
        object.insert("frame".to_owned(), Value::Object(frame_object));
    }
    Value::Object(object)
}

fn duplicate_item_value(
    info: &ResolvedReferenceInfo,
    position: usize,
    ordinal: u64,
) -> Value {
    let mut object = reference_item_base(info, position);
    object.insert("status".to_owned(), json!("duplicate"));
    object.insert("duplicateOf".to_owned(), json!(ordinal));
    if let Some(selector) = info.selector {
        object.insert("selector".to_owned(), json!(selector_text(selector)));
    }
    Value::Object(object)
}

fn omitted_item_value(
    position: usize,
    reference: &str,
    info: Option<&ResolvedReferenceInfo>,
    failure: &ViewItemFailure,
) -> Value {
    let mut object = match info {
        Some(info) => reference_item_base(info, position),
        None => {
            let mut object = Map::new();
            object.insert("position".to_owned(), json!(position));
            object.insert("reference".to_owned(), json!(reference.trim()));
            object
        }
    };
    object.insert("status".to_owned(), json!("omitted"));
    object.insert(
        "error".to_owned(),
        json!({
            "code": failure.code.as_str(),
            "message": failure.message.as_str(),
        }),
    );
    Value::Object(object)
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
        let (name, description, parameters) = match self.operation {
            SemanticCanvasOperation::AddNode => (
                "addCanvasNode",
                "Add a media or note card to a semantic canvas; create a generation node by writing canvases/<canvas>/nodes/<id>.xml instead.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "id": { "type": "string" },
                        "nodeType": {
                            "type": "string",
                            "enum": ["media", "note"]
                        },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "data": { "type": "object" }
                    },
                    "required": ["id", "nodeType"]
                }),
            ),
            SemanticCanvasOperation::UpdateNode => (
                "updateCanvasNode",
                "Update the data of a media or note card on a semantic canvas.",
                json!({
                    "type": "object",
                    "properties": {
                        "canvasId": { "type": "string" },
                        "id": { "type": "string" },
                        "nodeType": {
                            "type": "string",
                            "enum": ["media", "note"]
                        },
                        "data": { "type": "object" }
                    },
                    "required": ["id", "nodeType", "data"]
                }),
            ),
            SemanticCanvasOperation::DeleteNodes => (
                "deleteCanvasNodes",
                "Remove cards from a semantic canvas by id.",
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
                "Move cards on a semantic canvas to new positions.",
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
                "Set the position and zoom of a semantic canvas viewport.",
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
            description,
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
            Ok(output)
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
    let document = CanvasDocument::parse(&observed.bytes)
        .map_err(|_| ToolError::Failed("agent.canvas_invalid".to_owned()))?;
    let snapshot = run.snapshot()?;
    let scope = crate::semantic_canvas::canvas_scope(path)
        .ok_or_else(|| ToolError::Failed("app.invalid_path".to_owned()))?;
    if matches!(operation, SemanticCanvasOperation::DeleteNodes) {
        let items = arguments
            .get("ids")
            .and_then(Value::as_array)
            .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
        let mut generation_ids = Vec::new();
        let mut freeform_ids = Vec::new();
        for item in items {
            let text = item
                .as_str()
                .ok_or_else(|| ToolError::InvalidArguments("ids".to_owned()))?;
            let node = NodeId::parse(text)
                .map_err(|_| ToolError::InvalidArguments("ids".to_owned()))?;
            if crate::semantic_canvas::is_generation_node_row(&snapshot, &scope, &node) {
                generation_ids.push(node);
            } else {
                freeform_ids.push(node);
            }
        }
        let handle = run.app_handle()?;
        handle
            .delete_canvas_cards(
                path.clone(),
                generation_ids.clone(),
                freeform_ids.clone(),
                context.cancel.clone(),
            )
            .await
            .map_err(|error| {
                if error.code().as_str() == "app.cancelled" {
                    ToolError::Cancelled
                } else {
                    ToolError::Failed(error.code().as_str().to_owned())
                }
            })?;
        let deleted = generation_ids
            .iter()
            .chain(freeform_ids.iter())
            .map(NodeId::as_str)
            .collect::<Vec<_>>();
        let details = json!({
            "canvas": path.as_str(),
            "deleted": deleted,
        });
        return Ok(ToolOutput::text(details.to_string()).with_details(details));
    }
    let patches = match operation {
        SemanticCanvasOperation::AddNode => {
            let id = canvas_node_id(arguments)?;
            let data = canvas_node_data(arguments)?;
            let position = canvas_point(arguments)?;
            let index = document.nodes().len();
            vec![ViewPatch::AddNode {
                index,
                node: CanvasNode::new(id, data, position),
            }]
        }
        SemanticCanvasOperation::UpdateNode => {
            let id = canvas_node_id(arguments)?;
            let data = canvas_node_data(arguments)?;
            vec![ViewPatch::SetData { node: id, data }]
        }
        SemanticCanvasOperation::MoveNodes => {
            let items = arguments
                .get("moves")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::InvalidArguments("moves".to_owned()))?;
            let mut patches = Vec::new();
            for item in items {
                let id = canvas_node_id(item)?;
                let position = canvas_point(item)?;
                patches.push(ViewPatch::MoveNode { node: id, position });
            }
            patches
        }
        SemanticCanvasOperation::DeleteNodes | SemanticCanvasOperation::SetViewport => Vec::new(),
    };
    apply_canvas_file_patches(
        run, context, path, &observed, &document, &snapshot, &scope, patches,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "canvas patch application needs the observed base, scope and encoded document pieces"
)]
async fn apply_canvas_file_patches(
    run: &SemanticToolRun,
    context: &ToolContext,
    path: &WorkspacePath,
    observed: &ObservedBase,
    document: &CanvasDocument,
    snapshot: &crate::SemanticSnapshot,
    scope: &project_model::SymbolScope,
    patches: Vec<ViewPatch>,
) -> Result<ToolOutput, ToolError> {
    crate::semantic_canvas::validate_canvas_patches(snapshot, scope, document, &patches)
        .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
    let (bytes, _) = crate::semantic_canvas::encode_canvas_patches(
        document, &patches, snapshot, scope,
    )
    .map_err(|error| ToolError::Failed(error.code().as_str().to_owned()))?;
    let edit = WorkspaceFileEdit::Replace {
        path: path.as_str().to_owned(),
        base: observed.bytes.to_vec(),
        observed_revision: observed.revision.as_str().to_owned(),
        bytes: bytes.clone(),
    };
    run.apply_change(context, path, edit, bytes).await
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
        CanvasNodeType::Media => "media",
        CanvasNodeType::Note => "note",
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
    let scope = arguments.scope();
    let rows = if arguments.search.is_some() {
        snapshot.symbols().collect::<Vec<_>>()
    } else {
        collect_rows(snapshot, category)
    };
    let valid_roots = snapshot
        .core()
        .root_symbols()
        .filter(|row| row_in_query_scope(row, scope.as_ref()))
        .map(|row| row.root().clone())
        .collect::<BTreeSet<_>>();
    let matched = rows
        .into_iter()
        .filter(|row| row_in_query_scope(row, scope.as_ref()))
        .filter(|row| valid_roots.contains(row.root()))
        .filter(|row| category.is_none_or(|category| row.category() == category))
        .filter(|row| needle.is_empty() || row_matches(row, &needle))
        .collect::<Vec<_>>();
    let total = matched.len();
    let items = matched
        .iter()
        .skip(offset)
        .take(arguments.limit)
        .map(|row| symbol_value(snapshot.core(), row))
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

fn row_in_query_scope(row: &SymbolRow, scope: Option<&SymbolScope>) -> bool {
    scope.is_none_or(|scope| row.scope() == &SymbolScope::Global || row.scope() == scope)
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
    QUERY_CATEGORIES
        .iter()
        .find(|(name, _)| *name == normalized.as_str())
        .map(|(_, category)| *category)
        .ok_or_else(|| ToolError::InvalidArguments("category".to_owned()))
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

fn symbol_value(snapshot: &CoreSemanticSnapshot, row: &SymbolRow) -> Value {
    let members = member_values(snapshot, row);
    json!({
        "id": row.root().as_str(),
        "name": row.display_name(),
        "aliases": row.aliases(),
        "category": row.category().as_str(),
        "scope": row.scope().to_string(),
        "address": row.address(),
        "canonicalAddress": row.address(),
        "qualifiedAddress": row.qualified_address(),
        "file": row.file(),
        "summary": row.summary(),
        "selectors": symbol_selectors(row.category()),
        "members": members,
    })
}

fn member_values(snapshot: &CoreSemanticSnapshot, row: &SymbolRow) -> Vec<Value> {
    let mut children = snapshot
        .symbols()
        .filter(|candidate| {
            candidate.scope() == row.scope()
                && candidate.root() == row.root()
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
    children
        .into_iter()
        .map(|member| {
            json!({
                "id": member.root().as_str(),
                "name": member.display_name(),
                "scope": member.scope().to_string(),
                "address": member.address(),
                "canonicalAddress": member.address(),
                "qualifiedAddress": member.qualified_address(),
                "category": member.category().as_str(),
            })
        })
        .collect()
}

fn symbol_selectors(category: SymbolCategory) -> Vec<&'static str> {
    match category {
        SymbolCategory::GenerationNode => {
            vec!["first", "last", "image", "name", "summary", "desc"]
        }
        SymbolCategory::Entity | SymbolCategory::Variant => {
            vec!["name", "summary", "desc", "image", "anchor"]
        }
        SymbolCategory::TimeMarker => vec!["name", "image"],
        SymbolCategory::Project
        | SymbolCategory::Media
        | SymbolCategory::Document
        | SymbolCategory::Section => vec!["name", "summary", "desc"],
        _ => vec!["name", "summary", "desc"],
    }
}

fn target_query(
    snapshot: &SemanticSnapshot,
    target: &str,
    scope: Option<&SymbolScope>,
) -> Result<Value, ToolError> {
    let target =
        parse_target(target).map_err(|_| ToolError::InvalidArguments("target".to_owned()))?;
    let resolved = match scope {
        Some(scope) => resolve_in_scope(snapshot.core(), scope, &target),
        None => resolve(snapshot.core(), &target),
    };
    match resolved {
        Ok(resolved) => Ok(json!({
            "project": snapshot.project_id(),
            "snapshotVersion": snapshot.version(),
            "target": target.as_str(),
            "item": resolved_value(snapshot.core(), &resolved),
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

fn resolved_value(snapshot: &CoreSemanticSnapshot, resolved: &ResolvedTarget) -> Value {
    let root = resolved.target().root();
    let row = snapshot.row_in_scope(resolved.scope(), resolved.address());
    json!({
        "id": root.map_or_else(|| resolved.address().to_owned(), |root| root.as_str().to_owned()),
        "name": resolved.display_name(),
        "aliases": row.map(|row| row.aliases().to_vec()).unwrap_or_default(),
        "category": resolved.category().as_str(),
        "scope": resolved.scope().to_string(),
        "address": resolved.target().as_str(),
        "canonicalAddress": resolved.address(),
        "qualifiedAddress": resolved.scope().qualified_address(resolved.address()),
        "file": row.map(|row| row.file()),
        "summary": resolved.summary(),
        "description": resolved.description(),
        "selectors": symbol_selectors(resolved.category()),
        "members": row.map(|row| member_values(snapshot, row)).unwrap_or_default(),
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
    let scope = arguments
        .scope()
        .unwrap_or(SymbolScope::Global);
    let suggested = generate_scoped_id(name, &category, &scope, snapshot.core());
    Ok(json!({
        "project": snapshot.project_id(),
        "snapshotVersion": snapshot.version(),
        "suggestedId": suggested.as_str(),
        "category": category,
        "scope": scope.to_string(),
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
        "hint": scope_violation_hint(converted.code()),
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

fn mutation_details(
    handle: &AppHandle,
    before: &SemanticSnapshot,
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
        "published": published_files(receipt, changed),
    });
    let (entries, omitted) = collect_agent_diagnostics(before, snapshot, receipt.paths());
    let diagnostics = entries
        .iter()
        .map(|entry| diagnostic_value(snapshot, &entry.path, &entry.diagnostic))
        .collect();
    if let Some(object) = details.as_object_mut() {
        object.insert("diagnostics".to_owned(), Value::Array(diagnostics));
        object.insert("diagnosticsOmitted".to_owned(), Value::from(omitted));
        if let Some(token) = repair_token(handle, receipt, changed) {
            object.insert("repairLast".to_owned(), token);
        }
    }
    details
}

fn published_files(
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
        .map(|path| json!({ "path": path.as_str() }))
        .collect()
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
        text.push_str(&format!("\nrepairLast {}", path.as_str()));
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

struct ReadSlice {
    text: String,
    first_line: usize,
    last_line: usize,
    total_lines: usize,
    next_offset: Option<usize>,
    oversized_line: Option<usize>,
    truncated: bool,
}

fn slice_lines(text: &str, offset: usize, limit: Option<usize>) -> ReadSlice {
    let lines = text.split_inclusive('\n').collect::<Vec<_>>();
    let total_lines = lines.len();
    let first_line = offset.saturating_add(1);
    if offset >= total_lines {
        return ReadSlice {
            text: String::new(),
            first_line,
            last_line: offset,
            total_lines,
            next_offset: None,
            oversized_line: None,
            truncated: false,
        };
    }
    let end = match limit {
        Some(0) => offset,
        Some(count) => offset.saturating_add(count).min(total_lines),
        None => total_lines,
    };
    let mut result = String::new();
    let mut last_line = offset;
    let mut next_offset = None;
    let mut oversized_line = None;
    let mut truncated = false;
    let mut stopped = false;
    for (index, line) in lines[offset..end].iter().enumerate() {
        let line_number = offset.saturating_add(index).saturating_add(1);
        let remaining = MAX_READ_BYTES.saturating_sub(result.len());
        if line.len() > remaining {
            truncated = true;
            if line.len() > MAX_READ_BYTES {
                oversized_line = Some(line_number);
            } else {
                next_offset = Some(line_number);
            }
            stopped = true;
            break;
        }
        result.push_str(line);
        last_line = line_number;
    }
    if !stopped {
        if end == offset && offset < total_lines {
            truncated = true;
        } else if last_line < total_lines {
            truncated = true;
            next_offset = Some(last_line.saturating_add(1));
        }
    }
    ReadSlice {
        text: result,
        first_line,
        last_line,
        total_lines,
        next_offset,
        oversized_line,
        truncated,
    }
}

fn escape_header_value(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\u{2028}' => escaped.push_str("\\u2028"),
            '\u{2029}' => escaped.push_str("\\u2029"),
            other if other.is_control() => {
                escaped.push_str(&format!("\\u{{{:x}}}", other as u32));
            }
            other => escaped.push(other),
        }
    }
    escaped
}

fn read_slice_header(path: &str, slice: &ReadSlice) -> String {
    let path = escape_header_value(path);
    let mut header = format!("path: {path}\n");
    if slice.total_lines == 0 {
        header.push_str("lines: 0 of 0\n");
        return header;
    }
    if slice.first_line > slice.total_lines {
        header.push_str(&format!(
            "lines: 0 of {} (offset {} is past the end)\n",
            slice.total_lines, slice.first_line
        ));
        return header;
    }
    if slice.last_line < slice.first_line {
        if let Some(line) = slice.oversized_line {
            header.push_str(&format!(
                "lines: 0 of {} (line {line} exceeds the {} KiB read limit and cannot be returned by read)\n",
                slice.total_lines,
                MAX_READ_BYTES / 1024
            ));
        } else {
            header.push_str(&format!(
                "lines: 0 of {} (no complete lines returned)\n",
                slice.total_lines
            ));
        }
        return header;
    }
    header.push_str(&format!(
        "lines: {}-{} of {}",
        slice.first_line, slice.last_line, slice.total_lines
    ));
    if let Some(line) = slice.oversized_line {
        header.push_str(&format!(
            " (truncated; line {line} exceeds the {} KiB read limit and cannot be returned by read)",
            MAX_READ_BYTES / 1024
        ));
    } else if let Some(next) = slice.next_offset {
        header.push_str(&format!(" (truncated; continue with offset={next})"));
    } else if slice.truncated {
        header.push_str(" (truncated)");
    }
    header.push('\n');
    header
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

pub(crate) fn is_private_path(relative: &str) -> bool {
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

pub(crate) fn workspace_tool_error(error: WorkspaceError) -> ToolError {
    match error {
        WorkspaceError::Cancelled => ToolError::Cancelled,
        other => ToolError::Failed(other.code().as_str().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project_model::{
        SemanticUpdate, SourceFile, SymbolScope, parse_source_in_scope, update_snapshot,
    };
    use media::contracts::{
        FrameSchedule, FrameSelector, MediaFacts as ContractMediaFacts,
        MediaType as ContractMediaType,
    };
    use media::playback::PixelSize;
    use std::sync::Arc;
    use std::time::Duration;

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

    #[test]
    fn query_categories_parse_every_schema_alias() {
        for (name, category) in QUERY_CATEGORIES {
            assert_eq!(parse_category(name).expect("category"), category);
        }
        assert!(parse_category("unknown").is_err());
        assert!(query_category_names().contains(&"marker"));
    }

    #[test]
    fn read_slice_reports_range_and_continuation_offset() {
        let slice = slice_lines("a\nb\nc\n", 1, Some(1));
        assert_eq!(slice.text, "b\n");
        assert_eq!(slice.first_line, 2);
        assert_eq!(slice.last_line, 2);
        assert_eq!(slice.total_lines, 3);
        assert_eq!(slice.next_offset, Some(3));
        assert!(slice.truncated);
        let header = read_slice_header("docs/x.md", &slice);
        assert!(header.contains("path: docs/x.md"));
        assert!(header.contains("lines: 2-2 of 3"));
        assert!(header.contains("offset=3"));
        let empty = slice_lines("", 0, None);
        assert_eq!(empty.text, "");
        assert_eq!(empty.total_lines, 0);
        assert!(!empty.truncated);
        assert!(read_slice_header("docs/x.md", &empty).contains("lines: 0 of 0"));
        let past = slice_lines("a\nb\n", 5, None);
        assert_eq!(past.text, "");
        assert_eq!(past.first_line, 6);
        assert_eq!(past.next_offset, None);
        assert!(read_slice_header("docs/x.md", &past).contains("past the end"));
    }

    #[test]
    fn read_slice_stops_before_partial_lines_and_reports_oversized_lines() {
        let mut text = "x".repeat(MAX_READ_BYTES - 2);
        text.push('\n');
        text.push_str("中中\n");
        text.push_str("tail\n");
        let slice = slice_lines(&text, 0, None);
        assert_eq!(slice.text, format!("{}\n", "x".repeat(MAX_READ_BYTES - 2)));
        assert_eq!(slice.last_line, 1);
        assert_eq!(slice.next_offset, Some(2));
        assert_eq!(slice.oversized_line, None);
        assert!(slice.truncated);
        let header = read_slice_header("docs/x.md", &slice);
        assert!(header.contains("lines: 1-1 of 3"));
        assert!(header.contains("continue with offset=2"));

        let oversized_line = "中".repeat((MAX_READ_BYTES / 3) + 10);
        let text = format!("head\n{oversized_line}\ntail\n");
        let slice = slice_lines(&text, 0, None);
        assert_eq!(slice.text, "head\n");
        assert_eq!(slice.last_line, 1);
        assert_eq!(slice.next_offset, None);
        assert_eq!(slice.oversized_line, Some(2));
        let header = read_slice_header("docs/x.md", &slice);
        assert!(header.contains("truncated"));
        assert!(header.contains("line 2 exceeds"));
        assert!(!header.contains("continue with offset"));

        let slice = slice_lines(&oversized_line, 0, None);
        assert_eq!(slice.text, "");
        assert_eq!(slice.last_line, 0);
        assert_eq!(slice.next_offset, None);
        assert_eq!(slice.oversized_line, Some(1));
        let header = read_slice_header("docs/x.md", &slice);
        assert!(header.contains("lines: 0 of 1"));
        assert!(header.contains("line 1 exceeds"));
    }

    #[test]
    fn read_slice_header_escapes_path_line_breaks() {
        let slice = slice_lines("a\n", 0, None);
        let header = read_slice_header("docs/evil\nlines: forged.md", &slice);
        assert!(header.contains("path: docs/evil\\nlines: forged.md"));
        assert_eq!(
            header
                .lines()
                .filter(|line| line.starts_with("lines: "))
                .collect::<Vec<_>>(),
            vec!["lines: 1-1 of 1"]
        );
    }

    #[test]
    fn resolved_value_members_follow_the_resolved_row_and_selector() {
        let source = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /></variant><variant id=\"lit\" name=\"Lit\"><desc>Light</desc></variant></entity>";
        let revision = FileRevision::from_bytes(source.as_bytes())
            .as_str()
            .to_owned();
        let mut update = SemanticUpdate::new();
        update = update.with_file(parse_source_in_scope(
            SourceFile::new(
                "entities/hero.xml".to_owned(),
                revision.clone(),
                Arc::from(source.as_bytes()),
            ),
            None,
            SymbolScope::Global,
        ));
        let snapshot = update_snapshot(None, update);
        let variant_target = parse_target("hero/lit#desc").expect("variant target");
        let resolved = resolve(&snapshot, &variant_target).expect("variant resolved");
        let value = resolved_value(&snapshot, &resolved);
        assert_eq!(value["address"], "hero/lit#desc");
        assert_eq!(value["canonicalAddress"], "hero/lit");
        assert_eq!(value["file"], "entities/hero.xml");
        let members = value["members"].as_array().expect("members");
        assert!(
            members.is_empty(),
            "variant members must not return sibling variants: {members:?}"
        );
        let root_target = parse_target("hero").expect("root target");
        let resolved = resolve(&snapshot, &root_target).expect("root resolved");
        let value = resolved_value(&snapshot, &resolved);
        assert_eq!(value["members"].as_array().map(Vec::len), Some(2));
    }

    fn view_reference_snapshot() -> (project_model::SemanticSnapshot, SymbolScope) {
        let entity = "<entity id=\"alice\" kind=\"character\" name=\"Alice\"><variant id=\"default\" name=\"Base\"><desc>Base</desc></variant><variant id=\"winter\" name=\"Winter\"><desc>Winter</desc><media id=\"portrait\" src=\"media/imports/alice-winter.png\" name=\"Portrait\" /></variant></entity>";
        let entity_revision = FileRevision::from_bytes(entity.as_bytes())
            .as_str()
            .to_owned();
        let canvas = SymbolId::parse("episode01").expect("canvas id");
        let scope = SymbolScope::Canvas(canvas);
        let node = "<video-gen id=\"shot07\" name=\"Shot 7\"><params provider=\"studio\" model=\"video-preview\" duration=\"5\" /><prompt>test</prompt><markers><marker id=\"cue\" name=\"Cue\" t=\"1.25s\" /><marker id=\"range\" name=\"Range\" start=\"0.5s\" end=\"1s\" /></markers></video-gen>";
        let result =
            r#"{"version":2,"node":"shot07","src":"media/outputs/shot07.mp4"}"#;
        let keyframe_node = "<image-gen id=\"keyframe07\" name=\"Keyframe 7\"><params provider=\"studio\" model=\"image-preview\" /><prompt>still</prompt></image-gen>";
        let keyframe_result =
            r#"{"version":2,"node":"keyframe07","src":"media/outputs/keyframe07.png"}"#;
        let snapshot = update_snapshot(
            None,
            SemanticUpdate::new()
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "entities/alice.xml".to_owned(),
                        entity_revision,
                        Arc::from(entity.as_bytes()),
                    ),
                    None,
                    SymbolScope::Global,
                ))
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/episode01/nodes/shot07.xml".to_owned(),
                        "rev-node".to_owned(),
                        Arc::from(node.as_bytes()),
                    ),
                    None,
                    scope.clone(),
                ))
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/episode01/results/shot07.json".to_owned(),
                        "rev-result".to_owned(),
                        Arc::from(result.as_bytes()),
                    ),
                    None,
                    scope.clone(),
                ))
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/episode01/nodes/keyframe07.xml".to_owned(),
                        "rev-keyframe-node".to_owned(),
                        Arc::from(keyframe_node.as_bytes()),
                    ),
                    None,
                    scope.clone(),
                ))
                .with_file(parse_source_in_scope(
                    SourceFile::new(
                        "canvases/episode01/results/keyframe07.json".to_owned(),
                        "rev-keyframe-result".to_owned(),
                        Arc::from(keyframe_result.as_bytes()),
                    ),
                    None,
                    scope.clone(),
                )),
        );
        (snapshot, scope)
    }

    #[test]
    fn view_reference_resolves_entity_variant_outputs_markers_and_imports() {
        let (snapshot, scope) = view_reference_snapshot();
        let entity = resolve_view_reference(
            &snapshot,
            &SymbolScope::Global,
            None,
            "alice/winter#image",
        )
        .expect("entity variant media");
        assert_eq!(entity.media_path.as_str(), "media/imports/alice-winter.png");
        assert_eq!(entity.media_type, SemanticMediaType::Image);
        assert_eq!(entity.selector, Some(SelectorValue::Image));
        assert_eq!(entity.address, "alice/winter#image");
        assert_eq!(entity.qualified_address, "alice/winter#image");
        assert_eq!(entity.scope, "global");
        assert!(entity.canvas.is_none());
        assert_eq!(
            entity.source_file.as_deref(),
            Some("entities/alice.xml")
        );

        let local = resolve_view_reference(
            &snapshot,
            &scope,
            Some("episode01"),
            "shot07#at=80%",
        )
        .expect("local adopted output");
        assert_eq!(local.media_path.as_str(), "media/outputs/shot07.mp4");
        assert_eq!(local.media_type, SemanticMediaType::Video);
        assert_eq!(
            local.selector,
            Some(SelectorValue::Ratio(project_model::RatioBasisPoints::new(
                8000
            )))
        );
        assert_eq!(local.address, "shot07#at=0.8000");
        assert_eq!(
            local.qualified_address,
            "canvas:episode01::shot07#at=0.8000"
        );
        assert_eq!(local.canvas.as_deref(), Some("episode01"));
        assert_eq!(local.scope, "canvas:episode01");

        let first = resolve_view_reference(
            &snapshot,
            &scope,
            Some("episode01"),
            "shot07#image",
        )
        .expect("video image selector means first frame");
        assert_eq!(first.media_path.as_str(), "media/outputs/shot07.mp4");
        assert_eq!(first.selector, Some(SelectorValue::Image));

        let marker = resolve_view_reference(
            &snapshot,
            &scope,
            Some("episode01"),
            "shot07/cue",
        )
        .expect("point marker");
        assert_eq!(marker.media_path.as_str(), "media/outputs/shot07.mp4");
        assert_eq!(
            marker.selector,
            Some(SelectorValue::Time(project_model::TimeMilliseconds::new(
                1250
            )))
        );
        let interval = resolve_view_reference(
            &snapshot,
            &scope,
            Some("episode01"),
            "shot07/range",
        )
        .expect_err("interval marker has no single frame");
        assert_eq!(interval.code, "view_reference.marker_interval");

        let keyframe = resolve_view_reference(
            &snapshot,
            &scope,
            Some("episode01"),
            "keyframe07",
        )
        .expect("bare adopted still node");
        assert_eq!(
            keyframe.media_path.as_str(),
            "media/outputs/keyframe07.png"
        );
        assert_eq!(keyframe.media_type, SemanticMediaType::Image);
        assert!(keyframe.selector.is_none());
        assert_eq!(keyframe.address, "keyframe07");
        assert_eq!(keyframe.qualified_address, "canvas:episode01::keyframe07");
        assert_eq!(keyframe.canvas.as_deref(), Some("episode01"));

        let media = resolve_view_reference(
            &snapshot,
            &SymbolScope::Global,
            None,
            "media:imports/alice-winter.png#image",
        )
        .expect("direct import");
        assert_eq!(
            media.media_path.as_str(),
            "media/imports/alice-winter.png"
        );
        assert_eq!(media.selector, Some(SelectorValue::Image));
        assert!(media.canvas.is_none());
    }

    #[test]
    fn view_reference_rejects_bad_addresses_private_paths_and_unscoped_nodes() {
        let (snapshot, scope) = view_reference_snapshot();
        let braced = resolve_view_reference(
            &snapshot,
            &SymbolScope::Global,
            None,
            "@{alice/winter#image}",
        )
        .expect_err("braced reference");
        assert_eq!(braced.code, "project_model.ref.unexpected_token");
        for bad in [
            "https://example.com/a.png",
            "../secret.png",
            "entities/secret.xml",
            "media/imports/../secret.png",
        ] {
            let failure = resolve_view_reference(&snapshot, &SymbolScope::Global, None, bad)
                .expect_err(bad);
            assert!(!failure.code.is_empty(), "{bad}");
        }
        let private = resolve_view_reference(
            &snapshot,
            &SymbolScope::Global,
            None,
            "media:imports/.secret.png#image",
        )
        .expect_err("private media path");
        assert_eq!(private.code, "view_reference.invalid_media_source");
        let protected = resolve_view_reference(
            &snapshot,
            &SymbolScope::Global,
            None,
            "media:imports/.git/secret.png#image",
        )
        .expect_err("protected private media path");
        assert_eq!(protected.code, "protected_path");
        for reference in [
            "shot07#name",
            "shot07#summary",
            "shot07#desc",
            "shot07/cue#name",
            "keyframe07#name",
            "alice/winter#name",
            "alice/winter#desc",
            "alice/winter#anchor",
            "media:imports/alice-winter.png#name",
        ] {
            let text_selector =
                resolve_view_reference(&snapshot, &scope, Some("episode01"), reference)
                    .expect_err(reference);
            assert_eq!(
                text_selector.code, "view_reference.not_viewable",
                "{reference}"
            );
        }
        let unscoped = resolve_view_reference(
            &snapshot,
            &SymbolScope::Global,
            None,
            "shot07#last",
        )
        .expect_err("canvas local node without canvas");
        assert_eq!(unscoped.code, "project_model.ref.scope_violation");
        assert!(unscoped.message.contains("canvas"));
        let missing_selector =
            resolve_view_reference(&snapshot, &scope, Some("episode01"), "shot07")
                .expect_err("video without frame selector");
        assert_eq!(missing_selector.code, "project_model.ref.selector_required");
    }

    #[test]
    fn view_reference_items_keep_unique_ordinals_and_refer_duplicates_back() {
        let info = ResolvedReferenceInfo {
            reference: "shot07#f=0".to_owned(),
            address: "shot07#f=0".to_owned(),
            qualified_address: "canvas:episode01::shot07#f=0".to_owned(),
            canvas: Some("episode01".to_owned()),
            scope: "canvas:episode01".to_owned(),
            category: "generation_node".to_owned(),
            display_name: "Shot 7".to_owned(),
            source_file: Some("canvases/episode01/nodes/shot07.xml".to_owned()),
            media_path: WorkspacePath::parse("media/outputs/shot07.mp4").expect("media path"),
            media_type: SemanticMediaType::Video,
            selector: Some(SelectorValue::Frame(project_model::FrameIndex::new(0))),
        };
        let image = ReferenceImageFacts {
            mime_type: "image/png",
            size_bytes: 1200,
            source_size_bytes: Some(9000),
            version: "digest".to_owned(),
            width: Some(640),
            height: Some(360),
            crop: None,
            video: Some(ReferenceVideoFacts {
                duration_ms: Some(1200),
                fps: Some(25.0),
                frame_count: Some(30),
                variable_frame_rate: Some(true),
                source_mime_type: Some("video/mp4".to_owned()),
                frame: ReferenceFrameFacts {
                    index: 0,
                    presentation_time_ms: 0,
                    media_time_ms: 0,
                    timeline_origin_ms: 0,
                    duration_ms: 100,
                },
            }),
        };
        let success = success_item_value(&info, 1, 1, &image);
        assert_eq!(success["status"], "ok");
        assert_eq!(success["ordinal"].as_u64(), Some(1));
        assert_eq!(success["address"], "shot07#f=0");
        assert_eq!(success["canvas"], "episode01");
        assert_eq!(success["source"], "media/outputs/shot07.mp4");
        assert_eq!(success["version"], "digest");
        assert!(success.get("sourceDigest").is_none());
        assert_eq!(success["sourceSizeBytes"].as_u64(), Some(9000));
        assert_eq!(success["selector"], "f=0");
        assert_eq!(success["durationMs"].as_u64(), Some(1200));
        assert_eq!(success["fps"].as_f64(), Some(25.0));
        assert_eq!(success["frameCount"].as_u64(), Some(30));
        assert_eq!(success["variableFrameRate"].as_bool(), Some(true));
        assert_eq!(success["sourceMimeType"], "video/mp4");
        assert!(success.get("frameIndex").is_none());
        assert!(success.get("frameTimeMs").is_none());
        assert!(success.get("mediaTimeMs").is_none());
        assert_eq!(success["frame"]["index"].as_u64(), Some(0));
        assert_eq!(success["frame"]["presentationTimeMs"].as_u64(), Some(0));
        assert_eq!(success["frame"]["mediaTimeMs"].as_u64(), Some(0));
        assert_eq!(success["frame"]["timelineOriginMs"].as_u64(), Some(0));
        assert_eq!(success["frame"]["durationMs"].as_u64(), Some(100));
        assert!(success["frame"].get("selector").is_none());
        let mut duplicate_info = info.clone();
        duplicate_info.reference = "shot07#first".to_owned();
        duplicate_info.address = "shot07#first".to_owned();
        duplicate_info.selector = Some(SelectorValue::First);
        let duplicate = duplicate_item_value(&duplicate_info, 2, 1);
        assert!(duplicate.get("ordinal").is_none());
        assert_eq!(duplicate["status"], "duplicate");
        assert_eq!(duplicate["duplicateOf"].as_u64(), Some(1));
        assert_eq!(duplicate["reference"], "shot07#first");
        assert_eq!(duplicate["selector"], "first");
        assert!(duplicate.get("version").is_none());
        assert!(duplicate.get("frame").is_none());
        assert!(duplicate.get("source").is_none());
        assert!(duplicate.get("sizeBytes").is_none());
        let failure = ViewItemFailure::new(
            "project_model.ref.scope_violation",
            "canvas is required for canvas-local node addresses",
        );
        let omitted = omitted_item_value(3, "unknown#last", None, &failure);
        assert!(omitted.get("ordinal").is_none());
        assert_eq!(omitted["status"], "omitted");
        assert_eq!(
            omitted["error"]["code"],
            "project_model.ref.scope_violation"
        );
        let scope = SymbolScope::Canvas(SymbolId::parse("episode01").expect("canvas"));
        let output = build_view_reference_output(
            Some("episode01"),
            &scope,
            vec![
                ProcessedViewReference {
                    value: success.clone(),
                    image: Some(ToolContent::Image {
                        mime_type: "image/png".to_owned(),
                        bytes: vec![1, 2, 3],
                    }),
                    status: ViewReferenceStatus::Ready,
                },
                ProcessedViewReference {
                    value: duplicate.clone(),
                    image: None,
                    status: ViewReferenceStatus::Duplicate,
                },
                ProcessedViewReference {
                    value: omitted.clone(),
                    image: None,
                    status: ViewReferenceStatus::Omitted,
                },
            ],
        )
        .expect("partial output");
        assert!(!output.failed);
        assert_eq!(output.content.len(), 4);
        match &output.content[0] {
            ToolContent::Text(text) => assert!(text.contains("\"ordinal\":1")),
            _ => panic!("first item must be a text label"),
        }
        match &output.content[1] {
            ToolContent::Image { mime_type, bytes } => {
                assert_eq!(mime_type.as_str(), "image/png");
                assert_eq!(bytes.as_slice(), &[1, 2, 3]);
            }
            _ => panic!("ready image must follow its label"),
        }
        let details = output.details.expect("details");
        assert!(details.get("items").is_none());
        assert_eq!(details["referenceCount"].as_u64(), Some(3));
        assert_eq!(details["imageCount"].as_u64(), Some(1));
        assert_eq!(details["duplicateCount"].as_u64(), Some(1));
        assert_eq!(details["omittedCount"].as_u64(), Some(1));
        assert_eq!(details["scope"], "canvas:episode01");
        let failed_output = build_view_reference_output(
            None,
            &SymbolScope::Global,
            vec![ProcessedViewReference {
                value: omitted,
                image: None,
                status: ViewReferenceStatus::Omitted,
            }],
        )
        .expect("failed output");
        assert!(failed_output.failed);
        assert_eq!(failed_output.content.len(), 1);
        let args = json!({"references": ["alice/winter#image"]});
        assert_eq!(
            parse_view_reference_arguments(&args)
                .expect("one reference")
                .len(),
            1
        );
        assert!(
            parse_view_reference_arguments(&json!({"references": []})).is_err()
        );
        let too_many = json!({
            "references": (0..9).map(|index| format!("r{index}")).collect::<Vec<_>>()
        });
        assert!(parse_view_reference_arguments(&too_many).is_err());
        assert!(parse_view_canvas_argument(&json!({"canvas": "Bad Id"})).is_err());
        assert!(
            parse_view_canvas_argument(&json!({"canvas": "episode01"}))
                .expect("canvas")
                .is_some()
        );
    }

    #[test]
    fn view_reference_crop_accepts_only_regions_inside_the_image() {
        for absent in [json!({}), json!({"crop": null})] {
            assert_eq!(parse_view_crop_argument(&absent).expect("no crop"), None);
        }
        let region = |x: f64, y: f64, w: f64, h: f64| {
            json!({"crop": {"x": x, "y": y, "w": w, "h": h}})
        };
        for valid in [
            region(0.0, 0.0, 1.0, 1.0),
            region(0.7, 0.8, 0.3, 0.2),
            region(0.1, 0.75, 0.8, 0.25),
        ] {
            assert!(
                parse_view_crop_argument(&valid)
                    .expect("valid crop")
                    .is_some(),
                "{valid}"
            );
        }
        for invalid in [
            region(-0.1, 0.0, 0.5, 0.5),
            region(0.0, 0.0, 0.0, 0.5),
            region(0.0, 0.0, 0.5, -0.5),
            region(0.6, 0.0, 0.5, 0.5),
            region(0.0, 0.6, 0.5, 0.5),
            region(1.0, 0.0, 0.1, 0.5),
            json!({"crop": {"x": 0.0, "y": 0.0, "w": 0.5}}),
            json!({"crop": {"x": "0", "y": 0.0, "w": 0.5, "h": 0.5}}),
            json!({"crop": [0.0, 0.0, 0.5, 0.5]}),
        ] {
            assert!(parse_view_crop_argument(&invalid).is_err(), "{invalid}");
        }
        for category in [SymbolCategory::Entity, SymbolCategory::Variant] {
            assert!(symbol_selectors(category).contains(&"anchor"));
        }
    }

    #[test]
    fn view_reference_still_mime_and_fact_errors_reject_clearly() {
        assert_eq!(
            supported_still_image_mime(b"\x89PNG\r\n\x1a\nrest"),
            Some("image/png")
        );
        assert_eq!(
            supported_still_image_mime(b"\xff\xd8\xff\xe0"),
            Some("image/jpeg")
        );
        assert_eq!(supported_still_image_mime(b"GIF87a"), Some("image/gif"));
        assert_eq!(supported_still_image_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(
            supported_still_image_mime(b"RIFF\x00\x00\x00\x00WEBP"),
            Some("image/webp")
        );
        assert_eq!(
            supported_still_image_mime(b"RIFF\x00\x00\x00\x00WAVE"),
            None
        );
        assert_eq!(supported_still_image_mime(b"BM\x00\x00"), None);
        assert_eq!(
            supported_still_image_mime(b"\x00\x00\x00\x18ftypheic"),
            None
        );
        assert_eq!(supported_still_image_mime(b"<svg></svg>"), None);
        assert_eq!(
            fact_error_failure(MediaFactError::Missing, "media/imports/a.png").code,
            "project_model.ref.media_missing"
        );
        assert_eq!(
            fact_error_failure(MediaFactError::Unsupported, "media/imports/a.png").code,
            "media.unsupported_codec"
        );
        assert_eq!(
            fact_error_failure(MediaFactError::Unreadable, "media/imports/a.png").code,
            "media.decode_failed"
        );
    }

    #[test]
    fn view_reference_video_facts_follow_the_vfr_presentation_schedule() {
        let schedule = FrameSchedule::from_presentation_times(
            vec![
                Duration::from_millis(0),
                Duration::from_millis(100),
                Duration::from_millis(300),
                Duration::from_millis(1000),
            ],
            Some(Duration::from_millis(1200)),
        )
        .expect("frame schedule");
        let facts = ContractMediaFacts::new()
            .with_media_type(ContractMediaType::Video)
            .with_mime_type("video/mp4")
            .with_duration(Duration::from_millis(1200))
            .with_dimensions(PixelSize(640, 360))
            .with_frame_schedule(schedule);
        let location = facts
            .select_frame(FrameSelector::Index(2))
            .expect("frame location");
        let computed = compute_video_facts(location, &facts);
        assert_eq!(computed.frame.index, 2);
        assert_eq!(computed.frame.presentation_time_ms, 300);
        assert_eq!(computed.frame.duration_ms, 700);
        assert_eq!(computed.duration_ms, Some(1200));
        assert_eq!(computed.frame_count, Some(4));
        assert_eq!(computed.variable_frame_rate, Some(true));
        assert_eq!(computed.source_mime_type.as_deref(), Some("video/mp4"));
        let rate = computed.fps.expect("derived fps");
        assert!((rate - 4.0 / 1.2).abs() < 1e-9);
    }

    async fn grep_workspace(files: &[(&str, &[u8])]) -> (tempfile::TempDir, Workspace) {
        let directory = tempfile::tempdir().expect("temp");
        for (name, bytes) in files {
            std::fs::write(directory.path().join(name), bytes).expect("fixture file");
        }
        let root = WorkspaceRoot::open(directory.path()).await.expect("root");
        (directory, Workspace::new(root))
    }

    async fn grep_files(workspace: &Workspace, pattern: &str, names: &[&str]) -> ToolOutput {
        let cancel = CancellationToken::new();
        let mut scan = GrepScan::new(workspace, pattern, false, &cancel);
        for name in names {
            let path = WorkspacePath::parse(name).expect("path");
            scan.scan_file(&path, false).await.expect("scan");
        }
        scan.into_output(pattern)
    }

    #[tokio::test]
    async fn grep_finds_multibyte_matches_across_and_past_the_read_limit() {
        let filler = format!("{}\n", "雨".repeat(30));
        let boundary_line = MAX_READ_BYTES / filler.len() + 1;
        let total_lines = boundary_line * 2;
        let mut text = String::new();
        for line_number in 1..=total_lines {
            if line_number == boundary_line {
                assert!(text.len() < MAX_READ_BYTES);
                text.push_str(&"灯塔".repeat(20));
                text.push('\n');
                assert!(text.len() > MAX_READ_BYTES);
            } else if line_number == total_lines {
                text.push_str("结尾的灯塔");
            } else {
                text.push_str(&filler);
            }
        }
        assert!(text.len() > 300 * 1024);
        let (_directory, workspace) = grep_workspace(&[("novel.md", text.as_bytes())]).await;

        let output = grep_files(&workspace, "灯塔", &["novel.md"]).await;

        assert_eq!(
            output.text_content(),
            format!(
                "novel.md:{boundary_line}:{}\nnovel.md:{total_lines}:结尾的灯塔",
                "灯塔".repeat(20)
            )
        );
        assert_eq!(
            output.details,
            Some(json!({
                "matchCount": 2,
                "scannedFiles": 1,
                "scannedLines": total_lines,
                "skippedCount": 0,
                "skippedFiles": [],
                "truncated": false,
                "coverageComplete": true,
            }))
        );
    }

    #[tokio::test]
    async fn grep_names_every_skipped_file_with_its_reason() {
        let (directory, workspace) = grep_workspace(&[
            ("notes.txt", b"lantern\n"),
            ("poster.png", b"lantern\n"),
            ("raw.txt", b"lantern \xff\xfe\n"),
        ])
        .await;
        std::fs::File::create(directory.path().join("huge.txt"))
            .and_then(|file| file.set_len(MAX_GREP_FILE_BYTES + 1))
            .expect("oversized file");

        let output = grep_files(
            &workspace,
            "lantern",
            &["notes.txt", "poster.png", "raw.txt", "huge.txt", "missing.txt"],
        )
        .await;

        assert_eq!(
            output.text_content(),
            "notes.txt:1:lantern\n[note] grep skipped 4 path(s): poster.png (binary), raw.txt (non_utf8), huge.txt (too_large), missing.txt (unreadable)"
        );
        assert_eq!(
            output.details,
            Some(json!({
                "matchCount": 1,
                "scannedFiles": 1,
                "scannedLines": 1,
                "skippedCount": 4,
                "skippedFiles": [
                    { "path": "poster.png", "reason": "binary" },
                    { "path": "raw.txt", "reason": "non_utf8" },
                    { "path": "huge.txt", "reason": "too_large" },
                    { "path": "missing.txt", "reason": "unreadable" },
                ],
                "truncated": false,
                "coverageComplete": false,
            }))
        );
    }

    #[tokio::test]
    async fn grep_reports_complete_coverage_for_clean_searches() {
        let (_directory, workspace) =
            grep_workspace(&[("a.txt", b"one\ntwo\n"), ("b.txt", b"three\n")]).await;

        let output = grep_files(&workspace, "absent", &["a.txt", "b.txt"]).await;

        assert_eq!(output.text_content(), "");
        assert_eq!(
            output.details,
            Some(json!({
                "matchCount": 0,
                "scannedFiles": 2,
                "scannedLines": 3,
                "skippedCount": 0,
                "skippedFiles": [],
                "truncated": false,
                "coverageComplete": true,
            }))
        );
    }

    #[tokio::test]
    async fn grep_stops_at_the_match_cap_with_incomplete_coverage() {
        let text = "lantern\n".repeat(MAX_GREP_RESULTS + 1);
        let (_directory, workspace) = grep_workspace(&[("notes.txt", text.as_bytes())]).await;

        let output = grep_files(&workspace, "lantern", &["notes.txt"]).await;

        let details = output.details.expect("details");
        assert_eq!(details["matchCount"], MAX_GREP_RESULTS);
        assert_eq!(details["scannedLines"], MAX_GREP_RESULTS);
        assert_eq!(details["truncated"], true);
        assert_eq!(details["coverageComplete"], false);
    }

    #[test]
    fn grep_note_bounds_the_named_skipped_files() {
        let skipped_files = (0..MAX_GREP_NOTE_SKIPPED_FILES + 3)
            .map(|index| SkippedGrepFile {
                path: format!("media/{index}.png"),
                reason: "binary",
            })
            .collect::<Vec<_>>();
        let note = grep_note("lantern", &[], &skipped_files, false).expect("note");
        assert!(note.contains("grep skipped 23 path(s): media/0.png (binary), "));
        assert!(note.ends_with("media/19.png (binary) ... and 3 more"));
    }

    #[test]
    fn grep_excerpt_keeps_the_match_of_an_oversized_line() {
        let line = format!("{}灯塔{}", "雨".repeat(5_000), "雾".repeat(5_000));
        let match_start = line.find("灯塔").expect("match");
        let excerpt = grep_excerpt(&line, match_start);
        assert!(excerpt.contains("雨灯塔雾"));
        assert!(excerpt.starts_with('…') && excerpt.ends_with('…'));
        assert!(excerpt.len() <= MAX_GREP_LINE_BYTES + 2 * '…'.len_utf8());
        assert_eq!(grep_excerpt("短句灯塔", 6), "短句灯塔");
    }
}
