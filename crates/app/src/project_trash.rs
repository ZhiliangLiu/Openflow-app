use std::collections::BTreeMap;
use std::collections::BTreeSet;

use chrono::DateTime;
use chrono::SecondsFormat;
use chrono::TimeDelta;
use chrono::Utc;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use types::CancellationToken;
use uuid::Uuid;
use workspace::FileRevision;
use workspace::Workspace;
use workspace::WorkspaceError;
use workspace::WorkspacePath;

use crate::media_generation::active_semantic_media_inputs;
use crate::project_history::managed_files;
use crate::project_history::managed_texts;
use crate::project_history::mentions_media_path;
use crate::*;

const TRASH_ENTRY_VERSION: u32 = 1;
const TRASH_RETENTION_DAYS: i64 = 7;
const TRASH_ENTRY_LIMIT: u64 = 1024 * 1024;
const REFERENCE_TEXT_LIMIT: u64 = 2 * 1024 * 1024;
pub(crate) const TRASH_DIRECTORY: &str = ".openflow/trash";
const TRASH_FILES_DIRECTORY: &str = ".openflow/trash/files";
const TRASH_ENTRIES_DIRECTORY: &str = ".openflow/trash/entries";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TrashReason {
    Replaced,
    VariantRemoved,
    SourceDeleted,
    TakeSuperseded,
    CandidateNotAdopted,
    Manual,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TrashId {
    text: String,
}

impl TrashId {
    pub(crate) fn new() -> Self {
        Self {
            text: Uuid::now_v7().hyphenated().to_string(),
        }
    }

    pub fn parse(text: impl Into<String>) -> Result<Self, AppError> {
        let text = text.into();
        Uuid::parse_str(&text).map_err(|_| app_error("app.invalid_trash_entry"))?;
        Ok(Self { text })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for TrashId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text)
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrashEntry {
    id: TrashId,
    original_path: WorkspacePath,
    blake3: String,
    size: u64,
    reason: TrashReason,
    removed_at: DateTime<Utc>,
    symbol: Option<String>,
    candidate: Option<String>,
}

impl TrashEntry {
    pub fn id(&self) -> &TrashId {
        &self.id
    }

    pub fn original_path(&self) -> &WorkspacePath {
        &self.original_path
    }

    pub fn blake3(&self) -> &str {
        &self.blake3
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn reason(&self) -> TrashReason {
        self.reason
    }

    pub fn removed_at(&self) -> DateTime<Utc> {
        self.removed_at
    }

    pub fn expires_at(&self) -> DateTime<Utc> {
        self.removed_at + TimeDelta::days(TRASH_RETENTION_DAYS)
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at()
    }

    pub fn symbol(&self) -> Option<&str> {
        self.symbol.as_deref()
    }

    pub fn candidate(&self) -> Option<&str> {
        self.candidate.as_deref()
    }

    pub fn file_path(&self) -> Result<WorkspacePath, AppError> {
        trash_file_path(self)
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct TrashQuery {}

impl TrashQuery {
    pub fn new() -> Self {
        Self {}
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrashPage {
    entries: Vec<TrashEntry>,
    used_bytes: u64,
    digest: String,
}

impl TrashPage {
    pub fn entries(&self) -> &[TrashEntry] {
        &self.entries
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrashPurgeApproval {
    project: ProjectId,
    entries: Vec<TrashId>,
    digest: String,
}

impl TrashPurgeApproval {
    pub fn new(project: ProjectId, entries: Vec<TrashId>, digest: impl Into<String>) -> Self {
        Self {
            project,
            entries,
            digest: digest.into(),
        }
    }

    pub fn everything(project: ProjectId, page: &TrashPage) -> Self {
        Self::new(
            project,
            page.entries()
                .iter()
                .map(|entry| entry.id().clone())
                .collect(),
            page.digest(),
        )
    }

    pub fn project(&self) -> &ProjectId {
        &self.project
    }

    pub fn entries(&self) -> &[TrashId] {
        &self.entries
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrashReport {
    purged: Vec<TrashId>,
    retained: Vec<TrashId>,
    bytes: u64,
}

impl TrashReport {
    pub fn purged(&self) -> &[TrashId] {
        &self.purged
    }

    pub fn retained(&self) -> &[TrashId] {
        &self.retained
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

#[derive(Clone, Debug)]
enum MediaTrashExpectation {
    Revision(FileRevision),
    Listing(FileInfo),
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MediaTrashCandidate {
    path: WorkspacePath,
    expected: MediaTrashExpectation,
    reason: TrashReason,
    symbol: Option<String>,
    candidate: Option<String>,
}

impl MediaTrashCandidate {
    pub fn new(path: WorkspacePath, expected: FileRevision, reason: TrashReason) -> Self {
        Self {
            path,
            expected: MediaTrashExpectation::Revision(expected),
            reason,
            symbol: None,
            candidate: None,
        }
    }

    pub fn from_listing(info: FileInfo, reason: TrashReason) -> Self {
        Self {
            path: info.path().clone(),
            expected: MediaTrashExpectation::Listing(info),
            reason,
            symbol: None,
            candidate: None,
        }
    }

    pub fn with_symbol(mut self, symbol: impl Into<String>) -> Self {
        self.symbol = Some(symbol.into());
        self
    }

    pub fn with_candidate(mut self, candidate: impl Into<String>) -> Self {
        self.candidate = Some(candidate.into());
        self
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn expected(&self) -> Option<&FileRevision> {
        match &self.expected {
            MediaTrashExpectation::Revision(revision) => Some(revision),
            MediaTrashExpectation::Listing(_) => None,
        }
    }

    pub fn reason(&self) -> TrashReason {
        self.reason
    }

    fn expectation(&self) -> &MediaTrashExpectation {
        &self.expected
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MediaTrashRequest {
    candidates: Vec<MediaTrashCandidate>,
    active_inputs: Vec<WorkspacePath>,
    record_history: bool,
    epoch: Option<ProjectEpoch>,
}

impl Default for MediaTrashRequest {
    fn default() -> Self {
        Self {
            candidates: Vec::new(),
            active_inputs: Vec::new(),
            record_history: true,
            epoch: None,
        }
    }
}

impl MediaTrashRequest {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_candidate(mut self, candidate: MediaTrashCandidate) -> Self {
        self.candidates.push(candidate);
        self
    }

    pub fn with_active_input(mut self, path: WorkspacePath) -> Self {
        self.active_inputs.push(path);
        self
    }

    pub fn with_active_inputs(mut self, paths: impl IntoIterator<Item = WorkspacePath>) -> Self {
        self.active_inputs.extend(paths);
        self
    }

    pub fn with_epoch(mut self, epoch: ProjectEpoch) -> Self {
        self.epoch = Some(epoch);
        self
    }

    pub fn without_undo(mut self) -> Self {
        self.record_history = false;
        self
    }

    pub fn candidates(&self) -> &[MediaTrashCandidate] {
        &self.candidates
    }

    pub fn active_inputs(&self) -> &[WorkspacePath] {
        &self.active_inputs
    }

    pub fn epoch(&self) -> Option<&ProjectEpoch> {
        self.epoch.as_ref()
    }

    pub fn records_history(&self) -> bool {
        self.record_history
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrashMoveReport {
    entries: Vec<TrashEntry>,
    retained: Vec<WorkspacePath>,
}

impl TrashMoveReport {
    pub fn entries(&self) -> &[TrashEntry] {
        &self.entries
    }

    pub fn retained(&self) -> &[WorkspacePath] {
        &self.retained
    }
}

pub(crate) struct StoredTrashEntry {
    pub(crate) entry: TrashEntry,
    pub(crate) entry_path: WorkspacePath,
    pub(crate) entry_revision: FileRevision,
}

#[derive(Serialize, Deserialize)]
struct TrashEntryRecord {
    version: u32,
    original_path: String,
    blake3: String,
    size: u64,
    reason: TrashReason,
    removed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    candidate: Option<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl TrashEntry {
    fn to_record(&self) -> TrashEntryRecord {
        TrashEntryRecord {
            version: TRASH_ENTRY_VERSION,
            original_path: self.original_path.as_str().to_owned(),
            blake3: self.blake3.clone(),
            size: self.size,
            reason: self.reason,
            removed_at: self.removed_at.to_rfc3339_opts(SecondsFormat::Secs, true),
            symbol: self.symbol.clone(),
            candidate: self.candidate.clone(),
            extra: BTreeMap::new(),
        }
    }
}

fn entry_from_record(id: TrashId, record: TrashEntryRecord) -> Option<TrashEntry> {
    if record.version != TRASH_ENTRY_VERSION {
        return None;
    }
    let original_path = WorkspacePath::parse(&record.original_path).ok()?;
    if record.blake3.len() != 64 || !record.blake3.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let removed_at = DateTime::parse_from_rfc3339(&record.removed_at)
        .ok()?
        .with_timezone(&Utc);
    Some(TrashEntry {
        id,
        original_path,
        blake3: record.blake3,
        size: record.size,
        reason: record.reason,
        removed_at,
        symbol: record.symbol,
        candidate: record.candidate,
    })
}

pub(crate) fn trash_file_path(entry: &TrashEntry) -> Result<WorkspacePath, AppError> {
    let name = entry
        .original_path()
        .as_str()
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .ok_or_else(|| app_error("app.invalid_trash_entry"))?;
    WorkspacePath::parse(&format!(
        "{TRASH_FILES_DIRECTORY}/{}/{name}",
        entry.id().as_str()
    ))
    .map_err(AppError::from)
}

pub(crate) fn trash_entry_path(id: &TrashId) -> Result<WorkspacePath, AppError> {
    WorkspacePath::parse(&format!("{TRASH_ENTRIES_DIRECTORY}/{}.json", id.as_str()))
        .map_err(AppError::from)
}

pub(crate) async fn stored_trash_entries(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<Vec<StoredTrashEntry>, AppError> {
    let directory = WorkspacePath::parse(TRASH_ENTRIES_DIRECTORY)?;
    let entries = match workspace.list(&directory).await {
        Ok(entries) => entries,
        Err(WorkspaceError::NotFound) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut stored = Vec::new();
    for directory_entry in entries {
        if directory_entry.entry_type() != EntryType::File {
            continue;
        }
        let path = directory_entry.path().clone();
        let Some(name) = path.as_str().rsplit('/').next() else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let Ok(id) = TrashId::parse(id) else {
            continue;
        };
        let content = match workspace
            .read_limited(&path, TRASH_ENTRY_LIMIT, cancel)
            .await
        {
            Ok(content) => content,
            Err(WorkspaceError::NotFound) => continue,
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(WorkspaceError::FileTooLarge) => continue,
            Err(error) => return Err(error.into()),
        };
        let (bytes, revision) = content.into_parts();
        let Ok(record) = serde_json::from_slice::<TrashEntryRecord>(&bytes) else {
            logging::warn!("app.invalid_trash_entry_ignored");
            continue;
        };
        let Some(entry) = entry_from_record(id, record) else {
            logging::warn!("app.invalid_trash_entry_ignored");
            continue;
        };
        stored.push(StoredTrashEntry {
            entry,
            entry_path: path,
            entry_revision: revision,
        });
    }
    stored.sort_by(|left, right| {
        right
            .entry
            .removed_at()
            .cmp(&left.entry.removed_at())
            .then_with(|| left.entry.id().as_str().cmp(right.entry.id().as_str()))
    });
    Ok(stored)
}

pub(crate) async fn verified_trash_revision(
    workspace: &Workspace,
    stored: &StoredTrashEntry,
    cancel: &CancellationToken,
) -> Result<FileRevision, AppError> {
    let path = trash_file_path(&stored.entry)?;
    let digest = match workspace.digest_file_checked(&path, None, cancel).await {
        Ok(digest) => digest,
        Err(WorkspaceError::NotFound) => return Err(app_error("project_model.media_purged")),
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(error) => return Err(error.into()),
    };
    if digest.blake3() != stored.entry.blake3() || digest.size() != stored.entry.size() {
        return Err(app_error("project_model.media_purged"));
    }
    digest
        .revision()
        .cloned()
        .ok_or_else(|| app_error("app.semantic_transaction_invalid"))
}

fn page_digest(entries: &[TrashEntry]) -> String {
    let mut sorted = entries.iter().collect::<Vec<_>>();
    sorted.sort_by(|left, right| left.id().as_str().cmp(right.id().as_str()));
    let mut text = String::new();
    for entry in sorted {
        text.push_str(entry.id().as_str());
        text.push('\u{0}');
        text.push_str(entry.blake3());
        text.push('\u{0}');
        text.push_str(&entry.size().to_string());
        text.push('\n');
    }
    FileRevision::from_bytes(text.as_bytes())
        .as_str()
        .to_owned()
}

async fn load_trash_page(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<TrashPage, AppError> {
    let stored = stored_trash_entries(workspace, cancel).await?;
    let used_bytes = stored
        .iter()
        .map(|stored| stored.entry.size())
        .fold(0u64, u64::saturating_add);
    let entries = stored
        .into_iter()
        .map(|stored| stored.entry)
        .collect::<Vec<_>>();
    let digest = page_digest(&entries);
    Ok(TrashPage {
        entries,
        used_bytes,
        digest,
    })
}

struct ReferenceTexts {
    texts: Vec<String>,
    head_paths: Arc<BTreeSet<String>>,
}

async fn reference_texts_with_override(
    workspace: &Workspace,
    override_path: &WorkspacePath,
    override_text: &str,
    cancel: &CancellationToken,
) -> Result<Vec<String>, AppError> {
    let mut texts = Vec::new();
    let mut replaced = false;
    for path in managed_files(workspace, cancel).await? {
        if path.as_str() == override_path.as_str() {
            texts.push(override_text.to_owned());
            replaced = true;
            continue;
        }
        match workspace
            .read_limited(&path, REFERENCE_TEXT_LIMIT, cancel)
            .await
        {
            Ok(content) => {
                let (bytes, _) = content.into_parts();
                let text = String::from_utf8(bytes)
                    .map_err(|_| app_error("app.media_reference_pending"))?;
                texts.push(text);
            }
            Err(WorkspaceError::NotFound) => {}
            Err(WorkspaceError::FileTooLarge) => {
                return Err(app_error("app.media_reference_pending"));
            }
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => return Err(error.into()),
        }
    }
    if !replaced {
        texts.push(override_text.to_owned());
    }
    Ok(texts)
}

async fn current_reference_texts(
    workspace: &Workspace,
    semantic: &Arc<crate::semantic::SemanticProject>,
    override_text: Option<(&WorkspacePath, &str)>,
    cancel: &CancellationToken,
) -> Result<ReferenceTexts, AppError> {
    let texts = match override_text {
        Some((path, updated)) => {
            reference_texts_with_override(workspace, path, updated, cancel).await?
        }
        None => managed_texts(workspace, cancel).await?,
    };
    let head = workspace
        .repository_head(cancel)
        .await
        .map_err(crate::project_history::repository_error)?;
    let head_paths = semantic
        .history
        .head_paths(workspace, head.as_ref(), cancel)
        .await?;
    Ok(ReferenceTexts { texts, head_paths })
}

async fn reference_guard_with_override(
    workspace: &Workspace,
    semantic: &Arc<crate::semantic::SemanticProject>,
    override_text: Option<(&WorkspacePath, &str)>,
    cancel: &CancellationToken,
) -> Result<(ReferenceTexts, BTreeSet<String>), AppError> {
    let references = current_reference_texts(workspace, semantic, override_text, cancel).await?;
    let project_id = semantic.manifest().id().as_str().to_owned();
    let active_inputs = active_semantic_media_inputs(workspace, &project_id, cancel)
        .await?
        .into_iter()
        .map(|path| path.as_str().to_owned())
        .collect();
    Ok((references, active_inputs))
}

async fn reference_guard(
    workspace: &Workspace,
    semantic: &Arc<crate::semantic::SemanticProject>,
    cancel: &CancellationToken,
) -> Result<(ReferenceTexts, BTreeSet<String>), AppError> {
    reference_guard_with_override(workspace, semantic, None, cancel).await
}

fn active_input_strings(
    request: &MediaTrashRequest,
    collected: BTreeSet<String>,
) -> BTreeSet<String> {
    let mut active_inputs = collected;
    active_inputs.extend(
        request
            .active_inputs()
            .iter()
            .map(|path| path.as_str().to_owned()),
    );
    active_inputs
}

fn is_referenced(
    path: &WorkspacePath,
    references: &ReferenceTexts,
    active_inputs: &BTreeSet<String>,
) -> bool {
    active_inputs.contains(path.as_str())
        || references.head_paths.contains(path.as_str())
        || references
            .texts
            .iter()
            .any(|text| mentions_media_path(text, path.as_str()))
}

fn is_trashable_media_path(path: &WorkspacePath) -> bool {
    let text = path.as_str();
    text.starts_with("media/imports/") || text.starts_with("media/outputs/")
}

pub(crate) async fn journal_pending(workspace: &Workspace) -> Result<bool, AppError> {
    let directory = WorkspacePath::parse(".openflow/journal")?;
    match workspace.list(&directory).await {
        Ok(entries) => Ok(!entries.is_empty()),
        Err(WorkspaceError::NotFound) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

impl AppHandle {
    pub async fn trash_media(
        &self,
        request: MediaTrashRequest,
        cancel: CancellationToken,
    ) -> Result<TrashMoveReport, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.trash_media_inner(request, cancel).await })
            .await
    }

    async fn trash_media_inner(
        &self,
        request: MediaTrashRequest,
        cancel: CancellationToken,
    ) -> Result<TrashMoveReport, AppError> {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let (workspace, semantic) = match request.epoch() {
            Some(epoch) => {
                let (_, workspace, semantic) = self.transaction_target(Some(epoch))?;
                (workspace, semantic)
            }
            None => self.semantic_workspace()?,
        };
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, request.epoch())?;
        if journal_pending(&workspace).await? {
            return Err(app_error("app.media_reference_pending"));
        }
        let (references, active_inputs) = reference_guard(&workspace, &semantic, &cancel).await?;
        let active_inputs = active_input_strings(&request, active_inputs);
        let mut entries = Vec::new();
        let mut retained = Vec::new();
        let mut pending = Vec::new();
        let mut seen_candidates = std::collections::BTreeSet::new();
        for candidate in request.candidates() {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let path = candidate.path();
            if !seen_candidates.insert(path.as_str()) {
                continue;
            }
            if !is_trashable_media_path(path) {
                return Err(app_error("app.invalid_trash_entry"));
            }
            if is_referenced(path, &references, &active_inputs) {
                retained.push(path.clone());
                continue;
            }
            let digest = match candidate.expectation() {
                MediaTrashExpectation::Revision(revision) => {
                    workspace
                        .digest_file_checked(path, Some(revision), &cancel)
                        .await
                }
                MediaTrashExpectation::Listing(info) => match workspace.stat(path).await {
                    Ok(Some(current)) if info.matches(&current) => {
                        match workspace.digest_file_checked(path, None, &cancel).await {
                            Ok(digest) if info.matches_metadata(digest.metadata_before()) => {
                                Ok(digest)
                            }
                            Ok(_) => Err(WorkspaceError::Conflict),
                            Err(error) => Err(error),
                        }
                    }
                    Ok(Some(_)) => Err(WorkspaceError::Conflict),
                    Ok(None) => Err(WorkspaceError::NotFound),
                    Err(WorkspaceError::NotFound) => Err(WorkspaceError::NotFound),
                    Err(error) => Err(error),
                },
            };
            let digest = match digest {
                Ok(digest) => digest,
                Err(WorkspaceError::NotFound) => return Err(app_error("app.not_found")),
                Err(WorkspaceError::Conflict | WorkspaceError::FileChanged) => {
                    return Err(app_error("project_model.revision_conflict"));
                }
                Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
                Err(error) => return Err(error.into()),
            };
            let revision = digest
                .revision()
                .cloned()
                .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
            let id = TrashId::new();
            let entry = TrashEntry {
                id,
                original_path: path.clone(),
                blake3: digest.blake3().to_owned(),
                size: digest.size(),
                reason: candidate.reason(),
                removed_at: Utc::now(),
                symbol: candidate.symbol.clone(),
                candidate: candidate.candidate.clone(),
            };
            pending.push((entry, revision));
        }
        if pending.is_empty() {
            return Ok(TrashMoveReport { entries, retained });
        }
        let (references, active_inputs) = reference_guard(&workspace, &semantic, &cancel).await?;
        let active_inputs = active_input_strings(&request, active_inputs);
        let mut prepared = Vec::new();
        for (entry, revision) in pending {
            if is_referenced(entry.original_path(), &references, &active_inputs) {
                retained.push(entry.original_path().clone());
                continue;
            }
            let file_path = trash_file_path(&entry)?;
            let entry_path = trash_entry_path(entry.id())?;
            let record = serde_json::to_vec_pretty(&entry.to_record())
                .map_err(|_| app_error("app.invalid_trash_entry"))?;
            prepared.push(PreparedTrashEntry {
                entry,
                file_path,
                entry_path,
                record,
                revision,
            });
        }
        let mut patches = Vec::new();
        let mut created_dirs = Vec::new();
        for prepared in prepared {
            if let Err(error) = create_trash_directories(&workspace, prepared.entry.id()).await {
                remove_trash_entry_directory(&workspace, prepared.entry.id()).await;
                for id in &created_dirs {
                    remove_trash_entry_directory(&workspace, id).await;
                }
                return Err(error);
            }
            created_dirs.push(prepared.entry.id().clone());
            patches.push(ProjectPatch::move_file(
                prepared.entry.original_path().clone(),
                prepared.file_path,
                prepared.revision,
            ));
            patches.push(ProjectPatch::write(
                prepared.entry_path,
                prepared.record,
                None,
            ));
            entries.push(prepared.entry);
        }
        if patches.is_empty() {
            return Ok(TrashMoveReport { entries, retained });
        }
        let mut transaction =
            ProjectTransaction::new(semantic.epoch().clone()).with_patches(patches);
        if !request.records_history() {
            transaction = transaction.without_undo();
        }
        if let Err(error) = self.commit_locked(transaction, cancel).await {
            for id in &created_dirs {
                remove_trash_entry_directory(&workspace, id).await;
            }
            return Err(error);
        }
        logging::info!(
            count = entries.len() as u64,
            "app.media_moved_to_project_trash"
        );
        self.emit_trash_changed(&semantic);
        Ok(TrashMoveReport { entries, retained })
    }

    pub fn project_trash(&self, _query: TrashQuery) -> Result<TaskHandle<TrashPage>, AppError> {
        let (workspace, _semantic) = self.semantic_workspace()?;
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let future = async move { load_trash_page(&workspace, &task_cancel).await };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    pub async fn restore_trashed_media(
        &self,
        entry: TrashId,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.restore_trashed_media_inner(entry).await })
            .await
    }

    async fn restore_trashed_media_inner(
        &self,
        entry: TrashId,
    ) -> Result<TransactionReceipt, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        let cancel = CancellationToken::new();
        let _lane = semantic.lane.lock().await;
        self.validate_epoch(&semantic, None)?;
        if journal_pending(&workspace).await? {
            return Err(app_error("app.media_reference_pending"));
        }
        let stored = stored_trash_entries(&workspace, &cancel)
            .await?
            .into_iter()
            .find(|stored| stored.entry.id() == &entry)
            .ok_or_else(|| app_error("project_model.media_purged"))?;
        let revision = verified_trash_revision(&workspace, &stored, &cancel).await?;
        let original = stored.entry.original_path().clone();
        if workspace.stat(&original).await?.is_some() {
            return Err(app_error("project_model.revision_conflict"));
        }
        let file = trash_file_path(&stored.entry)?;
        let transaction = ProjectTransaction::new(semantic.epoch().clone())
            .with_patch(ProjectPatch::move_file(file, original, revision))
            .with_patch(ProjectPatch::delete(
                stored.entry_path.clone(),
                stored.entry_revision.clone(),
            ));
        let receipt = self.commit_locked(transaction, cancel).await?;
        remove_trash_entry_directory(&workspace, &entry).await;
        self.emit_trash_changed(&semantic);
        Ok(receipt)
    }

    pub fn purge_project_trash(
        &self,
        approval: TrashPurgeApproval,
    ) -> Result<TaskHandle<TrashReport>, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        if approval.project() != semantic.epoch().project() {
            return Err(app_error("project_model.stale_plan"));
        }
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let handle = self.clone();
        let future = async move {
            let _lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, None)?;
            let page = load_trash_page(&workspace, &task_cancel).await?;
            if page.digest() != approval.digest() {
                return Err(app_error("project_model.stale_plan"));
            }
            handle
                .purge_entries(&workspace, &semantic, approval.entries(), &task_cancel)
                .await
        };
        Ok(self.runtime_task_handle(future, Some(cancel)))
    }

    async fn purge_entries(
        &self,
        workspace: &Workspace,
        semantic: &Arc<crate::semantic::SemanticProject>,
        selected: &[TrashId],
        cancel: &CancellationToken,
    ) -> Result<TrashReport, AppError> {
        if journal_pending(workspace).await? {
            return Err(app_error("app.media_reference_pending"));
        }
        let (references, active_inputs) = reference_guard(workspace, semantic, cancel).await?;
        let stored = stored_trash_entries(workspace, cancel).await?;
        let mut purged = Vec::new();
        let mut retained = Vec::new();
        let mut bytes = 0u64;
        let mut seen = std::collections::BTreeSet::new();
        for id in selected {
            if !seen.insert(id.as_str()) {
                continue;
            }
            if cancel.is_cancelled() {
                if !purged.is_empty() {
                    self.emit_trash_changed(semantic);
                }
                return Err(app_error("app.cancelled"));
            }
            let Some(stored) = stored.iter().find(|stored| stored.entry.id() == id) else {
                continue;
            };
            if is_referenced(stored.entry.original_path(), &references, &active_inputs) {
                retained.push(id.clone());
                continue;
            }
            if let Err(error) = remove_trash_entry(workspace, stored, cancel).await {
                if !purged.is_empty() {
                    self.emit_trash_changed(semantic);
                }
                return Err(error);
            }
            bytes = bytes.saturating_add(stored.entry.size());
            purged.push(id.clone());
        }
        if !purged.is_empty() {
            logging::info!(
                count = purged.len() as u64,
                bytes,
                "app.project_trash_purged"
            );
            self.emit_trash_changed(semantic);
        }
        Ok(TrashReport {
            purged,
            retained,
            bytes,
        })
    }

    pub(crate) async fn purge_expired_trash(
        &self,
        workspace: &Workspace,
        semantic: &Arc<crate::semantic::SemanticProject>,
    ) -> Result<TrashReport, AppError> {
        let cancel = CancellationToken::new();
        let _lane = semantic.lane.lock().await;
        if journal_pending(workspace).await? {
            return Err(app_error("app.media_reference_pending"));
        }
        let page = load_trash_page(workspace, &cancel).await?;
        let now = Utc::now();
        let expired = page
            .entries()
            .iter()
            .filter(|entry| entry.is_expired(now))
            .map(|entry| entry.id().clone())
            .collect::<Vec<_>>();
        if expired.is_empty() {
            return Ok(TrashReport {
                purged: Vec::new(),
                retained: Vec::new(),
                bytes: 0,
            });
        }
        let (references, active_inputs) = reference_guard(workspace, semantic, &cancel).await?;
        let stored = stored_trash_entries(workspace, &cancel).await?;
        let mut purged = Vec::new();
        let mut retained = Vec::new();
        let mut bytes = 0u64;
        for id in expired {
            if cancel.is_cancelled() {
                if !purged.is_empty() {
                    self.emit_trash_changed(semantic);
                }
                return Err(app_error("app.cancelled"));
            }
            let Some(stored) = stored.iter().find(|stored| stored.entry.id() == &id) else {
                continue;
            };
            if is_referenced(stored.entry.original_path(), &references, &active_inputs) {
                retained.push(id);
                continue;
            }
            match remove_trash_entry(workspace, stored, &cancel).await {
                Ok(()) => {
                    bytes = bytes.saturating_add(stored.entry.size());
                    purged.push(id);
                }
                Err(error) if error.code().as_str() == "app.cancelled" => {
                    if !purged.is_empty() {
                        self.emit_trash_changed(semantic);
                    }
                    return Err(error);
                }
                Err(error) => {
                    logging::warn!(
                        target = %id.as_str(),
                        error.code = %error.code(),
                        "app.expired_project_trash_entry_purge_failed"
                    );
                    retained.push(id);
                }
            }
        }
        if !purged.is_empty() {
            logging::info!(
                count = purged.len() as u64,
                bytes,
                "app.expired_project_trash_purged"
            );
            self.emit_trash_changed(semantic);
        }
        Ok(TrashReport {
            purged,
            retained,
            bytes,
        })
    }
}

async fn create_trash_directories(workspace: &Workspace, id: &TrashId) -> Result<(), AppError> {
    workspace
        .create_directory(&WorkspacePath::parse(TRASH_DIRECTORY)?)
        .await?;
    workspace
        .create_directory(&WorkspacePath::parse(TRASH_ENTRIES_DIRECTORY)?)
        .await?;
    workspace
        .create_directory(&WorkspacePath::parse(TRASH_FILES_DIRECTORY)?)
        .await?;
    workspace
        .create_directory(&WorkspacePath::parse(&format!(
            "{TRASH_FILES_DIRECTORY}/{}",
            id.as_str()
        ))?)
        .await?;
    Ok(())
}

async fn remove_trash_entry(
    workspace: &Workspace,
    stored: &StoredTrashEntry,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let file = trash_file_path(&stored.entry)?;
    match workspace.digest_file_checked(&file, None, cancel).await {
        Ok(digest)
            if digest.blake3() == stored.entry.blake3() && digest.size() == stored.entry.size() => {
        }
        Ok(_) => {
            logging::warn!(
                target = %stored.entry.id().as_str(),
                "app.project_trash_entry_digest_mismatch_purged"
            );
        }
        Err(WorkspaceError::NotFound) => {}
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(error) => return Err(error.into()),
    }
    match workspace.prepare_deletion(&file, false).await {
        Ok(target) => {
            workspace.remove(target.confirmed_by_user()).await?;
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    match workspace.prepare_deletion(&stored.entry_path, false).await {
        Ok(target) => {
            workspace.remove(target.confirmed_by_user()).await?;
        }
        Err(WorkspaceError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    remove_trash_entry_directory(workspace, stored.entry.id()).await;
    Ok(())
}

pub(crate) async fn remove_trash_entry_directory(workspace: &Workspace, id: &TrashId) {
    if let Ok(directory) = WorkspacePath::parse(&format!("{TRASH_FILES_DIRECTORY}/{}", id.as_str()))
        && let Ok(target) = workspace.prepare_deletion(&directory, false).await
        && let Err(error) = workspace.remove(target.confirmed_by_user()).await
    {
        logging::debug!(
            error.code = %error.code(),
            "app.project_trash_directory_cleanup_skipped"
        );
    }
}

pub(crate) struct EntityMediaTrashStaging {
    pub(crate) patches: Vec<ProjectPatch>,
    pub(crate) trashed_files: Vec<WorkspacePath>,
    pub(crate) retained_files: Vec<WorkspacePath>,
    pub(crate) created_trash_entries: Vec<TrashId>,
}

struct PreparedTrashEntry {
    entry: TrashEntry,
    file_path: WorkspacePath,
    entry_path: WorkspacePath,
    record: Vec<u8>,
    revision: FileRevision,
}

pub(crate) async fn stage_paths_trash(
    workspace: &Workspace,
    paths: &[WorkspacePath],
    reason: TrashReason,
    cancel: &CancellationToken,
) -> Result<EntityMediaTrashStaging, AppError> {
    let mut staging = EntityMediaTrashStaging {
        patches: Vec::new(),
        trashed_files: Vec::new(),
        retained_files: Vec::new(),
        created_trash_entries: Vec::new(),
    };
    let mut prepared = Vec::new();
    for path in paths {
        let digest = match workspace.digest_file_checked(path, None, cancel).await {
            Ok(digest) => digest,
            Err(WorkspaceError::NotFound) => continue,
            Err(WorkspaceError::Conflict | WorkspaceError::FileChanged) => {
                return Err(app_error("project_model.revision_conflict"));
            }
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => return Err(error.into()),
        };
        let revision = digest
            .revision()
            .cloned()
            .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        let entry = TrashEntry {
            id: TrashId::new(),
            original_path: path.clone(),
            blake3: digest.blake3().to_owned(),
            size: digest.size(),
            reason,
            removed_at: Utc::now(),
            symbol: None,
            candidate: None,
        };
        let file_path = trash_file_path(&entry)?;
        let entry_path = trash_entry_path(entry.id())?;
        let record = serde_json::to_vec_pretty(&entry.to_record())
            .map_err(|_| app_error("app.invalid_trash_entry"))?;
        prepared.push(PreparedTrashEntry {
            entry,
            file_path,
            entry_path,
            record,
            revision,
        });
    }
    for prepared in prepared {
        if let Err(error) = create_trash_directories(workspace, prepared.entry.id()).await {
            remove_trash_entry_directory(workspace, prepared.entry.id()).await;
            for created in &staging.created_trash_entries {
                remove_trash_entry_directory(workspace, created).await;
            }
            return Err(error);
        }
        staging
            .created_trash_entries
            .push(prepared.entry.id().clone());
        staging.patches.push(ProjectPatch::move_file(
            prepared.entry.original_path().clone(),
            prepared.file_path,
            prepared.revision,
        ));
        staging.patches.push(ProjectPatch::write(
            prepared.entry_path,
            prepared.record,
            None,
        ));
        staging
            .trashed_files
            .push(prepared.entry.original_path().clone());
    }
    Ok(staging)
}

pub(crate) async fn stage_entity_media_trash(
    workspace: &Workspace,
    semantic: &Arc<crate::semantic::SemanticProject>,
    entity_path: &WorkspacePath,
    updated_xml: &str,
    media_paths: &[WorkspacePath],
    cancel: &CancellationToken,
) -> Result<EntityMediaTrashStaging, AppError> {
    let (references, active_inputs) = reference_guard_with_override(
        workspace,
        semantic,
        Some((entity_path, updated_xml)),
        cancel,
    )
    .await?;
    let mut staging = EntityMediaTrashStaging {
        patches: Vec::new(),
        trashed_files: Vec::new(),
        retained_files: Vec::new(),
        created_trash_entries: Vec::new(),
    };
    let mut prepared = Vec::new();
    for path in media_paths {
        if is_referenced(path, &references, &active_inputs) {
            staging.retained_files.push(path.clone());
            continue;
        }
        if !is_trashable_media_path(path) {
            continue;
        }
        let digest = match workspace.digest_file_checked(path, None, cancel).await {
            Ok(digest) => digest,
            Err(WorkspaceError::NotFound) => continue,
            Err(WorkspaceError::Conflict | WorkspaceError::FileChanged) => {
                return Err(app_error("project_model.revision_conflict"));
            }
            Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
            Err(error) => return Err(error.into()),
        };
        let revision = digest
            .revision()
            .cloned()
            .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        let entry = TrashEntry {
            id: TrashId::new(),
            original_path: path.clone(),
            blake3: digest.blake3().to_owned(),
            size: digest.size(),
            reason: TrashReason::Manual,
            removed_at: Utc::now(),
            symbol: None,
            candidate: None,
        };
        let file_path = trash_file_path(&entry)?;
        let entry_path = trash_entry_path(entry.id())?;
        let record = serde_json::to_vec_pretty(&entry.to_record())
            .map_err(|_| app_error("app.invalid_trash_entry"))?;
        prepared.push(PreparedTrashEntry {
            entry,
            file_path,
            entry_path,
            record,
            revision,
        });
    }
    for prepared in prepared {
        if let Err(error) = create_trash_directories(workspace, prepared.entry.id()).await {
            remove_trash_entry_directory(workspace, prepared.entry.id()).await;
            for created in &staging.created_trash_entries {
                remove_trash_entry_directory(workspace, created).await;
            }
            return Err(error);
        }
        staging
            .created_trash_entries
            .push(prepared.entry.id().clone());
        staging.patches.push(ProjectPatch::move_file(
            prepared.entry.original_path().clone(),
            prepared.file_path,
            prepared.revision,
        ));
        staging.patches.push(ProjectPatch::write(
            prepared.entry_path,
            prepared.record,
            None,
        ));
        staging
            .trashed_files
            .push(prepared.entry.original_path().clone());
    }
    Ok(staging)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn trash_media_cleans_up_created_directories_when_directory_creation_fails() {
        let temp = tempfile::tempdir().expect("temp");
        let data = temp.path().join("data");
        let installation = temp.path().join("installation");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&installation).expect("installation");
        let config = crate::AppConfig::new(
            data,
            installation,
            logging::LogConfig::new(temp.path().join("logs"), "test").with_stderr(false),
        )
        .with_runtime(tokio::runtime::Handle::current());
        let mut app = crate::App::start(config, crate::PlatformPorts::default())
            .await
            .expect("app");
        let handle = app.handle();
        let project_dir = temp.path().join("project");
        std::fs::create_dir_all(&project_dir).expect("project dir");
        handle
            .create_semantic_project(
                crate::NewSemanticProject::new(project_dir.clone(), "TrashCleanup")
                    .with_creative_defaults(project_model::CreativeDefaults::default()),
            )
            .await
            .expect("create project");
        let media_dir = project_dir.join("media/imports");
        std::fs::create_dir_all(&media_dir).expect("media dir");
        std::fs::write(media_dir.join("a.png"), b"img-a").expect("write a");
        std::fs::create_dir_all(project_dir.join(".openflow/trash")).expect("trash dir");
        std::fs::write(project_dir.join(".openflow/trash/entries"), b"blocker")
            .expect("block entries dir");
        let revision = FileRevision::from_bytes(b"img-a");
        let request = MediaTrashRequest::new().with_candidate(MediaTrashCandidate::new(
            WorkspacePath::parse("media/imports/a.png").expect("path"),
            revision,
            TrashReason::Manual,
        ));
        let result = handle.trash_media(request, CancellationToken::new()).await;
        assert!(result.is_err());
        assert!(project_dir.join("media/imports/a.png").exists());
        app.shutdown().await.expect("shutdown");
    }
}
