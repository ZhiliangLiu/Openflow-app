use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use project_model::ManifestEdit;
use project_model::parse_manifest;
use types::CancellationToken;
use uuid::Uuid;
use workspace::FileRevision;
use workspace::ProjectChange;
use workspace::ProjectWriteBatch;
use workspace::Workspace;
use workspace::WorkspaceEntryKey;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WriteMode;

use crate::project_trash::TRASH_DIRECTORY;
use crate::semantic::is_semantic_source_path;
use crate::*;

const MAXIMUM_UNDO_STEPS: usize = 256;
const MAXIMUM_UNDO_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TransactionId {
    text: String,
}

impl TransactionId {
    pub fn new() -> Self {
        Self {
            text: Uuid::now_v7().hyphenated().to_string(),
        }
    }

    pub fn parse(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl Default for TransactionId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for TransactionId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProjectEpoch {
    project: ProjectId,
    session: u64,
}

impl ProjectEpoch {
    pub fn new(project: ProjectId, session: u64) -> Self {
        Self { project, session }
    }

    pub fn project(&self) -> &ProjectId {
        &self.project
    }

    pub fn session(&self) -> u64 {
        self.session
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ProjectPatch {
    Write {
        path: WorkspacePath,
        bytes: Arc<[u8]>,
        expected: Option<FileRevision>,
    },
    Text {
        path: WorkspacePath,
        expected: FileRevision,
        range: Range<usize>,
        expected_text: String,
        replacement: String,
    },
    Manifest {
        expected: FileRevision,
        edits: Vec<ManifestEdit>,
    },
    Canvas {
        path: WorkspacePath,
        expected: FileRevision,
        patches: Vec<canvas::ViewPatch>,
    },
    Delete {
        path: WorkspacePath,
        expected: FileRevision,
    },
    MoveFile {
        from: WorkspacePath,
        to: WorkspacePath,
        expected: FileRevision,
    },
}

impl ProjectPatch {
    pub fn write(
        path: WorkspacePath,
        bytes: impl Into<Arc<[u8]>>,
        expected: Option<FileRevision>,
    ) -> Self {
        Self::Write {
            path,
            bytes: bytes.into(),
            expected,
        }
    }

    pub fn text(
        path: WorkspacePath,
        expected: FileRevision,
        range: Range<usize>,
        expected_text: impl Into<String>,
        replacement: impl Into<String>,
    ) -> Self {
        Self::Text {
            path,
            expected,
            range,
            expected_text: expected_text.into(),
            replacement: replacement.into(),
        }
    }

    pub fn manifest(expected: FileRevision, edits: Vec<ManifestEdit>) -> Self {
        Self::Manifest { expected, edits }
    }

    pub fn canvas(
        path: WorkspacePath,
        expected: FileRevision,
        patches: Vec<canvas::ViewPatch>,
    ) -> Self {
        Self::Canvas {
            path,
            expected,
            patches,
        }
    }

    pub fn delete(path: WorkspacePath, expected: FileRevision) -> Self {
        Self::Delete { path, expected }
    }

    pub fn move_file(from: WorkspacePath, to: WorkspacePath, expected: FileRevision) -> Self {
        Self::MoveFile { from, to, expected }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ProjectTransaction {
    epoch: Option<ProjectEpoch>,
    patches: Vec<ProjectPatch>,
    record_history: bool,
}

impl Default for ProjectTransaction {
    fn default() -> Self {
        Self {
            epoch: None,
            patches: Vec::new(),
            record_history: true,
        }
    }
}

impl ProjectTransaction {
    pub fn new(epoch: ProjectEpoch) -> Self {
        Self {
            epoch: Some(epoch),
            patches: Vec::new(),
            record_history: true,
        }
    }

    pub fn without_undo(mut self) -> Self {
        self.record_history = false;
        self
    }

    pub fn with_patch(mut self, patch: ProjectPatch) -> Self {
        self.patches.push(patch);
        self
    }

    pub fn with_patches(mut self, patches: impl IntoIterator<Item = ProjectPatch>) -> Self {
        self.patches.extend(patches);
        self
    }

    pub fn epoch(&self) -> Option<&ProjectEpoch> {
        self.epoch.as_ref()
    }

    pub fn patches(&self) -> &[ProjectPatch] {
        &self.patches
    }

    pub fn records_history(&self) -> bool {
        self.record_history
    }

    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TransactionReceipt {
    transaction: TransactionId,
    version: u64,
    snapshot_version: u64,
    paths: Vec<WorkspacePath>,
    can_undo: bool,
    can_redo: bool,
}

impl TransactionReceipt {
    pub fn transaction(&self) -> &TransactionId {
        &self.transaction
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn snapshot_version(&self) -> u64 {
        self.snapshot_version
    }

    pub fn paths(&self) -> &[WorkspacePath] {
        &self.paths
    }

    pub fn can_undo(&self) -> bool {
        self.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.can_redo
    }
}

#[derive(Clone)]
pub(crate) struct StepFile {
    pub(crate) path: WorkspacePath,
    pub(crate) before: Option<Arc<[u8]>>,
    pub(crate) before_revision: Option<FileRevision>,
    pub(crate) after: Option<Arc<[u8]>>,
    pub(crate) after_revision: Option<FileRevision>,
    pub(crate) moved_from: Option<WorkspacePath>,
}

#[derive(Clone)]
pub(crate) struct UndoStep {
    id: String,
    files: Vec<StepFile>,
}

impl UndoStep {
    fn byte_size(&self) -> usize {
        self.files
            .iter()
            .map(|file| {
                file.before.as_ref().map_or(0, |bytes| bytes.len())
                    + file.after.as_ref().map_or(0, |bytes| bytes.len())
            })
            .sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryOutcome {
    Record,
    Publish,
    Undo,
    Redo,
}

#[derive(Default)]
pub(crate) struct UndoStack {
    undo: Vec<UndoStep>,
    redo: Vec<UndoStep>,
    undo_bytes: usize,
    redo_bytes: usize,
}

impl UndoStack {
    pub(crate) fn record(&mut self, files: Vec<StepFile>) {
        self.redo_bytes = 0;
        self.redo.clear();
        let step = UndoStep {
            id: TransactionId::new().as_str().to_owned(),
            files,
        };
        if step.files.is_empty() {
            return;
        }
        let size = step.byte_size();
        if size > MAXIMUM_UNDO_BYTES {
            logging::debug!(
                bytes = u64::try_from(size).unwrap_or(u64::MAX),
                "undo step exceeds the memory budget"
            );
            return;
        }
        self.undo_bytes = self.undo_bytes.saturating_add(size);
        self.undo.push(step);
        while self.undo.len() > MAXIMUM_UNDO_STEPS || self.undo_bytes > MAXIMUM_UNDO_BYTES {
            let removed = self.undo.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(removed.byte_size());
        }
    }

    pub(crate) fn peek_undo(&self) -> Option<&UndoStep> {
        self.undo.last()
    }

    pub(crate) fn peek_redo(&self) -> Option<&UndoStep> {
        self.redo.last()
    }

    pub(crate) fn undo_succeeded(&mut self) {
        if let Some(step) = self.undo.pop() {
            self.undo_bytes = self.undo_bytes.saturating_sub(step.byte_size());
            self.redo_bytes = self.redo_bytes.saturating_add(step.byte_size());
            self.redo.push(step);
        }
    }

    pub(crate) fn redo_succeeded(&mut self) {
        if let Some(step) = self.redo.pop() {
            self.redo_bytes = self.redo_bytes.saturating_sub(step.byte_size());
            self.undo_bytes = self.undo_bytes.saturating_add(step.byte_size());
            self.undo.push(step);
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

struct WorkingFile {
    original: Option<Arc<[u8]>>,
    original_revision: Option<FileRevision>,
    entry: Option<WorkspaceEntryKey>,
    current: Option<Arc<[u8]>>,
}

impl WorkingFile {
    fn revision(&self) -> Option<FileRevision> {
        self.current
            .as_ref()
            .map(|bytes| FileRevision::from_bytes(bytes))
    }
}

struct WorkingSet {
    workspace: Workspace,
    files: BTreeMap<String, WorkingFile>,
}

enum MutationChange {
    Write {
        bytes: Arc<[u8]>,
        entry: Option<WorkspaceEntryKey>,
    },
    Delete,
    Move {
        from: WorkspacePath,
    },
}

struct Mutation {
    path: WorkspacePath,
    expected: Option<FileRevision>,
    change: MutationChange,
}

enum ApplyFailure {
    Conflict(Vec<WorkspacePath>),
    Error(AppError),
}

impl From<WorkspaceError> for ApplyFailure {
    fn from(error: WorkspaceError) -> Self {
        Self::Error(error.into())
    }
}

impl From<AppError> for ApplyFailure {
    fn from(error: AppError) -> Self {
        Self::Error(error)
    }
}

impl WorkingSet {
    fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            files: BTreeMap::new(),
        }
    }

    async fn load(&mut self, path: &WorkspacePath) -> Result<(), ApplyFailure> {
        if self.files.contains_key(path.as_str()) {
            return Ok(());
        }
        let cancel = CancellationToken::new();
        let file = match self.workspace.read(path, &cancel).await {
            Ok(content) => {
                let entry = content.entry_key().clone();
                let (bytes, revision) = content.into_parts();
                let bytes: Arc<[u8]> = Arc::from(bytes);
                WorkingFile {
                    original: Some(Arc::clone(&bytes)),
                    original_revision: Some(revision),
                    entry: Some(entry),
                    current: Some(bytes),
                }
            }
            Err(WorkspaceError::NotFound) => WorkingFile {
                original: None,
                original_revision: None,
                entry: None,
                current: None,
            },
            Err(error) => return Err(error.into()),
        };
        self.files.insert(path.as_str().to_owned(), file);
        Ok(())
    }

    fn file(&self, path: &WorkspacePath) -> Result<&WorkingFile, ApplyFailure> {
        self.files
            .get(path.as_str())
            .ok_or_else(|| ApplyFailure::Error(app_error("app.semantic_transaction_invalid")))
    }

    fn file_mut(&mut self, path: &WorkspacePath) -> Result<&mut WorkingFile, ApplyFailure> {
        self.files
            .get_mut(path.as_str())
            .ok_or_else(|| ApplyFailure::Error(app_error("app.semantic_transaction_invalid")))
    }

    fn conflict(&self, path: &WorkspacePath) -> ApplyFailure {
        ApplyFailure::Conflict(vec![path.clone()])
    }

    fn require_revision(
        &mut self,
        path: &WorkspacePath,
        expected: &FileRevision,
    ) -> Result<(), ApplyFailure> {
        let revision = self.file(path)?.revision();
        match revision {
            Some(revision) if &revision == expected => Ok(()),
            _ => Err(self.conflict(path)),
        }
    }

    fn require_absent(&mut self, path: &WorkspacePath) -> Result<(), ApplyFailure> {
        if self.file(path)?.current.is_some() {
            return Err(self.conflict(path));
        }
        Ok(())
    }

    async fn apply(
        &mut self,
        patch: &ProjectPatch,
        cancel: &CancellationToken,
    ) -> Result<(), ApplyFailure> {
        if cancel.is_cancelled() {
            return Err(ApplyFailure::Error(app_error("app.cancelled")));
        }
        match patch {
            ProjectPatch::Write {
                path,
                bytes,
                expected,
            } => {
                self.load(path).await?;
                match expected {
                    Some(expected) => self.require_revision(path, expected)?,
                    None => self.require_absent(path)?,
                }
                self.file_mut(path)?.current = Some(Arc::clone(bytes));
                Ok(())
            }
            ProjectPatch::Text {
                path,
                expected,
                range,
                expected_text,
                replacement,
            } => {
                self.load(path).await?;
                self.require_revision(path, expected)?;
                let current = match &self.file(path)?.current {
                    Some(current) => Arc::clone(current),
                    None => return Err(self.conflict(path)),
                };
                let end = range.end;
                if end > current.len() || range.start > end {
                    return Err(self.conflict(path));
                }
                if &current[range.clone()] != expected_text.as_bytes() {
                    return Err(self.conflict(path));
                }
                let mut updated =
                    Vec::with_capacity(current.len() - range.len() + replacement.len());
                updated.extend_from_slice(&current[..range.start]);
                updated.extend_from_slice(replacement.as_bytes());
                updated.extend_from_slice(&current[end..]);
                self.file_mut(path)?.current = Some(Arc::from(updated));
                Ok(())
            }
            ProjectPatch::Manifest { expected, edits } => {
                let path = WorkspacePath::parse(crate::semantic::MANIFEST_PATH_TEXT)
                    .map_err(ApplyFailure::from)?;
                self.load(&path).await?;
                self.require_revision(&path, expected)?;
                let current = match &self.file(&path)?.current {
                    Some(current) => Arc::clone(current),
                    None => return Err(self.conflict(&path)),
                };
                let text = std::str::from_utf8(&current).map_err(|_| {
                    ApplyFailure::Error(app_error("project_model.invalid_manifest"))
                })?;
                let updated = project_model::update_manifest(text, expected.as_str(), edits)
                    .map_err(|error| {
                        let mut builder = AppError::builder(ErrorCode::from_static(
                            "project_model.invalid_manifest",
                        ));
                        for diagnostic in error.diagnostics() {
                            builder =
                                builder.cause(ErrorCode::from_static(diagnostic.code().as_str()));
                        }
                        ApplyFailure::Error(builder.build())
                    })?;
                self.file_mut(&path)?.current = Some(Arc::from(updated.source().as_bytes()));
                Ok(())
            }
            ProjectPatch::Canvas {
                path,
                expected,
                patches,
            } => {
                self.load(path).await?;
                self.require_revision(path, expected)?;
                let current = match &self.file(path)?.current {
                    Some(current) => Arc::clone(current),
                    None => return Err(self.conflict(path)),
                };
                let document = CanvasDocumentV2::parse(&current)
                    .map_err(|error| ApplyFailure::Error(error.into()))?;
                let mut session = CanvasSessionV2::open(document);
                let patch = CanvasPatch::new(0).with_patches(patches.clone());
                session
                    .apply(patch)
                    .map_err(|error| ApplyFailure::Error(error.into()))?;
                let bytes = session
                    .document()
                    .to_bytes()
                    .map_err(|error| ApplyFailure::Error(error.into()))?;
                self.file_mut(path)?.current = Some(Arc::from(bytes));
                Ok(())
            }
            ProjectPatch::Delete { path, expected } => {
                self.load(path).await?;
                self.require_revision(path, expected)?;
                self.file_mut(path)?.current = None;
                Ok(())
            }
            ProjectPatch::MoveFile { from, to, expected } => {
                self.load(from).await?;
                self.load(to).await?;
                self.require_revision(from, expected)?;
                self.require_absent(to)?;
                let bytes = match &self.file(from)?.current {
                    Some(bytes) => Arc::clone(bytes),
                    None => return Err(self.conflict(from)),
                };
                self.file_mut(from)?.current = None;
                self.file_mut(to)?.current = Some(bytes);
                Ok(())
            }
        }
    }

    fn validate_manifest(&self, expected: &ProjectManifest) -> Result<(), ApplyFailure> {
        let Some(file) = self.files.get(crate::semantic::MANIFEST_PATH_TEXT) else {
            return Ok(());
        };
        let Some(bytes) = &file.current else {
            return Err(ApplyFailure::Error(app_error(
                "project_model.invalid_manifest",
            )));
        };
        let text = std::str::from_utf8(bytes)
            .map_err(|_| ApplyFailure::Error(app_error("project_model.invalid_manifest")))?;
        let revision = FileRevision::from_bytes(bytes);
        let (manifest, _) = parse_manifest(text, revision.as_str()).into_parts();
        let Some(manifest) = manifest else {
            return Err(ApplyFailure::Error(app_error(
                "project_model.invalid_manifest",
            )));
        };
        if manifest.id() != expected.id() {
            return Err(ApplyFailure::Error(app_error(
                "project_model.manifest.identity_changed",
            )));
        }
        if manifest.schema_version() != expected.schema_version()
            || manifest.created_at() != expected.created_at()
            || manifest.created_with() != expected.created_with()
        {
            return Err(ApplyFailure::Error(app_error(
                "project_model.manifest.read_only_field",
            )));
        }
        Ok(())
    }

    fn mutations(&self) -> Vec<Mutation> {
        let mut writes = Vec::new();
        let mut deletions = Vec::new();
        for (path, file) in &self.files {
            let Ok(path) = WorkspacePath::parse(path) else {
                continue;
            };
            match (&file.original, &file.current) {
                (None, None) => {}
                (Some(before), Some(after)) => {
                    if before.as_ref() != after.as_ref() {
                        writes.push((
                            path,
                            Arc::clone(after),
                            file.original_revision.clone(),
                            file.entry.clone(),
                        ));
                    }
                }
                (Some(before), None) => {
                    deletions.push((path, Arc::clone(before), file.original_revision.clone()));
                }
                (None, Some(after)) => {
                    writes.push((path, Arc::clone(after), None, None));
                }
            }
        }
        let mut mutations = Vec::new();
        for (path, bytes, expected, entry) in writes {
            if expected.is_none() {
                let revision = FileRevision::from_bytes(&bytes);
                let paired = deletions
                    .iter()
                    .position(|deletion| deletion.2.as_ref() == Some(&revision));
                if let Some(index) = paired {
                    let deletion = deletions.remove(index);
                    mutations.push(Mutation {
                        path,
                        expected: deletion.2,
                        change: MutationChange::Move { from: deletion.0 },
                    });
                    continue;
                }
            }
            mutations.push(Mutation {
                path,
                expected,
                change: MutationChange::Write { bytes, entry },
            });
        }
        for (path, _bytes, expected) in deletions {
            mutations.push(Mutation {
                path,
                expected,
                change: MutationChange::Delete,
            });
        }
        mutations
    }
}

impl AppHandle {
    pub async fn commit_project_edit(
        &self,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.commit_inner(edit, cancel).await })
            .await
    }

    pub async fn undo_project(&self) -> Result<Option<TransactionReceipt>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.history_inner(false).await })
            .await
    }

    pub async fn redo_project(&self) -> Result<Option<TransactionReceipt>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.history_inner(true).await })
            .await
    }

    async fn commit_inner(
        &self,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let (project_id, workspace, semantic) = self.transaction_target(edit.epoch())?;
        let lane = Arc::clone(&semantic);
        let _lane = lane.lane.lock().await;
        self.commit_locked_inner(project_id, workspace, semantic, edit, cancel)
            .await
    }

    pub(crate) async fn commit_locked(
        &self,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let (project_id, workspace, semantic) = self.transaction_target(edit.epoch())?;
        self.commit_locked_inner(project_id, workspace, semantic, edit, cancel)
            .await
    }

    async fn commit_locked_inner(
        &self,
        project_id: u64,
        workspace: Workspace,
        semantic: Arc<crate::semantic::SemanticProject>,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let epoch = edit
            .epoch()
            .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        self.validate_epoch(&semantic, Some(epoch))?;
        if semantic.identity_changed() {
            return Err(app_error("project_model.manifest.identity_changed"));
        }
        semantic.history.note_activity();
        let record_history = edit.records_history();
        let transaction = TransactionId::new();
        let expected_manifest = semantic.manifest();
        let mut working = WorkingSet::new(workspace);
        for patch in edit.patches() {
            working.apply(patch, &cancel).await.map_err(|failure| {
                self.failure_error(semantic.epoch().project(), &transaction, failure)
            })?;
        }
        working
            .validate_manifest(&expected_manifest)
            .map_err(|failure| {
                self.failure_error(semantic.epoch().project(), &transaction, failure)
            })?;
        let mutations = working.mutations();
        if mutations.is_empty() {
            return Ok(self.empty_receipt(&semantic, transaction));
        }
        let published = self
            .publish_mutations(&working.workspace, &mutations, &cancel)
            .await
            .map_err(|failure| {
                self.failure_error(semantic.epoch().project(), &transaction, failure)
            })?;
        let files = self.step_files(&working, &published);
        let paths = step_paths(&files);
        let outcome = semantic.complete_snapshot_update(
            transaction.as_str().to_owned(),
            &files,
            if record_history {
                HistoryOutcome::Record
            } else {
                HistoryOutcome::Publish
            },
        )?;
        self.after_transaction(project_id, &semantic, &files, &outcome, paths.clone())
            .await?;
        Ok(TransactionReceipt {
            transaction,
            version: outcome.history_version,
            snapshot_version: outcome.snapshot.version(),
            paths,
            can_undo: outcome.can_undo,
            can_redo: outcome.can_redo,
        })
    }

    async fn history_inner(&self, redo: bool) -> Result<Option<TransactionReceipt>, AppError> {
        let (project_id, workspace, semantic) = self.transaction_target(None)?;
        let _lane = semantic.lane.lock().await;
        if semantic.identity_changed() {
            return Err(app_error("project_model.manifest.identity_changed"));
        }
        semantic.history.note_activity();
        let step = if redo {
            semantic.redo_step()
        } else {
            semantic.undo_step()
        };
        let Some(step) = step else {
            return Ok(None);
        };
        let transaction = TransactionId::parse(step.id.clone());
        let replay = if redo {
            step.files.clone()
        } else {
            undo_files(&step.files)
        };
        for file in &replay {
            if let Some(from) = &file.moved_from
                && from
                    .as_str()
                    .strip_prefix(TRASH_DIRECTORY)
                    .is_some_and(|rest| rest.starts_with('/'))
            {
                match workspace.stat(from).await {
                    Ok(Some(_)) => {}
                    Ok(None) => return Err(app_error("project_model.media_purged")),
                    Err(error) => return Err(error.into()),
                }
            }
        }
        let mutations = replay
            .iter()
            .map(|file| match (&file.moved_from, &file.after) {
                (Some(from), _) => Mutation {
                    path: file.path.clone(),
                    expected: file.after_revision.clone(),
                    change: MutationChange::Move { from: from.clone() },
                },
                (None, Some(bytes)) => Mutation {
                    path: file.path.clone(),
                    expected: file.before_revision.clone(),
                    change: MutationChange::Write {
                        bytes: Arc::clone(bytes),
                        entry: None,
                    },
                },
                (None, None) => Mutation {
                    path: file.path.clone(),
                    expected: file.before_revision.clone(),
                    change: MutationChange::Delete,
                },
            })
            .collect::<Vec<_>>();
        let published = match self
            .publish_mutations(&workspace, &mutations, &CancellationToken::new())
            .await
        {
            Ok(published) => published,
            Err(failure) => {
                return Err(self.failure_error(semantic.epoch().project(), &transaction, failure));
            }
        };
        let files = replay
            .iter()
            .zip(published.iter())
            .map(|(file, outcome)| StepFile {
                path: file.path.clone(),
                before: file.before.clone(),
                before_revision: file.before_revision.clone(),
                after: file.after.clone(),
                after_revision: outcome.clone(),
                moved_from: file.moved_from.clone(),
            })
            .collect::<Vec<_>>();
        let outcome = if redo {
            HistoryOutcome::Redo
        } else {
            HistoryOutcome::Undo
        };
        let outcome =
            semantic.complete_snapshot_update(transaction.as_str().to_owned(), &files, outcome)?;
        let paths = step_paths(&files);
        self.after_transaction(project_id, &semantic, &files, &outcome, paths.clone())
            .await?;
        Ok(Some(TransactionReceipt {
            transaction,
            version: outcome.history_version,
            snapshot_version: outcome.snapshot.version(),
            paths,
            can_undo: outcome.can_undo,
            can_redo: outcome.can_redo,
        }))
    }

    fn transaction_target(
        &self,
        epoch: Option<&ProjectEpoch>,
    ) -> Result<(u64, Workspace, Arc<crate::semantic::SemanticProject>), AppError> {
        let state = self.state();
        state.available()?;
        let project = state.project()?;
        let semantic = project
            .semantic
            .as_ref()
            .cloned()
            .ok_or_else(|| app_error("app.semantic_project_unavailable"))?;
        if let Some(epoch) = epoch {
            if epoch.session() != project.id {
                return Err(app_error("project_model.stale_plan"));
            }
            if semantic.epoch().project() != epoch.project() {
                return Err(app_error("project_model.stale_plan"));
            }
        }
        Ok((project.id, project.workspace.clone(), semantic))
    }

    fn validate_epoch(
        &self,
        semantic: &Arc<crate::semantic::SemanticProject>,
        epoch: Option<&ProjectEpoch>,
    ) -> Result<(), AppError> {
        let Some(epoch) = epoch else {
            return Ok(());
        };
        let state = self.state();
        let project = state.project()?;
        if project.id != epoch.session() || semantic.epoch().project() != epoch.project() {
            return Err(app_error("project_model.stale_plan"));
        }
        Ok(())
    }

    fn empty_receipt(
        &self,
        semantic: &Arc<crate::semantic::SemanticProject>,
        transaction: TransactionId,
    ) -> TransactionReceipt {
        let snapshot = semantic.snapshot();
        TransactionReceipt {
            transaction,
            version: semantic.history_version(),
            snapshot_version: snapshot.version(),
            paths: Vec::new(),
            can_undo: semantic.can_undo(),
            can_redo: semantic.can_redo(),
        }
    }

    async fn publish_mutations(
        &self,
        workspace: &Workspace,
        mutations: &[Mutation],
        cancel: &CancellationToken,
    ) -> Result<Vec<Option<FileRevision>>, ApplyFailure> {
        if cancel.is_cancelled() {
            return Err(ApplyFailure::Error(app_error("app.cancelled")));
        }
        let mut outcomes = Vec::with_capacity(mutations.len());
        if mutations.len() == 1 {
            let mutation = &mutations[0];
            match &mutation.change {
                MutationChange::Write { bytes, entry } => {
                    let revision = match &mutation.expected {
                        Some(expected) => {
                            let entry = match entry {
                                Some(entry) => entry.clone(),
                                None => {
                                    let content = workspace.read(&mutation.path, cancel).await?;
                                    content.entry_key().clone()
                                }
                            };
                            workspace
                                .write_checked(
                                    &mutation.path,
                                    bytes,
                                    WriteMode::Overwrite {
                                        expected: Some(expected.clone()),
                                    },
                                    &entry,
                                )
                                .await
                                .map_err(|error| map_write_error_one(error, &mutation.path))?
                        }
                        None => workspace
                            .write(&mutation.path, bytes, WriteMode::CreateNew)
                            .await
                            .map_err(|error| map_write_error_one(error, &mutation.path))?,
                    };
                    outcomes.push(Some(revision));
                }
                MutationChange::Delete => {
                    let expected = mutation.expected.clone().ok_or_else(|| {
                        ApplyFailure::Error(app_error("app.semantic_transaction_invalid"))
                    })?;
                    let batch = ProjectWriteBatch::new()
                        .with(ProjectChange::delete(mutation.path.clone(), expected));
                    workspace
                        .publish_batch(batch, cancel)
                        .await
                        .map_err(|error| map_write_error_one(error, &mutation.path))?;
                    outcomes.push(None);
                }
                MutationChange::Move { from } => {
                    let expected = mutation.expected.clone().ok_or_else(|| {
                        ApplyFailure::Error(app_error("app.semantic_transaction_invalid"))
                    })?;
                    let batch = ProjectWriteBatch::new().with(ProjectChange::move_file(
                        from.clone(),
                        mutation.path.clone(),
                        expected.clone(),
                    ));
                    workspace
                        .publish_batch(batch, cancel)
                        .await
                        .map_err(|error| map_write_error_one(error, &mutation.path))?;
                    outcomes.push(Some(expected));
                }
            }
            return Ok(outcomes);
        }
        let paths = mutations
            .iter()
            .map(|mutation| mutation.path.clone())
            .collect::<Vec<_>>();
        let mut batch = ProjectWriteBatch::new();
        for mutation in mutations {
            match &mutation.change {
                MutationChange::Write { bytes, .. } => batch.push(ProjectChange::write(
                    mutation.path.clone(),
                    Arc::clone(bytes),
                    mutation.expected.clone(),
                )),
                MutationChange::Delete => {
                    let expected = mutation.expected.clone().ok_or_else(|| {
                        ApplyFailure::Error(app_error("app.semantic_transaction_invalid"))
                    })?;
                    batch.push(ProjectChange::delete(mutation.path.clone(), expected));
                }
                MutationChange::Move { from } => {
                    let expected = mutation.expected.clone().ok_or_else(|| {
                        ApplyFailure::Error(app_error("app.semantic_transaction_invalid"))
                    })?;
                    batch.push(ProjectChange::move_file(
                        from.clone(),
                        mutation.path.clone(),
                        expected,
                    ));
                }
            }
        }
        workspace
            .publish_batch(batch, cancel)
            .await
            .map_err(|error| map_write_error(error, &paths))?;
        for mutation in mutations {
            outcomes.push(match &mutation.change {
                MutationChange::Write { bytes, .. } => Some(FileRevision::from_bytes(bytes)),
                MutationChange::Delete => None,
                MutationChange::Move { .. } => mutation.expected.clone(),
            });
        }
        Ok(outcomes)
    }

    fn step_files(
        &self,
        working: &WorkingSet,
        published: &[Option<FileRevision>],
    ) -> Vec<StepFile> {
        let mutations = working.mutations();
        mutations
            .into_iter()
            .zip(published.iter())
            .filter_map(|(mutation, revision)| {
                if let MutationChange::Move { from } = &mutation.change {
                    let after = if is_semantic_source_path(&mutation.path)
                        || is_semantic_source_path(from)
                    {
                        working
                            .files
                            .get(mutation.path.as_str())
                            .and_then(|file| file.current.clone())
                    } else {
                        None
                    };
                    return Some(StepFile {
                        path: mutation.path,
                        before: None,
                        before_revision: None,
                        after,
                        after_revision: revision.clone(),
                        moved_from: Some(from.clone()),
                    });
                }
                let file = working.files.get(mutation.path.as_str())?;
                Some(StepFile {
                    path: mutation.path,
                    before: file.original.clone(),
                    before_revision: file.original_revision.clone(),
                    after: file.current.clone(),
                    after_revision: revision.clone(),
                    moved_from: None,
                })
            })
            .collect()
    }

    fn failure_error(
        &self,
        project: &ProjectId,
        transaction: &TransactionId,
        failure: ApplyFailure,
    ) -> AppError {
        match failure {
            ApplyFailure::Conflict(paths) => {
                let mut state = self.state();
                state.emit(AppEvent::ProjectEditConflict {
                    project: project.clone(),
                    transaction: transaction.as_str().to_owned(),
                    paths: paths.clone(),
                });
                let mut builder =
                    AppError::builder(ErrorCode::from_static("project_model.revision_conflict"));
                if let Some(path) = paths.first() {
                    builder = builder.param("path", path.as_str().to_owned());
                }
                builder.build()
            }
            ApplyFailure::Error(error) => error,
        }
    }

    async fn after_transaction(
        &self,
        project_id: u64,
        semantic: &Arc<crate::semantic::SemanticProject>,
        files: &[StepFile],
        outcome: &crate::semantic::SnapshotOutcome,
        paths: Vec<WorkspacePath>,
    ) -> Result<(), AppError> {
        {
            let mut state = self.state();
            state.emit(AppEvent::SemanticSnapshotChanged {
                project: semantic.epoch().project().clone(),
                version: outcome.snapshot.version(),
                snapshot: Arc::clone(&outcome.snapshot),
                paths,
                symbols: outcome.symbols.clone(),
            });
            state.emit(AppEvent::ProjectHistoryChanged {
                project: semantic.epoch().project().clone(),
                version: outcome.history_version,
                can_undo: semantic.can_undo(),
                can_redo: semantic.can_redo(),
            });
            let changed_summary = if let Some(project) = state
                .project
                .as_mut()
                .filter(|project| project.id == project_id)
            {
                let (_, name) = semantic.manifest_summary();
                if project.summary.name() != name {
                    project.summary = ProjectSummary::new(
                        project.summary.directory().to_path_buf(),
                        name,
                        Some(semantic.epoch().project().as_str().to_owned()),
                    );
                    Some(project.summary.clone())
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(summary) = changed_summary {
                state.emit(AppEvent::ProjectChanged(Some(summary)));
            }
        }
        let manifest_changed = files
            .iter()
            .any(|file| file.path.as_str() == crate::semantic::MANIFEST_PATH_TEXT);
        if manifest_changed {
            let (_, name) = semantic.manifest_summary();
            let directory = {
                let state = self.state();
                state
                    .project
                    .as_ref()
                    .filter(|project| project.id == project_id)
                    .map(|project| project.root.path().to_path_buf())
            };
            if let (Some(registry), Some(directory)) = (&self.0.registry, directory)
                && let Err(error) = registry.rename(&directory, &name).await
            {
                logging::warn!(
                    error.code = %error.code(),
                    "project registration name refresh failed"
                );
            }
        }
        Ok(())
    }
}

fn step_paths(files: &[StepFile]) -> Vec<WorkspacePath> {
    let mut paths = Vec::new();
    for file in files {
        if let Some(from) = &file.moved_from {
            paths.push(from.clone());
        }
        paths.push(file.path.clone());
    }
    paths
}

fn undo_files(files: &[StepFile]) -> Vec<StepFile> {
    files
        .iter()
        .map(|file| match &file.moved_from {
            Some(from) => StepFile {
                path: from.clone(),
                before: None,
                before_revision: None,
                after: file.after.clone(),
                after_revision: file.after_revision.clone(),
                moved_from: Some(file.path.clone()),
            },
            None => StepFile {
                path: file.path.clone(),
                before: file.after.clone(),
                before_revision: file.after_revision.clone(),
                after: file.before.clone(),
                after_revision: file.before_revision.clone(),
                moved_from: None,
            },
        })
        .collect()
}

fn map_write_error(error: WorkspaceError, paths: &[WorkspacePath]) -> ApplyFailure {
    match error {
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            ApplyFailure::Conflict(paths.to_vec())
        }
        error => ApplyFailure::Error(error.into()),
    }
}

fn map_write_error_one(error: WorkspaceError, path: &WorkspacePath) -> ApplyFailure {
    map_write_error(error, std::slice::from_ref(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step_file(bytes: Arc<[u8]>) -> StepFile {
        StepFile {
            path: WorkspacePath::parse("docs/large.md").expect("path"),
            before: Some(Arc::clone(&bytes)),
            before_revision: None,
            after: Some(bytes),
            after_revision: None,
            moved_from: None,
        }
    }

    #[test]
    fn undo_does_not_store_steps_over_the_memory_budget() {
        let oversized: Arc<[u8]> = Arc::from(vec![0_u8; MAXIMUM_UNDO_BYTES / 2 + 1]);
        let mut stack = UndoStack::default();
        stack.record(vec![step_file(oversized)]);
        assert!(!stack.can_undo());
        let small: Arc<[u8]> = Arc::from(vec![0_u8; 16]);
        stack.record(vec![step_file(small)]);
        assert!(stack.can_undo());
    }
}
