use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::io;
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use gix::bstr::BString;
use gix::bstr::ByteSlice;
use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::files::WriteMode;
use crate::files::WriteOptions;
use crate::files::blocking;
use crate::journal::journal_queue;
use crate::path::WorkspacePath;
use crate::platform::DirectoryHandle;

pub const PROJECT_GITIGNORE: &str = "/media/
/.openflow/
*.[pP][nN][gG]
*.[jJ][pP][gG]
*.[jJ][pP][eE][gG]
*.[gG][iI][fF]
*.[wW][eE][bB][pP]
*.[bB][mM][pP]
*.[tT][iI][fF]
*.[tT][iI][fF][fF]
*.[aA][vV][iI][fF]
*.[hH][eE][iI][cC]
*.[hH][eE][iI][fF]
*.[iI][cC][oO]
*.[sS][vV][gG]
*.[eE][xX][rR]
*.[mM][pP]4
*.[mM]4[vV]
*.[mM][oO][vV]
*.[wW][eE][bB][mM]
*.[mM][kK][vV]
*.[aA][vV][iI]
*.[mM][pP][eE][gG]
*.[mM][pP][gG]
*.[wW][mM][vV]
*.[fF][lL][vV]
*.[mM]2[tT][sS]
*.[mM][tT][sS]
*.3[gG][pP]
*.[wW][aA][vV]
*.[mM][pP]3
*.[mM]4[aA]
*.[aA][aA][cC]
*.[fF][lL][aA][cC]
*.[oO][gG][gG]
*.[oO][gG][aA]
*.[oO][pP][uU][sS]
*.[aA][iI][fF]
*.[aA][iI][fF][fF]
*.[wW][mM][aA]
*.[aA][mM][rR]
*.[cC][aA][fF]
*.[pP][cC][mM]
";

const INITIAL_MESSAGE: &str = "Initialize project";
const APPLICATION_AUTHOR_NAME: &str = "Openflow";
const APPLICATION_AUTHOR_EMAIL: &str = "openflow@localhost";
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const CHECKPOINT_MARKER_VERSION: u64 = 1;
const HISTORY_DEFAULT_LIMIT: usize = 50;
const HISTORY_MAX_LIMIT: usize = 200;
const MANAGED_DIRECTORIES: [&str; 8] = [
    "entities", "nodes", "docs", "results", "canvases", "scenes", ".agent", ".agents",
];
const MANAGED_FILES: [&str; 2] = [".gitignore", "openflow.toml"];
const TEXT_EXTENSIONS: [&str; 13] = [
    "xml", "md", "json", "toml", "yaml", "yml", "txt", "sh", "py", "js", "ts", "css", "html",
];

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct CommitId(String);

impl CommitId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn short(&self) -> &str {
        let length = self.0.len().min(7);
        match self.0.get(..length) {
            Some(short) => short,
            None => &self.0,
        }
    }

    pub fn parse(text: &str) -> Result<Self, WorkspaceError> {
        let length = text.len();
        if (length != 40 && length != 64) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(WorkspaceError::InvalidName);
        }
        Ok(Self(text.to_ascii_lowercase()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct BlobId(String);

impl BlobId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositoryAuthor {
    name: String,
    email: String,
}

impl RepositoryAuthor {
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            email: email.into(),
        }
    }

    pub fn application() -> Self {
        Self::new(APPLICATION_AUTHOR_NAME, APPLICATION_AUTHOR_EMAIL)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn email(&self) -> &str {
        &self.email
    }
}

impl Default for RepositoryAuthor {
    fn default() -> Self {
        Self::application()
    }
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct RepositoryInit {
    entries: Vec<WorkspacePath>,
    author: Option<RepositoryAuthor>,
}

impl RepositoryInit {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_entry(mut self, path: WorkspacePath) -> Self {
        self.entries.push(path);
        self
    }

    pub fn with_entries(mut self, paths: impl IntoIterator<Item = WorkspacePath>) -> Self {
        self.entries.extend(paths);
        self
    }

    pub fn with_author(mut self, author: RepositoryAuthor) -> Self {
        self.author = Some(author);
        self
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct CheckpointRequest {
    message: String,
    entries: Vec<WorkspacePath>,
    expected_head: Option<CommitId>,
    author: Option<RepositoryAuthor>,
}

impl CheckpointRequest {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            entries: Vec::new(),
            expected_head: None,
            author: None,
        }
    }

    pub fn with_entry(mut self, path: WorkspacePath) -> Self {
        self.entries.push(path);
        self
    }

    pub fn with_entries(mut self, paths: impl IntoIterator<Item = WorkspacePath>) -> Self {
        self.entries.extend(paths);
        self
    }

    pub fn with_expected_head(mut self, head: Option<CommitId>) -> Self {
        self.expected_head = head;
        self
    }

    pub fn with_author(mut self, author: RepositoryAuthor) -> Self {
        self.author = Some(author);
        self
    }
}

impl Default for CheckpointRequest {
    fn default() -> Self {
        Self::new(String::new())
    }
}

#[derive(Clone, Debug)]
pub struct CheckpointSummary {
    commit: CommitId,
    message: String,
    file_count: usize,
}

impl CheckpointSummary {
    pub fn commit(&self) -> &CommitId {
        &self.commit
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn file_count(&self) -> usize {
        self.file_count
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RepositoryHistoryRequest {
    limit: usize,
    after: Option<CommitId>,
    head: Option<CommitId>,
}

impl RepositoryHistoryRequest {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, HISTORY_MAX_LIMIT),
            after: None,
            head: None,
        }
    }

    pub fn with_after(mut self, after: CommitId) -> Self {
        self.after = Some(after);
        self
    }

    pub fn with_head(mut self, head: CommitId) -> Self {
        self.head = Some(head);
        self
    }
}

impl Default for RepositoryHistoryRequest {
    fn default() -> Self {
        Self::new(HISTORY_DEFAULT_LIMIT)
    }
}

#[derive(Clone, Debug)]
pub struct RepositoryCommit {
    id: CommitId,
    message: String,
    author: RepositoryAuthor,
    time: SystemTime,
}

impl RepositoryCommit {
    pub fn id(&self) -> &CommitId {
        &self.id
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn title(&self) -> &str {
        self.message.lines().next().unwrap_or_default()
    }

    pub fn author(&self) -> &RepositoryAuthor {
        &self.author
    }

    pub fn time(&self) -> SystemTime {
        self.time
    }
}

#[derive(Clone, Debug)]
pub struct RepositoryHistoryPage {
    commits: Vec<RepositoryCommit>,
    next: Option<CommitId>,
}

impl RepositoryHistoryPage {
    pub fn commits(&self) -> &[RepositoryCommit] {
        &self.commits
    }

    pub fn next(&self) -> Option<&CommitId> {
        self.next.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.commits.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct RepositoryTreeEntry {
    path: WorkspacePath,
    blob: BlobId,
    size: u64,
}

impl RepositoryTreeEntry {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn blob(&self) -> &BlobId {
        &self.blob
    }

    pub fn size(&self) -> u64 {
        self.size
    }
}

#[derive(Clone, Debug)]
pub struct RepositoryBlob {
    path: WorkspacePath,
    blob: BlobId,
    bytes: Vec<u8>,
}

impl RepositoryBlob {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn blob(&self) -> &BlobId {
        &self.blob
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

struct PreparedFile {
    bytes: Vec<u8>,
    executable: bool,
    stat: gix::index::entry::Stat,
}

#[derive(Clone, Copy)]
struct TreeEntryInfo {
    object: gix::ObjectId,
    mode: gix::objs::tree::EntryKind,
    stat: Option<gix::index::entry::Stat>,
}

struct CheckpointChanges {
    files: BTreeMap<String, PreparedFile>,
    removed: Vec<String>,
}

impl Workspace {
    pub async fn init_repository(
        &self,
        request: RepositoryInit,
        cancel: &CancellationToken,
    ) -> Result<CheckpointSummary, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let root = self.root().path().to_path_buf();
        let git_directory = root.join(".git");
        let author = request.author.unwrap_or_default();
        let queue = journal_queue(self.root().identity());
        let _queue = tokio::select! {
            queue = queue.lock() => queue,
            _ = cancel.cancelled() => return Err(WorkspaceError::Cancelled),
        };
        match std::fs::symlink_metadata(&git_directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(WorkspaceError::Symlink);
            }
            Ok(_) => return Err(WorkspaceError::AlreadyExists),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(WorkspaceError::io(
                    "inspect repository",
                    Some(&git_directory),
                    error,
                ));
            }
        }
        self.ensure_gitignore(cancel).await?;
        let changes = self
            .collect_checkpoint_changes(&request.entries, cancel)
            .await?;
        if !changes.removed.is_empty() {
            return Err(WorkspaceError::NotFound);
        }
        let workspace = self.clone();
        let cancelled = cancel.clone();
        blocking("initialize project repository", move || {
            workspace.initialize_repository_blocking(changes.files, author, &cancelled)
        })
        .await
    }

    pub async fn checkpoint_tree(
        &self,
        request: CheckpointRequest,
        cancel: &CancellationToken,
    ) -> Result<Option<CheckpointSummary>, WorkspaceError> {
        let message = normalize_message(&request.message)?;
        let author = request.author.unwrap_or_else(RepositoryAuthor::application);
        let queue = journal_queue(self.root().identity());
        let _queue = tokio::select! {
            queue = queue.lock() => queue,
            _ = cancel.cancelled() => return Err(WorkspaceError::Cancelled),
        };
        self.ensure_no_pending_recovery(cancel).await?;
        let changes = self
            .collect_checkpoint_changes(&request.entries, cancel)
            .await?;
        let workspace = self.clone();
        let cancelled = cancel.clone();
        let expected = request.expected_head;
        blocking("checkpoint project tree", move || {
            workspace.checkpoint_tree_blocking(changes, message, expected, author, &cancelled)
        })
        .await
    }

    pub async fn repository_head(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Option<CommitId>, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        blocking("read repository head", move || {
            let repository = workspace.open_repository()?;
            head_id(&repository)
        })
        .await
    }

    pub async fn repository_history(
        &self,
        request: RepositoryHistoryRequest,
        cancel: &CancellationToken,
    ) -> Result<RepositoryHistoryPage, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let cancelled = cancel.clone();
        blocking("read repository history", move || {
            let repository = workspace.open_repository()?;
            repository_history(&repository, &request, &cancelled)
        })
        .await
    }

    pub async fn repository_tree(
        &self,
        commit: &CommitId,
        cancel: &CancellationToken,
    ) -> Result<Vec<RepositoryTreeEntry>, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let commit = commit.clone();
        let cancelled = cancel.clone();
        blocking("read repository tree", move || {
            let repository = workspace.open_repository()?;
            let object = commit_object(&repository, &commit)?;
            let tree = object.tree_id().map_err(repository_error)?;
            let mut entries = Vec::new();
            collect_repository_entries(&repository, tree.detach(), "", &mut entries, &cancelled)?;
            entries.sort_by(|left, right| left.path.as_str().cmp(right.path.as_str()));
            Ok(entries)
        })
        .await
    }

    pub async fn repository_blob(
        &self,
        commit: &CommitId,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<Option<RepositoryBlob>, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let commit = commit.clone();
        let path = path.clone();
        blocking("read repository blob", move || {
            let repository = workspace.open_repository()?;
            let object = commit_object(&repository, &commit)?;
            let tree = object.tree_id().map_err(repository_error)?;
            let tree = repository
                .find_tree(tree.detach())
                .map_err(repository_error)?;
            let Some(entry) = tree
                .lookup_entry_by_path(Path::new(path.as_str()))
                .map_err(repository_error)?
            else {
                return Ok(None);
            };
            if entry.mode().kind() != gix::objs::tree::EntryKind::Blob
                && entry.mode().kind() != gix::objs::tree::EntryKind::BlobExecutable
            {
                return Ok(None);
            }
            let header = repository
                .find_header(entry.oid().to_owned())
                .map_err(repository_error)?;
            if header.size() > u64::try_from(MAX_TEXT_BYTES).unwrap_or(u64::MAX) {
                return Err(WorkspaceError::FileTooLarge);
            }
            let mut blob = repository
                .find_blob(entry.oid().to_owned())
                .map_err(repository_error)?;
            Ok(Some(RepositoryBlob {
                path,
                blob: BlobId(entry.oid().to_string()),
                bytes: std::mem::take(&mut blob.data),
            }))
        })
        .await
    }

    fn open_repository(&self) -> Result<gix::Repository, WorkspaceError> {
        let root = self.root().path();
        let git_directory = root.join(".git");
        match std::fs::symlink_metadata(&git_directory) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
            Ok(_) => return Err(WorkspaceError::UnsupportedEntry),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(WorkspaceError::NotFound);
            }
            Err(error) => {
                return Err(WorkspaceError::io(
                    "inspect repository",
                    Some(&git_directory),
                    error,
                ));
            }
        }
        let repository = gix::open_opts(root, gix::open::Options::isolated())
            .map_err(|error| repository_io("open repository", error))?;
        if repository.is_bare() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        Ok(repository)
    }

    async fn ensure_gitignore(&self, cancel: &CancellationToken) -> Result<(), WorkspaceError> {
        let path = WorkspacePath::parse(".gitignore")?;
        let bytes = PROJECT_GITIGNORE.as_bytes();
        let limit = u64::try_from(MAX_TEXT_BYTES).unwrap_or(u64::MAX);
        match self.read_limited(&path, limit, cancel).await {
            Ok(content) => {
                let (existing, _) = content.into_parts();
                if existing == bytes {
                    Ok(())
                } else {
                    Err(WorkspaceError::Conflict)
                }
            }
            Err(WorkspaceError::NotFound) => {
                self.write_with_options(
                    &path,
                    bytes,
                    WriteMode::CreateNew,
                    WriteOptions::default().with_cancel(cancel.clone()),
                )
                .await?;
                Ok(())
            }
            Err(WorkspaceError::FileTooLarge) => Err(WorkspaceError::Conflict),
            Err(error) => Err(error),
        }
    }

    async fn ensure_no_pending_recovery(
        &self,
        cancel: &CancellationToken,
    ) -> Result<(), WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let cancel = cancel.clone();
        blocking("check pending journal recovery", move || {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            match workspace.ensure_no_committed_record() {
                Ok(()) => Ok(()),
                Err(WorkspaceError::RecoveryRequired) => Err(WorkspaceError::Conflict),
                Err(error) => Err(error),
            }
        })
        .await
    }

    async fn collect_checkpoint_changes(
        &self,
        entries: &[WorkspacePath],
        cancel: &CancellationToken,
    ) -> Result<CheckpointChanges, WorkspaceError> {
        let root = self.root().path().to_path_buf();
        let requested = entries.to_vec();
        let inspected_cancel = cancel.clone();
        let inspected = blocking("inspect checkpoint files", move || {
            let mut unique = HashSet::new();
            let mut candidates = Vec::new();
            for path in requested {
                if inspected_cancel.is_cancelled() {
                    return Err(WorkspaceError::Cancelled);
                }
                let text = path.as_str();
                if !unique.insert(text.to_owned())
                    || !is_managed_path(text)
                    || is_inside_nested_repository(&root, text)
                {
                    continue;
                }
                let stat = file_stat(&root, text);
                let executable = std::fs::symlink_metadata(root.join(text))
                    .is_ok_and(|metadata| is_executable(&metadata));
                candidates.push((path, stat, executable));
            }
            Ok(candidates)
        })
        .await?;
        let mut files = BTreeMap::new();
        let mut removed = Vec::new();
        let read_limit = u64::try_from(MAX_TEXT_BYTES).unwrap_or(u64::MAX);
        for (path, stat, executable) in inspected {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let text = path.as_str();
            let content = match self.read_limited(&path, read_limit, cancel).await {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => {
                    removed.push(text.to_owned());
                    continue;
                }
                Err(WorkspaceError::FileTooLarge) => continue,
                Err(error) => return Err(error),
            };
            let (bytes, _) = content.into_parts();
            if !is_trackable_text(&bytes) {
                continue;
            }
            files.insert(
                text.to_owned(),
                PreparedFile {
                    bytes,
                    executable,
                    stat,
                },
            );
        }
        files.insert(
            ".gitignore".to_owned(),
            PreparedFile {
                bytes: PROJECT_GITIGNORE.as_bytes().to_vec(),
                executable: false,
                stat: gix::index::entry::Stat::default(),
            },
        );
        removed.retain(|path| !files.contains_key(path));
        Ok(CheckpointChanges { files, removed })
    }

    fn initialize_repository_blocking(
        &self,
        files: BTreeMap<String, PreparedFile>,
        author: RepositoryAuthor,
        cancel: &CancellationToken,
    ) -> Result<CheckpointSummary, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        validate_author(&author)?;
        let root = self.root().path();
        let root_handle = self.root().handle();
        let staging_name = format!(".openflow-{}.stage", uuid::Uuid::new_v4());
        root_handle.create_dir(&staging_name)?;
        let result = (|| {
            let staging_handle = root_handle.open_dir(&staging_name)?;
            let staging_path = root.join(&staging_name);
            gix::ThreadSafeRepository::init_opts(
                &staging_path,
                gix::create::Kind::WithWorktree,
                gix::create::Options::default(),
                gix::open::Options::isolated(),
            )
            .map_err(|error| repository_io("initialize repository", error))?;
            let repository = gix::open_opts(&staging_path, gix::open::Options::isolated())
                .map_err(|error| repository_io("open repository", error))?;
            ensure_no_git_locks(&repository)?;
            let flat = write_blobs(&repository, &files)?;
            let (tree, file_count) = write_tree(&repository, BTreeMap::new(), &flat, &[])?;
            let message = INITIAL_MESSAGE.to_owned();
            let commit = commit_tree(&repository, tree, None, &message, &author)?;
            update_index(&repository, root, &flat, &[])?;
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            if let Err(error) = staging_handle.rename(".git", root_handle, ".git", false) {
                if matches!(error, WorkspaceError::AlreadyExists)
                    && matches!(root_handle.inspect(".git"), Err(WorkspaceError::Symlink))
                {
                    return Err(WorkspaceError::Symlink);
                }
                return Err(error);
            }
            if root_handle.sync().is_err() {
                logging::warn!(
                    state = "degraded",
                    "error.code" = "workspace.io",
                    "workspace.repository_initialization_sync_failed"
                );
            }
            Ok(CheckpointSummary {
                commit,
                message,
                file_count,
            })
        })();
        discard_staging(root_handle, &staging_name);
        result
    }

    fn checkpoint_tree_blocking(
        &self,
        changes: CheckpointChanges,
        message: String,
        expected_head: Option<CommitId>,
        author: RepositoryAuthor,
        cancel: &CancellationToken,
    ) -> Result<Option<CheckpointSummary>, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let repository = self.open_repository()?;
        ensure_no_git_locks(&repository)?;
        if repository.git_dir().join("MERGE_HEAD").exists() {
            return Err(WorkspaceError::Conflict);
        }
        let current_head = head_id(&repository)?;
        if current_head.is_some()
            && repository
                .head_ref()
                .map_err(|error| repository_io("read repository head", error))?
                .is_none()
        {
            return Err(WorkspaceError::Conflict);
        }
        if expected_head.as_ref() != current_head.as_ref() {
            return Err(WorkspaceError::Conflict);
        }
        let previous_tree = match &current_head {
            Some(head) => {
                let head = commit_object(&repository, head)?;
                Some(head.tree_id().map_err(repository_error)?.detach())
            }
            None => None,
        };
        let previous_entries = match previous_tree {
            Some(tree) => head_entries(&repository, tree)?,
            None => BTreeMap::new(),
        };
        validate_author(&author)?;
        ensure_index_is_clean(
            &repository,
            self.root().path(),
            &previous_entries,
            previous_tree.as_ref(),
        )?;
        let flat = write_blobs(&repository, &changes.files)?;
        let (tree, file_count) = write_tree(
            &repository,
            previous_entries.clone(),
            &flat,
            &changes.removed,
        )?;
        if previous_tree == Some(tree) {
            return Ok(None);
        }
        let mut marker = CheckpointMarker {
            head_before: current_head.as_ref().map(|head| head.0.clone()),
            head_after: None,
            tree: tree.to_string(),
            index_before: index_digest(&repository)?,
        };
        mark_checkpoint(&repository, &marker)?;
        let commit = match commit_tree(&repository, tree, current_head.as_ref(), &message, &author)
        {
            Ok(commit) => commit,
            Err(error) => {
                if let Err(clear) = clear_checkpoint(&repository) {
                    logging::warn!(
                        state = "degraded",
                        "error.code" = %clear.code(),
                        "workspace.checkpoint_marker_cleanup_failed"
                    );
                }
                return Err(error);
            }
        };
        marker.head_after = Some(commit.0.clone());
        if let Err(error) = mark_checkpoint(&repository, &marker) {
            logging::warn!(
                state = "degraded",
                "error.code" = %error.code(),
                "workspace.checkpoint_marker_update_failed"
            );
        }
        update_index(&repository, self.root().path(), &flat, &changes.removed)?;
        if let Err(error) = clear_checkpoint(&repository) {
            logging::warn!(
                state = "degraded",
                "error.code" = %error.code(),
                "workspace.checkpoint_marker_cleanup_failed"
            );
        }
        Ok(Some(CheckpointSummary {
            commit,
            message,
            file_count,
        }))
    }
}

fn normalize_message(message: &str) -> Result<String, WorkspaceError> {
    let message = message.trim();
    if message.is_empty()
        || message.len() > 4096
        || message
            .chars()
            .any(|character| character.is_control() && character != '\t')
    {
        return Err(WorkspaceError::InvalidName);
    }
    Ok(message.to_owned())
}

fn is_managed_path(path: &str) -> bool {
    if MANAGED_FILES.contains(&path) {
        return true;
    }
    let mut segments = path.split('/');
    let Some(directory) = segments.next() else {
        return false;
    };
    if !MANAGED_DIRECTORIES.contains(&directory) {
        return false;
    }
    if segments.clone().next().is_none() {
        return false;
    }
    if path.split('/').any(|segment| segment == ".git") {
        return false;
    }
    match path.rsplit_once('.') {
        Some((_, extension)) => TEXT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()),
        None => false,
    }
}

fn is_inside_nested_repository(root: &Path, path: &str) -> bool {
    let mut directory = root.to_path_buf();
    let mut segments = path.split('/').peekable();
    while let Some(segment) = segments.next() {
        if segments.peek().is_none() {
            break;
        }
        directory.push(segment);
        if std::fs::symlink_metadata(directory.join(".git")).is_ok() {
            return true;
        }
    }
    false
}

fn is_trackable_text(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_TEXT_BYTES && std::str::from_utf8(bytes).is_ok()
}

fn is_executable(_metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        _metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn head_id(repository: &gix::Repository) -> Result<Option<CommitId>, WorkspaceError> {
    match repository.head_id() {
        Ok(id) => Ok(Some(CommitId(id.detach().to_string()))),
        Err(error) => {
            if repository.head().is_ok_and(|head| head.is_unborn()) {
                Ok(None)
            } else {
                Err(repository_io("read repository head", error))
            }
        }
    }
}

fn parse_object_id(
    commit: &CommitId,
    operation: &'static str,
) -> Result<gix::ObjectId, WorkspaceError> {
    gix::ObjectId::from_hex(commit.as_str().as_bytes())
        .map_err(|error| repository_io(operation, error))
}

fn commit_object<'repo>(
    repository: &'repo gix::Repository,
    commit: &CommitId,
) -> Result<gix::Commit<'repo>, WorkspaceError> {
    let id = parse_object_id(commit, "read repository commit")?;
    if !repository.has_object(id) {
        return Err(WorkspaceError::NotFound);
    }
    repository.find_commit(id).map_err(repository_error)
}

fn commit_tree(
    repository: &gix::Repository,
    tree: gix::ObjectId,
    previous: Option<&CommitId>,
    message: &str,
    author: &RepositoryAuthor,
) -> Result<CommitId, WorkspaceError> {
    validate_author(author)?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let time = format!("{time} +0000");
    let signature = gix::actor::SignatureRef {
        name: author.name().trim().as_bytes().as_bstr(),
        email: author.email().trim().as_bytes().as_bstr(),
        time: time.as_str(),
    };
    let parents = match previous {
        Some(previous) => vec![parse_object_id(previous, "read previous commit")?],
        None => Vec::new(),
    };
    let message = format!("{}\n", message.trim_end());
    match repository.commit_as(signature, signature, "HEAD", message, tree, parents) {
        Ok(id) => Ok(CommitId(id.detach().to_string())),
        Err(error) => {
            if matches!(ensure_no_git_locks(repository), Err(WorkspaceError::Busy)) {
                return Err(WorkspaceError::Busy);
            }
            match head_id(repository) {
                Ok(current) if current.as_ref() != previous => Err(WorkspaceError::Conflict),
                Ok(_) => Err(repository_io("write commit", error)),
                Err(_) => Err(WorkspaceError::Conflict),
            }
        }
    }
}

fn validate_author(author: &RepositoryAuthor) -> Result<(), WorkspaceError> {
    let name = author.name().trim();
    let email = author.email().trim();
    let invalid = name.is_empty()
        || email.is_empty()
        || name
            .chars()
            .chain(email.chars())
            .any(|character| matches!(character, '<' | '>') || character.is_control());
    if invalid {
        return Err(WorkspaceError::InvalidName);
    }
    Ok(())
}

fn write_blobs(
    repository: &gix::Repository,
    files: &BTreeMap<String, PreparedFile>,
) -> Result<BTreeMap<String, TreeEntryInfo>, WorkspaceError> {
    let mut flat = BTreeMap::new();
    for (path, file) in files {
        let object = repository
            .write_blob(&file.bytes)
            .map_err(repository_error)?
            .detach();
        let mode = if file.executable {
            gix::objs::tree::EntryKind::BlobExecutable
        } else {
            gix::objs::tree::EntryKind::Blob
        };
        flat.insert(
            path.clone(),
            TreeEntryInfo {
                object,
                mode,
                stat: Some(file.stat),
            },
        );
    }
    Ok(flat)
}

fn write_tree(
    repository: &gix::Repository,
    previous: BTreeMap<Vec<u8>, TreeEntryInfo>,
    flat: &BTreeMap<String, TreeEntryInfo>,
    removed: &[String],
) -> Result<(gix::ObjectId, usize), WorkspaceError> {
    let mut entries = previous;
    for path in removed {
        entries.remove(path.as_bytes());
    }
    for (path, entry) in flat {
        entries.insert(path.as_bytes().to_vec(), *entry);
    }
    let mut nodes = BTreeMap::new();
    for (path, entry) in &entries {
        insert_tree_node(&mut nodes, path, entry.object, entry.mode)?;
    }
    let tree = write_tree_node(repository, &nodes)?;
    Ok((tree, entries.len()))
}

enum TreeNode {
    Blob {
        object: gix::ObjectId,
        mode: gix::objs::tree::EntryKind,
    },
    Directory(BTreeMap<Vec<u8>, TreeNode>),
}

fn insert_tree_node(
    nodes: &mut BTreeMap<Vec<u8>, TreeNode>,
    path: &[u8],
    object: gix::ObjectId,
    mode: gix::objs::tree::EntryKind,
) -> Result<(), WorkspaceError> {
    let mut segments = path.split(|byte| *byte == b'/').peekable();
    let mut current = nodes;
    while let Some(segment) = segments.next() {
        if segment.is_empty() {
            return Err(WorkspaceError::InvalidPath);
        }
        if segments.peek().is_none() {
            if matches!(current.get(segment), Some(TreeNode::Directory(_))) {
                return Err(WorkspaceError::InvalidPath);
            }
            current.insert(segment.to_vec(), TreeNode::Blob { object, mode });
            return Ok(());
        }
        let entry = current
            .entry(segment.to_vec())
            .or_insert_with(|| TreeNode::Directory(BTreeMap::new()));
        match entry {
            TreeNode::Directory(children) => current = children,
            TreeNode::Blob { .. } => return Err(WorkspaceError::InvalidPath),
        }
    }
    Err(WorkspaceError::InvalidPath)
}

fn write_tree_node(
    repository: &gix::Repository,
    nodes: &BTreeMap<Vec<u8>, TreeNode>,
) -> Result<gix::ObjectId, WorkspaceError> {
    let mut entries = Vec::with_capacity(nodes.len());
    for (name, node) in nodes {
        let (mode, object) = match node {
            TreeNode::Blob { object, mode } => ((*mode).into(), *object),
            TreeNode::Directory(children) => (
                gix::objs::tree::EntryKind::Tree.into(),
                write_tree_node(repository, children)?,
            ),
        };
        entries.push(gix::objs::tree::Entry {
            mode,
            filename: BString::from(name.as_slice()),
            oid: object,
        });
    }
    entries.sort();
    let tree = gix::objs::Tree { entries };
    repository
        .write_object(&tree)
        .map(|id| id.detach())
        .map_err(repository_error)
}

fn head_entries(
    repository: &gix::Repository,
    tree: gix::ObjectId,
) -> Result<BTreeMap<Vec<u8>, TreeEntryInfo>, WorkspaceError> {
    let mut entries = BTreeMap::new();
    collect_tree_entries(repository, tree, &[], &mut entries)?;
    Ok(entries)
}

fn collect_tree_entries(
    repository: &gix::Repository,
    tree: gix::ObjectId,
    prefix: &[u8],
    entries: &mut BTreeMap<Vec<u8>, TreeEntryInfo>,
) -> Result<(), WorkspaceError> {
    let tree = repository.find_tree(tree).map_err(repository_error)?;
    for entry in tree.iter() {
        let entry = entry.map_err(repository_error)?;
        let name = entry.filename();
        let mut path = Vec::with_capacity(prefix.len() + 1 + name.len());
        path.extend_from_slice(prefix);
        if !prefix.is_empty() {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        match entry.kind() {
            gix::objs::tree::EntryKind::Tree => {
                collect_tree_entries(repository, entry.oid().to_owned(), &path, entries)?;
            }
            gix::objs::tree::EntryKind::Blob
            | gix::objs::tree::EntryKind::BlobExecutable
            | gix::objs::tree::EntryKind::Link
            | gix::objs::tree::EntryKind::Commit => {
                entries.insert(
                    path,
                    TreeEntryInfo {
                        object: entry.oid().to_owned(),
                        mode: entry.kind(),
                        stat: None,
                    },
                );
            }
        }
    }
    Ok(())
}

fn collect_repository_entries(
    repository: &gix::Repository,
    tree: gix::ObjectId,
    prefix: &str,
    entries: &mut Vec<RepositoryTreeEntry>,
    cancel: &CancellationToken,
) -> Result<(), WorkspaceError> {
    if cancel.is_cancelled() {
        return Err(WorkspaceError::Cancelled);
    }
    let tree = repository.find_tree(tree).map_err(repository_error)?;
    for entry in tree.iter() {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let entry = entry.map_err(repository_error)?;
        let Ok(name) = entry.filename().to_str() else {
            continue;
        };
        let path = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        match entry.kind() {
            gix::objs::tree::EntryKind::Tree => {
                collect_repository_entries(
                    repository,
                    entry.oid().to_owned(),
                    &path,
                    entries,
                    cancel,
                )?;
            }
            gix::objs::tree::EntryKind::Blob | gix::objs::tree::EntryKind::BlobExecutable => {
                if !is_managed_path(&path) {
                    continue;
                }
                let header = repository
                    .find_header(entry.oid().to_owned())
                    .map_err(repository_error)?;
                let Ok(path) = WorkspacePath::parse(&path) else {
                    continue;
                };
                entries.push(RepositoryTreeEntry {
                    path,
                    blob: BlobId(entry.oid().to_string()),
                    size: header.size(),
                });
            }
            gix::objs::tree::EntryKind::Link | gix::objs::tree::EntryKind::Commit => {}
        }
    }
    Ok(())
}

fn history_head(
    repository: &gix::Repository,
    request: &RepositoryHistoryRequest,
) -> Result<Option<gix::ObjectId>, WorkspaceError> {
    match &request.head {
        Some(head) => {
            let id = gix::ObjectId::from_hex(head.as_str().as_bytes())
                .map_err(|_| WorkspaceError::StaleCursor)?;
            if !repository.has_object(id) {
                return Err(WorkspaceError::StaleCursor);
            }
            repository.find_commit(id).map_err(repository_error)?;
            Ok(Some(id))
        }
        None => match head_id(repository)? {
            Some(head) => Ok(Some(parse_object_id(&head, "read repository head")?)),
            None => Ok(None),
        },
    }
}

fn repository_history(
    repository: &gix::Repository,
    request: &RepositoryHistoryRequest,
    cancel: &CancellationToken,
) -> Result<RepositoryHistoryPage, WorkspaceError> {
    let Some(head) = history_head(repository, request)? else {
        if request.after.is_some() {
            return Err(WorkspaceError::StaleCursor);
        }
        return Ok(RepositoryHistoryPage {
            commits: Vec::new(),
            next: None,
        });
    };
    let mut stack = vec![head];
    let mut seen = HashSet::new();
    let mut collected = Vec::new();
    while let Some(id) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        if !seen.insert(id) {
            continue;
        }
        let commit = repository.find_commit(id).map_err(repository_error)?;
        let parents = commit
            .parent_ids()
            .map(|parent| parent.detach())
            .collect::<Vec<_>>();
        let seconds = commit_seconds(&commit);
        collected.push((seconds, commit));
        stack.extend(parents.into_iter().rev());
    }
    collected.sort_by_key(|(seconds, _)| Reverse(*seconds));
    let start = match &request.after {
        Some(after) => {
            let after = gix::ObjectId::from_hex(after.as_str().as_bytes())
                .map_err(|_| WorkspaceError::StaleCursor)?;
            match collected.iter().position(|(_, commit)| commit.id == after) {
                Some(position) => position + 1,
                None => return Err(WorkspaceError::StaleCursor),
            }
        }
        None => 0,
    };
    let end = start.saturating_add(request.limit).min(collected.len());
    let commits = collected
        .get(start..end)
        .unwrap_or_default()
        .iter()
        .map(|(seconds, commit)| repository_commit(commit, *seconds))
        .collect::<Result<Vec<_>, _>>()?;
    let next = if end < collected.len() {
        collected
            .get(end - 1)
            .map(|(_, commit)| CommitId(commit.id.to_string()))
    } else {
        None
    };
    Ok(RepositoryHistoryPage { commits, next })
}

fn repository_commit(
    commit: &gix::Commit<'_>,
    seconds: i64,
) -> Result<RepositoryCommit, WorkspaceError> {
    let author = commit.author().map_err(repository_error)?;
    let message = commit
        .message_raw()
        .map_err(repository_error)?
        .to_str_lossy()
        .trim_end()
        .to_owned();
    Ok(RepositoryCommit {
        id: CommitId(commit.id.to_string()),
        message,
        author: RepositoryAuthor::new(
            author.name.to_str_lossy().into_owned(),
            author.email.to_str_lossy().into_owned(),
        ),
        time: system_time(seconds),
    })
}

fn commit_seconds(commit: &gix::Commit<'_>) -> i64 {
    commit
        .committer()
        .ok()
        .map(|signature| signature.time().unwrap_or_default().seconds)
        .unwrap_or_default()
}

fn system_time(seconds: i64) -> SystemTime {
    let magnitude = Duration::from_secs(seconds.unsigned_abs());
    if seconds >= 0 {
        UNIX_EPOCH.checked_add(magnitude).unwrap_or(UNIX_EPOCH)
    } else {
        UNIX_EPOCH.checked_sub(magnitude).unwrap_or(UNIX_EPOCH)
    }
}

fn ensure_no_git_locks(repository: &gix::Repository) -> Result<(), WorkspaceError> {
    let git_directory = repository.git_dir();
    let mut names = vec![
        "index.lock".to_owned(),
        "HEAD.lock".to_owned(),
        "packed-refs.lock".to_owned(),
    ];
    if let Ok(Some(head)) = repository.head_name() {
        names.push(format!("{}.lock", head.as_bstr()));
    }
    for name in names {
        if std::fs::symlink_metadata(git_directory.join(name)).is_ok() {
            return Err(WorkspaceError::Busy);
        }
    }
    Ok(())
}

fn checkpoint_marker(repository: &gix::Repository) -> std::path::PathBuf {
    repository.git_dir().join("openflow-checkpoint")
}

struct CheckpointMarker {
    head_before: Option<String>,
    head_after: Option<String>,
    tree: String,
    index_before: Option<String>,
}

enum CheckpointMarkerState {
    Missing,
    Valid(CheckpointMarker),
    Invalid,
}

impl CheckpointMarker {
    fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "version": CHECKPOINT_MARKER_VERSION,
            "head_before": self.head_before,
            "head_after": self.head_after,
            "tree": self.tree,
            "index_before": self.index_before,
        })
    }

    fn from_value(value: &serde_json::Value) -> Option<Self> {
        let object = value.as_object()?;
        if object.get("version").and_then(serde_json::Value::as_u64)
            != Some(CHECKPOINT_MARKER_VERSION)
        {
            return None;
        }
        let optional_text = |key: &str| match object.get(key) {
            Some(serde_json::Value::Null) => Some(None),
            Some(serde_json::Value::String(text)) => Some(Some(text.clone())),
            Some(_) => None,
            None => Some(None),
        };
        Some(Self {
            head_before: optional_text("head_before")?,
            head_after: optional_text("head_after")?,
            tree: object.get("tree")?.as_str()?.to_owned(),
            index_before: optional_text("index_before")?,
        })
    }
}

fn read_checkpoint_marker(
    repository: &gix::Repository,
) -> Result<CheckpointMarkerState, WorkspaceError> {
    let path = checkpoint_marker(repository);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(CheckpointMarkerState::Missing);
        }
        Err(error) => {
            return Err(WorkspaceError::io(
                "read checkpoint marker",
                Some(path.as_path()),
                error,
            ));
        }
    };
    Ok(match serde_json::from_slice(&bytes) {
        Ok(value) => match CheckpointMarker::from_value(&value) {
            Some(marker) => CheckpointMarkerState::Valid(marker),
            None => CheckpointMarkerState::Invalid,
        },
        Err(_) => CheckpointMarkerState::Invalid,
    })
}

fn mark_checkpoint(
    repository: &gix::Repository,
    marker: &CheckpointMarker,
) -> Result<(), WorkspaceError> {
    let git_dir = repository.git_dir();
    let path = checkpoint_marker(repository);
    let bytes = serde_json::to_vec(&marker.to_value()).map_err(|_| {
        WorkspaceError::io(
            "serialize checkpoint marker",
            Some(path.as_path()),
            io::Error::other("checkpoint marker serialization failed"),
        )
    })?;
    let temp_name = format!("openflow-checkpoint.{}.tmp", uuid::Uuid::new_v4());
    let temp_path = git_dir.join(temp_name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|error| {
            WorkspaceError::io("create checkpoint marker", Some(temp_path.as_path()), error)
        })?;
    if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        if let Err(cleanup) = std::fs::remove_file(&temp_path) {
            let cleanup_error = WorkspaceError::io(
                "remove checkpoint marker temp",
                Some(temp_path.as_path()),
                cleanup,
            );
            logging::warn!(
                state = "degraded",
                "error.code" = %cleanup_error.code(),
                "workspace.checkpoint_marker_temp_cleanup_failed"
            );
        }
        return Err(WorkspaceError::io(
            "write checkpoint marker",
            Some(temp_path.as_path()),
            error,
        ));
    }
    drop(file);
    if let Err(error) = std::fs::rename(&temp_path, &path) {
        if let Err(cleanup) = std::fs::remove_file(&temp_path) {
            let cleanup_error = WorkspaceError::io(
                "remove checkpoint marker temp",
                Some(temp_path.as_path()),
                cleanup,
            );
            logging::warn!(
                state = "degraded",
                "error.code" = %cleanup_error.code(),
                "workspace.checkpoint_marker_temp_cleanup_failed"
            );
        }
        return Err(WorkspaceError::io(
            "rename checkpoint marker",
            Some(path.as_path()),
            error,
        ));
    }
    let parent_directory = std::fs::File::open(git_dir).map_err(|error| {
        WorkspaceError::io("open checkpoint marker directory", Some(git_dir), error)
    })?;
    parent_directory.sync_all().map_err(|error| {
        WorkspaceError::io("sync checkpoint marker directory", Some(git_dir), error)
    })
}

fn index_digest(repository: &gix::Repository) -> Result<Option<String>, WorkspaceError> {
    let path = repository.index_path();
    match std::fs::symlink_metadata(path.as_path()) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(WorkspaceError::UnsupportedEntry),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(WorkspaceError::io(
                "read repository index",
                Some(path.as_path()),
                error,
            ));
        }
    }
    let index = repository.open_index().map_err(repository_error)?;
    let state: &gix::index::State = &index;
    let mut hasher = blake3::Hasher::new();
    for entry in state.entries() {
        let entry_path: &[u8] = entry.path(state).as_ref();
        hasher.update(entry_path);
        hasher.update(&[0]);
        hasher.update(&entry.mode.bits().to_le_bytes());
        hasher.update(entry.id.as_slice());
        hasher.update(&entry.stage_raw().to_le_bytes());
    }
    Ok(Some(hasher.finalize().to_hex().to_string()))
}

fn clear_checkpoint(repository: &gix::Repository) -> Result<(), WorkspaceError> {
    let path = checkpoint_marker(repository);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(WorkspaceError::io(
            "remove checkpoint marker",
            Some(path.as_path()),
            error,
        )),
    }
}

fn ensure_index_is_clean(
    repository: &gix::Repository,
    root: &Path,
    head: &BTreeMap<Vec<u8>, TreeEntryInfo>,
    head_tree: Option<&gix::ObjectId>,
) -> Result<(), WorkspaceError> {
    let path = repository.index_path();
    let index = match std::fs::symlink_metadata(path.as_path()) {
        Ok(metadata) if metadata.is_file() => repository.open_index().map_err(repository_error)?,
        Ok(_) => return Err(WorkspaceError::UnsupportedEntry),
        Err(error) if error.kind() == io::ErrorKind::NotFound => gix::index::File::from_state(
            gix::index::State::new(repository.object_hash()),
            path.clone(),
        ),
        Err(error) => {
            return Err(WorkspaceError::io(
                "read repository index",
                Some(path.as_path()),
                error,
            ));
        }
    };
    if index
        .entries()
        .iter()
        .any(|entry| entry.stage() != gix::index::entry::Stage::Unconflicted)
    {
        return Err(WorkspaceError::Conflict);
    }
    let state: &gix::index::State = &index;
    let stale = index.entries().len() != head.len()
        || state.entries().iter().any(|entry| {
            let path: &[u8] = entry.path(state).as_ref();
            head.get(path).is_none_or(|known| {
                entry.id != known.object || entry.mode != index_mode(known.mode)
            })
        });
    if stale {
        let CheckpointMarkerState::Valid(marker) = read_checkpoint_marker(repository)? else {
            return Err(WorkspaceError::Conflict);
        };
        if !marker_describes_committed_head(repository, &marker, head_tree)? {
            return Err(WorkspaceError::Conflict);
        }
        restore_index(repository, root, head)?;
    }
    if checkpoint_marker(repository).exists() {
        clear_checkpoint(repository)?;
    }
    Ok(())
}

fn marker_describes_committed_head(
    repository: &gix::Repository,
    marker: &CheckpointMarker,
    head_tree: Option<&gix::ObjectId>,
) -> Result<bool, WorkspaceError> {
    if index_digest(repository)? != marker.index_before {
        return Ok(false);
    }
    let head = head_id(repository)?;
    let head_text = head.as_ref().map(|head| head.0.as_str());
    let committed = match (marker.head_after.as_deref(), head_text) {
        (Some(after), Some(current)) => {
            current == after && marker.head_before.as_deref() != Some(current)
        }
        (None, Some(current)) => marker.head_before.as_deref() != Some(current),
        (Some(_), None) | (None, None) => false,
    };
    if !committed {
        return Ok(false);
    }
    let tree = head_tree.map(|tree| tree.to_string());
    Ok(tree.as_deref() == Some(marker.tree.as_str()))
}

fn update_index(
    repository: &gix::Repository,
    root: &Path,
    flat: &BTreeMap<String, TreeEntryInfo>,
    removed: &[String],
) -> Result<(), WorkspaceError> {
    let path = repository.index_path();
    let mut index = match std::fs::symlink_metadata(path.as_path()) {
        Ok(metadata) if metadata.is_file() => repository
            .open_index()
            .map_err(|error| index_error(repository, error))?,
        Ok(_) => return Err(WorkspaceError::UnsupportedEntry),
        Err(error) if error.kind() == io::ErrorKind::NotFound => gix::index::File::from_state(
            gix::index::State::new(repository.object_hash()),
            path.clone(),
        ),
        Err(error) => {
            return Err(WorkspaceError::io(
                "read repository index",
                Some(path.as_path()),
                error,
            ));
        }
    };
    if !removed.is_empty() {
        let removed = removed
            .iter()
            .map(|path| path.as_bytes().as_bstr())
            .collect::<HashSet<_>>();
        index.remove_entries(|_, path, _| removed.contains(path));
    }
    let mut present = HashSet::new();
    for (entry, path) in index.entries_mut_with_paths() {
        let Ok(path_text) = path.to_str() else {
            continue;
        };
        present.insert(path_text.to_owned());
        let Some(known) = flat.get(path_text) else {
            continue;
        };
        entry.id = known.object;
        entry.mode = index_mode(known.mode);
        entry.stat = known.stat.unwrap_or_else(|| file_stat(root, path_text));
        entry.flags = gix::index::entry::Flags::empty();
    }
    for (path_text, known) in flat {
        if present.contains(path_text) {
            continue;
        }
        index.dangerously_push_entry(
            file_stat(root, path_text),
            known.object,
            gix::index::entry::Flags::empty(),
            index_mode(known.mode),
            path_text.as_bytes().as_bstr(),
        );
    }
    index.sort_entries();
    index
        .write(
            gix::index::write::Options::default(),
            gix::fs::SharedPermissions::Umask,
        )
        .map_err(|error| index_error(repository, error))
}

fn file_stat(root: &Path, path: &str) -> gix::index::entry::Stat {
    gix::index::fs::Metadata::from_path_no_follow(&root.join(path))
        .ok()
        .and_then(|metadata| gix::index::entry::Stat::from_fs(&metadata).ok())
        .unwrap_or_default()
}

fn index_mode(mode: gix::objs::tree::EntryKind) -> gix::index::entry::Mode {
    match mode {
        gix::objs::tree::EntryKind::Blob => gix::index::entry::Mode::FILE,
        gix::objs::tree::EntryKind::BlobExecutable => gix::index::entry::Mode::FILE_EXECUTABLE,
        gix::objs::tree::EntryKind::Link => gix::index::entry::Mode::SYMLINK,
        gix::objs::tree::EntryKind::Commit => gix::index::entry::Mode::COMMIT,
        gix::objs::tree::EntryKind::Tree => gix::index::entry::Mode::DIR,
    }
}

fn index_error(repository: &gix::Repository, error: gix::Error) -> WorkspaceError {
    let lock = repository.index_path().with_extension("lock");
    if std::fs::symlink_metadata(&lock).is_ok() {
        return WorkspaceError::Busy;
    }
    repository_io("write repository index", error)
}

fn restore_index(
    repository: &gix::Repository,
    root: &Path,
    entries: &BTreeMap<Vec<u8>, TreeEntryInfo>,
) -> Result<(), WorkspaceError> {
    let path = repository.index_path();
    let mut index =
        gix::index::File::from_state(gix::index::State::new(repository.object_hash()), path);
    for (path_bytes, known) in entries {
        let stat = known.stat.unwrap_or_else(|| {
            std::str::from_utf8(path_bytes)
                .map(|path_text| file_stat(root, path_text))
                .unwrap_or_default()
        });
        index.dangerously_push_entry(
            stat,
            known.object,
            gix::index::entry::Flags::empty(),
            index_mode(known.mode),
            path_bytes.as_slice().as_bstr(),
        );
    }
    index.sort_entries();
    index
        .write(
            gix::index::write::Options::default(),
            gix::fs::SharedPermissions::Umask,
        )
        .map_err(|error| index_error(repository, error))
}

fn discard_staging(root: &DirectoryHandle, staging_name: &str) {
    match root.remove_dir_all(staging_name) {
        Ok(()) | Err(WorkspaceError::NotFound) => {}
        Err(error) => {
            logging::warn!(
                state = "degraded",
                "error.code" = %error.code(),
                "workspace.partial_repository_staging_cleanup_failed"
            );
        }
    }
}

fn repository_error(error: gix::Error) -> WorkspaceError {
    repository_io("read repository data", error)
}

fn repository_io(operation: &'static str, error: gix::Error) -> WorkspaceError {
    WorkspaceError::io(operation, None, io::Error::other(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::WorkspaceRoot;

    #[tokio::test]
    async fn uncommitted_journal_staging_does_not_block_pending_recovery_check() {
        let directory = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(
            directory
                .path()
                .join(".openflow/journal/00000000-0000-4000-8000-000000000000"),
        )
        .expect("staging dir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let cancel = CancellationToken::new();

        assert!(
            workspace.ensure_no_pending_recovery(&cancel).await.is_ok(),
            "uncommitted staging directory should not block checkpoints"
        );
    }
}
