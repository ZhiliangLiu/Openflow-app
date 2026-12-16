use std::time::{Duration, SystemTime};

use project_model::SymbolScope;
use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath};

use crate::project_transaction::{ProjectPatch, ProjectTransaction};
use crate::{AppError, AppHandle, app_error};

pub(crate) const SCRATCH_DIRECTORY: &str = ".openflow/scratch";
pub(crate) const SCRATCH_SESSION_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(crate) fn session_directory(session: &str) -> Result<WorkspacePath, AppError> {
    WorkspacePath::parse(&format!("{SCRATCH_DIRECTORY}/{session}")).map_err(AppError::from)
}

pub(crate) async fn remove_workspace_entry(
    workspace: &Workspace,
    path: &WorkspacePath,
    recursive: bool,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let target = match workspace.prepare_deletion(path, recursive).await {
        Ok(target) => target,
        Err(WorkspaceError::NotFound) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if cancel.is_cancelled() {
        return Ok(());
    }
    match workspace.remove(target.confirmed_by_user()).await {
        Ok(()) | Err(WorkspaceError::NotFound) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn directory_files(
    workspace: &Workspace,
    root: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Vec<WorkspacePath>, AppError> {
    let mut files = Vec::new();
    let mut directories = vec![root.clone()];
    while let Some(directory) = directories.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            match entry.entry_type() {
                EntryType::Directory => directories.push(entry.path().clone()),
                EntryType::File => files.push(entry.path().clone()),
                _ => {}
            }
        }
    }
    files.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    Ok(files)
}

pub(crate) async fn sweep_scratch_sessions(
    workspace: &Workspace,
    now: SystemTime,
    max_age: Duration,
    cancel: &CancellationToken,
) {
    let Ok(root) = WorkspacePath::parse(SCRATCH_DIRECTORY) else {
        return;
    };
    let entries = match workspace.list(&root).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return,
        Err(error) => {
            logging::warn!(
                error.code = %AppError::from(error).code(),
                "app.scratch_sweep_list_failed"
            );
            return;
        }
    };
    for entry in entries {
        if cancel.is_cancelled() {
            return;
        }
        let modified = match workspace.stat(entry.path()).await {
            Ok(Some(info)) => info.modified(),
            Ok(None) => continue,
            Err(error) => {
                logging::warn!(
                    error.code = %AppError::from(error).code(),
                    "app.scratch_sweep_stat_failed"
                );
                continue;
            }
        };
        if now.duration_since(modified).unwrap_or_default() < max_age {
            continue;
        }
        let recursive = entry.entry_type() == EntryType::Directory;
        if let Err(error) = remove_workspace_entry(workspace, entry.path(), recursive, cancel).await
        {
            logging::warn!(
                error.code = %error.code(),
                "app.scratch_sweep_remove_failed"
            );
        }
    }
}

pub(crate) async fn clear_all_scratch_sessions(workspace: &Workspace) {
    sweep_scratch_sessions(
        workspace,
        SystemTime::now(),
        Duration::ZERO,
        &CancellationToken::new(),
    )
    .await;
}

pub(crate) async fn remove_empty_session_directories(
    workspace: &Workspace,
    session: &str,
    cancel: &CancellationToken,
) {
    let Ok(directory) = session_directory(session) else {
        return;
    };
    match directory_files(workspace, &directory, cancel).await {
        Ok(files) if files.is_empty() => {
            if let Err(error) = remove_workspace_entry(workspace, &directory, true, cancel).await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.scratch_session_directory_cleanup_failed"
                );
            }
        }
        Ok(_) => {}
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                "app.scratch_session_directory_scan_failed"
            );
        }
    }
}

impl AppHandle {
    pub async fn delete_scratch_session(
        &self,
        session: impl Into<String>,
        cancel: CancellationToken,
    ) -> Result<(), AppError> {
        let session = session.into();
        SymbolScope::scratch(session.clone()).map_err(|_| app_error("app.invalid_path"))?;
        let handle = self.clone();
        self.on_runtime(async move {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let (_project_id, workspace, semantic) = handle.transaction_target(None)?;
            let directory = session_directory(&session)?;
            let lane = semantic.lane.lock().await;
            let files = match directory_files(&workspace, &directory, &cancel).await {
                Ok(files) => files,
                Err(error) => return Err(error),
            };
            let mut patches = Vec::new();
            for file in files {
                let content = match workspace.read(&file, &cancel).await {
                    Ok(content) => content,
                    Err(WorkspaceError::NotFound) => continue,
                    Err(error) => return Err(error.into()),
                };
                let (_, revision) = content.into_parts();
                patches.push(ProjectPatch::delete(file, revision));
            }
            if !patches.is_empty() {
                let transaction = ProjectTransaction::new(semantic.epoch().clone())
                    .with_patches(patches)
                    .without_undo();
                handle.commit_locked(transaction, cancel.clone()).await?;
            }
            drop(lane);
            remove_workspace_entry(&workspace, &directory, true, &cancel).await?;
            Ok(())
        })
        .await
    }
}
