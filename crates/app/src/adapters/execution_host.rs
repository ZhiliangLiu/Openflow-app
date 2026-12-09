use std::collections::{HashMap, HashSet};
#[cfg(target_os = "macos")]
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

use agent::{AgentError, ExecutionHost};
#[cfg(target_os = "macos")]
use agent::{
    ExecutionEnvironment, ExecutionRequest, WorkspaceDirectoryEntry, WorkspaceFileMetadata,
    WorkspaceFiles, WorkspaceId,
};
use canvas::CanvasDocument;
use types::{CancellationToken, RunId};
use workspace::{EntryType, PrivateTemporaryDirectory, Workspace, WorkspaceError, WorkspacePath};
#[cfg(target_os = "macos")]
use workspace::{PrivateTemporaryRoot, WorkspaceRoot, WriteMode, WriteOptions};

#[cfg(target_os = "macos")]
use crate::PortFuture;
use crate::adapters::run_admission::RunRegistry;
use crate::{AppHandle, CanvasId, Shared, StateMutex};

const MAX_CANVAS_SCAN_BYTES: u64 = 20 * 1024 * 1024;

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

#[cfg(target_os = "macos")]
pub(crate) fn build_execution_host(
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
    temporaries: Arc<ExecutionTemporaries>,
) -> Option<Arc<dyn ExecutionHost>> {
    Some(Arc::new(MacExecutionHost::new(handle, runs, temporaries)))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn build_execution_host(
    _handle: Weak<Shared>,
    _runs: Arc<RunRegistry>,
    _temporaries: Arc<ExecutionTemporaries>,
) -> Option<Arc<dyn ExecutionHost>> {
    None
}

pub(crate) async fn refresh_open_canvases_after_command(handle: &AppHandle, project_id: u64) {
    let canvas_ids: Vec<CanvasId> = {
        let state = handle.state();
        match &state.project {
            Some(project) if project.id == project_id => project.canvases.keys().copied().collect(),
            _ => return,
        }
    };
    for canvas_id in canvas_ids {
        handle.refresh_external_change(canvas_id).await;
    }
}

#[cfg(target_os = "macos")]
struct MacExecutionHost {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
    temporaries: Arc<ExecutionTemporaries>,
}

#[cfg(target_os = "macos")]
impl MacExecutionHost {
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
    ) -> Result<
        (
            AppHandle,
            WorkspaceRoot,
            bool,
            Workspace,
            Vec<WorkspacePath>,
        ),
        AgentError,
    > {
        let handle = self
            .handle
            .upgrade()
            .map(AppHandle)
            .ok_or(AgentError::SandboxUnavailable)?;
        let (root, case_insensitive_root, workspace, open_canvases) = {
            let state = handle.state();
            let project = state
                .project
                .as_ref()
                .ok_or(AgentError::SandboxUnavailable)?;
            let expected = format!("project-{}", project.id);
            if workspace_id.as_str() != expected {
                return Err(AgentError::SandboxUnavailable);
            }
            let open_canvases = project
                .canvases
                .values()
                .map(|slot| slot.path.clone())
                .collect();
            (
                project.root.clone(),
                project.case_insensitive_root,
                project.workspace.clone(),
                open_canvases,
            )
        };
        Ok((
            handle,
            root,
            case_insensitive_root,
            workspace,
            open_canvases,
        ))
    }
}

#[cfg(target_os = "macos")]
impl ExecutionHost for MacExecutionHost {
    fn environment<'a>(
        &'a self,
        request: ExecutionRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<ExecutionEnvironment, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            self.runs
                .record_execution(request.run_id.clone(), request.scope);
            let (handle, root, _, workspace, open_canvases) =
                self.resolve_project(&request.workspace)?;
            let mut protected_relative = collect_canvas_paths(&workspace, &cancel).await?;
            for path in &open_canvases {
                protected_relative.insert(path.as_str().to_ascii_lowercase());
            }
            let mut protected_paths = vec![root.path().join(".agent")];
            for relative in protected_relative {
                protected_paths.push(root.path().join(relative));
            }
            for path in open_canvases {
                protected_paths.push(root.path().join(path.as_str()));
            }
            protected_paths.sort();
            protected_paths.dedup();
            let data_root = WorkspaceRoot::open(&handle.0.data_directory)
                .await
                .map_err(|_| AgentError::SandboxUnavailable)?;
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
            ))
        })
    }

    fn files<'a>(
        &'a self,
        workspace_id: WorkspaceId,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let (_, root, case_insensitive_root, workspace, open_canvases) =
                self.resolve_project(&workspace_id)?;
            let mut protected_canvases = collect_canvas_paths(&workspace, &cancel).await?;
            for path in open_canvases {
                protected_canvases.insert(path.as_str().to_ascii_lowercase());
            }
            Ok(Arc::new(AppWorkspaceFiles {
                root,
                case_insensitive_root,
                workspace,
                protected_canvases,
            }) as Arc<dyn WorkspaceFiles>)
        })
    }
}

pub(crate) async fn collect_canvas_paths(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<HashSet<String>, AgentError> {
    let mut found = HashSet::new();
    let mut queue = vec![WorkspacePath::parse("").map_err(|_| AgentError::SandboxUnavailable)?];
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
                    found.insert(relative.to_ascii_lowercase());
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
        segment.eq_ignore_ascii_case(".agent") || segment.eq_ignore_ascii_case("assets")
    })
}

pub(crate) fn is_protected_write_path(
    relative: &str,
    protected_canvases: &HashSet<String>,
) -> bool {
    let lower = relative.to_ascii_lowercase();
    if lower == ".agent" || lower.starts_with(".agent/") {
        return true;
    }
    protected_canvases.contains(&lower)
}

#[cfg(target_os = "macos")]
fn is_protected_delete_target(relative: &str, protected_canvases: &HashSet<String>) -> bool {
    if relative.is_empty() {
        return true;
    }
    if is_protected_write_path(relative, protected_canvases) {
        return true;
    }
    let lower = relative.to_ascii_lowercase();
    let prefix = format!("{lower}/");
    if ".agent".starts_with(&prefix) {
        return true;
    }
    protected_canvases
        .iter()
        .any(|canvas| canvas == &lower || canvas.starts_with(&prefix))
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
        if for_write && is_protected_write_path(workspace_path.as_str(), &self.protected_canvases) {
            return Err(AgentError::InvalidCommand("protected_path".to_owned()));
        }
        Ok(workspace_path)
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
        let cancel = CancellationToken::new();
        let mut queue = vec![root.clone()];
        while let Some(directory) = queue.pop() {
            let entries = match self.workspace.list(&directory).await {
                Ok(entries) => entries,
                Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
                Err(error) => return Err(files_error(error)),
            };
            for entry in entries {
                let relative = entry.path().as_str();
                if is_protected_delete_target(relative, &self.protected_canvases)
                    || relative
                        .split('/')
                        .any(|segment| segment.eq_ignore_ascii_case(".agent"))
                {
                    return Ok(true);
                }
                match entry.entry_type() {
                    EntryType::Directory => queue.push(entry.path().clone()),
                    EntryType::File
                        if relative.to_ascii_lowercase().ends_with(".json")
                            && !is_skipped_scan_segment(relative)
                            && is_canvas_file(&self.workspace, entry.path(), &cancel).await? =>
                    {
                        return Ok(true);
                    }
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
            if is_protected_delete_target(relative.as_str(), &self.protected_canvases) {
                return Err(AgentError::InvalidCommand("protected_path".to_owned()));
            }
            if relative.as_str().to_ascii_lowercase().ends_with(".json")
                && !is_skipped_scan_segment(relative.as_str())
                && is_canvas_file(&self.workspace, &relative, &CancellationToken::new()).await?
            {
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
            if is_protected_delete_target(relative.as_str(), &self.protected_canvases)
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
