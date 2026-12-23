use std::io;
use std::io::Read;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use rustix::fs::Mode;
use rustix::fs::OFlags;
use sha2::Digest;
use sha2::Sha256;
use types::CancellationToken;
use uuid::Uuid;

use crate::directories::DirectoryIdentity;
use crate::error::WorkspaceError;
use crate::files::FileInfo;
use crate::files::FileRevision;
use crate::files::Workspace;
use crate::files::blocking;
use crate::files::file_info;
use crate::journal::OPENFLOW_DIRECTORY;
use crate::journal::is_journal_path;
use crate::path::WorkspacePath;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryInfo;
use crate::platform::EntryKind;
use crate::platform::WorkspaceEntryKey;
use crate::platform::entry_identity;

const MAX_IMPORT_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_TRUSTED_IMPORT_BYTES: u64 = 512 * 1024 * 1024;
const COPY_CHUNK: usize = 64 * 1024;

pub(crate) fn is_temporary_name(name: &str) -> bool {
    let candidate = name
        .strip_prefix(".openflow-")
        .and_then(|rest| {
            rest.strip_suffix(".tmp")
                .or_else(|| rest.strip_suffix(".stage"))
        })
        .or_else(|| {
            name.strip_prefix(".write-")
                .and_then(|rest| rest.strip_suffix(".tmp"))
        });
    let Some(candidate) = candidate else {
        return false;
    };
    Uuid::parse_str(candidate).is_ok_and(|uuid| uuid.hyphenated().to_string() == candidate)
}

pub struct DeletionTarget {
    workspace: Workspace,
    path: WorkspacePath,
    identity: EntryIdentity,
    pinned_entry: Option<std::fs::File>,
    recursive: bool,
}

impl DeletionTarget {
    pub fn confirmed_by_user(self) -> DeletionApproval {
        DeletionApproval {
            workspace: self.workspace,
            path: self.path,
            identity: self.identity,
            pinned_entry: self.pinned_entry,
            recursive: self.recursive,
        }
    }
}

pub struct DeletionApproval {
    workspace: Workspace,
    path: WorkspacePath,
    identity: EntryIdentity,
    pinned_entry: Option<std::fs::File>,
    recursive: bool,
}

#[derive(Clone, Debug)]
pub struct ImportedFile {
    info: FileInfo,
    revision: FileRevision,
}

impl ImportedFile {
    pub fn info(&self) -> &FileInfo {
        &self.info
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn into_info(self) -> FileInfo {
        self.info
    }
}

impl Workspace {
    pub async fn create_directory(&self, path: &WorkspacePath) -> Result<(), WorkspaceError> {
        if path.as_str().is_empty()
            || is_journal_path(path)
            || path.as_str().eq_ignore_ascii_case(OPENFLOW_DIRECTORY)
        {
            return Err(WorkspaceError::Protected);
        }
        let workspace = self.clone();
        let requested = path.clone();
        blocking("create directory", move || {
            workspace.ensure_no_committed_record()?;
            let _guard = workspace.lock_structure(&[&requested])?;
            let started = Instant::now();
            let mut handle = workspace.root().handle().try_clone()?;
            for segment in requested.segments() {
                match handle.inspect(segment)? {
                    Some(info) if info.kind == EntryKind::Directory => {
                        handle = handle.open_dir(segment)?;
                    }
                    Some(_) => return Err(WorkspaceError::AlreadyExists),
                    None => {
                        handle.create_dir(segment)?;
                        handle = handle.open_dir(segment)?;
                    }
                }
            }
            handle.sync()?;
            log_operation(&started, "create directory");
            Ok(())
        })
        .await
    }

    pub async fn copy(
        &self,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), WorkspaceError> {
        if from.as_str().is_empty()
            || to.as_str().is_empty()
            || is_journal_path(from)
            || is_openflow_root(to)
        {
            return Err(WorkspaceError::Protected);
        }
        if from == to || from.is_ancestor_or_equal(to) {
            return Err(WorkspaceError::Protected);
        }
        let workspace = self.clone();
        let source_path = from.clone();
        let target_path = to.clone();
        blocking("copy", move || {
            workspace.ensure_no_committed_record()?;
            let _guard = workspace.lock_structure(&[&source_path, &target_path])?;
            let started = Instant::now();
            let (source_parent, source_leaf, source_parent_path) =
                workspace.resolve_access_parent(&source_path)?;
            ensure_not_journal_ancestor(&source_parent, &source_leaf, &source_parent_path)?;
            let source_info = source_parent
                .inspect(&source_leaf)?
                .ok_or(WorkspaceError::NotFound)?;
            let source_directory = match source_info.kind {
                EntryKind::File => None,
                EntryKind::Directory => Some(source_parent.open_dir(&source_leaf)?),
            };
            let (target_parent, target_leaf) = match &source_directory {
                Some(source) => resolve_directory_copy_target(&workspace, &target_path, source)?,
                None => {
                    let (parent, leaf, _) = workspace.resolve_access_parent(&target_path)?;
                    (parent, leaf)
                }
            };
            if target_parent.inspect(&target_leaf)?.is_some() {
                return Err(WorkspaceError::AlreadyExists);
            }
            match source_directory {
                None => {
                    copy_file(&source_parent, &source_leaf, &target_parent, &target_leaf).map_err(
                        |error| WorkspaceError::CopyIncomplete {
                            target: target_path.clone(),
                            source: Box::new(error),
                        },
                    )?;
                }
                Some(source_directory) => {
                    target_parent.create_dir(&target_leaf).map_err(|error| {
                        WorkspaceError::CopyIncomplete {
                            target: target_path.clone(),
                            source: Box::new(error),
                        }
                    })?;
                    let target_directory =
                        target_parent.open_dir(&target_leaf).map_err(|error| {
                            WorkspaceError::CopyIncomplete {
                                target: target_path.clone(),
                                source: Box::new(error),
                            }
                        })?;
                    copy_directory(&source_directory, &target_directory).map_err(|error| {
                        WorkspaceError::CopyIncomplete {
                            target: target_path.clone(),
                            source: Box::new(error),
                        }
                    })?;
                }
            }
            sync_or_warn(&target_parent);
            log_operation(&started, "copy");
            Ok(())
        })
        .await
    }

    pub async fn rename(
        &self,
        from: &WorkspacePath,
        to: &WorkspacePath,
    ) -> Result<(), WorkspaceError> {
        if from.as_str().is_empty()
            || to.as_str().is_empty()
            || is_journal_path(from)
            || is_openflow_root(to)
        {
            return Err(WorkspaceError::Protected);
        }
        if from == to {
            return Ok(());
        }
        if from.is_ancestor_or_equal(to) {
            return Err(WorkspaceError::Protected);
        }
        let workspace = self.clone();
        let source_path = from.clone();
        let target_path = to.clone();
        blocking("rename", move || {
            workspace.ensure_no_committed_record()?;
            let _guard = workspace.lock_structure(&[&source_path, &target_path])?;
            let started = Instant::now();
            let (source_parent, source_leaf, source_parent_path) =
                workspace.resolve_access_parent(&source_path)?;
            ensure_not_journal_ancestor(&source_parent, &source_leaf, &source_parent_path)?;
            let source_info = source_parent
                .inspect(&source_leaf)?
                .ok_or(WorkspaceError::NotFound)?;
            let (target_parent, target_leaf, _) = workspace.resolve_access_parent(&target_path)?;
            let target_info = target_parent.inspect(&target_leaf)?;
            let same_entry = if let Some(target) = &target_info
                && source_parent.identity() == target_parent.identity()
                && target.identity == source_info.identity
            {
                match source_info.kind {
                    EntryKind::File => {
                        let source_file = source_parent.open_regular_file(&source_leaf)?;
                        let target_file = target_parent.open_regular_file(&target_leaf)?;
                        let source_name = source_parent.resolve_actual_name(
                            &source_leaf,
                            entry_identity(&source_file)?,
                            || {
                                let file = source_parent.open_regular_file(&source_leaf)?;
                                entry_identity(&file)
                            },
                        )?;
                        let target_name = target_parent.resolve_actual_name(
                            &target_leaf,
                            entry_identity(&target_file)?,
                            || {
                                let file = target_parent.open_regular_file(&target_leaf)?;
                                entry_identity(&file)
                            },
                        )?;
                        source_name == target_name
                    }
                    EntryKind::Directory => true,
                }
            } else {
                false
            };
            if target_info.is_some() && !same_entry {
                return Err(WorkspaceError::AlreadyExists);
            }
            if source_parent.identity().device == target_parent.identity().device {
                source_parent.rename(&source_leaf, &target_parent, &target_leaf, same_entry)?;
            } else {
                if source_info.kind == EntryKind::Directory {
                    return Err(WorkspaceError::UnsupportedFilesystem);
                }
                copy_file(&source_parent, &source_leaf, &target_parent, &target_leaf)?;
                let target_published = target_parent
                    .inspect(&target_leaf)?
                    .ok_or(WorkspaceError::Protected)?;
                let source_current = source_parent
                    .inspect(&source_leaf)?
                    .ok_or(WorkspaceError::Protected)?;
                if source_current.identity != source_info.identity {
                    rollback_target(&target_parent, &target_leaf, target_published.identity);
                    return Err(WorkspaceError::Protected);
                }
                if let Err(error) = source_parent.remove_file(&source_leaf) {
                    rollback_target(&target_parent, &target_leaf, target_published.identity);
                    return Err(error);
                }
            }
            sync_or_warn(&source_parent);
            sync_or_warn(&target_parent);
            log_operation(&started, "rename");
            Ok(())
        })
        .await
    }

    pub async fn prepare_deletion(
        &self,
        target: &WorkspacePath,
        recursive: bool,
    ) -> Result<DeletionTarget, WorkspaceError> {
        if target.as_str().is_empty() || is_journal_path(target) {
            return Err(WorkspaceError::Protected);
        }
        let workspace = self.clone();
        let requested = target.clone();
        blocking("prepare deletion", move || {
            let (parent, leaf, parent_path) = workspace.resolve_access_parent(&requested)?;
            ensure_not_journal_ancestor(&parent, &leaf, &parent_path)?;
            let info = parent.inspect(&leaf)?.ok_or(WorkspaceError::NotFound)?;
            let pinned_entry = parent.pin_entry(&leaf, info.identity)?;
            Ok(DeletionTarget {
                workspace,
                path: requested,
                identity: info.identity,
                pinned_entry,
                recursive,
            })
        })
        .await
    }

    pub async fn remove(&self, approval: DeletionApproval) -> Result<(), WorkspaceError> {
        let DeletionApproval {
            workspace,
            path,
            identity,
            pinned_entry,
            recursive,
        } = approval;
        if !workspace.root().same_directory(self.root()) {
            return Err(WorkspaceError::Protected);
        }
        blocking("remove", move || {
            workspace.ensure_no_committed_record()?;
            let _guard = workspace.lock_structure(&[&path])?;
            let started = Instant::now();
            let (parent, leaf, parent_path) = workspace.resolve_access_parent(&path)?;
            ensure_not_journal_ancestor(&parent, &leaf, &parent_path)?;
            let info = check_deletion_identity(&parent, &leaf, identity)?;
            match info.kind {
                EntryKind::File => {
                    check_deletion_identity(&parent, &leaf, identity)?;
                    parent.remove_file(&leaf)?;
                }
                EntryKind::Directory => {
                    let directory = open_deletion_directory(&parent, &leaf, identity)?;
                    if recursive {
                        let entries = verify_deletion_tree(&directory)?;
                        remove_verified_tree(&parent, &leaf, &directory, entries)?;
                    } else {
                        let mut entries = directory.entries()?;
                        if entries.next().is_some() {
                            return Err(WorkspaceError::Io {
                                operation: "remove directory",
                                path: None,
                                source: io::Error::from(io::ErrorKind::DirectoryNotEmpty),
                            });
                        }
                        check_deletion_identity(&parent, &leaf, identity)?;
                        parent.remove_dir(&leaf)?;
                    }
                }
            }
            drop(pinned_entry);
            sync_or_warn(&parent);
            log_operation(&started, "remove");
            Ok(())
        })
        .await
    }

    pub async fn import_external(
        &self,
        source: &Path,
        target: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<FileInfo, WorkspaceError> {
        Ok(self
            .import_external_with_revision(source, target, cancel)
            .await?
            .into_info())
    }

    pub async fn import_external_with_revision(
        &self,
        source: &Path,
        target: &WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<ImportedFile, WorkspaceError> {
        self.import_external_with_limit(source, target, MAX_IMPORT_BYTES, cancel)
            .await
    }

    pub async fn import_external_with_limit(
        &self,
        source: &Path,
        target: &WorkspacePath,
        max_bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<ImportedFile, WorkspaceError> {
        if max_bytes == 0 || max_bytes > MAX_TRUSTED_IMPORT_BYTES {
            return Err(WorkspaceError::FileTooLarge);
        }
        if target.as_str().is_empty() {
            return Err(WorkspaceError::Protected);
        }
        if !source.is_absolute() {
            return Err(WorkspaceError::InvalidPath);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let source = source.to_path_buf();
        let workspace = self.clone();
        let requested = target.clone();
        let prepared = blocking("prepare import", move || {
            workspace.ensure_no_committed_record()?;
            let fd = rustix::fs::open(
                &source,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|error| {
                if error == rustix::io::Errno::LOOP {
                    WorkspaceError::Symlink
                } else {
                    WorkspaceError::io("open import source", Some(&source), error.into())
                }
            })?;
            let file = std::fs::File::from(fd);
            let metadata = file
                .metadata()
                .map_err(|error| WorkspaceError::io("read import source", Some(&source), error))?;
            if !metadata.is_file() {
                return Err(WorkspaceError::UnsupportedEntry);
            }
            let source_len = metadata.len();
            if source_len > max_bytes {
                return Err(WorkspaceError::FileTooLarge);
            }
            let (parent, leaf, parent_path) = workspace.resolve_access_parent(&requested)?;
            if parent.inspect(&leaf)?.is_some() {
                return Err(WorkspaceError::AlreadyExists);
            }
            let key = WorkspaceEntryKey::new(parent.identity(), leaf.clone());
            let structural_path = parent_path.join(&leaf)?;
            Ok((parent, leaf, key, structural_path, file, source_len))
        })
        .await?;
        let (parent, leaf, key, structural_path, source_file, source_len) = prepared;
        let coordinator_path = self.root().coordinator_path(&structural_path)?;
        let permit = self
            .coordinator()
            .acquire_write(key, coordinator_path, cancel)
            .await?;
        let cancel = cancel.clone();
        let target_path = target.clone();
        blocking("import file", move || {
            let _permit = permit;
            let started = Instant::now();
            let revision =
                import_file(&parent, &leaf, source_file, source_len, max_bytes, &cancel)?;
            let info = parent.inspect(&leaf)?.ok_or(WorkspaceError::NotFound)?;
            let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            logging::debug!(
                state = "success",
                bytes = source_len,
                duration_ms,
                "workspace.import_finished"
            );
            Ok(ImportedFile {
                info: file_info(target_path, info),
                revision,
            })
        })
        .await
    }

    pub async fn prepare_deletion_expecting(
        &self,
        target: &WorkspacePath,
        recursive: bool,
        expected: &DirectoryIdentity,
    ) -> Result<DeletionTarget, WorkspaceError> {
        if target.as_str().is_empty() {
            return Err(WorkspaceError::Protected);
        }
        let workspace = self.clone();
        let requested = target.clone();
        let expected = expected.clone();
        blocking("prepare deletion", move || {
            let (parent, leaf, parent_path) = workspace.resolve_access_parent(&requested)?;
            ensure_not_journal_ancestor(&parent, &leaf, &parent_path)?;
            let info = parent.inspect(&leaf)?.ok_or(WorkspaceError::NotFound)?;
            if info.kind != EntryKind::Directory {
                return Err(WorkspaceError::UnsupportedEntry);
            }
            let directory = parent.open_dir(&leaf)?;
            if crate::platform::directory_identity(&directory) != expected {
                return Err(WorkspaceError::Conflict);
            }
            let pinned_entry = parent.pin_entry(&leaf, info.identity)?;
            Ok(DeletionTarget {
                workspace,
                path: requested,
                identity: info.identity,
                pinned_entry,
                recursive,
            })
        })
        .await
    }

    pub async fn remove_stale_temporaries(
        &self,
        older_than: Duration,
        cancel: &CancellationToken,
    ) -> Result<u64, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let workspace = self.clone();
        let cancel = cancel.clone();
        blocking("remove stale temporaries", move || {
            workspace.ensure_no_committed_record()?;
            let started = Instant::now();
            let cutoff = SystemTime::now()
                .checked_sub(older_than)
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let mut removed = 0_u64;
            remove_stale_in(workspace.root().handle(), cutoff, &cancel, &mut removed)?;
            let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            logging::info!(
                count = removed,
                duration_ms,
                "workspace.stale_temporaries_removed"
            );
            Ok(removed)
        })
        .await
    }
}

fn remove_stale_in(
    directory: &DirectoryHandle,
    cutoff: SystemTime,
    cancel: &CancellationToken,
    removed: &mut u64,
) -> Result<(), WorkspaceError> {
    for entry in directory.entries()? {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let entry = entry.map_err(|error| WorkspaceError::io("list temporaries", None, error))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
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
        if is_temporary_name(&name) {
            if info.modified >= cutoff {
                continue;
            }
            let current = match directory.inspect(&name) {
                Ok(Some(current)) if current.identity == info.identity => current,
                Ok(_)
                | Err(
                    WorkspaceError::NotFound
                    | WorkspaceError::Symlink
                    | WorkspaceError::UnsupportedEntry,
                ) => continue,
                Err(error) => {
                    logging::warn!(
                        "error.code" = %error.code(),
                        "workspace.stale_temporary_cleanup_failed"
                    );
                    continue;
                }
            };
            let result = match current.kind {
                EntryKind::File if name.ends_with(".tmp") => directory.remove_file(&name),
                EntryKind::Directory if name.ends_with(".stage") => directory.remove_dir_all(&name),
                _ => continue,
            };
            match result {
                Ok(()) => *removed = removed.saturating_add(1),
                Err(WorkspaceError::NotFound) => {}
                Err(error) => logging::warn!(
                    "error.code" = %error.code(),
                    "workspace.stale_temporary_cleanup_failed"
                ),
            }
            continue;
        }
        if info.kind == EntryKind::Directory {
            let child = match directory.open_dir(&name) {
                Ok(child) => child,
                Err(
                    WorkspaceError::NotFound
                    | WorkspaceError::Symlink
                    | WorkspaceError::UnsupportedEntry,
                ) => continue,
                Err(error) => return Err(error),
            };
            match remove_stale_in(&child, cutoff, cancel, removed) {
                Ok(()) | Err(WorkspaceError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

fn import_file(
    parent: &DirectoryHandle,
    leaf: &str,
    mut source: std::fs::File,
    source_len: u64,
    max_bytes: u64,
    cancel: &CancellationToken,
) -> Result<FileRevision, WorkspaceError> {
    let temp = temp_name();
    let mut target_file = parent.create_temp_file(&temp, 0o600)?;
    let temp_identity = target_file
        .metadata()
        .map(|metadata| EntryIdentity::from_std_metadata(&metadata))
        .map_err(|error| WorkspaceError::io("read import temporary metadata", None, error))?;
    let copy_result = (|| {
        let mut hasher = Sha256::new();
        let mut total = 0_u64;
        let mut buffer = [0_u8; COPY_CHUNK];
        loop {
            if cancel.is_cancelled() {
                return Err(WorkspaceError::Cancelled);
            }
            let read = source
                .read(&mut buffer)
                .map_err(|error| WorkspaceError::io("read import source", None, error))?;
            if read == 0 {
                break;
            }
            total = total.saturating_add(read as u64);
            if total > max_bytes {
                return Err(WorkspaceError::FileTooLarge);
            }
            hasher.update(&buffer[..read]);
            io::Write::write_all(&mut target_file, &buffer[..read])
                .map_err(|error| WorkspaceError::io("write import", None, error))?;
        }
        if total != source_len {
            return Err(WorkspaceError::Conflict);
        }
        target_file
            .sync_all()
            .map_err(|error| WorkspaceError::io("sync import", None, error))?;
        Ok(FileRevision::from_digest(hasher.finalize()))
    })();
    let revision = match copy_result {
        Ok(revision) => revision,
        Err(error) => {
            drop(target_file);
            cleanup_temp(parent, &temp, temp_identity);
            return Err(error);
        }
    };
    drop(target_file);
    if let Err(error) = parent.rename(&temp, parent, leaf, false) {
        cleanup_temp(parent, &temp, temp_identity);
        return Err(error);
    }
    if parent.sync().is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.import_sync_failed"
        );
    }
    Ok(revision)
}

fn copy_file(
    source_parent: &DirectoryHandle,
    source_leaf: &str,
    target_parent: &DirectoryHandle,
    target_leaf: &str,
) -> Result<(), WorkspaceError> {
    let mut source = source_parent.open_regular_file(source_leaf)?;
    let temp = temp_name();
    let mut target = target_parent.create_temp_file(&temp, 0o600)?;
    let temp_identity = target
        .metadata()
        .map(|metadata| EntryIdentity::from_std_metadata(&metadata))
        .map_err(|error| WorkspaceError::io("read copy temporary metadata", None, error))?;
    if let Err(error) = io::copy(&mut source, &mut target) {
        drop(target);
        cleanup_temp(target_parent, &temp, temp_identity);
        return Err(WorkspaceError::io("copy file", None, error));
    }
    if let Err(error) = target.sync_all() {
        drop(target);
        cleanup_temp(target_parent, &temp, temp_identity);
        return Err(WorkspaceError::io("sync copied file", None, error));
    }
    drop(target);
    if let Err(error) = target_parent.rename(&temp, target_parent, target_leaf, false) {
        cleanup_temp(target_parent, &temp, temp_identity);
        return Err(error);
    }
    Ok(())
}

fn is_openflow_root(path: &WorkspacePath) -> bool {
    path.segments()
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case(OPENFLOW_DIRECTORY))
}

fn ensure_not_journal_ancestor(
    parent: &DirectoryHandle,
    leaf: &str,
    parent_path: &WorkspacePath,
) -> Result<(), WorkspaceError> {
    if !parent_path.as_str().is_empty() || !leaf.eq_ignore_ascii_case(OPENFLOW_DIRECTORY) {
        return Ok(());
    }
    let Some(info) = parent.inspect(leaf)? else {
        return Ok(());
    };
    if info.kind != EntryKind::Directory {
        return Ok(());
    }
    let directory = parent.open_dir(leaf)?;
    if directory.inspect("journal")?.is_some() {
        return Err(WorkspaceError::Protected);
    }
    Ok(())
}

fn resolve_directory_copy_target(
    workspace: &Workspace,
    target: &WorkspacePath,
    source: &DirectoryHandle,
) -> Result<(DirectoryHandle, String), WorkspaceError> {
    if is_journal_path(target) {
        return Err(WorkspaceError::Protected);
    }
    let leaf = target.leaf().ok_or(WorkspaceError::Protected)?.to_owned();
    let parent = target.parent().ok_or(WorkspaceError::Protected)?;
    let mut directory = workspace.root().handle().try_clone()?;
    let mut canonical = WorkspacePath::parse("")?;
    for segment in parent.segments() {
        let child = directory.open_dir(segment)?;
        let actual = directory.resolve_actual_name(segment, child.identity(), || {
            Ok(directory.open_dir(segment)?.identity())
        })?;
        canonical = canonical.join(&actual)?;
        if is_journal_path(&canonical) || child.identity() == source.identity() {
            return Err(WorkspaceError::Protected);
        }
        directory = child;
    }
    let full = canonical.join(&leaf)?;
    if is_journal_path(&full) {
        return Err(WorkspaceError::Protected);
    }
    Ok((directory, leaf))
}

fn copy_directory(
    source: &DirectoryHandle,
    target: &DirectoryHandle,
) -> Result<(), WorkspaceError> {
    let mut names = Vec::new();
    for entry in source.entries()? {
        let entry = entry.map_err(|error| WorkspaceError::io("list copy source", None, error))?;
        let name = entry
            .file_name()
            .to_str()
            .ok_or(WorkspaceError::UnsupportedEntry)?
            .to_owned();
        if is_temporary_name(&name) {
            continue;
        }
        WorkspacePath::parse(&name).map_err(|_| WorkspaceError::UnsupportedEntry)?;
        names.push(name);
    }
    names.sort();
    for name in names {
        let info = source.inspect(&name)?.ok_or(WorkspaceError::NotFound)?;
        match info.kind {
            EntryKind::Directory => {
                target.create_dir(&name)?;
                let source_child = source.open_dir(&name)?;
                let target_child = target.open_dir(&name)?;
                copy_directory(&source_child, &target_child)?;
            }
            EntryKind::File => copy_file(source, &name, target, &name)?,
        }
    }
    Ok(())
}

struct VerifiedDeletionEntry {
    name: String,
    identity: EntryIdentity,
    children: Option<Vec<VerifiedDeletionEntry>>,
}

fn check_deletion_identity(
    parent: &DirectoryHandle,
    name: &str,
    identity: EntryIdentity,
) -> Result<EntryInfo, WorkspaceError> {
    let current = parent.inspect(name)?.ok_or(WorkspaceError::Protected)?;
    if current.identity != identity {
        return Err(WorkspaceError::Protected);
    }
    Ok(current)
}

fn open_deletion_directory(
    parent: &DirectoryHandle,
    name: &str,
    identity: EntryIdentity,
) -> Result<DirectoryHandle, WorkspaceError> {
    let directory = parent.open_dir(name)?;
    if directory.identity() != identity {
        return Err(WorkspaceError::Protected);
    }
    Ok(directory)
}

fn verify_deletion_tree(
    directory: &DirectoryHandle,
) -> Result<Vec<VerifiedDeletionEntry>, WorkspaceError> {
    let mut entries = Vec::new();
    for entry in directory.entries()? {
        let entry = entry.map_err(|error| WorkspaceError::io("verify deletion", None, error))?;
        let name = entry
            .file_name()
            .to_str()
            .ok_or(WorkspaceError::UnsupportedEntry)?
            .to_owned();
        let info = directory.inspect(&name)?.ok_or(WorkspaceError::Protected)?;
        let children = match info.kind {
            EntryKind::File => None,
            EntryKind::Directory => {
                let child = open_deletion_directory(directory, &name, info.identity)?;
                Some(verify_deletion_tree(&child)?)
            }
        };
        entries.push(VerifiedDeletionEntry {
            name,
            identity: info.identity,
            children,
        });
    }
    Ok(entries)
}

fn remove_verified_tree(
    parent: &DirectoryHandle,
    name: &str,
    directory: &DirectoryHandle,
    entries: Vec<VerifiedDeletionEntry>,
) -> Result<(), WorkspaceError> {
    check_deletion_identity(parent, name, directory.identity())?;
    for entry in entries {
        if let Some(children) = entry.children {
            let child = open_deletion_directory(directory, &entry.name, entry.identity)?;
            remove_verified_tree(directory, &entry.name, &child, children)?;
        } else {
            check_deletion_identity(directory, &entry.name, entry.identity)?;
            directory.remove_file(&entry.name)?;
        }
    }
    check_deletion_identity(parent, name, directory.identity())?;
    parent.remove_dir(name)
}

fn rollback_target(parent: &DirectoryHandle, leaf: &str, identity: EntryIdentity) {
    let matches = matches!(
        parent.inspect(leaf),
        Ok(Some(info)) if info.identity == identity
    );
    if !matches {
        return;
    }
    if parent.remove_file(leaf).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.rename_rollback_failed"
        );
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
    if parent.remove_file(temp).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.temporary_file_cleanup_failed"
        );
    }
}

fn temp_name() -> String {
    format!(".openflow-{}.tmp", uuid::Uuid::new_v4())
}

fn sync_or_warn(parent: &DirectoryHandle) {
    if parent.sync().is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.directory_sync_failed"
        );
    }
}

fn log_operation(started: &Instant, operation: &'static str) {
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    logging::debug!(
        state = "success",
        duration_ms,
        operation,
        "workspace.operation"
    );
}
