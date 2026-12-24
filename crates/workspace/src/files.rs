use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::io;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Instant;
use std::time::SystemTime;

use sha2::Digest;
use sha2::Sha256;
use tokio::task::JoinError;
use tokio::task::JoinSet;
use types::CancellationToken;

use crate::access::Coordinator;
use crate::access::ReadPermit;
use crate::access::StructuralEntry;
use crate::access::StructuralKey;
use crate::access::StructuralPermit;
use crate::access::WritePermit;
use crate::error::WorkspaceError;
use crate::journal::JournalFault;
use crate::journal::OPENFLOW_DIRECTORY;
use crate::journal::is_journal_path;
use crate::operations::is_temporary_name;
use crate::path::WorkspacePath;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryInfo;
use crate::platform::EntryKind;
use crate::platform::FileStamp;
use crate::platform::WorkspaceEntryKey;
use crate::platform::WorkspaceRoot;
use crate::platform::ensure_file_mode;
use crate::platform::entry_identity;
use crate::private_temporary::PrivateTemporaryDirectory;
use crate::private_temporary::PrivateTemporaryTarget;

const READ_CHUNK: usize = 64 * 1024;
const READ_ALL_CHUNK: u64 = 256 * 1024;
const MAX_READ_PREALLOCATION: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct FileRevision(String);

impl FileRevision {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self::from_digest(Sha256::digest(bytes))
    }

    pub(crate) fn from_digest(digest: impl AsRef<[u8]>) -> Self {
        let mut text = String::with_capacity(64);
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for byte in digest.as_ref() {
            text.push(HEX[(byte >> 4) as usize] as char);
            text.push(HEX[(byte & 0x0f) as usize] as char);
        }
        Self(text)
    }

    pub fn from_text(text: String) -> Result<Self, WorkspaceError> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(WorkspaceError::Conflict);
        }
        Ok(Self(text))
    }
}

impl std::fmt::Display for FileRevision {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

pub struct FileContent {
    path: WorkspacePath,
    entry_key: WorkspaceEntryKey,
    bytes: Vec<u8>,
    revision: FileRevision,
}

impl FileContent {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn entry_key(&self) -> &WorkspaceEntryKey {
        &self.entry_key
    }

    pub fn into_parts(self) -> (Vec<u8>, FileRevision) {
        (self.bytes, self.revision)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[non_exhaustive]
pub enum EntryType {
    File,
    Directory,
}

#[derive(Clone, Debug)]
pub struct FileInfo {
    path: WorkspacePath,
    entry_type: EntryType,
    size: u64,
    modified: SystemTime,
    identity: FileIdentity,
}

impl FileInfo {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn entry_type(&self) -> EntryType {
        self.entry_type
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn modified(&self) -> SystemTime {
        self.modified
    }

    pub fn identity(&self) -> &FileIdentity {
        &self.identity
    }

    pub fn matches(&self, other: &FileInfo) -> bool {
        self.size == other.size
            && self.modified == other.modified
            && self.identity == other.identity
    }

    pub fn matches_metadata(&self, metadata: &FileMetadata) -> bool {
        self.size == metadata.size
            && self.modified == metadata.modified
            && self.identity == metadata.identity
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct FileIdentity(String);

impl FileIdentity {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn from_entry_identity(identity: EntryIdentity) -> Self {
        Self(format!("{:x}:{:x}", identity.device, identity.inode))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileMetadata {
    size: u64,
    modified: SystemTime,
    identity: FileIdentity,
}

impl FileMetadata {
    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn modified(&self) -> SystemTime {
        self.modified
    }

    pub fn identity(&self) -> &FileIdentity {
        &self.identity
    }

    fn from_std_metadata(metadata: &std::fs::Metadata) -> Result<Self, WorkspaceError> {
        let modified = metadata
            .modified()
            .map_err(|error| WorkspaceError::io("read modified time", None, error))?;
        Ok(Self {
            size: metadata.len(),
            modified,
            identity: FileIdentity::from_entry_identity(EntryIdentity::from_std_metadata(metadata)),
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileDigest {
    path: WorkspacePath,
    blake3: String,
    revision: Option<FileRevision>,
    metadata_before: FileMetadata,
    metadata_after: FileMetadata,
}

impl FileDigest {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn blake3(&self) -> &str {
        &self.blake3
    }

    pub fn revision(&self) -> Option<&FileRevision> {
        self.revision.as_ref()
    }

    pub fn metadata_before(&self) -> &FileMetadata {
        &self.metadata_before
    }

    pub fn metadata_after(&self) -> &FileMetadata {
        &self.metadata_after
    }

    pub fn size(&self) -> u64 {
        self.metadata_after.size
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedInput {
    staged_path: PathBuf,
    file_name: String,
    digest: FileDigest,
}

impl StagedInput {
    pub fn staged_path(&self) -> &Path {
        &self.staged_path
    }

    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub fn digest(&self) -> &FileDigest {
        &self.digest
    }
}

#[derive(Clone, Debug)]
pub struct DirectoryEntry {
    path: WorkspacePath,
    entry_type: EntryType,
}

impl DirectoryEntry {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn entry_type(&self) -> EntryType {
        self.entry_type
    }

    pub(crate) fn new(path: WorkspacePath, entry_type: EntryType) -> Self {
        Self { path, entry_type }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryManifestEntry {
    path: WorkspacePath,
    entry_type: EntryType,
    size: u64,
    modified_millis: u64,
    identity: String,
}

impl DirectoryManifestEntry {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn entry_type(&self) -> EntryType {
        self.entry_type
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn modified_millis(&self) -> u64 {
        self.modified_millis
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryManifest {
    digest: String,
    entries: Arc<[DirectoryManifestEntry]>,
}

impl DirectoryManifest {
    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn entries(&self) -> &[DirectoryManifestEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn is_machine_directory(name: &str) -> bool {
    name == OPENFLOW_DIRECTORY || name == ".git"
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum WriteMode {
    Overwrite { expected: Option<FileRevision> },
    CreateNew,
}

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct WriteOptions {
    owner_only: bool,
    cancel: Option<CancellationToken>,
    expected_entry: Option<WorkspaceEntryKey>,
}

impl WriteOptions {
    pub fn owner_only(mut self) -> Self {
        self.owner_only = true;
        self
    }

    pub fn with_cancel(mut self, cancel: CancellationToken) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub fn with_expected_entry(mut self, entry: WorkspaceEntryKey) -> Self {
        self.expected_entry = Some(entry);
        self
    }

    pub(crate) fn into_parts(self) -> (bool, Option<CancellationToken>, Option<WorkspaceEntryKey>) {
        (self.owner_only, self.cancel, self.expected_entry)
    }
}

#[derive(Clone)]
pub struct Workspace {
    root: WorkspaceRoot,
    coordinator: Arc<Coordinator>,
    journal_fault: Option<JournalFault>,
    append_states: Arc<Mutex<HashMap<WorkspaceEntryKey, AppendState>>>,
}

struct AppendState {
    revision: FileRevision,
    stamp: FileStamp,
    hasher: Sha256,
}

struct PreparedRead {
    parent: DirectoryHandle,
    leaf: String,
    key: WorkspaceEntryKey,
    path: WorkspacePath,
}

struct ReadDirectory {
    parent: DirectoryHandle,
    canonical: WorkspacePath,
    identities: HashMap<String, EntryIdentity>,
}

struct PreparedWrite {
    check_entry: bool,
    parent: DirectoryHandle,
    leaf: String,
    key: WorkspaceEntryKey,
    path: WorkspacePath,
}

struct ResolvedLock {
    directory: Option<DirectoryHandle>,
    canonical: WorkspacePath,
    structural: StructuralEntry,
}

impl Workspace {
    pub fn new(root: WorkspaceRoot) -> Self {
        let coordinator = root.coordinator().clone();
        Self {
            root,
            coordinator,
            journal_fault: None,
            append_states: Arc::default(),
        }
    }

    pub fn with_journal_fault(mut self, fault: JournalFault) -> Self {
        self.journal_fault = Some(fault);
        self
    }

    pub(crate) fn journal_fault(&self) -> Option<JournalFault> {
        self.journal_fault
    }

    pub(crate) fn root(&self) -> &WorkspaceRoot {
        &self.root
    }

    pub(crate) fn coordinator(&self) -> &Arc<Coordinator> {
        &self.coordinator
    }

    pub async fn read(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<FileContent, WorkspaceError> {
        self.read_with(path, None, cancel, Self::prepare_read).await
    }

    pub async fn read_limited(
        &self,
        path: &WorkspacePath,
        max_bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<FileContent, WorkspaceError> {
        self.read_with(path, Some(max_bytes), cancel, Self::prepare_read)
            .await
    }

    pub async fn read_batch(
        &self,
        paths: &[WorkspacePath],
        concurrency: usize,
        cancel: &CancellationToken,
    ) -> Vec<(WorkspacePath, Result<FileContent, WorkspaceError>)> {
        let concurrency = concurrency.max(1);
        let mut directories = BTreeMap::<WorkspacePath, Vec<(usize, WorkspacePath)>>::new();
        for (index, path) in paths.iter().enumerate() {
            directories
                .entry(path.parent().unwrap_or_else(WorkspacePath::root))
                .or_default()
                .push((index, path.clone()));
        }
        let mut results = paths.iter().map(|_| None).collect::<Vec<_>>();
        let mut failures = Vec::new();
        let mut record =
            |joined: Result<(usize, Result<FileContent, WorkspaceError>), JoinError>| match joined {
                Ok((index, result)) => {
                    if let Some(slot) = results.get_mut(index) {
                        *slot = Some(result);
                    }
                }
                Err(error) => failures.push(error),
            };
        let mut tasks = JoinSet::new();
        for (parent, files) in directories {
            let directory = self.read_directory(parent, &files, cancel).await;
            for (index, path) in files {
                while tasks.len() >= concurrency {
                    if let Some(joined) = tasks.join_next().await {
                        record(joined);
                    }
                }
                let workspace = self.clone();
                let directory = directory.clone();
                let cancel = cancel.clone();
                tasks.spawn(async move {
                    let result = workspace
                        .read_with(&path, None, &cancel, move |workspace, path| {
                            match directory {
                                Some(directory) => Self::prepare_listed_read(&directory, path),
                                None => workspace.prepare_read(path),
                            }
                        })
                        .await;
                    (index, result)
                });
            }
        }
        while let Some(joined) = tasks.join_next().await {
            record(joined);
        }
        paths
            .iter()
            .cloned()
            .zip(results)
            .map(|(path, result)| {
                let result = result.unwrap_or_else(|| {
                    let source = failures.pop().map_or_else(
                        || io::Error::other("the batch read did not finish"),
                        io::Error::other,
                    );
                    Err(WorkspaceError::io("read file batch", None, source))
                });
                (path, result)
            })
            .collect()
    }

    async fn read_directory(
        &self,
        parent: WorkspacePath,
        files: &[(usize, WorkspacePath)],
        cancel: &CancellationToken,
    ) -> Option<Arc<ReadDirectory>> {
        if cancel.is_cancelled() {
            return None;
        }
        let requested = files
            .iter()
            .filter_map(|(_, path)| path.leaf().map(str::to_owned))
            .collect::<HashSet<_>>();
        let workspace = self.clone();
        blocking("list read directory", move || {
            let (parent, canonical) = workspace.resolve_access_directory(&parent)?;
            let identities = parent.entry_identities(&requested)?;
            Ok(Arc::new(ReadDirectory {
                parent,
                canonical,
                identities,
            }))
        })
        .await
        .ok()
    }

    async fn read_with(
        &self,
        path: &WorkspacePath,
        max_bytes: Option<u64>,
        cancel: &CancellationToken,
        prepare: impl FnOnce(&Self, &WorkspacePath) -> Result<PreparedRead, WorkspaceError>
        + Send
        + 'static,
    ) -> Result<FileContent, WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepared = blocking("prepare file read", move || {
            prepare(&workspace, &requested)
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_read(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        let cancel = cancel.clone();
        blocking("read file", move || {
            Self::read_prepared(prepared, permit, cancel, max_bytes)
        })
        .await
    }

    pub async fn read_range(
        &self,
        path: &WorkspacePath,
        range: Range<u64>,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, WorkspaceError> {
        if range.start > range.end {
            return Err(WorkspaceError::InvalidRange);
        }
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        if range.start == range.end {
            return Ok(Vec::new());
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepared = blocking("prepare file read", move || {
            workspace.prepare_read(&requested)
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_read(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        let cancel = cancel.clone();
        blocking("read file range", move || {
            Self::read_range_prepared(prepared, range, permit, cancel)
        })
        .await
    }

    pub async fn read_checked(
        &self,
        path: &WorkspacePath,
        expected: &FileRevision,
        cancel: &CancellationToken,
    ) -> Result<FileContent, WorkspaceError> {
        let content = self.read(path, cancel).await?;
        if &content.revision != expected {
            return Err(WorkspaceError::Conflict);
        }
        Ok(content)
    }

    pub async fn revision_file(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<FileRevision, WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepared = blocking("prepare file revision", move || {
            workspace.prepare_read(&requested)
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_read(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        let cancel = cancel.clone();
        blocking("hash file", move || {
            let _permit = permit;
            let file = prepared.parent.open_regular_file(&prepared.leaf)?;
            hash_file_cancellable(file, &cancel)
        })
        .await
    }

    pub async fn digest_file(
        &self,
        path: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<FileDigest, WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepared = blocking("prepare file digest", move || {
            workspace.prepare_read(&requested)
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_read(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        let cancel = cancel.clone();
        blocking("digest file", move || {
            Self::digest_prepared(prepared, permit, cancel)
        })
        .await
    }

    pub async fn digest_file_checked(
        &self,
        path: &WorkspacePath,
        expected: Option<&FileRevision>,
        cancel: &CancellationToken,
    ) -> Result<FileDigest, WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepared = blocking("prepare checked digest", move || {
            workspace.prepare_read(&requested)
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_read(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        let expected = expected.cloned();
        let cancel = cancel.clone();
        blocking("digest checked file", move || {
            Self::digest_checked_prepared(prepared, permit, expected.as_ref(), cancel)
        })
        .await
    }

    pub async fn stage_checked_input(
        &self,
        path: &WorkspacePath,
        directory: &PrivateTemporaryDirectory,
        max_bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<StagedInput, WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if max_bytes == 0 {
            return Err(WorkspaceError::FileTooLarge);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepared = blocking("prepare staged input", move || {
            workspace.prepare_read(&requested)
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_read(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        let target = directory.target();
        let cancel = cancel.clone();
        blocking("stage checked input", move || {
            Self::stage_prepared(prepared, permit, target, max_bytes, cancel)
        })
        .await
    }

    pub async fn list(&self, path: &WorkspacePath) -> Result<Vec<DirectoryEntry>, WorkspaceError> {
        let workspace = self.clone();
        let requested = path.clone();
        blocking("list directory", move || {
            let directory = workspace.resolve_directory(&requested)?;
            let mut entries = Vec::new();
            for entry in directory.entries()? {
                let entry =
                    entry.map_err(|error| WorkspaceError::io("list directory", None, error))?;
                let file_type = entry
                    .file_type()
                    .map_err(|error| WorkspaceError::io("read entry type", None, error))?;
                if file_type.is_symlink() {
                    continue;
                }
                let entry_type = if file_type.is_file() {
                    EntryType::File
                } else if file_type.is_dir() {
                    EntryType::Directory
                } else {
                    continue;
                };
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if is_temporary_name(&name) {
                    continue;
                }
                let Ok(entry_path) = requested.join(&name) else {
                    continue;
                };
                entries.push(DirectoryEntry {
                    path: entry_path,
                    entry_type,
                });
            }
            entries.sort_by(|left, right| left.path.as_str().cmp(right.path.as_str()));
            Ok(entries)
        })
        .await
    }

    pub async fn directory_manifest(
        &self,
        cancel: &CancellationToken,
    ) -> Result<DirectoryManifest, WorkspaceError> {
        let workspace = self.clone();
        let cancel = cancel.clone();
        blocking("scan directory manifest", move || {
            workspace.directory_manifest_blocking(&cancel)
        })
        .await
    }

    fn directory_manifest_blocking(
        &self,
        cancel: &CancellationToken,
    ) -> Result<DirectoryManifest, WorkspaceError> {
        let mut entries = Vec::new();
        let mut stack = vec![(WorkspacePath::root(), self.root().handle().try_clone()?)];
        while let Some((directory_path, directory)) = stack.pop() {
            for entry in directory.entries()? {
                if cancel.is_cancelled() {
                    return Err(WorkspaceError::Cancelled);
                }
                let entry =
                    entry.map_err(|error| WorkspaceError::io("list directory", None, error))?;
                let file_type = entry
                    .file_type()
                    .map_err(|error| WorkspaceError::io("read entry type", None, error))?;
                if file_type.is_symlink() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if is_temporary_name(&name) {
                    continue;
                }
                if directory_path.as_str().is_empty() && is_machine_directory(&name) {
                    continue;
                }
                let Ok(path) = directory_path.join(&name) else {
                    continue;
                };
                let info = match directory.inspect(&name) {
                    Ok(Some(info)) => info,
                    Ok(None)
                    | Err(
                        WorkspaceError::NotFound
                        | WorkspaceError::Symlink
                        | WorkspaceError::UnsupportedEntry,
                    ) => continue,
                    Err(error) => return Err(error),
                };
                let entry_type = match info.kind {
                    EntryKind::File => EntryType::File,
                    EntryKind::Directory => EntryType::Directory,
                };
                let modified_millis = info
                    .modified
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
                    .unwrap_or(0);
                let identity = format!("{:x}:{:x}", info.identity.device, info.identity.inode);
                entries.push(DirectoryManifestEntry {
                    path: path.clone(),
                    entry_type,
                    size: info.len,
                    modified_millis,
                    identity,
                });
                if info.kind == EntryKind::Directory {
                    match directory.open_dir(&name) {
                        Ok(child) => stack.push((path, child)),
                        Err(
                            WorkspaceError::NotFound
                            | WorkspaceError::Symlink
                            | WorkspaceError::UnsupportedEntry,
                        ) => {
                            entries.pop();
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        entries.sort_by(|left, right| left.path.as_str().cmp(right.path.as_str()));
        let mut hasher = Sha256::new();
        for entry in &entries {
            hasher.update(entry.path.as_str().as_bytes());
            hasher.update([0]);
            hasher.update([match entry.entry_type {
                EntryType::File => b'f',
                EntryType::Directory => b'd',
            }]);
            hasher.update(entry.size.to_le_bytes());
            hasher.update(entry.modified_millis.to_le_bytes());
            hasher.update(entry.identity.as_bytes());
            hasher.update(b"\n");
        }
        let digest = FileRevision::from_digest(hasher.finalize());
        Ok(DirectoryManifest {
            digest: digest.0,
            entries: entries.into(),
        })
    }

    pub async fn stat(&self, path: &WorkspacePath) -> Result<Option<FileInfo>, WorkspaceError> {
        let workspace = self.clone();
        let requested = path.clone();
        blocking("read metadata", move || {
            if requested.as_str().is_empty() {
                let info = workspace.root.handle().self_info()?;
                return Ok(Some(file_info(requested, info)));
            }
            let (parent, leaf, _) = workspace.resolve_parent(&requested)?;
            let Some(info) = parent.inspect(&leaf)? else {
                return Ok(None);
            };
            Ok(Some(file_info(requested, info)))
        })
        .await
    }

    pub async fn entry_key(
        &self,
        path: &WorkspacePath,
    ) -> Result<WorkspaceEntryKey, WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        let workspace = self.clone();
        let requested = path.clone();
        blocking("resolve entry key", move || {
            Ok(workspace.prepare_read(&requested)?.key)
        })
        .await
    }

    pub async fn write(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        mode: WriteMode,
    ) -> Result<FileRevision, WorkspaceError> {
        self.write_with_options(path, bytes, mode, WriteOptions::default())
            .await
    }

    pub async fn write_checked(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        mode: WriteMode,
        expected_entry: &WorkspaceEntryKey,
    ) -> Result<FileRevision, WorkspaceError> {
        self.write_with_options(
            path,
            bytes,
            mode,
            WriteOptions::default().with_expected_entry(expected_entry.clone()),
        )
        .await
    }

    pub(crate) async fn write_internal(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        mode: WriteMode,
        permissions: Option<u32>,
        cancel: Option<CancellationToken>,
        expected_entry: Option<&WorkspaceEntryKey>,
    ) -> Result<FileRevision, WorkspaceError> {
        let cancel = cancel.unwrap_or_default();
        let (prepared, permit) = self
            .acquire_prepared_write(path, &mode, &cancel, expected_entry)
            .await?;
        let bytes = bytes.to_vec();
        let workspace = self.clone();
        blocking("write file", move || {
            workspace.write_prepared(prepared, bytes, mode, permissions, permit, cancel)
        })
        .await
    }

    async fn acquire_prepared_write(
        &self,
        path: &WorkspacePath,
        mode: &WriteMode,
        cancel: &CancellationToken,
        expected_entry: Option<&WorkspaceEntryKey>,
    ) -> Result<(PreparedWrite, WritePermit), WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::Protected);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let requested = path.clone();
        let prepare_mode = mode.clone();
        let expected_entry = expected_entry.cloned();
        let prepared = blocking("prepare file write", move || {
            workspace.ensure_no_committed_record()?;
            workspace.prepare_write(&requested, &prepare_mode, expected_entry.as_ref())
        })
        .await?;
        let coordinator_path = self.root.coordinator_path(&prepared.path)?;
        let permit = self
            .coordinator
            .acquire_write(prepared.key.clone(), coordinator_path, cancel)
            .await?;
        Ok((prepared, permit))
    }

    fn prepare_read(&self, path: &WorkspacePath) -> Result<PreparedRead, WorkspaceError> {
        let (parent, leaf, parent_path) = self.resolve_access_parent(path)?;
        Self::prepare_resolved_read(parent, leaf, &parent_path, None)
    }

    fn prepare_listed_read(
        directory: &ReadDirectory,
        path: &WorkspacePath,
    ) -> Result<PreparedRead, WorkspaceError> {
        let leaf = path.leaf().ok_or(WorkspaceError::Protected)?.to_owned();
        if is_journal_path(path) || is_journal_path(&directory.canonical.join(&leaf)?) {
            return Err(WorkspaceError::Protected);
        }
        let listed = directory.identities.get(&leaf).copied();
        let parent = directory.parent.try_clone()?;
        Self::prepare_resolved_read(parent, leaf, &directory.canonical, listed)
    }

    fn prepare_resolved_read(
        parent: DirectoryHandle,
        leaf: String,
        parent_path: &WorkspacePath,
        listed: Option<EntryIdentity>,
    ) -> Result<PreparedRead, WorkspaceError> {
        let probe = parent.open_regular_file(&leaf)?;
        let probe_identity = entry_identity(&probe)?;
        drop(probe);
        let name = if listed == Some(probe_identity) {
            leaf.clone()
        } else {
            parent.resolve_actual_name(&leaf, probe_identity, || {
                let probe = parent.open_regular_file(&leaf)?;
                entry_identity(&probe)
            })?
        };
        let key = WorkspaceEntryKey::new(parent.identity(), name.clone());
        let canonical = parent_path.join(&name)?;
        Ok(PreparedRead {
            parent,
            leaf,
            key,
            path: canonical,
        })
    }

    fn prepare_write(
        &self,
        path: &WorkspacePath,
        mode: &WriteMode,
        expected_entry: Option<&WorkspaceEntryKey>,
    ) -> Result<PreparedWrite, WorkspaceError> {
        let (parent, leaf, parent_path) = match self.resolve_access_parent(path) {
            Ok(resolved) => resolved,
            Err(WorkspaceError::NotFound)
                if expected_entry.is_some()
                    || matches!(mode, WriteMode::Overwrite { expected: Some(_) }) =>
            {
                return Err(WorkspaceError::Conflict);
            }
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry)
                if expected_entry.is_some() =>
            {
                return Err(WorkspaceError::Conflict);
            }
            Err(error) => return Err(error),
        };
        if expected_entry.is_some_and(|entry| entry.parent != parent.identity()) {
            return Err(WorkspaceError::Conflict);
        }
        let existing = match parent.inspect(&leaf) {
            Ok(existing) => existing,
            Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry)
                if expected_entry.is_some() =>
            {
                return Err(WorkspaceError::Conflict);
            }
            Err(error) => return Err(error),
        };
        if matches!(mode, WriteMode::CreateNew) && existing.is_some() {
            return Err(WorkspaceError::AlreadyExists);
        }
        let (key, canonical, target_name) = match existing {
            Some(info) if info.kind == EntryKind::File => {
                let file = match parent.open_regular_file_for_write(&leaf) {
                    Ok(file) => file,
                    Err(
                        WorkspaceError::NotFound
                        | WorkspaceError::Symlink
                        | WorkspaceError::UnsupportedEntry,
                    ) if expected_entry.is_some() => return Err(WorkspaceError::Conflict),
                    Err(error) => return Err(error),
                };
                let file_identity = entry_identity(&file)?;
                drop(file);
                let name = match parent.resolve_actual_name(&leaf, file_identity, || {
                    let file = parent.open_regular_file_for_write(&leaf)?;
                    entry_identity(&file)
                }) {
                    Ok(name) => name,
                    Err(WorkspaceError::NotFound) if expected_entry.is_some() => {
                        return Err(WorkspaceError::Conflict);
                    }
                    Err(error) => return Err(error),
                };
                let key = WorkspaceEntryKey::new(parent.identity(), name.clone());
                let canonical = parent_path.join(&name)?;
                (key, canonical, name)
            }
            Some(_) if expected_entry.is_some() => return Err(WorkspaceError::Conflict),
            Some(_) => return Err(WorkspaceError::UnsupportedEntry),
            None => (
                WorkspaceEntryKey::new(parent.identity(), leaf.clone()),
                parent_path.join(&leaf)?,
                leaf.clone(),
            ),
        };
        if expected_entry.is_some_and(|entry| *entry != key) {
            return Err(WorkspaceError::Conflict);
        }
        Ok(PreparedWrite {
            check_entry: expected_entry.is_some(),
            parent,
            leaf: target_name,
            key,
            path: canonical,
        })
    }

    fn read_prepared(
        prepared: PreparedRead,
        permit: ReadPermit,
        cancel: CancellationToken,
        max_bytes: Option<u64>,
    ) -> Result<FileContent, WorkspaceError> {
        let _permit = permit;
        let mut file = prepared.parent.open_regular_file(&prepared.leaf)?;
        let length = file
            .metadata()
            .map(|metadata| metadata.len())
            .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
        if max_bytes.is_some_and(|max_bytes| length > max_bytes) {
            return Err(WorkspaceError::FileTooLarge);
        }
        let capacity_hint = usize::try_from(length.min(MAX_READ_PREALLOCATION)).ok();
        let mut hasher = Sha256::new();
        let bytes = read_all_limited(&mut file, max_bytes, capacity_hint, &cancel, &mut hasher)?;
        Ok(FileContent {
            path: prepared.path,
            entry_key: prepared.key,
            bytes,
            revision: FileRevision::from_digest(hasher.finalize()),
        })
    }

    fn read_range_prepared(
        prepared: PreparedRead,
        range: Range<u64>,
        permit: ReadPermit,
        cancel: CancellationToken,
    ) -> Result<Vec<u8>, WorkspaceError> {
        let _permit = permit;
        let mut file = prepared.parent.open_regular_file(&prepared.leaf)?;
        file.seek(SeekFrom::Start(range.start))
            .map_err(|error| WorkspaceError::io("seek file", None, error))?;
        let mut remaining = range.end - range.start;
        let capacity = usize::try_from(remaining.min(READ_CHUNK as u64)).unwrap_or(READ_CHUNK);
        let mut bytes = Vec::with_capacity(capacity);
        let mut buffer = [0_u8; READ_CHUNK];
        while remaining > 0 {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let want = usize::try_from(remaining.min(buffer.len() as u64)).unwrap_or(buffer.len());
            let read = file
                .read(&mut buffer[..want])
                .map_err(|error| WorkspaceError::io("read file range", None, error))?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read]);
            remaining -= read as u64;
        }
        Ok(bytes)
    }

    fn digest_prepared(
        prepared: PreparedRead,
        permit: ReadPermit,
        cancel: CancellationToken,
    ) -> Result<FileDigest, WorkspaceError> {
        let _permit = permit;
        let streamed = stream_source::<std::fs::File>(&prepared, &cancel, None, None, false, None)?;
        Ok(FileDigest {
            path: prepared.path,
            blake3: streamed.blake3,
            revision: streamed.revision,
            metadata_before: streamed.metadata_before,
            metadata_after: streamed.metadata_after,
        })
    }

    fn digest_checked_prepared(
        prepared: PreparedRead,
        permit: ReadPermit,
        expected: Option<&FileRevision>,
        cancel: CancellationToken,
    ) -> Result<FileDigest, WorkspaceError> {
        let _permit = permit;
        let streamed =
            stream_source::<std::fs::File>(&prepared, &cancel, None, None, true, expected)?;
        Ok(FileDigest {
            path: prepared.path,
            blake3: streamed.blake3,
            revision: streamed.revision,
            metadata_before: streamed.metadata_before,
            metadata_after: streamed.metadata_after,
        })
    }

    fn stage_prepared(
        prepared: PreparedRead,
        permit: ReadPermit,
        target: PrivateTemporaryTarget,
        max_bytes: u64,
        cancel: CancellationToken,
    ) -> Result<StagedInput, WorkspaceError> {
        let _permit = permit;
        let file_name = staged_input_name(&prepared.path);
        let mut file = target.create_file(&file_name, 0o600)?;
        let staged = (|| {
            let streamed = stream_source(
                &prepared,
                &cancel,
                Some(max_bytes),
                Some(&mut file),
                false,
                None,
            )?;
            file.sync_all()
                .map_err(|error| WorkspaceError::io("sync staged input", None, error))?;
            target.sync()?;
            Ok(streamed)
        })();
        drop(file);
        match staged {
            Ok(streamed) => Ok(StagedInput {
                staged_path: target.path().join(&file_name),
                file_name,
                digest: FileDigest {
                    path: prepared.path,
                    blake3: streamed.blake3,
                    revision: streamed.revision,
                    metadata_before: streamed.metadata_before,
                    metadata_after: streamed.metadata_after,
                },
            }),
            Err(error) => {
                if let Err(cleanup) = target.remove_file(&file_name) {
                    logging::warn!(
                        state = "degraded",
                        "error.code" = %cleanup.code(),
                        "workspace.staged_input_cleanup_failed"
                    );
                }
                Err(error)
            }
        }
    }

    fn write_prepared(
        &self,
        prepared: PreparedWrite,
        bytes: Vec<u8>,
        mode: WriteMode,
        permissions: Option<u32>,
        permit: WritePermit,
        cancel: CancellationToken,
    ) -> Result<FileRevision, WorkspaceError> {
        let _permit = permit;
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        self.take_append_state(&prepared.key);
        let started = Instant::now();
        let revision = FileRevision::from_bytes(&bytes);
        let temp = format!(".openflow-{}.tmp", uuid::Uuid::new_v4());
        let parent = &prepared.parent;

        let mut file = parent.create_temp_file(&temp, permissions.unwrap_or(0o600))?;
        let temp_identity = file
            .metadata()
            .map(|metadata| EntryIdentity::from_std_metadata(&metadata))
            .map_err(|error| WorkspaceError::io("read temporary file metadata", None, error))?;
        let written = (|| {
            #[cfg(test)]
            if prepared.leaf == failpoints::LEAF && failpoints::take(&failpoints::TEMP_WRITE) {
                return Err(WorkspaceError::io(
                    "write temporary file",
                    None,
                    io::Error::other("injected"),
                ));
            }
            std::io::Write::write_all(&mut file, &bytes)
                .map_err(|error| WorkspaceError::io("write temporary file", None, error))?;
            #[cfg(test)]
            if prepared.leaf == failpoints::LEAF && failpoints::take(&failpoints::TEMP_SYNC) {
                return Err(WorkspaceError::io(
                    "sync temporary file",
                    None,
                    io::Error::other("injected"),
                ));
            }
            file.sync_all()
                .map_err(|error| WorkspaceError::io("sync temporary file", None, error))
        })();
        if let Err(error) = written {
            drop(file);
            cleanup_temp(parent, &temp, temp_identity);
            return Err(error);
        }
        drop(file);

        #[cfg(test)]
        if prepared.leaf == failpoints::LEAF && failpoints::take(&failpoints::PUBLISH) {
            cleanup_temp(parent, &temp, temp_identity);
            return Err(WorkspaceError::io(
                "publish file",
                None,
                io::Error::other("injected"),
            ));
        }

        if let Err(error) = self.publish_write(&prepared, &temp, mode) {
            cleanup_temp(parent, &temp, temp_identity);
            return Err(error);
        }
        #[cfg(test)]
        let injected_sync =
            prepared.leaf == failpoints::LEAF && failpoints::take(&failpoints::DIR_SYNC);
        #[cfg(not(test))]
        let injected_sync = false;
        if injected_sync || parent.sync().is_err() {
            logging::warn!(
                state = "degraded",
                "error.code" = "workspace.io",
                "workspace.file_publish_sync_failed"
            );
        }
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        logging::debug!(
            state = "success",
            bytes = bytes.len(),
            duration_ms,
            "workspace.file_published"
        );
        Ok(revision)
    }

    fn take_append_state(&self, key: &WorkspaceEntryKey) -> Option<AppendState> {
        self.append_states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(key)
    }

    fn append_prepared(
        &self,
        prepared: PreparedWrite,
        bytes: Vec<u8>,
        expected: FileRevision,
        permissions: Option<u32>,
        permit: WritePermit,
        cancel: CancellationToken,
    ) -> Result<FileRevision, WorkspaceError> {
        let _permit = permit;
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let previous = self.take_append_state(&prepared.key);
        self.revalidate_write_entry(
            &prepared,
            &WriteMode::Overwrite {
                expected: Some(expected.clone()),
            },
        )?;
        let mut file = match prepared.parent.open_regular_file_for_append(&prepared.leaf) {
            Err(WorkspaceError::NotFound | WorkspaceError::Symlink) => {
                return Err(WorkspaceError::Conflict);
            }
            result => result?,
        };
        let stamp = file_stamp(&file)?;
        let mut hasher = match previous {
            Some(state) if state.revision == expected && state.stamp == stamp => state.hasher,
            Some(_) | None => {
                let hasher = hash_contents(&mut file, Some(&cancel))?;
                if FileRevision::from_digest(hasher.clone().finalize()) != expected
                    || file_stamp(&file)? != stamp
                {
                    return Err(WorkspaceError::Conflict);
                }
                hasher
            }
        };
        let appended = (|| {
            if let Some(mode) = permissions {
                ensure_file_mode(&file, mode)?;
            }
            file.seek(SeekFrom::Start(stamp.len))?;
            #[cfg(test)]
            if prepared.leaf == failpoints::LEAF && failpoints::take(&failpoints::APPEND_WRITE) {
                file.write_all(bytes.get(..bytes.len() / 2).unwrap_or_default())?;
                return Err(io::Error::other("injected"));
            }
            file.write_all(&bytes)?;
            file.sync_data()
        })();
        if let Err(source) = appended {
            let source = match file.set_len(stamp.len) {
                Ok(()) => source,
                Err(rollback) => {
                    io::Error::other(format!("{source}; append rollback failed: {rollback}"))
                }
            };
            return Err(WorkspaceError::io("append file", None, source));
        }
        hasher.update(&bytes);
        let revision = FileRevision::from_digest(hasher.clone().finalize());
        let appended_len = stamp.len.saturating_add(bytes.len() as u64);
        if let Ok(stamp) = file_stamp(&file)
            && stamp.len == appended_len
        {
            self.append_states
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(
                    prepared.key,
                    AppendState {
                        revision: revision.clone(),
                        stamp,
                        hasher,
                    },
                );
        }
        Ok(revision)
    }

    fn publish_write(
        &self,
        prepared: &PreparedWrite,
        temp: &str,
        mode: WriteMode,
    ) -> Result<(), WorkspaceError> {
        let parent = &prepared.parent;
        let overwrite = match &mode {
            WriteMode::CreateNew => false,
            WriteMode::Overwrite { expected: None } => true,
            WriteMode::Overwrite {
                expected: Some(expected),
            } => {
                let current = match parent.open_regular_file(&prepared.leaf) {
                    Err(WorkspaceError::NotFound) => return Err(WorkspaceError::Conflict),
                    Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry)
                        if prepared.check_entry =>
                    {
                        return Err(WorkspaceError::Conflict);
                    }
                    result => result?,
                };
                if hash_file(current)? != *expected {
                    return Err(WorkspaceError::Conflict);
                }
                true
            }
        };
        if prepared.check_entry {
            self.revalidate_write_entry(prepared, &mode)?;
        }
        parent.rename(temp, parent, &prepared.leaf, overwrite)
    }

    fn revalidate_write_entry(
        &self,
        prepared: &PreparedWrite,
        mode: &WriteMode,
    ) -> Result<(), WorkspaceError> {
        let root_path = self.root.path();
        let metadata = std::fs::symlink_metadata(root_path).map_err(|error| {
            WorkspaceError::io("revalidate workspace root", Some(root_path), error)
        });
        let metadata = match metadata {
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                return Err(WorkspaceError::Conflict);
            }
            result => result?,
        };
        if !metadata.is_dir() || EntryIdentity::from_std_metadata(&metadata) != self.root.identity()
        {
            return Err(WorkspaceError::Conflict);
        }
        match self.resolve_access_parent(&prepared.path) {
            Ok((parent, _, _)) if parent.identity() == prepared.key.parent => {
                if let WriteMode::Overwrite { expected } = mode {
                    let file = match parent.open_regular_file(&prepared.leaf) {
                        Err(WorkspaceError::NotFound) if expected.is_none() => return Ok(()),
                        Err(
                            WorkspaceError::NotFound
                            | WorkspaceError::Symlink
                            | WorkspaceError::UnsupportedEntry,
                        ) => return Err(WorkspaceError::Conflict),
                        result => result?,
                    };
                    let file_identity = entry_identity(&file)?;
                    drop(file);
                    let name =
                        match parent.resolve_actual_name(&prepared.leaf, file_identity, || {
                            let file = parent.open_regular_file(&prepared.leaf)?;
                            entry_identity(&file)
                        }) {
                            Ok(name) => name,
                            Err(WorkspaceError::NotFound) if expected.is_none() => return Ok(()),
                            Err(WorkspaceError::NotFound) => return Err(WorkspaceError::Conflict),
                            Err(error) => return Err(error),
                        };
                    if name != prepared.key.name {
                        return Err(WorkspaceError::Conflict);
                    }
                }
                Ok(())
            }
            Ok(_) | Err(WorkspaceError::NotFound) => Err(WorkspaceError::Conflict),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn lock_structure(
        &self,
        paths: &[&WorkspacePath],
    ) -> Result<StructuralPermit, WorkspaceError> {
        let requests = paths
            .iter()
            .map(|path| self.structural_request(path))
            .collect::<Result<Vec<_>, _>>()?;
        let permit = self.coordinator.try_acquire_structural(requests.clone())?;
        for (path, expected) in paths.iter().zip(requests) {
            if self.structural_request(path)? != expected {
                return Err(WorkspaceError::Busy);
            }
        }
        Ok(permit)
    }

    fn structural_request(&self, path: &WorkspacePath) -> Result<StructuralEntry, WorkspaceError> {
        let mut entry = self.resolve_lock_path(path, false)?.structural;
        entry.path = self.root.coordinator_path(&entry.path)?;
        if let StructuralKey::Existing(_) = entry.key {
            entry.key = StructuralKey::Existing(entry.path.as_str().to_owned());
        }
        Ok(entry)
    }

    pub(crate) fn resolve_access_parent(
        &self,
        path: &WorkspacePath,
    ) -> Result<(DirectoryHandle, String, WorkspacePath), WorkspaceError> {
        if is_journal_path(path) {
            return Err(WorkspaceError::Protected);
        }
        let leaf = path.leaf().ok_or(WorkspaceError::Protected)?.to_owned();
        let parent = path.parent().ok_or(WorkspaceError::Protected)?;
        let (directory, canonical) = self.resolve_access_directory(&parent)?;
        if is_journal_path(&canonical.join(&leaf)?) {
            return Err(WorkspaceError::Protected);
        }
        Ok((directory, leaf, canonical))
    }

    fn resolve_access_directory(
        &self,
        path: &WorkspacePath,
    ) -> Result<(DirectoryHandle, WorkspacePath), WorkspaceError> {
        let resolved = self.resolve_lock_path(path, true)?;
        let directory = resolved.directory.ok_or(WorkspaceError::NotFound)?;
        if is_journal_path(&resolved.canonical) {
            return Err(WorkspaceError::Protected);
        }
        Ok((directory, resolved.canonical))
    }

    fn resolve_lock_path(
        &self,
        path: &WorkspacePath,
        require_directory: bool,
    ) -> Result<ResolvedLock, WorkspaceError> {
        let mut directory = Some(self.root.handle().try_clone()?);
        let mut canonical = WorkspacePath::parse("")?;
        let mut ancestor_path = canonical.clone();
        let mut ancestor_key = WorkspaceEntryKey::new(self.root.identity(), String::new());
        let mut missing = false;
        let mut segments = path.segments().peekable();
        while let Some(segment) = segments.next() {
            let mut name = segment.to_owned();
            if !missing {
                if let Some(parent) = directory.take() {
                    match parent.inspect(segment)? {
                        Some(info) if info.kind == EntryKind::Directory => {
                            let child = parent.open_dir(segment)?;
                            name = parent.resolve_actual_name(segment, child.identity(), || {
                                Ok(parent.open_dir(segment)?.identity())
                            })?;
                            ancestor_key = WorkspaceEntryKey::new(parent.identity(), name.clone());
                            ancestor_path = canonical.join(&name)?;
                            directory = Some(child);
                        }
                        Some(info) if !require_directory && segments.peek().is_none() => {
                            name = parent.resolve_actual_name(segment, info.identity, || {
                                Ok(parent
                                    .inspect(segment)?
                                    .ok_or(WorkspaceError::NotFound)?
                                    .identity)
                            })?;
                            let canonical = canonical.join(&name)?;
                            return Ok(ResolvedLock {
                                directory: Some(parent),
                                structural: StructuralEntry {
                                    key: StructuralKey::Existing(canonical.as_str().to_owned()),
                                    path: canonical.clone(),
                                },
                                canonical,
                            });
                        }
                        Some(_) => return Err(WorkspaceError::UnsupportedEntry),
                        None => missing = true,
                    }
                } else {
                    missing = true;
                }
            }
            canonical = canonical.join(&name)?;
        }
        if missing {
            Ok(ResolvedLock {
                directory: None,
                canonical: ancestor_path.clone(),
                structural: StructuralEntry {
                    key: StructuralKey::Missing {
                        ancestor: ancestor_key,
                    },
                    path: ancestor_path,
                },
            })
        } else {
            Ok(ResolvedLock {
                directory,
                canonical: canonical.clone(),
                structural: StructuralEntry {
                    key: StructuralKey::Existing(canonical.as_str().to_owned()),
                    path: canonical.clone(),
                },
            })
        }
    }

    pub(crate) fn resolve_parent(
        &self,
        path: &WorkspacePath,
    ) -> Result<(DirectoryHandle, String, WorkspacePath), WorkspaceError> {
        let leaf = path.leaf().ok_or(WorkspaceError::Protected)?.to_owned();
        let parent_path = path.parent().ok_or(WorkspaceError::Protected)?;
        let mut handle = self.root.handle().try_clone()?;
        for segment in parent_path.segments() {
            handle = handle.open_dir(segment)?;
        }
        Ok((handle, leaf, parent_path))
    }

    pub(crate) fn resolve_directory(
        &self,
        path: &WorkspacePath,
    ) -> Result<DirectoryHandle, WorkspaceError> {
        if path.as_str().is_empty() {
            return self.root.handle().try_clone();
        }
        let (parent, leaf, _) = self.resolve_parent(path)?;
        parent.open_dir(&leaf)
    }
}

pub(crate) fn file_info(path: WorkspacePath, info: EntryInfo) -> FileInfo {
    FileInfo {
        path,
        entry_type: match info.kind {
            EntryKind::File => EntryType::File,
            EntryKind::Directory => EntryType::Directory,
        },
        size: info.len,
        modified: info.modified,
        identity: FileIdentity::from_entry_identity(info.identity),
    }
}

pub(crate) fn hash_file(file: std::fs::File) -> Result<FileRevision, WorkspaceError> {
    hash_file_with_cancel(file, None)
}

pub(crate) fn hash_file_cancellable(
    file: std::fs::File,
    cancel: &CancellationToken,
) -> Result<FileRevision, WorkspaceError> {
    hash_file_with_cancel(file, Some(cancel))
}

fn file_stamp(file: &std::fs::File) -> Result<FileStamp, WorkspaceError> {
    file.metadata()
        .map(|metadata| FileStamp::from_std_metadata(&metadata))
        .map_err(|error| WorkspaceError::io("read file metadata", None, error))
}

fn hash_file_with_cancel(
    mut file: std::fs::File,
    cancel: Option<&CancellationToken>,
) -> Result<FileRevision, WorkspaceError> {
    let hasher = hash_contents(&mut file, cancel)?;
    Ok(FileRevision::from_digest(hasher.finalize()))
}

fn hash_contents(
    file: &mut std::fs::File,
    cancel: Option<&CancellationToken>,
) -> Result<Sha256, WorkspaceError> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; READ_CHUNK];
    loop {
        if cancel.is_some_and(|cancel| cancel.is_cancelled()) {
            return Err(WorkspaceError::Cancelled);
        }
        let read = file
            .read(&mut buffer)
            .map_err(|error| WorkspaceError::io("read file", None, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher)
}

fn read_all_limited(
    reader: &mut impl Read,
    max_bytes: Option<u64>,
    capacity_hint: Option<usize>,
    cancel: &CancellationToken,
    hasher: &mut Sha256,
) -> Result<Vec<u8>, WorkspaceError> {
    let mut bytes = Vec::with_capacity(capacity_hint.unwrap_or_default());
    loop {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let start = bytes.len();
        let read = reader
            .by_ref()
            .take(READ_ALL_CHUNK)
            .read_to_end(&mut bytes)
            .map_err(|error| WorkspaceError::io("read file", None, error))?;
        if read == 0 {
            break;
        }
        if max_bytes.is_some_and(|max_bytes| bytes.len() as u64 > max_bytes) {
            return Err(WorkspaceError::FileTooLarge);
        }
        hasher.update(bytes.get(start..).unwrap_or_default());
    }
    Ok(bytes)
}

static STAGED_INPUT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct StreamedSource {
    metadata_before: FileMetadata,
    metadata_after: FileMetadata,
    blake3: String,
    revision: Option<FileRevision>,
}

fn stream_source<W: Write>(
    prepared: &PreparedRead,
    cancel: &CancellationToken,
    max_bytes: Option<u64>,
    mut sink: Option<&mut W>,
    compute_revision: bool,
    expected: Option<&FileRevision>,
) -> Result<StreamedSource, WorkspaceError> {
    let mut file = prepared.parent.open_regular_file(&prepared.leaf)?;
    let metadata = file
        .metadata()
        .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
    let metadata_before = FileMetadata::from_std_metadata(&metadata)?;
    if let Some(max_bytes) = max_bytes
        && metadata_before.size > max_bytes
    {
        return Err(WorkspaceError::FileTooLarge);
    }
    let mut hasher = blake3::Hasher::new();
    let mut revision_hasher = compute_revision.then(Sha256::new);
    let mut buffer = [0_u8; READ_CHUNK];
    let mut read_total = 0_u64;
    loop {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let read = file
            .read(&mut buffer)
            .map_err(|error| WorkspaceError::io("read file", None, error))?;
        if read == 0 {
            break;
        }
        read_total = read_total.saturating_add(read as u64);
        if let Some(max_bytes) = max_bytes
            && read_total > max_bytes
        {
            return Err(WorkspaceError::FileTooLarge);
        }
        hasher.update(&buffer[..read]);
        if let Some(hasher) = revision_hasher.as_mut() {
            hasher.update(&buffer[..read]);
        }
        if let Some(writer) = sink.as_deref_mut() {
            writer
                .write_all(&buffer[..read])
                .map_err(|error| WorkspaceError::io("write staged input", None, error))?;
        }
    }
    let metadata = file
        .metadata()
        .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
    let metadata_after = FileMetadata::from_std_metadata(&metadata)?;
    if !source_is_unchanged(&metadata_before, &metadata_after, read_total) {
        return Err(WorkspaceError::FileChanged);
    }
    verify_source_entry(prepared, &metadata_before)?;
    let revision = revision_hasher.map(|hasher| FileRevision::from_digest(hasher.finalize()));
    if let (Some(expected), Some(revision)) = (expected, revision.as_ref())
        && expected != revision
    {
        return Err(WorkspaceError::Conflict);
    }
    Ok(StreamedSource {
        metadata_before,
        metadata_after,
        blake3: hasher.finalize().to_hex().to_string(),
        revision,
    })
}

fn source_is_unchanged(
    metadata_before: &FileMetadata,
    metadata_after: &FileMetadata,
    read_total: u64,
) -> bool {
    metadata_before == metadata_after && read_total == metadata_after.size
}

fn verify_source_entry(
    prepared: &PreparedRead,
    metadata: &FileMetadata,
) -> Result<(), WorkspaceError> {
    match prepared.parent.inspect(&prepared.leaf) {
        Ok(Some(info))
            if info.kind == EntryKind::File
                && FileIdentity::from_entry_identity(info.identity) == metadata.identity =>
        {
            Ok(())
        }
        Ok(_)
        | Err(
            WorkspaceError::NotFound | WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry,
        ) => Err(WorkspaceError::FileChanged),
        Err(error) => Err(error),
    }
}

fn staged_input_name(path: &WorkspacePath) -> String {
    let sequence = STAGED_INPUT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let stem = format!("input-{}-{sequence}", std::process::id());
    let extension = Path::new(path.as_str())
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 16
                && extension
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
        });
    match extension {
        Some(extension) => format!("{stem}.{}", extension.to_ascii_lowercase()),
        None => format!("{stem}.bin"),
    }
}

fn cleanup_temp(parent: &DirectoryHandle, temp: &str, identity: EntryIdentity) {
    let matches = matches!(
        parent.inspect(temp),
        Ok(Some(info)) if info.identity == identity
    );
    if !matches {
        return;
    }
    if let Err(error) = parent.remove_file(temp) {
        logging::warn!(
            state = "degraded",
            "error.code" = %error.code(),
            "workspace.temporary_file_cleanup_failed"
        );
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    operation: &'static str,
    work: impl FnOnce() -> Result<T, WorkspaceError> + Send + 'static,
) -> Result<T, WorkspaceError> {
    let span = logging::Span::current();
    match tokio::task::spawn_blocking(move || span.in_scope(work)).await {
        Ok(result) => result,
        Err(error) => Err(WorkspaceError::io(operation, None, io::Error::other(error))),
    }
}

impl Workspace {
    pub async fn write_with_options(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        mode: WriteMode,
        options: WriteOptions,
    ) -> Result<FileRevision, WorkspaceError> {
        let (owner_only, cancel, expected_entry) = options.into_parts();
        self.write_internal(
            path,
            bytes,
            mode,
            requested_permissions(owner_only)?,
            cancel,
            expected_entry.as_ref(),
        )
        .await
    }

    pub async fn append_with_options(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        expected: &FileRevision,
        options: WriteOptions,
    ) -> Result<FileRevision, WorkspaceError> {
        let (owner_only, cancel, expected_entry) = options.into_parts();
        let permissions = requested_permissions(owner_only)?;
        let cancel = cancel.unwrap_or_default();
        let mode = WriteMode::Overwrite {
            expected: Some(expected.clone()),
        };
        let (prepared, permit) = self
            .acquire_prepared_write(path, &mode, &cancel, expected_entry.as_ref())
            .await?;
        let bytes = bytes.to_vec();
        let expected = expected.clone();
        let workspace = self.clone();
        blocking("append file", move || {
            workspace.append_prepared(prepared, bytes, expected, permissions, permit, cancel)
        })
        .await
    }
}

#[cfg(unix)]
fn requested_permissions(owner_only: bool) -> Result<Option<u32>, WorkspaceError> {
    Ok(owner_only.then_some(0o600))
}

#[cfg(not(unix))]
fn requested_permissions(owner_only: bool) -> Result<Option<u32>, WorkspaceError> {
    if owner_only {
        return Err(WorkspaceError::UnsupportedFilesystem);
    }
    Ok(None)
}

#[cfg(test)]
mod failpoints {
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;

    pub(crate) const LEAF: &str = "failpoint-target";
    pub(crate) static TEMP_WRITE: AtomicBool = AtomicBool::new(false);
    pub(crate) static TEMP_SYNC: AtomicBool = AtomicBool::new(false);
    pub(crate) static PUBLISH: AtomicBool = AtomicBool::new(false);
    pub(crate) static DIR_SYNC: AtomicBool = AtomicBool::new(false);
    pub(crate) static APPEND_WRITE: AtomicBool = AtomicBool::new(false);

    pub(crate) fn take(flag: &AtomicBool) -> bool {
        flag.swap(false, Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::WorkspaceRoot;
    use std::os::unix::fs::PermissionsExt;

    fn report_case_sensitive_skip(test: &str) {
        writeln!(
            std::io::stderr(),
            "{test} skipped: filesystem is case-sensitive"
        )
        .expect("report skipped test");
    }

    fn temporary_root() -> (tempfile::TempDir, WorkspaceRoot) {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        (directory, root)
    }

    #[tokio::test]
    async fn publish_failures_preserve_existing_content() {
        let (directory, root) = temporary_root();
        std::fs::write(directory.path().join(failpoints::LEAF), b"old").expect("write");
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse(failpoints::LEAF).expect("path");
        for flag in [
            &failpoints::TEMP_WRITE,
            &failpoints::TEMP_SYNC,
            &failpoints::PUBLISH,
        ] {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            let result = workspace
                .write(
                    &path,
                    b"new",
                    WriteMode::Overwrite {
                        expected: Some(FileRevision::from_bytes(b"old")),
                    },
                )
                .await;
            assert!(result.is_err());
            assert_eq!(
                std::fs::read(directory.path().join(failpoints::LEAF)).expect("read"),
                b"old"
            );
            let leftovers = std::fs::read_dir(directory.path())
                .expect("list")
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".openflow-"))
                .collect::<Vec<_>>();
            assert!(leftovers.is_empty(), "{leftovers:?}");
        }
        failpoints::DIR_SYNC.store(true, std::sync::atomic::Ordering::SeqCst);
        workspace
            .write(
                &path,
                b"new",
                WriteMode::Overwrite {
                    expected: Some(FileRevision::from_bytes(b"old")),
                },
            )
            .await
            .expect("committed despite sync failure");
        assert_eq!(
            std::fs::read(directory.path().join(failpoints::LEAF)).expect("read"),
            b"new"
        );
    }

    #[tokio::test]
    async fn failed_append_rolls_back_and_can_be_retried() {
        let (directory, root) = temporary_root();
        let parent = directory.path().join("append");
        std::fs::create_dir(&parent).expect("directory");
        let disk = parent.join(failpoints::LEAF);
        std::fs::write(&disk, b"old\n").expect("write");
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse(&format!("append/{}", failpoints::LEAF)).expect("path");
        let expected = FileRevision::from_bytes(b"old\n");
        failpoints::APPEND_WRITE.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(
            workspace
                .append_with_options(&path, b"new\n", &expected, WriteOptions::default())
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&disk).expect("read"), b"old\n");
        let revision = workspace
            .append_with_options(&path, b"new\n", &expected, WriteOptions::default())
            .await
            .expect("retry");
        assert_eq!(std::fs::read(&disk).expect("read"), b"old\nnew\n");
        assert_eq!(revision, FileRevision::from_bytes(b"old\nnew\n"));
    }

    #[tokio::test]
    async fn checked_write_revalidates_parent_after_preparation() {
        let (directory, root) = temporary_root();
        let workspace = Workspace::new(root);
        let original = directory.path().join("original");
        let moved = directory.path().join("moved");
        std::fs::create_dir(&original).expect("parent");
        std::fs::write(original.join("canvas"), b"old").expect("file");
        let path = WorkspacePath::parse("original/canvas").expect("path");
        let mode = WriteMode::Overwrite {
            expected: Some(FileRevision::from_bytes(b"old")),
        };
        let cancel = CancellationToken::new();
        let snapshot = workspace.read(&path, &cancel).await.expect("read");
        let prepared = workspace
            .prepare_write(&path, &mode, Some(snapshot.entry_key()))
            .expect("prepare");
        let coordinator_path = workspace
            .root
            .coordinator_path(&prepared.path)
            .expect("coordinator path");
        let permit = workspace
            .coordinator
            .acquire_write(prepared.key.clone(), coordinator_path, &cancel)
            .await
            .expect("permit");
        std::fs::rename(&original, &moved).expect("move parent");
        std::fs::create_dir(&original).expect("replacement parent");
        std::fs::write(original.join("canvas"), b"old").expect("replacement file");
        let result =
            workspace.write_prepared(prepared, b"new".to_vec(), mode, None, permit, cancel);
        assert!(matches!(result, Err(WorkspaceError::Conflict)));
        assert_eq!(
            std::fs::read(original.join("canvas")).expect("read"),
            b"old"
        );
        assert_eq!(std::fs::read(moved.join("canvas")).expect("read"), b"old");
        assert_eq!(std::fs::read_dir(&moved).expect("list").count(), 1);
    }

    #[test]
    fn workspace_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Workspace>();
        assert_send_sync::<WorkspaceRoot>();
        assert_send_sync::<WorkspaceEntryKey>();
        assert_send_sync::<DirectoryManifest>();
        assert_send_sync::<DirectoryManifestEntry>();
        assert_send_sync::<crate::journal::ProjectChange>();
        assert_send_sync::<crate::journal::ProjectWriteBatch>();
        assert_send_sync::<crate::journal::PublishReceipt>();
        assert_send_sync::<crate::journal::RecoveryReport>();
        assert_send_sync::<crate::journal::LocalStateStatus>();
        assert_send_sync::<crate::archive::StagedProject>();
    }

    #[tokio::test]
    async fn snapshot_uses_master_sha256() {
        let (directory, root) = temporary_root();
        std::fs::write(directory.path().join("hello.txt"), b"hello").expect("write");
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse("hello.txt").expect("path");
        let content = workspace
            .read(&path, &CancellationToken::new())
            .await
            .expect("read");
        let (bytes, revision) = content.into_parts();
        assert_eq!(bytes, b"hello");
        assert_eq!(
            revision.as_str(),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[tokio::test]
    async fn range_stops_at_eof() {
        let (directory, root) = temporary_root();
        std::fs::write(directory.path().join("data"), b"abcdef").expect("write");
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse("data").expect("path");
        let cancel = CancellationToken::new();
        assert_eq!(
            workspace
                .read_range(&path, 2..4, &cancel)
                .await
                .expect("range"),
            b"cd"
        );
        assert_eq!(
            workspace
                .read_range(&path, 4..100, &cancel)
                .await
                .expect("range"),
            b"ef"
        );
        let reversed = std::ops::Range { start: 8, end: 2 };
        assert!(
            workspace
                .read_range(&path, reversed, &cancel)
                .await
                .is_err()
        );
        assert_eq!(
            workspace
                .read_range(&path, 8..8, &cancel)
                .await
                .expect("empty"),
            b""
        );
        assert_eq!(
            workspace
                .read_range(&path, 100..200, &cancel)
                .await
                .expect("eof"),
            b""
        );
    }

    #[tokio::test]
    async fn overwriting_a_private_workspace_file_keeps_it_private() {
        let (directory, root) = temporary_root();
        let disk_path = directory.path().join("canvas.json");
        std::fs::write(&disk_path, b"old").expect("old canvas");
        std::fs::set_permissions(&disk_path, std::fs::Permissions::from_mode(0o600))
            .expect("old canvas permissions");
        let workspace = Workspace::new(root);
        workspace
            .write(
                &WorkspacePath::parse("canvas.json").expect("path"),
                b"new",
                WriteMode::Overwrite {
                    expected: Some(FileRevision::from_bytes(b"old")),
                },
            )
            .await
            .expect("write canvas");
        let mode = std::fs::metadata(disk_path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[tokio::test]
    async fn structural_permits_cover_directory_aliases() {
        let (directory, root) = temporary_root();
        std::fs::create_dir(directory.path().join("Assets")).expect("assets");
        std::fs::write(directory.path().join("Assets/canvas.json"), b"canvas").expect("canvas");
        if !directory.path().join("assets").exists() {
            report_case_sensitive_skip("structural_permits_cover_directory_aliases");
            return;
        }
        let workspace = Workspace::new(root);
        let canonical_directory = WorkspacePath::parse("Assets").expect("path");
        let alias_directory = WorkspacePath::parse("assets").expect("path");
        let alias_file = WorkspacePath::parse("assets/canvas.json").expect("path");
        let cancel = CancellationToken::new();
        let prepared = workspace.prepare_read(&alias_file).expect("prepare read");
        let coordinator_path = workspace
            .root
            .coordinator_path(&prepared.path)
            .expect("coordinator path");
        let reader = workspace
            .coordinator
            .acquire_read(prepared.key, coordinator_path, &cancel)
            .await
            .expect("reader");
        assert!(matches!(
            workspace.lock_structure(&[&canonical_directory]),
            Err(WorkspaceError::Busy)
        ));
        drop(reader);
        let structural = workspace
            .lock_structure(&[&alias_directory])
            .expect("structural");
        assert!(matches!(
            workspace.read(&alias_file, &cancel).await,
            Err(WorkspaceError::Busy)
        ));
        drop(structural);
        assert!(workspace.read(&alias_file, &cancel).await.is_ok());
    }

    #[tokio::test]
    async fn alias_spelled_missing_leaf_conflicts() {
        let (directory, root) = temporary_root();
        std::fs::create_dir(directory.path().join("Assets")).expect("assets");
        if !directory.path().join("assets").exists() {
            report_case_sensitive_skip("alias_spelled_missing_leaf_conflicts");
            return;
        }
        let workspace = Workspace::new(root);
        let first = WorkspacePath::parse("Assets/New.txt").expect("path");
        let second = WorkspacePath::parse("assets/new.txt").expect("path");
        let permit = workspace.lock_structure(&[&first]).expect("first permit");
        assert!(matches!(
            workspace.lock_structure(&[&second]),
            Err(WorkspaceError::Busy)
        ));
        drop(permit);
        workspace
            .lock_structure(&[&second])
            .expect("alias permit after release");
    }

    #[tokio::test]
    async fn missing_leaves_in_different_parents_do_not_conflict() {
        let (directory, root) = temporary_root();
        std::fs::create_dir(directory.path().join("Assets")).expect("assets");
        std::fs::create_dir(directory.path().join("Other")).expect("other");
        let workspace = Workspace::new(root);
        let assets = WorkspacePath::parse("Assets/New.txt").expect("path");
        let other = WorkspacePath::parse("Other/New.txt").expect("path");
        let first = workspace.lock_structure(&[&assets]).expect("assets permit");
        let second = workspace.lock_structure(&[&other]).expect("other permit");
        drop((first, second));
    }

    #[tokio::test]
    async fn existing_target_alias_still_resolves_to_disk_spelling() {
        let (directory, root) = temporary_root();
        std::fs::create_dir(directory.path().join("Assets")).expect("assets");
        std::fs::write(directory.path().join("Assets/Existing.txt"), b"value").expect("file");
        if !directory.path().join("assets").exists() {
            report_case_sensitive_skip("existing_target_alias_still_resolves_to_disk_spelling");
            return;
        }
        let workspace = Workspace::new(root);
        let alias = WorkspacePath::parse("assets/existing.txt").expect("path");
        let permit = workspace.lock_structure(&[&alias]).expect("alias permit");
        drop(permit);
        let exact = WorkspacePath::parse("Assets/Existing.txt").expect("path");
        workspace
            .lock_structure(&[&exact])
            .expect("disk spelling permit");
    }

    #[tokio::test]
    async fn alias_key_survives_overwrite() {
        let (directory, root) = temporary_root();
        std::fs::write(directory.path().join("Hello.txt"), b"one").expect("write");
        if !directory.path().join("hello.txt").exists() {
            report_case_sensitive_skip("alias_key_survives_overwrite");
            return;
        }
        let workspace = Workspace::new(root);
        let cancel = CancellationToken::new();
        let alias = WorkspacePath::parse("hello.txt").expect("path");
        let content = workspace.read(&alias, &cancel).await.expect("read");
        let expected = content.entry_key().clone();
        let revision = FileRevision::from_bytes(b"one");
        workspace
            .write(
                &alias,
                b"two",
                WriteMode::Overwrite {
                    expected: Some(revision),
                },
            )
            .await
            .expect("write");
        let content = workspace.read(&alias, &cancel).await.expect("read");
        assert_eq!(content.entry_key(), &expected);
    }

    #[tokio::test]
    async fn external_edit_or_move_conflicts() {
        let (directory, root) = temporary_root();
        std::fs::write(directory.path().join("data"), b"one").expect("write");
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse("data").expect("path");
        let content = workspace
            .read(&path, &CancellationToken::new())
            .await
            .expect("read");
        let revision = content.into_parts().1;
        std::fs::write(directory.path().join("data"), b"two").expect("external");
        let result = workspace
            .write(
                &path,
                b"three",
                WriteMode::Overwrite {
                    expected: Some(revision),
                },
            )
            .await;
        assert!(matches!(result, Err(WorkspaceError::Conflict)));
        std::fs::remove_file(directory.path().join("data")).expect("remove");
        let result = workspace.write(&path, b"three", WriteMode::CreateNew).await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn exclusive_publish_has_one_winner() {
        let (directory, root) = temporary_root();
        let workspace = Workspace::new(root);
        let path = WorkspacePath::parse("winner").expect("path");
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let workspace = workspace.clone();
            let path = path.clone();
            tasks.push(tokio::spawn(async move {
                workspace.write(&path, b"value", WriteMode::CreateNew).await
            }));
        }
        let mut winners = 0;
        for task in tasks {
            if task.await.expect("task").is_ok() {
                winners += 1;
            }
        }
        assert_eq!(winners, 1);
        assert_eq!(
            std::fs::read(directory.path().join("winner")).expect("read"),
            b"value"
        );
    }

    #[tokio::test]
    async fn listing_skips_unrepresentable_entries() {
        let (directory, root) = temporary_root();
        std::fs::write(directory.path().join("ok.txt"), b"ok").expect("write");
        std::os::unix::fs::symlink("ok.txt", directory.path().join("link")).expect("link");
        let workspace = Workspace::new(root);
        let entries = workspace
            .list(&WorkspacePath::parse("").expect("root"))
            .await
            .expect("list");
        let names = entries
            .iter()
            .map(|entry| entry.path().as_str().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["ok.txt".to_owned()]);
    }

    #[test]
    fn listed_read_resolves_entries_changed_after_the_listing() {
        let (directory, root) = temporary_root();
        let entry = directory.path().join("entry");
        std::fs::write(&entry, b"old").expect("write");
        let workspace = Workspace::new(root);
        let (parent, canonical) = workspace
            .resolve_access_directory(&WorkspacePath::root())
            .expect("directory");
        let identities = parent
            .entry_identities(&HashSet::from(["entry".to_owned(), "late".to_owned()]))
            .expect("identities");
        assert_eq!(identities.len(), 1);
        let listing = ReadDirectory {
            parent,
            canonical,
            identities,
        };
        let replacement = directory.path().join("replacement");
        std::fs::write(&replacement, b"new").expect("replacement");
        std::fs::rename(&replacement, &entry).expect("replace");
        std::fs::write(directory.path().join("late"), b"late").expect("late");
        for name in ["entry", "late"] {
            let path = WorkspacePath::parse(name).expect("path");
            let prepared = Workspace::prepare_listed_read(&listing, &path).expect("prepared");
            assert_eq!(prepared.path, path);
            assert_eq!(prepared.key.name, name);
        }
        std::fs::remove_file(&entry).expect("remove");
        std::os::unix::fs::symlink("late", &entry).expect("link");
        assert!(matches!(
            Workspace::prepare_listed_read(
                &listing,
                &WorkspacePath::parse("entry").expect("path")
            ),
            Err(WorkspaceError::Symlink)
        ));
    }

    #[test]
    fn read_limited_rejects_while_streaming() {
        let mut reader = std::io::Cursor::new(vec![7_u8; 32]);
        let mut hasher = Sha256::new();
        let result = read_all_limited(
            &mut reader,
            Some(8),
            None,
            &CancellationToken::new(),
            &mut hasher,
        );
        assert!(matches!(result, Err(WorkspaceError::FileTooLarge)));
    }

    #[test]
    fn source_stability_requires_matching_metadata_and_read_total() {
        let identity = FileIdentity::from_entry_identity(EntryIdentity {
            device: 7,
            inode: 11,
        });
        let metadata = FileMetadata {
            size: 16,
            modified: SystemTime::UNIX_EPOCH,
            identity,
        };
        assert!(source_is_unchanged(&metadata, &metadata.clone(), 16));

        assert!(!source_is_unchanged(&metadata, &metadata.clone(), 15));

        let mut resized = metadata.clone();
        resized.size = 17;
        assert!(!source_is_unchanged(&metadata, &resized, 16));

        let mut rewritten = metadata.clone();
        rewritten.modified = SystemTime::now();
        assert!(!source_is_unchanged(&metadata, &rewritten, 16));

        let replaced = FileMetadata {
            identity: FileIdentity::from_entry_identity(EntryIdentity {
                device: 7,
                inode: 12,
            }),
            ..metadata.clone()
        };
        assert!(!source_is_unchanged(&metadata, &replaced, 16));
    }
}
