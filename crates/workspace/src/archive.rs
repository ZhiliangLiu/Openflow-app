use std::collections::HashMap;
use std::collections::HashSet;
use std::io::Cursor;
use std::io::Read;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

use sha2::Digest;
use sha2::Sha256;
use types::CancellationToken;

use crate::directories::DirectoryIdentity;
use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::files::blocking;
use crate::path::WorkspacePath;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryKind;
use crate::platform::WorkspaceRoot;
use crate::platform::raw_mode;

const DEFAULT_MAX_BYTES: u64 = 512 * 1024 * 1024;
const DEFAULT_MAX_ENTRIES: usize = 20_000;
const ARCHIVE_CHUNK: usize = 64 * 1024;

#[derive(Clone, Copy)]
pub struct ArchiveLimits {
    max_archive_bytes: u64,
    max_unpacked_bytes: u64,
    max_entries: usize,
}

impl ArchiveLimits {
    pub fn new(max_archive_bytes: u64, max_unpacked_bytes: u64, max_entries: usize) -> Self {
        Self {
            max_archive_bytes: max_archive_bytes.min(DEFAULT_MAX_BYTES),
            max_unpacked_bytes: max_unpacked_bytes.min(DEFAULT_MAX_BYTES),
            max_entries: max_entries.min(DEFAULT_MAX_ENTRIES),
        }
    }
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_BYTES, DEFAULT_MAX_BYTES, DEFAULT_MAX_ENTRIES)
    }
}

pub struct StagedProject {
    workspace: Workspace,
    destination: Workspace,
    parent: DirectoryHandle,
    staging_name: String,
    staging_identity: EntryIdentity,
    target: WorkspacePath,
    entry_count: usize,
    finished: bool,
}

impl StagedProject {
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub async fn publish(self, cancel: &CancellationToken) -> Result<(), WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let cancel = cancel.clone();
        blocking("publish project archive", move || {
            self.publish_blocking(&cancel)
        })
        .await
    }

    fn publish_blocking(mut self, cancel: &CancellationToken) -> Result<(), WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        self.destination.ensure_no_committed_record()?;
        let _guard = match self.destination.lock_structure(&[&self.target]) {
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                return Err(WorkspaceError::Conflict);
            }
            result => result?,
        };
        let (parent, target_leaf, _) = match self.destination.resolve_parent(&self.target) {
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => {
                return Err(WorkspaceError::Conflict);
            }
            result => result?,
        };
        if parent.identity() != self.parent.identity() {
            return Err(WorkspaceError::Conflict);
        }
        let info = parent
            .inspect(&self.staging_name)?
            .ok_or(WorkspaceError::Protected)?;
        if info.identity != self.staging_identity {
            return Err(WorkspaceError::Protected);
        }
        if parent.inspect(&target_leaf)?.is_some() {
            return Err(WorkspaceError::AlreadyExists);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let started = Instant::now();
        parent.rename(&self.staging_name, &parent, &target_leaf, false)?;
        if let Err(error) = parent.sync() {
            logging::warn!(
                state = "degraded",
                "error.code" = %error.code(),
                "workspace.staged_project_sync_failed"
            );
        }
        self.finished = true;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        logging::debug!(
            state = "success",
            count = self.entry_count,
            duration_ms,
            "workspace.project_published"
        );
        Ok(())
    }

    pub async fn discard(mut self) -> Result<(), WorkspaceError> {
        self.finished = true;
        blocking("discard staged project", move || {
            let info = self
                .parent
                .inspect(&self.staging_name)?
                .ok_or(WorkspaceError::NotFound)?;
            if info.identity != self.staging_identity {
                return Err(WorkspaceError::Protected);
            }
            self.parent.remove_dir_all(&self.staging_name)?;
            self.parent.sync().inspect_err(|_| {
                logging::warn!(
                    state = "degraded",
                    "error.code" = "workspace.io",
                    "workspace.staged_project_cleanup_sync_failed"
                );
            })?;
            Ok(())
        })
        .await
    }
}

impl Drop for StagedProject {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let Ok(parent) = self.parent.try_clone() else {
            logging::warn!(
                state = "degraded",
                "error.code" = "workspace.io",
                "workspace.staged_project_cleanup_unavailable"
            );
            return;
        };
        let name = self.staging_name.clone();
        let identity = self.staging_identity;
        if let Err(error) = std::thread::Builder::new()
            .name("openflow-staged-project".to_owned())
            .spawn(move || {
                let eligible = matches!(
                    parent.inspect(&name),
                    Ok(Some(info)) if info.identity == identity
                );
                if !eligible {
                    return;
                }
                if let Err(error) = parent.remove_dir_all(&name) {
                    logging::warn!(
                        state = "degraded",
                        "error.code" = %error.code(),
                        "workspace.staged_project_cleanup_failed"
                    );
                }
            })
        {
            logging::warn!(
                state = "degraded",
                "error.code" = "workspace.io",
                "workspace.staged_project_cleanup_thread_unavailable"
            );
            drop(error);
        }
    }
}

pub struct ArchiveTreeInspection {
    identity: DirectoryIdentity,
    entries: Vec<ArchiveTreeEntry>,
}

impl ArchiveTreeInspection {
    pub fn identity(&self) -> &DirectoryIdentity {
        &self.identity
    }

    pub fn entries(&self) -> &[ArchiveTreeEntry] {
        &self.entries
    }
}

pub struct ArchiveTreeEntry {
    path: WorkspacePath,
    sha256: [u8; 32],
    executable: bool,
}

impl ArchiveTreeEntry {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }

    pub fn executable(&self) -> bool {
        self.executable
    }
}

impl Workspace {
    pub async fn stage_project_archive(
        &self,
        archive: &[u8],
        target: &WorkspacePath,
        limits: ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<StagedProject, WorkspaceError> {
        if target.as_str().is_empty() {
            return Err(WorkspaceError::Protected);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        if archive.len() as u64 > limits.max_archive_bytes {
            return Err(WorkspaceError::ArchiveLimit);
        }
        let workspace = self.clone();
        let archive = archive.to_vec();
        let target = target.clone();
        let cancel = cancel.clone();
        blocking("stage project archive", move || {
            stage_archive(&workspace, &archive, &target, limits, &cancel, None)
        })
        .await
    }

    pub async fn stage_executable_archive(
        &self,
        archive: &[u8],
        target: &WorkspacePath,
        limits: ArchiveLimits,
        executable_entries: &[WorkspacePath],
        cancel: &CancellationToken,
    ) -> Result<StagedProject, WorkspaceError> {
        #[cfg(not(unix))]
        {
            let _ = (archive, target, limits, executable_entries, cancel);
            return Err(WorkspaceError::UnsupportedFilesystem);
        }
        #[cfg(unix)]
        {
            if target.as_str().is_empty() {
                return Err(WorkspaceError::Protected);
            }
            let executable = ExecutableEntrySet::new(executable_entries)?;
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            if archive.len() as u64 > limits.max_archive_bytes {
                return Err(WorkspaceError::ArchiveLimit);
            }
            let workspace = self.clone();
            let archive = archive.to_vec();
            let target = target.clone();
            let cancel = cancel.clone();
            blocking("stage executable archive", move || {
                stage_archive(
                    &workspace,
                    &archive,
                    &target,
                    limits,
                    &cancel,
                    Some(&executable),
                )
            })
            .await
        }
    }

    pub async fn inspect_executable_archive(
        &self,
        target: &WorkspacePath,
        limits: ArchiveLimits,
        executable_entries: &[WorkspacePath],
        cancel: &CancellationToken,
    ) -> Result<ArchiveTreeInspection, WorkspaceError> {
        #[cfg(not(unix))]
        {
            let _ = (target, limits, executable_entries, cancel);
            return Err(WorkspaceError::UnsupportedFilesystem);
        }
        #[cfg(unix)]
        {
            if target.as_str().is_empty() {
                return Err(WorkspaceError::Protected);
            }
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let executable_entries = executable_entries
                .iter()
                .map(|entry| entry.as_str().to_owned())
                .collect::<HashSet<_>>();
            let workspace = self.clone();
            let requested = target.clone();
            let cancel = cancel.clone();
            blocking("inspect executable archive", move || {
                inspect_archive(&workspace, &requested, limits, &executable_entries, &cancel)
            })
            .await
        }
    }
}

struct ExecutableEntrySet {
    exact: HashSet<String>,
}

impl ExecutableEntrySet {
    fn new(entries: &[WorkspacePath]) -> Result<Self, WorkspaceError> {
        let mut exact = HashSet::new();
        let mut folded = HashSet::new();
        for entry in entries {
            if entry.as_str().is_empty() || !folded.insert(entry.as_str().to_lowercase()) {
                return Err(WorkspaceError::InvalidPath);
            }
            exact.insert(entry.as_str().to_owned());
        }
        Ok(Self { exact })
    }

    fn contains(&self, path: &WorkspacePath) -> bool {
        self.exact.contains(path.as_str())
    }
}

fn set_directory_mode(handle: &DirectoryHandle, mode: u16) -> Result<(), WorkspaceError> {
    handle.set_mode(mode)
}

fn set_file_mode(file: &std::fs::File, mode: u16) -> Result<(), WorkspaceError> {
    rustix::fs::fchmod(file, raw_mode(mode))
        .map_err(|error| WorkspaceError::io("set archive file permissions", None, error.into()))
}

fn directory_is_owner_only(handle: &DirectoryHandle) -> Result<bool, WorkspaceError> {
    let metadata = rustix::fs::fstat(handle)
        .map_err(|error| WorkspaceError::io("read directory metadata", None, error.into()))?;
    Ok(metadata.st_mode & 0o7777 == 0o700)
}

struct TreeInspection<'a> {
    limits: ArchiveLimits,
    executable_entries: &'a HashSet<String>,
    entries: Vec<ArchiveTreeEntry>,
    visited: usize,
    bytes: u64,
}

impl<'a> TreeInspection<'a> {
    fn new(limits: ArchiveLimits, executable_entries: &'a HashSet<String>) -> Self {
        Self {
            limits,
            executable_entries,
            entries: Vec::new(),
            visited: 0,
            bytes: 0,
        }
    }

    fn walk(
        &mut self,
        directory: &DirectoryHandle,
        parent: &WorkspacePath,
        pending: &mut Vec<(DirectoryHandle, WorkspacePath)>,
        cancel: &CancellationToken,
    ) -> Result<(), WorkspaceError> {
        for entry in directory.entries()? {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let entry =
                entry.map_err(|error| WorkspaceError::io("list archive tree", None, error))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(WorkspaceError::InvalidArchive);
            };
            let path = parent
                .join(name)
                .map_err(|_| WorkspaceError::InvalidArchive)?;
            let file_type = entry
                .file_type()
                .map_err(|error| WorkspaceError::io("read archive entry type", None, error))?;
            self.visited = self.visited.saturating_add(1);
            if self.visited > self.limits.max_entries {
                return Err(WorkspaceError::ArchiveLimit);
            }
            if file_type.is_symlink() {
                return Err(WorkspaceError::Symlink);
            }
            if file_type.is_dir() {
                let child = directory.open_dir(name)?;
                if !directory_is_owner_only(&child)? {
                    return Err(WorkspaceError::UnsupportedEntry);
                }
                pending.push((child, path));
            } else if file_type.is_file() {
                let file = directory.open_regular_file(name)?;
                let executable = self.executable_entries.contains(path.as_str());
                let sha256 = self.hash_file(file, executable, cancel)?;
                self.entries.push(ArchiveTreeEntry {
                    path,
                    sha256,
                    executable,
                });
            } else {
                return Err(WorkspaceError::UnsupportedEntry);
            }
        }
        Ok(())
    }

    fn hash_file(
        &mut self,
        mut file: std::fs::File,
        executable: bool,
        cancel: &CancellationToken,
    ) -> Result<[u8; 32], WorkspaceError> {
        let metadata = file
            .metadata()
            .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
        let mode = metadata.permissions().mode() & 0o7777;
        let expected_mode = if executable { 0o700 } else { 0o600 };
        if mode != expected_mode {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if self.bytes.saturating_add(metadata.len()) > self.limits.max_unpacked_bytes {
            return Err(WorkspaceError::ArchiveLimit);
        }
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; ARCHIVE_CHUNK];
        loop {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let read = file
                .read(&mut buffer)
                .map_err(|error| WorkspaceError::io("read archive file", None, error))?;
            if read == 0 {
                break;
            }
            self.bytes = self.bytes.saturating_add(read as u64);
            if self.bytes > self.limits.max_unpacked_bytes {
                return Err(WorkspaceError::ArchiveLimit);
            }
            hasher.update(&buffer[..read]);
        }
        Ok(hasher.finalize().into())
    }

    fn finish(self, identity: DirectoryIdentity) -> ArchiveTreeInspection {
        let mut entries = self.entries;
        entries.sort_by(|left, right| left.path.as_str().cmp(right.path.as_str()));
        ArchiveTreeInspection { identity, entries }
    }
}

fn inspect_archive(
    workspace: &Workspace,
    target: &WorkspacePath,
    limits: ArchiveLimits,
    executable_entries: &HashSet<String>,
    cancel: &CancellationToken,
) -> Result<ArchiveTreeInspection, WorkspaceError> {
    let root = workspace.resolve_directory(target)?;
    if !directory_is_owner_only(&root)? {
        return Err(WorkspaceError::UnsupportedEntry);
    }
    let identity = crate::platform::directory_identity(&root);
    let mut inspection = TreeInspection::new(limits, executable_entries);
    let mut pending = vec![(root, WorkspacePath::root())];
    while let Some((directory, parent)) = pending.pop() {
        inspection.walk(&directory, &parent, &mut pending, cancel)?;
    }
    match workspace.resolve_directory(target) {
        Ok(current) if crate::platform::directory_identity(&current) == identity => {}
        Ok(_) | Err(WorkspaceError::NotFound) => return Err(WorkspaceError::Conflict),
        Err(error) => return Err(error),
    }
    Ok(inspection.finish(identity))
}

fn stage_archive(
    workspace: &Workspace,
    archive: &[u8],
    target: &WorkspacePath,
    limits: ArchiveLimits,
    cancel: &CancellationToken,
    executable: Option<&ExecutableEntrySet>,
) -> Result<StagedProject, WorkspaceError> {
    if target.as_str().is_empty() || is_openflow_entry(target) {
        return Err(WorkspaceError::Protected);
    }
    if archive.len() as u64 > limits.max_archive_bytes {
        return Err(WorkspaceError::ArchiveLimit);
    }
    let mut zip =
        zip::ZipArchive::new(Cursor::new(archive)).map_err(|_| WorkspaceError::InvalidArchive)?;
    if zip.len() > limits.max_entries {
        return Err(WorkspaceError::ArchiveLimit);
    }
    zip.validate_header_consistency()
        .map_err(|_| WorkspaceError::InvalidArchive)?;
    if cancel.is_cancelled() {
        return Err(WorkspaceError::Cancelled);
    }
    let (parent, target_leaf, _) = workspace.resolve_parent(target)?;
    workspace.ensure_no_committed_record()?;
    if parent.inspect(&target_leaf)?.is_some() {
        return Err(WorkspaceError::AlreadyExists);
    }
    let staging_name = format!(".openflow-{}.stage", uuid::Uuid::new_v4());
    if executable.is_some() {
        parent.create_dir_mode(&staging_name, 0o700)?;
    } else {
        parent.create_dir(&staging_name)?;
    }
    let staging = match parent.open_dir(&staging_name) {
        Ok(staging) => staging,
        Err(error) => {
            if let Err(cleanup_error) = parent.remove_dir_all(&staging_name) {
                logging::warn!(
                    state = "degraded",
                    "error.code" = %cleanup_error.code(),
                    "workspace.staged_project_cleanup_failed"
                );
            }
            return Err(error);
        }
    };
    let staging_identity = staging.identity();
    if executable.is_some()
        && let Err(error) = set_directory_mode(&staging, 0o700)
    {
        cleanup_staging(&parent, &staging_name, staging_identity);
        return Err(error);
    }
    let started = Instant::now();
    let entry_count = zip.len();
    let bytes = match extract_archive(&mut zip, &staging, limits, cancel, executable) {
        Ok(bytes) => bytes,
        Err(error) => {
            cleanup_staging(&parent, &staging_name, staging_identity);
            return Err(error);
        }
    };
    if let Err(error) = staging.sync() {
        cleanup_staging(&parent, &staging_name, staging_identity);
        return Err(error);
    }
    let parent_path = target.parent().ok_or(WorkspaceError::Protected)?;
    let mut staging_path = workspace.root().path().to_path_buf();
    for segment in parent_path.segments() {
        staging_path.push(segment);
    }
    staging_path.push(&staging_name);
    let staging_root = WorkspaceRoot::from_handle(
        staging,
        staging_path,
        crate::access::coordinator_for(staging_identity),
        None,
    );
    let staged_workspace = Workspace::new(staging_root);
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    if executable.is_some() {
        logging::info!(
            state = "success",
            entries = entry_count,
            bytes,
            duration_ms,
            "workspace.executable_archive_staged"
        );
    } else {
        logging::debug!(
            state = "success",
            count = entry_count,
            duration_ms,
            "workspace.project_archive_staged"
        );
    }
    Ok(StagedProject {
        workspace: staged_workspace,
        destination: workspace.clone(),
        parent,
        staging_name,
        staging_identity,
        target: target.clone(),
        entry_count,
        finished: false,
    })
}

fn is_openflow_entry(path: &WorkspacePath) -> bool {
    path.segments()
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case(".openflow"))
}

fn extract_archive(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    staging: &DirectoryHandle,
    limits: ArchiveLimits,
    cancel: &CancellationToken,
    executable: Option<&ExecutableEntrySet>,
) -> Result<u64, WorkspaceError> {
    let mut files = HashSet::new();
    let mut explicit_dirs = HashSet::new();
    let mut implicit_dirs = HashSet::new();
    let mut folded_names = HashMap::new();
    let mut unpacked = 0_u64;
    let directory_mode = executable.map(|_| 0o700_u16);
    for index in 0..zip.len() {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let mut entry = zip
            .by_index(index)
            .map_err(|_| WorkspaceError::InvalidArchive)?;
        if entry.encrypted() {
            return Err(WorkspaceError::InvalidArchive);
        }
        let name = entry
            .name()
            .map_err(|_| WorkspaceError::InvalidArchive)?
            .into_owned();
        if entry.is_symlink() {
            if let Ok(path) = WorkspacePath::parse(name.strip_suffix('/').unwrap_or(&name))
                && executable.is_some_and(|entries| entries.contains(&path))
            {
                return Err(WorkspaceError::UnsupportedEntry);
            }
            return Err(WorkspaceError::InvalidArchive);
        }
        if entry.is_dir() {
            if entry.size() != 0 {
                return Err(WorkspaceError::InvalidArchive);
            }
            let name = name.strip_suffix('/').unwrap_or(&name);
            let path = WorkspacePath::parse(name).map_err(|_| WorkspaceError::InvalidArchive)?;
            if path.as_str().is_empty()
                || is_openflow_entry(&path)
                || files.contains(path.as_str())
                || explicit_dirs.contains(path.as_str())
            {
                return Err(WorkspaceError::InvalidArchive);
            }
            if executable.is_some() {
                let folded = path.as_str().to_lowercase();
                if let Some(existing) = folded_names.get(&folded) {
                    if existing != path.as_str() || !implicit_dirs.contains(path.as_str()) {
                        return Err(WorkspaceError::InvalidArchive);
                    }
                } else {
                    folded_names.insert(folded, path.as_str().to_owned());
                }
            }
            register_parents(
                &path,
                &files,
                &mut implicit_dirs,
                executable.is_some().then_some(&mut folded_names),
            )?;
            let directory = ensure_directory(staging, &path, directory_mode)?;
            if let Some(leaf) = path.leaf() {
                let parent_path = path.parent().ok_or(WorkspaceError::InvalidArchive)?;
                let parent = ensure_directory(staging, &parent_path, directory_mode)?;
                let actual = parent
                    .actual_name_for_identity(leaf, directory.identity())
                    .map_err(|_| WorkspaceError::InvalidArchive)?;
                if actual != leaf {
                    return Err(WorkspaceError::InvalidArchive);
                }
            }
            explicit_dirs.insert(path.as_str().to_owned());
            implicit_dirs.remove(path.as_str());
            continue;
        }
        if !entry.is_file() {
            return Err(WorkspaceError::InvalidArchive);
        }
        if let Some(mode) = entry.unix_mode() {
            let file_type = mode & 0o170000;
            if file_type != 0 && file_type != 0o100000 {
                return Err(WorkspaceError::InvalidArchive);
            }
        }
        let path = WorkspacePath::parse(&name).map_err(|_| WorkspaceError::InvalidArchive)?;
        if is_openflow_entry(&path)
            || files.contains(path.as_str())
            || explicit_dirs.contains(path.as_str())
            || implicit_dirs.contains(path.as_str())
        {
            return Err(WorkspaceError::InvalidArchive);
        }
        if executable.is_some() {
            let folded = path.as_str().to_lowercase();
            if folded_names.contains_key(&folded) {
                return Err(WorkspaceError::InvalidArchive);
            }
            folded_names.insert(folded, path.as_str().to_owned());
        }
        register_parents(
            &path,
            &files,
            &mut implicit_dirs,
            executable.is_some().then_some(&mut folded_names),
        )?;
        let leaf = path.leaf().ok_or(WorkspaceError::InvalidArchive)?;
        let parent_path = path.parent().ok_or(WorkspaceError::InvalidArchive)?;
        let directory = ensure_directory(staging, &parent_path, directory_mode)?;
        let declared = entry.size();
        if unpacked.saturating_add(declared) > limits.max_unpacked_bytes {
            return Err(WorkspaceError::ArchiveLimit);
        }
        let mode: u16 = match executable {
            Some(entries) if entries.contains(&path) => 0o700,
            Some(_) | None => 0o600,
        };
        let mut target = match directory.create_temp_file(leaf, u32::from(mode)) {
            Ok(file) => file,
            Err(WorkspaceError::AlreadyExists) => return Err(WorkspaceError::InvalidArchive),
            Err(error) => return Err(error),
        };
        if executable.is_some() {
            set_file_mode(&target, mode)?;
        }
        let mut buffer = [0_u8; ARCHIVE_CHUNK];
        let mut actual = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let read = entry
                .read(&mut buffer)
                .map_err(|_| WorkspaceError::InvalidArchive)?;
            if read == 0 {
                break;
            }
            actual = actual.saturating_add(read as u64);
            unpacked = unpacked.saturating_add(read as u64);
            if unpacked > limits.max_unpacked_bytes {
                return Err(WorkspaceError::ArchiveLimit);
            }
            target
                .write_all(&buffer[..read])
                .map_err(|error| WorkspaceError::io("write staged archive", None, error))?;
        }
        if actual != declared {
            return Err(WorkspaceError::InvalidArchive);
        }
        target
            .sync_all()
            .map_err(|error| WorkspaceError::io("sync staged archive", None, error))?;
        drop(target);
        files.insert(path.as_str().to_owned());
    }
    if let Some(entries) = executable {
        for entry in &entries.exact {
            if files.contains(entry) {
                continue;
            }
            if explicit_dirs.contains(entry) || implicit_dirs.contains(entry) {
                return Err(WorkspaceError::UnsupportedEntry);
            }
            return Err(WorkspaceError::InvalidPath);
        }
    }
    Ok(unpacked)
}

fn register_parents(
    path: &WorkspacePath,
    files: &HashSet<String>,
    implicit_dirs: &mut HashSet<String>,
    mut folded_names: Option<&mut HashMap<String, String>>,
) -> Result<(), WorkspaceError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if parent.as_str().is_empty() {
        return Ok(());
    }
    let mut prefix = String::new();
    for segment in parent.segments() {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        if files.contains(&prefix) {
            return Err(WorkspaceError::InvalidArchive);
        }
        if let Some(folded_names) = folded_names.as_deref_mut() {
            let folded = prefix.to_lowercase();
            if let Some(existing) = folded_names.get(&folded) {
                if existing != &prefix || files.contains(existing) {
                    return Err(WorkspaceError::InvalidArchive);
                }
            } else {
                folded_names.insert(folded, prefix.clone());
            }
        }
        implicit_dirs.insert(prefix.clone());
    }
    Ok(())
}

fn ensure_directory(
    base: &DirectoryHandle,
    path: &WorkspacePath,
    mode: Option<u16>,
) -> Result<DirectoryHandle, WorkspaceError> {
    let mut handle = base.try_clone()?;
    for segment in path.segments() {
        let child = match handle.inspect(segment)? {
            Some(info) if info.kind == EntryKind::Directory => handle.open_dir(segment)?,
            Some(_) => return Err(WorkspaceError::InvalidArchive),
            None => {
                let created = match mode {
                    Some(mode) => handle.create_dir_mode(segment, mode),
                    None => handle.create_dir(segment),
                };
                match created {
                    Ok(()) => {}
                    Err(WorkspaceError::AlreadyExists) => {
                        return Err(WorkspaceError::InvalidArchive);
                    }
                    Err(error) => return Err(error),
                }
                handle.open_dir(segment)?
            }
        };
        if let Some(mode) = mode {
            set_directory_mode(&child, mode)?;
        }
        handle = child;
    }
    Ok(handle)
}

fn cleanup_staging(parent: &DirectoryHandle, name: &str, identity: EntryIdentity) {
    let eligible = matches!(
        parent.inspect(name),
        Ok(Some(info)) if info.identity == identity
    );
    if !eligible {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.staged_project_cleanup_skipped"
        );
        return;
    }
    if let Err(error) = parent.remove_dir_all(name) {
        logging::warn!(
            state = "degraded",
            "error.code" = %error.code(),
            "workspace.staged_project_cleanup_failed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::WorkspaceRoot;

    fn workspace() -> (tempfile::TempDir, Workspace) {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        (directory, Workspace::new(root))
    }

    fn archive() -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.add_directory("assets/", options).expect("directory");
        writer.start_file("canvas.json", options).expect("file");
        writer
            .write_all(b"{\"openflowCanvas\":true}")
            .expect("write");
        writer
            .start_file("assets/image.bin", options)
            .expect("file");
        writer.write_all(b"image").expect("write");
        writer.finish().expect("finish").into_inner()
    }

    #[tokio::test]
    async fn legacy_archive_is_published_as_a_complete_tree() {
        let (directory, workspace) = workspace();
        let target = WorkspacePath::parse("project").expect("path");
        let staged = workspace
            .stage_project_archive(
                &archive(),
                &target,
                ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .await
            .expect("stage");
        let staged_workspace = staged.workspace().clone();
        let entries = staged_workspace
            .list(&WorkspacePath::parse("").expect("root"))
            .await
            .expect("list");
        assert_eq!(entries.len(), 2);
        staged
            .publish(&CancellationToken::new())
            .await
            .expect("publish");
        assert_eq!(
            std::fs::read(directory.path().join("project/canvas.json")).expect("read"),
            b"{\"openflowCanvas\":true}"
        );
        assert_eq!(
            std::fs::read(directory.path().join("project/assets/image.bin")).expect("read"),
            b"image"
        );
    }

    #[tokio::test]
    async fn archive_rejects_traversal_links_and_alias_collisions() {
        let (_directory, workspace) = workspace();
        let target = WorkspacePath::parse("project").expect("path");
        for name in ["../escape", "/absolute", "a/../../escape", "CON"] {
            let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .expect("file");
            writer.write_all(b"bad").expect("write");
            let bytes = writer.finish().expect("finish").into_inner();
            assert!(
                workspace
                    .stage_project_archive(
                        &bytes,
                        &target,
                        ArchiveLimits::default(),
                        &CancellationToken::new()
                    )
                    .await
                    .is_err(),
                "accepted {name}"
            );
        }
    }

    #[tokio::test]
    async fn archive_counts_actual_bytes() {
        let (_directory, workspace) = workspace();
        let target = WorkspacePath::parse("project").expect("path");
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("big.bin", zip::write::SimpleFileOptions::default())
            .expect("file");
        writer.write_all(&vec![0_u8; 4096]).expect("write");
        let bytes = writer.finish().expect("finish").into_inner();
        let result = workspace
            .stage_project_archive(
                &bytes,
                &target,
                ArchiveLimits::new(1024 * 1024, 1024, 100),
                &CancellationToken::new(),
            )
            .await;
        match result {
            Err(WorkspaceError::ArchiveLimit) => {}
            Err(error) => panic!("unexpected archive error: {error:?}"),
            Ok(_) => panic!("archive unexpectedly staged"),
        }
    }

    #[tokio::test]
    async fn discard_cancel_and_conflict_keep_target_intact() {
        let (directory, workspace) = workspace();
        let target = WorkspacePath::parse("project").expect("path");
        let staged = workspace
            .stage_project_archive(
                &archive(),
                &target,
                ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .await
            .expect("stage");
        std::fs::create_dir(directory.path().join("project")).expect("target");
        std::fs::write(directory.path().join("project/keep"), b"keep").expect("write");
        assert!(matches!(
            staged.publish(&CancellationToken::new()).await,
            Err(WorkspaceError::AlreadyExists)
        ));
        assert_eq!(
            std::fs::read(directory.path().join("project/keep")).expect("read"),
            b"keep"
        );
        let other = WorkspacePath::parse("other").expect("path");
        let staged = workspace
            .stage_project_archive(
                &archive(),
                &other,
                ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .await
            .expect("stage");
        staged.discard().await.expect("discard");
        assert_eq!(
            std::fs::read(directory.path().join("project/keep")).expect("read"),
            b"keep"
        );
    }
}
