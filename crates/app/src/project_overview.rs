use std::path::Path;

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
        crate::project_checks::check_project_location(&self.0, &root)?;
        let workspace = Workspace::new(root.clone());
        let format =
            crate::semantic::check_project_format(&workspace, &CancellationToken::new()).await;
        if let Err(error) = format {
            if error.code().as_str() != "project_model.legacy_project"
                && error.code().as_str() != "project_model.unsupported_project"
            {
                return Err(error);
            }
            let canvas_count =
                crate::project_checks::scan_legacy_project(&workspace, &CancellationToken::new())
                    .await?
                    .map(|scan| scan.canvas_count)
                    .unwrap_or_default();
            let last_opened_ms = self.last_opened_ms(directory);
            return Ok(ProjectOverview {
                cover: None,
                canvas_count,
                last_opened_ms,
                truncated: false,
            });
        }
        let (manifest, _) = crate::semantic::read_manifest(&workspace).await?;
        let cover = match manifest.cover() {
            Some(cover) => {
                let path = WorkspacePath::parse(cover)?;
                match workspace.stat(&path).await {
                    Ok(Some(info)) if info.entry_type() == EntryType::File => {
                        Some(root.path().join(path.as_str()))
                    }
                    Ok(_) | Err(_) => None,
                }
            }
            None => None,
        };
        let (canvas_count, truncated) = semantic_canvas_count(&workspace).await;
        let last_opened_ms = self.last_opened_ms(directory);
        Ok(ProjectOverview {
            cover,
            canvas_count,
            last_opened_ms,
            truncated,
        })
    }

    fn last_opened_ms(&self, directory: &Path) -> Option<u64> {
        self.0.registry.as_ref().and_then(|registry| {
            registry.recent().ok().and_then(|entries| {
                entries
                    .into_iter()
                    .find(|entry| entry.directory() == directory)
                    .map(|entry| entry.last_opened_at())
            })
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
        let name = name.trim();
        if name.is_empty() {
            return Err(WorkspaceError::InvalidName.into());
        }
        let root = WorkspaceRoot::open(directory).await?;
        crate::project_checks::check_project_location(&self.0, &root)?;
        let workspace = Workspace::new(root.clone());
        let format =
            crate::semantic::check_project_format(&workspace, &CancellationToken::new()).await;
        if let Err(error) = format {
            if error.code().as_str() != "project_model.legacy_project"
                && error.code().as_str() != "project_model.unsupported_project"
            {
                return Err(error);
            }
            return self.rename_registry_only(directory, name).await;
        }
        let active = {
            let state = self.state();
            state
                .project
                .as_ref()
                .is_some_and(|project| project.root.same_directory(&root))
        };
        let manifest = if active {
            self.rename_active_project_manifest(name).await?
        } else {
            self.rename_registered_project_manifest(&root, &workspace, name)
                .await?
        };
        let registry = self
            .0
            .registry
            .as_ref()
            .ok_or_else(|| app_error("app.settings_unavailable"))?;
        let entry = match registry.rename(directory, manifest.name()).await {
            Ok(entry) => entry,
            Err(WorkspaceError::Conflict) => {
                let Some(settings) = &self.0.settings else {
                    return Err(app_error("app.settings_unavailable"));
                };
                settings.reload().await?;
                registry.rename(directory, manifest.name()).await?
            }
            Err(error) => return Err(error.into()),
        };
        let summary = ProjectSummary::new(
            entry.directory().to_path_buf(),
            manifest.name().to_owned(),
            Some(manifest.id().as_str().to_owned()),
        );
        if active {
            let mut state = self.state();
            if let Some(project) = &mut state.project {
                project.summary = summary.clone();
            }
            state.emit(AppEvent::ProjectChanged(Some(summary.clone())));
            state.emit(AppEvent::ProjectsChanged);
        } else {
            self.state().emit(AppEvent::ProjectsChanged);
        }
        logging::info!("project renamed");
        Ok(summary)
    }

    async fn rename_active_project_manifest(
        &self,
        name: &str,
    ) -> Result<ProjectManifest, AppError> {
        let epoch = self.project_epoch()?;
        let manifest_path = WorkspacePath::parse(crate::semantic::MANIFEST_PATH_TEXT)?;
        let semantic = self.semantic_project()?;
        let expected = semantic
            .source_revision(&manifest_path)
            .ok_or_else(|| app_error("project_model.invalid_manifest"))?;
        let edits = vec![ManifestEdit::new(
            ManifestField::Name,
            ManifestValue::Text(name.to_owned()),
        )];
        let transaction =
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::manifest(expected, edits));
        self.commit_project_edit(transaction, CancellationToken::new())
            .await?;
        let (manifest, _) = crate::semantic::read_manifest(&self.semantic_workspace()?.0).await?;
        Ok(manifest)
    }

    async fn rename_registered_project_manifest(
        &self,
        root: &WorkspaceRoot,
        workspace: &Workspace,
        name: &str,
    ) -> Result<ProjectManifest, AppError> {
        let lease = root.try_lock_editing(&self.0.lock_directory).await?;
        let (_, revision) = crate::semantic::read_manifest(workspace).await?;
        let manifest_path = WorkspacePath::parse(crate::semantic::MANIFEST_PATH_TEXT)?;
        let content = workspace
            .read_checked(&manifest_path, &revision, &CancellationToken::new())
            .await?;
        let entry = content.entry_key().clone();
        let (bytes, _) = content.into_parts();
        let text =
            std::str::from_utf8(&bytes).map_err(|_| app_error("project_model.invalid_manifest"))?;
        let edits = vec![ManifestEdit::new(
            ManifestField::Name,
            ManifestValue::Text(name.to_owned()),
        )];
        let updated = project_model::update_manifest(text, revision.as_str(), &edits)
            .map_err(|_| app_error("project_model.invalid_manifest"))?;
        workspace
            .write_checked(
                &manifest_path,
                updated.source().as_bytes(),
                workspace::WriteMode::Overwrite {
                    expected: Some(revision),
                },
                &entry,
            )
            .await?;
        drop(lease);
        let (manifest, _) = crate::semantic::read_manifest(workspace).await?;
        Ok(manifest)
    }

    async fn rename_registry_only(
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
        let summary = ProjectSummary::new(
            entry.directory().to_path_buf(),
            entry.name().to_owned(),
            entry.project_id().map(str::to_owned),
        );
        let active = {
            let state = self.state();
            state
                .project
                .as_ref()
                .is_some_and(|project| project.root.path() == directory)
        };
        let mut state = self.state();
        if active {
            if let Some(project) = &mut state.project {
                project.summary = summary.clone();
            }
            state.emit(AppEvent::ProjectChanged(Some(summary.clone())));
        }
        state.emit(AppEvent::ProjectsChanged);
        logging::info!("project renamed");
        Ok(summary)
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
        let project_id = current.as_ref().map(|(id, _, _, _)| *id);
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
        let current_workspace = current.map(|(_, _, workspace, canvases)| (workspace, canvases));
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

async fn semantic_canvas_count(workspace: &Workspace) -> (usize, bool) {
    let root = match WorkspacePath::parse("canvases") {
        Ok(path) => path,
        Err(_) => return (0, false),
    };
    let mut queue = vec![root];
    let mut inspected = 0usize;
    let mut count = 0usize;
    let mut truncated = false;
    while let Some(directory) = queue.pop() {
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
            if entry.entry_type() == EntryType::Directory {
                queue.push(entry.path().clone());
                continue;
            }
            if !entry
                .path()
                .as_str()
                .to_ascii_lowercase()
                .ends_with(".json")
            {
                continue;
            }
            let Ok(snapshot) = workspace
                .read_limited(entry.path(), 2 * 1024 * 1024, &CancellationToken::new())
                .await
            else {
                continue;
            };
            let (bytes, _) = snapshot.into_parts();
            if canvas::CanvasDocumentV2::parse(&bytes).is_ok() {
                count += 1;
            }
        }
        if truncated {
            break;
        }
    }
    (count, truncated)
}
