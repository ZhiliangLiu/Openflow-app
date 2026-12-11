use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent::SessionMessageRole;
use types::CancellationToken;
use workspace::WriteMode;

use crate::*;

const INITIAL_CANVAS: &str = "画布1.json";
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
}

impl LegacyProjectInspection {
    pub fn new(directory: PathBuf, canvas_count: usize) -> Self {
        Self {
            directory,
            canvas_count,
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn canvas_count(&self) -> usize {
        self.canvas_count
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
}

impl LegacyMigrationValidation {
    pub fn new(diagnostics: Vec<LegacyMigrationDiagnostic>, unresolved_media: Vec<String>) -> Self {
        Self {
            diagnostics,
            unresolved_media,
        }
    }

    pub fn diagnostics(&self) -> &[LegacyMigrationDiagnostic] {
        &self.diagnostics
    }

    pub fn unresolved_media(&self) -> &[String] {
        &self.unresolved_media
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
    pub async fn create_project(&self, request: NewProject) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.create_project_inner(request).await })
            .await
    }

    async fn create_project_inner(&self, request: NewProject) -> Result<ProjectSummary, AppError> {
        self.state().available()?;
        let root = WorkspaceRoot::open(&request.directory).await?;
        super::project_checks::check_project_location(&self.0, &root)?;
        let workspace = Workspace::new(root.clone());
        let empty_path = WorkspacePath::parse("")?;
        let empty = workspace.list(&empty_path).await?.is_empty();
        if !empty && request.message.is_some() {
            return Err(app_error("app.project_not_empty"));
        }
        let created = if empty {
            let path = WorkspacePath::parse(INITIAL_CANVAS)?;
            let bytes = CanvasDocument::new().to_bytes()?;
            let revision = workspace.write(&path, &bytes, WriteMode::CreateNew).await?;
            Some((path, revision))
        } else {
            None
        };
        let summary = match self
            .open_project(ProjectLocation::new(root.path().to_path_buf()))
            .await
        {
            Ok(summary) => summary,
            Err(error) => {
                if let Some((path, revision)) = &created {
                    cleanup_created_canvas(&workspace, path, revision).await;
                }
                return Err(error);
            }
        };
        if let Some(message) = request.message
            && (!message.content().trim().is_empty() || !message.attachments().is_empty())
        {
            self.store_pending_agent_message(message)?;
        }
        logging::info!("project created");
        Ok(summary)
    }

    pub async fn relocate_project(
        &self,
        previous: &Path,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        let previous = previous.to_path_buf();
        self.on_runtime(async move { handle.relocate_project_inner(&previous, location).await })
            .await
    }

    async fn relocate_project_inner(
        &self,
        previous: &Path,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let summary = self.open_project(location).await?;
        let root = {
            let state = self.state();
            state.project()?.root.clone()
        };
        self.register_relocated(&root, previous).await?;
        self.state().emit(AppEvent::ProjectsChanged);
        logging::info!("project relocated");
        Ok(summary)
    }

    async fn register_relocated(
        &self,
        root: &WorkspaceRoot,
        previous: &Path,
    ) -> Result<(), AppError> {
        let Some(registry) = &self.0.registry else {
            return Ok(());
        };
        match registry.register(root, None, Some(previous)).await {
            Ok(_) => Ok(()),
            Err(WorkspaceError::Conflict) => {
                let Some(settings) = &self.0.settings else {
                    return Err(WorkspaceError::Conflict.into());
                };
                settings.reload().await?;
                registry.register(root, None, Some(previous)).await?;
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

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
        logging::info!("project forgotten");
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
            Ok(Some(LegacyProjectInspection::new(
                directory,
                scan.canvas_count,
            )))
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
        crate::project_checks::scan_legacy_project(&source_workspace, &CancellationToken::new())
            .await?
            .ok_or_else(|| app_error("app.project_not_legacy"))?;
        let target_root = WorkspaceRoot::open(&target).await?;
        if source_root.same_directory(&target_root)
            || target_root.path().starts_with(source_root.path())
        {
            return Err(app_error("app.invalid_project_location"));
        }
        super::project_checks::check_project_location(&self.0, &target_root)?;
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
        let session = self.open_agent_session(None).await?;
        let source_directory = source_root.path().to_string_lossy().into_owned();
        let migration_source = Arc::new(LegacyMigrationSource::new(source_workspace));
        let manager = crate::adapters::run_admission::AgentManager::for_handle(self)?;
        manager.set_migration_source(session.file().clone(), Arc::clone(&migration_source));
        if let Ok(semantic) = self.semantic_project() {
            let mut local_state = semantic.local_state();
            local_state.set_migration(Some(&source_directory), Some(session.file().as_str()));
            if let Err(error) = self.save_local_project_state(local_state).await {
                logging::warn!(error.code = %error.code(), "migration source state save failed");
            }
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
        let selection = self
            .text_model_choices()
            .await?
            .first()
            .map(|choice| choice.selection().clone())
            .ok_or_else(|| app_error("app.model_unavailable"))?;
        let request = AgentMessage::new(
            session.clone(),
            UserMessage::new(message),
            RunOptions {
                delivery: None,
                selection: Some(selection),
            },
        );
        let agent_task = self.send_agent_message(request).await?;
        let handle = self.clone();
        let outcome_session = session.clone();
        let outcome_project = project.clone();
        let task = crate::project_history::task_handle(
            async move {
                let output = agent_task.result().await?;
                let report = migration_report(&handle, &outcome_session).await;
                let adoptions = parse_migration_adoptions(report.as_deref());
                let validation = handle.legacy_migration_validation_inner(&adoptions).await?;
                Ok(LegacyMigrationOutcome::new(
                    outcome_project.directory().to_path_buf(),
                    outcome_project.name().to_owned(),
                    output.outcome().clone(),
                    report,
                    validation,
                )
                .with_adoptions(adoptions))
            },
            None,
        );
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
        self.on_runtime(async move { handle.legacy_migration_validation_inner(&adoptions).await })
            .await
    }

    async fn legacy_migration_validation_inner(
        &self,
        adoptions: &[LegacyMigrationAdoption],
    ) -> Result<LegacyMigrationValidation, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let snapshot = semantic.snapshot();
        let sources = semantic.snapshot_state().sources;
        let mut diagnostics = Vec::new();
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
            let content = workspace
                .read_limited(&path, MAX_MIGRATION_CANVAS_BYTES, &CancellationToken::new())
                .await
                .ok()
                .map(|content| content.into_parts().0);
            let Some(content) = content else {
                continue;
            };
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&content) else {
                continue;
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
        Ok(LegacyMigrationValidation::new(
            diagnostics,
            unresolved_media,
        ))
    }

    pub async fn complete_legacy_migration(
        &self,
        adoptions: Vec<LegacyMigrationAdoption>,
    ) -> Result<Option<CommitSummary>, AppError> {
        let validation = self.legacy_migration_validation(&adoptions).await?;
        if !validation.is_clean() {
            return Err(app_error("app.migration_incomplete"));
        }
        for adoption in adoptions {
            self.adopt_legacy_migration_output(adoption).await?;
        }
        let validation = self.legacy_migration_validation(&[]).await?;
        if !validation.is_clean() {
            return Err(app_error("app.migration_incomplete"));
        }
        let task = self.checkpoint_project("Legacy migration".to_owned())?;
        task.result().await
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
                Err(_) => true,
            };
            Ok(ProjectDirectoryStatus::new(exists, empty, writable))
        })
        .await
    }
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

async fn cleanup_created_canvas(
    workspace: &Workspace,
    path: &WorkspacePath,
    revision: &workspace::FileRevision,
) {
    let Ok(content) = workspace
        .read(path, &types::CancellationToken::default())
        .await
    else {
        return;
    };
    let (_, current) = content.into_parts();
    if &current != revision {
        return;
    }
    let Ok(target) = workspace.prepare_deletion(path, false).await else {
        return;
    };
    if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
        logging::warn!(
            state = "degraded",
            "error.code" = %error.code(),
            "new project canvas cleanup failed"
        );
    }
}

fn parse_migration_adoptions(report: Option<&str>) -> Vec<LegacyMigrationAdoption> {
    let Some(report) = report else {
        return Vec::new();
    };
    let mut adoptions = Vec::new();
    let mut block = String::new();
    let mut in_block = false;
    for line in report.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_block {
                collect_migration_adoptions(&block, &mut adoptions);
                block.clear();
                in_block = false;
            } else {
                in_block = true;
            }
            continue;
        }
        if in_block {
            block.push_str(line);
            block.push('\n');
        }
    }
    adoptions
}

fn collect_migration_adoptions(block: &str, adoptions: &mut Vec<LegacyMigrationAdoption>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(block) else {
        return;
    };
    let Some(items) = value
        .get("adoptedOutputs")
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    for item in items {
        let Some(node) = item.get("node").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(source) = item.get("source").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let output = match item.get("kind").and_then(serde_json::Value::as_str) {
            Some("text") => LegacyMigrationOutput::Text,
            Some("media") => LegacyMigrationOutput::Media,
            Some(_) => continue,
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
        let Some(row) = snapshot.row(node.as_str()) else {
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

async fn migration_report(handle: &AppHandle, session: &SessionHandle) -> Option<String> {
    let (snapshot, _) = handle.subscribe_agent_session(session).await.ok()?;
    snapshot
        .messages
        .iter()
        .rev()
        .find(|message| message.role == SessionMessageRole::Assistant)
        .map(|message| message.content.clone())
        .filter(|content| !content.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cleanup_removes_only_the_unchanged_new_canvas() {
        let directory = tempfile::tempdir().expect("project");
        let workspace = Workspace::new(
            WorkspaceRoot::open(directory.path())
                .await
                .expect("workspace"),
        );
        let path = WorkspacePath::parse(INITIAL_CANVAS).expect("path");
        let revision = workspace
            .write(&path, b"created", WriteMode::CreateNew)
            .await
            .expect("write");
        cleanup_created_canvas(&workspace, &path, &revision).await;
        assert!(workspace.stat(&path).await.expect("stat").is_none());

        let other = WorkspacePath::parse("other.json").expect("path");
        let old = workspace
            .write(&other, b"old", WriteMode::CreateNew)
            .await
            .expect("write");
        workspace
            .write(&other, b"new", WriteMode::Overwrite { expected: None })
            .await
            .expect("overwrite");
        cleanup_created_canvas(&workspace, &other, &old).await;
        assert!(workspace.stat(&other).await.expect("stat").is_some());
    }
}
