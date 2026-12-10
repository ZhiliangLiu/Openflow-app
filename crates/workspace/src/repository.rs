use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use gix::bstr::ByteSlice;
use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::files::blocking;
use crate::journal::journal_queue;
use crate::path::WorkspacePath;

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
const HISTORY_DEFAULT_LIMIT: usize = 50;
const HISTORY_MAX_LIMIT: usize = 200;
const MANAGED_DIRECTORIES: [&str; 7] = [
    "entities", "nodes", "docs", "results", "canvases", "scenes", ".agent",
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
        if !(40..=64).contains(&text.len()) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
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
}

impl RepositoryHistoryRequest {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(1, HISTORY_MAX_LIMIT),
            after: None,
        }
    }

    pub fn with_after(mut self, after: CommitId) -> Self {
        self.after = Some(after);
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
}

struct TreeEntryInfo {
    object: gix::ObjectId,
    mode: gix::objs::tree::EntryKind,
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
        let author = request.author.unwrap_or_default();
        let queue = journal_queue(self.root().identity());
        let _queue = queue.lock().await;
        let files = self
            .collect_checkpoint_files(&request.entries, cancel)
            .await?;
        let workspace = self.clone();
        let cancelled = cancel.clone();
        let result = blocking("initialize project repository", move || {
            workspace.initialize_repository_blocking(files, author, &cancelled)
        })
        .await;
        if result.is_err() {
            discard_repository(&git_directory);
        }
        result
    }

    pub async fn checkpoint_tree(
        &self,
        request: CheckpointRequest,
        cancel: &CancellationToken,
    ) -> Result<Option<CheckpointSummary>, WorkspaceError> {
        let message = normalize_message(&request.message)?;
        let author = request.author.unwrap_or_else(RepositoryAuthor::application);
        let queue = journal_queue(self.root().identity());
        let _queue = queue.lock().await;
        self.ensure_no_pending_recovery().await?;
        let files = self
            .collect_checkpoint_files(&request.entries, cancel)
            .await?;
        let workspace = self.clone();
        let cancelled = cancel.clone();
        let expected = request.expected_head;
        blocking("checkpoint project tree", move || {
            workspace.checkpoint_tree_blocking(files, message, expected, author, &cancelled)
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
        match self.read(&path, cancel).await {
            Ok(content) => {
                let (existing, _) = content.into_parts();
                if existing == bytes {
                    Ok(())
                } else {
                    Err(WorkspaceError::Conflict)
                }
            }
            Err(WorkspaceError::NotFound) => {
                self.write(&path, bytes, crate::files::WriteMode::CreateNew)
                    .await?;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    async fn ensure_no_pending_recovery(&self) -> Result<(), WorkspaceError> {
        let Ok(path) = WorkspacePath::parse(".openflow/journal") else {
            return Ok(());
        };
        match self.list(&path).await {
            Ok(entries) if entries.is_empty() => Ok(()),
            Ok(_) => Err(WorkspaceError::Conflict),
            Err(WorkspaceError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn collect_checkpoint_files(
        &self,
        entries: &[WorkspacePath],
        cancel: &CancellationToken,
    ) -> Result<BTreeMap<String, PreparedFile>, WorkspaceError> {
        let mut files = BTreeMap::new();
        let mut unique = HashSet::new();
        for path in entries {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let text = path.as_str();
            if !unique.insert(text.to_owned()) || !is_managed_path(text) {
                continue;
            }
            let content = match self.read(path, cancel).await {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => return Err(WorkspaceError::Conflict),
                Err(error) => return Err(error),
            };
            let (bytes, _) = content.into_parts();
            if !is_trackable_text(&bytes) {
                continue;
            }
            let executable = std::fs::symlink_metadata(self.root().path().join(text))
                .is_ok_and(|metadata| is_executable(&metadata));
            files.insert(text.to_owned(), PreparedFile { bytes, executable });
        }
        files.insert(
            ".gitignore".to_owned(),
            PreparedFile {
                bytes: PROJECT_GITIGNORE.as_bytes().to_vec(),
                executable: false,
            },
        );
        Ok(files)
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
        let root = self.root().path();
        gix::ThreadSafeRepository::init_opts(
            root,
            gix::create::Kind::WithWorktree,
            gix::create::Options::default(),
            gix::open::Options::isolated(),
        )
        .map_err(|error| repository_io("initialize repository", error))?;
        let repository = self.open_repository()?;
        ensure_no_git_locks(&repository)?;
        let (tree, flat) = write_tree(&repository, &files)?;
        let message = INITIAL_MESSAGE.to_owned();
        let commit = commit_tree(&repository, tree, None, &message, &author)?;
        update_index(&repository, &flat, &[])?;
        Ok(CheckpointSummary {
            commit,
            message,
            file_count: files.len(),
        })
    }

    fn checkpoint_tree_blocking(
        &self,
        files: BTreeMap<String, PreparedFile>,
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
        let previous = match &current_head {
            Some(head) => Some(head_entries(&repository, head)?),
            None => None,
        };
        ensure_index_is_clean(&repository, previous.as_ref())?;
        let (tree, flat) = write_tree(&repository, &files)?;
        let previous_tree = match &previous {
            Some(_) => {
                let head = repository
                    .find_commit(object_id(&current_head, "read repository head")?)
                    .map_err(repository_error)?;
                Some(head.tree_id().map_err(repository_error)?.detach())
            }
            None => None,
        };
        if let Some(previous_tree) = previous_tree
            && previous_tree == tree
        {
            return Ok(None);
        }
        let commit = commit_tree(&repository, tree, current_head.as_ref(), &message, &author)?;
        let removed = removed_paths(previous.as_ref(), &flat);
        update_index(&repository, &flat, &removed)?;
        Ok(Some(CheckpointSummary {
            commit,
            message,
            file_count: files.len(),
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

fn object_id(
    commit: &Option<CommitId>,
    operation: &'static str,
) -> Result<gix::ObjectId, WorkspaceError> {
    let Some(commit) = commit else {
        return Err(WorkspaceError::NotFound);
    };
    parse_object_id(commit, operation)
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
            .any(|character| matches!(character, '<' | '>' | '\n' | '\r'));
    if invalid {
        return Err(WorkspaceError::InvalidName);
    }
    Ok(())
}

fn write_tree(
    repository: &gix::Repository,
    files: &BTreeMap<String, PreparedFile>,
) -> Result<(gix::ObjectId, BTreeMap<String, TreeEntryInfo>), WorkspaceError> {
    let mut nodes = BTreeMap::new();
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
        insert_tree_node(&mut nodes, path, object, mode)?;
        flat.insert(path.clone(), TreeEntryInfo { object, mode });
    }
    let tree = write_tree_node(repository, &nodes)?;
    Ok((tree, flat))
}

enum TreeNode {
    Blob {
        object: gix::ObjectId,
        mode: gix::objs::tree::EntryKind,
    },
    Directory(BTreeMap<String, TreeNode>),
}

fn insert_tree_node(
    nodes: &mut BTreeMap<String, TreeNode>,
    path: &str,
    object: gix::ObjectId,
    mode: gix::objs::tree::EntryKind,
) -> Result<(), WorkspaceError> {
    let mut segments = path.split('/').peekable();
    let mut current = nodes;
    while let Some(segment) = segments.next() {
        if segment.is_empty() {
            return Err(WorkspaceError::InvalidPath);
        }
        if segments.peek().is_none() {
            if matches!(current.get(segment), Some(TreeNode::Directory(_))) {
                return Err(WorkspaceError::InvalidPath);
            }
            current.insert(segment.to_owned(), TreeNode::Blob { object, mode });
            return Ok(());
        }
        let entry = current
            .entry(segment.to_owned())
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
    nodes: &BTreeMap<String, TreeNode>,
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
            filename: name.as_str().into(),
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
    head: &CommitId,
) -> Result<BTreeMap<String, TreeEntryInfo>, WorkspaceError> {
    let commit = commit_object(repository, head)?;
    let tree = commit.tree_id().map_err(repository_error)?.detach();
    let mut entries = BTreeMap::new();
    collect_tree_entries(repository, tree, "", &mut entries)?;
    Ok(entries)
}

fn collect_tree_entries(
    repository: &gix::Repository,
    tree: gix::ObjectId,
    prefix: &str,
    entries: &mut BTreeMap<String, TreeEntryInfo>,
) -> Result<(), WorkspaceError> {
    let tree = repository.find_tree(tree).map_err(repository_error)?;
    for entry in tree.iter() {
        let entry = entry.map_err(repository_error)?;
        let name = entry
            .filename()
            .to_str()
            .map_err(|_| WorkspaceError::InvalidPath)?;
        let path = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        match entry.kind() {
            gix::objs::tree::EntryKind::Tree => {
                collect_tree_entries(repository, entry.oid().to_owned(), &path, entries)?;
            }
            kind => {
                entries.insert(
                    path,
                    TreeEntryInfo {
                        object: entry.oid().to_owned(),
                        mode: kind,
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
        let name = entry
            .filename()
            .to_str()
            .map_err(|_| WorkspaceError::InvalidPath)?;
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
                let blob = repository
                    .find_blob(entry.oid().to_owned())
                    .map_err(repository_error)?;
                let Ok(path) = WorkspacePath::parse(&path) else {
                    continue;
                };
                entries.push(RepositoryTreeEntry {
                    path,
                    blob: BlobId(entry.oid().to_string()),
                    size: u64::try_from(blob.data.len()).unwrap_or(u64::MAX),
                });
            }
            gix::objs::tree::EntryKind::Link | gix::objs::tree::EntryKind::Commit => {}
        }
    }
    Ok(())
}

fn repository_history(
    repository: &gix::Repository,
    request: &RepositoryHistoryRequest,
    cancel: &CancellationToken,
) -> Result<RepositoryHistoryPage, WorkspaceError> {
    let Some(head) = head_id(repository)? else {
        return Ok(RepositoryHistoryPage {
            commits: Vec::new(),
            next: None,
        });
    };
    let mut stack = vec![parse_object_id(&head, "read repository head")?];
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
            let after = parse_object_id(after, "read history cursor")?;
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

fn ensure_index_is_clean(
    repository: &gix::Repository,
    head: Option<&BTreeMap<String, TreeEntryInfo>>,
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
    let expected = head.map_or(0, BTreeMap::len);
    if index.entries().len() != expected {
        return Err(WorkspaceError::Conflict);
    }
    let state: &gix::index::State = &index;
    for entry in state.entries() {
        let path_text = entry
            .path(state)
            .to_str()
            .map_err(|_| WorkspaceError::Conflict)?;
        let Some(known) = head.and_then(|entries| entries.get(path_text)) else {
            return Err(WorkspaceError::Conflict);
        };
        if entry.id != known.object || entry.mode != index_mode(known.mode) {
            return Err(WorkspaceError::Conflict);
        }
    }
    Ok(())
}

fn update_index(
    repository: &gix::Repository,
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
        let removed = removed.iter().map(String::as_str).collect::<HashSet<_>>();
        index.remove_entries(|_, path, _| removed.contains(path.to_str_lossy().as_ref()));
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
        entry.stat = file_stat(repository, path_text);
        entry.flags = gix::index::entry::Flags::empty();
    }
    for (path_text, known) in flat {
        if present.contains(path_text) {
            continue;
        }
        index.dangerously_push_entry(
            file_stat(repository, path_text),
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

fn file_stat(repository: &gix::Repository, path: &str) -> gix::index::entry::Stat {
    repository
        .workdir()
        .and_then(|work_dir| {
            gix::index::fs::Metadata::from_path_no_follow(&work_dir.join(path)).ok()
        })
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

fn removed_paths(
    previous: Option<&BTreeMap<String, TreeEntryInfo>>,
    current: &BTreeMap<String, TreeEntryInfo>,
) -> Vec<String> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    previous
        .keys()
        .filter(|path| !current.contains_key(*path))
        .cloned()
        .collect()
}

fn index_error(repository: &gix::Repository, error: gix::Error) -> WorkspaceError {
    let lock = repository.index_path().with_extension("lock");
    if std::fs::symlink_metadata(&lock).is_ok() {
        return WorkspaceError::Busy;
    }
    repository_io("write repository index", error)
}

fn discard_repository(git_directory: &Path) {
    if std::fs::remove_dir_all(git_directory).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "partial repository cleanup failed"
        );
    }
}

fn repository_error(error: gix::Error) -> WorkspaceError {
    repository_io("read repository data", error)
}

fn repository_io(operation: &'static str, error: gix::Error) -> WorkspaceError {
    WorkspaceError::io(operation, None, io::Error::other(error))
}
