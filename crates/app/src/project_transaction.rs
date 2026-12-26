use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use project_model::CONTINUITY_LEDGER_PATH;
use project_model::Diagnostic;
use project_model::ManifestEdit;
use project_model::parse_manifest;
use types::CancellationToken;
use types::RunId;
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
const MAXIMUM_REBASE_SCALARS: usize = 1_000_000;
const MAXIMUM_REBASE_EDITS: usize = 4_000;
const MAXIMUM_TRACE_CELLS: usize = 8_000_000;
const CONFLICT_FRAGMENT_CHARACTERS: usize = 120;
const PRIVATE_SEGMENTS: [&str; 3] = [".git", ".agent", ".openflow"];
const RESERVED_ROOT_SEGMENTS: [&str; 2] = ["legacy", "results"];

pub(crate) fn is_reserved_agent_path(path: &WorkspacePath) -> bool {
    let segments = path.as_str().split('/').collect::<Vec<_>>();
    let matches_any =
        |segment: &str, names: &[&str]| names.iter().any(|name| segment.eq_ignore_ascii_case(name));
    path.as_str().is_empty()
        || path.as_str().eq_ignore_ascii_case(CONTINUITY_LEDGER_PATH)
        || matches_any(segments[0], &RESERVED_ROOT_SEGMENTS)
        || segments
            .iter()
            .any(|segment| matches_any(segment, &PRIVATE_SEGMENTS))
        || (segments.len() >= 4
            && segments[0].eq_ignore_ascii_case("canvases")
            && segments[2].eq_ignore_ascii_case("results"))
}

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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AgentTurnKey {
    run: RunId,
    message: String,
}

impl AgentTurnKey {
    pub fn new(run: RunId, message: impl Into<String>) -> Self {
        Self {
            run,
            message: message.into(),
        }
    }

    pub fn run(&self) -> &RunId {
        &self.run
    }

    pub fn message(&self) -> &str {
        &self.message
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
pub(crate) struct ConflictRanges {
    pub(crate) ranges: Vec<Range<usize>>,
    pub(crate) fragment: String,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AgentEditConflict {
    path: WorkspacePath,
    revision: Option<FileRevision>,
    latest: Option<Arc<[u8]>>,
    ranges: Vec<Range<usize>>,
    fragment: String,
}

impl AgentEditConflict {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> Option<&FileRevision> {
        self.revision.as_ref()
    }

    pub fn latest(&self) -> Option<&[u8]> {
        self.latest.as_deref()
    }

    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    pub fn fragment(&self) -> &str {
        &self.fragment
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum AgentEditError {
    Error(AppError),
    Conflict(AgentEditConflict),
    Manifest(Vec<Diagnostic>),
}

impl AgentEditError {
    pub fn into_app_error(self) -> AppError {
        match self {
            Self::Error(error) => error,
            Self::Conflict(conflict) => {
                let mut builder =
                    AppError::builder(ErrorCode::from_static("project_model.revision_conflict"));
                builder = builder.param("path", conflict.path.as_str().to_owned());
                builder.build()
            }
            Self::Manifest(diagnostics) => {
                let mut builder =
                    AppError::builder(ErrorCode::from_static("project_model.invalid_manifest"));
                for diagnostic in diagnostics {
                    builder = builder.cause(ErrorCode::from_static(diagnostic.code().as_str()));
                }
                builder.build()
            }
        }
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        match self {
            Self::Manifest(diagnostics) => diagnostics,
            Self::Error(_) | Self::Conflict(_) => &[],
        }
    }
}

impl From<AppError> for AgentEditError {
    fn from(error: AppError) -> Self {
        Self::Error(error)
    }
}

impl From<WorkspaceError> for AgentEditError {
    fn from(error: WorkspaceError) -> Self {
        Self::Error(error.into())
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
    AgentReplace {
        path: WorkspacePath,
        observed: Arc<[u8]>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
        bytes: Arc<[u8]>,
    },
    AgentCreate {
        path: WorkspacePath,
        bytes: Arc<[u8]>,
    },
    AgentDelete {
        path: WorkspacePath,
        observed: Arc<[u8]>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
    },
    AgentMove {
        from: WorkspacePath,
        to: WorkspacePath,
        observed: Arc<[u8]>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
        bytes: Arc<[u8]>,
    },
    TrustedResultMove {
        from: WorkspacePath,
        to: WorkspacePath,
        observed: Arc<[u8]>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
        bytes: Arc<[u8]>,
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

    pub fn agent_replace(
        path: WorkspacePath,
        observed: impl Into<Arc<[u8]>>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
        bytes: impl Into<Arc<[u8]>>,
    ) -> Self {
        Self::AgentReplace {
            path,
            observed: observed.into(),
            revision,
            entry,
            bytes: bytes.into(),
        }
    }

    pub fn agent_create(path: WorkspacePath, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::AgentCreate {
            path,
            bytes: bytes.into(),
        }
    }

    pub fn agent_delete(
        path: WorkspacePath,
        observed: impl Into<Arc<[u8]>>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
    ) -> Self {
        Self::AgentDelete {
            path,
            observed: observed.into(),
            revision,
            entry,
        }
    }

    pub fn agent_move(
        from: WorkspacePath,
        to: WorkspacePath,
        observed: impl Into<Arc<[u8]>>,
        revision: FileRevision,
        entry: Option<WorkspaceEntryKey>,
        bytes: impl Into<Arc<[u8]>>,
    ) -> Self {
        Self::AgentMove {
            from,
            to,
            observed: observed.into(),
            revision,
            entry,
            bytes: bytes.into(),
        }
    }

    pub(crate) fn trusted_result_move(
        from: WorkspacePath,
        to: WorkspacePath,
        observed: impl Into<Arc<[u8]>>,
        revision: FileRevision,
        bytes: impl Into<Arc<[u8]>>,
    ) -> Self {
        Self::TrustedResultMove {
            from,
            to,
            observed: observed.into(),
            revision,
            entry: None,
            bytes: bytes.into(),
        }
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
    recorded_in_history: bool,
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

    pub fn recorded_in_history(&self) -> bool {
        self.recorded_in_history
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
    segments: Vec<Vec<StepFile>>,
}

impl UndoStep {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    fn byte_size(&self) -> usize {
        self.segments
            .iter()
            .flatten()
            .map(file_byte_size)
            .sum::<usize>()
    }
}

fn file_byte_size(file: &StepFile) -> usize {
    file.before.as_ref().map_or(0, |bytes| bytes.len())
        + file.after.as_ref().map_or(0, |bytes| bytes.len())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryOutcome {
    Record,
    Publish,
    Undo,
    Redo,
    Agent,
}

#[derive(Default)]
struct PendingTurn {
    segments: Vec<Vec<StepFile>>,
    bytes: usize,
}

#[derive(Default)]
pub(crate) struct UndoStack {
    undo: Vec<UndoStep>,
    redo: Vec<UndoStep>,
    undo_bytes: usize,
    redo_bytes: usize,
    pending: HashMap<AgentTurnKey, PendingTurn>,
    pending_order: VecDeque<AgentTurnKey>,
    pending_bytes: usize,
    sealed: HashSet<AgentTurnKey>,
}

impl UndoStack {
    pub(crate) fn record(&mut self, transaction: &str, files: Vec<StepFile>) -> bool {
        if files.is_empty() {
            return false;
        }
        self.redo_bytes = 0;
        self.redo.clear();
        self.push_undo(UndoStep {
            id: transaction.to_owned(),
            segments: vec![files],
        })
    }

    pub(crate) fn append_agent_step(&mut self, turn: &AgentTurnKey, files: Vec<StepFile>) {
        if files.is_empty() {
            return;
        }
        if self.sealed.contains(turn) {
            logging::warn!(
                count = files.len() as u64,
                "app.agent_turn_history_is_sealed"
            );
            return;
        }
        let size = files.iter().map(file_byte_size).sum::<usize>();
        let is_new = !self.pending.contains_key(turn);
        let entry = self.pending.entry(turn.clone()).or_default();
        if is_new {
            self.pending_order.push_back(turn.clone());
        }
        entry.bytes = entry.bytes.saturating_add(size);
        entry.segments.push(files);
        self.pending_bytes = self.pending_bytes.saturating_add(size);
        self.trim_pending();
    }

    fn trim_pending(&mut self) {
        while self.pending_bytes > MAXIMUM_UNDO_BYTES {
            let Some(oldest) = self.pending_order.pop_front() else {
                break;
            };
            if let Some(removed) = self.pending.remove(&oldest) {
                self.pending_bytes = self.pending_bytes.saturating_sub(removed.bytes);
                self.sealed.insert(oldest);
                logging::debug!(
                    bytes = u64::try_from(removed.bytes).unwrap_or(u64::MAX),
                    "app.pending_agent_turn_history_exceeded_the_memory_budget"
                );
            }
        }
    }

    pub(crate) fn finish_agent_turn(&mut self, turn: &AgentTurnKey) -> bool {
        if !self.sealed.insert(turn.clone()) {
            return false;
        }
        self.pending_order.retain(|key| key != turn);
        let Some(pending) = self.pending.remove(turn) else {
            return false;
        };
        self.pending_bytes = self.pending_bytes.saturating_sub(pending.bytes);
        if pending.segments.is_empty() {
            return false;
        }
        let step = UndoStep {
            id: TransactionId::new().as_str().to_owned(),
            segments: pending.segments,
        };
        if step.byte_size() > MAXIMUM_UNDO_BYTES {
            logging::debug!("app.agent_turn_history_exceeded_the_memory_budget");
            return false;
        }
        self.redo_bytes = 0;
        self.redo.clear();
        self.push_undo(step);
        true
    }

    fn push_undo(&mut self, step: UndoStep) -> bool {
        let size = step.byte_size();
        if size > MAXIMUM_UNDO_BYTES {
            logging::debug!(
                bytes = u64::try_from(size).unwrap_or(u64::MAX),
                "app.undo_step_exceeds_the_memory_budget"
            );
            return false;
        }
        while self.undo.len() >= MAXIMUM_UNDO_STEPS
            || self
                .undo_bytes
                .saturating_add(self.redo_bytes)
                .saturating_add(self.pending_bytes)
                .saturating_add(size)
                > MAXIMUM_UNDO_BYTES
        {
            if self.undo.is_empty() {
                break;
            }
            let removed = self.undo.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(removed.byte_size());
        }
        self.undo_bytes = self.undo_bytes.saturating_add(size);
        self.undo.push(step);
        true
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
    movements: Vec<Movement>,
}

struct Movement {
    from: WorkspacePath,
    to: WorkspacePath,
    expected: FileRevision,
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

#[derive(Debug)]
enum ApplyFailure {
    Conflict(AgentEditConflict),
    Error(AppError),
    Manifest(Vec<Diagnostic>),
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

impl From<ConflictRanges> for ApplyFailure {
    fn from(_ranges: ConflictRanges) -> Self {
        Self::Error(
            AppError::builder(ErrorCode::from_static("project_model.revision_conflict")).build(),
        )
    }
}

impl WorkingSet {
    fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            files: BTreeMap::new(),
            movements: Vec::new(),
        }
    }

    fn is_path_staged(&self, path: &WorkspacePath) -> bool {
        self.files.contains_key(path.as_str())
            || self
                .movements
                .iter()
                .any(|movement| &movement.from == path || &movement.to == path)
    }

    async fn load_from_workspace(&mut self, path: &WorkspacePath) -> Result<(), ApplyFailure> {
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

    async fn materialize_movement_for(&mut self, path: &WorkspacePath) -> Result<(), ApplyFailure> {
        let Some(index) = self
            .movements
            .iter()
            .position(|movement| &movement.from == path || &movement.to == path)
        else {
            return Ok(());
        };
        let movement = self.movements.remove(index);
        self.load_from_workspace(&movement.from).await?;
        self.load_from_workspace(&movement.to).await?;
        self.require_revision(&movement.from, &movement.expected)?;
        self.require_absent(&movement.to)?;
        let bytes = match &self.file(&movement.from)?.current {
            Some(bytes) => Arc::clone(bytes),
            None => return Err(self.conflict(&movement.from)),
        };
        self.file_mut(&movement.from)?.current = None;
        self.file_mut(&movement.to)?.current = Some(bytes);
        Ok(())
    }

    async fn load(&mut self, path: &WorkspacePath) -> Result<(), ApplyFailure> {
        self.materialize_movement_for(path).await?;
        self.load_from_workspace(path).await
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
        self.conflict_with(path, Vec::new())
    }

    fn conflict_with(&self, path: &WorkspacePath, ranges: Vec<Range<usize>>) -> ApplyFailure {
        let (revision, latest, fragment) = match self.files.get(path.as_str()) {
            Some(file) => (
                file.revision(),
                file.current.clone(),
                bounded_fragment(file.current.as_deref().unwrap_or_default()),
            ),
            None => (None, None, String::new()),
        };
        ApplyFailure::Conflict(AgentEditConflict {
            path: path.clone(),
            revision,
            latest,
            ranges,
            fragment,
        })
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

    fn validate_agent_path(path: &WorkspacePath) -> Result<(), ApplyFailure> {
        if is_reserved_agent_path(path) {
            return Err(ApplyFailure::Error(app_error(
                "project_model.protected_path",
            )));
        }
        Ok(())
    }

    fn validate_agent_removal(path: &WorkspacePath) -> Result<(), ApplyFailure> {
        if crate::semantic_canvas::canvas_scope(path).is_some() {
            return Err(ApplyFailure::Error(app_error(
                "project_model.protected_path",
            )));
        }
        Self::validate_agent_path(path)
    }

    fn require_agent_identity(
        &self,
        path: &WorkspacePath,
        entry: &Option<WorkspaceEntryKey>,
    ) -> Result<Arc<[u8]>, ApplyFailure> {
        let file = self.file(path)?;
        let Some(current) = file.current.as_ref() else {
            return Err(self.conflict(path));
        };
        if let Some(expected) = entry
            && file.entry.as_ref() != Some(expected)
        {
            return Err(self.conflict(path));
        }
        Ok(Arc::clone(current))
    }

    fn rebase(
        &self,
        path: &WorkspacePath,
        base: &[u8],
        proposed: &[u8],
        current: &[u8],
    ) -> Result<Vec<u8>, ApplyFailure> {
        match checked_replace(base, proposed, current) {
            Ok(bytes) => Ok(bytes),
            Err(conflict) => {
                Err(self.conflict_with_fragment(path, conflict.ranges, conflict.fragment))
            }
        }
    }

    fn conflict_with_fragment(
        &self,
        path: &WorkspacePath,
        ranges: Vec<Range<usize>>,
        fragment: String,
    ) -> ApplyFailure {
        let (revision, latest) = match self.files.get(path.as_str()) {
            Some(file) => (file.revision(), file.current.clone()),
            None => (None, None),
        };
        ApplyFailure::Conflict(AgentEditConflict {
            path: path.clone(),
            revision,
            latest,
            ranges,
            fragment,
        })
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
                let Some(slice) = current.get(range.clone()) else {
                    return Err(self.conflict(path));
                };
                if slice != expected_text.as_bytes() {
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
                let document = CanvasDocument::parse(&current)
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
                if !is_semantic_source_path(from)
                    && !is_semantic_source_path(to)
                    && !self.is_path_staged(from)
                    && !self.is_path_staged(to)
                {
                    match self.workspace.stat(from).await? {
                        Some(info) if info.entry_type() == EntryType::File => {}
                        Some(_) | None => return Err(self.conflict(from)),
                    }
                    if self.workspace.stat(to).await?.is_some() {
                        return Err(self.conflict(to));
                    }
                    self.movements.push(Movement {
                        from: from.clone(),
                        to: to.clone(),
                        expected: expected.clone(),
                    });
                    return Ok(());
                }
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
            ProjectPatch::AgentReplace {
                path,
                observed,
                revision: _revision,
                entry,
                bytes,
            } => {
                Self::validate_agent_path(path)?;
                self.load(path).await?;
                let current = self.require_agent_identity(path, entry)?;
                let rebased = if current.as_ref() == observed.as_ref() {
                    bytes.to_vec()
                } else {
                    let expected_revision = self.file(path)?.revision();
                    if expected_revision.is_none() {
                        return Err(self.conflict(path));
                    }
                    self.rebase(path, observed, bytes, &current)?
                };
                self.file_mut(path)?.current = Some(Arc::from(rebased));
                Ok(())
            }
            ProjectPatch::AgentCreate { path, bytes } => {
                Self::validate_agent_path(path)?;
                if path.as_str() == crate::semantic::MANIFEST_PATH_TEXT {
                    return Err(ApplyFailure::Error(app_error(
                        "project_model.manifest.read_only_field",
                    )));
                }
                self.load(path).await?;
                self.require_absent(path)?;
                self.file_mut(path)?.current = Some(Arc::clone(bytes));
                Ok(())
            }
            ProjectPatch::AgentDelete {
                path,
                observed,
                revision,
                entry,
            } => {
                Self::validate_agent_removal(path)?;
                if path.as_str() == crate::semantic::MANIFEST_PATH_TEXT {
                    return Err(ApplyFailure::Error(app_error(
                        "project_model.manifest.read_only_field",
                    )));
                }
                self.load(path).await?;
                let current = self.require_agent_identity(path, entry)?;
                if current.as_ref() != observed.as_ref() {
                    return Err(self.conflict(path));
                }
                let expected_revision = self.file(path)?.revision();
                if expected_revision.as_ref() != Some(revision) {
                    return Err(self.conflict(path));
                }
                self.file_mut(path)?.current = None;
                Ok(())
            }
            ProjectPatch::TrustedResultMove {
                from,
                to,
                observed,
                revision,
                entry,
                bytes,
            } => {
                self.load(from).await?;
                self.load(to).await?;
                let current = self.require_agent_identity(from, entry)?;
                if current.as_ref() != observed.as_ref() {
                    return Err(self.conflict(from));
                }
                let expected_revision = self.file(from)?.revision();
                if expected_revision.as_ref() != Some(revision) {
                    return Err(self.conflict(from));
                }
                self.require_absent(to)?;
                self.file_mut(from)?.current = None;
                self.file_mut(to)?.current = Some(Arc::clone(bytes));
                Ok(())
            }
            ProjectPatch::AgentMove {
                from,
                to,
                observed,
                revision,
                entry,
                bytes,
            } => {
                Self::validate_agent_removal(from)?;
                Self::validate_agent_path(to)?;
                if from.as_str() == crate::semantic::MANIFEST_PATH_TEXT
                    || to.as_str() == crate::semantic::MANIFEST_PATH_TEXT
                {
                    return Err(ApplyFailure::Error(app_error(
                        "project_model.manifest.read_only_field",
                    )));
                }
                self.load(from).await?;
                self.load(to).await?;
                let current = self.require_agent_identity(from, entry)?;
                if current.as_ref() != observed.as_ref() {
                    return Err(self.conflict(from));
                }
                let expected_revision = self.file(from)?.revision();
                if expected_revision.as_ref() != Some(revision) {
                    return Err(self.conflict(from));
                }
                self.require_absent(to)?;
                self.file_mut(from)?.current = None;
                self.file_mut(to)?.current = Some(Arc::clone(bytes));
                Ok(())
            }
        }
    }

    fn validate_manifest(&self, expected: &ProjectManifest) -> Result<(), ApplyFailure> {
        let manifest_path = crate::semantic::MANIFEST_PATH_TEXT;
        let Some(file) = self.files.get(manifest_path) else {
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

    fn validate_agent_manifest(&self, expected: &ProjectManifest) -> Result<(), ApplyFailure> {
        let manifest_path = crate::semantic::MANIFEST_PATH_TEXT;
        let Some(file) = self.files.get(manifest_path) else {
            return Ok(());
        };
        let unchanged = match (&file.original, &file.current) {
            (None, None) => true,
            (Some(before), Some(after)) => before.as_ref() == after.as_ref(),
            (Some(_), None) | (None, Some(_)) => false,
        };
        if unchanged {
            return Ok(());
        }
        let Some(before_bytes) = file.original.as_ref() else {
            return Err(ApplyFailure::Error(app_error(
                "project_model.manifest.read_only_field",
            )));
        };
        let Some(after_bytes) = file.current.as_ref() else {
            return Err(ApplyFailure::Error(app_error(
                "project_model.manifest.read_only_field",
            )));
        };
        let before = std::str::from_utf8(before_bytes)
            .map_err(|_| ApplyFailure::Error(app_error("project_model.invalid_manifest")))?;
        let after = std::str::from_utf8(after_bytes)
            .map_err(|_| ApplyFailure::Error(app_error("project_model.invalid_manifest")))?;
        let revision = FileRevision::from_bytes(after_bytes);
        if let Err(diagnostics) =
            project_model::check_manifest_agent_write(before, after, revision.as_str())
        {
            return Err(ApplyFailure::Manifest(diagnostics));
        }
        let (manifest, _) = parse_manifest(after, revision.as_str()).into_parts();
        if let Some(manifest) = manifest
            && manifest.id() != expected.id()
        {
            return Err(ApplyFailure::Error(app_error(
                "project_model.manifest.identity_changed",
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
        let mut mutations = self
            .movements
            .iter()
            .map(|movement| Mutation {
                path: movement.to.clone(),
                expected: Some(movement.expected.clone()),
                change: MutationChange::Move {
                    from: movement.from.clone(),
                },
            })
            .collect::<Vec<_>>();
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

    fn step_files(&self, published: &[Option<FileRevision>]) -> Vec<StepFile> {
        let mutations = self.mutations();
        mutations
            .into_iter()
            .zip(published.iter())
            .filter_map(|(mutation, revision)| {
                if let MutationChange::Move { from } = &mutation.change {
                    let after = if is_semantic_source_path(&mutation.path)
                        || is_semantic_source_path(from)
                    {
                        self.files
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
                let file = self.files.get(mutation.path.as_str())?;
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

    async fn stage_history_move(
        &mut self,
        file: &StepFile,
        moved_from: &WorkspacePath,
        redo: bool,
    ) -> Result<(), ApplyFailure> {
        let (from, to) = if redo {
            (moved_from.clone(), file.path.clone())
        } else {
            (file.path.clone(), moved_from.clone())
        };
        if file.after.is_none()
            && !is_semantic_source_path(&from)
            && !is_semantic_source_path(&to)
            && !self.is_path_staged(&from)
            && !self.is_path_staged(&to)
        {
            let Some(expected) = file.after_revision.clone() else {
                return Err(self.conflict(&from));
            };
            let cancel = CancellationToken::new();
            match self
                .workspace
                .digest_file_checked(&from, Some(&expected), &cancel)
                .await
            {
                Ok(_) => {}
                Err(
                    WorkspaceError::NotFound
                    | WorkspaceError::Conflict
                    | WorkspaceError::FileChanged,
                ) => return Err(self.conflict(&from)),
                Err(error) => return Err(error.into()),
            }
            match self.workspace.stat(&to).await {
                Ok(Some(_)) => return Err(self.conflict(&to)),
                Ok(None) | Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
            self.movements.push(Movement { from, to, expected });
            return Ok(());
        }
        self.load(&from).await?;
        self.load(&to).await?;
        let source = self.file(&from)?.current.clone();
        let destination = self.file(&to)?.current.clone();
        let expected_revision = file.after_revision.as_ref();
        let bytes = match file.after.as_ref() {
            Some(bytes) => {
                if source.is_none()
                    && destination
                        .as_ref()
                        .is_some_and(|current| current.as_ref() == bytes.as_ref())
                {
                    return Ok(());
                }
                if source.as_ref() != Some(bytes) {
                    return Err(self.conflict(&from));
                }
                Arc::clone(bytes)
            }
            None => {
                if let Some(expected) = expected_revision
                    && self.file(&from)?.revision().as_ref() != Some(expected)
                {
                    return Err(self.conflict(&from));
                }
                match &source {
                    Some(bytes) => Arc::clone(bytes),
                    None => return Err(self.conflict(&from)),
                }
            }
        };
        if destination.is_some() {
            return Err(self.conflict(&to));
        }
        self.file_mut(&from)?.current = None;
        self.file_mut(&to)?.current = Some(bytes);
        Ok(())
    }

    async fn stage_history_file(
        &mut self,
        file: &StepFile,
        redo: bool,
    ) -> Result<(), ApplyFailure> {
        if let Some(from) = &file.moved_from {
            return self.stage_history_move(file, from, redo).await;
        }
        self.load(&file.path).await?;
        let desired = if redo {
            file.after.as_ref()
        } else {
            file.before.as_ref()
        };
        let base = if redo {
            file.before.as_ref()
        } else {
            file.after.as_ref()
        };
        let staged = self.file(&file.path)?.current.clone();
        match (staged.as_ref(), base, desired) {
            (None, None, Some(bytes)) => {
                self.file_mut(&file.path)?.current = Some(Arc::clone(bytes));
                Ok(())
            }
            (Some(staged), Some(base), Some(desired)) => {
                if staged.as_ref() == desired.as_ref() {
                    return Ok(());
                }
                let rebased = self.rebase(&file.path, base, desired, staged)?;
                self.file_mut(&file.path)?.current = Some(Arc::from(rebased));
                Ok(())
            }
            (Some(staged), Some(base), None) => {
                if staged.as_ref() == base.as_ref() {
                    self.file_mut(&file.path)?.current = None;
                    Ok(())
                } else {
                    Err(self.conflict(&file.path))
                }
            }
            (None, Some(_), _) => Err(self.conflict(&file.path)),
            (None, None, None) => Ok(()),
            (Some(_), None, None) => Err(self.conflict(&file.path)),
            (Some(_), None, Some(_)) => Err(self.conflict(&file.path)),
        }
    }
}

async fn ensure_mutation_parent_directories(
    workspace: &Workspace,
    mutations: &[Mutation],
) -> Result<(), WorkspaceError> {
    for mutation in mutations {
        let needs_parent_directory = match &mutation.change {
            MutationChange::Write { .. } => mutation.expected.is_none(),
            MutationChange::Move { .. } => true,
            MutationChange::Delete => false,
        };
        if !needs_parent_directory {
            continue;
        }
        let Some(parent) = mutation.path.parent() else {
            continue;
        };
        if parent.as_str().is_empty() {
            continue;
        }
        workspace.create_directory(&parent).await?;
    }
    Ok(())
}

fn bounded_fragment(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.chars()
        .take(CONFLICT_FRAGMENT_CHARACTERS)
        .collect::<String>()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScalarEdit {
    start: usize,
    end: usize,
    replacement: Vec<char>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScalarOp {
    Equal,
    Insert,
    Delete,
}

pub(crate) fn checked_replace(
    base: &[u8],
    proposed: &[u8],
    current: &[u8],
) -> Result<Vec<u8>, ConflictRanges> {
    if current == base {
        return Ok(proposed.to_vec());
    }
    if proposed == base || proposed == current {
        return Ok(current.to_vec());
    }
    let base_text = std::str::from_utf8(base).map_err(|_| ConflictRanges {
        ranges: std::iter::once(0..base.len()).collect(),
        fragment: bounded_fragment(base),
    })?;
    let proposed_text = std::str::from_utf8(proposed).map_err(|_| ConflictRanges {
        ranges: std::iter::once(0..current.len()).collect(),
        fragment: bounded_fragment(current),
    })?;
    let current_text = std::str::from_utf8(current).map_err(|_| ConflictRanges {
        ranges: std::iter::once(0..current.len()).collect(),
        fragment: bounded_fragment(current),
    })?;
    let base_characters: Vec<char> = base_text.chars().collect();
    let proposed_characters: Vec<char> = proposed_text.chars().collect();
    let current_characters: Vec<char> = current_text.chars().collect();
    let proposed_edits =
        diff_scalars(&base_characters, &proposed_characters).ok_or_else(|| ConflictRanges {
            ranges: std::iter::once(0..base.len()).collect(),
            fragment: bounded_fragment(current),
        })?;
    let current_edits =
        diff_scalars(&base_characters, &current_characters).ok_or_else(|| ConflictRanges {
            ranges: std::iter::once(0..base.len()).collect(),
            fragment: bounded_fragment(current),
        })?;
    let merged = merge_scalar_edits(
        &proposed_edits,
        &current_edits,
        &base_characters,
        &current_characters,
    )?;
    let mut result = String::new();
    let mut cursor = 0usize;
    for edit in merged {
        if edit.start < cursor || edit.end > base_characters.len() {
            return Err(ConflictRanges {
                ranges: std::iter::once(0..base.len()).collect(),
                fragment: bounded_fragment(current),
            });
        }
        result.extend(base_characters[cursor..edit.start].iter());
        result.extend(edit.replacement.iter());
        cursor = edit.end;
    }
    result.extend(base_characters[cursor..].iter());
    Ok(result.into_bytes())
}

fn merge_scalar_edits(
    proposed: &[ScalarEdit],
    current: &[ScalarEdit],
    base: &[char],
    current_characters: &[char],
) -> Result<Vec<ScalarEdit>, ConflictRanges> {
    let mut merged: Vec<ScalarEdit> = Vec::with_capacity(proposed.len() + current.len());
    let mut proposed_index = 0usize;
    let mut current_index = 0usize;
    while proposed_index < proposed.len() || current_index < current.len() {
        match (proposed.get(proposed_index), current.get(current_index)) {
            (Some(left), Some(right)) if left == right => {
                merged.push(left.clone());
                proposed_index += 1;
                current_index += 1;
            }
            (Some(left), Some(right)) => {
                if overlaps(left, right) || same_insertion_point(left, right) {
                    let start = left.start.min(right.start);
                    let end = left.end.max(right.end);
                    return Err(ConflictRanges {
                        ranges: vec![
                            byte_range_for_scalar(base, left.start, left.end),
                            byte_range_for_scalar(base, right.start, right.end),
                        ],
                        fragment: conflict_fragment(
                            current_characters,
                            map_base_scalar(start, current),
                            map_base_scalar(end, current),
                        ),
                    });
                }
                if before(left, right) {
                    merged.push(left.clone());
                    proposed_index += 1;
                } else {
                    merged.push(right.clone());
                    current_index += 1;
                }
            }
            (Some(left), None) => {
                merged.push(left.clone());
                proposed_index += 1;
            }
            (None, Some(right)) => {
                merged.push(right.clone());
                current_index += 1;
            }
            (None, None) => break,
        }
    }
    merged.sort_by_key(|edit| (edit.start, edit.end));
    Ok(merged)
}

fn overlaps(left: &ScalarEdit, right: &ScalarEdit) -> bool {
    let left_insertion = left.start == left.end;
    let right_insertion = right.start == right.end;
    if left_insertion && right_insertion {
        return false;
    }
    if left_insertion {
        return right.start < left.start && left.start < right.end;
    }
    if right_insertion {
        return left.start < right.start && right.start < left.end;
    }
    left.start < right.end && right.start < left.end
}

fn same_insertion_point(left: &ScalarEdit, right: &ScalarEdit) -> bool {
    left.start == left.end && right.start == right.end && left.start == right.start
}

fn before(left: &ScalarEdit, right: &ScalarEdit) -> bool {
    (left.end, left.start) <= (right.start, right.end)
}

fn byte_range_for_scalar(base: &[char], start: usize, end: usize) -> Range<usize> {
    let start_byte = base
        .iter()
        .take(start)
        .map(|character| character.len_utf8())
        .sum();
    let end_byte = base
        .iter()
        .take(end)
        .map(|character| character.len_utf8())
        .sum();
    start_byte..end_byte
}

fn map_base_scalar(index: usize, edits: &[ScalarEdit]) -> usize {
    let mut mapped = index as isize;
    for edit in edits {
        if edit.end <= index {
            mapped += edit.replacement.len() as isize - (edit.end - edit.start) as isize;
        } else if edit.start <= index && index < edit.end {
            mapped += edit.replacement.len() as isize - (edit.end - edit.start) as isize;
            break;
        } else {
            break;
        }
    }
    usize::try_from(mapped).unwrap_or(0)
}

fn conflict_fragment(characters: &[char], start: usize, end: usize) -> String {
    let start = start.min(characters.len());
    let end = end.min(characters.len()).max(start);
    let context_start = start.saturating_sub(CONFLICT_FRAGMENT_CHARACTERS / 2);
    let context_end = end
        .saturating_add(CONFLICT_FRAGMENT_CHARACTERS / 2)
        .min(characters.len());
    characters[context_start..context_end].iter().collect()
}

fn diff_scalars(base: &[char], other: &[char]) -> Option<Vec<ScalarEdit>> {
    let prefix = common_prefix(base, other);
    let suffix = common_suffix(base, other, prefix);
    let base_end = base.len().saturating_sub(suffix);
    let other_end = other.len().saturating_sub(suffix);
    let base_middle = base.get(prefix..base_end)?;
    let other_middle = other.get(prefix..other_end)?;
    if base_middle.is_empty() && other_middle.is_empty() {
        return Some(Vec::new());
    }
    if base_middle.len().saturating_add(other_middle.len()) <= MAXIMUM_REBASE_SCALARS {
        let edits = diff_block(base_middle, other_middle)?;
        return Some(
            edits
                .into_iter()
                .map(|edit| ScalarEdit {
                    start: edit.start.saturating_add(prefix),
                    end: edit.end.saturating_add(prefix),
                    replacement: edit.replacement,
                })
                .collect(),
        );
    }
    diff_line_blocks(base_middle, other_middle, prefix)
}

fn common_prefix(base: &[char], other: &[char]) -> usize {
    base.iter()
        .zip(other.iter())
        .take_while(|(left, right)| left == right)
        .count()
}

fn common_suffix(base: &[char], other: &[char], prefix: usize) -> usize {
    let limit = base.len().min(other.len()).saturating_sub(prefix);
    let mut suffix = 0usize;
    while suffix < limit {
        let left = base.len().saturating_sub(1).saturating_sub(suffix);
        let right = other.len().saturating_sub(1).saturating_sub(suffix);
        if base.get(left) != other.get(right) {
            break;
        }
        suffix += 1;
    }
    suffix
}

fn diff_block(base: &[char], other: &[char]) -> Option<Vec<ScalarEdit>> {
    if base.is_empty() {
        return Some(vec![ScalarEdit {
            start: 0,
            end: 0,
            replacement: other.to_vec(),
        }]);
    }
    if other.is_empty() {
        return Some(vec![ScalarEdit {
            start: 0,
            end: base.len(),
            replacement: Vec::new(),
        }]);
    }
    let operations = diff_operations(base, other)?;
    let mut edits: Vec<ScalarEdit> = Vec::new();
    let mut base_index = 0usize;
    let mut other_index = 0usize;
    let mut pending = false;
    let mut start = 0usize;
    let mut end = 0usize;
    let mut replacement: Vec<char> = Vec::new();
    for operation in operations {
        match operation {
            ScalarOp::Equal => {
                if pending {
                    edits.push(ScalarEdit {
                        start,
                        end,
                        replacement: std::mem::take(&mut replacement),
                    });
                    pending = false;
                }
                base_index += 1;
                other_index += 1;
            }
            ScalarOp::Insert => {
                if !pending {
                    start = base_index;
                    end = base_index;
                    pending = true;
                }
                if let Some(character) = other.get(other_index) {
                    replacement.push(*character);
                }
                other_index += 1;
            }
            ScalarOp::Delete => {
                if !pending {
                    start = base_index;
                    pending = true;
                }
                base_index += 1;
                end = base_index;
            }
        }
    }
    if pending {
        edits.push(ScalarEdit {
            start,
            end,
            replacement,
        });
    }
    Some(edits)
}

fn diff_operations<T: PartialEq>(base: &[T], other: &[T]) -> Option<Vec<ScalarOp>> {
    if base.len().saturating_add(other.len()) > MAXIMUM_REBASE_SCALARS {
        return None;
    }
    let maximum = base.len().checked_add(other.len())?;
    let offset = maximum as isize;
    let mut frontier = vec![0isize; maximum.saturating_mul(2).saturating_add(1)];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut distance = None;
    'outer: for step in 0..=maximum {
        if step > MAXIMUM_REBASE_EDITS {
            return None;
        }
        if trace.len().saturating_add(1).saturating_mul(frontier.len()) > MAXIMUM_TRACE_CELLS {
            return None;
        }
        trace.push(frontier.clone());
        let step_isize = step as isize;
        let mut diagonal = -step_isize;
        while diagonal <= step_isize {
            let index = usize::try_from(diagonal + offset).ok()?;
            let mut x = if diagonal == -step_isize
                || (diagonal != step_isize && frontier.get(index - 1)? < frontier.get(index + 1)?)
            {
                *frontier.get(index + 1)?
            } else {
                frontier.get(index - 1)?.saturating_add(1)
            };
            let mut y = x - diagonal;
            while x < base.len() as isize
                && y < other.len() as isize
                && base.get(usize::try_from(x).ok()?) == other.get(usize::try_from(y).ok()?)
            {
                x += 1;
                y += 1;
            }
            frontier[index] = x;
            if x >= base.len() as isize && y >= other.len() as isize {
                distance = Some(step);
                break 'outer;
            }
            diagonal += 2;
        }
    }
    let distance = distance?;
    let mut operations: Vec<ScalarOp> = Vec::new();
    let mut x = base.len() as isize;
    let mut y = other.len() as isize;
    for step in (1..=distance).rev() {
        let step_isize = step as isize;
        let previous = trace.get(step)?;
        let diagonal = x - y;
        let previous_diagonal = if diagonal == -step_isize
            || (diagonal != step_isize
                && previous.get(usize::try_from(diagonal - 1 + offset).ok()?)?
                    < previous.get(usize::try_from(diagonal + 1 + offset).ok()?)?)
        {
            diagonal + 1
        } else {
            diagonal - 1
        };
        let previous_x = *previous.get(usize::try_from(previous_diagonal + offset).ok()?)?;
        let previous_y = previous_x - previous_diagonal;
        while x > previous_x && y > previous_y {
            operations.push(ScalarOp::Equal);
            x -= 1;
            y -= 1;
        }
        if x == previous_x {
            operations.push(ScalarOp::Insert);
        } else {
            operations.push(ScalarOp::Delete);
        }
        x = previous_x;
        y = previous_y;
    }
    while x > 0 && y > 0 {
        operations.push(ScalarOp::Equal);
        x -= 1;
        y -= 1;
    }
    operations.reverse();
    Some(operations)
}

fn diff_line_blocks(base: &[char], other: &[char], offset: usize) -> Option<Vec<ScalarEdit>> {
    let base_lines = line_ranges(base);
    let other_lines = line_ranges(other);
    if base_lines.is_empty() || other_lines.is_empty() {
        let edits = diff_block(base, other)?;
        return shift_scalar_edits(edits, offset);
    }
    let base_hashes = base_lines
        .iter()
        .map(|range| hash_characters(base.get(range.clone()).unwrap_or_default()))
        .collect::<Vec<_>>();
    let other_hashes = other_lines
        .iter()
        .map(|range| hash_characters(other.get(range.clone()).unwrap_or_default()))
        .collect::<Vec<_>>();
    let operations = diff_operations(&base_hashes, &other_hashes)?;
    let mut edits: Vec<ScalarEdit> = Vec::new();
    let mut base_index = 0usize;
    let mut other_index = 0usize;
    let mut block_base_start: Option<usize> = None;
    let mut block_other_start = 0usize;
    for operation in operations {
        match operation {
            ScalarOp::Equal => {
                if let Some(start) = block_base_start.take() {
                    append_line_block_edits(
                        &mut edits,
                        base,
                        other,
                        &base_lines,
                        &other_lines,
                        start,
                        base_index,
                        block_other_start,
                        other_index,
                        offset,
                    )?;
                }
                base_index += 1;
                other_index += 1;
            }
            ScalarOp::Insert => {
                if block_base_start.is_none() {
                    block_base_start = Some(base_index);
                    block_other_start = other_index;
                }
                other_index += 1;
            }
            ScalarOp::Delete => {
                if block_base_start.is_none() {
                    block_base_start = Some(base_index);
                    block_other_start = other_index;
                }
                base_index += 1;
            }
        }
    }
    if let Some(start) = block_base_start {
        append_line_block_edits(
            &mut edits,
            base,
            other,
            &base_lines,
            &other_lines,
            start,
            base_index,
            block_other_start,
            other_index,
            offset,
        )?;
    }
    Some(edits)
}

#[expect(
    clippy::too_many_arguments,
    reason = "a changed line block carries both source sides and both line maps"
)]
fn append_line_block_edits(
    edits: &mut Vec<ScalarEdit>,
    base: &[char],
    other: &[char],
    base_lines: &[Range<usize>],
    other_lines: &[Range<usize>],
    base_start: usize,
    base_end: usize,
    other_start: usize,
    other_end: usize,
    offset: usize,
) -> Option<()> {
    if base_start == base_end && other_start == other_end {
        return Some(());
    }
    let base_char_start = line_start(base_lines, base_start, base.len());
    let base_char_end = line_start(base_lines, base_end, base.len());
    let other_char_start = line_start(other_lines, other_start, other.len());
    let other_char_end = line_start(other_lines, other_end, other.len());
    let base_block = base.get(base_char_start..base_char_end)?;
    let other_block = other.get(other_char_start..other_char_end)?;
    let block_edits = diff_block(base_block, other_block)?;
    let shift = offset.checked_add(base_char_start)?;
    edits.extend(shift_scalar_edits(block_edits, shift)?);
    Some(())
}

fn shift_scalar_edits(edits: Vec<ScalarEdit>, shift: usize) -> Option<Vec<ScalarEdit>> {
    edits
        .into_iter()
        .map(|edit| {
            Some(ScalarEdit {
                start: edit.start.checked_add(shift)?,
                end: edit.end.checked_add(shift)?,
                replacement: edit.replacement,
            })
        })
        .collect()
}

fn line_start(lines: &[Range<usize>], index: usize, fallback: usize) -> usize {
    lines
        .get(index)
        .map(|range| range.start)
        .unwrap_or(fallback)
}

fn line_ranges(characters: &[char]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0usize;
    for (index, character) in characters.iter().enumerate() {
        if *character == '\n' {
            let end = index.saturating_add(1);
            ranges.push(start..end);
            start = end;
        }
    }
    if start < characters.len() {
        ranges.push(start..characters.len());
    }
    ranges
}

fn hash_characters(characters: &[char]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut buffer = [0u8; 4];
    for character in characters {
        let text = character.encode_utf8(&mut buffer);
        for byte in text.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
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
        self.on_runtime(async move { handle.history_inner(false, None).await })
            .await
    }

    pub async fn undo_project_transaction(
        &self,
        epoch: ProjectEpoch,
        transaction: TransactionId,
    ) -> Result<Option<TransactionReceipt>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .history_inner(false, Some((epoch, transaction)))
                .await
        })
        .await
    }

    pub async fn redo_project(&self) -> Result<Option<TransactionReceipt>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.history_inner(true, None).await })
            .await
    }

    pub async fn commit_agent_edit(
        &self,
        turn: AgentTurnKey,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<(TransactionReceipt, Arc<crate::semantic::SemanticSnapshot>), AgentEditError> {
        let handle = self.clone();
        match self
            .on_runtime(async move { Ok(handle.commit_agent_edit_inner(turn, edit, cancel).await) })
            .await
        {
            Ok(result) => result,
            Err(error) => Err(AgentEditError::Error(error)),
        }
    }

    pub async fn finish_agent_turn(
        &self,
        epoch: &ProjectEpoch,
        turn: &AgentTurnKey,
    ) -> Result<(), AppError> {
        let handle = self.clone();
        let epoch = epoch.clone();
        let turn = turn.clone();
        self.on_runtime(async move { handle.finish_agent_turn_inner(&epoch, &turn).await })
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

    async fn commit_inner(
        &self,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let (project_id, workspace, semantic) = self.transaction_target(edit.epoch())?;
        let lane = semantic.lane.lock().await;
        let result = self
            .commit_locked_inner(project_id, workspace, semantic.clone(), edit, cancel)
            .await;
        drop(lane);
        result
    }

    async fn commit_locked_inner(
        &self,
        project_id: u64,
        workspace: Workspace,
        semantic: Arc<crate::semantic::SemanticProject>,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        self.validate_epoch(&semantic, edit.epoch())?;
        if semantic.identity_changed() {
            return Err(app_error("project_model.manifest.identity_changed"));
        }
        self.ensure_writable(&workspace, &cancel).await?;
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
            .publish_mutations(&working, &mutations, &cancel)
            .await
            .map_err(|failure| {
                self.failure_error(semantic.epoch().project(), &transaction, failure)
            })?;
        let files = working.step_files(&published);
        let paths = step_paths(&files);
        let outcome = crate::perf::block_cpu_work(|| {
            semantic.complete_snapshot_update(
                transaction.as_str().to_owned(),
                &files,
                if record_history {
                    HistoryOutcome::Record
                } else {
                    HistoryOutcome::Publish
                },
            )
        })?;
        self.after_transaction(project_id, &semantic, &files, &outcome, paths)
            .await?;
        Ok(TransactionReceipt {
            transaction,
            version: outcome.history_version,
            snapshot_version: outcome.snapshot.version(),
            paths: step_paths(&files),
            can_undo: outcome.can_undo,
            can_redo: outcome.can_redo,
            recorded_in_history: outcome.recorded_in_history,
        })
    }

    async fn commit_agent_edit_inner(
        &self,
        turn: AgentTurnKey,
        edit: ProjectTransaction,
        cancel: CancellationToken,
    ) -> Result<(TransactionReceipt, Arc<crate::semantic::SemanticSnapshot>), AgentEditError> {
        let epoch = edit
            .epoch()
            .cloned()
            .ok_or_else(|| AgentEditError::Error(app_error("app.semantic_transaction_invalid")))?;
        let (project_id, workspace, semantic) = self
            .transaction_target(Some(&epoch))
            .map_err(AgentEditError::Error)?;
        self.ensure_writable(&workspace, &cancel)
            .await
            .map_err(AgentEditError::Error)?;
        let transaction = TransactionId::new();
        let expected_manifest = semantic.manifest();
        if !semantic.agent_turn_checkpointed(&turn) {
            let lane = semantic.lane.lock().await;
            self.validate_epoch(&semantic, Some(&epoch))
                .map_err(AgentEditError::Error)?;
            if semantic.identity_changed() {
                return Err(AgentEditError::Error(app_error(
                    "project_model.manifest.identity_changed",
                )));
            }
            let working = self
                .prepare_agent_working(&workspace, &edit, &cancel)
                .await?;
            working
                .validate_agent_manifest(&expected_manifest)
                .map_err(|failure| {
                    self.agent_failure_error(
                        Some(semantic.epoch().project()),
                        &transaction,
                        failure,
                    )
                })?;
            if working.mutations().is_empty() {
                return Ok((
                    self.empty_receipt(&semantic, transaction),
                    semantic.snapshot(),
                ));
            }
            drop(working);
            drop(lane);
            self.checkpoint_before_agent_edit(epoch.clone(), cancel.clone())
                .await
                .map_err(AgentEditError::Error)?;
            semantic.mark_agent_turn_checkpointed(&turn);
        }
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, Some(&epoch))
            .map_err(AgentEditError::Error)?;
        if semantic.identity_changed() {
            return Err(AgentEditError::Error(app_error(
                "project_model.manifest.identity_changed",
            )));
        }
        semantic.history.note_activity();
        let working = self
            .prepare_agent_working(&workspace, &edit, &cancel)
            .await?;
        working
            .validate_agent_manifest(&expected_manifest)
            .map_err(|failure| {
                self.agent_failure_error(Some(semantic.epoch().project()), &transaction, failure)
            })?;
        let mutations = working.mutations();
        if mutations.is_empty() {
            return Ok((
                self.empty_receipt(&semantic, transaction),
                semantic.snapshot(),
            ));
        }
        let published = self
            .publish_mutations(&working, &mutations, &cancel)
            .await
            .map_err(|failure| {
                self.agent_failure_error(Some(semantic.epoch().project()), &transaction, failure)
            })?;
        let files = working.step_files(&published);
        let paths = step_paths(&files);
        let outcome = crate::perf::block_cpu_work(|| {
            semantic.complete_snapshot_update(
                transaction.as_str().to_owned(),
                &files,
                HistoryOutcome::Agent,
            )
        })
        .map_err(AgentEditError::Error)?;
        semantic.append_agent_step(&turn, &files);
        self.record_repair_evidence(&semantic, &files);
        self.after_agent_transaction(project_id, &semantic, &files, &outcome, paths.clone())
            .await
            .map_err(AgentEditError::Error)?;
        let receipt = TransactionReceipt {
            transaction,
            version: outcome.history_version,
            snapshot_version: outcome.snapshot.version(),
            paths,
            can_undo: outcome.can_undo,
            can_redo: outcome.can_redo,
            recorded_in_history: outcome.recorded_in_history,
        };
        Ok((receipt, outcome.snapshot))
    }

    async fn prepare_agent_working(
        &self,
        workspace: &Workspace,
        edit: &ProjectTransaction,
        cancel: &CancellationToken,
    ) -> Result<WorkingSet, AgentEditError> {
        let mut working = WorkingSet::new(workspace.clone());
        for patch in edit.patches() {
            working.apply(patch, cancel).await.map_err(|failure| {
                self.agent_failure_error(None, &TransactionId::new(), failure)
            })?;
        }
        Ok(working)
    }

    async fn finish_agent_turn_inner(
        &self,
        epoch: &ProjectEpoch,
        turn: &AgentTurnKey,
    ) -> Result<(), AppError> {
        let (_, _, semantic) = self.transaction_target(Some(epoch))?;
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, Some(epoch))?;
        semantic.history.note_activity();
        if semantic.finish_agent_turn(turn) {
            let version = semantic.history_version();
            let can_undo = semantic.can_undo();
            let can_redo = semantic.can_redo();
            let project = semantic.epoch().project().clone();
            let mut state = self.state();
            state.emit(AppEvent::ProjectHistoryChanged {
                project,
                version,
                can_undo,
                can_redo,
            });
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "planned publication threads the validated project state"
    )]
    pub(crate) async fn publish_planned_patches(
        &self,
        project_id: u64,
        workspace: &Workspace,
        semantic: &Arc<crate::semantic::SemanticProject>,
        patches: Vec<ProjectPatch>,
        cancel: &CancellationToken,
        history: HistoryOutcome,
        turn: Option<&AgentTurnKey>,
    ) -> Result<(TransactionReceipt, Arc<crate::semantic::SemanticSnapshot>), AgentEditError> {
        semantic.history.note_activity();
        self.ensure_writable(workspace, cancel)
            .await
            .map_err(AgentEditError::Error)?;
        let transaction = TransactionId::new();
        let expected_manifest = semantic.manifest();
        let mut working = WorkingSet::new(workspace.clone());
        for patch in &patches {
            working
                .apply(patch, cancel)
                .await
                .map_err(|failure| self.agent_failure_error(None, &transaction, failure))?;
        }
        if turn.is_some() {
            working
                .validate_agent_manifest(&expected_manifest)
                .map_err(|failure| self.agent_failure_error(None, &transaction, failure))?;
        } else {
            working
                .validate_manifest(&expected_manifest)
                .map_err(|failure| self.agent_failure_error(None, &transaction, failure))?;
        }
        let mutations = working.mutations();
        if mutations.is_empty() {
            let receipt = self.empty_receipt(semantic, transaction);
            return Ok((receipt, semantic.snapshot()));
        }
        let published = self
            .publish_mutations(&working, &mutations, cancel)
            .await
            .map_err(|failure| self.agent_failure_error(None, &transaction, failure))?;
        let files = working.step_files(&published);
        let paths = step_paths(&files);
        let outcome = semantic
            .complete_snapshot_update(transaction.as_str().to_owned(), &files, history)
            .map_err(AgentEditError::Error)?;
        if history == HistoryOutcome::Agent
            && let Some(turn) = turn
        {
            semantic.append_agent_step(turn, &files);
            self.record_repair_evidence(semantic, &files);
            self.after_agent_transaction(project_id, semantic, &files, &outcome, paths.clone())
                .await
                .map_err(AgentEditError::Error)?;
        } else {
            self.after_transaction(project_id, semantic, &files, &outcome, paths.clone())
                .await
                .map_err(AgentEditError::Error)?;
        }
        let receipt = TransactionReceipt {
            transaction,
            version: outcome.history_version,
            snapshot_version: outcome.snapshot.version(),
            paths,
            can_undo: outcome.can_undo,
            can_redo: outcome.can_redo,
            recorded_in_history: outcome.recorded_in_history,
        };
        Ok((receipt, outcome.snapshot))
    }

    async fn history_inner(
        &self,
        redo: bool,
        expected: Option<(ProjectEpoch, TransactionId)>,
    ) -> Result<Option<TransactionReceipt>, AppError> {
        let (project_id, workspace, semantic) =
            self.transaction_target(expected.as_ref().map(|(epoch, _)| epoch))?;
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, expected.as_ref().map(|(epoch, _)| epoch))?;
        if semantic.identity_changed() {
            return Err(app_error("project_model.manifest.identity_changed"));
        }
        self.ensure_writable(&workspace, &CancellationToken::new())
            .await?;
        if let Some((_, transaction)) = &expected {
            let head = if redo {
                semantic.redo_step()
            } else {
                semantic.undo_step()
            };
            if head.as_ref().map(|step| step.id.as_str()) != Some(transaction.as_str()) {
                return Err(app_error("project_model.undo_stale"));
            }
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
        let segments: Vec<Vec<StepFile>> = if redo {
            step.segments.clone()
        } else {
            step.segments.iter().rev().cloned().collect()
        };
        for segment in &segments {
            for file in segment {
                if file.moved_from.is_none() {
                    continue;
                }
                let trash_path = if redo {
                    file.moved_from.as_ref()
                } else {
                    Some(&file.path)
                };
                if let Some(path) = trash_path
                    && path
                        .as_str()
                        .strip_prefix(TRASH_DIRECTORY)
                        .is_some_and(|rest| rest.starts_with('/'))
                {
                    match workspace.stat(path).await {
                        Ok(Some(_)) => {}
                        Ok(None) | Err(WorkspaceError::NotFound) => {
                            return Err(app_error("project_model.media_purged"));
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        let mut working = WorkingSet::new(workspace);
        for segment in &segments {
            for file in segment {
                working
                    .stage_history_file(file, redo)
                    .await
                    .map_err(|failure| {
                        self.failure_error(semantic.epoch().project(), &transaction, failure)
                    })?;
            }
        }
        let mutations = working.mutations();
        let files = if mutations.is_empty() {
            Vec::new()
        } else {
            let published = self
                .publish_mutations(&working, &mutations, &CancellationToken::new())
                .await
                .map_err(|failure| {
                    self.failure_error(semantic.epoch().project(), &transaction, failure)
                })?;
            working.step_files(&published)
        };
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
            recorded_in_history: outcome.recorded_in_history,
        }))
    }

    async fn ensure_writable(
        &self,
        workspace: &Workspace,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        if workspace.pending_recovery(cancel).await? {
            return Err(app_error("project_model.recovery_required"));
        }
        Ok(())
    }

    pub(crate) fn transaction_target(
        &self,
        epoch: Option<&ProjectEpoch>,
    ) -> Result<(u64, Workspace, Arc<crate::semantic::SemanticProject>), AppError> {
        let state = self.state();
        state.available()?;
        let project = state.project()?;
        let semantic = Arc::clone(&project.semantic);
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

    pub(crate) fn validate_epoch(
        &self,
        semantic: &Arc<crate::semantic::SemanticProject>,
        epoch: Option<&ProjectEpoch>,
    ) -> Result<(), AppError> {
        self.validate_epoch_with(semantic, epoch, false)
    }

    pub(crate) fn validate_epoch_with(
        &self,
        semantic: &Arc<crate::semantic::SemanticProject>,
        epoch: Option<&ProjectEpoch>,
        allow_closing: bool,
    ) -> Result<(), AppError> {
        let state = self.state();
        if allow_closing {
            if state.closed {
                return Err(app_error("app.shutdown_in_progress"));
            }
        } else {
            state.available()?;
        }
        let project = state.project()?;
        let active_match = Arc::ptr_eq(&project.semantic, semantic);
        if !active_match {
            return Err(app_error("project_model.stale_plan"));
        }
        if let Some(epoch) = epoch
            && (project.id != epoch.session() || semantic.epoch().project() != epoch.project())
        {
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
            recorded_in_history: false,
        }
    }

    async fn publish_mutations(
        &self,
        working: &WorkingSet,
        mutations: &[Mutation],
        cancel: &CancellationToken,
    ) -> Result<Vec<Option<FileRevision>>, ApplyFailure> {
        if cancel.is_cancelled() {
            return Err(ApplyFailure::Error(app_error("app.cancelled")));
        }
        let workspace = &working.workspace;
        ensure_mutation_parent_directories(workspace, mutations).await?;
        let mut outcomes = Vec::with_capacity(mutations.len());
        if mutations.len() == 1 {
            let mutation = &mutations[0];
            match &mutation.change {
                MutationChange::Write { bytes, entry } => {
                    let written = match &mutation.expected {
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
                        }
                        None => {
                            workspace
                                .write(&mutation.path, bytes, WriteMode::CreateNew)
                                .await
                        }
                    };
                    match written {
                        Ok(revision) => outcomes.push(Some(revision)),
                        Err(error) => {
                            return Err(publish_failure(working, mutations, error, cancel).await);
                        }
                    }
                }
                MutationChange::Delete => {
                    let expected = mutation.expected.clone().ok_or_else(|| {
                        ApplyFailure::Error(app_error("app.semantic_transaction_invalid"))
                    })?;
                    let batch = ProjectWriteBatch::new()
                        .with(ProjectChange::delete(mutation.path.clone(), expected));
                    match workspace.publish_batch(batch, cancel).await {
                        Ok(_) => outcomes.push(None),
                        Err(error) => {
                            return Err(publish_failure(working, mutations, error, cancel).await);
                        }
                    }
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
                    match workspace.publish_batch(batch, cancel).await {
                        Ok(_) => outcomes.push(Some(expected)),
                        Err(error) => {
                            return Err(publish_failure(working, mutations, error, cancel).await);
                        }
                    }
                }
            }
            return Ok(outcomes);
        }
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
        match workspace.publish_batch(batch, cancel).await {
            Ok(_) => {}
            Err(error) => return Err(publish_failure(working, mutations, error, cancel).await),
        }
        for mutation in mutations {
            outcomes.push(match &mutation.change {
                MutationChange::Write { bytes, .. } => Some(FileRevision::from_bytes(bytes)),
                MutationChange::Delete => None,
                MutationChange::Move { .. } => mutation.expected.clone(),
            });
        }
        Ok(outcomes)
    }

    fn failure_error(
        &self,
        project: &ProjectId,
        transaction: &TransactionId,
        failure: ApplyFailure,
    ) -> AppError {
        match failure {
            ApplyFailure::Conflict(conflict) => {
                let mut state = self.state();
                state.emit(AppEvent::ProjectEditConflict {
                    project: project.clone(),
                    transaction: transaction.as_str().to_owned(),
                    paths: vec![conflict.path.clone()],
                });
                let mut builder =
                    AppError::builder(ErrorCode::from_static("project_model.revision_conflict"));
                builder = builder.param("path", conflict.path.as_str().to_owned());
                builder.build()
            }
            ApplyFailure::Error(error) => error,
            ApplyFailure::Manifest(diagnostics) => {
                let mut builder =
                    AppError::builder(ErrorCode::from_static("project_model.invalid_manifest"));
                for diagnostic in diagnostics {
                    builder = builder.cause(ErrorCode::from_static(diagnostic.code().as_str()));
                }
                builder.build()
            }
        }
    }

    fn agent_failure_error(
        &self,
        _project: Option<&ProjectId>,
        _transaction: &TransactionId,
        failure: ApplyFailure,
    ) -> AgentEditError {
        match failure {
            ApplyFailure::Conflict(conflict) => AgentEditError::Conflict(conflict),
            ApplyFailure::Error(error) => AgentEditError::Error(error),
            ApplyFailure::Manifest(diagnostics) => AgentEditError::Manifest(diagnostics),
        }
    }

    async fn refresh_file_revisions(
        &self,
        project_id: u64,
        semantic: &Arc<crate::semantic::SemanticProject>,
        files: &[StepFile],
    ) {
        let workspace = {
            let state = self.state();
            match state
                .project
                .as_ref()
                .filter(|project| project.id == project_id)
            {
                Some(project) => project.workspace.clone(),
                None => return,
            }
        };
        for file in files {
            if let Some(from) = &file.moved_from {
                semantic.forget_file_revision(from);
            }
            if file.path.as_str().starts_with(".openflow/") {
                continue;
            }
            let expected_size = file.after.as_ref().map(|bytes| bytes.len() as u64);
            match &file.after_revision {
                Some(revision) => match workspace.stat(&file.path).await {
                    Ok(Some(info)) => {
                        let size_matches = expected_size.is_none_or(|size| info.size() == size);
                        if info.entry_type() == EntryType::File && size_matches {
                            semantic.remember_file_revision(&file.path, &info, revision.clone());
                        } else {
                            semantic.forget_file_revision(&file.path);
                        }
                    }
                    Ok(None) => semantic.forget_file_revision(&file.path),
                    Err(error) => {
                        logging::debug!(
                            error.code = %error.code(),
                            "app.file_revision_refresh_skipped"
                        );
                        semantic.forget_file_revision(&file.path);
                    }
                },
                None => semantic.forget_file_revision(&file.path),
            }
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
        self.refresh_file_revisions(project_id, semantic, files)
            .await;
        let snapshot = Arc::clone(&outcome.snapshot);
        let symbols = outcome.symbols.clone();
        let semantic_project = semantic.epoch().project().clone();
        let history_version = outcome.history_version;
        let can_undo = semantic.can_undo();
        let can_redo = semantic.can_redo();
        let (_, manifest_name) = semantic.manifest_summary();
        {
            let mut state = self.state();
            state.emit(AppEvent::SemanticSnapshotChanged {
                project: semantic_project.clone(),
                version: snapshot.version(),
                snapshot,
                paths,
                symbols,
            });
            state.emit(AppEvent::ProjectHistoryChanged {
                project: semantic_project.clone(),
                version: history_version,
                can_undo,
                can_redo,
            });
            let changed_summary = if let Some(project) = state
                .project
                .as_mut()
                .filter(|project| project.id == project_id)
            {
                if project.summary.name() != manifest_name {
                    project.summary = ProjectSummary::new(
                        project.summary.directory().to_path_buf(),
                        manifest_name,
                        Some(semantic_project.as_str().to_owned()),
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
        self.refresh_registration(project_id, semantic, files).await;
        Ok(())
    }

    async fn after_agent_transaction(
        &self,
        project_id: u64,
        semantic: &Arc<crate::semantic::SemanticProject>,
        files: &[StepFile],
        outcome: &crate::semantic::SnapshotOutcome,
        paths: Vec<WorkspacePath>,
    ) -> Result<(), AppError> {
        self.refresh_file_revisions(project_id, semantic, files)
            .await;
        let snapshot = Arc::clone(&outcome.snapshot);
        let symbols = outcome.symbols.clone();
        let semantic_project = semantic.epoch().project().clone();
        let (_, manifest_name) = semantic.manifest_summary();
        {
            let mut state = self.state();
            state.emit(AppEvent::SemanticSnapshotChanged {
                project: semantic_project.clone(),
                version: snapshot.version(),
                snapshot,
                paths,
                symbols,
            });
            let changed_summary = if let Some(project) = state
                .project
                .as_mut()
                .filter(|project| project.id == project_id)
            {
                if project.summary.name() != manifest_name {
                    project.summary = ProjectSummary::new(
                        project.summary.directory().to_path_buf(),
                        manifest_name,
                        Some(semantic_project.as_str().to_owned()),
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
        self.refresh_registration(project_id, semantic, files).await;
        Ok(())
    }

    fn record_repair_evidence(
        &self,
        semantic: &Arc<crate::semantic::SemanticProject>,
        files: &[StepFile],
    ) {
        for file in files {
            let (Some(before), Some(after)) = (&file.before, &file.after) else {
                continue;
            };
            if before.as_ref() == after.as_ref() {
                continue;
            }
            if crate::semantic::source_kind(&file.path).is_none() {
                continue;
            }
            let before_root = crate::semantic::root_identity(&file.path, before);
            let after_root = crate::semantic::root_identity(&file.path, after);
            if before_root.is_none() || before_root == after_root {
                continue;
            }
            let (Some(before_revision), Some(after_revision)) =
                (&file.before_revision, &file.after_revision)
            else {
                continue;
            };
            semantic.record_repair_evidence(
                &file.path,
                crate::semantic::RepairEvidence {
                    before: Arc::clone(before),
                    before_revision: before_revision.clone(),
                    after: Arc::clone(after),
                    after_revision: after_revision.clone(),
                },
            );
        }
    }

    async fn refresh_registration(
        &self,
        project_id: u64,
        semantic: &Arc<crate::semantic::SemanticProject>,
        files: &[StepFile],
    ) {
        let manifest_changed = files
            .iter()
            .any(|file| file.path.as_str() == crate::semantic::MANIFEST_PATH_TEXT);
        if !manifest_changed {
            return;
        }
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
                "app.project_registration_name_refresh_failed"
            );
        }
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

async fn publish_failure(
    working: &WorkingSet,
    mutations: &[Mutation],
    error: WorkspaceError,
    cancel: &CancellationToken,
) -> ApplyFailure {
    match error {
        WorkspaceError::RecoveryRequired => {
            ApplyFailure::Error(app_error("project_model.recovery_required"))
        }
        WorkspaceError::Conflict | WorkspaceError::AlreadyExists => {
            for mutation in mutations {
                match latest_mutation_conflict(working, mutation, cancel).await {
                    Ok(Some(failure)) => return failure,
                    Ok(None) => {}
                    Err(failure) => return failure,
                }
            }
            match mutations.first() {
                Some(mutation) => ApplyFailure::Conflict(AgentEditConflict {
                    path: mutation.path.clone(),
                    revision: None,
                    latest: None,
                    ranges: Vec::new(),
                    fragment: String::new(),
                }),
                None => ApplyFailure::Error(app_error("app.semantic_transaction_invalid")),
            }
        }
        error => ApplyFailure::Error(error.into()),
    }
}

async fn latest_mutation_conflict(
    working: &WorkingSet,
    mutation: &Mutation,
    cancel: &CancellationToken,
) -> Result<Option<ApplyFailure>, ApplyFailure> {
    match &mutation.change {
        MutationChange::Move { from } => {
            let source = read_latest(working, from, cancel).await?;
            let source_stale = match (&source, &mutation.expected) {
                (Some((_, revision)), Some(expected)) => revision != expected,
                (None, Some(_)) => true,
                (Some(_), None) => true,
                (None, None) => false,
            };
            if source_stale {
                return Ok(Some(conflict_at(from, source)));
            }
            let destination = read_latest(working, &mutation.path, cancel).await?;
            if destination.is_some() {
                return Ok(Some(conflict_at(&mutation.path, destination)));
            }
            Ok(None)
        }
        MutationChange::Write { .. } | MutationChange::Delete => {
            let latest = read_latest(working, &mutation.path, cancel).await?;
            let unchanged = match (&latest, &mutation.expected) {
                (Some((_, revision)), Some(expected)) => revision == expected,
                (None, None) => true,
                (Some(_), None) | (None, Some(_)) => false,
            };
            Ok(if unchanged {
                None
            } else {
                Some(conflict_at(&mutation.path, latest))
            })
        }
    }
}

async fn read_latest(
    working: &WorkingSet,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<(Arc<[u8]>, FileRevision)>, ApplyFailure> {
    match working.workspace.read(path, cancel).await {
        Ok(content) => {
            let (bytes, revision) = content.into_parts();
            Ok(Some((Arc::from(bytes), revision)))
        }
        Err(WorkspaceError::NotFound) => Ok(None),
        Err(error) => Err(ApplyFailure::Error(error.into())),
    }
}

fn conflict_at(path: &WorkspacePath, latest: Option<(Arc<[u8]>, FileRevision)>) -> ApplyFailure {
    let (latest, revision) = match latest {
        Some((bytes, revision)) => (Some(bytes), Some(revision)),
        None => (None, None),
    };
    ApplyFailure::Conflict(AgentEditConflict {
        path: path.clone(),
        revision,
        fragment: bounded_fragment(latest.as_deref().unwrap_or_default()),
        latest,
        ranges: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(edits: &[ScalarEdit], base: &[char]) -> String {
        let mut result = String::new();
        let mut cursor = 0usize;
        for edit in edits {
            result.extend(base[cursor..edit.start].iter());
            result.extend(edit.replacement.iter());
            cursor = edit.end;
        }
        result.extend(base[cursor..].iter());
        result
    }

    #[test]
    fn scalar_diff_reconstructs_the_target() {
        for (base, other) in [
            ("alpha\nbeta\ngamma\n", "alpha\nbeta two\ngamma\n"),
            ("one two three", "one 2 three"),
            ("abcdef", "axcdef"),
            ("", "created"),
            ("removed", ""),
            ("same", "same"),
            ("a\nb\nc\nd\ne", "a\nb\nX\nY\ne"),
        ] {
            let base_characters: Vec<char> = base.chars().collect();
            let other_characters: Vec<char> = other.chars().collect();
            let edits = diff_scalars(&base_characters, &other_characters).expect("diff");
            assert_eq!(apply(&edits, &base_characters), other);
        }
    }

    #[test]
    fn large_files_anchor_rebase_on_unchanged_lines() {
        let mut base = String::new();
        for index in 0..40_000 {
            base.push_str(&format!("node-{index:05} value={index} padding padding\n"));
        }
        let proposed = base
            .replacen("node-00010 value=10", "node-00010 value=100", 1)
            .replacen("node-39990 value=39990", "node-39990 value=99999", 1);
        let current = base.replacen("node-20000 value=20000", "node-20000 value=20200", 1);
        let merged = checked_replace(base.as_bytes(), proposed.as_bytes(), current.as_bytes())
            .expect("line anchored merge");
        let merged = String::from_utf8(merged).expect("utf8");
        assert!(merged.contains("node-00010 value=100 padding padding\n"));
        assert!(merged.contains("node-20000 value=20200 padding padding\n"));
        assert!(merged.contains("node-39990 value=99999 padding padding\n"));
        assert!(merged.contains("node-00011 value=11 padding padding\n"));
    }

    #[test]
    fn checked_replace_merges_disjoint_fields_and_rejects_overlaps() {
        let base = b"<entity name=\"Hero\" mood=\"calm\" />";
        let proposed = b"<entity name=\"Hero\" mood=\"bold\" />";
        let current = b"<entity name=\"Chosen\" mood=\"calm\" />";
        let merged = checked_replace(base, proposed, current).expect("merge");
        assert_eq!(
            std::str::from_utf8(&merged).expect("utf8"),
            "<entity name=\"Chosen\" mood=\"bold\" />"
        );
        let overlap = checked_replace(b"alpha beta gamma", b"alpha BETA gamma", b"alpha BET gamma");
        assert!(overlap.is_err());
    }

    #[test]
    fn checked_replace_treats_already_applied_edits_as_noops() {
        let base = b"alpha\nbeta\n";
        let proposed = b"alpha\nBETA\n";
        assert_eq!(
            checked_replace(base, proposed, proposed).expect("noop"),
            proposed.to_vec()
        );
        assert_eq!(
            checked_replace(base, base, b"alpha\ngamma\n").expect("noop"),
            b"alpha\ngamma\n".to_vec()
        );
    }

    #[test]
    fn undo_does_not_store_steps_over_the_memory_budget() {
        let oversized: Arc<[u8]> = Arc::from(vec![0_u8; MAXIMUM_UNDO_BYTES / 2 + 1]);
        let step = |bytes: Arc<[u8]>| StepFile {
            path: WorkspacePath::parse("docs/large.md").expect("path"),
            before: Some(Arc::clone(&bytes)),
            before_revision: None,
            after: Some(bytes),
            after_revision: None,
            moved_from: None,
        };
        let mut stack = UndoStack::default();
        stack.record("transaction-oversized", vec![step(oversized)]);
        assert!(!stack.can_undo());
        let small: Arc<[u8]> = Arc::from(vec![0_u8; 16]);
        stack.record("transaction-small", vec![step(small)]);
        assert!(stack.can_undo());
    }

    #[test]
    fn agent_turns_group_into_one_step_and_seal_after_finish() {
        let turn = AgentTurnKey::new(RunId::new(), "message");
        let file = |byte: u8| StepFile {
            path: WorkspacePath::parse("entities/a.xml").expect("path"),
            before: Some(Arc::from(vec![byte])),
            before_revision: None,
            after: Some(Arc::from(vec![byte + 1])),
            after_revision: None,
            moved_from: None,
        };
        let mut stack = UndoStack::default();
        stack.append_agent_step(&turn, vec![file(1)]);
        stack.append_agent_step(&turn, vec![file(3)]);
        assert!(!stack.can_undo());
        assert!(stack.finish_agent_turn(&turn));
        assert!(stack.can_undo());
        assert!(!stack.finish_agent_turn(&turn));
        stack.append_agent_step(&turn, vec![file(5)]);
        let step = stack.peek_undo().expect("step");
        assert_eq!(step.segments.len(), 2);
    }

    #[test]
    fn pending_agent_turns_over_the_memory_budget_drop_the_oldest_first() {
        let bytes: Arc<[u8]> = Arc::from(vec![0_u8; MAXIMUM_UNDO_BYTES / 4 + 1]);
        let turns = (0..8)
            .map(|index| AgentTurnKey::new(RunId::new(), format!("message-{index}")))
            .collect::<Vec<_>>();
        let mut stack = UndoStack::default();
        for turn in &turns {
            stack.append_agent_step(
                turn,
                vec![StepFile {
                    path: WorkspacePath::parse("docs/large.md").expect("path"),
                    before: None,
                    before_revision: None,
                    after: Some(Arc::clone(&bytes)),
                    after_revision: None,
                    moved_from: None,
                }],
            );
        }
        let recorded = turns
            .iter()
            .map(|turn| stack.finish_agent_turn(turn))
            .collect::<Vec<_>>();
        assert_eq!(
            recorded,
            [false, false, false, false, false, true, true, true]
        );
    }

    #[tokio::test]
    async fn agent_patches_cannot_replace_delete_or_move_the_continuity_ledger() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = workspace::WorkspaceRoot::open(directory.path())
            .await
            .expect("open root");
        let workspace = Workspace::new(root);
        let ledger = WorkspacePath::parse(CONTINUITY_LEDGER_PATH).expect("ledger path");
        let notes = WorkspacePath::parse("docs/notes.md").expect("notes path");
        let recased = WorkspacePath::parse("Continuity/Events.JSONL").expect("recased path");
        assert!(is_reserved_agent_path(&recased));
        assert!(!is_reserved_agent_path(&notes));
        let observed: Arc<[u8]> = Arc::from(b"{}\n".as_slice());
        let revision = FileRevision::from_bytes(&observed);
        let emptied: Arc<[u8]> = Arc::from(b"".as_slice());
        for patch in [
            ProjectPatch::AgentCreate {
                path: ledger.clone(),
                bytes: Arc::clone(&emptied),
            },
            ProjectPatch::AgentReplace {
                path: ledger.clone(),
                observed: Arc::clone(&observed),
                revision: revision.clone(),
                entry: None,
                bytes: Arc::clone(&emptied),
            },
            ProjectPatch::AgentDelete {
                path: ledger.clone(),
                observed: Arc::clone(&observed),
                revision: revision.clone(),
                entry: None,
            },
            ProjectPatch::AgentMove {
                from: ledger.clone(),
                to: notes.clone(),
                observed: Arc::clone(&observed),
                revision: revision.clone(),
                entry: None,
                bytes: Arc::clone(&observed),
            },
        ] {
            match WorkingSet::new(workspace.clone())
                .apply(&patch, &CancellationToken::new())
                .await
            {
                Err(ApplyFailure::Error(error)) => {
                    assert_eq!(error.code().as_str(), "project_model.protected_path");
                }
                other => panic!("{patch:?}: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn working_set_materializes_queued_non_semantic_move_on_follow_up_patches() {
        let directory = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(directory.path().join("media")).expect("media dir");
        let root = workspace::WorkspaceRoot::open(directory.path())
            .await
            .expect("open root");
        let workspace = Workspace::new(root);
        let cancel = CancellationToken::new();
        let path_a = WorkspacePath::parse("media/a.bin").expect("path a");
        let path_b = WorkspacePath::parse("media/b.bin").expect("path b");
        let path_c = WorkspacePath::parse("media/c.bin").expect("path c");
        let rev_a = workspace
            .write(&path_a, b"payload-a", workspace::WriteMode::CreateNew)
            .await
            .expect("write a");

        let mut chained = WorkingSet::new(workspace.clone());
        chained
            .apply(
                &ProjectPatch::MoveFile {
                    from: path_a.clone(),
                    to: path_b.clone(),
                    expected: rev_a.clone(),
                },
                &cancel,
            )
            .await
            .expect("first move");
        assert_eq!(chained.movements.len(), 1);
        chained
            .apply(
                &ProjectPatch::MoveFile {
                    from: path_b.clone(),
                    to: path_c.clone(),
                    expected: rev_a.clone(),
                },
                &cancel,
            )
            .await
            .expect("second move");
        assert!(chained.movements.is_empty());
        let mutations = chained.mutations();
        assert_eq!(mutations.len(), 1);
        assert_eq!(mutations[0].path, path_c);
        assert!(matches!(
            &mutations[0].change,
            MutationChange::Move { from } if from == &path_a
        ));

        let mut rewrite_vacated = WorkingSet::new(workspace.clone());
        rewrite_vacated
            .apply(
                &ProjectPatch::MoveFile {
                    from: path_a.clone(),
                    to: path_b.clone(),
                    expected: rev_a.clone(),
                },
                &cancel,
            )
            .await
            .expect("move a to b");
        rewrite_vacated
            .apply(
                &ProjectPatch::Write {
                    path: path_a.clone(),
                    bytes: Arc::from(b"replacement".as_slice()),
                    expected: None,
                },
                &cancel,
            )
            .await
            .expect("write vacated a");
        assert!(rewrite_vacated.movements.is_empty());
        let mutations = rewrite_vacated.mutations();
        assert_eq!(mutations.len(), 2);
        assert!(mutations.iter().any(|m| m.path == path_a));
        assert!(mutations.iter().any(|m| m.path == path_b));

        let mut write_then_move = WorkingSet::new(workspace);
        write_then_move
            .apply(
                &ProjectPatch::Write {
                    path: path_a.clone(),
                    bytes: Arc::from(b"updated-a".as_slice()),
                    expected: Some(rev_a),
                },
                &cancel,
            )
            .await
            .expect("write a");
        let updated_rev = FileRevision::from_bytes(b"updated-a");
        write_then_move
            .apply(
                &ProjectPatch::MoveFile {
                    from: path_a.clone(),
                    to: path_b.clone(),
                    expected: updated_rev,
                },
                &cancel,
            )
            .await
            .expect("move updated a");
        assert!(write_then_move.movements.is_empty());
        let mutations = write_then_move.mutations();
        assert_eq!(mutations.len(), 2);
    }
}
