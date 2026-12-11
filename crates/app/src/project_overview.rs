use std::path::{Path, PathBuf};
use std::time::SystemTime;

use types::CancellationToken;
use workspace::{EntryType, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot};

use crate::tasks::TaskDescriptor;
use crate::*;

pub fn project_export_file_name(name: &str) -> String {
    let mut cleaned = String::new();
    for character in name.chars() {
        if is_invalid_file_name_character(character) {
            cleaned.push('_');
        } else {
            cleaned.push(character);
        }
    }
    let mut truncated: String = cleaned.chars().take(120).collect();
    while truncated.ends_with('.') || truncated.ends_with(' ') {
        truncated.pop();
    }
    if truncated.is_empty() || is_windows_reserved_name(&truncated) {
        truncated = "Openflow".to_owned();
    }
    truncated.push_str(".zip");
    truncated
}

fn is_invalid_file_name_character(character: char) -> bool {
    matches!(
        character,
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
    ) || ('\u{0000}'..='\u{001f}').contains(&character)
        || ('\u{007f}'..='\u{009f}').contains(&character)
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ');
    ["con", "prn", "aux", "nul"]
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
        || numbered_reserved(stem, "com")
        || numbered_reserved(stem, "lpt")
}

fn numbered_reserved(stem: &str, prefix: &str) -> bool {
    stem.is_ascii()
        && stem.len() == 4
        && stem[..3].eq_ignore_ascii_case(prefix)
        && stem.as_bytes()[3].is_ascii_digit()
        && stem.as_bytes()[3] != b'0'
}

impl AppHandle {
    pub async fn project_overview(&self, directory: &Path) -> Result<ProjectOverview, AppError> {
        let handle = self.clone();
        let directory = directory.to_path_buf();
        self.on_runtime(async move { handle.project_overview_in_runtime(&directory).await })
            .await
    }

    async fn project_overview_in_runtime(
        &self,
        directory: &Path,
    ) -> Result<ProjectOverview, AppError> {
        let root = match WorkspaceRoot::open(directory).await {
            Ok(root) => root,
            Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
            Err(error) => return Err(error.into()),
        };
        let workspace = Workspace::new(root.clone());
        let mut truncated = false;
        let (cover, cover_truncated) = scan_cover(&workspace, root.path()).await;
        truncated |= cover_truncated;
        let (canvas_count, canvas_truncated) = scan_canvases(&workspace).await;
        truncated |= canvas_truncated;
        let last_opened_ms = self.0.registry.as_ref().and_then(|registry| {
            registry.recent().ok().and_then(|entries| {
                entries
                    .into_iter()
                    .find(|entry| entry.directory() == directory)
                    .map(|entry| entry.last_opened_at())
            })
        });
        Ok(ProjectOverview {
            cover,
            canvas_count,
            last_opened_ms,
            truncated,
        })
    }

    pub async fn rename_project(
        &self,
        directory: &Path,
        name: &str,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        let directory = directory.to_path_buf();
        let name = name.to_owned();
        self.on_runtime(async move { handle.rename_project_in_runtime(&directory, &name).await })
            .await
    }

    async fn rename_project_in_runtime(
        &self,
        directory: &Path,
        name: &str,
    ) -> Result<ProjectSummary, AppError> {
        let registry = self
            .0
            .registry
            .as_ref()
            .ok_or_else(|| app_error("app.settings_unavailable"))?;
        let entry = match registry.rename(directory, name).await {
            Ok(entry) => entry,
            Err(WorkspaceError::Conflict) => {
                let Some(settings) = &self.0.settings else {
                    return Err(app_error("app.settings_unavailable"));
                };
                settings.reload().await?;
                registry.rename(directory, name).await?
            }
            Err(error) => return Err(error.into()),
        };
        let current_root = {
            let state = self.state();
            state.project.as_ref().map(|project| project.root.clone())
        };
        if let Some(root) = current_root {
            let same = match WorkspaceRoot::open(directory).await {
                Ok(candidate) => root.same_directory(&candidate),
                Err(_) => false,
            };
            if same {
                let mut state = self.state();
                let summary = if let Some(project) = &mut state.project {
                    project.summary = ProjectSummary::new(
                        entry.directory().to_path_buf(),
                        entry.name().to_owned(),
                        entry.project_id().map(str::to_owned),
                    );
                    Some(project.summary.clone())
                } else {
                    None
                };
                if let Some(summary) = summary {
                    state.emit(AppEvent::ProjectChanged(Some(summary)));
                }
            }
        }
        self.state().emit(AppEvent::ProjectsChanged);
        logging::info!("project renamed");
        Ok(ProjectSummary::new(
            entry.directory().to_path_buf(),
            entry.name().to_owned(),
            entry.project_id().map(str::to_owned),
        ))
    }

    pub fn export_registered_project(
        &self,
        directory: &Path,
        target: SaveTarget,
    ) -> Result<TaskHandle<ProjectExport>, AppError> {
        self.state().available()?;
        crate::adapters::project_export::validate_target(&target)?;
        let current = {
            let state = self.state();
            state.project.as_ref().map(|project| {
                (
                    project.id,
                    project.root.path().to_path_buf(),
                    project.workspace.clone(),
                    project.canvases.keys().copied().collect::<Vec<_>>(),
                )
            })
        };
        let registered = self.0.registry.as_ref().is_some_and(|registry| {
            registry
                .recent()
                .map(|entries| entries.iter().any(|entry| entry.directory() == directory))
                .unwrap_or(false)
        });
        let is_current = current
            .as_ref()
            .is_some_and(|(_, path, _, _)| path == directory);
        if !registered && !is_current {
            return Err(app_error("app.not_found"));
        }
        let current_match = if is_current { current } else { None };
        let project_id = current_match.as_ref().map(|(id, _, _, _)| *id);
        let registration = self.register_task_with(
            TaskId::new(),
            project_id,
            TaskState::Queued,
            TaskDescriptor::new(TaskType::ProjectExport),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        let directory = directory.to_path_buf();
        let current_workspace =
            current_match.map(|(_, _, workspace, canvases)| (workspace, canvases));
        self.0.runtime.spawn(async move {
            let outcome = async {
                if cancel.is_cancelled()
                    || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
                {
                    return Err(app_error("app.cancelled"));
                }
                let workspace = match current_workspace {
                    Some((workspace, canvases)) => {
                        for canvas in canvases {
                            app.save_canvas(&canvas, None).await?;
                        }
                        workspace
                    }
                    None => {
                        let root = WorkspaceRoot::open(&directory).await?;
                        Workspace::new(root)
                    }
                };
                crate::adapters::project_export::export(&workspace, &target, cancel.clone()).await
            }
            .await;
            let terminal = match &outcome {
                Ok(export) => {
                    logging::info!(
                        task_id = %task_id,
                        entries = export.summary().entries(),
                        archive_bytes = export.summary().archive_bytes(),
                        "registered project export finished"
                    );
                    TaskState::Succeeded
                }
                Err(error)
                    if error.code().as_str() == "app.cancelled"
                        || error.code().as_str() == "workspace.cancelled" =>
                {
                    TaskState::Cancelled
                }
                Err(error) => {
                    logging::warn!(
                        task_id = %task_id,
                        error.code = %error.code(),
                        "registered project export failed"
                    );
                    TaskState::Failed(error.clone())
                }
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            let outcome = outcome.map_err(|error| {
                if error.code().as_str() == "workspace.cancelled" {
                    app_error("app.cancelled")
                } else {
                    error
                }
            });
            drop(result_tx.send(outcome));
        });
        Ok(handle)
    }

    pub async fn create_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            let workspace = {
                let state = handle.state();
                state.available()?;
                state.project()?.workspace.clone()
            };
            let bytes = CanvasDocument::new().to_bytes()?;
            workspace
                .write(&path, &bytes, workspace::WriteMode::CreateNew)
                .await?;
            logging::info!("canvas created");
            handle.open_canvas(&path).await
        })
        .await
    }

    pub async fn arrange_canvas(
        &self,
        canvas: &CanvasId,
        scope: ArrangeScope,
        measured: Vec<(NodeId, Size)>,
        available: Option<Size>,
    ) -> Result<CanvasChange, AppError> {
        let handle = self.clone();
        let canvas = *canvas;
        self.on_runtime(async move {
            handle
                .arrange_canvas_in_runtime(&canvas, scope, measured, available)
                .await
        })
        .await
    }

    async fn arrange_canvas_in_runtime(
        &self,
        canvas: &CanvasId,
        scope: ArrangeScope,
        measured: Vec<(NodeId, Size)>,
        available: Option<Size>,
    ) -> Result<CanvasChange, AppError> {
        let slot = self.canvas_slot(canvas)?;
        let view = slot.shared_view();
        let edit_revision = view.edit_revision();
        let input = view
            .document()
            .arrangement_input(scope, &measured, available)
            .map_err(AppError::from)?;
        let arrangement = tokio::task::spawn_blocking(move || input.compute())
            .await
            .map_err(join_error)?
            .map_err(AppError::from)?;
        logging::info!("canvas arrangement computed");
        self.apply_canvas(
            canvas,
            CanvasCommand::Arrange {
                expected_revision: edit_revision,
                arrangement,
            },
        )
        .await
    }
}

async fn scan_cover(workspace: &Workspace, root_path: &Path) -> (Option<PathBuf>, bool) {
    let root = match WorkspacePath::parse("assets") {
        Ok(path) => path,
        Err(_) => return (None, false),
    };
    let mut queue = vec![(root, 0usize)];
    let mut inspected = 0usize;
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let mut truncated = false;
    while let Some((directory, depth)) = queue.pop() {
        if inspected >= 2000 {
            truncated = true;
            break;
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries {
            inspected += 1;
            if inspected > 2000 {
                truncated = true;
                break;
            }
            let path = entry.path().clone();
            if entry.entry_type() == EntryType::Directory {
                if depth < 3 {
                    queue.push((path, depth + 1));
                } else {
                    truncated = true;
                }
                continue;
            }
            if !is_cover_image(&path) {
                continue;
            }
            let Ok(Some(info)) = workspace.stat(&path).await else {
                continue;
            };
            let modified = info.modified();
            let absolute = root_path.join(path.as_str());
            if best.as_ref().is_none_or(|(current, _)| modified > *current) {
                best = Some((modified, absolute));
            }
        }
        if truncated {
            break;
        }
    }
    (best.map(|(_, path)| path), truncated)
}

async fn scan_canvases(workspace: &Workspace) -> (usize, bool) {
    let root = match WorkspacePath::parse("") {
        Ok(path) => path,
        Err(_) => return (0, false),
    };
    let mut queue = vec![(root, 0usize)];
    let mut inspected = 0usize;
    let mut count = 0usize;
    let mut truncated = false;
    while let Some((directory, depth)) = queue.pop() {
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries {
            inspected += 1;
            if inspected > 2000 {
                truncated = true;
                break;
            }
            let path = entry.path().clone();
            let leaf = path.as_str().rsplit('/').next().unwrap_or_default();
            if leaf.eq_ignore_ascii_case("assets") || leaf.eq_ignore_ascii_case(".agent") {
                continue;
            }
            if entry.entry_type() == EntryType::Directory {
                if depth < 3 {
                    queue.push((path, depth + 1));
                } else {
                    truncated = true;
                }
                continue;
            }
            if !path.as_str().to_ascii_lowercase().ends_with(".json") {
                continue;
            }
            let Ok(snapshot) = workspace
                .read_limited(&path, 2 * 1024 * 1024, &CancellationToken::new())
                .await
            else {
                continue;
            };
            let (bytes, _) = snapshot.into_parts();
            if matches!(
                canvas::is_canvas_header(&bytes, true),
                canvas::CanvasHeader::Candidate
            ) {
                count += 1;
            }
        }
        if truncated {
            break;
        }
    }
    (count, truncated)
}

fn is_cover_image(path: &WorkspacePath) -> bool {
    let Some((_, extension)) = path.as_str().rsplit_once('.') else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif" | "bmp"
    )
}
