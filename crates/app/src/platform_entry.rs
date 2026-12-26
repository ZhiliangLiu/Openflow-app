use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Cursor;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use connectors::{FetchOptions, SearchOptions, WebClient};
use futures::StreamExt;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use media::contracts::{
    ClipMaterializationRequest, ClipMaterializer, FactRequirements, FrameExtractionRequest,
    FrameLocation, FrameSelector, MAX_FRAME_EDGE, MediaFactRequest as MediaProbeRequest,
    MediaFacts as ProbedMediaFacts, MediaTimeRange,
};
use media::playback::PixelSize;
use project_model::{
    AudioMode, CompileMode, CompilePlan, CompileResult, Diagnostic, DiagnosticCode, GenerationKind,
    InputRole, MarkerTime, MediaFactCategory, MediaFactEntry, MediaFactError,
    MediaFacts as SemanticMediaFacts, MediaType as SemanticMediaType, ModelSchema, ModelTask,
    NodeKey, ParameterRule, ParameterValueType, PromptPart, SelectorValue,
    SemanticSnapshot as CoreSemanticSnapshot, Severity, SlotSource, SlotTransform, SymbolId,
    Target, TimeMilliseconds, TypedParams, compile_prompt_for_preview, compile_with_mode,
    resolve,
};
use providers::{
    CreativeField, CreativeValues, EffectivePromptPolicy, ExclusiveRolePair, InputRoleSpec,
    MediaInput, MediaSelection, ModelParameterSchema,
    ParameterValueType as ProviderParameterValueType, PriceReference, PriceRequest, PromptPolicy,
    PromptSlotSyntax, ProviderDescriptor, ReferenceExpansion, ReferenceRole, SchemaDiagnostic,
    SchemaDiagnosticCode, SlotNumbering,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use types::CancellationToken;
use workspace::{
    EntryType, FileRevision, Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode,
};

use crate::adapters::{
    attachment_store, chat_image, dialogs, file_manager, project_clone, project_export, url_opener,
};
use crate::prompt_help::storyboard_spoken_lines;
use crate::prompt_policy::{
    PromptOrigin, PromptPolicyFacts, PromptPolicyInput, check_prompt_policy, known_duration,
    maximum_prompt_characters, plan_has_references,
};
use crate::prompt_translation::PromptTranslation;
use crate::semantic_run::{
    PreparedSemanticGeneration, PreparedSemanticRequest, RenderInputs, SemanticMediaRange,
    SemanticMediaSource, SemanticProviderIdentity, SemanticProviderRequest, SemanticReadToken,
    SemanticRunScope,
};
use crate::tasks::TaskDescriptor;
use crate::*;

const MAX_FACT_CONCURRENCY: usize = 4;
const MAX_FACT_ROUNDS: usize = 6;
const MAX_FACT_PATHS: usize = 512;
const MEDIA_FACT_DECODER_VERSION: u32 = 1;
const MEDIA_FACT_KEY_CHARACTERS: usize = 16;
const MEDIA_FACT_EVICT_EVERY: u64 = 16;
static STORED_MEDIA_TYPES: [(&str, SemanticMediaType); 4] = [
    ("image", SemanticMediaType::Image),
    ("video", SemanticMediaType::Video),
    ("audio", SemanticMediaType::Audio),
    ("other", SemanticMediaType::Other),
];
pub(crate) const LANGUAGE_MODEL_FRAME_EDGE: u32 = 1024;
const MAX_MATERIALIZED_MEDIA_BYTES: u64 = 512 * 1024 * 1024;
const MAX_CROP_DECODED_BYTES: u64 = 512 * 1024 * 1024;
const REFERENCE_CROP_TOLERANCE: f64 = 1e-6;

static MEDIA_FACT_WRITES: AtomicU64 = AtomicU64::new(0);
static SLOW_LIST_WARN: AtomicU64 = AtomicU64::new(crate::perf::WARN_NEVER);

struct ListTiming {
    requested_at: Instant,
    started_at: Instant,
    state_lock: Duration,
    read: Duration,
}

impl ListTiming {
    fn new(requested_at: Instant, started_at: Instant) -> Self {
        Self {
            requested_at,
            started_at,
            state_lock: Duration::ZERO,
            read: Duration::ZERO,
        }
    }

    fn finish(&self, entries: u64) {
        let total = self.requested_at.elapsed();
        let total_ms = crate::perf::millis(total);
        logging::debug!(
            target: "workspace::perf",
            queue_us = crate::perf::micros(self.started_at.saturating_duration_since(self.requested_at)),
            state_lock_us = crate::perf::micros(self.state_lock),
            read_us = crate::perf::micros(self.read),
            total_ms,
            entries,
            "workspace.perf_list"
        );
        if total_ms > crate::perf::SLOW_THRESHOLD_MS
            && crate::perf::allow_slow_operation(&SLOW_LIST_WARN)
        {
            logging::warn!(
                target: "workspace::perf",
                operation = 0_u64,
                duration_ms = total_ms,
                threshold_ms = crate::perf::SLOW_THRESHOLD_MS,
                entries,
                "workspace.perf_slow_operation"
            );
        }
    }
}

fn port_unavailable() -> AppError {
    app_error("app.port_unavailable")
}

impl AppHandle {
    pub(crate) fn current_project(&self) -> Result<(Workspace, WorkspaceRoot), AppError> {
        let state = self.state();
        let project = state.project()?;
        Ok((project.workspace.clone(), project.root.clone()))
    }

    fn project_workspace_for_epoch(
        &self,
        epoch: Option<&ProjectEpoch>,
    ) -> Result<Workspace, AppError> {
        let state = self.state();
        state.available()?;
        let project = state.project()?;
        if epoch.is_some_and(|epoch| project.semantic.epoch() != epoch) {
            return Err(app_error("project_model.stale_plan"));
        }
        Ok(project.workspace.clone())
    }

    fn project_matches_epoch(&self, epoch: &ProjectEpoch) -> bool {
        self.state()
            .project()
            .is_ok_and(|project| project.semantic.epoch() == epoch)
    }

    pub fn clone_project(
        &self,
        request: CloneProjectRequest,
    ) -> Result<TaskHandle<ProjectSummary>, AppError> {
        self.state().available()?;
        project_clone::validate_request(&request)?;
        let dialogs = self
            .0
            .ports
            .dialogs()
            .cloned()
            .ok_or_else(port_unavailable)?;
        let client = WebClient::new(SearchOptions::default(), FetchOptions::default())
            .map_err(AppError::from)?;
        let descriptor = TaskDescriptor::new(TaskType::ProjectClone)
            .named(request.name().unwrap_or_default().to_owned());
        let registration =
            self.register_task_with(TaskId::new(), None, TaskState::Queued, descriptor, None);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let opener = self.clone();
        logging::info!(task_id = %task_id, "app.project_clone_started");
        self.0.runtime.spawn(async move {
            let outcome = async {
                if cancel.is_cancelled()
                    || !opener.update_task_state(&task_id, execution_id, TaskState::Running, None)
                {
                    return Err(app_error("app.cancelled"));
                }
                let parent = tokio::select! {
                    _ = cancel.cancelled() => return Err(app_error("app.cancelled")),
                    selected = dialogs.select_directory() => match selected {
                        Some(directory) => directory,
                        None => return Err(app_error("app.cancelled")),
                    },
                };
                let parent = WorkspaceRoot::open(&parent).await?;
                crate::project_checks::check_project_location(&opener.0, &parent)?;
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                let summary =
                    project_clone::clone(&client, parent, &request, cancel.clone()).await?;
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                opener
                    .open_semantic_project(ProjectLocation::new(summary.directory().to_path_buf()))
                    .await
            }
            .await;
            let terminal = match &outcome {
                Ok(_) => {
                    logging::info!(
                        task_id = %task_id,
                        state = "success",
                        "app.project_clone_finished"
                    );
                    TaskState::Succeeded
                }
                Err(error) if error.code().as_str() == "app.cancelled" => {
                    logging::info!(
                        task_id = %task_id,
                        state = "cancelled",
                        "app.project_clone_cancelled"
                    );
                    TaskState::Cancelled
                }
                Err(error) => {
                    logging::warn!(
                        task_id = %task_id,
                        state = "failed",
                        "error.code" = %error.code(),
                        "app.project_clone_failed"
                    );
                    TaskState::Failed(error.clone())
                }
            };
            opener.finish_task_execution(&task_id, execution_id, terminal);
            drop(result_tx.send(outcome));
        });
        Ok(task_handle)
    }

    pub async fn select_file(&self) -> Result<Option<PathBuf>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle
                .0
                .ports
                .dialogs()
                .cloned()
                .ok_or_else(port_unavailable)?;
            Ok(port.select_file().await)
        })
        .await
    }

    pub async fn select_files(&self) -> Result<Option<Vec<PathBuf>>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle
                .0
                .ports
                .dialogs()
                .cloned()
                .ok_or_else(port_unavailable)?;
            Ok(port.select_files().await)
        })
        .await
    }

    pub async fn select_save_file(
        &self,
        file_name: String,
    ) -> Result<Option<SaveTarget>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle.0.ports.dialogs().cloned();
            dialogs::select_save_file(port.as_ref(), file_name).await
        })
        .await
    }

    pub fn export_project(
        &self,
        target: SaveTarget,
    ) -> Result<TaskHandle<ProjectExport>, AppError> {
        self.state().available()?;
        project_export::validate_target(&target)?;
        let (project_id, workspace) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.workspace.clone())
        };
        let registration = self.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            TaskDescriptor::new(TaskType::ProjectExport),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let task_handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let handle = self.clone();
        logging::info!(task_id = %task_id, "app.project_export_started");
        self.0.runtime.spawn(async move {
            let outcome = if cancel.is_cancelled()
                || !handle.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                Err(app_error("app.cancelled"))
            } else {
                project_export::export(&workspace, &target, cancel).await
            };
            let terminal = match &outcome {
                Ok(export) => {
                    logging::info!(
                        task_id = %task_id,
                        state = "success",
                        entries = export.summary().entries(),
                        archive_bytes = export.summary().archive_bytes(),
                        "app.project_export_finished"
                    );
                    TaskState::Succeeded
                }
                Err(error)
                    if error.code().as_str() == "app.cancelled"
                        || error.code().as_str() == "workspace.cancelled" =>
                {
                    logging::info!(
                        task_id = %task_id,
                        state = "cancelled",
                        "app.project_export_cancelled"
                    );
                    TaskState::Cancelled
                }
                Err(error) => {
                    logging::warn!(
                        task_id = %task_id,
                        state = "failed",
                        "error.code" = %error.code(),
                        "app.project_export_failed"
                    );
                    TaskState::Failed(error.clone())
                }
            };
            handle.finish_task_execution(&task_id, execution_id, terminal);
            drop(result_tx.send(outcome));
        });
        Ok(task_handle)
    }

    pub async fn list_project_entries(
        &self,
        path: &WorkspacePath,
    ) -> Result<Vec<ProjectEntry>, AppError> {
        self.list_project_entries_with_epoch(None, path).await
    }

    pub async fn list_project_entries_for_epoch(
        &self,
        epoch: ProjectEpoch,
        path: &WorkspacePath,
    ) -> Result<Vec<ProjectEntry>, AppError> {
        self.list_project_entries_with_epoch(Some(epoch), path)
            .await
    }

    async fn list_project_entries_with_epoch(
        &self,
        epoch: Option<ProjectEpoch>,
        path: &WorkspacePath,
    ) -> Result<Vec<ProjectEntry>, AppError> {
        let requested_at = Instant::now();
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            let mut timing = ListTiming::new(requested_at, Instant::now());
            let result = handle
                .list_project_entries_inner(epoch.as_ref(), path, &mut timing)
                .await;
            timing.finish(result.as_ref().map_or(0, |entries| entries.len() as u64));
            result
        })
        .await
    }

    async fn list_project_entries_inner(
        &self,
        epoch: Option<&ProjectEpoch>,
        path: WorkspacePath,
        timing: &mut ListTiming,
    ) -> Result<Vec<ProjectEntry>, AppError> {
        let lock_started = Instant::now();
        let workspace = self.project_workspace_for_epoch(epoch);
        timing.state_lock += lock_started.elapsed();
        let workspace = workspace?;
        let read_started = Instant::now();
        let entries = workspace.list(&path).await?;
        timing.read = read_started.elapsed();
        Ok(entries
            .into_iter()
            .map(|entry| ProjectEntry { entry })
            .collect())
    }

    pub async fn read_project_file(&self, path: &WorkspacePath) -> Result<Vec<u8>, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let content = workspace.read(&path, &CancellationToken::new()).await?;
            Ok(content.into_parts().0)
        })
        .await
    }

    pub async fn create_project_file(&self, path: &WorkspacePath) -> Result<(), AppError> {
        self.create_project_file_with_epoch(None, path).await
    }

    pub async fn create_project_file_for_epoch(
        &self,
        epoch: ProjectEpoch,
        path: &WorkspacePath,
    ) -> Result<(), AppError> {
        self.create_project_file_with_epoch(Some(epoch), path).await
    }

    async fn create_project_file_with_epoch(
        &self,
        epoch: Option<ProjectEpoch>,
        path: &WorkspacePath,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            let workspace = handle.project_workspace_for_epoch(epoch.as_ref())?;
            workspace.write(&path, b"", WriteMode::CreateNew).await?;
            if epoch
                .as_ref()
                .is_none_or(|epoch| handle.project_matches_epoch(epoch))
                && let Ok(semantic) = handle.semantic_project()
            {
                semantic.forget_file_revision(&path);
            }
            Ok(())
        })
        .await
    }

    pub async fn write_project_file(
        &self,
        path: &WorkspacePath,
        text: &str,
        expected: Option<FileRevision>,
    ) -> Result<FileRevision, AppError> {
        let handle = self.clone();
        let path = path.clone();
        let text = text.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let mode = match expected {
                Some(revision) => WriteMode::Overwrite {
                    expected: Some(revision),
                },
                None => {
                    if let Some(parent) = path.parent()
                        && !parent.as_str().is_empty()
                    {
                        let exists = match workspace.stat(&parent).await {
                            Ok(Some(_)) => true,
                            Ok(None) | Err(workspace::WorkspaceError::NotFound) => false,
                            Err(error) => return Err(error.into()),
                        };
                        if !exists {
                            create_directory_retrying_busy(&workspace, &parent).await?;
                        }
                    }
                    WriteMode::CreateNew
                }
            };
            let written_len = text.len() as u64;
            let revision = workspace.write(&path, text.as_bytes(), mode).await?;
            if let Ok(semantic) = handle.semantic_project() {
                match workspace.stat(&path).await {
                    Ok(Some(info))
                        if info.entry_type() == EntryType::File && info.size() == written_len =>
                    {
                        semantic.remember_file_revision(&path, &info, revision.clone());
                    }
                    Ok(Some(_)) | Ok(None) | Err(_) => {
                        semantic.forget_file_revision(&path);
                    }
                }
            }
            Ok(revision)
        })
        .await
    }

    pub async fn import_attachment(&self, source: PathBuf) -> Result<Attachment, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, _) = handle.current_project()?;
            let metadata = tokio::fs::metadata(&source).await.map_err(|error| {
                AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                    .source(error)
                    .build()
            })?;
            if !metadata.is_file() || metadata.len() == 0 {
                return Err(AppError::new(ErrorCode::from_static(
                    "agent.attachment_invalid",
                )));
            }
            if metadata.len() > 100 * 1024 * 1024 {
                return Err(AppError::new(ErrorCode::from_static(
                    "agent.attachment_invalid",
                )));
            }
            let name = source
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("attachment")
                .to_owned();
            let bytes = tokio::fs::read(&source).await.map_err(|error| {
                AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                    .source(error)
                    .build()
            })?;
            if bytes.is_empty() || bytes.len() > 100 * 1024 * 1024 {
                return Err(AppError::new(ErrorCode::from_static(
                    "agent.attachment_invalid",
                )));
            }
            let extension = sanitized_extension(&source);
            let hash = attachment_store::sha256_hex(&bytes);
            let root = attachment_store::attachment_root();
            let root_path = WorkspacePath::parse(root)?;
            workspace.create_directory(&root_path).await?;
            let target = WorkspacePath::parse(&format!("{root}/{hash}.{extension}"))?;
            attachment_store::store_content_addressed(&workspace, &target, &bytes)
                .await
                .map_err(AppError::from)?;
            Ok(Attachment {
                name,
                path: target.as_str().to_owned(),
                mime_type: mime_type(&target).to_owned(),
            })
        })
        .await
    }

    pub async fn rename_project_entry(
        &self,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), AppError> {
        self.rename_project_entry_with_epoch(None, from, to).await
    }

    pub async fn rename_project_entry_for_epoch(
        &self,
        epoch: ProjectEpoch,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), AppError> {
        self.rename_project_entry_with_epoch(Some(epoch), from, to)
            .await
    }

    async fn rename_project_entry_with_epoch(
        &self,
        epoch: Option<ProjectEpoch>,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let from = from.clone();
        let to = to.clone();
        self.on_runtime(async move {
            let workspace = handle.project_workspace_for_epoch(epoch.as_ref())?;
            workspace.rename(&from, &to).await?;
            if epoch
                .as_ref()
                .is_none_or(|epoch| handle.project_matches_epoch(epoch))
            {
                handle.coordinate_entry_change(&from, Some(&to)).await;
            }
            Ok(())
        })
        .await
    }

    pub async fn copy_project_entry(
        &self,
        source: &WorkspacePath,
        target: &WorkspacePath,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let source = source.clone();
        let target = target.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            workspace.copy(&source, &target).await?;
            if let Ok(semantic) = handle.semantic_project() {
                semantic.forget_file_revisions_below(&target);
            }
            Ok(())
        })
        .await
    }

    pub async fn create_project_directory(&self, path: &WorkspacePath) -> Result<(), AppError> {
        self.create_project_directory_with_epoch(None, path).await
    }

    pub async fn create_project_directory_for_epoch(
        &self,
        epoch: ProjectEpoch,
        path: &WorkspacePath,
    ) -> Result<(), AppError> {
        self.create_project_directory_with_epoch(Some(epoch), path)
            .await
    }

    async fn create_project_directory_with_epoch(
        &self,
        epoch: Option<ProjectEpoch>,
        path: &WorkspacePath,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            let workspace = handle.project_workspace_for_epoch(epoch.as_ref())?;
            workspace.create_directory(&path).await?;
            Ok(())
        })
        .await
    }

    pub async fn project_file_source(
        &self,
        path: &WorkspacePath,
    ) -> Result<ProjectFileSource, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, root) = handle.current_project()?;
            let semantic = handle.semantic_project()?;
            let info = match workspace.stat(&path).await {
                Ok(Some(info)) => info,
                Ok(None) => return Err(app_error("app.not_found")),
                Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
                Err(error) => return Err(error.into()),
            };
            if info.entry_type() != EntryType::File {
                return Err(WorkspaceError::UnsupportedEntry.into());
            }
            let revision = semantic.cached_file_revision(&path, &info);
            Ok(ProjectFileSource {
                absolute_path: absolute_path(root.path(), &path),
                info,
                mime_type: mime_type(&path).to_owned(),
                revision,
                path,
            })
        })
        .await
    }

    pub async fn project_file_revision(
        &self,
        path: &WorkspacePath,
    ) -> Result<Option<FileRevision>, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, semantic) = handle.semantic_workspace()?;
            let before = match workspace.stat(&path).await {
                Ok(Some(info)) => {
                    if info.entry_type() != EntryType::File {
                        return Ok(None);
                    }
                    info
                }
                Ok(None) => return Ok(None),
                Err(WorkspaceError::NotFound) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            if let Some(revision) = semantic.cached_file_revision(&path, &before) {
                return Ok(Some(revision));
            }
            let cancel = CancellationToken::new();
            let revision = match workspace.revision_file(&path, &cancel).await {
                Ok(revision) => revision,
                Err(WorkspaceError::NotFound) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            match workspace.stat(&path).await {
                Ok(Some(after)) => {
                    if after.entry_type() == EntryType::File
                        && after.size() == before.size()
                        && after.modified() == before.modified()
                        && after.identity() == before.identity()
                    {
                        semantic.remember_file_revision(&path, &after, revision.clone());
                    }
                }
                Ok(None) => {}
                Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
            Ok(Some(revision))
        })
        .await
    }

    pub async fn inspect_media_file(
        &self,
        path: &WorkspacePath,
        known_revision: Option<FileRevision>,
        cancel: CancellationToken,
    ) -> Result<Option<MediaFileInfo>, AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let (workspace, root) = handle.current_project()?;
            let info = match workspace.stat(&path).await {
                Ok(Some(info)) if info.entry_type() == EntryType::File => info,
                Ok(_) | Err(WorkspaceError::NotFound) => {
                    return Ok(Some(
                        MediaFileInfo::new().with_error(MediaFactError::Missing),
                    ));
                }
                Err(error) => return Err(error.into()),
            };
            let semantic = handle.semantic_project().ok();
            let revision = match semantic
                .as_ref()
                .and_then(|semantic| semantic.cached_file_revision(&path, &info))
            {
                Some(revision) => revision,
                None => {
                    let revision = match workspace.revision_file(&path, &cancel).await {
                        Ok(revision) => revision,
                        Err(WorkspaceError::NotFound) => {
                            return Ok(Some(
                                MediaFileInfo::new().with_error(MediaFactError::Missing),
                            ));
                        }
                        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
                        Err(error) => return Err(error.into()),
                    };
                    if let Some(semantic) = semantic.as_ref() {
                        match workspace.stat(&path).await {
                            Ok(Some(after))
                                if after.entry_type() == EntryType::File
                                    && after.size() == info.size()
                                    && after.modified() == info.modified()
                                    && after.identity() == info.identity() =>
                            {
                                semantic.remember_file_revision(&path, &after, revision.clone());
                            }
                            Ok(_) | Err(WorkspaceError::NotFound) => {}
                            Err(error) => return Err(error.into()),
                        }
                    }
                    revision
                }
            };
            if known_revision.as_ref() == Some(&revision) {
                return Ok(None);
            }
            let modified = info
                .modified()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
                .unwrap_or_default();
            let mut result = MediaFileInfo::new()
                .with_revision(revision.clone())
                .with_size_bytes(info.size())
                .with_modified_milliseconds(modified);
            let Some(backend) = handle.0.ports.semantic_media_facts().cloned() else {
                return Ok(Some(result));
            };
            let request =
                MediaProbeRequest::new(absolute_path(root.path(), &path), revision.to_string());
            let probe = {
                let cancel = cancel.clone();
                tokio::task::spawn_blocking(move || backend.probe_facts(&request, &cancel))
                    .await
                    .map_err(join_error)?
            };
            match probe {
                Ok(facts) => {
                    if let Some(dimensions) = facts.dimensions() {
                        result = result.with_dimensions(dimensions.0, dimensions.1);
                    }
                    if let Some(duration) = facts.presentation_duration() {
                        result = result.with_duration_milliseconds(
                            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
                        );
                    }
                    if let Some(mime_type) = facts.mime_type() {
                        result = result.with_mime_type(mime_type);
                    }
                    Ok(Some(result))
                }
                Err(media::playback::PlaybackError::Cancelled) => Err(app_error("app.cancelled")),
                Err(error) => Ok(Some(result.with_error(fact_error(&error)))),
            }
        })
        .await
    }

    pub async fn reveal_project_entry(&self, path: &WorkspacePath) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (workspace, root) = handle.current_project()?;
            match workspace.stat(&path).await {
                Ok(Some(_)) => {}
                Ok(None) | Err(WorkspaceError::NotFound) => {
                    return Err(app_error("app.not_found"));
                }
                Err(error) => return Err(error.into()),
            }
            let port = handle.0.ports.file_manager().cloned();
            file_manager::reveal(port.as_ref(), absolute_path(root.path(), &path)).await
        })
        .await
    }

    pub async fn reveal_storage_path(&self, path: PathBuf) -> Result<(), AppError> {
        if path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(app_error("app.invalid_path"));
        }
        let paths = self.storage_paths();
        if !path.starts_with(paths.data()) && !path.starts_with(paths.logs()) {
            return Err(app_error("app.invalid_path"));
        }
        let handle = self.clone();
        self.on_runtime(async move {
            let canonical = tokio::fs::canonicalize(&path).await.map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    app_error("app.not_found")
                } else {
                    app_error("app.invalid_path")
                }
            })?;
            let allowed_data = tokio::fs::canonicalize(paths.data())
                .await
                .is_ok_and(|root| canonical.starts_with(&root));
            let allowed_logs = tokio::fs::canonicalize(paths.logs())
                .await
                .is_ok_and(|root| canonical.starts_with(&root));
            if !allowed_data && !allowed_logs {
                return Err(app_error("app.invalid_path"));
            }
            let port = handle.0.ports.file_manager().cloned();
            file_manager::reveal(port.as_ref(), canonical).await
        })
        .await
    }

    pub async fn reveal_registered_project(&self, directory: &Path) -> Result<(), AppError> {
        let directory = directory
            .canonicalize()
            .unwrap_or_else(|_| directory.to_path_buf());
        let registered = self
            .list_projects()
            .await?
            .iter()
            .any(|project| project.directory() == directory);
        if !registered {
            return Err(app_error("app.project_not_registered"));
        }
        self.reveal_path(directory).await
    }

    async fn reveal_path(&self, path: PathBuf) -> Result<(), AppError> {
        let port = self.0.ports.file_manager().cloned();
        self.on_runtime(async move { file_manager::reveal(port.as_ref(), path).await })
            .await
    }

    pub async fn import_chat_image(&self, url: &str) -> Result<ImportedImage, AppError> {
        let handle = self.clone();
        let url = url.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            let client = WebClient::new(SearchOptions::default(), FetchOptions::default())
                .map_err(AppError::from)?;
            let image = chat_image::import(&workspace, &client, &url).await?;
            logging::info!(
                state = "success",
                bytes = image.size(),
                "app.chat_image_imported"
            );
            Ok(image)
        })
        .await
    }

    pub async fn save_project_file_as(
        &self,
        path: &WorkspacePath,
        target: SaveTarget,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let workspace = handle.current_project()?.0;
            project_export::save_as(&workspace, &path, &target, CancellationToken::new()).await
        })
        .await
    }

    pub async fn open_url(&self, url: &str) -> Result<(), AppError> {
        let handle = self.clone();
        let url = url.to_owned();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle.0.ports.url_opener().cloned();
            url_opener::open(port.as_ref(), &url).await
        })
        .await
    }

    pub async fn delete_project_entry(
        &self,
        path: &WorkspacePath,
        recursive: bool,
    ) -> Result<(), AppError> {
        self.delete_project_entry_with_epoch(None, path, recursive)
            .await
    }

    pub async fn delete_project_entry_for_epoch(
        &self,
        epoch: ProjectEpoch,
        path: &WorkspacePath,
        recursive: bool,
    ) -> Result<(), AppError> {
        self.delete_project_entry_with_epoch(Some(epoch), path, recursive)
            .await
    }

    async fn delete_project_entry_with_epoch(
        &self,
        epoch: Option<ProjectEpoch>,
        path: &WorkspacePath,
        recursive: bool,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (project_id, workspace, case_insensitive, file_ops) = {
                let state = handle.state();
                let project = state.project()?;
                if epoch
                    .as_ref()
                    .is_some_and(|epoch| project.semantic.epoch() != epoch)
                {
                    return Err(app_error("project_model.stale_plan"));
                }
                (
                    project.id,
                    project.workspace.clone(),
                    project.case_insensitive_root,
                    Arc::clone(&project.file_ops),
                )
            };
            let _guard = file_ops.lock().await;
            {
                let state = handle.state();
                state.available()?;
                let project = state.project()?;
                if project.id != project_id
                    || epoch
                        .as_ref()
                        .is_some_and(|epoch| project.semantic.epoch() != epoch)
                {
                    return Err(app_error("app.no_project"));
                }
            }
            let target = workspace.prepare_deletion(&path, recursive).await?;
            ensure_not_last_canvas(&workspace, &path, recursive, case_insensitive).await?;
            workspace.remove(target.confirmed_by_user()).await?;
            if epoch
                .as_ref()
                .is_none_or(|epoch| handle.project_matches_epoch(epoch))
            {
                handle.coordinate_entry_change(&path, None).await;
                let deleted_canvas = path.clone();
                if let Err(error) = handle
                    .update_local_project_state(move |local_state| {
                        if local_state.last_canvas() == Some(deleted_canvas.as_str()) {
                            local_state.set_last_canvas(None);
                        }
                        Ok(())
                    })
                    .await
                {
                    logging::warn!(
                        error.code = %error.code(),
                        "app.local_state_update_after_entry_deletion_failed"
                    );
                }
            }
            Ok(())
        })
        .await
    }
}

const BUSY_RETRY_LIMIT: usize = 12;
const BUSY_RETRY_DELAY: Duration = Duration::from_millis(20);

async fn create_directory_retrying_busy(
    workspace: &Workspace,
    path: &WorkspacePath,
) -> Result<(), WorkspaceError> {
    let mut attempts = 0;
    loop {
        match workspace.create_directory(path).await {
            Err(WorkspaceError::Busy) if attempts < BUSY_RETRY_LIMIT => {
                attempts += 1;
                tokio::time::sleep(BUSY_RETRY_DELAY).await;
            }
            result => return result,
        }
    }
}

const MAX_CANVAS_BYTES: u64 = 20 * 1024 * 1024;

async fn ensure_not_last_canvas(
    workspace: &Workspace,
    target: &WorkspacePath,
    recursive: bool,
    case_insensitive: bool,
) -> Result<(), AppError> {
    let cancel = CancellationToken::new();
    let mut pending = vec![WorkspacePath::parse("canvases").map_err(AppError::from)?];
    let mut removes_canvas = false;
    let mut remaining_canvas = false;
    while let Some(directory) = pending.pop() {
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry_path = entry.path();
            if entry.entry_type() == EntryType::Directory {
                pending.push(entry_path.clone());
                continue;
            }
            if !entry_path.as_str().to_ascii_lowercase().ends_with(".json") {
                continue;
            }
            let info = match workspace.stat(entry_path).await {
                Ok(Some(info)) => info,
                Ok(None) | Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            if info.entry_type() != EntryType::File || info.size() > MAX_CANVAS_BYTES {
                continue;
            }
            let content = match workspace
                .read_limited(entry_path, MAX_CANVAS_BYTES, &cancel)
                .await
            {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => continue,
                Err(error) => return Err(error.into()),
            };
            let (bytes, _) = content.into_parts();
            if crate::project_checks::is_legacy_canvas_bytes(&bytes) {
                continue;
            }
            let parsed =
                tokio::task::spawn_blocking(move || canvas::CanvasDocument::parse(&bytes))
                    .await
                    .map_err(join_error)?;
            if parsed.is_err() {
                continue;
            }
            if deletion_affects(entry_path, target, recursive, case_insensitive) {
                removes_canvas = true;
            } else {
                remaining_canvas = true;
            }
            if removes_canvas && remaining_canvas {
                return Ok(());
            }
        }
    }
    if removes_canvas && !remaining_canvas {
        return Err(app_error("app.last_canvas"));
    }
    Ok(())
}

fn deletion_affects(
    candidate: &WorkspacePath,
    target: &WorkspacePath,
    recursive: bool,
    case_insensitive: bool,
) -> bool {
    let (candidate, target) = if case_insensitive {
        (
            candidate.as_str().to_lowercase(),
            target.as_str().to_lowercase(),
        )
    } else {
        (candidate.as_str().to_owned(), target.as_str().to_owned())
    };
    if candidate == target {
        return true;
    }
    recursive
        && candidate
            .strip_prefix(&target)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn absolute_path(root: &Path, path: &WorkspacePath) -> PathBuf {
    path.as_str()
        .split('/')
        .filter(|segment| !segment.is_empty())
        .fold(root.to_path_buf(), |joined, segment| joined.join(segment))
}

fn sanitized_extension(source: &Path) -> String {
    source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 16
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "bin".to_owned())
}

fn mime_type(path: &WorkspacePath) -> &'static str {
    let Some(leaf) = path.as_str().rsplit('/').next() else {
        return "application/octet-stream";
    };
    let Some((_, extension)) = leaf.rsplit_once('.') else {
        return "application/octet-stream";
    };
    match extension.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "weba" => "audio/webm",
        "json" => "application/json",
        "txt" | "md" => "text/plain",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "ts" => "text/plain",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticModelParameterType {
    Integer,
    Number,
    Boolean,
    Text,
    Enumeration,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SemanticModelParameter {
    key: String,
    label: Option<String>,
    value_type: SemanticModelParameterType,
    required: bool,
    default: Option<String>,
    allowed_values: Vec<String>,
    minimum: Option<f64>,
    maximum: Option<f64>,
    maximum_characters: Option<usize>,
}

impl SemanticModelParameter {
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn value_type(&self) -> SemanticModelParameterType {
        self.value_type
    }

    pub fn required(&self) -> bool {
        self.required
    }

    pub fn default_value(&self) -> Option<&str> {
        self.default.as_deref()
    }

    pub fn allowed_values(&self) -> &[String] {
        &self.allowed_values
    }

    pub fn minimum(&self) -> Option<f64> {
        self.minimum
    }

    pub fn maximum(&self) -> Option<f64> {
        self.maximum
    }

    pub fn maximum_characters(&self) -> Option<usize> {
        self.maximum_characters
    }

    fn from_spec(spec: &providers::ParameterSpec) -> Self {
        let (value_type, allowed_values, minimum, maximum, maximum_characters) =
            match &spec.value_type {
                providers::ParameterValueType::Integer { minimum, maximum } => (
                    SemanticModelParameterType::Integer,
                    Vec::new(),
                    minimum.map(|value| value as f64),
                    maximum.map(|value| value as f64),
                    None,
                ),
                providers::ParameterValueType::Number { minimum, maximum } => (
                    SemanticModelParameterType::Number,
                    Vec::new(),
                    *minimum,
                    *maximum,
                    None,
                ),
                providers::ParameterValueType::Boolean => (
                    SemanticModelParameterType::Boolean,
                    Vec::new(),
                    None,
                    None,
                    None,
                ),
                providers::ParameterValueType::Text { maximum_characters } => (
                    SemanticModelParameterType::Text,
                    Vec::new(),
                    None,
                    None,
                    *maximum_characters,
                ),
                providers::ParameterValueType::Enumeration { values } => (
                    SemanticModelParameterType::Enumeration,
                    values.iter().filter_map(scalar_text).collect(),
                    None,
                    None,
                    None,
                ),
                _ => (
                    SemanticModelParameterType::Text,
                    Vec::new(),
                    None,
                    None,
                    None,
                ),
            };
        Self {
            key: spec.key.clone(),
            label: spec
                .label()
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .map(str::to_owned),
            value_type,
            required: spec.required,
            default: spec.default.as_ref().and_then(scalar_text),
            allowed_values,
            minimum,
            maximum,
            maximum_characters,
        }
    }
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SemanticModelSchema {
    provider: String,
    model: String,
    family: String,
    media_type: String,
    supports_vision: bool,
    requires_prompt: bool,
    supports_negative_prompt: bool,
    allow_unknown_parameters: bool,
    parameters: Vec<SemanticModelParameter>,
    input_roles: Vec<InputRoleSpec>,
    exclusive_role_groups: Vec<ExclusiveRolePair>,
    prompt_slot_syntax: PromptSlotSyntax,
    prompt_policy: Option<EffectivePromptPolicy>,
}

impl SemanticModelSchema {
    pub(crate) fn from_provider(schema: &ModelParameterSchema) -> Self {
        Self {
            provider: schema.provider_id.clone(),
            model: schema.model.clone(),
            family: schema.family.clone(),
            media_type: schema.media_type.as_str().to_owned(),
            supports_vision: schema.supports_vision,
            requires_prompt: schema.requires_prompt,
            supports_negative_prompt: schema.supports_negative_prompt,
            allow_unknown_parameters: schema.allow_unknown_parameters,
            parameters: schema
                .parameters
                .iter()
                .map(SemanticModelParameter::from_spec)
                .collect(),
            input_roles: schema.input_roles.clone(),
            exclusive_role_groups: schema.effective_exclusive_role_groups(),
            prompt_slot_syntax: schema.effective_prompt_slot_syntax(),
            prompt_policy: schema.effective_prompt_policy(),
        }
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    pub fn supports_vision(&self) -> bool {
        self.supports_vision
    }

    pub fn requires_prompt(&self) -> bool {
        self.requires_prompt
    }

    pub fn supports_negative_prompt(&self) -> bool {
        self.supports_negative_prompt
    }

    pub fn allow_unknown_parameters(&self) -> bool {
        self.allow_unknown_parameters
    }

    pub fn parameters(&self) -> &[SemanticModelParameter] {
        &self.parameters
    }

    pub fn input_roles(&self) -> &[InputRoleSpec] {
        &self.input_roles
    }

    pub fn exclusive_role_groups(&self) -> &[ExclusiveRolePair] {
        &self.exclusive_role_groups
    }

    pub fn prompt_slot_syntax(&self) -> &PromptSlotSyntax {
        &self.prompt_slot_syntax
    }

    pub fn prompt_policy(&self) -> Option<EffectivePromptPolicy> {
        self.prompt_policy
    }

    pub fn prompt_policy_fingerprint(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"openflow.prompt-policy.v1");
        match self.prompt_policy {
            Some(effective) => {
                hasher.update(&[1, u8::from(effective.declared)]);
                update_prompt_policy_hash(&mut hasher, effective.policy);
            }
            None => {
                hasher.update(&[0]);
            }
        }
        hasher.finalize().to_hex().to_string()
    }
}

struct SemanticNodeSchema {
    schema: ModelSchema,
    provider_schema: Option<ModelParameterSchema>,
    identity: SemanticProviderIdentity,
    explicit_parameters: BTreeSet<String>,
    revision: String,
    definition: Range<usize>,
}

struct SchemaIssue {
    code: DiagnosticCode,
    field: Option<String>,
    expected: String,
}

struct CollectedFact {
    path: String,
    entry: MediaFactEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct MediaFactSource {
    decoder_version: u32,
    path: String,
    size: u64,
    modified: SystemTime,
    frame_schedule: bool,
}

impl MediaFactSource {
    fn new(path: &str, info: &workspace::FileInfo, frame_schedule: bool) -> Self {
        Self {
            decoder_version: MEDIA_FACT_DECODER_VERSION,
            path: path.to_owned(),
            size: info.size(),
            modified: info.modified(),
            frame_schedule,
        }
    }

    fn cache_key(&self) -> Option<String> {
        let encoded = serde_json::to_vec(self).ok()?;
        let digest = blake3::hash(&encoded).to_hex();
        let prefix = digest.as_str().get(..MEDIA_FACT_KEY_CHARACTERS)?;
        Some(format!("m{MEDIA_FACT_DECODER_VERSION}{prefix}"))
    }
}

#[derive(Serialize, Deserialize)]
struct StoredMediaFact {
    source: MediaFactSource,
    source_digest: String,
    media_type: String,
    size: Option<u64>,
    dimensions: Option<(u32, u32)>,
    duration_ms: Option<u64>,
    frame_times_ms: Option<Vec<u64>>,
}

impl StoredMediaFact {
    fn new(source: &MediaFactSource, entry: &MediaFactEntry) -> Option<Self> {
        if entry.error().is_some() {
            return None;
        }
        let media_type = entry.media_type()?;
        let (name, _) = STORED_MEDIA_TYPES
            .iter()
            .find(|(_, stored)| *stored == media_type)?;
        Some(Self {
            source: source.clone(),
            source_digest: entry.source_digest()?.to_owned(),
            media_type: (*name).to_owned(),
            size: entry.size(),
            dimensions: entry.width().zip(entry.height()),
            duration_ms: entry.duration().map(TimeMilliseconds::get),
            frame_times_ms: entry
                .frame_times()
                .map(|times| times.iter().copied().map(TimeMilliseconds::get).collect()),
        })
    }

    fn decode(bytes: &[u8], source: &MediaFactSource) -> Option<MediaFactEntry> {
        let stored: Self = serde_json::from_slice(bytes).ok()?;
        if &stored.source != source || blake3::Hash::from_hex(&stored.source_digest).is_err() {
            return None;
        }
        let (_, media_type) = STORED_MEDIA_TYPES
            .iter()
            .find(|(name, _)| *name == stored.media_type)?;
        let mut entry = MediaFactEntry::new()
            .with_media_type(*media_type)
            .with_source_digest(stored.source_digest);
        if let Some(size) = stored.size {
            entry = entry.with_size(size);
        }
        if let Some((width, height)) = stored.dimensions {
            entry = entry.with_dimensions(width, height);
        }
        if let Some(duration) = stored.duration_ms {
            entry = entry.with_duration(TimeMilliseconds::new(duration));
        }
        if let Some(times) = stored.frame_times_ms {
            entry = entry
                .with_frame_times(times.into_iter().map(TimeMilliseconds::new).collect());
        }
        Some(entry)
    }
}

impl SemanticNodeSchema {
    fn diagnostic(
        &self,
        code: DiagnosticCode,
        field: Option<&str>,
        expected: impl Into<String>,
    ) -> Diagnostic {
        let mut diagnostic = Diagnostic::new(
            code,
            Severity::Error,
            self.definition.clone(),
            self.revision.clone(),
        )
        .with_expected(expected.into());
        if let Some(field) = field {
            diagnostic = diagnostic.with_field(field.to_owned());
        }
        diagnostic
    }
}

pub(crate) fn semantic_schema_error(diagnostics: &[Diagnostic]) -> AppError {
    let raw = diagnostics
        .first()
        .map(|diagnostic| diagnostic.code().as_str())
        .unwrap_or("project_model.invalid_schema");
    match raw {
        "ref.root_missing" | "project_model.ref.root_missing" => {
            app_error("project_model.ref.root_missing")
        }
        "model_unavailable" | "project_model.model_unavailable" => {
            app_error("project_model.model_unavailable")
        }
        "invalid_parameter" | "project_model.invalid_parameter" => {
            app_error("project_model.invalid_parameter")
        }
        "dependency_cycle" | "project_model.dependency_cycle" => {
            app_error("project_model.dependency_cycle")
        }
        _ => {
            let name = raw.rsplit('.').next().unwrap_or("invalid_schema");
            let code = ErrorCode::parse(&format!("project_model.{name}"))
                .unwrap_or_else(|_| ErrorCode::from_static("project_model.invalid_schema"));
            AppError::new(code)
        }
    }
}

fn semantic_node_missing(node: &SymbolId) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::new("project_model.ref.root_missing"),
        Severity::Error,
        0..0,
        String::new(),
    )
    .with_field("node")
    .with_expected(format!("a generation node named {node}"))
}

pub(crate) fn model_task(kind: GenerationKind) -> Option<ModelTask> {
    match kind {
        GenerationKind::Image => Some(ModelTask::Image),
        GenerationKind::Video => Some(ModelTask::Video),
        GenerationKind::Audio => Some(ModelTask::Audio),
        _ => None,
    }
}

fn provider_media_type(kind: GenerationKind) -> Option<providers::MediaType> {
    match kind {
        GenerationKind::Image => Some(providers::MediaType::Image),
        GenerationKind::Video => Some(providers::MediaType::Video),
        GenerationKind::Audio => Some(providers::MediaType::Audio),
        _ => None,
    }
}

fn semantic_media_type(media_type: media::contracts::MediaType) -> SemanticMediaType {
    match media_type {
        media::contracts::MediaType::Image => SemanticMediaType::Image,
        media::contracts::MediaType::Video => SemanticMediaType::Video,
        media::contracts::MediaType::Audio => SemanticMediaType::Audio,
        _ => SemanticMediaType::Other,
    }
}

fn generation_kind_for_provider_media(media_type: providers::MediaType) -> Option<GenerationKind> {
    match media_type {
        providers::MediaType::Image => Some(GenerationKind::Image),
        providers::MediaType::Video => Some(GenerationKind::Video),
        providers::MediaType::Audio => Some(GenerationKind::Audio),
        _ => None,
    }
}

fn providers_media_type(media_type: SemanticMediaType) -> providers::MediaType {
    match media_type {
        SemanticMediaType::Image => providers::MediaType::Image,
        SemanticMediaType::Video => providers::MediaType::Video,
        SemanticMediaType::Audio => providers::MediaType::Audio,
        SemanticMediaType::Other => providers::MediaType::Image,
        _ => providers::MediaType::Image,
    }
}

fn resolve_neutral_semantic_node_schema(
    scope: &SemanticRunScope,
    node: &NodeKey,
) -> Result<SemanticNodeSchema, Vec<Diagnostic>> {
    let snapshot = scope.snapshot();
    let core = snapshot.core();
    let Some(row) = core.row_in_scope(node.scope(), node.id().as_str()) else {
        return Err(vec![semantic_node_missing(node.id())]);
    };
    if row.category() != project_model::SymbolCategory::GenerationNode {
        let diagnostic = Diagnostic::new(
            DiagnosticCode::INVALID_PARAMETER,
            Severity::Error,
            row.definition().clone(),
            row.revision().to_owned(),
        )
        .with_field("node")
        .with_expected("a generation node");
        return Err(vec![diagnostic]);
    }
    let parameters = row.generation_params();
    let defaults = row
        .generation_kind()
        .and_then(model_task)
        .and_then(|task| snapshot.manifest().model_defaults().get(task));
    let provider = parameters
        .and_then(|parameters| parameters.provider())
        .map(str::to_owned)
        .or_else(|| defaults.map(|selection| selection.provider().to_owned()))
        .unwrap_or_else(|| "plugin.neutral".to_owned());
    let model = parameters
        .and_then(|parameters| parameters.model())
        .map(str::to_owned)
        .or_else(|| defaults.map(|selection| selection.model().to_owned()))
        .unwrap_or_else(|| "bridge".to_owned());
    let mut schema = ModelSchema::new(provider.clone(), model.clone())
        .with_role(InputRole::ReferenceImage)
        .with_role(InputRole::StyleReference)
        .with_role(InputRole::FirstFrame)
        .with_role(InputRole::LastFrame)
        .with_role(InputRole::InpaintMask)
        .with_role(InputRole::ControlDepth)
        .with_role(InputRole::ControlPose)
        .with_role(InputRole::ReferenceVideo)
        .with_role(InputRole::AudioReference)
        .with_role(InputRole::VoiceReference)
        .with_role(InputRole::BackgroundAudio)
        .with_role(InputRole::LipSyncAudio)
        .with_role(InputRole::Attachment)
        .with_capacity(8, 2, 2)
        .with_style_slots(4);
    if let Some(parameters) = parameters {
        for name in parameters.attributes().keys() {
            if !is_structural_parameter(name) {
                schema = schema.with_parameter(
                    name.clone(),
                    ParameterRule::new(ParameterValueType::Text),
                );
            }
        }
    }
    Ok(SemanticNodeSchema {
        schema,
        provider_schema: None,
        identity: SemanticProviderIdentity::new(provider, "bridge", "0"),
        explicit_parameters: BTreeSet::new(),
        revision: row.revision().to_owned(),
        definition: row.definition().clone(),
    })
}

fn compile_with_mode_and_prompt(
    core: &CoreSemanticSnapshot,
    node: &SymbolId,
    schema: &ModelSchema,
    facts: &SemanticMediaFacts,
    mode: CompileMode,
    prompt_override: Option<&str>,
) -> CompileResult {
    match prompt_override {
        Some(prompt) => compile_prompt_for_preview(core, node, schema, facts, prompt),
        None => compile_with_mode(core, node, schema, facts, mode),
    }
}

fn model_warning(diagnostic: &Diagnostic) -> Diagnostic {
    let mut warning = Diagnostic::new(
        diagnostic.code(),
        Severity::Warning,
        diagnostic.range().clone(),
        diagnostic.revision(),
    );
    if let Some(field) = diagnostic.field() {
        warning = warning.with_field(field);
    }
    if let Some(expected) = diagnostic.expected() {
        warning = warning.with_expected(expected);
    }
    warning
}

fn provider_input_role(role: ReferenceRole) -> InputRole {
    match role {
        ReferenceRole::FirstFrame => InputRole::FirstFrame,
        ReferenceRole::LastFrame => InputRole::LastFrame,
        ReferenceRole::ReferenceImage => InputRole::ReferenceImage,
        ReferenceRole::StyleReference => InputRole::StyleReference,
        ReferenceRole::InpaintMask => InputRole::InpaintMask,
        ReferenceRole::ControlDepth => InputRole::ControlDepth,
        ReferenceRole::ControlPose => InputRole::ControlPose,
        ReferenceRole::ReferenceVideo => InputRole::ReferenceVideo,
        ReferenceRole::VoiceReference => InputRole::VoiceReference,
        ReferenceRole::AudioReference => InputRole::AudioReference,
        ReferenceRole::BackgroundAudio => InputRole::BackgroundAudio,
        ReferenceRole::LipSyncAudio => InputRole::LipSyncAudio,
        ReferenceRole::Attachment => InputRole::Attachment,
        _ => InputRole::Attachment,
    }
}

fn provider_reference_role(role: InputRole) -> ReferenceRole {
    match role {
        InputRole::FirstFrame => ReferenceRole::FirstFrame,
        InputRole::LastFrame => ReferenceRole::LastFrame,
        InputRole::ReferenceImage => ReferenceRole::ReferenceImage,
        InputRole::StyleReference => ReferenceRole::StyleReference,
        InputRole::InpaintMask => ReferenceRole::InpaintMask,
        InputRole::ControlDepth => ReferenceRole::ControlDepth,
        InputRole::ControlPose => ReferenceRole::ControlPose,
        InputRole::ReferenceVideo => ReferenceRole::ReferenceVideo,
        InputRole::VoiceReference => ReferenceRole::VoiceReference,
        InputRole::AudioReference => ReferenceRole::AudioReference,
        InputRole::BackgroundAudio => ReferenceRole::BackgroundAudio,
        InputRole::LipSyncAudio => ReferenceRole::LipSyncAudio,
        InputRole::Attachment => ReferenceRole::Attachment,
        _ => ReferenceRole::Attachment,
    }
}

fn preview_slot_media_type(
    slot: &project_model::BoundSlot,
    schema: &ModelParameterSchema,
) -> Option<providers::MediaType> {
    let role = provider_reference_role(slot.role());
    if let Some(media_type) = role.expected_media_type() {
        return Some(media_type);
    }
    match slot.source() {
        SlotSource::Media { path, .. } => Some(providers_media_type(media_type_for_path(path))),
        _ => Some(schema.media_type),
    }
}

fn render_preview_prompt(plan: &CompilePlan, schema: &ModelParameterSchema) -> String {
    let syntax = schema.effective_prompt_slot_syntax();
    let video_count = plan
        .slots()
        .iter()
        .filter(|slot| preview_slot_media_type(slot, schema) == Some(providers::MediaType::Video))
        .count();
    let mut modality_counts: BTreeMap<Option<providers::MediaType>, usize> = BTreeMap::new();
    let mut reference_count = 0usize;
    let mut slot_info = Vec::with_capacity(plan.slots().len());
    for slot in plan.slots() {
        let role = provider_reference_role(slot.role());
        let media_type = preview_slot_media_type(slot, schema);
        let modality_index = modality_counts.get(&media_type).copied().unwrap_or(0);
        modality_counts.insert(media_type, modality_index.saturating_add(1));
        let reference_position = match schema.media_type {
            providers::MediaType::Video => {
                reference_count = reference_count.saturating_add(1);
                Some(reference_count)
            }
            providers::MediaType::Image
                if media_type == Some(providers::MediaType::Image)
                    && matches!(
                        role,
                        ReferenceRole::ReferenceImage
                            | ReferenceRole::StyleReference
                            | ReferenceRole::ControlDepth
                            | ReferenceRole::ControlPose
                            | ReferenceRole::Attachment
                    ) =>
            {
                reference_count = reference_count.saturating_add(1);
                Some(reference_count)
            }
            _ => None,
        };
        let position = reference_position.unwrap_or_else(|| slot.index().saturating_add(1));
        slot_info.push((media_type, position, modality_index));
    }
    let mut text = String::new();
    let mut after_slot = false;
    let mut omitted_slot = false;
    for part in plan.prompt() {
        match part {
            PromptPart::Text(value) => {
                if value.is_empty() {
                    continue;
                }
                if after_slot
                    && !text.chars().last().is_some_and(char::is_whitespace)
                    && value.chars().next().is_some_and(is_word_character)
                {
                    text.push(' ');
                }
                text.push_str(value);
                after_slot = false;
            }
            PromptPart::Slot(index) => {
                let Some((media_type, position, modality_index)) = slot_info.get(*index).copied()
                else {
                    continue;
                };
                let Some(marker) =
                    syntax.render_slot(media_type, position, modality_index, video_count)
                else {
                    omitted_slot = true;
                    after_slot = true;
                    continue;
                };
                if text.chars().last().is_some_and(|character| {
                    !character.is_whitespace() && !is_opening_delimiter(character)
                }) {
                    text.push(' ');
                }
                text.push_str(&marker);
                after_slot = true;
            }
            _ => {}
        }
    }
    if omitted_slot && omits_visual_markers(schema) {
        clean_omitted_markers(&text)
    } else if omitted_slot {
        normalize_omitted_slot_spacing(&text)
    } else {
        text
    }
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn is_opening_delimiter(character: char) -> bool {
    matches!(
        character,
        '(' | '（' | '[' | '【' | '{' | '“' | '"' | '\'' | '‘' | '《' | '<'
    )
}

fn omits_visual_markers(schema: &ModelParameterSchema) -> bool {
    matches!(
        schema.media_type,
        providers::MediaType::Image | providers::MediaType::Video
    ) && schema.effective_prompt_slot_syntax() == PromptSlotSyntax::semantic_omit()
}

fn cleans_omitted_markers(schema: &ModelParameterSchema, plan: &CompilePlan) -> bool {
    omits_visual_markers(schema)
        && plan
            .prompt()
            .iter()
            .any(|part| matches!(part, PromptPart::Slot(_)))
}

fn clean_omitted_markers(prompt: &str) -> String {
    prompt
        .split('\n')
        .map(clean_omitted_marker_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn clean_omitted_marker_line(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut characters = line.trim_matches([' ', '\t', '\r']).chars().peekable();
    while let Some(character) = characters.next() {
        if character == ' ' && output.ends_with([' ', '(', '（', '[', '【', '{', '“', '‘', '《']) {
            continue;
        }
        let closes_text = match character {
            ',' | ';' | '!' | '?' | ')' => true,
            '.' | ':' => !characters
                .peek()
                .is_some_and(|next| is_word_character(*next)),
            _ => false,
        };
        if closes_text && output.ends_with(' ') {
            output.pop();
        }
        output.push(character);
    }
    output
}

fn normalize_omitted_slot_spacing(prompt: &str) -> String {
    let mut output = String::with_capacity(prompt.len());
    let mut previous_space = false;
    for character in prompt.chars() {
        if character == ' ' {
            if previous_space {
                continue;
            }
            previous_space = true;
        } else {
            previous_space = false;
        }
        output.push(character);
    }
    output.trim_matches(' ').to_owned()
}

fn exclusive_role_diagnostics(
    plan: &CompilePlan,
    provider_schema: &ModelParameterSchema,
    resolved: &SemanticNodeSchema,
) -> Vec<Diagnostic> {
    let groups = provider_schema.effective_exclusive_role_groups();
    if groups.is_empty() {
        return Vec::new();
    }
    let mut counts: BTreeMap<ReferenceRole, u16> = BTreeMap::new();
    for slot in plan.slots() {
        let role = provider_reference_role(slot.role());
        let count = counts.entry(role).or_insert(0);
        *count = count.saturating_add(1);
    }
    let mut diagnostics = Vec::new();
    for pair in groups {
        let left = pair
            .left
            .iter()
            .find(|role| counts.get(role).copied().unwrap_or(0) > 0);
        let right = pair
            .right
            .iter()
            .find(|role| counts.get(role).copied().unwrap_or(0) > 0);
        if let (Some(left), Some(right)) = (left, right) {
            diagnostics.push(resolved.diagnostic(
                DiagnosticCode::MUTUALLY_EXCLUSIVE_ROLES,
                Some(left.as_str()),
                right.as_str().to_owned(),
            ));
        }
    }
    diagnostics
}

fn role_limit_diagnostics(
    plan: &CompilePlan,
    provider_schema: &ModelParameterSchema,
    resolved: &SemanticNodeSchema,
) -> Vec<Diagnostic> {
    if provider_schema.prompt_policy.is_none() {
        return Vec::new();
    }
    provider_schema
        .input_roles
        .iter()
        .filter_map(|limit| {
            let count = plan
                .slots()
                .iter()
                .filter(|slot| provider_reference_role(slot.role()) == limit.role)
                .count();
            (count > usize::from(limit.maximum)).then(|| {
                resolved
                    .diagnostic(
                        DiagnosticCode::new(SchemaDiagnosticCode::SlotCount.as_str()),
                        Some(limit.role.as_str()),
                        format!("at most {} references", limit.maximum),
                    )
                    .with_value(count.to_string())
            })
        })
        .collect()
}

fn prompt_policy_facts(
    core: &CoreSemanticSnapshot,
    plan: &CompilePlan,
    provider_schema: &ModelParameterSchema,
) -> PromptPolicyFacts {
    let has_role = |role: InputRole| plan.slots().iter().any(|slot| slot.role() == role);
    let default_duration = provider_schema
        .parameters
        .iter()
        .find(|parameter| parameter.key == "duration")
        .and_then(|parameter| parameter.default.as_ref())
        .and_then(scalar_text);
    PromptPolicyFacts {
        first_frame: has_role(InputRole::FirstFrame),
        last_frame: has_role(InputRole::LastFrame),
        has_references: plan_has_references(plan),
        duration_seconds: known_duration(
            plan.params().get("duration"),
            default_duration.as_deref(),
        ),
        spoken_lines: storyboard_spoken_lines(core, plan.node()),
        maximum_characters: maximum_prompt_characters(&provider_schema.provider_id),
    }
}

fn prompt_policy_diagnostics(
    core: &CoreSemanticSnapshot,
    plan: &CompilePlan,
    provider_schema: &ModelParameterSchema,
    resolved: &SemanticNodeSchema,
    translates_before_send: bool,
    prompt_override: Option<&str>,
    rendered: &str,
) -> Vec<Diagnostic> {
    let Some((effective, row)) = provider_schema
        .effective_prompt_policy()
        .zip(core.row(plan.node().as_str()))
    else {
        return Vec::new();
    };
    let metadata = row.generation_prompt_metadata();
    let facts = prompt_policy_facts(core, plan, provider_schema);
    let prompt = prompt_override
        .or(row.generation_prompt())
        .unwrap_or_default();
    check_prompt_policy(&PromptPolicyInput {
        keeps_language: metadata
            .keeps_language_for(&provider_schema.provider_id, &provider_schema.model),
        translates_before_send,
        reference_texts: plan.reference_texts(),
        ..facts.input(effective, PromptOrigin::of(metadata), prompt, rendered)
    })
    .into_iter()
    .map(|finding| {
        let range = finding
            .prompt_range
            .clone()
            .filter(|_| prompt_override.is_some())
            .unwrap_or_else(|| resolved.definition.clone());
        finding.into_diagnostic(range, &resolved.revision)
    })
    .collect()
}

fn provider_value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(value) => Some(value.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn parameter_rule(parameter: &providers::ParameterSpec) -> Result<ParameterRule, SchemaIssue> {
    let value_type = match &parameter.value_type {
        providers::ParameterValueType::Integer { minimum, maximum } => {
            let mut rule = ParameterRule::new(ParameterValueType::Integer);
            if minimum.is_some() || maximum.is_some() {
                rule = rule
                    .with_numeric_range(minimum.unwrap_or(i64::MIN), maximum.unwrap_or(i64::MAX));
            }
            rule
        }
        providers::ParameterValueType::Number { minimum, maximum } => {
            let mut rule = ParameterRule::new(ParameterValueType::Number);
            if minimum.is_some() || maximum.is_some() {
                let minimum = minimum.map_or(i64::MIN, |value| value.floor() as i64);
                let maximum = maximum.map_or(i64::MAX, |value| value.ceil() as i64);
                rule = rule.with_numeric_range(minimum, maximum);
            }
            rule
        }
        providers::ParameterValueType::Boolean => ParameterRule::new(ParameterValueType::Boolean),
        providers::ParameterValueType::Text { .. } => ParameterRule::new(ParameterValueType::Text),
        providers::ParameterValueType::Enumeration { values } => {
            let mut allowed = Vec::new();
            for value in values {
                let Some(text) = provider_value_text(value) else {
                    return Err(SchemaIssue {
                        code: DiagnosticCode::INVALID_SCHEMA,
                        field: Some(parameter.key.clone()),
                        expected: "an enumeration of scalar values".to_owned(),
                    });
                };
                allowed.push(text);
            }
            ParameterRule::new(ParameterValueType::Enum).with_allowed_values(allowed)
        }
        _ => ParameterRule::new(ParameterValueType::Text),
    };
    let value_type = value_type.with_required(parameter.required);
    match &parameter.default {
        Some(default) => {
            let normalized =
                parameter
                    .value_type
                    .normalize(default)
                    .ok_or_else(|| SchemaIssue {
                        code: DiagnosticCode::INVALID_SCHEMA,
                        field: Some(parameter.key.clone()),
                        expected: "a schema default accepted by its parameter type".to_owned(),
                    })?;
            let text = provider_value_text(&normalized).ok_or_else(|| SchemaIssue {
                code: DiagnosticCode::INVALID_SCHEMA,
                field: Some(parameter.key.clone()),
                expected: "a scalar schema default".to_owned(),
            })?;
            Ok(value_type.with_default(text))
        }
        None => Ok(value_type),
    }
}

pub(crate) fn prefers_english_anchor(schema: &ModelParameterSchema) -> bool {
    schema.effective_prompt_policy().is_some_and(|effective| {
        effective.policy.reference_expansion == ReferenceExpansion::EnglishAnchor
    })
}

fn translate_model_schema(
    provider_schema: &ModelParameterSchema,
    kind: GenerationKind,
) -> Result<ModelSchema, Vec<SchemaIssue>> {
    let expected_media_type = provider_media_type(kind);
    if Some(provider_schema.media_type) != expected_media_type {
        return Err(vec![SchemaIssue {
            code: DiagnosticCode::MODEL_UNAVAILABLE,
            field: Some("model".to_owned()),
            expected: format!("a model declared for {}", kind.tag_name()),
        }]);
    }
    let mut schema = ModelSchema::new(&provider_schema.provider_id, &provider_schema.model);
    let mut issues = Vec::new();
    let mut image_slots = 0usize;
    let mut video_slots = 0usize;
    let mut audio_slots = 0usize;
    let mut style_slots = 0usize;
    for role in &provider_schema.input_roles {
        let input_role = provider_input_role(role.role);
        schema = schema.with_role(input_role);
        let capacity = usize::from(role.maximum);
        if role.role == ReferenceRole::StyleReference {
            style_slots = style_slots.saturating_add(capacity);
            continue;
        }
        match role.media_type.or_else(|| role.role.expected_media_type()) {
            Some(providers::MediaType::Image) | None => {
                image_slots = image_slots.saturating_add(capacity);
            }
            Some(providers::MediaType::Video) => {
                video_slots = video_slots.saturating_add(capacity);
            }
            Some(providers::MediaType::Audio) => {
                audio_slots = audio_slots.saturating_add(capacity);
            }
            Some(_) => {}
        }
    }
    let prompt_markers = provider_schema.effective_prompt_slot_syntax();
    schema = schema
        .with_capacity(image_slots, video_slots, audio_slots)
        .with_style_slots(style_slots)
        .with_vision(provider_schema.supports_vision)
        .with_prompt_markers(
            prompt_markers.image.is_some(),
            prompt_markers.video.is_some(),
            prompt_markers.audio.is_some(),
        )
        .with_prefer_english_anchor(prefers_english_anchor(provider_schema));
    for parameter in &provider_schema.parameters {
        if is_structural_parameter(&parameter.key) {
            continue;
        }
        if is_creative_parameter(&parameter.key) || parameter.creative.is_some() {
            continue;
        }
        match parameter_rule(parameter) {
            Ok(rule) => schema = schema.with_parameter(parameter.key.clone(), rule),
            Err(issue) => issues.push(issue),
        }
    }
    for parameter in &provider_schema.parameters {
        if parameter.creative != Some(CreativeField::Language) {
            continue;
        }
        schema = schema.with_language_parameter(parameter.key.clone());
    }
    if kind == GenerationKind::Audio
        && let Some(language) = provider_schema
            .parameters
            .iter()
            .find(|parameter| parameter.creative == Some(CreativeField::Language))
    {
        schema = schema.with_language_parameter(language.key.clone());
    }
    if issues.is_empty() {
        Ok(schema)
    } else {
        Err(issues)
    }
}

fn is_structural_parameter(name: &str) -> bool {
    matches!(name, "provider" | "model" | "mode")
}

fn is_creative_parameter(name: &str) -> bool {
    matches!(name, "aspect-ratio" | "resolution" | "fps" | "language")
}

fn push_identity_part(target: &mut String, value: &str) {
    target.push_str(&value.len().to_string());
    target.push(':');
    target.push_str(value);
    target.push('\n');
}

pub(crate) fn provider_connection_revision(
    descriptor: &ProviderDescriptor,
    schema: &ModelParameterSchema,
) -> String {
    let mut identity = String::new();
    push_identity_part(&mut identity, &descriptor.id);
    push_identity_part(&mut identity, &descriptor.version);
    push_identity_part(&mut identity, &schema.provider_id);
    push_identity_part(&mut identity, &schema.model);
    push_identity_part(&mut identity, &schema.family);
    for role in &schema.input_roles {
        push_identity_part(&mut identity, role.role.as_str());
        push_identity_part(&mut identity, &role.minimum.to_string());
        push_identity_part(&mut identity, &role.maximum.to_string());
    }
    for parameter in &schema.parameters {
        push_identity_part(&mut identity, &parameter.key);
        push_identity_part(&mut identity, &format!("{:?}", parameter.value_type));
        push_identity_part(&mut identity, &parameter.required.to_string());
    }
    crate::adapters::attachment_store::sha256_hex(identity.as_bytes())
}

fn catalog_version(identity: &SemanticProviderIdentity, schema: &ModelParameterSchema) -> String {
    let mut version = String::new();
    push_identity_part(&mut version, identity.provider_id());
    push_identity_part(&mut version, identity.adapter_identity());
    push_identity_part(&mut version, identity.connection_revision());
    push_identity_part(&mut version, &schema.family);
    crate::adapters::attachment_store::sha256_hex(version.as_bytes())
}

fn update_schema_hash(hasher: &mut blake3::Hasher, value: &str) {
    hasher.update(&(value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn update_optional_i64(hasher: &mut blake3::Hasher, value: Option<i64>) {
    match value {
        Some(value) => {
            hasher.update(&[1]);
            hasher.update(&value.to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_optional_f64(hasher: &mut blake3::Hasher, value: Option<f64>) {
    match value {
        Some(value) => {
            hasher.update(&[1]);
            hasher.update(&value.to_bits().to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn update_optional_usize(hasher: &mut blake3::Hasher, value: Option<usize>) {
    match value {
        Some(value) => {
            hasher.update(&[1]);
            hasher.update(&(value as u64).to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let items = items.iter().map(canonical_json).collect::<Vec<_>>();
            format!("[{}]", items.join(","))
        }
        Value::Object(map) => {
            let mut keys = map.keys().collect::<Vec<_>>();
            keys.sort();
            let entries = keys
                .iter()
                .filter_map(|key| {
                    map.get(*key).map(|value| {
                        let key = match serde_json::to_string(key) {
                            Ok(key) => key,
                            Err(_) => String::from("\"\""),
                        };
                        format!("{key}:{}", canonical_json(value))
                    })
                })
                .collect::<Vec<_>>();
            format!("{{{}}}", entries.join(","))
        }
        Value::String(text) => match serde_json::to_string(text) {
            Ok(text) => text,
            Err(_) => String::from("\"\""),
        },
        Value::Number(number) => number.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Null => "null".to_owned(),
    }
}

fn update_provider_parameter_type(
    hasher: &mut blake3::Hasher,
    value_type: &ProviderParameterValueType,
) {
    match value_type {
        ProviderParameterValueType::Integer { minimum, maximum } => {
            hasher.update(b"parameter:integer");
            update_optional_i64(hasher, *minimum);
            update_optional_i64(hasher, *maximum);
        }
        ProviderParameterValueType::Number { minimum, maximum } => {
            hasher.update(b"parameter:number");
            update_optional_f64(hasher, *minimum);
            update_optional_f64(hasher, *maximum);
        }
        ProviderParameterValueType::Boolean => {
            hasher.update(b"parameter:boolean");
        }
        ProviderParameterValueType::Text { maximum_characters } => {
            hasher.update(b"parameter:text");
            update_optional_usize(hasher, *maximum_characters);
        }
        ProviderParameterValueType::Enumeration { values } => {
            hasher.update(b"parameter:enumeration");
            let mut values = values.iter().map(canonical_json).collect::<Vec<_>>();
            values.sort();
            hasher.update(&(values.len() as u64).to_le_bytes());
            for value in values {
                update_schema_hash(hasher, &value);
            }
        }
        _ => {
            hasher.update(b"parameter:unknown");
        }
    };
}

fn update_prompt_policy_hash(hasher: &mut blake3::Hasher, policy: PromptPolicy) {
    update_schema_hash(hasher, policy.format.as_str());
    update_schema_hash(hasher, policy.language.as_str());
    update_schema_hash(hasher, policy.reference_expansion.as_str());
    update_schema_hash(hasher, policy.server_rewrite.as_str());
}

pub(crate) fn provider_schema_digest(schema: &ModelParameterSchema) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"openflow.provider-schema.v1");
    update_schema_hash(&mut hasher, &schema.provider_id);
    update_schema_hash(&mut hasher, &schema.model);
    update_schema_hash(&mut hasher, &schema.family);
    hasher.update(&[1]);
    update_schema_hash(&mut hasher, schema.media_type.as_str());
    hasher.update(&[schema.supports_vision as u8]);
    hasher.update(&[schema.supports_negative_prompt as u8]);
    hasher.update(&[schema.requires_prompt as u8]);
    hasher.update(&[schema.allow_unknown_parameters as u8]);
    hasher.update(b"section:parameters");
    let mut parameters = schema.parameters.iter().collect::<Vec<_>>();
    parameters.sort_by(|left, right| left.key.cmp(&right.key));
    hasher.update(&(parameters.len() as u64).to_le_bytes());
    for parameter in parameters {
        update_schema_hash(&mut hasher, &parameter.key);
        update_provider_parameter_type(&mut hasher, &parameter.value_type);
        match &parameter.default {
            Some(default) => {
                hasher.update(&[1]);
                update_schema_hash(&mut hasher, &canonical_json(default));
            }
            None => {
                hasher.update(&[0]);
            }
        }
        hasher.update(&[parameter.required as u8]);
        match parameter.creative {
            Some(field) => {
                hasher.update(&[1]);
                update_schema_hash(&mut hasher, field.as_str());
            }
            None => {
                hasher.update(&[0]);
            }
        }
        hasher.update(b"section:value-map");
        hasher.update(&(parameter.value_map.len() as u64).to_le_bytes());
        for (key, value) in &parameter.value_map {
            update_schema_hash(&mut hasher, key);
            update_schema_hash(&mut hasher, value);
        }
    }
    hasher.update(b"section:input-roles");
    let mut roles = schema.input_roles.iter().collect::<Vec<_>>();
    roles.sort_by(|left, right| left.role.as_str().cmp(right.role.as_str()));
    hasher.update(&(roles.len() as u64).to_le_bytes());
    for role in roles {
        update_schema_hash(&mut hasher, role.role.as_str());
        match role.media_type {
            Some(media_type) => {
                hasher.update(&[1]);
                update_schema_hash(&mut hasher, media_type.as_str());
            }
            None => {
                hasher.update(&[0]);
            }
        }
        hasher.update(&role.minimum.to_le_bytes());
        hasher.update(&role.maximum.to_le_bytes());
        match role.max_bytes {
            Some(max_bytes) => {
                hasher.update(&[1]);
                hasher.update(&max_bytes.to_le_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    let mut groups = schema
        .effective_exclusive_role_groups()
        .into_iter()
        .map(|pair| {
            let mut left = pair
                .left
                .iter()
                .map(|role| role.as_str())
                .collect::<Vec<_>>();
            let mut right = pair
                .right
                .iter()
                .map(|role| role.as_str())
                .collect::<Vec<_>>();
            left.sort_unstable();
            right.sort_unstable();
            (left, right)
        })
        .collect::<Vec<_>>();
    groups.sort();
    hasher.update(b"section:exclusive-role-groups");
    hasher.update(&(groups.len() as u64).to_le_bytes());
    for (left, right) in groups {
        hasher.update(&(left.len() as u64).to_le_bytes());
        for role in left {
            update_schema_hash(&mut hasher, role);
        }
        hasher.update(&(right.len() as u64).to_le_bytes());
        for role in right {
            update_schema_hash(&mut hasher, role);
        }
    }
    let syntax = schema.effective_prompt_slot_syntax();
    hasher.update(b"section:prompt-slot-syntax");
    match syntax.numbering {
        SlotNumbering::Global => update_schema_hash(&mut hasher, "global"),
        SlotNumbering::PerMediaType => update_schema_hash(&mut hasher, "per-media-type"),
    }
    hasher.update(&[syntax.audio_offset_by_video_count as u8]);
    for template in [&syntax.image, &syntax.video, &syntax.audio] {
        match template {
            Some(template) => {
                hasher.update(&[1]);
                update_schema_hash(&mut hasher, template);
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    if let Some(policy) = schema.prompt_policy {
        hasher.update(b"section:prompt-policy");
        update_prompt_policy_hash(&mut hasher, policy);
    }
    hasher.finalize().to_hex().to_string()
}

fn creative_values(parameters: &TypedParams) -> CreativeValues {
    let mut creative = CreativeValues::new();
    if let Some(value) = parameters.get("aspect-ratio") {
        creative = creative.with_aspect_ratio(value);
    }
    if let Some(value) = parameters.get("resolution") {
        creative = creative.with_resolution(value);
    }
    if let Some(value) = parameters
        .get("fps")
        .and_then(|value| value.parse::<u32>().ok())
    {
        creative = creative.with_frames_per_second(value);
    }
    if let Some(value) = parameters.get("language") {
        creative = creative.with_language(value);
    }
    creative
}

fn parameter_overrides(
    parameters: &TypedParams,
    provider_schema: &ModelParameterSchema,
    explicit_parameters: &BTreeSet<String>,
) -> Map<String, Value> {
    let mut overrides = Map::new();
    for (name, value) in parameters.iter() {
        if is_structural_parameter(name) && name != "mode" {
            continue;
        }
        if is_creative_parameter(name)
            && !explicit_creative_override(name, provider_schema, explicit_parameters)
        {
            continue;
        }
        overrides.insert(name.clone(), Value::String(value.clone()));
    }
    overrides
}

fn explicit_creative_override(
    name: &str,
    provider_schema: &ModelParameterSchema,
    explicit_parameters: &BTreeSet<String>,
) -> bool {
    explicit_parameters.contains(name)
        && provider_schema
            .parameter(name)
            .is_some_and(|parameter| parameter.creative.is_none())
}

fn explicit_parameter_names(scope: &SemanticRunScope, node: &NodeKey) -> BTreeSet<String> {
    scope
        .snapshot()
        .core()
        .row_in_scope(node.scope(), node.id().as_str())
        .and_then(|row| row.generation_params())
        .map(|params| params.attributes().keys().cloned().collect())
        .unwrap_or_default()
}

fn schema_failure(diagnostic: &SchemaDiagnostic) -> AppError {
    let mut builder = AppError::builder(ErrorCode::from_static(diagnostic.code.as_str()));
    if diagnostic.code == SchemaDiagnosticCode::MutuallyExclusiveRoles {
        return builder
            .param("field", diagnostic.parameter.as_str())
            .param("expected", diagnostic.location.as_str())
            .build();
    }
    builder = builder.param("parameter", diagnostic.parameter.as_str());
    if let Some(label) = diagnostic.label.as_deref() {
        builder = builder.param("label", label);
    }
    if let Some(value) = diagnostic.value.as_deref() {
        builder = builder.param("value", value);
    }
    if !diagnostic.allowed_values.is_empty() {
        builder = builder.param("allowed_values", diagnostic.allowed_values.join(", "));
    }
    if let Some(expected) = schema_diagnostic_expected(diagnostic) {
        builder = builder.param("expected", expected);
    }
    builder.build()
}

fn slot_source_path(snapshot: &CoreSemanticSnapshot, source: &SlotSource) -> Option<String> {
    match source {
        SlotSource::Media { path, .. } => Some(path.clone()),
        SlotSource::Marker { address } => {
            let target = Target::parse(address).ok()?;
            resolve(snapshot, &target)
                .ok()
                .and_then(|target| target.media().map(|media| media.path().to_owned()))
        }
        SlotSource::PendingUpstream { .. } => None,
        _ => None,
    }
}

fn slot_materializes_frame(transform: SlotTransform) -> bool {
    match transform {
        SlotTransform::FirstFrame
        | SlotTransform::LastFrame
        | SlotTransform::Frame
        | SlotTransform::Time
        | SlotTransform::Ratio => true,
        SlotTransform::Whole | SlotTransform::Range => false,
        _ => false,
    }
}

fn slot_needs_frame_schedule(slot: &project_model::BoundSlot) -> bool {
    match slot.transform() {
        SlotTransform::Whole => false,
        SlotTransform::FirstFrame
        | SlotTransform::LastFrame
        | SlotTransform::Frame
        | SlotTransform::Time
        | SlotTransform::Ratio
        | SlotTransform::Range => true,
        _ => true,
    }
}

fn fact_error(error: &media::playback::PlaybackError) -> MediaFactError {
    match error {
        media::playback::PlaybackError::FileMissing => MediaFactError::Missing,
        media::playback::PlaybackError::UnsupportedCodec
        | media::playback::PlaybackError::MissingPlugin
        | media::playback::PlaybackError::BackendUnavailable => MediaFactError::Unsupported,
        media::playback::PlaybackError::FileChanged
        | media::playback::PlaybackError::PermissionDenied
        | media::playback::PlaybackError::CorruptMedia
        | media::playback::PlaybackError::DeviceLost
        | media::playback::PlaybackError::OutputUnavailable
        | media::playback::PlaybackError::RateUnavailable
        | media::playback::PlaybackError::TimedOut
        | media::playback::PlaybackError::InvalidRequest
        | media::playback::PlaybackError::Busy
        | media::playback::PlaybackError::Cancelled
        | media::playback::PlaybackError::Interrupted => MediaFactError::Unreadable,
    }
}

fn playback_error(error: media::playback::PlaybackError) -> AppError {
    let code = match error {
        media::playback::PlaybackError::Cancelled => "app.cancelled",
        media::playback::PlaybackError::FileMissing => "project_model.ref.media_missing",
        media::playback::PlaybackError::FileChanged => "project_model.stale_plan",
        media::playback::PlaybackError::UnsupportedCodec
        | media::playback::PlaybackError::MissingPlugin
        | media::playback::PlaybackError::BackendUnavailable => "media.capability_unavailable",
        media::playback::PlaybackError::PermissionDenied
        | media::playback::PlaybackError::CorruptMedia
        | media::playback::PlaybackError::DeviceLost
        | media::playback::PlaybackError::OutputUnavailable
        | media::playback::PlaybackError::RateUnavailable
        | media::playback::PlaybackError::TimedOut
        | media::playback::PlaybackError::InvalidRequest
        | media::playback::PlaybackError::Busy
        | media::playback::PlaybackError::Interrupted => "media.decode_failed",
    };
    AppError::new(ErrorCode::from_static(code))
}

fn media_fact_entry(
    facts: &ProbedMediaFacts,
    digest: &str,
    fallback_type: SemanticMediaType,
) -> MediaFactEntry {
    let media_type = facts
        .media_type()
        .map(semantic_media_type)
        .unwrap_or(fallback_type);
    let mut entry = MediaFactEntry::new()
        .with_media_type(media_type)
        .with_source_digest(digest.to_owned());
    if let Some(size) = facts.size_bytes() {
        entry = entry.with_size(size);
    }
    if let Some(dimensions) = facts.dimensions() {
        entry = entry.with_dimensions(dimensions.0, dimensions.1);
    }
    if let Some(duration) = facts.presentation_duration() {
        let milliseconds = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        entry = entry.with_duration(TimeMilliseconds::new(milliseconds));
    }
    if let Some(schedule) = facts.frame_schedule()
        && !schedule.is_empty()
    {
        let times = schedule
            .frames()
            .iter()
            .map(|frame| {
                TimeMilliseconds::new(
                    u64::try_from(frame.presentation_time().as_millis()).unwrap_or(u64::MAX),
                )
            })
            .collect::<Vec<_>>();
        entry = entry.with_frame_times(times);
    }
    entry
}

fn fallback_fact_entry(digest: &str, size: u64, media_type: SemanticMediaType) -> MediaFactEntry {
    MediaFactEntry::new()
        .with_media_type(media_type)
        .with_source_digest(digest.to_owned())
        .with_size(size)
}

fn media_type_for_path(path: &str) -> SemanticMediaType {
    SemanticMediaType::from_path(path)
}

fn width_and_height(entry: &MediaFactEntry) -> (Option<u32>, Option<u32>) {
    (entry.width(), entry.height())
}

fn duration_seconds(entry: &MediaFactEntry) -> Option<f64> {
    entry
        .duration()
        .map(|duration| duration.get() as f64 / 1_000.0)
        .filter(|duration| duration.is_finite() && *duration >= 0.0)
}

fn frame_rate(entry: &MediaFactEntry) -> Option<f64> {
    let frames = entry.frame_times()?;
    let duration = duration_seconds(entry)?;
    if frames.len() < 2 || duration <= 0.0 {
        return None;
    }
    let rate = frames.len() as f64 / duration;
    rate.is_finite().then_some(rate)
}

impl AppHandle {
    pub async fn semantic_model_schema(
        &self,
        node: NodeKey,
    ) -> Result<SemanticModelSchema, AppError> {
        self.semantic_model_schema_with_selection(node, None).await
    }

    pub async fn semantic_model_schema_for(
        &self,
        node: NodeKey,
        provider: String,
        model: String,
    ) -> Result<SemanticModelSchema, AppError> {
        self.semantic_model_schema_with_selection(node, Some((provider, model)))
            .await
    }

    async fn semantic_model_schema_with_selection(
        &self,
        node: NodeKey,
        selection: Option<(String, String)>,
    ) -> Result<SemanticModelSchema, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let scope = handle.capture_semantic_run_scope()?;
            let selection = selection
                .as_ref()
                .map(|(provider, model)| (provider.as_str(), model.as_str()));
            match handle
                .resolve_semantic_node_schema_with_selection(&scope, &node, selection)
                .await?
            {
                Ok(resolved) => {
                    let provider_schema = resolved
                        .provider_schema
                        .as_ref()
                        .ok_or_else(|| app_error("project_model.model_unavailable"))?;
                    Ok(SemanticModelSchema::from_provider(provider_schema))
                }
                Err(diagnostics) => Err(semantic_schema_error(&diagnostics)),
            }
        })
        .await
    }

    pub(crate) async fn semantic_node_schema_in_runtime(
        &self,
        node: &NodeKey,
    ) -> Option<SemanticModelSchema> {
        let scope = self.capture_semantic_run_scope().ok()?;
        self.semantic_node_schema_in_scope(&scope, node)
            .await
            .ok()
            .flatten()
    }

    pub(crate) async fn semantic_node_schema_in_scope(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
    ) -> Result<Option<SemanticModelSchema>, AppError> {
        let resolved = self.resolve_semantic_node_schema(scope, node).await?;
        Ok(resolved
            .ok()
            .and_then(|resolved| resolved.provider_schema)
            .as_ref()
            .map(SemanticModelSchema::from_provider))
    }

    pub fn capture_semantic_run_scope(&self) -> Result<SemanticRunScope, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let runtime_id = self.state().project()?.id;
        Ok(SemanticRunScope::new(
            semantic.epoch().clone(),
            runtime_id,
            workspace,
            SemanticReadToken::new(snapshot.version(), semantic.watch_generation()),
            snapshot,
        ))
    }

    fn ensure_semantic_scope_current(&self, scope: &SemanticRunScope) -> Result<(), AppError> {
        let semantic = self.semantic_project()?;
        let watch_current = semantic.watch_generation() == scope.read_token().watch_generation();
        if semantic.epoch() != scope.epoch() || !watch_current {
            return Err(app_error("project_model.stale_plan"));
        }
        Ok(())
    }

    pub async fn prepare_semantic_generation(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
        cancel: &CancellationToken,
    ) -> Result<PreparedSemanticGeneration, AppError> {
        let app = self.clone();
        let scope = scope.clone();
        let node = node.clone();
        let cancel = cancel.clone();
        self.on_runtime(async move {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            app.ensure_semantic_scope_current(&scope)?;
            let resolved = match app.resolve_semantic_node_schema(&scope, &node).await? {
                Ok(resolved) => resolved,
                Err(diagnostics) => return Ok(PreparedSemanticGeneration::Invalid(diagnostics)),
            };
            app.prepare_semantic_generation_with_resolved(
                &scope,
                &node,
                resolved,
                &cancel,
                CompileMode::Execution,
                None,
                Vec::new(),
            )
            .await
        })
        .await
    }

    pub(crate) async fn preview_semantic_generation(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
        cancel: &CancellationToken,
    ) -> Result<PreparedSemanticGeneration, AppError> {
        self.preview_semantic_generation_with_prompt(scope, node, cancel, None)
            .await
    }

    pub(crate) async fn preview_semantic_generation_with_prompt(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
        cancel: &CancellationToken,
        prompt_override: Option<&str>,
    ) -> Result<PreparedSemanticGeneration, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        self.ensure_semantic_scope_current(scope)?;
        let mut extra_diagnostics: Vec<Diagnostic> = Vec::new();
        let resolved = match self.resolve_semantic_node_schema(scope, node).await? {
            Ok(resolved) => resolved,
            Err(diagnostics)
                if prompt_override.is_some()
                    && diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.code() == DiagnosticCode::MODEL_UNAVAILABLE) =>
            {
                extra_diagnostics = diagnostics.iter().map(model_warning).collect();
                match resolve_neutral_semantic_node_schema(scope, node) {
                    Ok(resolved) => resolved,
                    Err(diagnostics) => {
                        return Ok(PreparedSemanticGeneration::Invalid(diagnostics));
                    }
                }
            }
            Err(diagnostics) => return Ok(PreparedSemanticGeneration::Invalid(diagnostics)),
        };
        self.prepare_semantic_generation_with_resolved(
            scope,
            node,
            resolved,
            cancel,
            CompileMode::Preview,
            prompt_override,
            extra_diagnostics,
        )
        .await
    }

    pub(crate) async fn prepare_semantic_generation_neutral(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
        cancel: &CancellationToken,
    ) -> Result<PreparedSemanticGeneration, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        self.ensure_semantic_scope_current(scope)?;
        let resolved = match resolve_neutral_semantic_node_schema(scope, node) {
            Ok(resolved) => resolved,
            Err(diagnostics) => return Ok(PreparedSemanticGeneration::Invalid(diagnostics)),
        };
        self.prepare_semantic_generation_with_resolved(
            scope,
            node,
            resolved,
            cancel,
            CompileMode::Execution,
            None,
            Vec::new(),
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "preview compilation carries explicit mode, prompt override and warnings"
    )]
    async fn prepare_semantic_generation_with_resolved(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
        resolved: SemanticNodeSchema,
        cancel: &CancellationToken,
        mode: CompileMode,
        prompt_override: Option<&str>,
        extra_diagnostics: Vec<Diagnostic>,
    ) -> Result<PreparedSemanticGeneration, AppError> {
        let snapshot = scope.snapshot();
        let semantic = self.semantic_project()?;
        let flat_core = crate::semantic::flattened_scope_snapshot(&semantic, snapshot, node.scope())?;
        let core = &flat_core;
        let mut facts = SemanticMediaFacts::new();
        let mut collected: BTreeMap<String, MediaFactEntry> = BTreeMap::new();
        for (path, entry) in core.facts().iter() {
            facts.insert(path.clone(), entry.clone());
            collected.insert(path.clone(), entry.clone());
        }
        let mut attempted: HashSet<(String, bool)> = HashSet::new();
        for _ in 0..MAX_FACT_ROUNDS {
            let result = compile_with_mode_and_prompt(
                core,
                node.id(),
                &resolved.schema,
                &facts,
                mode,
                prompt_override,
            );
            match result {
                CompileResult::Invalid(diagnostics) => {
                    return Ok(PreparedSemanticGeneration::Invalid(diagnostics));
                }
                CompileResult::Pending(requests) => {
                    let mut wanted: BTreeMap<String, bool> = BTreeMap::new();
                    for request in records(requests) {
                        let entry = wanted.entry(request.path).or_insert(false);
                        *entry |= request.frame_schedule;
                    }
                    let mut fresh = BTreeMap::new();
                    for (path, frame_schedule) in wanted {
                        let already_satisfied = collected
                            .get(&path)
                            .is_some_and(|entry| !frame_schedule || entry.frame_times().is_some());
                        if already_satisfied {
                            continue;
                        }
                        if !attempted.insert((path.clone(), frame_schedule)) {
                            return Ok(PreparedSemanticGeneration::Invalid(vec![
                                resolved.diagnostic(
                                    DiagnosticCode::MODEL_UNAVAILABLE,
                                    Some("media"),
                                    "media facts for a required input",
                                ),
                            ]));
                        }
                        fresh.insert(path, frame_schedule);
                    }
                    if fresh.is_empty() {
                        return Ok(PreparedSemanticGeneration::Invalid(vec![
                            resolved.diagnostic(
                                DiagnosticCode::MODEL_UNAVAILABLE,
                                Some("media"),
                                "media facts for a required input",
                            ),
                        ]));
                    }
                    let path_count = fresh.len();
                    let results = self.probe_semantic_facts(scope, fresh, cancel).await?;
                    for result in results {
                        facts.insert(result.path.clone(), result.entry.clone());
                        collected.insert(result.path, result.entry);
                    }
                    logging::debug!(
                        node = %node,
                        count = path_count as u64,
                        "app.semantic_media_facts_collected"
                    );
                }
                CompileResult::Ready(plan) => {
                    if let Some(provider_schema) = &resolved.provider_schema {
                        let exclusive =
                            exclusive_role_diagnostics(&plan, provider_schema, &resolved);
                        if !exclusive.is_empty() {
                            return Ok(PreparedSemanticGeneration::Invalid(exclusive));
                        }
                    }
                    let mut wanted: BTreeMap<String, bool> = BTreeMap::new();
                    for slot in plan.slots() {
                        let Some(path) = slot_source_path(core, slot.source()) else {
                            continue;
                        };
                        let needs_frames = slot_needs_frame_schedule(slot);
                        let has_fact = facts.get(&path).is_some_and(|entry| {
                            entry.source_digest().is_some()
                                && (!needs_frames || entry.frame_times().is_some())
                        });
                        if !has_fact {
                            let entry = wanted.entry(path).or_insert(false);
                            *entry |= needs_frames;
                        }
                    }
                    wanted.retain(|path, needs_frames| {
                        attempted.insert((path.clone(), *needs_frames))
                    });
                    if !wanted.is_empty() {
                        let results = self.probe_semantic_facts(scope, wanted, cancel).await?;
                        for result in results {
                            facts.insert(result.path.clone(), result.entry.clone());
                            collected.insert(result.path, result.entry);
                        }
                        continue;
                    }
                    let rendered_prompt = resolved
                        .provider_schema
                        .as_ref()
                        .map(|provider_schema| render_preview_prompt(&plan, provider_schema));
                    let translation = resolved.provider_schema.as_ref().and_then(|schema| {
                        self.planned_prompt_translation(core, &plan, schema)
                    });
                    let mut policy_diagnostics = Vec::new();
                    if let (Some(provider_schema), Some(rendered)) =
                        (&resolved.provider_schema, &rendered_prompt)
                    {
                        policy_diagnostics.extend(role_limit_diagnostics(
                            &plan,
                            provider_schema,
                            &resolved,
                        ));
                        policy_diagnostics.extend(prompt_policy_diagnostics(
                            core,
                            &plan,
                            provider_schema,
                            &resolved,
                            translation.as_ref().is_some_and(|translation| {
                                mode == CompileMode::Execution
                                    || translation.translator.is_valid()
                            }),
                            prompt_override,
                            rendered,
                        ));
                    }
                    if mode == CompileMode::Execution
                        && policy_diagnostics.iter().any(Diagnostic::has_error)
                    {
                        return Ok(PreparedSemanticGeneration::Invalid(policy_diagnostics));
                    }
                    let plan = plan.with_diagnostics(policy_diagnostics);
                    if mode == CompileMode::Preview {
                        let plan = plan.with_diagnostics(extra_diagnostics.iter().cloned());
                        let plan = match rendered_prompt {
                            Some(rendered_prompt) => plan.with_rendered_prompt(rendered_prompt),
                            None => plan,
                        };
                        let fingerprint = plan.fingerprint().to_owned();
                        return Ok(PreparedSemanticGeneration::Ready(
                            PreparedSemanticRequest::new(
                                node.clone(),
                                plan,
                                RenderInputs::new(Vec::new()),
                                fingerprint,
                                resolved.identity,
                                None,
                            ),
                        ));
                    }
                    let sources = match self
                        .build_semantic_media_sources(core, &plan, &facts, &resolved)
                        .await
                    {
                        Ok(sources) => sources,
                        Err(diagnostics) => {
                            return Ok(PreparedSemanticGeneration::Invalid(diagnostics));
                        }
                    };
                    let price_request = match &resolved.provider_schema {
                        Some(provider_schema) => {
                            match build_semantic_price_request(
                                provider_schema,
                                &plan,
                                &sources,
                                &collected,
                                &resolved,
                            ) {
                                Ok(price) => Some(price),
                                Err(diagnostics) => {
                                    return Ok(PreparedSemanticGeneration::Invalid(diagnostics));
                                }
                            }
                        }
                        None => None,
                    };
                    let render_inputs = RenderInputs::new(sources);
                    let fingerprint = plan.fingerprint().to_owned();
                    return Ok(PreparedSemanticGeneration::Ready(
                        PreparedSemanticRequest::new(
                            node.clone(),
                            plan,
                            render_inputs,
                            fingerprint,
                            resolved.identity,
                            price_request,
                        )
                        .with_translation(translation),
                    ));
                }
                _ => {
                    return Ok(PreparedSemanticGeneration::Invalid(vec![
                        resolved.diagnostic(
                            DiagnosticCode::MODEL_UNAVAILABLE,
                            Some("model"),
                            "a supported compile result",
                        ),
                    ]));
                }
            }
        }
        Ok(PreparedSemanticGeneration::Invalid(vec![
            resolved.diagnostic(
                DiagnosticCode::MODEL_UNAVAILABLE,
                Some("media"),
                "media facts for a required input",
            ),
        ]))
    }

    fn planned_prompt_translation(
        &self,
        core: &CoreSemanticSnapshot,
        plan: &CompilePlan,
        provider_schema: &ModelParameterSchema,
    ) -> Option<PromptTranslation> {
        let effective = provider_schema.effective_prompt_policy()?;
        let metadata = core.row(plan.node().as_str())?.generation_prompt_metadata();
        if !metadata.is_checked() {
            return None;
        }
        let translator = self.prompt_translator_for(
            Some(effective),
            metadata.keeps_language_for(&provider_schema.provider_id, &provider_schema.model),
        )?;
        let cleans_markers = cleans_omitted_markers(provider_schema, plan);
        Some(PromptTranslation {
            translator,
            effective,
            facts: prompt_policy_facts(core, plan, provider_schema),
            syntax: provider_schema.effective_prompt_slot_syntax(),
            english_anchors: plan
                .reference_texts()
                .iter()
                .filter(|reference| reference.is_english_anchor())
                .map(|reference| {
                    if cleans_markers {
                        clean_omitted_markers(reference.text())
                    } else {
                        reference.text().to_owned()
                    }
                })
                .filter(|anchor| !anchor.trim().is_empty())
                .collect(),
        })
    }

    async fn resolve_semantic_node_schema(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
    ) -> Result<Result<SemanticNodeSchema, Vec<Diagnostic>>, AppError> {
        self.resolve_semantic_node_schema_with_selection(scope, node, None)
            .await
    }

    async fn resolve_semantic_node_schema_with_selection(
        &self,
        scope: &SemanticRunScope,
        node: &NodeKey,
        selection: Option<(&str, &str)>,
    ) -> Result<Result<SemanticNodeSchema, Vec<Diagnostic>>, AppError> {
        let snapshot = scope.snapshot();
        let core = snapshot.core();
        let Some(row) = core.row_in_scope(node.scope(), node.id().as_str()) else {
            return Ok(Err(vec![semantic_node_missing(node.id())]));
        };
        if row.category() != project_model::SymbolCategory::GenerationNode {
            let diagnostic = Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                row.definition().clone(),
                row.revision().to_owned(),
            )
            .with_field("node")
            .with_expected("a generation node");
            return Ok(Err(vec![diagnostic]));
        }
        let Some(kind) = row.generation_kind() else {
            return Ok(Err(vec![semantic_node_missing(node.id())]));
        };
        let parameters = row.generation_params();
        let manifest = snapshot.manifest();
        let defaults = model_task(kind).and_then(|task| manifest.model_defaults().get(task));
        let explicit_provider = parameters.and_then(|parameters| parameters.provider());
        let explicit_model = parameters.and_then(|parameters| parameters.model());
        let (provider, model) = if let Some((provider, model)) = selection {
            if provider.trim().is_empty() || model.trim().is_empty() {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("a model pair for this generation type");
                return Ok(Err(vec![diagnostic]));
            }
            (provider.to_owned(), model.to_owned())
        } else {
            if explicit_provider.is_some() != explicit_model.is_some() {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("both provider and model on the node or both in the manifest");
                return Ok(Err(vec![diagnostic]));
            }
            let provider = explicit_provider
                .map(str::to_owned)
                .or_else(|| defaults.map(|selection| selection.provider().to_string()));
            let model = explicit_model
                .map(str::to_owned)
                .or_else(|| defaults.map(|selection| selection.model().to_string()));
            let (Some(provider), Some(model)) = (provider, model) else {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("a model pair for this generation type");
                return Ok(Err(vec![diagnostic]));
            };
            (provider, model)
        };
        let (provider_schema, identity, schema_digest) = if let Some(plugin) =
            self.0.ports.semantic_media_provider().cloned()
        {
            let descriptor = plugin.descriptor();
            if descriptor.id != provider {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("provider")
                .with_expected("a provider with the declared id");
                return Ok(Err(vec![diagnostic]));
            }
            if !descriptor.models.iter().any(|entry| entry.id == model) {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("a model declared by the provider");
                return Ok(Err(vec![diagnostic]));
            }
            let Some(provider_schema) = plugin.parameter_schema(&model) else {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("an explicit semantic parameter schema");
                return Ok(Err(vec![diagnostic]));
            };
            let connection_revision = provider_connection_revision(&descriptor, &provider_schema);
            let identity = SemanticProviderIdentity::new(
                provider.clone(),
                plugin.adapter_identity().to_owned(),
                connection_revision,
            );
            let schema_digest = provider_schema_digest(&provider_schema);
            (provider_schema, identity, schema_digest)
        } else {
            let snapshot = self.media_snapshot().await?;
            let Some(descriptor) = snapshot.descriptor(&provider) else {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("provider")
                .with_expected("an installed media provider");
                return Ok(Err(vec![diagnostic]));
            };
            if descriptor.id != provider {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("provider")
                .with_expected("a provider with the declared id");
                return Ok(Err(vec![diagnostic]));
            }
            if !descriptor.models.iter().any(|entry| entry.id == model) {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("a model declared by the provider");
                return Ok(Err(vec![diagnostic]));
            }
            if snapshot.pending.contains_key(&provider) {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("provider")
                .with_expected("a configured media provider connection");
                return Ok(Err(vec![diagnostic]));
            }
            let Some(provider_schema) = snapshot.schema(&provider, &model) else {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("model")
                .with_expected("an explicit semantic parameter schema");
                return Ok(Err(vec![diagnostic]));
            };
            let Some(resolved) = snapshot.identities.get(&provider) else {
                let diagnostic = Diagnostic::new(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Severity::Error,
                    row.definition().clone(),
                    row.revision().to_owned(),
                )
                .with_field("provider")
                .with_expected("an available media provider connection");
                return Ok(Err(vec![diagnostic]));
            };
            let identity = SemanticProviderIdentity::new(
                provider.clone(),
                resolved.adapter_identity.clone(),
                resolved.connection_revision.clone(),
            );
            let schema_digest = snapshot
                .schema_digest(&provider, &model)
                .unwrap_or_else(|| provider_schema_digest(&provider_schema));
            (provider_schema, identity, schema_digest)
        };
        let mut schema = match translate_model_schema(&provider_schema, kind) {
            Ok(schema) => schema,
            Err(issues) => {
                let diagnostics = issues
                    .iter()
                    .map(|issue| {
                        Diagnostic::new(
                            issue.code,
                            Severity::Error,
                            row.definition().clone(),
                            row.revision().to_owned(),
                        )
                        .with_field(issue.field.clone().unwrap_or_default())
                        .with_expected(issue.expected.clone())
                    })
                    .collect();
                return Ok(Err(diagnostics));
            }
        };
        schema = schema
            .with_catalog_version(catalog_version(&identity, &provider_schema))
            .with_provider_schema_digest(schema_digest);
        if kind == GenerationKind::Audio
            && let Some(mode) = parameters
                .and_then(|parameters| parameters.audio_mode())
                .and_then(AudioMode::parse)
        {
            schema = schema.with_mode(mode);
        }
        Ok(Ok(SemanticNodeSchema {
            schema,
            provider_schema: Some(provider_schema),
            identity,
            explicit_parameters: parameters
                .map(|parameters| parameters.attributes().keys().cloned().collect())
                .unwrap_or_default(),
            revision: row.revision().to_owned(),
            definition: row.definition().clone(),
        }))
    }

    async fn probe_semantic_facts(
        &self,
        scope: &SemanticRunScope,
        wanted: BTreeMap<String, bool>,
        cancel: &CancellationToken,
    ) -> Result<Vec<CollectedFact>, AppError> {
        let (workspace, root) = self.current_project()?;
        let mut items = wanted.into_iter().collect::<Vec<_>>();
        items.sort_by(|left, right| left.0.cmp(&right.0));
        items.truncate(MAX_FACT_PATHS);
        let watch_generation = scope.read_token().watch_generation();
        let snapshot_version = scope.read_token().snapshot_version();
        let workspace = workspace.clone();
        let root = root.clone();
        let cancel = cancel.clone();
        let results = futures::stream::iter(items.into_iter().map(|(path, frame_schedule)| {
            let workspace = workspace.clone();
            let root = root.clone();
            let cancel = cancel.clone();
            let handle = self.clone();
            let coordinator = Arc::clone(&self.0.media);
            async move {
                let key = (root.path().to_path_buf(), path.clone(), frame_schedule);
                let info = match WorkspacePath::parse(&path) {
                    Ok(workspace_path) => match workspace.stat(&workspace_path).await {
                        Ok(Some(info)) if info.entry_type() == EntryType::File => Some(info),
                        Ok(_) | Err(_) => None,
                    },
                    Err(_) => None,
                };
                if let Some(entry) = info
                    .as_ref()
                    .and_then(|info| coordinator.cached_fact(&key, info))
                {
                    return Ok(CollectedFact { path, entry });
                }
                let source = info
                    .as_ref()
                    .map(|info| MediaFactSource::new(&path, info, frame_schedule));
                let load = || {
                    handle.load_semantic_fact(
                        &workspace,
                        &root,
                        &path,
                        frame_schedule,
                        source.as_ref(),
                        &cancel,
                    )
                };
                let probe = coordinator.join_fact_probe(&key);
                let shared = probe.get_or_init(load).await.clone();
                coordinator.finish_fact_probe(&key, &probe);
                let entry = match shared {
                    Err(error)
                        if error.code().as_str() == "app.cancelled" && !cancel.is_cancelled() =>
                    {
                        load().await?
                    }
                    other => other?,
                };
                if let Some(info) = &info
                    && entry.error().is_none()
                {
                    coordinator.remember_fact(key, info, entry.clone());
                }
                Ok::<_, AppError>(CollectedFact { path, entry })
            }
        }))
        .buffer_unordered(MAX_FACT_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
        let semantic = self.semantic_project()?;
        let current = semantic.watch_generation();
        if semantic.epoch() != scope.epoch() || current != watch_generation {
            logging::debug!(
                previous = watch_generation,
                current,
                version = snapshot_version,
                "app.semantic_media_facts_discarded_after_a_watch_change"
            );
            return Err(app_error("project_model.stale_plan"));
        }
        let mut collected = Vec::new();
        for result in results {
            collected.push(result?);
        }
        Ok(collected)
    }

    async fn load_semantic_fact(
        &self,
        workspace: &Workspace,
        root: &WorkspaceRoot,
        path: &str,
        frame_schedule: bool,
        source: Option<&MediaFactSource>,
        cancel: &CancellationToken,
    ) -> Result<MediaFactEntry, AppError> {
        let backend = self.0.ports.semantic_media_facts().cloned();
        let source = source.filter(|_| backend.is_some());
        if let Some(source) = source
            && let Some(entry) = self.stored_media_fact(source).await
        {
            return Ok(entry);
        }
        let entry = probe_semantic_fact(workspace, root, backend, path, frame_schedule, cancel)
            .await?
            .entry;
        if let Some(source) = source {
            self.store_media_fact(source, &entry).await;
        }
        Ok(entry)
    }

    async fn stored_media_fact(&self, source: &MediaFactSource) -> Option<MediaFactEntry> {
        match self.playback_cache_read(&source.cache_key()?).await {
            Ok(bytes) => StoredMediaFact::decode(&bytes?, source),
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "app.semantic_media_fact_cache_read_failed"
                );
                None
            }
        }
    }

    async fn store_media_fact(&self, source: &MediaFactSource, entry: &MediaFactEntry) {
        let Some(key) = source.cache_key() else {
            return;
        };
        let Some(Ok(bytes)) =
            StoredMediaFact::new(source, entry).map(|stored| serde_json::to_vec(&stored))
        else {
            return;
        };
        if let Err(error) = self.playback_cache_write(&key, &bytes).await {
            logging::debug!(
                error.code = %error.code(),
                "app.semantic_media_fact_cache_write_failed"
            );
            return;
        }
        let writes = MEDIA_FACT_WRITES
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        if writes.is_multiple_of(MEDIA_FACT_EVICT_EVERY)
            && let Err(error) = self
                .playback_cache_evict(crate::playback::PLAYBACK_DISK_CACHE_BUDGET)
                .await
        {
            logging::debug!(
                error.code = %error.code(),
                "app.semantic_media_fact_cache_eviction_failed"
            );
        }
    }

    async fn build_semantic_media_sources(
        &self,
        core: &CoreSemanticSnapshot,
        plan: &CompilePlan,
        facts: &SemanticMediaFacts,
        resolved: &SemanticNodeSchema,
    ) -> Result<Vec<SemanticMediaSource>, Vec<Diagnostic>> {
        let mut sources = Vec::new();
        for slot in plan.slots() {
            let (path, selector, time_range, media_type) = match slot.source() {
                SlotSource::Media { path, selector } => {
                    let Some(entry) = facts.get(path) else {
                        return Err(vec![resolved.diagnostic(
                            DiagnosticCode::MODEL_UNAVAILABLE,
                            Some("media"),
                            "media facts for a required input",
                        )]);
                    };
                    let media_type = entry
                        .media_type()
                        .unwrap_or_else(|| media_type_for_path(path));
                    (path.clone(), *selector, None, media_type)
                }
                SlotSource::Marker { address } => {
                    let Ok(target) = Target::parse(address) else {
                        return Err(vec![resolved.diagnostic(
                            DiagnosticCode::INVALID_PARAMETER,
                            Some("inputs"),
                            "a resolvable time marker",
                        )]);
                    };
                    let Ok(marker) = resolve(core, &target) else {
                        return Err(vec![resolved.diagnostic(
                            DiagnosticCode::new("project_model.ref.marker_missing"),
                            Some("inputs"),
                            "a resolvable time marker",
                        )]);
                    };
                    let Some(media) = marker.media() else {
                        return Err(vec![resolved.diagnostic(
                            DiagnosticCode::new("project_model.ref.media_missing"),
                            Some("inputs"),
                            "an adopted media output for the marker",
                        )]);
                    };
                    let path = media.path().to_owned();
                    let Some(entry) = facts.get(&path) else {
                        return Err(vec![resolved.diagnostic(
                            DiagnosticCode::MODEL_UNAVAILABLE,
                            Some("media"),
                            "media facts for a required input",
                        )]);
                    };
                    let media_type = entry
                        .media_type()
                        .unwrap_or_else(|| media_type_for_path(&path));
                    let (selector, time_range) = match marker.marker_time() {
                        Some(MarkerTime::Point(point)) => (Some(SelectorValue::Time(*point)), None),
                        Some(MarkerTime::Interval { start, end }) => {
                            let Some(range) = SemanticMediaRange::new(start.get(), end.get())
                            else {
                                return Err(vec![resolved.diagnostic(
                                    DiagnosticCode::INVALID_PARAMETER,
                                    Some("inputs"),
                                    "a non-empty time interval",
                                )]);
                            };
                            (None, Some(range))
                        }
                        Some(_) | None => (None, None),
                    };
                    (path, selector, time_range, media_type)
                }
                SlotSource::PendingUpstream { .. } => {
                    return Err(vec![resolved.diagnostic(
                        DiagnosticCode::MODEL_UNAVAILABLE,
                        Some("media"),
                        "a media input for every provider slot",
                    )]);
                }
                _ => {
                    return Err(vec![resolved.diagnostic(
                        DiagnosticCode::MODEL_UNAVAILABLE,
                        Some("media"),
                        "a media input for every provider slot",
                    )]);
                }
            };
            let Some(entry) = facts.get(&path) else {
                return Err(vec![resolved.diagnostic(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Some("media"),
                    "media facts for a required input",
                )]);
            };
            let Some(digest) = entry.source_digest() else {
                return Err(vec![resolved.diagnostic(
                    DiagnosticCode::MODEL_UNAVAILABLE,
                    Some("media"),
                    "a content digest for a required input",
                )]);
            };
            let Ok(workspace_path) = WorkspacePath::parse(&path) else {
                return Err(vec![resolved.diagnostic(
                    DiagnosticCode::INVALID_PARAMETER,
                    Some("inputs"),
                    "a project-relative media path",
                )]);
            };
            let mut source = SemanticMediaSource::new(
                workspace_path,
                selector,
                providers_media_type(media_type),
            )
            .with_digest(digest);
            if let Some(time_range) = time_range {
                source = source.with_time_range(time_range);
            }
            sources.push(source);
        }
        Ok(sources)
    }

    pub async fn materialize_semantic_request(
        &self,
        scope: &SemanticRunScope,
        ready: &PreparedSemanticRequest,
        cancel: &CancellationToken,
    ) -> Result<SemanticProviderRequest, AppError> {
        let app = self.clone();
        let scope = scope.clone();
        let ready = ready.clone();
        let cancel = cancel.clone();
        self.on_runtime(async move {
            app.materialize_semantic_request_inner(&scope, &ready, &cancel)
                .await
        })
        .await
    }

    async fn materialize_semantic_request_inner(
        &self,
        scope: &SemanticRunScope,
        ready: &PreparedSemanticRequest,
        cancel: &CancellationToken,
    ) -> Result<SemanticProviderRequest, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        self.ensure_semantic_scope_current(scope)?;
        let plan = ready.plan();
        let provider = ready.provider();
        let model = plan.params().get("model").unwrap_or_default();
        let provider_schema = if let Some(plugin) = self.0.ports.semantic_media_provider().cloned()
        {
            let descriptor = plugin.descriptor();
            if descriptor.id != provider.provider_id() {
                return Err(app_error("model_unavailable"));
            }
            let Some(provider_schema) = plugin.parameter_schema(model) else {
                return Err(app_error("model_unavailable"));
            };
            provider_schema
        } else {
            let snapshot = self.media_snapshot().await?;
            let Some(descriptor) = snapshot.descriptor(provider.provider_id()) else {
                return Err(app_error("model_unavailable"));
            };
            if descriptor.id != provider.provider_id() {
                return Err(app_error("model_unavailable"));
            }
            let Some(provider_schema) = snapshot.schema(provider.provider_id(), model) else {
                return Err(app_error("model_unavailable"));
            };
            provider_schema
        };
        if plan.slots().len() != ready.render_inputs().media_sources().len() {
            return Err(app_error("required_slot_unavailable"));
        }
        let (workspace, root) = self.current_project()?;
        let mut attachments = Vec::new();
        for (slot, source) in plan
            .slots()
            .iter()
            .zip(ready.render_inputs().media_sources())
        {
            let input = materialize_semantic_media_input(
                &workspace,
                &root,
                &self.0.ports,
                source,
                slot,
                MAX_FRAME_EDGE,
                cancel,
            )
            .await?;
            attachments.push(providers::PromptAttachment::new(
                provider_reference_role(slot.role()),
                input,
            ));
        }
        let mut parts = Vec::new();
        for part in plan.prompt() {
            match part {
                PromptPart::Text(text) => {
                    parts.push(providers::PromptPart::text(text.clone()));
                }
                PromptPart::Slot(index) => {
                    parts.push(providers::PromptPart::slot(*index));
                }
                _ => {}
            }
        }
        let explicit_parameters = explicit_parameter_names(scope, ready.node_key());
        let mut neutral =
            providers::NeutralRequest::new().with_creative(creative_values(plan.params()));
        for (name, value) in
            parameter_overrides(plan.params(), &provider_schema, &explicit_parameters)
        {
            neutral = neutral.with_override(name, value);
        }
        for part in parts {
            neutral = neutral.with_part(part);
        }
        for attachment in attachments {
            neutral = neutral.with_attachment(attachment);
        }
        let model = plan.params().get("model").unwrap_or_default().to_owned();
        let selection = MediaSelection::new(provider.provider_id().to_owned(), model);
        let mut rendered = providers::render_generation(&provider_schema, selection, neutral)
            .map_err(|failure| {
                failure
                    .diagnostics()
                    .first()
                    .map(schema_failure)
                    .unwrap_or_else(|| app_error("model_unavailable"))
            })?;
        if cleans_omitted_markers(&provider_schema, plan) {
            match &mut rendered.request {
                providers::MediaRequest::Image(request) => {
                    request.prompt = clean_omitted_markers(&request.prompt);
                }
                providers::MediaRequest::Video(request) => {
                    request.prompt = clean_omitted_markers(&request.prompt);
                }
                _ => {}
            }
        }
        Ok(SemanticProviderRequest {
            request: rendered.request,
            identity: ready.provider().clone(),
        })
    }
}

fn records(requests: Vec<project_model::MediaFactRequest>) -> Vec<FactRequestRecord> {
    requests
        .into_iter()
        .map(|request| FactRequestRecord {
            path: request.path().to_owned(),
            frame_schedule: request.category() == MediaFactCategory::FrameSchedule,
        })
        .collect()
}

struct FactRequestRecord {
    path: String,
    frame_schedule: bool,
}

async fn probe_semantic_fact(
    workspace: &Workspace,
    root: &WorkspaceRoot,
    backend: Option<Arc<dyn media::contracts::MediaFactsBackend>>,
    path: &str,
    frame_schedule: bool,
    cancel: &CancellationToken,
) -> Result<CollectedFact, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let Ok(workspace_path) = WorkspacePath::parse(path) else {
        return Ok(CollectedFact {
            path: path.to_owned(),
            entry: MediaFactEntry::new().with_error(MediaFactError::Unreadable),
        });
    };
    let fallback_type = media_type_for_path(path);
    let digest_before = match workspace.digest_file(&workspace_path, cancel).await {
        Ok(digest) => Some(digest),
        Err(workspace::WorkspaceError::NotFound) => None,
        Err(workspace::WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(error) => {
            logging::debug!(
                error.code = %AppError::from(error).code(),
                "app.semantic_media_digest_failed"
            );
            return Ok(CollectedFact {
                path: path.to_owned(),
                entry: MediaFactEntry::new()
                    .with_media_type(fallback_type)
                    .with_error(MediaFactError::Unreadable),
            });
        }
    };
    let Some(digest_before) = digest_before else {
        return Ok(CollectedFact {
            path: path.to_owned(),
            entry: MediaFactEntry::new()
                .with_media_type(fallback_type)
                .with_error(MediaFactError::Missing),
        });
    };
    let absolute = absolute_path(root.path(), &workspace_path);
    let probed = match backend {
        Some(backend) => {
            let mut request = MediaProbeRequest::new(absolute, digest_before.blake3());
            if frame_schedule {
                request = request.with_requirements(FactRequirements::new().with_frame_schedule());
            }
            let cancel = cancel.clone();
            tokio::task::spawn_blocking(move || backend.probe_facts(&request, &cancel))
                .await
                .map_err(join_error)?
        }
        None => Ok(ProbedMediaFacts::new()),
    };
    let digest_after = workspace.digest_file(&workspace_path, cancel).await;
    let digest_after = match digest_after {
        Ok(digest) => digest,
        Err(workspace::WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(workspace::WorkspaceError::NotFound) => {
            return Err(app_error("project_model.stale_plan"));
        }
        Err(_) => return Err(app_error("project_model.stale_plan")),
    };
    if digest_before.blake3() != digest_after.blake3() {
        return Err(app_error("project_model.stale_plan"));
    }
    let digest = digest_after.blake3().to_owned();
    let entry = match probed {
        Ok(facts) => media_fact_entry(&facts, &digest, fallback_type),
        Err(media::playback::PlaybackError::Cancelled) => {
            return Err(app_error("app.cancelled"));
        }
        Err(error) => fallback_fact_entry(&digest, digest_after.size(), fallback_type)
            .with_error(fact_error(&error)),
    };
    Ok(CollectedFact {
        path: path.to_owned(),
        entry,
    })
}

fn schema_diagnostic_expected(diagnostic: &SchemaDiagnostic) -> Option<String> {
    if diagnostic.code == SchemaDiagnosticCode::InvalidValue
        || diagnostic.code == SchemaDiagnosticCode::InvalidDefault
    {
        return diagnostic.expected_text();
    }
    (!diagnostic.location.is_empty()).then(|| diagnostic.location.clone())
}

fn schema_diagnostic_to_plan(
    diagnostic: &SchemaDiagnostic,
    resolved: &SemanticNodeSchema,
) -> Diagnostic {
    let code = if diagnostic.code == SchemaDiagnosticCode::InvalidValue
        && is_creative_parameter(&diagnostic.parameter)
        && !resolved.explicit_parameters.contains(&diagnostic.parameter)
    {
        DiagnosticCode::INVALID_CREATIVE_DEFAULT
    } else {
        DiagnosticCode::new(diagnostic.code.as_str())
    };
    let mut converted = Diagnostic::new(
        code,
        Severity::Error,
        resolved.definition.clone(),
        resolved.revision.clone(),
    );
    if !diagnostic.parameter.is_empty() {
        converted = converted.with_field(diagnostic.parameter.clone());
    }
    if let Some(label) = diagnostic.label.as_deref() {
        converted = converted.with_label(label);
    }
    if let Some(value) = diagnostic.value.as_deref() {
        converted = converted.with_value(value);
    }
    if !diagnostic.allowed_values.is_empty() {
        converted = converted.with_allowed_values(diagnostic.allowed_values.iter().cloned());
    }
    if let Some(expected) = schema_diagnostic_expected(diagnostic) {
        converted = converted.with_expected(expected);
    }
    converted
}

fn build_semantic_price_request(
    provider_schema: &ModelParameterSchema,
    plan: &CompilePlan,
    sources: &[SemanticMediaSource],
    facts: &BTreeMap<String, MediaFactEntry>,
    resolved: &SemanticNodeSchema,
) -> Result<PriceRequest, Vec<Diagnostic>> {
    let Some(kind) = generation_kind_for_provider_media(provider_schema.media_type) else {
        return Err(vec![resolved.diagnostic(
            DiagnosticCode::MODEL_UNAVAILABLE,
            Some("model"),
            "a model declared for image, video or audio generation",
        )]);
    };
    let schema = translate_model_schema(provider_schema, kind).map_err(|issues| {
        issues
            .iter()
            .map(|issue| {
                resolved.diagnostic(issue.code, issue.field.as_deref(), issue.expected.clone())
            })
            .collect::<Vec<_>>()
    })?;
    let parameters = provider_schema.resolve(
        &creative_values(plan.params()),
        &parameter_overrides(
            plan.params(),
            provider_schema,
            &resolved.explicit_parameters,
        ),
    );
    if !parameters.diagnostics.is_empty() {
        return Err(parameters
            .diagnostics
            .iter()
            .map(|diagnostic| schema_diagnostic_to_plan(diagnostic, resolved))
            .collect());
    }
    let mut price = PriceRequest::new(schema.provider(), schema.model());
    price.kind = Some(provider_schema.media_type);
    price.parameters = parameters.values;
    for (slot, source) in plan.slots().iter().zip(sources) {
        let path = source.path().as_str();
        let entry = facts.get(path);
        let (width, height) = entry.map(width_and_height).unwrap_or((None, None));
        let materializes_frame = slot_materializes_frame(slot.transform());
        let mut reference = PriceReference::default();
        reference.mime_type = if materializes_frame {
            "image/png".to_owned()
        } else {
            mime_type(source.path()).to_owned()
        };
        reference.size_bytes = entry.and_then(MediaFactEntry::size).unwrap_or(0);
        reference.width = width;
        reference.height = height;
        reference.duration = entry.and_then(duration_seconds);
        reference.frame_rate = entry.and_then(frame_rate);
        price
            .references
            .entry(slot.role().as_str().to_owned())
            .or_default()
            .push(reference);
    }
    Ok(price)
}

async fn materialize_semantic_media_input(
    workspace: &Workspace,
    root: &WorkspaceRoot,
    ports: &PlatformPorts,
    source: &SemanticMediaSource,
    slot: &project_model::BoundSlot,
    max_frame_edge: u32,
    cancel: &CancellationToken,
) -> Result<MediaInput, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    if let Some(range) = source.time_range() {
        return materialize_semantic_clip(
            workspace,
            root,
            ports.semantic_media_facts().cloned(),
            ports.semantic_clip_materializer().cloned(),
            source,
            range,
            cancel,
        )
        .await;
    }
    let path = source.path();
    match slot.transform() {
        SlotTransform::Whole => {
            let content = workspace
                .read_limited(path, MAX_MATERIALIZED_MEDIA_BYTES, cancel)
                .await?;
            let (bytes, _) = content.into_parts();
            verify_materialized_digest(source, &bytes)?;
            Ok(MediaInput::bytes(mime_type(path), bytes))
        }
        SlotTransform::FirstFrame
        | SlotTransform::LastFrame
        | SlotTransform::Frame
        | SlotTransform::Time
        | SlotTransform::Ratio => {
            let Some(backend) = ports.semantic_media_facts() else {
                return Err(app_error("media.capability_unavailable"));
            };
            verify_source_digest(workspace, source, cancel).await?;
            let Some(digest) = source.digest() else {
                return Err(app_error("project_model.stale_plan"));
            };
            let (absolute, facts) = probe_frame_facts(backend, root, path, digest, cancel).await?;
            let selector = frame_selector(source.selector(), slot.transform())?;
            let location = facts
                .select_frame(selector)
                .map_err(|_| app_error("project_model.ref.selector_out_of_bounds"))?;
            let bytes = extract_probed_frame_png(
                backend,
                absolute,
                digest,
                location,
                max_frame_edge,
                cancel,
            )
            .await?;
            Ok(MediaInput::bytes("image/png", bytes))
        }
        SlotTransform::Range => Err(app_error("media.clip_invalid_input")),
        _ => Err(app_error("media.capability_unavailable")),
    }
}

async fn materialize_semantic_clip(
    workspace: &Workspace,
    root: &WorkspaceRoot,
    backend: Option<Arc<dyn media::contracts::MediaFactsBackend>>,
    clip_materializer: Option<Arc<dyn ClipMaterializer>>,
    source: &SemanticMediaSource,
    range: SemanticMediaRange,
    cancel: &CancellationToken,
) -> Result<MediaInput, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let Some(clip_materializer) = clip_materializer else {
        return Err(app_error("media.clip_unavailable"));
    };
    verify_source_digest(workspace, source, cancel).await?;
    let Some(digest) = source.digest() else {
        return Err(app_error("project_model.stale_plan"));
    };
    let media_range = MediaTimeRange::new(
        Duration::from_millis(range.start_milliseconds()),
        Duration::from_millis(range.end_milliseconds()),
    )
    .map_err(|_| app_error("media.clip_invalid_input"))?;
    let absolute = absolute_path(root.path(), source.path());
    let request = match source.media_type() {
        providers::MediaType::Video => {
            let Some(backend) = backend else {
                return Err(app_error("media.capability_unavailable"));
            };
            let (_, facts) =
                probe_frame_facts(&backend, root, source.path(), digest, cancel).await?;
            ClipMaterializationRequest::video(&facts, absolute, digest, media_range)
                .map_err(|_| app_error("project_model.ref.selector_out_of_bounds"))?
        }
        providers::MediaType::Audio => {
            ClipMaterializationRequest::audio(absolute, digest, media_range)
        }
        _ => return Err(app_error("media.clip_unavailable")),
    };
    let materialized = {
        let cancel = cancel.clone();
        tokio::task::spawn_blocking(move || clip_materializer.materialize_clip(&request, &cancel))
            .await
            .map_err(join_error)?
    };
    let clip = materialized.map_err(|error| AppError::new(error.code()))?;
    let mime_type = clip.mime_type().to_owned();
    Ok(MediaInput::bytes(mime_type, clip.into_bytes()))
}

async fn probe_frame_facts(
    backend: &Arc<dyn media::contracts::MediaFactsBackend>,
    root: &WorkspaceRoot,
    path: &WorkspacePath,
    digest: &str,
    cancel: &CancellationToken,
) -> Result<(PathBuf, ProbedMediaFacts), AppError> {
    let absolute = absolute_path(root.path(), path);
    let request = MediaProbeRequest::new(absolute.clone(), digest)
        .with_requirements(FactRequirements::new().with_frame_schedule());
    let probe = {
        let backend = Arc::clone(backend);
        let cancel = cancel.clone();
        tokio::task::spawn_blocking(move || backend.probe_facts(&request, &cancel))
            .await
            .map_err(join_error)?
    };
    let facts = probe.map_err(playback_error)?;
    Ok((absolute, facts))
}

pub(crate) async fn probe_reference_video_facts(
    handle: &AppHandle,
    root: &WorkspaceRoot,
    path: &WorkspacePath,
    digest: &str,
    cancel: &CancellationToken,
) -> Result<ProbedMediaFacts, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let Some(backend) = handle.0.ports.semantic_media_facts().cloned() else {
        return Err(app_error("media.capability_unavailable"));
    };
    let (_, facts) = probe_frame_facts(&backend, root, path, digest, cancel).await?;
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    Ok(facts)
}

pub(crate) fn select_reference_video_frame(
    selector: Option<SelectorValue>,
    facts: &ProbedMediaFacts,
) -> Result<FrameLocation, AppError> {
    let selector = selector.ok_or_else(|| app_error("project_model.ref.selector_required"))?;
    let frame_selector = frame_selector(Some(selector), SlotTransform::Whole)?;
    facts
        .select_frame(frame_selector)
        .map_err(|_| app_error("project_model.ref.selector_out_of_bounds"))
}

pub(crate) async fn extract_reference_video_frame(
    handle: &AppHandle,
    root: &WorkspaceRoot,
    path: &WorkspacePath,
    digest: &str,
    location: FrameLocation,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    extract_reference_video_frame_within(
        handle,
        root,
        path,
        digest,
        location,
        LANGUAGE_MODEL_FRAME_EDGE,
        cancel,
    )
    .await
}

pub(crate) async fn extract_reference_video_frame_within(
    handle: &AppHandle,
    root: &WorkspaceRoot,
    path: &WorkspacePath,
    digest: &str,
    location: FrameLocation,
    max_edge: u32,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let Some(backend) = handle.0.ports.semantic_media_facts().cloned() else {
        return Err(app_error("media.capability_unavailable"));
    };
    let absolute = absolute_path(root.path(), path);
    let bytes = extract_probed_frame_png(
        &backend,
        absolute,
        digest,
        location,
        max_edge,
        cancel,
    )
    .await?;
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReferenceCrop {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl ReferenceCrop {
    pub(crate) fn new(x: f64, y: f64, w: f64, h: f64) -> Option<Self> {
        let inside = |start: f64, size: f64| {
            (0.0..=1.0).contains(&start)
                && size > 0.0
                && start + size <= 1.0 + REFERENCE_CROP_TOLERANCE
        };
        (inside(x, w) && inside(y, h)).then_some(Self { x, y, w, h })
    }

    pub(crate) fn rectangle(&self) -> [f64; 4] {
        [self.x, self.y, self.w, self.h]
    }

    fn pixels(&self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let axis = |start: f64, size: f64, length: u32| {
            let last = length.saturating_sub(1);
            let first_pixel = ((start * f64::from(length)).round() as u32).min(last);
            let end_pixel = (((start + size) * f64::from(length)).round() as u32)
                .clamp(first_pixel.saturating_add(1), length.max(1));
            (first_pixel, end_pixel - first_pixel)
        };
        let (left, crop_width) = axis(self.x, self.w, width);
        let (top, crop_height) = axis(self.y, self.h, height);
        (left, top, crop_width, crop_height)
    }
}

pub(crate) struct CroppedReferenceImage {
    pub(crate) png: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

pub(crate) async fn crop_reference_image(
    bytes: Vec<u8>,
    crop: ReferenceCrop,
) -> Result<CroppedReferenceImage, AppError> {
    tokio::task::spawn_blocking(move || crop_image_bytes(&bytes, crop))
        .await
        .map_err(join_error)?
        .map_err(|_| app_error("media.decode_failed"))
}

fn crop_image_bytes(
    bytes: &[u8],
    crop: ReferenceCrop,
) -> Result<CroppedReferenceImage, image::ImageError> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()?;
    if decoder.total_bytes() > MAX_CROP_DECODED_BYTES {
        return Err(image::ImageError::Limits(
            image::error::LimitError::from_kind(image::error::LimitErrorKind::InsufficientMemory),
        ));
    }
    let orientation = decoder.orientation()?;
    let mut decoded = DynamicImage::from_decoder(decoder)?;
    decoded.apply_orientation(orientation);
    let (left, top, width, height) = crop.pixels(decoded.width(), decoded.height());
    let mut cropped = decoded.crop_imm(left, top, width, height);
    if width > LANGUAGE_MODEL_FRAME_EDGE || height > LANGUAGE_MODEL_FRAME_EDGE {
        cropped = cropped.resize(
            LANGUAGE_MODEL_FRAME_EDGE,
            LANGUAGE_MODEL_FRAME_EDGE,
            FilterType::Lanczos3,
        );
    }
    let mut png = Cursor::new(Vec::new());
    cropped.write_to(&mut png, ImageFormat::Png)?;
    Ok(CroppedReferenceImage {
        width: cropped.width(),
        height: cropped.height(),
        png: png.into_inner(),
    })
}

async fn extract_probed_frame_png(
    backend: &Arc<dyn media::contracts::MediaFactsBackend>,
    absolute: PathBuf,
    digest: &str,
    location: FrameLocation,
    max_edge: u32,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    let extraction =
        FrameExtractionRequest::new(absolute, digest, location, PixelSize(max_edge, max_edge))
            .map_err(playback_error)?;
    let encoded = {
        let backend = Arc::clone(backend);
        let cancel = cancel.clone();
        tokio::task::spawn_blocking(move || {
            let extracted = backend.extract_frame(&extraction, &cancel)?;
            let (_, _, frame) = extracted.into_parts();
            frame.encode_png()
        })
        .await
        .map_err(join_error)?
    };
    encoded.map_err(playback_error)
}

async fn verify_source_digest(
    workspace: &Workspace,
    source: &SemanticMediaSource,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let Some(expected) = source.digest() else {
        return Err(app_error("project_model.stale_plan"));
    };
    let digest = workspace.digest_file(source.path(), cancel).await?;
    if digest.blake3() == expected {
        Ok(())
    } else {
        Err(app_error("project_model.stale_plan"))
    }
}

fn verify_materialized_digest(source: &SemanticMediaSource, bytes: &[u8]) -> Result<(), AppError> {
    let Some(expected) = source.digest() else {
        return Err(app_error("project_model.stale_plan"));
    };
    let actual = blake3::hash(bytes).to_hex().to_string();
    if actual == expected {
        Ok(())
    } else {
        Err(app_error("project_model.stale_plan"))
    }
}

fn frame_selector(
    selector: Option<SelectorValue>,
    transform: SlotTransform,
) -> Result<FrameSelector, AppError> {
    match (selector, transform) {
        (Some(SelectorValue::Frame(index)), _) => Ok(FrameSelector::Index(index.get())),
        (Some(SelectorValue::Time(time)), _) => {
            Ok(FrameSelector::At(Duration::from_millis(time.get())))
        }
        (Some(SelectorValue::Ratio(ratio)), _) => {
            let basis_points = u16::try_from(ratio.get())
                .map_err(|_| app_error("project_model.ref.selector_out_of_bounds"))?;
            Ok(FrameSelector::Ratio { basis_points })
        }
        (Some(SelectorValue::Image), _) => Ok(FrameSelector::First),
        (_, SlotTransform::FirstFrame) | (Some(SelectorValue::First), _) => {
            Ok(FrameSelector::First)
        }
        (_, SlotTransform::LastFrame) | (Some(SelectorValue::Last), _) => Ok(FrameSelector::Last),
        (
            Some(
                SelectorValue::Name
                | SelectorValue::Summary
                | SelectorValue::Desc
                | SelectorValue::Anchor
                | SelectorValue::Output
                | SelectorValue::Unknown,
            )
            | None,
            _,
        ) => Err(app_error("project_model.ref.selector_out_of_bounds")),
        (Some(_), _) => Err(app_error("project_model.ref.selector_out_of_bounds")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LANGUAGE_MODEL_FRAME_EDGE, MEDIA_FACT_DECODER_VERSION, MediaFactSource, ReferenceCrop,
        SemanticModelSchema, StoredMediaFact, clean_omitted_markers, crop_image_bytes,
        explicit_creative_override, omits_visual_markers,
        provider_schema_digest, select_reference_video_frame, translate_model_schema,
    };

    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use media::contracts::{
        FakeMediaFactsBackend, FrameSchedule, MediaFacts as ContractMediaFacts, MediaType as ContractMediaType,
    };
    use media::playback::PixelSize;
    use project_model::{
        FrameIndex, GenerationKind, MediaFactEntry, MediaFactError,
        MediaType as SemanticMediaType, RatioBasisPoints, SelectorValue, TimeMilliseconds,
    };
    use providers::{
        CreativeField, ExclusiveRolePair, InputRoleSpec, MediaType, ModelParameterSchema,
        ParameterSpec, ParameterValueType, PromptLanguage, PromptPolicy, PromptSlotSyntax,
        ReferenceExpansion, ReferenceRole, ServerRewrite, VideoPromptFormat,
    };
    use serde_json::{Map, Value};
    use types::CancellationToken;

    use crate::{App, AppConfig, NewSemanticProject, PlatformPorts, ProjectLocation};

    fn media_fact_source() -> MediaFactSource {
        MediaFactSource {
            decoder_version: MEDIA_FACT_DECODER_VERSION,
            path: "media/imports/clip.mp4".to_owned(),
            size: 4096,
            modified: SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_123),
            frame_schedule: true,
        }
    }

    fn video_fact_entry() -> MediaFactEntry {
        MediaFactEntry::new()
            .with_media_type(SemanticMediaType::Video)
            .with_source_digest("a".repeat(64))
            .with_size(4096)
            .with_dimensions(1920, 1080)
            .with_duration(TimeMilliseconds::new(1200))
            .with_frame_times(vec![TimeMilliseconds::new(0), TimeMilliseconds::new(40)])
    }

    #[test]
    fn stored_media_facts_round_trip_and_reject_damaged_records() {
        let source = media_fact_source();
        let entry = video_fact_entry();
        let stored = StoredMediaFact::new(&source, &entry).expect("stored fact");
        let bytes = serde_json::to_vec(&stored).expect("encode");
        assert_eq!(StoredMediaFact::decode(&bytes, &source), Some(entry));

        assert_eq!(StoredMediaFact::decode(b"", &source), None);
        assert_eq!(
            StoredMediaFact::decode(&bytes[..bytes.len() / 2], &source),
            None
        );
        for (field, damaged) in [("source_digest", "short"), ("media_type", "hologram")] {
            let mut value: Value = serde_json::from_slice(&bytes).expect("decode");
            value[field] = Value::String(damaged.to_owned());
            let damaged = serde_json::to_vec(&value).expect("encode damaged");
            assert_eq!(StoredMediaFact::decode(&damaged, &source), None, "{field}");
        }

        let failed = MediaFactEntry::new()
            .with_media_type(SemanticMediaType::Video)
            .with_source_digest("a".repeat(64))
            .with_error(MediaFactError::Unreadable);
        assert!(StoredMediaFact::new(&source, &failed).is_none());
    }

    #[test]
    fn stored_media_facts_are_keyed_by_every_source_property() {
        let source = media_fact_source();
        let key = source.cache_key().expect("key");
        assert_eq!(key.len(), 18);
        assert!(key.starts_with("m1"));
        assert!(
            key.chars()
                .all(|character| character.is_ascii_digit() || character.is_ascii_lowercase())
        );
        let stored =
            StoredMediaFact::new(&source, &video_fact_entry()).expect("stored fact");
        let bytes = serde_json::to_vec(&stored).expect("encode");
        let changed = [
            MediaFactSource {
                decoder_version: MEDIA_FACT_DECODER_VERSION + 1,
                ..source.clone()
            },
            MediaFactSource {
                path: "media/imports/other.mp4".to_owned(),
                ..source.clone()
            },
            MediaFactSource {
                size: source.size + 1,
                ..source.clone()
            },
            MediaFactSource {
                modified: source.modified + Duration::from_millis(1),
                ..source.clone()
            },
            MediaFactSource {
                frame_schedule: false,
                ..source.clone()
            },
        ];
        for changed in changed {
            assert_ne!(changed.cache_key().expect("changed key"), key);
            assert_eq!(StoredMediaFact::decode(&bytes, &changed), None);
        }
    }

    async fn probe_in_new_session(
        temp: &Path,
        directory: &Path,
    ) -> (MediaFactEntry, usize, PathBuf) {
        let backend = Arc::new(FakeMediaFactsBackend::new());
        let config = AppConfig::new(
            temp.join("data"),
            temp.join("installation"),
            logging::LogConfig::new(temp.join("logs"), "test").with_stderr(false),
        )
        .with_lock_directory(temp.join("locks"))
        .with_runtime(tokio::runtime::Handle::current());
        let ports = PlatformPorts::default().with_semantic_media_facts(
            Arc::clone(&backend) as Arc<dyn media::contracts::MediaFactsBackend>
        );
        let mut app = App::start(config, ports).await.expect("app");
        let handle = app.handle();
        if directory.exists() {
            handle
                .open_project(ProjectLocation::new(directory.to_path_buf()))
                .await
                .expect("open project");
        } else {
            std::fs::create_dir_all(directory).expect("project directory");
            handle
                .create_semantic_project(NewSemanticProject::new(directory.to_path_buf(), "Facts"))
                .await
                .expect("create project");
            std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
            std::fs::write(directory.join(CLIP), b"first clip").expect("write clip");
        }
        let (_, root) = handle.current_project().expect("project");
        backend.set_facts(
            root.path().join(CLIP),
            ContractMediaFacts::new()
                .with_media_type(ContractMediaType::Video)
                .with_duration(Duration::from_millis(1200))
                .with_dimensions(PixelSize(640, 360)),
        );
        let mut attempts = 0;
        let mut results = loop {
            let scope = handle.capture_semantic_run_scope().expect("scope");
            let wanted = BTreeMap::from([(CLIP.to_owned(), false)]);
            match handle
                .probe_semantic_facts(&scope, wanted, &CancellationToken::new())
                .await
            {
                Ok(results) => break results,
                Err(error) => {
                    assert_eq!(error.code().as_str(), "project_model.stale_plan");
                    attempts += 1;
                    assert!(attempts < 100, "watch changes never settled");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        };
        let entry = results.pop().expect("collected fact").entry;
        let cache = handle.playback_cache_directory().expect("cache directory");
        app.shutdown().await.expect("shutdown");
        (entry, backend.fact_requests().len(), cache)
    }

    const CLIP: &str = "media/imports/clip.mp4";

    #[tokio::test]
    async fn media_facts_survive_restarts_until_the_cache_or_the_source_changes() {
        let temp = tempfile::tempdir().expect("temp");
        for name in ["data", "installation"] {
            std::fs::create_dir_all(temp.path().join(name)).expect("directory");
        }
        let directory = temp.path().join("project");

        let (first, probes, cache) = probe_in_new_session(temp.path(), &directory).await;
        assert_eq!(probes, 1);
        let digest = blake3::hash(b"first clip").to_hex().to_string();
        assert_eq!(first.source_digest(), Some(digest.as_str()));

        let (warm, probes, _) = probe_in_new_session(temp.path(), &directory).await;
        assert_eq!(probes, 0, "a restart reuses the stored facts");
        assert_eq!(warm, first);

        let mut damaged = 0;
        for file in std::fs::read_dir(&cache).expect("cache entries") {
            let file = file.expect("cache entry");
            if file.file_name().to_string_lossy().starts_with("m1") {
                std::fs::write(file.path(), b"{\"source\":").expect("damage entry");
                damaged += 1;
            }
        }
        assert_eq!(damaged, 1);
        let (repaired, probes, _) = probe_in_new_session(temp.path(), &directory).await;
        assert_eq!(probes, 1, "damaged facts are probed again");
        assert_eq!(repaired, first);

        std::fs::write(directory.join(CLIP), b"a longer second clip").expect("replace clip");
        let (replaced, probes, _) = probe_in_new_session(temp.path(), &directory).await;
        assert_eq!(probes, 1, "a changed source is probed again");
        assert_ne!(replaced.source_digest(), first.source_digest());
    }

    fn resolution_schema(provider: &str, creative: Option<CreativeField>) -> ModelParameterSchema {
        let parameter = ParameterSpec::new(
            "resolution",
            ParameterValueType::Enumeration {
                values: vec![Value::String("2K".to_owned())],
            },
        );
        let parameter = match creative {
            Some(field) => parameter.with_creative(field),
            None => parameter,
        };
        ModelParameterSchema::new(provider, "model", "family", MediaType::Video)
            .with_parameter(parameter)
    }

    #[test]
    fn reference_crops_keep_source_pixels_and_shrink_only_oversized_regions() {
        let source = RgbImage::from_fn(4096, 200, |x, _| {
            if x < 1024 {
                Rgb([255, 0, 0])
            } else {
                Rgb([0, 0, 255])
            }
        });
        let mut encoded = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(source)
            .write_to(&mut encoded, ImageFormat::Png)
            .expect("source PNG");
        let encoded = encoded.into_inner();

        let small = ReferenceCrop::new(0.25, 0.5, 0.25, 0.5).expect("small crop");
        let small = crop_image_bytes(&encoded, small).expect("small crop image");
        assert_eq!((small.width, small.height), (1024, 100));
        let pixels = image::load_from_memory(&small.png)
            .expect("cropped PNG")
            .into_rgb8();
        assert!(pixels.pixels().all(|pixel| *pixel == Rgb([0, 0, 255])));

        let wide = ReferenceCrop::new(0.0, 0.0, 1.0, 1.0).expect("full crop");
        let wide = crop_image_bytes(&encoded, wide).expect("full crop image");
        assert_eq!((wide.width, wide.height), (LANGUAGE_MODEL_FRAME_EDGE, 50));

        let sliver = ReferenceCrop::new(1.0 - 1e-7, 1.0 - 1e-7, 1e-7, 1e-7).expect("sliver");
        assert_eq!(sliver.pixels(4096, 200), (4095, 199, 1, 1));
        assert!(crop_image_bytes(b"not an image", sliver).is_err());
    }

    #[test]
    fn explicit_plain_creative_parameters_override_provider_defaults() {
        let plain = resolution_schema("minimax", None);
        let creative = resolution_schema("volcengine", Some(CreativeField::Resolution));
        let explicit = BTreeSet::from(["resolution".to_owned()]);
        let omitted = BTreeSet::new();
        assert!(explicit_creative_override("resolution", &plain, &explicit));
        assert!(!explicit_creative_override("resolution", &plain, &omitted));
        assert!(!explicit_creative_override(
            "resolution",
            &creative,
            &explicit
        ));
    }

    fn digest_schema(reverse: bool) -> ModelParameterSchema {
        let mut enumeration_values = vec![
            Value::String("high".to_owned()),
            Value::String("low".to_owned()),
        ];
        let mut default_object = Map::new();
        if reverse {
            default_object.insert("b".to_owned(), Value::from(2));
            default_object.insert("a".to_owned(), Value::from(1));
        } else {
            default_object.insert("a".to_owned(), Value::from(1));
            default_object.insert("b".to_owned(), Value::from(2));
        }
        let value_map: BTreeMap<String, String> = if reverse {
            BTreeMap::from([
                ("2x".to_owned(), "high".to_owned()),
                ("1x".to_owned(), "low".to_owned()),
            ])
        } else {
            BTreeMap::from([
                ("1x".to_owned(), "low".to_owned()),
                ("2x".to_owned(), "high".to_owned()),
            ])
        };
        if reverse {
            enumeration_values.reverse();
        }
        let mut parameters = vec![
            ParameterSpec::new(
                "quality",
                ParameterValueType::Enumeration {
                    values: enumeration_values,
                },
            )
            .with_default(Value::String("high".to_owned()))
            .with_required()
            .with_creative(CreativeField::Resolution)
            .with_value_map(value_map),
            ParameterSpec::new(
                "scale",
                ParameterValueType::Number {
                    minimum: Some(0.5),
                    maximum: Some(2.0),
                },
            )
            .with_default(Value::Object(default_object)),
        ];
        let mut roles = vec![
            InputRoleSpec::new(ReferenceRole::ReferenceImage, 2)
                .with_minimum(1)
                .with_max_bytes(2048),
            InputRoleSpec::new(ReferenceRole::StyleReference, 1),
        ];
        let mut groups = vec![
            ExclusiveRolePair::new(
                vec![ReferenceRole::FirstFrame, ReferenceRole::LastFrame],
                vec![ReferenceRole::ReferenceImage],
            ),
            ExclusiveRolePair::new(
                vec![ReferenceRole::StyleReference],
                vec![ReferenceRole::ControlDepth],
            ),
        ];
        if reverse {
            parameters.reverse();
            roles.reverse();
            for pair in &mut groups {
                pair.left.reverse();
                pair.right.reverse();
            }
            groups.reverse();
        }
        let mut schema = ModelParameterSchema::new("provider", "model", "family", MediaType::Image)
            .with_vision()
            .with_negative_prompt()
            .allow_unknown_parameters(true)
            .with_prompt_slot_syntax(PromptSlotSyntax::image_index())
            .with_exclusive_role_groups(groups);
        for parameter in parameters {
            schema = schema.with_parameter(parameter);
        }
        for role in roles {
            schema = schema.with_input_role(role);
        }
        schema
    }

    #[test]
    fn provider_schema_digest_is_canonical_and_tracks_compilation_fields() {
        let schema = digest_schema(false);
        let base = provider_schema_digest(&schema);
        assert_eq!(base, provider_schema_digest(&schema));
        assert_eq!(base, provider_schema_digest(&digest_schema(false)));
        assert_eq!(base, provider_schema_digest(&digest_schema(true)));
        let mut changed = schema.clone();
        changed.parameters[0].required = false;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.parameters[0].default = Some(Value::String("low".to_owned()));
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.parameters[0].creative = None;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.parameters[0]
            .value_map
            .insert("3x".to_owned(), "ultra".to_owned());
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.parameters[0].value_type = ParameterValueType::Enumeration {
            values: vec![Value::String("high".to_owned())],
        };
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.parameters[1].value_type = ParameterValueType::Number {
            minimum: Some(0.25),
            maximum: Some(2.0),
        };
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.input_roles[0].maximum = 3;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.supports_vision = false;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.requires_prompt = false;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.supports_negative_prompt = false;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed.allow_unknown_parameters = false;
        assert_ne!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed
            .exclusive_role_groups
            .as_mut()
            .expect("explicit role groups")
            .reverse();
        assert_eq!(base, provider_schema_digest(&changed));
        let mut changed = schema.clone();
        changed
            .exclusive_role_groups
            .as_mut()
            .expect("explicit role groups")
            .pop();
        assert_ne!(base, provider_schema_digest(&changed));
        let changed = schema
            .clone()
            .with_prompt_slot_syntax(PromptSlotSyntax::qwen_image_tag());
        assert_ne!(base, provider_schema_digest(&changed));
        let changed = schema.clone().with_prompt_policy(english_policy());
        let declared = provider_schema_digest(&changed);
        assert_ne!(base, declared);
        let mut changed = english_policy();
        changed.server_rewrite = ServerRewrite::Always;
        assert_ne!(
            declared,
            provider_schema_digest(&schema.with_prompt_policy(changed))
        );
    }

    fn english_policy() -> PromptPolicy {
        PromptPolicy::new(
            VideoPromptFormat::Generic,
            PromptLanguage::English,
            ReferenceExpansion::EnglishAnchor,
            ServerRewrite::Unknown,
        )
    }

    #[test]
    fn prompt_policy_fingerprints_follow_the_effective_policy_only() {
        let schema = |model: &str, media_type| {
            ModelParameterSchema::new("studio", model, "fake", media_type)
        };
        let fingerprint = |schema: &ModelParameterSchema| {
            SemanticModelSchema::from_provider(schema).prompt_policy_fingerprint()
        };
        let declared = fingerprint(
            &schema("night-shift", MediaType::Video).with_prompt_policy(english_policy()),
        );
        assert_eq!(
            declared,
            fingerprint(
                &schema("day-shift", MediaType::Video)
                    .with_prompt_policy(english_policy())
                    .with_parameter(ParameterSpec::new("seed", ParameterValueType::Boolean)),
            )
        );
        let mut changed = english_policy();
        changed.server_rewrite = ServerRewrite::None;
        let others = [
            fingerprint(&schema("night-shift", MediaType::Video).with_prompt_policy(changed)),
            fingerprint(&schema("night-shift", MediaType::Video)),
            fingerprint(&schema("minimax-h3", MediaType::Video)),
            fingerprint(&schema("night-shift", MediaType::Image)),
        ];
        for (index, other) in others.iter().enumerate() {
            assert_ne!(other, &declared);
            assert!(!others[index + 1..].contains(other));
        }
    }

    #[test]
    fn omitted_markers_leave_no_stray_spaces_and_keep_line_breaks() {
        assert_eq!(
            clean_omitted_markers(
                " A woman  walks , then stops . \n\n( a grey coat ) Really ?  Yes !\n\tEnd ; done : ok "
            ),
            "A woman walks, then stops.\n\n(a grey coat) Really? Yes!\nEnd; done: ok"
        );
        assert_eq!(clean_omitted_markers("她  走 ，停下。"), "她 走 ，停下。");
        assert_eq!(
            clean_omitted_markers("“ a woman” （ 黑发） [ a coat] \"yes\" \"no\""),
            "“a woman” （黑发） [a coat] \"yes\" \"no\""
        );
        assert_eq!(
            clean_omitted_markers("zoom at .5x until :30 , then stop ."),
            "zoom at .5x until :30, then stop."
        );
    }

    #[test]
    fn omitted_marker_cleanup_applies_only_to_visual_semantic_omit_models() {
        let schema = |model: &str, media_type| {
            ModelParameterSchema::new("fake", model, "fake", media_type)
        };
        assert!(omits_visual_markers(&schema("gemini-omni", MediaType::Video)));
        assert!(!omits_visual_markers(&schema("minimax-h3", MediaType::Video)));
        assert!(!omits_visual_markers(&schema("kling", MediaType::Video)));
        assert!(!omits_visual_markers(&schema("image-model", MediaType::Image)));
        assert!(!omits_visual_markers(&schema("voice-model", MediaType::Audio)));
    }

    #[test]
    fn english_body_video_models_prefer_the_english_anchor() {
        let prefers = |model: &str, media_type, kind| {
            translate_model_schema(
                &ModelParameterSchema::new("fake", model, "fake", media_type),
                kind,
            )
            .ok()
            .map(|schema| schema.prefer_english_anchor())
        };
        for model in ["minimax-h3", "hailuo-2.3", "gemini-omni", "veo-3.1"] {
            assert_eq!(
                prefers(model, MediaType::Video, GenerationKind::Video),
                Some(true),
                "{model}"
            );
        }
        for model in ["kling-v3", "seedance-2.0"] {
            assert_eq!(
                prefers(model, MediaType::Video, GenerationKind::Video),
                Some(false),
                "{model}"
            );
        }
        let mut description = english_policy();
        description.reference_expansion = ReferenceExpansion::Description;
        for (model, policy, expected) in [
            ("night-shift", english_policy(), true),
            ("minimax-h3", description, false),
        ] {
            let schema = ModelParameterSchema::new("fake", model, "fake", MediaType::Video)
                .with_prompt_policy(policy);
            assert_eq!(
                translate_model_schema(&schema, GenerationKind::Video)
                    .ok()
                    .map(|schema| schema.prefer_english_anchor()),
                Some(expected),
                "{model}"
            );
        }
        assert_eq!(
            prefers("image-model", MediaType::Image, GenerationKind::Image),
            Some(false)
        );
        assert_eq!(
            prefers("voice-model", MediaType::Audio, GenerationKind::Audio),
            Some(false)
        );
    }

    #[test]
    fn reference_frame_selection_uses_the_vfr_presentation_schedule() {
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
            .with_duration(Duration::from_millis(1200))
            .with_frame_rate(24.0)
            .with_dimensions(PixelSize(640, 360))
            .with_frame_schedule(schedule);
        let first =
            select_reference_video_frame(Some(SelectorValue::First), &facts).expect("first frame");
        assert_eq!(first.index(), 0);
        assert_eq!(first.presentation_time(), Duration::from_millis(0));
        let image = select_reference_video_frame(Some(SelectorValue::Image), &facts)
            .expect("image selector uses the first frame");
        assert_eq!(image.index(), 0);
        let last =
            select_reference_video_frame(Some(SelectorValue::Last), &facts).expect("last frame");
        assert_eq!(last.index(), 3);
        assert_eq!(last.presentation_time(), Duration::from_millis(1000));
        let indexed = select_reference_video_frame(
            Some(SelectorValue::Frame(FrameIndex::new(2))),
            &facts,
        )
        .expect("indexed frame");
        assert_eq!(indexed.index(), 2);
        assert_eq!(indexed.presentation_time(), Duration::from_millis(300));
        let timed = select_reference_video_frame(
            Some(SelectorValue::Time(TimeMilliseconds::new(250))),
            &facts,
        )
        .expect("timed frame");
        assert_eq!(timed.index(), 1);
        assert_eq!(timed.presentation_time(), Duration::from_millis(100));
        let ratio = select_reference_video_frame(
            Some(SelectorValue::Ratio(RatioBasisPoints::new(5000))),
            &facts,
        )
        .expect("ratio frame");
        assert_eq!(ratio.index(), 2);
        assert_eq!(ratio.presentation_time(), Duration::from_millis(300));
        let missing =
            select_reference_video_frame(None, &facts).expect_err("selector required");
        assert_eq!(
            missing.code().as_str(),
            "project_model.ref.selector_required"
        );
        let out_of_bounds =
            select_reference_video_frame(Some(SelectorValue::Frame(FrameIndex::new(9))), &facts)
                .expect_err("out of bounds");
        assert_eq!(
            out_of_bounds.code().as_str(),
            "project_model.ref.selector_out_of_bounds"
        );
    }
}
