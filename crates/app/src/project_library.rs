use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent::SessionMessageRole;
#[cfg(target_os = "macos")]
use trash::macos::TrashContextExtMacos as _;
use types::CancellationToken;

use crate::*;

const LEGACY_MIGRATION_GUIDE: &str =
    include_str!("../../../resources/skills/project-migration/SKILL.md");
const MIGRATION_SOURCE_MOUNT: &str = "legacy";
const MAX_MIGRATION_CANVAS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_MIGRATION_ADOPTION_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LegacyProjectInspection {
    directory: PathBuf,
    canvas_count: usize,
    scan_incomplete: bool,
}

impl LegacyProjectInspection {
    pub fn new(directory: PathBuf, canvas_count: usize) -> Self {
        Self {
            directory,
            canvas_count,
            scan_incomplete: false,
        }
    }

    pub fn with_scan_incomplete(mut self, scan_incomplete: bool) -> Self {
        self.scan_incomplete = scan_incomplete;
        self
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn canvas_count(&self) -> usize {
        self.canvas_count
    }

    pub fn scan_incomplete(&self) -> bool {
        self.scan_incomplete
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LegacyMigrationDiagnostic {
    path: String,
    code: String,
    severity: project_model::Severity,
}

impl LegacyMigrationDiagnostic {
    pub fn new(path: String, code: String, severity: project_model::Severity) -> Self {
        Self {
            path,
            code,
            severity,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn severity(&self) -> project_model::Severity {
        self.severity
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LegacyMigrationValidation {
    diagnostics: Vec<LegacyMigrationDiagnostic>,
    unresolved_media: Vec<String>,
    omissions: Vec<LegacyMigrationDiagnostic>,
}

impl LegacyMigrationValidation {
    pub fn new(diagnostics: Vec<LegacyMigrationDiagnostic>, unresolved_media: Vec<String>) -> Self {
        Self {
            diagnostics,
            unresolved_media,
            omissions: Vec::new(),
        }
    }

    pub fn with_diagnostic(mut self, diagnostic: LegacyMigrationDiagnostic) -> Self {
        self.diagnostics.push(diagnostic);
        self
    }

    pub fn with_omissions(mut self, omissions: Vec<LegacyMigrationDiagnostic>) -> Self {
        self.omissions = omissions;
        self
    }

    pub fn diagnostics(&self) -> &[LegacyMigrationDiagnostic] {
        &self.diagnostics
    }

    pub fn unresolved_media(&self) -> &[String] {
        &self.unresolved_media
    }

    pub fn omissions(&self) -> &[LegacyMigrationDiagnostic] {
        &self.omissions
    }

    pub fn has_omissions(&self) -> bool {
        !self.omissions.is_empty()
    }

    pub fn is_clean(&self) -> bool {
        self.diagnostics.is_empty() && self.unresolved_media.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LegacyMigrationOutput {
    Media,
    Text,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LegacyMigrationAdoption {
    node: String,
    source: String,
    output: LegacyMigrationOutput,
}

impl LegacyMigrationAdoption {
    pub fn new(node: String, source: String, output: LegacyMigrationOutput) -> Self {
        Self {
            node,
            source,
            output,
        }
    }

    pub fn node(&self) -> &str {
        &self.node
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn output(&self) -> LegacyMigrationOutput {
        self.output
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct LegacyMigrationOutcome {
    project: ProjectSummary,
    run: RunOutcome,
    report: Option<String>,
    validation: LegacyMigrationValidation,
    adoptions: Vec<LegacyMigrationAdoption>,
}

impl LegacyMigrationOutcome {
    pub fn new(
        directory: PathBuf,
        project_name: String,
        run: RunOutcome,
        report: Option<String>,
        validation: LegacyMigrationValidation,
    ) -> Self {
        Self {
            project: ProjectSummary::new(directory, project_name, None),
            run,
            report,
            validation,
            adoptions: Vec::new(),
        }
    }

    pub fn with_adoptions(mut self, adoptions: Vec<LegacyMigrationAdoption>) -> Self {
        self.adoptions = adoptions;
        self
    }

    pub fn project(&self) -> &ProjectSummary {
        &self.project
    }

    pub fn run(&self) -> &RunOutcome {
        &self.run
    }

    pub fn report(&self) -> Option<&str> {
        self.report.as_deref()
    }

    pub fn validation(&self) -> &LegacyMigrationValidation {
        &self.validation
    }

    pub fn adoptions(&self) -> &[LegacyMigrationAdoption] {
        &self.adoptions
    }
}

pub struct LegacyMigration {
    project: ProjectSummary,
    session: SessionHandle,
    task: TaskHandle<LegacyMigrationOutcome>,
}

impl LegacyMigration {
    pub fn project(&self) -> &ProjectSummary {
        &self.project
    }

    pub fn session(&self) -> &SessionHandle {
        &self.session
    }

    pub fn into_parts(
        self,
    ) -> (
        ProjectSummary,
        SessionHandle,
        TaskHandle<LegacyMigrationOutcome>,
    ) {
        (self.project, self.session, self.task)
    }
}

#[derive(Clone)]
pub(crate) struct LegacyMigrationSource {
    pub(crate) workspace: Workspace,
}

impl LegacyMigrationSource {
    pub(crate) fn new(workspace: Workspace) -> Self {
        Self { workspace }
    }
}

impl AppHandle {
    pub async fn forget_project(&self, directory: &Path) -> Result<(), AppError> {
        let handle = self.clone();
        let directory = directory.to_path_buf();
        self.on_runtime(async move { handle.forget_project_inner(&directory).await })
            .await
    }

    async fn forget_project_inner(&self, directory: &Path) -> Result<(), AppError> {
        self.state().available()?;
        let current = {
            let state = self.state();
            state.project.as_ref().map(|project| project.root.clone())
        };
        let open = match current {
            Some(root) => is_same_project(&root, directory).await?,
            None => false,
        };
        if open {
            return Err(app_error("app.project_is_open"));
        }
        let Some(registry) = &self.0.registry else {
            return Ok(());
        };
        match registry.forget(directory).await {
            Ok(()) => {}
            Err(WorkspaceError::Conflict) => {
                let Some(settings) = &self.0.settings else {
                    return Err(WorkspaceError::Conflict.into());
                };
                settings.reload().await?;
                registry.forget(directory).await?;
            }
            Err(error) => return Err(error.into()),
        }
        self.state().emit(AppEvent::ProjectsChanged);
        logging::info!("app.project_forgotten");
        Ok(())
    }

    pub async fn delete_project(
        &self,
        directory: &Path,
        move_to_trash: bool,
    ) -> Result<(), AppError> {
        self.delete_project_with(directory, move_to_trash, move_project_to_trash)
            .await
    }

    async fn delete_project_with(
        &self,
        directory: &Path,
        move_to_trash: bool,
        trash: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let directory = directory.to_path_buf();
        self.on_runtime(async move {
            handle
                .delete_project_inner(&directory, move_to_trash, trash)
                .await
        })
        .await
    }

    async fn delete_project_inner(
        &self,
        directory: &Path,
        move_to_trash: bool,
        trash: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
    ) -> Result<(), AppError> {
        self.state().available()?;
        if !move_to_trash {
            return self.forget_project_inner(directory).await;
        }
        match tokio::fs::symlink_metadata(directory).await {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(WorkspaceError::Symlink.into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(project_io_error(error)),
        }
        let Some(registry) = &self.0.registry else {
            return Err(app_error("app.settings_unavailable"));
        };
        let registered = registered_project_directory(registry, directory)?;
        let current = {
            let state = self.state();
            state.project.as_ref().map(|project| project.root.clone())
        };
        let open = match current {
            Some(root) => is_same_project(&root, &registered).await?,
            None => false,
        };
        if open {
            return Err(app_error("app.project_is_open"));
        }
        match tokio::fs::symlink_metadata(&registered).await {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(WorkspaceError::Symlink.into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return self.forget_project_inner(&registered).await;
            }
            Err(error) => return Err(project_io_error(error)),
        }
        let root = match WorkspaceRoot::open(&registered).await {
            Ok(root) => root,
            Err(WorkspaceError::NotFound) => {
                return self.forget_project_inner(&registered).await;
            }
            Err(error) => return Err(error.into()),
        };
        crate::project_checks::check_project_location(&self.0, &root)?;
        crate::project_checks::check_project_deletion_location(&root)?;
        let workspace = Workspace::new(root.clone());
        let manifest = WorkspacePath::parse(crate::semantic::MANIFEST_PATH_TEXT)?;
        match workspace.stat(&manifest).await {
            Ok(Some(info)) if info.entry_type() == EntryType::File => {}
            Ok(Some(_) | None) | Err(WorkspaceError::NotFound) => {
                return Err(app_error("app.project_not_openflow"));
            }
            Err(error) => return Err(error.into()),
        }
        let _lease = root.try_lock_editing(&self.0.lock_directory).await?;
        let path = root.path().to_path_buf();
        tokio::task::spawn_blocking(move || trash(&path))
            .await
            .map_err(join_error)?
            .map_err(|message| {
                AppError::builder(ErrorCode::from_static("app.project_trash_failed"))
                    .external_message(&message)
                    .build()
            })?;
        self.forget_project_inner(&registered).await?;
        logging::info!("project moved to trash");
        Ok(())
    }

    pub async fn close_project_discarding_unsaved(&self) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.close_inner(false, true).await })
            .await
    }

    pub fn take_pending_agent_message(&self) -> Option<PendingAgentMessage> {
        self.take_stored_agent_message()
    }

    pub(crate) async fn restore_migration_source(
        &self,
        session: &SessionHandle,
    ) -> Option<Arc<LegacyMigrationSource>> {
        let (source, session_file) = {
            let semantic = self.semantic_project().ok()?;
            let local_state = semantic.local_state();
            (
                local_state.migration_source()?.to_owned(),
                local_state.migration_session()?.to_owned(),
            )
        };
        if session_file != session.file().as_str() {
            return None;
        }
        let root = WorkspaceRoot::open(Path::new(&source)).await.ok()?;
        Some(Arc::new(LegacyMigrationSource::new(Workspace::new(root))))
    }

    pub async fn inspect_legacy_project(
        &self,
        directory: &Path,
    ) -> Result<Option<LegacyProjectInspection>, AppError> {
        let directory = directory.to_path_buf();
        self.on_runtime(async move {
            let root = WorkspaceRoot::open(&directory).await?;
            let workspace = Workspace::new(root.clone());
            let manifest = WorkspacePath::parse(crate::semantic::MANIFEST_PATH_TEXT)?;
            match workspace.stat(&manifest).await {
                Ok(Some(_)) => return Ok(None),
                Ok(None) | Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
            let Some(scan) =
                crate::project_checks::scan_legacy_project(&workspace, &CancellationToken::new())
                    .await?
            else {
                return Ok(None);
            };
            Ok(Some(
                LegacyProjectInspection::new(directory, scan.canvas_count)
                    .with_scan_incomplete(scan.scan_incomplete()),
            ))
        })
        .await
    }

    pub async fn start_legacy_migration(
        &self,
        source: &Path,
        target: &Path,
    ) -> Result<LegacyMigration, AppError> {
        let handle = self.clone();
        let source = source.to_path_buf();
        let target = target.to_path_buf();
        self.on_runtime(async move { handle.start_legacy_migration_inner(source, target).await })
            .await
    }

    async fn start_legacy_migration_inner(
        &self,
        source: PathBuf,
        target: PathBuf,
    ) -> Result<LegacyMigration, AppError> {
        self.state().available()?;
        let source_root = WorkspaceRoot::open(&source).await?;
        let source_workspace = Workspace::new(source_root.clone());
        let scan = crate::project_checks::scan_legacy_project(
            &source_workspace,
            &CancellationToken::new(),
        )
        .await?
        .ok_or_else(|| app_error("app.project_not_legacy"))?;
        let target_root = WorkspaceRoot::open(&target).await?;
        if source_root.same_directory(&target_root)
            || target_root.path().starts_with(source_root.path())
        {
            return Err(app_error("app.invalid_project_location"));
        }
        super::project_checks::check_project_location(&self.0, &target_root)?;
        let selection = self
            .text_model_choices()
            .await?
            .first()
            .map(|choice| choice.selection().clone())
            .ok_or_else(|| app_error("app.model_unavailable"))?;
        let name = source_root
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Migrated project")
            .to_owned();
        let project = self
            .create_semantic_project(NewSemanticProject::new(target, name))
            .await?;
        let baseline = migration_output_fingerprint(self)?;
        let session = self.open_agent_session(None).await?;
        let source_directory = source_root.path().to_string_lossy().into_owned();
        let migration_source = Arc::new(LegacyMigrationSource::new(source_workspace));
        let manager = crate::adapters::run_admission::AgentManager::for_handle(self)?;
        manager.set_migration_source(session.file().clone(), Arc::clone(&migration_source));
        let migration_session = session.file().clone();
        if let Err(error) = self
            .update_local_project_state(move |local_state| {
                local_state
                    .set_migration(Some(&source_directory), Some(migration_session.as_str()));
                Ok(())
            })
            .await
        {
            logging::warn!(error.code = %error.code(), "app.migration_source_state_save_failed");
        }
        let message = format!(
            "{LEGACY_MIGRATION_GUIDE}\n\n\
             <migration-task>\n\
             Migrate the legacy project mounted read-only at `{MIGRATION_SOURCE_MOUNT}/` into this new project. \
             Read legacy files only through `{MIGRATION_SOURCE_MOUNT}/` paths and never write there. \
             Follow the guide above, keep verifiable prompts and model parameters, import only validated media, \
             and end with the migration report it requires.\n\
             </migration-task>"
        );
        let request = AgentMessage::new(
            session.clone(),
            UserMessage::new(message),
            RunOptions {
                delivery: None,
                selection: Some(selection),
            },
        );
        let agent_task = self.send_agent_message(request).await?;
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let agent_cancel = agent_task.cancel.clone();
        let handle = self.clone();
        let runtime = self.clone();
        let outcome_session = session.clone();
        let outcome_project = project.clone();
        let future = async move {
            runtime
                .on_runtime(async move {
                    let output = agent_task.result().await?;
                    if task_cancel.is_cancelled() {
                        return Err(app_error("app.cancelled"));
                    }
                    let report = migration_report(&handle, &outcome_session).await;
                    if task_cancel.is_cancelled() {
                        return Err(app_error("app.cancelled"));
                    }
                    let parsed = parse_migration_adoptions(report.text());
                    let target_directory = outcome_project.directory().to_path_buf();
                    let mut validation = handle
                        .legacy_migration_validation_inner(
                            &parsed.adoptions,
                            Some(&target_directory),
                        )
                        .await?;
                    if task_cancel.is_cancelled() {
                        return Err(app_error("app.cancelled"));
                    }
                    let output_changed = match migration_output_fingerprint(&handle) {
                        Ok(current) => current != baseline,
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code(),
                                "app.migration_output_fingerprint_unavailable"
                            );
                            true
                        }
                    };
                    let mut omissions = validation.omissions().to_vec();
                    omissions.extend(migration_omissions(
                        &report,
                        &parsed,
                        scan.canvas_paths(),
                        scan.scan_incomplete(),
                        output_changed,
                    ));
                    validation = validation.with_omissions(omissions);
                    if output.outcome() != &RunOutcome::Completed {
                        validation = validation.with_diagnostic(LegacyMigrationDiagnostic::new(
                            String::new(),
                            "app.migration_run_incomplete".to_owned(),
                            project_model::Severity::Error,
                        ));
                    }
                    if let Some(code) = migration_run_error_code(output.outcome()) {
                        validation = validation.with_diagnostic(LegacyMigrationDiagnostic::new(
                            String::new(),
                            code.to_owned(),
                            project_model::Severity::Error,
                        ));
                    }
                    Ok(LegacyMigrationOutcome::new(
                        target_directory,
                        outcome_project.name().to_owned(),
                        output.outcome().clone(),
                        report.into_text(),
                        validation,
                    )
                    .with_adoptions(parsed.adoptions))
                })
                .await
        };
        let task = TaskHandle {
            id: TaskId::new(),
            cancel: Some(Arc::new(move || {
                cancel.cancel();
                if let Some(cancel_agent) = &agent_cancel {
                    cancel_agent();
                }
            })),
            result: Some(Box::pin(future)),
        };
        Ok(LegacyMigration {
            project,
            session,
            task,
        })
    }

    pub async fn legacy_migration_validation(
        &self,
        adoptions: &[LegacyMigrationAdoption],
    ) -> Result<LegacyMigrationValidation, AppError> {
        let handle = self.clone();
        let adoptions = adoptions.to_vec();
        self.on_runtime(async move {
            handle
                .legacy_migration_validation_inner(&adoptions, None)
                .await
        })
        .await
    }

    async fn legacy_migration_validation_inner(
        &self,
        adoptions: &[LegacyMigrationAdoption],
        expected_target: Option<&Path>,
    ) -> Result<LegacyMigrationValidation, AppError> {
        if let Some(target) = expected_target {
            self.ensure_legacy_migration_target(target).await?;
        }
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let sources = semantic.snapshot_state().sources;
        let mut diagnostics = Vec::new();
        let mut omissions = Vec::new();
        for path in sources.keys() {
            for diagnostic in snapshot.diagnostics(path) {
                if diagnostic.severity() == project_model::Severity::Info {
                    continue;
                }
                diagnostics.push(LegacyMigrationDiagnostic::new(
                    path.clone(),
                    diagnostic.code().as_str().to_owned(),
                    diagnostic.severity(),
                ));
            }
        }
        let mut references = BTreeSet::new();
        for row in snapshot.symbols() {
            if let Some(source) = row.media_source() {
                references.insert(source.to_owned());
            }
        }
        if let Some(cover) = snapshot.manifest().cover() {
            references.insert(cover.to_owned());
        }
        for path in sources.keys() {
            let Ok(path) = WorkspacePath::parse(path) else {
                diagnostics.push(LegacyMigrationDiagnostic::new(
                    path.clone(),
                    "app.migration_source_invalid".to_owned(),
                    project_model::Severity::Error,
                ));
                continue;
            };
            match crate::semantic::source_kind(&path) {
                Some(crate::semantic::SemanticSourceKind::Canvas) => {}
                Some(crate::semantic::SemanticSourceKind::Output)
                    if path.as_str().ends_with(".json") => {}
                Some(
                    crate::semantic::SemanticSourceKind::Manifest
                    | crate::semantic::SemanticSourceKind::Entity
                    | crate::semantic::SemanticSourceKind::Node
                    | crate::semantic::SemanticSourceKind::Document
                    | crate::semantic::SemanticSourceKind::Output,
                )
                | None => continue,
            }
            let content = match workspace
                .read_limited(&path, MAX_MIGRATION_CANVAS_BYTES, &CancellationToken::new())
                .await
            {
                Ok(content) => content.into_parts().0,
                Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
                Err(_) => {
                    push_omission(
                        &mut omissions,
                        path.as_str(),
                        "app.migration_source_unreadable",
                    );
                    continue;
                }
            };
            let value = match serde_json::from_slice::<serde_json::Value>(&content) {
                Ok(value) => value,
                Err(_) => {
                    push_source_diagnostic(&mut diagnostics, &path, "app.migration_source_invalid");
                    continue;
                }
            };
            collect_canvas_media(&value, &mut references);
        }
        validate_migration_adoptions(snapshot.as_ref(), &workspace, adoptions, &mut diagnostics)
            .await;
        let mut unresolved_media = Vec::new();
        for reference in references {
            let resolved = match WorkspacePath::parse(&reference) {
                Ok(path)
                    if path.as_str().starts_with("media/imports/")
                        || path.as_str().starts_with("media/outputs/") =>
                {
                    matches!(
                        workspace.stat(&path).await,
                        Ok(Some(info)) if info.entry_type() == EntryType::File
                    )
                }
                Ok(_) | Err(_) => false,
            };
            if !resolved {
                unresolved_media.push(reference);
            }
        }
        Ok(LegacyMigrationValidation::new(diagnostics, unresolved_media).with_omissions(omissions))
    }

    async fn ensure_legacy_migration_target(&self, directory: &Path) -> Result<(), AppError> {
        let root = {
            let state = self.state();
            state.project()?.root.clone()
        };
        if is_same_project(&root, directory).await? {
            Ok(())
        } else {
            Err(app_error("app.migration_target_changed"))
        }
    }

    pub async fn complete_legacy_migration(
        &self,
        outcome: &LegacyMigrationOutcome,
        confirm_omissions: bool,
    ) -> Result<Option<CommitSummary>, AppError> {
        let handle = self.clone();
        let outcome = outcome.clone();
        self.on_runtime(async move {
            handle
                .complete_legacy_migration_inner(outcome, confirm_omissions)
                .await
        })
        .await
    }

    async fn complete_legacy_migration_inner(
        &self,
        outcome: LegacyMigrationOutcome,
        confirm_omissions: bool,
    ) -> Result<Option<CommitSummary>, AppError> {
        if outcome.run() != &RunOutcome::Completed {
            return Err(app_error("app.migration_run_incomplete"));
        }
        if outcome.validation().has_omissions() && !confirm_omissions {
            return Err(app_error("app.migration_omissions_unconfirmed"));
        }
        let target = outcome.project().directory().to_path_buf();
        let validation = self
            .legacy_migration_validation_inner(outcome.adoptions(), Some(&target))
            .await?;
        if validation.has_omissions() && !confirm_omissions {
            return Err(app_error("app.migration_omissions_unconfirmed"));
        }
        if !validation.is_clean() {
            return Err(app_error("app.migration_incomplete"));
        }
        for adoption in outcome.adoptions() {
            self.adopt_legacy_migration_output(adoption.clone()).await?;
        }
        let validation = self
            .legacy_migration_validation_inner(&[], Some(&target))
            .await?;
        if !validation.is_clean() {
            return Err(app_error("app.migration_incomplete"));
        }
        let task = self.checkpoint_project("Legacy migration".to_owned())?;
        let commit = task.result().await?;
        if let Err(error) = self
            .update_local_project_state(|state| {
                state.set_migration(None, None);
                Ok(())
            })
            .await
        {
            logging::warn!(
                error.code = %error.code(),
                "migration session state clear failed"
            );
        }
        Ok(commit)
    }

    pub async fn adopt_legacy_migration_output(
        &self,
        adoption: LegacyMigrationAdoption,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .adopt_legacy_output_inner(adoption, CancellationToken::new())
                .await
        })
        .await
    }

    pub async fn check_project_directory(
        &self,
        directory: &Path,
    ) -> Result<ProjectDirectoryStatus, AppError> {
        let directory = directory.to_path_buf();
        self.on_runtime(async move {
            let exists = tokio::fs::metadata(&directory).await.is_ok();
            let empty = if exists {
                let mut entries = tokio::fs::read_dir(&directory)
                    .await
                    .map_err(project_io_error)?;
                entries
                    .next_entry()
                    .await
                    .map_err(project_io_error)?
                    .is_none()
            } else {
                true
            };
            let writable = match tokio::fs::metadata(&directory).await {
                Ok(metadata) => !metadata.permissions().readonly(),
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            };
            Ok(ProjectDirectoryStatus::new(exists, empty, writable))
        })
        .await
    }
}

pub(crate) fn registered_project_directory(
    registry: &ProjectRegistry,
    directory: &Path,
) -> Result<PathBuf, AppError> {
    let canonical = canonical_project_directory(directory);
    registry
        .recent()?
        .into_iter()
        .find(|entry| entry.directory() == canonical || entry.directory() == directory)
        .map(|entry| entry.directory().to_path_buf())
        .ok_or_else(|| app_error("app.project_not_registered"))
}

pub(crate) fn canonical_project_directory(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => std::fs::canonicalize(parent)
            .map(|parent| parent.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

fn move_project_to_trash(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut context = trash::TrashContext::new();
    #[cfg(not(target_os = "macos"))]
    let context = trash::TrashContext::new();
    #[cfg(target_os = "macos")]
    context.set_delete_method(trash::macos::DeleteMethod::NsFileManager);
    context.delete(path).map_err(|error| error.to_string())
}

async fn is_same_project(root: &WorkspaceRoot, directory: &Path) -> Result<bool, AppError> {
    if root.path() == directory {
        return Ok(true);
    }
    match WorkspaceRoot::open(directory).await {
        Ok(candidate) => Ok(root.same_directory(&candidate)),
        Err(WorkspaceError::NotFound) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn project_io_error(error: std::io::Error) -> AppError {
    AppError::builder(ErrorCode::from_static("app.io"))
        .source(error)
        .build()
}

struct ParsedMigrationAdoptions {
    adoptions: Vec<LegacyMigrationAdoption>,
    invalid_block: bool,
}

fn parse_migration_adoptions(report: Option<&str>) -> ParsedMigrationAdoptions {
    let Some(report) = report else {
        return ParsedMigrationAdoptions {
            adoptions: Vec::new(),
            invalid_block: false,
        };
    };
    let mut parsed = ParsedMigrationAdoptions {
        adoptions: Vec::new(),
        invalid_block: false,
    };
    let mut block = String::new();
    let mut in_block = false;
    let mut adoption_block = false;
    let mut valid_adoption_block = false;
    for line in report.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_block {
                if adoption_block {
                    let valid = collect_migration_adoptions(&block, &mut parsed.adoptions);
                    parsed.invalid_block |= !valid;
                    valid_adoption_block |= valid;
                }
                block.clear();
                in_block = false;
                adoption_block = false;
            } else {
                in_block = true;
            }
            continue;
        }
        if in_block {
            block.push_str(line);
            block.push('\n');
            adoption_block |= line.contains("\"adoptedOutputs\"");
        }
    }
    if in_block && adoption_block {
        parsed.invalid_block = true;
    }
    if report.contains("\"adoptedOutputs\"") && !valid_adoption_block {
        parsed.invalid_block = true;
    }
    parsed
}

fn collect_migration_adoptions(block: &str, adoptions: &mut Vec<LegacyMigrationAdoption>) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(block) else {
        return false;
    };
    let Some(items) = value
        .get("adoptedOutputs")
        .and_then(serde_json::Value::as_array)
    else {
        return false;
    };
    let mut valid = true;
    for item in items {
        let Some(node) = item.get("node").and_then(serde_json::Value::as_str) else {
            valid = false;
            continue;
        };
        let Some(source) = item.get("source").and_then(serde_json::Value::as_str) else {
            valid = false;
            continue;
        };
        let output = match item.get("kind").and_then(serde_json::Value::as_str) {
            Some("text") => LegacyMigrationOutput::Text,
            Some("media") => LegacyMigrationOutput::Media,
            Some(_) => {
                valid = false;
                continue;
            }
            None => {
                let extension = source
                    .rsplit_once('.')
                    .map(|(_, extension)| extension.to_ascii_lowercase());
                if matches!(extension.as_deref(), Some("md" | "txt")) {
                    LegacyMigrationOutput::Text
                } else {
                    LegacyMigrationOutput::Media
                }
            }
        };
        adoptions.push(LegacyMigrationAdoption::new(
            node.to_owned(),
            source.to_owned(),
            output,
        ));
    }
    valid
}

fn migration_omissions(
    report: &MigrationReportRead,
    parsed: &ParsedMigrationAdoptions,
    source_canvases: &[String],
    scan_incomplete: bool,
    output_changed: bool,
) -> Vec<LegacyMigrationDiagnostic> {
    let mut omissions = Vec::new();
    match report {
        MigrationReportRead::Missing => {
            push_omission(&mut omissions, "", "app.migration_report_missing");
        }
        MigrationReportRead::Unreadable => {
            push_omission(&mut omissions, "", "app.migration_report_unreadable");
        }
        MigrationReportRead::Text(_) => {}
    }
    if parsed.invalid_block {
        push_omission(&mut omissions, "", "app.migration_report_invalid");
    }
    if !output_changed {
        push_omission(&mut omissions, "", "app.migration_no_output");
    }
    if scan_incomplete {
        push_omission(&mut omissions, "", "app.migration_source_scan_incomplete");
    }
    if let MigrationReportRead::Text(report) = report {
        for source in source_canvases {
            if !report_mentions_source(report.as_str(), source) {
                push_omission(&mut omissions, source, "app.migration_canvas_unreported");
            }
        }
    }
    omissions
}

type MigrationOutputFingerprint = Vec<(String, String)>;

fn migration_output_fingerprint(
    handle: &AppHandle,
) -> Result<MigrationOutputFingerprint, AppError> {
    let semantic = handle.semantic_project()?;
    let sources = semantic.snapshot_state().sources;
    let mut fingerprint = Vec::with_capacity(sources.len());
    for path in sources.keys() {
        let revision = match WorkspacePath::parse(path) {
            Ok(path) => semantic.source_revision(&path),
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "app.migration_output_fingerprint_source_path_is_invalid"
                );
                None
            }
        }
        .map(|revision| revision.as_str().to_owned())
        .unwrap_or_default();
        fingerprint.push((path.clone(), revision));
    }
    Ok(fingerprint)
}

fn migration_run_error_code(outcome: &RunOutcome) -> Option<&'static str> {
    let (RunOutcome::Failed(error) | RunOutcome::Limited(error) | RunOutcome::ResultUnknown(error)) =
        outcome
    else {
        return None;
    };
    Some(if let agent::AgentError::Provider(provider) = error {
        provider.code()
    } else {
        error.code()
    })
}

fn report_mentions_source(report: &str, source: &str) -> bool {
    report.contains(source) || report.contains(&format!("legacy/{source}"))
}

fn push_omission(omissions: &mut Vec<LegacyMigrationDiagnostic>, path: &str, code: &str) {
    omissions.push(LegacyMigrationDiagnostic::new(
        path.to_owned(),
        code.to_owned(),
        project_model::Severity::Warning,
    ));
}

async fn validate_migration_adoptions(
    snapshot: &crate::semantic::SemanticSnapshot,
    workspace: &Workspace,
    adoptions: &[LegacyMigrationAdoption],
    diagnostics: &mut Vec<LegacyMigrationDiagnostic>,
) {
    let mut nodes = BTreeSet::new();
    for adoption in adoptions {
        let path = adoption.source();
        let Ok(node) = SymbolId::parse(adoption.node()) else {
            push_invalid_adoption(diagnostics, path);
            continue;
        };
        if !nodes.insert(node.as_str().to_owned()) {
            push_invalid_adoption(diagnostics, path);
            continue;
        }
        let Some(row) = snapshot.core().symbols().find(|row| {
            row.members().is_empty()
                && row.root() == &node
                && row.category() == project_model::SymbolCategory::GenerationNode
        }) else {
            push_invalid_adoption(diagnostics, path);
            continue;
        };
        if row.generation_kind().is_none() || row.generation_locked() {
            push_invalid_adoption(diagnostics, path);
            continue;
        }
        let Ok(source) = WorkspacePath::parse(adoption.source()) else {
            push_invalid_adoption(diagnostics, path);
            continue;
        };
        if !source.as_str().starts_with("media/imports/") {
            push_invalid_adoption(diagnostics, path);
            continue;
        }
        let content = match workspace
            .read_limited(
                &source,
                MAX_MIGRATION_ADOPTION_BYTES,
                &CancellationToken::new(),
            )
            .await
        {
            Ok(content) => content,
            Err(_) => {
                push_invalid_adoption(diagnostics, path);
                continue;
            }
        };
        let (bytes, _) = content.into_parts();
        match adoption.output() {
            LegacyMigrationOutput::Text if std::str::from_utf8(&bytes).is_err() => {
                push_invalid_adoption(diagnostics, path);
            }
            LegacyMigrationOutput::Media => {
                let extension = source
                    .as_str()
                    .rsplit_once('.')
                    .map(|(_, extension)| extension.to_ascii_lowercase());
                if matches!(extension.as_deref(), Some("md" | "txt")) {
                    push_invalid_adoption(diagnostics, path);
                }
            }
            LegacyMigrationOutput::Text => {}
        }
    }
}

fn push_invalid_adoption(diagnostics: &mut Vec<LegacyMigrationDiagnostic>, path: &str) {
    diagnostics.push(LegacyMigrationDiagnostic::new(
        path.to_owned(),
        "app.migration_adoption_invalid".to_owned(),
        project_model::Severity::Error,
    ));
}

fn push_source_diagnostic(
    diagnostics: &mut Vec<LegacyMigrationDiagnostic>,
    path: &WorkspacePath,
    code: &str,
) {
    diagnostics.push(LegacyMigrationDiagnostic::new(
        path.as_str().to_owned(),
        code.to_owned(),
        project_model::Severity::Error,
    ));
}

fn collect_canvas_media(value: &serde_json::Value, output: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::Object(object) => {
            for (key, value) in object {
                if key == "src"
                    && let Some(source) = value.as_str()
                    && source.starts_with("media/")
                {
                    output.insert(source.to_owned());
                }
                collect_canvas_media(value, output);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_canvas_media(item, output);
            }
        }
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_) => {}
    }
}

enum MigrationReportRead {
    Text(String),
    Missing,
    Unreadable,
}

impl MigrationReportRead {
    fn text(&self) -> Option<&str> {
        match self {
            MigrationReportRead::Text(text) => Some(text.as_str()),
            MigrationReportRead::Missing | MigrationReportRead::Unreadable => None,
        }
    }

    fn into_text(self) -> Option<String> {
        match self {
            MigrationReportRead::Text(text) => Some(text),
            MigrationReportRead::Missing | MigrationReportRead::Unreadable => None,
        }
    }
}

async fn migration_report(handle: &AppHandle, session: &SessionHandle) -> MigrationReportRead {
    let (snapshot, _) = match handle.subscribe_agent_session(session).await {
        Ok(subscription) => subscription,
        Err(error) => {
            logging::warn!(error.code = %error.code(), "app.migration_report_could_not_be_read");
            return MigrationReportRead::Unreadable;
        }
    };
    match snapshot
        .messages
        .iter()
        .rev()
        .find(|message| message.role == SessionMessageRole::Assistant)
    {
        Some(message) if !message.content.trim().is_empty() => {
            MigrationReportRead::Text(message.content.clone())
        }
        Some(_) | None => MigrationReportRead::Missing,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use logging::LogConfig;

    use super::*;
    use crate::{App, AppConfig, NewSemanticProject, PlatformPorts};

    async fn start_app(root: &Path) -> App {
        let data = root.join("data");
        let installation = root.join("installation");
        for directory in [&data, &installation] {
            std::fs::create_dir_all(directory).expect("application directory");
        }
        App::start(
            AppConfig::new(
                data.clone(),
                installation,
                LogConfig::new(data.join("logs"), "test").with_stderr(false),
            )
            .with_runtime(tokio::runtime::Handle::current()),
            PlatformPorts::default(),
        )
        .await
        .expect("start app")
    }

    async fn create_project(handle: &AppHandle, root: &Path, name: &str) -> ProjectSummary {
        let directory = root.join(name);
        std::fs::create_dir(&directory).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory, name))
            .await
            .expect("create project")
    }

    async fn listed(handle: &AppHandle, directory: &Path) -> bool {
        let canonical = canonical_project_directory(directory);
        handle
            .list_projects()
            .await
            .expect("list projects")
            .iter()
            .any(|project| project.directory() == canonical || project.directory() == directory)
    }

    #[tokio::test]
    async fn delete_project_without_trash_keeps_files_and_removes_registration() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "kept-files").await;
        handle.close_project().await.expect("close project");
        let called = Arc::new(AtomicBool::new(false));
        let trashed = called.clone();
        handle
            .delete_project_with(project.directory(), false, move |_| {
                trashed.store(true, Ordering::Relaxed);
                Ok(())
            })
            .await
            .expect("delete project");
        assert!(!called.load(Ordering::Relaxed));
        assert!(!listed(&handle, project.directory()).await);
        assert!(project.directory().join("openflow.toml").exists());
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn delete_project_with_trash_moves_the_folder_and_removes_registration() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "trashed-project").await;
        handle.close_project().await.expect("close project");
        let source = project.directory().to_path_buf();
        let trash_directory = temp.path().join("trash");
        std::fs::create_dir_all(&trash_directory).expect("trash directory");
        let destination = trash_directory.join("trashed-project");
        let observed = Arc::new(std::sync::Mutex::new(None));
        let recorded = observed.clone();
        let moved = destination.clone();
        handle
            .delete_project_with(&source, true, move |path| {
                *recorded.lock().expect("trash path") = Some(path.to_path_buf());
                std::fs::rename(path, &moved).map_err(|error| error.to_string())
            })
            .await
            .expect("delete project");
        assert_eq!(
            observed.lock().expect("trash path").as_deref(),
            Some(source.as_path())
        );
        assert!(!source.exists());
        assert!(destination.join("openflow.toml").exists());
        assert!(!listed(&handle, &source).await);
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn trash_failure_keeps_the_project_registered() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "trash-failure").await;
        handle.close_project().await.expect("close project");
        let error = handle
            .delete_project_with(project.directory(), true, |_| {
                Err("trash is unavailable".to_owned())
            })
            .await
            .expect_err("trash failure");
        assert_eq!(error.code().as_str(), "app.project_trash_failed");
        assert!(listed(&handle, project.directory()).await);
        assert!(project.directory().join("openflow.toml").exists());
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn delete_project_refuses_the_open_project_before_trashing() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "open-project").await;
        let called = Arc::new(AtomicBool::new(false));
        let trashed = called.clone();
        let error = handle
            .delete_project_with(project.directory(), true, move |_| {
                trashed.store(true, Ordering::Relaxed);
                Ok(())
            })
            .await
            .expect_err("open project");
        assert_eq!(error.code().as_str(), "app.project_is_open");
        assert!(!called.load(Ordering::Relaxed));
        assert!(listed(&handle, project.directory()).await);
        app.shutdown().await.expect("shutdown");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn delete_project_refuses_a_symlink() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "symlink-target").await;
        handle.close_project().await.expect("close project");
        let link = temp.path().join("project-link");
        std::os::unix::fs::symlink(project.directory(), &link).expect("project symlink");
        let error = handle
            .delete_project_with(&link, true, |_| Ok(()))
            .await
            .expect_err("symlink project");
        assert_eq!(error.code().as_str(), "workspace.symlink_rejected");
        assert!(listed(&handle, project.directory()).await);
        assert!(project.directory().join("openflow.toml").exists());
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn delete_project_refuses_a_folder_without_a_manifest() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "not-a-project").await;
        handle.close_project().await.expect("close project");
        std::fs::remove_file(project.directory().join("openflow.toml"))
            .expect("remove project manifest");
        let error = handle
            .delete_project_with(project.directory(), true, |_| Ok(()))
            .await
            .expect_err("folder without a manifest");
        assert_eq!(error.code().as_str(), "app.project_not_openflow");
        assert!(listed(&handle, project.directory()).await);
        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn delete_project_removes_a_registration_whose_folder_is_gone() {
        let temp = tempfile::tempdir().expect("temporary root");
        let mut app = start_app(temp.path()).await;
        let handle = app.handle();
        let project = create_project(&handle, temp.path(), "missing-project").await;
        handle.close_project().await.expect("close project");
        std::fs::remove_dir_all(project.directory()).expect("remove project directory");
        let called = Arc::new(AtomicBool::new(false));
        let trashed = called.clone();
        handle
            .delete_project_with(project.directory(), true, move |_| {
                trashed.store(true, Ordering::Relaxed);
                Ok(())
            })
            .await
            .expect("delete missing project");
        assert!(!called.load(Ordering::Relaxed));
        assert!(!listed(&handle, project.directory()).await);
        app.shutdown().await.expect("shutdown");
    }
}
