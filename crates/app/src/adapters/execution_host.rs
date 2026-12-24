use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
#[cfg(target_os = "macos")]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

use agent::{
    AgentError, ExecutionEnvironment, ExecutionHost, ExecutionRequest, ToolContext, ToolError,
    ToolOutput, WorkspaceFileEdit, WorkspaceFiles, WorkspaceId,
};
#[cfg(target_os = "macos")]
use agent::{WorkspaceDirectoryEntry, WorkspaceFileMetadata};
use canvas::CanvasDocument;
#[cfg(target_os = "macos")]
use project_model::CONTINUITY_LEDGER_PATH;
use project_model::{Diagnostic, Severity};
use serde_json::{Value, json};
use types::{CancellationToken, RunId};
use workspace::{
    EntryType, FileRevision, PrivateTemporaryDirectory, Workspace, WorkspaceChange, WorkspaceError,
    WorkspacePath, WorkspaceRoot,
};
#[cfg(target_os = "macos")]
use workspace::{PrivateTemporaryRoot, WriteMode, WriteOptions};

use crate::PortFuture;
use crate::adapters::run_admission::RunRegistry;
#[cfg(target_os = "macos")]
use crate::adapters::semantic_tools::is_private_path;
use crate::adapters::semantic_tools::{AGENT_PATH_HINT, normalize_agent_path, scope_violation_hint};
use crate::project_transaction::{
    AgentEditConflict, AgentEditError, AgentTurnKey, ProjectEpoch, ProjectPatch, ProjectTransaction,
is_reserved_agent_path,
};
use crate::{AppError, AppHandle, Shared, StateMutex};

const MAX_CANVAS_SCAN_BYTES: u64 = 20 * 1024 * 1024;
const MAXIMUM_AGENT_DIAGNOSTICS: usize = 20;
const MAXIMUM_CONFLICT_FRAGMENT_BYTES: usize = 4_000;
const MAXIMUM_FIX_TEXT_BYTES: usize = 1_000;

#[derive(Default)]
pub(crate) struct ExecutionTemporaries {
    by_run: StateMutex<HashMap<RunId, Vec<PrivateTemporaryDirectory>>>,
}

impl ExecutionTemporaries {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn insert(&self, run_id: RunId, directory: PrivateTemporaryDirectory) {
        let mut map = self
            .by_run
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        map.entry(run_id).or_default().push(directory);
    }

    pub(crate) fn remove_run(&self, run_id: &RunId) {
        let removed = self
            .by_run
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(run_id);
        drop(removed);
    }

    pub(crate) fn clear(&self) {
        let drained: Vec<Vec<PrivateTemporaryDirectory>> = self
            .by_run
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .drain()
            .map(|(_, directories)| directories)
            .collect();
        drop(drained);
    }
}

impl AppHandle {
    fn agent_project_root(&self) -> Result<PathBuf, ToolError> {
        let state = self.state();
        state
            .project
            .as_ref()
            .map(|project| project.root.path().to_path_buf())
            .ok_or_else(|| ToolError::Failed("app.no_project".to_owned()))
    }

    pub(crate) async fn apply_agent_file_batch(
        &self,
        epoch: ProjectEpoch,
        turn: AgentTurnKey,
        edits: Vec<WorkspaceFileEdit>,
        cancel: CancellationToken,
    ) -> Result<ToolOutput, ToolError> {
        if cancel.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let project_root = self.agent_project_root()?;
        let patches = agent_file_patches(edits, &project_root)?;
        let before = self
            .semantic_snapshot()
            .map_err(|error| agent_tool_error(&error))?;
        if patches.is_empty() {
            return Ok(agent_unchanged_output(&before));
        }
        let workspace = self
            .semantic_workspace()
            .map(|(workspace, _)| workspace)
            .map_err(|error| agent_tool_error(&error))?;
        let created = patches
            .iter()
            .filter_map(|patch| match patch {
                ProjectPatch::AgentCreate { path, .. } | ProjectPatch::AgentMove { to: path, .. } => {
                    Some(path.clone())
                }
                _ => None,
            })
            .collect::<HashSet<_>>();
        let transaction = ProjectTransaction::new(epoch).with_patches(patches);
        match self.commit_agent_edit(turn, transaction, cancel).await {
            Ok((receipt, snapshot)) => {
                self.agent_batch_output(&workspace, &receipt, &created, &before, &snapshot)
                    .await
            }
            Err(AgentEditError::Conflict(conflict)) => Ok(agent_conflict_output(&conflict)),
            Err(AgentEditError::Manifest(diagnostics)) => Ok(agent_manifest_output(&diagnostics)),
            Err(AgentEditError::Error(error)) => {
                if error.code().as_str().ends_with("cancelled") {
                    Err(ToolError::Cancelled)
                } else {
                    Ok(agent_failure_output(&error))
                }
            }
        }
    }

    async fn agent_batch_output(
        &self,
        workspace: &Workspace,
        receipt: &crate::project_transaction::TransactionReceipt,
        created: &HashSet<WorkspacePath>,
        before: &crate::semantic::SemanticSnapshot,
        snapshot: &crate::semantic::SemanticSnapshot,
    ) -> Result<ToolOutput, ToolError> {
        if receipt.paths().is_empty() {
            return Ok(agent_unchanged_output(snapshot));
        }
        let cancel = CancellationToken::new();
        let mut files = Vec::with_capacity(receipt.paths().len());
        let mut text = Vec::new();
        for path in receipt.paths() {
            let exists = match workspace.stat(path).await {
                Ok(info) => info.is_some(),
                Err(WorkspaceError::NotFound) => false,
                Err(WorkspaceError::Cancelled) => return Err(ToolError::Cancelled),
                Err(error) => return Err(agent_workspace_tool_error(error)),
            };
            files.push(json!({ "path": path.as_str(), "deleted": !exists }));
            let change = match (exists, created.contains(path)) {
                (true, true) => "created",
                (true, false) => "updated",
                (false, _) => "deleted",
            };
            text.push(format!("{} {change}", path.as_str()));
        }
        let (entries, omitted) = collect_agent_diagnostics(before, snapshot, receipt.paths());
        let mut diagnostic_bytes: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
        for entry in &entries {
            if !diagnostic_bytes.contains_key(&entry.path) {
                let bytes = read_agent_file(workspace, &entry.path, &cancel).await?;
                diagnostic_bytes.insert(entry.path.clone(), bytes);
            }
        }
        let mut diagnostics = Vec::with_capacity(entries.len());
        for entry in &entries {
            let bytes = diagnostic_bytes.get(&entry.path).and_then(Option::as_deref);
            diagnostics.push(agent_diagnostic_value(
                &entry.path,
                &entry.diagnostic,
                bytes,
            ));
            text.push(agent_diagnostic_line(&entry.path, &entry.diagnostic, bytes));
        }
        if omitted > 0 {
            text.push(format!(
                "{omitted} more diagnostics; run semantic_query with diagnosticsPath to list them"
            ));
        }
        let details = json!({
            "status": "committed",
            "transaction": receipt.transaction().as_str(),
            "version": receipt.version(),
            "snapshotVersion": receipt.snapshot_version(),
            "files": files,
            "diagnostics": diagnostics,
            "diagnosticsOmitted": omitted,
        });
        let mut summary = format!(
            "Wrote {} file(s) at snapshot {}.",
            receipt.paths().len(),
            snapshot.version()
        );
        if !text.is_empty() {
            summary.push('\n');
            summary.push_str(&text.join("\n"));
        }
        Ok(ToolOutput::text(summary).with_details(details))
    }
}

fn agent_file_patches(
    edits: Vec<WorkspaceFileEdit>,
    project_root: &Path,
) -> Result<Vec<ProjectPatch>, ToolError> {
    let mut patches = Vec::with_capacity(edits.len());
    for edit in edits {
        match edit {
            WorkspaceFileEdit::Create { path, bytes } => {
                patches.push(ProjectPatch::agent_create(
                    agent_workspace_path(&path, project_root)?,
                    bytes,
                ));
            }
            WorkspaceFileEdit::Replace {
                path,
                base,
                observed_revision,
                bytes,
            } => {
                let revision = agent_revision(&base, &observed_revision)?;
                patches.push(ProjectPatch::agent_replace(
                    agent_workspace_path(&path, project_root)?,
                    base,
                    revision,
                    None,
                    bytes,
                ));
            }
            WorkspaceFileEdit::Delete {
                path,
                base,
                observed_revision,
            } => {
                let revision = agent_revision(&base, &observed_revision)?;
                patches.push(ProjectPatch::agent_delete(
                    agent_workspace_path(&path, project_root)?,
                    base,
                    revision,
                    None,
                ));
            }
            WorkspaceFileEdit::Move {
                from,
                to,
                base,
                observed_revision,
                bytes,
            } => {
                let revision = agent_revision(&base, &observed_revision)?;
                patches.push(ProjectPatch::agent_move(
                    agent_workspace_path(&from, project_root)?,
                    agent_workspace_path(&to, project_root)?,
                    base,
                    revision,
                    None,
                    bytes,
                ));
            }
            _ => return Err(ToolError::InvalidArguments("edit".to_owned())),
        }
    }
    Ok(patches)
}

fn agent_workspace_path(text: &str, project_root: &Path) -> Result<WorkspacePath, ToolError> {
    normalize_agent_path(text, project_root)
        .map_err(|_| ToolError::InvalidArguments(AGENT_PATH_HINT.to_owned()))
}

fn ensure_agent_patch_path(text: &str, project_root: &Path) -> Result<WorkspacePath, AgentError> {
    let path = normalize_agent_path(text, project_root)
        .map_err(|_| AgentError::InvalidCommand(AGENT_PATH_HINT.to_owned()))?;
    if is_reserved_agent_path(&path) {
        return Err(AgentError::InvalidCommand(format!(
            "protected_path: {}",
            path.as_str()
        )));
    }
    Ok(path)
}

fn agent_revision(base: &[u8], observed: &str) -> Result<FileRevision, ToolError> {
    let revision = FileRevision::from_bytes(base);
    if revision.as_str() != observed {
        return Err(ToolError::InvalidArguments("observedRevision".to_owned()));
    }
    Ok(revision)
}

fn agent_tool_error(error: &AppError) -> ToolError {
    if error.code().as_str().ends_with("cancelled") {
        ToolError::Cancelled
    } else {
        ToolError::Failed(error.code().as_str().to_owned())
    }
}

fn agent_workspace_tool_error(error: WorkspaceError) -> ToolError {
    match error {
        WorkspaceError::Cancelled => ToolError::Cancelled,
        other => ToolError::Failed(other.code().as_str().to_owned()),
    }
}

fn agent_unchanged_output(snapshot: &crate::semantic::SemanticSnapshot) -> ToolOutput {
    ToolOutput::text("No changes.").with_details(json!({
        "status": "unchanged",
        "snapshotVersion": snapshot.version(),
        "files": [],
        "diagnostics": [],
        "diagnosticsOmitted": 0,
    }))
}

fn agent_failure_output(error: &AppError) -> ToolOutput {
    let code = error.code().as_str().to_owned();
    ToolOutput::failure(format!("Write rejected: {code}.")).with_details(json!({
        "status": "failed",
        "code": code,
    }))
}

fn agent_manifest_output(diagnostics: &[Diagnostic]) -> ToolOutput {
    let values: Vec<Value> = diagnostics
        .iter()
        .map(|diagnostic| {
            agent_diagnostic_value(crate::semantic::MANIFEST_PATH_TEXT, diagnostic, None)
        })
        .collect();
    let lines: Vec<String> = diagnostics
        .iter()
        .map(|diagnostic| {
            agent_diagnostic_line(crate::semantic::MANIFEST_PATH_TEXT, diagnostic, None)
        })
        .collect();
    let mut summary = String::from("Manifest write rejected.");
    if !lines.is_empty() {
        summary.push('\n');
        summary.push_str(&lines.join("\n"));
    }
    ToolOutput::failure(summary).with_details(json!({
        "status": "failed",
        "code": "project_model.invalid_manifest",
        "diagnostics": values,
        "diagnosticsOmitted": 0,
    }))
}

fn agent_conflict_output(conflict: &AgentEditConflict) -> ToolOutput {
    let latest = conflict.latest();
    let mut ranges = Vec::with_capacity(conflict.ranges().len());
    let mut text_ranges = Vec::with_capacity(conflict.ranges().len());
    for range in conflict.ranges() {
        let (line, column) = latest
            .map(|bytes| agent_text_position(bytes, range.start))
            .unwrap_or((1, 1));
        let (end_line, end_column) = latest
            .map(|bytes| agent_text_position(bytes, range.end))
            .unwrap_or((1, 1));
        ranges.push(json!({
            "start": range.start,
            "end": range.end,
            "line": line,
            "column": column,
            "endLine": end_line,
            "endColumn": end_column,
        }));
        text_ranges.push(format!("{line}:{column}-{end_line}:{end_column}"));
    }
    let (fragment, truncated) =
        bound_agent_text(conflict.fragment(), MAXIMUM_CONFLICT_FRAGMENT_BYTES);
    let path = conflict.path().as_str().to_owned();
    let mut summary = format!(
        "Edit conflict: {path} changed since you last read it. Read it again before retrying."
    );
    if !text_ranges.is_empty() {
        summary.push_str(&format!(" Conflicting ranges: {}.", text_ranges.join(", ")));
    }
    if !fragment.is_empty() {
        summary.push_str("\nCurrent content near the conflict:\n");
        summary.push_str(&fragment);
    }
    ToolOutput::failure(summary).with_details(json!({
        "status": "conflict",
        "code": "project_model.revision_conflict",
        "path": path,
        "ranges": ranges,
        "fragment": {
            "text": fragment,
            "truncated": truncated,
        },
        "readHint": format!("Read {path} again before retrying."),
    }))
}

pub(crate) struct AgentDiagnosticEntry {
    pub(crate) path: String,
    pub(crate) diagnostic: Diagnostic,
}

pub(crate) fn collect_agent_diagnostics(
    before: &crate::semantic::SemanticSnapshot,
    snapshot: &crate::semantic::SemanticSnapshot,
    written: &[WorkspacePath],
) -> (Vec<AgentDiagnosticEntry>, usize) {
    let written: BTreeSet<String> = written
        .iter()
        .map(|path| path.as_str().to_owned())
        .collect();
    let mut candidates = written.clone();
    for row in snapshot.symbols() {
        candidates.insert(row.file().to_owned());
    }
    for path in &written {
        for diagnostic in snapshot.diagnostics(path) {
            for related in diagnostic.related() {
                if let Some(related_path) = related.path() {
                    candidates.insert(related_path.to_owned());
                }
            }
        }
    }
    let mut entries = Vec::new();
    for path in candidates {
        for diagnostic in snapshot.diagnostics(&path) {
            if !written.contains(&path)
                && before.diagnostics(&path).iter().any(|known| {
                    known.code() == diagnostic.code()
                        && known.range() == diagnostic.range()
                        && known.field() == diagnostic.field()
                })
            {
                continue;
            }
            entries.push(AgentDiagnosticEntry {
                path: path.clone(),
                diagnostic: diagnostic.clone(),
            });
        }
    }
    entries.sort_by(|left, right| {
        let left_primary = written.contains(&left.path);
        let right_primary = written.contains(&right.path);
        right_primary
            .cmp(&left_primary)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| {
                left.diagnostic
                    .range()
                    .start
                    .cmp(&right.diagnostic.range().start)
            })
            .then_with(|| {
                left.diagnostic
                    .range()
                    .end
                    .cmp(&right.diagnostic.range().end)
            })
            .then_with(|| {
                left.diagnostic
                    .code()
                    .as_str()
                    .cmp(right.diagnostic.code().as_str())
            })
    });
    let omitted = entries.len().saturating_sub(MAXIMUM_AGENT_DIAGNOSTICS);
    entries.truncate(MAXIMUM_AGENT_DIAGNOSTICS);
    (entries, omitted)
}

fn agent_diagnostic_value(path: &str, diagnostic: &Diagnostic, bytes: Option<&[u8]>) -> Value {
    let (line, column) = bytes
        .map(|bytes| agent_text_position(bytes, diagnostic.range().start))
        .unwrap_or((1, 1));
    let mut value = json!({
        "path": path,
        "revision": diagnostic.revision(),
        "line": line,
        "column": column,
        "code": diagnostic.code().as_str(),
        "message": agent_diagnostic_message(diagnostic),
        "severity": diagnostic.severity().as_str(),
        "pending": false,
        "range": {
            "start": diagnostic.range().start,
            "end": diagnostic.range().end,
        },
    });
    if let Some(fix) = diagnostic.fix() {
        let (replacement, truncated) = bound_agent_text(fix.replacement(), MAXIMUM_FIX_TEXT_BYTES);
        value["fix"] = json!({
            "range": {
                "start": fix.range().start,
                "end": fix.range().end,
            },
            "replacement": replacement,
            "truncated": truncated,
        });
    }
    if let Some(hint) = scope_violation_hint(diagnostic.code().as_str()) {
        value["hint"] = json!(hint);
    }
    if !diagnostic.related().is_empty() {
        let related: Vec<Value> = diagnostic
            .related()
            .iter()
            .map(|location| {
                json!({
                    "path": location.path(),
                    "revision": location.revision(),
                    "range": {
                        "start": location.range().start,
                        "end": location.range().end,
                    },
                })
            })
            .collect();
        value["related"] = Value::Array(related);
    }
    value
}

fn agent_diagnostic_line(path: &str, diagnostic: &Diagnostic, bytes: Option<&[u8]>) -> String {
    let (line, column) = bytes
        .map(|bytes| agent_text_position(bytes, diagnostic.range().start))
        .unwrap_or((1, 1));
    let message = agent_diagnostic_message(diagnostic);
    match scope_violation_hint(diagnostic.code().as_str()) {
        Some(hint) => format!(
            "{path}:{line}:{column} [{}] {message} (fix: {hint})",
            diagnostic.code().as_str()
        ),
        None => format!(
            "{path}:{line}:{column} [{}] {message}",
            diagnostic.code().as_str()
        ),
    }
}

fn agent_diagnostic_message(diagnostic: &Diagnostic) -> String {
    match (diagnostic.field(), diagnostic.expected()) {
        (Some(field), Some(expected)) => format!("{field} expects {expected}"),
        (Some(field), None) => format!("field {field}"),
        (None, Some(expected)) => format!("expected {expected}"),
        (None, None) => match diagnostic.severity() {
            Severity::Error => "invalid value".to_owned(),
            Severity::Warning => "warning".to_owned(),
            Severity::Info => "information".to_owned(),
            _ => "diagnostic".to_owned(),
        },
    }
}

fn agent_text_position(bytes: &[u8], offset: usize) -> (usize, usize) {
    let offset = offset.min(bytes.len());
    let line_start = bytes[..offset]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line = bytes[..line_start]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    let column = String::from_utf8_lossy(&bytes[line_start..offset])
        .chars()
        .count()
        + 1;
    (line, column)
}

fn bound_agent_text(text: &str, maximum: usize) -> (String, bool) {
    if text.len() <= maximum {
        return (text.to_owned(), false);
    }
    let mut end = maximum;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

async fn read_agent_file(
    workspace: &Workspace,
    path: &str,
    cancel: &CancellationToken,
) -> Result<Option<Vec<u8>>, ToolError> {
    let Ok(path) = WorkspacePath::parse(path) else {
        return Ok(None);
    };
    match workspace.read(&path, cancel).await {
        Ok(content) => Ok(Some(content.into_parts().0)),
        Err(WorkspaceError::NotFound) => Ok(None),
        Err(WorkspaceError::Cancelled) => Err(ToolError::Cancelled),
        Err(error) => Err(agent_workspace_tool_error(error)),
    }
}

pub(crate) fn build_execution_host(
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
    temporaries: Arc<ExecutionTemporaries>,
) -> Option<Arc<dyn ExecutionHost>> {
    Some(Arc::new(ProjectExecutionHost::new(
        handle,
        runs,
        temporaries,
    )))
}

pub(crate) async fn refresh_project_after_command(handle: &AppHandle, project_id: u64) {
    let current = {
        let state = handle.state();
        state
            .project
            .as_ref()
            .is_some_and(|project| project.id == project_id)
    };
    if !current {
        return;
    }
    if let Err(error) = handle
        .semantic_watch(&WorkspaceChange::RescanRequired)
        .await
    {
        logging::warn!(
            error.code = %error.code(),
            "app.semantic_rescan_after_command_failed"
        );
    }
}

struct ProjectExecutionHost {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "sandbox execution is macOS only")
    )]
    temporaries: Arc<ExecutionTemporaries>,
}

impl ProjectExecutionHost {
    fn new(
        handle: Weak<Shared>,
        runs: Arc<RunRegistry>,
        temporaries: Arc<ExecutionTemporaries>,
    ) -> Self {
        Self {
            handle,
            runs,
            temporaries,
        }
    }

    fn resolve_project(
        &self,
        workspace_id: &WorkspaceId,
    ) -> Result<(AppHandle, WorkspaceRoot, bool, Workspace), AgentError> {
        let handle = self
            .handle
            .upgrade()
            .map(AppHandle)
            .ok_or(AgentError::SandboxUnavailable)?;
        let (root, case_insensitive_root, workspace) = {
            let state = handle.state();
            let project = state
                .project
                .as_ref()
                .ok_or(AgentError::SandboxUnavailable)?;
            let expected = format!("project-{}", project.id);
            if workspace_id.as_str() != expected {
                return Err(AgentError::SandboxUnavailable);
            }
            (
                project.root.clone(),
                project.case_insensitive_root,
                project.workspace.clone(),
            )
        };
        Ok((handle, root, case_insensitive_root, workspace))
    }

    async fn managed_snapshots(
        &self,
        request: &ExecutionRequest,
        checked_paths: Vec<String>,
        read_paths: Vec<String>,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<agent::ManagedFileSnapshot>>, AgentError> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let (handle, root, _, workspace) = self.resolve_project(&request.workspace)?;
        if !project_is_semantic(&handle) {
            return Ok(None);
        }
        for text in checked_paths {
            ensure_agent_patch_path(&text, root.path())?;
        }
        let mut normalized = Vec::with_capacity(read_paths.len());
        for text in read_paths {
            let path = ensure_agent_patch_path(&text, root.path())?;
            normalized.push((text, path));
        }
        let mut snapshots = Vec::with_capacity(normalized.len());
        for (text, path) in normalized {
            match workspace.read(&path, cancel).await {
                Ok(content) => {
                    let (bytes, revision) = content.into_parts();
                    snapshots.push(agent::ManagedFileSnapshot::new(
                        text,
                        bytes,
                        revision.as_str(),
                    ));
                }
                Err(WorkspaceError::NotFound) => {}
                Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
                Err(_) => return Err(AgentError::ToolFailed),
            }
        }
        Ok(Some(snapshots))
    }
}

impl ExecutionHost for ProjectExecutionHost {
    fn environment<'a>(
        &'a self,
        request: ExecutionRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<ExecutionEnvironment, AgentError>> {
        if self
            .runs
            .get(&request.run_id)
            .is_some_and(|binding| binding.migration_source.is_some())
        {
            return Box::pin(async { Err(AgentError::SandboxUnavailable) });
        }
        Box::pin(self.sandbox_environment(request, cancel))
    }

    fn files<'a>(
        &'a self,
        workspace_id: WorkspaceId,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>> {
        Box::pin(self.workspace_files(workspace_id, cancel))
    }

    fn supports_managed_patch(&self) -> bool {
        self.handle
            .upgrade()
            .map(AppHandle)
            .is_some_and(|handle| project_is_semantic(&handle))
    }

    fn check_managed_paths<'a>(
        &'a self,
        request: ExecutionRequest,
        paths: Vec<String>,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<(), AgentError>> {
        Box::pin(async move {
            self.managed_snapshots(&request, paths, Vec::new(), &cancel)
                .await
                .map(|_| ())
        })
    }

    fn read_managed<'a>(
        &'a self,
        request: ExecutionRequest,
        paths: Vec<String>,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Option<Vec<agent::ManagedFileSnapshot>>, AgentError>> {
        Box::pin(async move {
            let read_paths = paths.clone();
            self.managed_snapshots(&request, paths, read_paths, &cancel)
                .await
        })
    }

    fn read_managed_checked<'a>(
        &'a self,
        request: ExecutionRequest,
        checked_paths: Vec<String>,
        read_paths: Vec<String>,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Option<Vec<agent::ManagedFileSnapshot>>, AgentError>> {
        Box::pin(async move {
            self.managed_snapshots(&request, checked_paths, read_paths, &cancel)
                .await
        })
    }

    fn apply_managed_patch<'a>(
        &'a self,
        request: ExecutionRequest,
        context: ToolContext,
        call_id: String,
        changes: Vec<WorkspaceFileEdit>,
    ) -> PortFuture<'a, Result<Option<ToolOutput>, ToolError>> {
        Box::pin(async move {
            if context.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let (handle, _, _, _) = self
                .resolve_project(&request.workspace)
                .map_err(ToolError::from)?;
            let epoch = handle
                .semantic_project()
                .map_err(|_| {
                    ToolError::Failed("project_model.semantic_project_unavailable".to_owned())
                })?
                .epoch()
                .clone();
            if context.session.workspace() != &request.workspace {
                return Err(ToolError::Failed("agent.workspace_mismatch".to_owned()));
            }
            let binding = self
                .runs
                .get(&request.run_id)
                .ok_or_else(|| ToolError::Failed("agent.run_not_active".to_owned()))?;
            if binding.scope != request.scope {
                return Err(ToolError::Failed("agent.scope_mismatch".to_owned()));
            }
            if context.plan_active() {
                return Err(ToolError::Failed("agent.plan_mode_read_only".to_owned()));
            }
            let message = context.turn_id().unwrap_or(call_id.as_str()).to_owned();
            let turn = AgentTurnKey::new(request.run_id.clone(), message);
            handle
                .apply_agent_file_batch(epoch, turn, changes, context.cancel.clone())
                .await
                .map(Some)
        })
    }
}

#[cfg(target_os = "macos")]
impl ProjectExecutionHost {
    async fn sandbox_environment(
        &self,
        request: ExecutionRequest,
        cancel: CancellationToken,
    ) -> Result<ExecutionEnvironment, AgentError> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        self.runs
            .record_execution(request.run_id.clone(), request.scope);
        let (handle, root, _, workspace) = self.resolve_project(&request.workspace)?;
        let protected_relative = collect_canvas_paths(&workspace, &cancel).await?;
        let mut protected_paths = vec![root.path().join(".agent")];
        if project_is_semantic(&handle) {
            for reserved in [".git", ".openflow", "results", CONTINUITY_LEDGER_PATH] {
                protected_paths.push(root.path().join(reserved));
            }
            protected_paths.push(root.path().join(crate::semantic::MANIFEST_PATH_TEXT));
        }
        for relative in protected_relative {
            protected_paths.push(root.path().join(relative));
        }
        protected_paths.sort();
        protected_paths.dedup();
        let data_root = handle
            .data_root()
            .await
            .map_err(|_| AgentError::SandboxUnavailable)?;
        let unreadable_paths = unreadable_paths(
            data_root.path(),
            std::env::var_os("HOME").map(PathBuf::from).as_deref(),
        );
        let temp_root = PrivateTemporaryRoot::open(&data_root)
            .await
            .map_err(|_| AgentError::SandboxUnavailable)?;
        let temp_dir = temp_root
            .create_directory("agent-exec")
            .await
            .map_err(|_| AgentError::SandboxUnavailable)?;
        let temp_path = temp_dir.path().to_path_buf();
        self.temporaries.insert(request.run_id, temp_dir);
        Ok(ExecutionEnvironment::new(
            root.path().to_path_buf(),
            protected_paths,
            temp_path,
        )
        .with_unreadable_paths(unreadable_paths))
    }

    async fn workspace_files(
        &self,
        workspace_id: WorkspaceId,
        cancel: CancellationToken,
    ) -> Result<Arc<dyn WorkspaceFiles>, AgentError> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let (_, root, case_insensitive_root, workspace) = self.resolve_project(&workspace_id)?;
        let protected_canvases = collect_canvas_paths(&workspace, &cancel).await?;
        Ok(Arc::new(AppWorkspaceFiles {
            root,
            case_insensitive_root,
            workspace,
            protected_canvases,
        }) as Arc<dyn WorkspaceFiles>)
    }
}

#[cfg(not(target_os = "macos"))]
impl ProjectExecutionHost {
    async fn sandbox_environment(
        &self,
        _request: ExecutionRequest,
        _cancel: CancellationToken,
    ) -> Result<ExecutionEnvironment, AgentError> {
        Err(AgentError::SandboxUnavailable)
    }

    async fn workspace_files(
        &self,
        _workspace_id: WorkspaceId,
        _cancel: CancellationToken,
    ) -> Result<Arc<dyn WorkspaceFiles>, AgentError> {
        Err(AgentError::SandboxUnavailable)
    }
}

#[cfg(target_os = "macos")]
fn unreadable_paths(data_root: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let secrets = [
        ".ssh",
        ".aws",
        ".gnupg",
        ".netrc",
        ".config",
        ".npmrc",
        ".pypirc",
        ".docker",
        ".kube",
        ".git-credentials",
        ".azure",
        ".claude",
        ".codex",
        ".zsh_history",
        ".bash_history",
        "Library",
        "Desktop",
        "Documents",
        "Downloads",
        "Movies",
        "Music",
        "Pictures",
    ];
    ["credentials.json", "media-connections", "settings.json", "logs"]
        .into_iter()
        .map(|name| data_root.join(name))
        .chain(
            home.into_iter()
                .flat_map(|home| secrets.into_iter().map(|name| home.join(name))),
        )
        .collect()
}

pub(crate) async fn collect_canvas_paths(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<HashSet<String>, AgentError> {
    let mut found = HashSet::new();
    let mut queue =
        vec![WorkspacePath::parse("canvases").map_err(|_| AgentError::SandboxUnavailable)?];
    while let Some(directory) = queue.pop() {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
            Err(WorkspaceError::Cancelled) => return Err(AgentError::Cancelled),
            Err(_) => continue,
        };
        for entry in entries {
            let relative = entry.path().as_str();
            if is_skipped_scan_segment(relative) {
                continue;
            }
            match entry.entry_type() {
                EntryType::Directory => queue.push(entry.path().clone()),
                EntryType::File
                    if relative.to_ascii_lowercase().ends_with(".json")
                        && is_canvas_file(workspace, entry.path(), cancel).await? =>
                {
                    found.insert(relative.to_owned());
                }
                _ => {}
            }
        }
    }
    Ok(found)
}

async fn is_canvas_file(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<bool, AgentError> {
    match workspace
        .read_limited(path, MAX_CANVAS_SCAN_BYTES, cancel)
        .await
    {
        Ok(content) => {
            let (bytes, _) = content.into_parts();
            Ok(CanvasDocument::parse(&bytes).is_ok())
        }
        Err(WorkspaceError::Cancelled) => Err(AgentError::Cancelled),
        Err(_) => Ok(false),
    }
}

fn is_skipped_scan_segment(path: &str) -> bool {
    path.split('/').any(|segment| {
        segment.eq_ignore_ascii_case(".agent")
            || segment.eq_ignore_ascii_case(".git")
            || segment.eq_ignore_ascii_case(".openflow")
            || segment.eq_ignore_ascii_case("assets")
    })
}

pub(crate) fn is_protected_agent_path(relative: &str, protected_canvases: &HashSet<String>) -> bool {
    let trimmed = relative.trim_matches('/');
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.eq_ignore_ascii_case(crate::semantic::MANIFEST_PATH_TEXT)
        || protected_canvases
            .iter()
            .any(|canvas| canvas.eq_ignore_ascii_case(trimmed))
    {
        return true;
    }
    if trimmed.split('/').any(|segment| {
        segment.eq_ignore_ascii_case(".agent")
            || segment.eq_ignore_ascii_case(".git")
            || segment.eq_ignore_ascii_case(".openflow")
    }) {
        return true;
    }
    let first = trimmed
        .split('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or_default();
    first.eq_ignore_ascii_case("legacy") || first.eq_ignore_ascii_case("results")
}

fn project_is_semantic(handle: &AppHandle) -> bool {
    handle.semantic_project().is_ok()
}

#[cfg(target_os = "macos")]
fn is_continuity_ledger(relative: &str) -> bool {
    relative.eq_ignore_ascii_case(CONTINUITY_LEDGER_PATH)
}

#[cfg(target_os = "macos")]
fn is_protected_delete_target(relative: &str, protected_canvases: &HashSet<String>) -> bool {
    if is_protected_agent_path(relative, protected_canvases) || is_continuity_ledger(relative) {
        return true;
    }
    let lower = relative.to_ascii_lowercase();
    let prefix = format!("{lower}/");
    if ".agent".starts_with(&prefix) {
        return true;
    }
    protected_canvases.iter().any(|canvas| {
        let canvas_lower = canvas.to_ascii_lowercase();
        canvas_lower == lower || canvas_lower.starts_with(&prefix)
    })
}

#[cfg(target_os = "macos")]
struct AppWorkspaceFiles {
    root: WorkspaceRoot,
    case_insensitive_root: bool,
    workspace: Workspace,
    protected_canvases: HashSet<String>,
}

#[cfg(target_os = "macos")]
impl AppWorkspaceFiles {
    fn resolve_path(&self, path: &Path, for_write: bool) -> Result<WorkspacePath, AgentError> {
        let owned_relative;
        let relative_path = if path.is_absolute() {
            owned_relative = strip_root_prefix(path, self.root.path(), self.case_insensitive_root)
                .ok_or_else(|| AgentError::InvalidCommand("path_outside_workspace".to_owned()))?;
            owned_relative.as_path()
        } else {
            path
        };
        let mut segments = Vec::new();
        for component in relative_path.components() {
            match component {
                Component::CurDir => {}
                Component::Normal(part) => {
                    let text = part
                        .to_str()
                        .ok_or_else(|| AgentError::InvalidCommand("invalid_path".to_owned()))?;
                    segments.push(text);
                }
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(AgentError::InvalidCommand(
                        "path_outside_workspace".to_owned(),
                    ));
                }
            }
        }
        let joined = segments.join("/");
        let workspace_path = WorkspacePath::parse(&joined)
            .map_err(|_| AgentError::InvalidCommand("invalid_path".to_owned()))?;
        if is_private_path(workspace_path.as_str()) {
            return Err(AgentError::InvalidCommand("protected_path".to_owned()));
        }
        if for_write
            && (is_protected_agent_path(workspace_path.as_str(), &self.protected_canvases)
                || is_continuity_ledger(workspace_path.as_str()))
        {
            return Err(AgentError::InvalidCommand("protected_path".to_owned()));
        }
        Ok(workspace_path)
    }

    fn is_protected_delete(&self, relative: &str) -> bool {
        is_protected_delete_target(relative, &self.protected_canvases)
    }

    async fn write_atomic(&self, target: &WorkspacePath, bytes: &[u8]) -> Result<(), AgentError> {
        if target.as_str().is_empty() {
            return Err(AgentError::InvalidCommand("invalid_path".to_owned()));
        }
        if let Some(parent) = target.parent()
            && !parent.as_str().is_empty()
        {
            self.workspace
                .create_directory(&parent)
                .await
                .map_err(files_error)?;
        }
        match self.workspace.read(target, &CancellationToken::new()).await {
            Ok(existing) => {
                let entry_key = existing.entry_key().clone();
                let (_, revision) = existing.into_parts();
                self.workspace
                    .write_with_options(
                        target,
                        bytes,
                        WriteMode::Overwrite {
                            expected: Some(revision),
                        },
                        WriteOptions::default().with_expected_entry(entry_key),
                    )
                    .await
                    .map(|_| ())
                    .map_err(files_error)
            }
            Err(WorkspaceError::NotFound) => self
                .workspace
                .write(target, bytes, WriteMode::CreateNew)
                .await
                .map(|_| ())
                .map_err(files_error),
            Err(error) => Err(files_error(error)),
        }
    }

    async fn directory_contains_protected_entries(
        &self,
        root: &WorkspacePath,
    ) -> Result<bool, AgentError> {
        let mut queue = vec![root.clone()];
        while let Some(directory) = queue.pop() {
            let entries = match self.workspace.list(&directory).await {
                Ok(entries) => entries,
                Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
                Err(error) => return Err(files_error(error)),
            };
            for entry in entries {
                let relative = entry.path().as_str();
                if self.is_protected_delete(relative)
                    || relative
                        .split('/')
                        .any(|segment| segment.eq_ignore_ascii_case(".agent"))
                {
                    return Ok(true);
                }
                match entry.entry_type() {
                    EntryType::Directory => queue.push(entry.path().clone()),
                    EntryType::File => {}
                    _ => {}
                }
            }
        }
        Ok(false)
    }
}

#[cfg(target_os = "macos")]
fn strip_prefix_matching(path: &Path, prefix: &Path, case_insensitive: bool) -> Option<PathBuf> {
    if let Ok(rest) = path.strip_prefix(prefix) {
        return Some(rest.to_path_buf());
    }
    if !case_insensitive {
        return None;
    }
    let mut path_components = path.components();
    for prefix_component in prefix.components() {
        let path_component = path_components.next()?;
        let matched = match (prefix_component, path_component) {
            (Component::Normal(left), Component::Normal(right)) => {
                match (left.to_str(), right.to_str()) {
                    (Some(left_text), Some(right_text)) => {
                        left_text.eq_ignore_ascii_case(right_text)
                    }
                    _ => left == right,
                }
            }
            (left, right) => left == right,
        };
        if !matched {
            return None;
        }
    }
    Some(path_components.as_path().to_path_buf())
}

#[cfg(target_os = "macos")]
fn strip_root_prefix(path: &Path, root: &Path, case_insensitive: bool) -> Option<PathBuf> {
    if let Some(rest) = strip_prefix_matching(path, root, case_insensitive) {
        return Some(rest);
    }
    if let Ok(root_stripped) = root.strip_prefix("/private") {
        let alternate_root = Path::new("/").join(root_stripped);
        if let Some(rest) = strip_prefix_matching(path, &alternate_root, case_insensitive) {
            return Some(rest);
        }
    }
    if path.strip_prefix("/private").is_ok()
        && let Ok(root_without_slash) = root.strip_prefix("/")
    {
        let prefixed_root = Path::new("/private").join(root_without_slash);
        if let Some(rest) = strip_prefix_matching(path, &prefixed_root, case_insensitive) {
            return Some(rest);
        }
    }
    None
}

#[cfg(target_os = "macos")]
impl WorkspaceFiles for AppWorkspaceFiles {
    fn read(&self, path: PathBuf) -> PortFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, false)?;
            let content = self
                .workspace
                .read(&relative, &CancellationToken::new())
                .await
                .map_err(files_error)?;
            Ok(content.into_parts().0)
        })
    }

    fn write(&self, path: PathBuf, bytes: Vec<u8>) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, true)?;
            self.write_atomic(&relative, &bytes).await
        })
    }

    fn metadata(&self, path: PathBuf) -> PortFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, false)?;
            let info = self
                .workspace
                .stat(&relative)
                .await
                .map_err(files_error)?
                .ok_or_else(|| AgentError::InvalidCommand("not_found".to_owned()))?;
            Ok(WorkspaceFileMetadata {
                is_directory: info.entry_type() == EntryType::Directory,
                is_file: info.entry_type() == EntryType::File,
                is_symlink: false,
                size: info.size(),
                modified_at_ms: system_time_ms(info.modified()),
            })
        })
    }

    fn create_directory(&self, path: PathBuf) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, true)?;
            self.workspace
                .create_directory(&relative)
                .await
                .map_err(files_error)
        })
    }

    fn remove_file(&self, path: PathBuf) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, true)?;
            if relative.as_str().is_empty() {
                return Err(AgentError::InvalidCommand("invalid_path".to_owned()));
            }
            if self.is_protected_delete(relative.as_str()) {
                return Err(AgentError::InvalidCommand("protected_path".to_owned()));
            }
            let target = self
                .workspace
                .prepare_deletion(&relative, false)
                .await
                .map_err(files_error)?;
            self.workspace
                .remove(target.confirmed_by_user())
                .await
                .map_err(files_error)
        })
    }

    fn remove_directory(&self, path: PathBuf) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, true)?;
            if relative.as_str().is_empty() {
                return Err(AgentError::InvalidCommand("invalid_path".to_owned()));
            }
            if self.is_protected_delete(relative.as_str())
                || self.directory_contains_protected_entries(&relative).await?
            {
                return Err(AgentError::InvalidCommand("protected_path".to_owned()));
            }
            let target = self
                .workspace
                .prepare_deletion(&relative, true)
                .await
                .map_err(files_error)?;
            self.workspace
                .remove(target.confirmed_by_user())
                .await
                .map_err(files_error)
        })
    }

    fn copy(&self, from: PathBuf, to: PathBuf) -> PortFuture<'_, Result<(), AgentError>> {
        Box::pin(async move {
            let source = self.resolve_path(&from, false)?;
            let target = self.resolve_path(&to, true)?;
            if target.as_str().is_empty() {
                return Err(AgentError::InvalidCommand("invalid_path".to_owned()));
            }
            let bytes = self
                .workspace
                .read(&source, &CancellationToken::new())
                .await
                .map_err(files_error)?
                .into_parts()
                .0;
            self.write_atomic(&target, &bytes).await
        })
    }

    fn list(
        &self,
        path: PathBuf,
    ) -> PortFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>> {
        Box::pin(async move {
            let relative = self.resolve_path(&path, false)?;
            let entries = self.workspace.list(&relative).await.map_err(files_error)?;
            let mut result = Vec::with_capacity(entries.len());
            for entry in entries {
                let name = entry
                    .path()
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                result.push(WorkspaceDirectoryEntry {
                    name,
                    is_directory: entry.entry_type() == EntryType::Directory,
                    is_file: entry.entry_type() == EntryType::File,
                });
            }
            Ok(result)
        })
    }
}

#[cfg(target_os = "macos")]
fn files_error(error: WorkspaceError) -> AgentError {
    match error {
        WorkspaceError::Cancelled => AgentError::Cancelled,
        WorkspaceError::NotFound => AgentError::InvalidCommand("not_found".to_owned()),
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            AgentError::SessionWriteConflict
        }
        WorkspaceError::InvalidPath
        | WorkspaceError::Symlink
        | WorkspaceError::PermissionDenied => AgentError::InvalidCommand("path_denied".to_owned()),
        _ => AgentError::ToolFailed,
    }
}

#[cfg(target_os = "macos")]
fn system_time_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use agent::ToolScope;
    use types::RunId;

    use super::*;
    use crate::{App, AppConfig, CreativeDefaults, NewSemanticProject, PlatformPorts};
    use logging::LogConfig;

    async fn create_file(handle: &AppHandle, epoch: &ProjectEpoch, path: &str, bytes: &[u8]) {
        handle
            .commit_project_edit(
                ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                    WorkspacePath::parse(path).expect("path"),
                    bytes.to_vec(),
                    None,
                )),
                CancellationToken::new(),
            )
            .await
            .expect("create file");
    }

    #[tokio::test]
    async fn agent_batch_writer_publishes_and_rejects_atomically() {
        let temp = tempfile::tempdir().expect("temp");
        let data = temp.path().join("data");
        let installation = temp.path().join("installation");
        std::fs::create_dir_all(&data).expect("data directory");
        std::fs::create_dir_all(&installation).expect("installation directory");
        let config = AppConfig::new(
            data,
            installation,
            LogConfig::new(temp.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(tokio::runtime::Handle::current());
        let mut app = App::start(config, PlatformPorts::default())
            .await
            .expect("app");
        let handle = app.handle();
        let directory = temp.path().join("batch-project");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(
                NewSemanticProject::new(directory.clone(), "Batch")
                    .with_creative_defaults(CreativeDefaults::default()),
            )
            .await
            .expect("create project");
        let epoch = handle.project_epoch().expect("epoch");
        let hero = b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>".to_vec();
        let other = b"<entity id=\"other\" kind=\"character\" name=\"Other\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>".to_vec();
        create_file(&handle, &epoch, "entities/hero.xml", &hero).await;
        create_file(&handle, &epoch, "entities/other.xml", &other).await;
        let revision = FileRevision::from_bytes(&hero);
        let updated = String::from_utf8(hero.clone())
            .expect("utf8")
            .replace("calm", "bold")
            .into_bytes();
        let turn = AgentTurnKey::new(RunId::new(), "batch-turn");
        let output = handle
            .apply_agent_file_batch(
                epoch.clone(),
                turn.clone(),
                vec![WorkspaceFileEdit::Replace {
                    path: "entities/hero.xml".to_owned(),
                    base: hero.clone(),
                    observed_revision: revision.as_str().to_owned(),
                    bytes: updated.clone(),
                }],
                CancellationToken::new(),
            )
            .await
            .expect("batch");
        assert!(!output.failed);
        let details = output.details.as_ref().expect("details");
        assert_eq!(details["status"], json!("committed"));
        assert_eq!(details["diagnosticsOmitted"], json!(0));
        assert_eq!(
            std::fs::read(directory.join("entities/hero.xml")).expect("read"),
            updated
        );

        let unchanged = handle
            .apply_agent_file_batch(
                epoch.clone(),
                turn.clone(),
                vec![WorkspaceFileEdit::Replace {
                    path: "entities/hero.xml".to_owned(),
                    base: updated.clone(),
                    observed_revision: FileRevision::from_bytes(&updated).as_str().to_owned(),
                    bytes: updated.clone(),
                }],
                CancellationToken::new(),
            )
            .await
            .expect("no-op batch");
        assert!(!unchanged.failed);
        assert_eq!(
            unchanged.details.as_ref().expect("details")["status"],
            json!("unchanged")
        );

        let template = b"---\nname: Neon rain lighting\nkind: fragment\n---\nNeon {light}.\n";
        let created = handle
            .apply_agent_file_batch(
                epoch.clone(),
                AgentTurnKey::new(RunId::new(), "nested-create"),
                vec![WorkspaceFileEdit::Create {
                    path: ".agents/templates/lighting/neon-rain.md".to_owned(),
                    bytes: template.to_vec(),
                }],
                CancellationToken::new(),
            )
            .await
            .expect("nested create");
        assert!(!created.failed);
        assert_eq!(
            std::fs::read(directory.join(".agents/templates/lighting/neon-rain.md"))
                .expect("nested template"),
            template.as_slice()
        );
        let templates = handle.list_templates().await.expect("templates");
        assert!(
            templates
                .iter()
                .any(|template| template.id() == "lighting/neon-rain")
        );

        let stale = handle
            .apply_agent_file_batch(
                epoch.clone(),
                turn.clone(),
                vec![WorkspaceFileEdit::Replace {
                    path: "entities/hero.xml".to_owned(),
                    base: hero.clone(),
                    observed_revision: revision.as_str().to_owned(),
                    bytes: String::from_utf8(hero.clone())
                        .expect("utf8")
                        .replace("calm", "angry")
                        .into_bytes(),
                }],
                CancellationToken::new(),
            )
            .await
            .expect("stale batch");
        assert!(stale.failed);
        let stale_details = stale.details.as_ref().expect("details");
        assert_eq!(stale_details["status"], json!("conflict"));
        assert_eq!(stale_details["path"], json!("entities/hero.xml"));
        assert_eq!(
            std::fs::read(directory.join("entities/hero.xml")).expect("read"),
            updated
        );

        let mixed = handle
            .apply_agent_file_batch(
                epoch.clone(),
                turn,
                vec![
                    WorkspaceFileEdit::Replace {
                        path: "entities/other.xml".to_owned(),
                        base: other.clone(),
                        observed_revision: FileRevision::from_bytes(&other).as_str().to_owned(),
                        bytes: String::from_utf8(other.clone())
                            .expect("utf8")
                            .replace("calm", "quiet")
                            .into_bytes(),
                    },
                    WorkspaceFileEdit::Replace {
                        path: "entities/hero.xml".to_owned(),
                        base: hero.clone(),
                        observed_revision: revision.as_str().to_owned(),
                        bytes: String::from_utf8(hero)
                            .expect("utf8")
                            .replace("calm", "wild")
                            .into_bytes(),
                    },
                ],
                CancellationToken::new(),
            )
            .await
            .expect("mixed batch");
        assert!(mixed.failed);
        assert_eq!(
            std::fs::read(directory.join("entities/other.xml")).expect("read"),
            other
        );
        assert_eq!(
            std::fs::read(directory.join("entities/hero.xml")).expect("read"),
            updated
        );
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn managed_patch_host_is_available_on_every_platform() {
        let temp = tempfile::tempdir().expect("temp");
        let data = temp.path().join("data");
        let installation = temp.path().join("installation");
        std::fs::create_dir_all(&data).expect("data directory");
        std::fs::create_dir_all(&installation).expect("installation directory");
        let config = AppConfig::new(
            data,
            installation,
            LogConfig::new(temp.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(tokio::runtime::Handle::current());
        let mut app = App::start(config, PlatformPorts::default())
            .await
            .expect("app");
        let handle = app.handle();
        let directory = temp.path().join("managed-project");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(
                NewSemanticProject::new(directory.clone(), "Managed")
                    .with_creative_defaults(CreativeDefaults::default()),
            )
            .await
            .expect("create project");
        let epoch = handle.project_epoch().expect("epoch");
        let hero = b"<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>calm</desc></variant></entity>".to_vec();
        create_file(&handle, &epoch, "entities/hero.xml", &hero).await;
        let host = build_execution_host(
            Arc::downgrade(&handle.0),
            Arc::new(RunRegistry::default()),
            Arc::new(ExecutionTemporaries::new()),
        )
        .expect("managed host");
        assert!(host.supports_managed_patch());
        let workspace_id = WorkspaceId::parse(&format!(
            "project-{}",
            handle.state().project().expect("project").id
        ))
        .expect("workspace id");
        let snapshots = host
            .read_managed(
                ExecutionRequest::new(workspace_id.clone(), RunId::new(), ToolScope::Main),
                vec!["entities/hero.xml".to_owned()],
                CancellationToken::new(),
            )
            .await
            .expect("read managed")
            .expect("managed snapshots");
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].bytes(), hero.as_slice());
        host.check_managed_paths(
            ExecutionRequest::new(workspace_id.clone(), RunId::new(), ToolScope::Main),
            vec!["entities/hero.xml".to_owned()],
            CancellationToken::new(),
        )
        .await
        .expect("allowed path");
        let checked = host
            .read_managed_checked(
                ExecutionRequest::new(workspace_id.clone(), RunId::new(), ToolScope::Main),
                vec!["entities/hero.xml".to_owned(), "notes/new.txt".to_owned()],
                vec!["entities/hero.xml".to_owned()],
                CancellationToken::new(),
            )
            .await
            .expect("checked read")
            .expect("managed snapshots");
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].bytes(), hero.as_slice());
        for path in [
            ".agent/session.jsonl",
            "sub/.agent/session.jsonl",
            "sub/.OPENFLOW/cache.json",
            "a/.Git/config",
            "legacy/notes.txt",
            "LEGACY/notes.txt",
            "results/cover.xml",
            "continuity/events.jsonl",
        ] {
            let error = host
                .check_managed_paths(
                    ExecutionRequest::new(workspace_id.clone(), RunId::new(), ToolScope::Main),
                    vec![path.to_owned()],
                    CancellationToken::new(),
                )
                .await
                .expect_err("protected path");
            assert!(matches!(error, AgentError::InvalidCommand(_)), "{path}");
            assert!(
                !error
                    .to_string()
                    .contains(directory.to_str().expect("project path")),
                "{path}: {error}"
            );
            let error = host
                .read_managed(
                    ExecutionRequest::new(workspace_id.clone(), RunId::new(), ToolScope::Main),
                    vec![path.to_owned()],
                    CancellationToken::new(),
                )
                .await
                .expect_err("protected read");
            assert!(matches!(error, AgentError::InvalidCommand(_)), "{path}");
            let error = host
                .read_managed_checked(
                    ExecutionRequest::new(workspace_id.clone(), RunId::new(), ToolScope::Main),
                    vec!["entities/hero.xml".to_owned(), path.to_owned()],
                    vec!["entities/hero.xml".to_owned()],
                    CancellationToken::new(),
                )
                .await
                .expect_err("protected destination before read");
            assert!(matches!(error, AgentError::InvalidCommand(_)), "{path}");
        }
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn collect_canvas_paths_preserves_mixed_case_and_protects_case_insensitively() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        std::fs::create_dir_all(root.join("canvases")).expect("canvases");
        let canvas_bytes = CanvasDocument::new("main".to_owned(), "Main".to_owned())
            .expect("canvas document")
            .to_bytes()
            .expect("canvas bytes");
        std::fs::write(root.join("canvases/MainScene.JSON"), &canvas_bytes).expect("canvas");
        let root = std::fs::canonicalize(&root).expect("canonical root");
        let workspace = Workspace::new(WorkspaceRoot::open(&root).await.expect("root"));
        let found = collect_canvas_paths(&workspace, &CancellationToken::new())
            .await
            .expect("collect");
        assert!(found.contains("canvases/MainScene.JSON"));
        assert!(is_protected_agent_path("canvases/MainScene.JSON", &found));
        assert!(is_protected_agent_path("canvases/mainscene.json", &found));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_cannot_read_saved_keys_or_personal_folders() {
        let paths = unreadable_paths(Path::new("/data"), Some(Path::new("/home/user")));
        let expected = [
            "/data/credentials.json",
            "/data/media-connections",
            "/data/settings.json",
            "/data/logs",
            "/home/user/.ssh",
            "/home/user/.aws",
            "/home/user/.gnupg",
            "/home/user/.netrc",
            "/home/user/.config",
            "/home/user/.npmrc",
            "/home/user/.pypirc",
            "/home/user/.docker",
            "/home/user/.kube",
            "/home/user/.git-credentials",
            "/home/user/.azure",
            "/home/user/.claude",
            "/home/user/.codex",
            "/home/user/.zsh_history",
            "/home/user/.bash_history",
            "/home/user/Library",
            "/home/user/Desktop",
            "/home/user/Documents",
            "/home/user/Downloads",
            "/home/user/Movies",
            "/home/user/Music",
            "/home/user/Pictures",
        ]
        .map(PathBuf::from);
        assert_eq!(paths, expected);
        assert_eq!(unreadable_paths(Path::new("/data"), None), expected[..4]);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn workspace_files_reject_private_directories() {
        let temp = tempfile::tempdir().expect("temp");
        let path = std::fs::canonicalize(temp.path()).expect("canonical root");
        for directory in [".git", ".agent", ".openflow"] {
            std::fs::create_dir(path.join(directory)).expect("private directory");
            std::fs::write(path.join(directory).join("image.png"), b"private").expect("file");
        }
        std::fs::write(path.join("image.png"), b"public").expect("file");
        let root = WorkspaceRoot::open(&path).await.expect("root");
        let files = AppWorkspaceFiles {
            root: root.clone(),
            case_insensitive_root: true,
            workspace: Workspace::new(root),
            protected_canvases: HashSet::new(),
        };
        for relative in [
            ".git/image.png",
            ".agent/image.png",
            ".openflow/image.png",
            "./.GIT/image.png",
            "vendor/library/.git/image.png",
            "vendor/.Agent/image.png",
            "vendor/.OPENFLOW",
        ] {
            for candidate in [PathBuf::from(relative), path.join(relative)] {
                let error = files.read(candidate.clone()).await.expect_err("private read");
                assert!(
                    matches!(&error, AgentError::InvalidCommand(detail) if detail == "protected_path"),
                    "{candidate:?}: {error}"
                );
                assert!(files.metadata(candidate.clone()).await.is_err());
                assert!(files.resolve_path(&candidate, true).is_err());
            }
        }
        assert_eq!(
            files.read(PathBuf::from("image.png")).await.expect("public read"),
            b"public"
        );
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn workspace_files_can_read_but_not_change_the_continuity_ledger() {
        let temp = tempfile::tempdir().expect("temp");
        let path = std::fs::canonicalize(temp.path()).expect("canonical root");
        let ledger = path.join(CONTINUITY_LEDGER_PATH);
        std::fs::create_dir(path.join("continuity")).expect("ledger directory");
        std::fs::write(&ledger, b"{}\n").expect("ledger");
        let root = WorkspaceRoot::open(&path).await.expect("root");
        let files = AppWorkspaceFiles {
            root: root.clone(),
            case_insensitive_root: true,
            workspace: Workspace::new(root),
            protected_canvases: HashSet::new(),
        };
        assert_eq!(files.read(ledger.clone()).await.expect("read"), b"{}\n");
        assert!(files.write(ledger.clone(), Vec::new()).await.is_err());
        assert!(files.remove_file(ledger.clone()).await.is_err());
        assert!(files.remove_directory(path.join("continuity")).await.is_err());
        assert_eq!(std::fs::read(&ledger).expect("unchanged"), b"{}\n");
    }
}
