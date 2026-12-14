use std::fs::File;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use types::CancellationToken;
use uuid::Uuid;

use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::files::blocking;
use crate::path::WorkspacePath;
use crate::path::is_valid_segment;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryKind;
use crate::platform::WorkspaceRoot;

const OWNER_FILE: &str = ".owner";
const OWNER_STAGING_FILE: &str = ".owner.tmp";
const ORPHAN_GRACE: Duration = Duration::from_secs(60);
const PRIVATE_DIRECTORY_MODE: u16 = 0o700;

pub struct PrivateTemporaryRoot {
    root: WorkspaceRoot,
}

impl PrivateTemporaryRoot {
    pub async fn open(data_directory: &WorkspaceRoot) -> Result<Self, WorkspaceError> {
        let workspace = Workspace::new(data_directory.clone());
        let tmp = WorkspacePath::parse("tmp")?;
        workspace.create_private_directory(&tmp).await?;
        let root = workspace.open_directory_root(&tmp).await?;
        Ok(Self { root })
    }

    pub async fn sweep_abandoned(&self, cancel: &CancellationToken) -> Result<u64, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let root = self.root.clone();
        let cancel = cancel.clone();
        blocking("sweep private temporary directories", move || {
            let started = Instant::now();
            let handle = root.handle();
            let cutoff = SystemTime::now()
                .checked_sub(ORPHAN_GRACE)
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let mut removed = 0_u64;
            for entry in handle.entries()? {
                if cancel.is_cancelled() {
                    return Err(WorkspaceError::Cancelled);
                }
                let entry =
                    entry.map_err(|error| WorkspaceError::io("list temporaries", None, error))?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let info = match handle.inspect(&name) {
                    Ok(Some(info)) => info,
                    Ok(None) | Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                if info.kind != EntryKind::Directory {
                    continue;
                }
                let child = match handle.open_dir(&name) {
                    Ok(child) => child,
                    Err(error) => {
                        log_cleanup_failure(&error);
                        continue;
                    }
                };
                let (abandoned, _owner_guard) = match child.open_regular_file(OWNER_FILE) {
                    Ok(owner) => match owner.try_lock() {
                        Ok(()) => (true, Some(owner)),
                        Err(std::fs::TryLockError::WouldBlock) => (false, None),
                        Err(std::fs::TryLockError::Error(error)) => {
                            log_cleanup_failure(&WorkspaceError::io(
                                "lock temporary owner",
                                None,
                                error,
                            ));
                            (false, None)
                        }
                    },
                    Err(WorkspaceError::NotFound) => (
                        child
                            .self_info()
                            .map(|info| info.modified < cutoff)
                            .unwrap_or(false),
                        None,
                    ),
                    Err(WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry) => {
                        (false, None)
                    }
                    Err(error) => {
                        log_cleanup_failure(&error);
                        (false, None)
                    }
                };
                drop(child);
                if abandoned {
                    match remove_directory(&root, &name, info.identity) {
                        Ok(()) => removed = removed.saturating_add(1),
                        Err(error) => log_cleanup_failure(&error),
                    }
                }
            }
            let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            logging::info!(
                count = removed,
                duration_ms,
                "workspace.private_temporary_directories_swept"
            );
            Ok(removed)
        })
        .await
    }

    pub async fn create_directory(
        &self,
        prefix: &str,
    ) -> Result<PrivateTemporaryDirectory, WorkspaceError> {
        if !is_valid_segment(prefix) {
            return Err(WorkspaceError::InvalidPath);
        }
        let root = self.root.clone();
        let prefix = prefix.to_owned();
        blocking("create private temporary directory", move || {
            let handle = root.handle();
            let name = format!("{prefix}-{}", Uuid::new_v4().hyphenated());
            if !is_valid_segment(&name) {
                return Err(WorkspaceError::InvalidPath);
            }
            handle.create_dir_mode(&name, PRIVATE_DIRECTORY_MODE)?;
            handle.sync()?;
            let directory = handle.open_dir(&name)?;
            let owner = match directory.create_temp_file(OWNER_STAGING_FILE, 0o600) {
                Ok(owner) => owner,
                Err(error) => {
                    drop(directory);
                    if let Err(cleanup) = handle.remove_dir_all(&name) {
                        log_cleanup_failure(&cleanup);
                    }
                    return Err(error);
                }
            };
            if let Err(error) = lock_owner(&owner)
                .and_then(|()| directory.rename(OWNER_STAGING_FILE, &directory, OWNER_FILE, false))
            {
                drop(owner);
                drop(directory);
                if let Err(cleanup) = handle.remove_dir_all(&name) {
                    log_cleanup_failure(&cleanup);
                }
                return Err(error);
            }
            let path = root.path().join(&name);
            Ok(PrivateTemporaryDirectory {
                root,
                name,
                path,
                identity: directory.identity(),
                owner: Some(owner),
            })
        })
        .await
    }
}

pub struct PrivateTemporaryDirectory {
    root: WorkspaceRoot,
    name: String,
    path: PathBuf,
    identity: EntryIdentity,
    owner: Option<File>,
}

pub(crate) struct PrivateTemporaryTarget {
    root: WorkspaceRoot,
    name: String,
    path: PathBuf,
    identity: EntryIdentity,
}

impl PrivateTemporaryTarget {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn create_file(&self, name: &str, mode: u32) -> Result<File, WorkspaceError> {
        if !is_valid_segment(name) {
            return Err(WorkspaceError::InvalidPath);
        }
        self.handle()?.create_temp_file(name, mode)
    }

    pub(crate) fn remove_file(&self, name: &str) -> Result<(), WorkspaceError> {
        if !is_valid_segment(name) {
            return Err(WorkspaceError::InvalidPath);
        }
        self.handle()?.remove_file(name)
    }

    pub(crate) fn sync(&self) -> Result<(), WorkspaceError> {
        self.handle()?.sync()
    }

    fn handle(&self) -> Result<DirectoryHandle, WorkspaceError> {
        let handle = self.root.handle().open_dir(&self.name)?;
        if handle.identity() != self.identity {
            return Err(WorkspaceError::Conflict);
        }
        Ok(handle)
    }
}

impl PrivateTemporaryDirectory {
    pub(crate) fn target(&self) -> PrivateTemporaryTarget {
        PrivateTemporaryTarget {
            root: self.root.clone(),
            name: self.name.clone(),
            path: self.path.clone(),
            identity: self.identity,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn remove(mut self) -> Result<(), WorkspaceError> {
        let owner = self.owner.take();
        let root = self.root.clone();
        let name = self.name.clone();
        let identity = self.identity;
        blocking("remove private temporary directory", move || {
            let _owner = owner;
            remove_directory(&root, &name, identity)
        })
        .await
    }
}

impl Drop for PrivateTemporaryDirectory {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        let task = CleanupTask {
            root: self.root.clone(),
            name: self.name.clone(),
            identity: self.identity,
            owner: Some(owner),
        };
        match std::thread::Builder::new()
            .name("openflow-private-temporary".to_owned())
            .spawn(move || {
                let mut task = task;
                task.cleanup();
            }) {
            Ok(handle) => drop(handle),
            Err(error) => {
                logging::debug!(
                    state = "degraded",
                    "error.code" = "workspace.io",
                    "workspace.private_temporary_cleanup_thread_unavailable"
                );
                drop(error);
            }
        }
    }
}

struct CleanupTask {
    root: WorkspaceRoot,
    name: String,
    identity: EntryIdentity,
    owner: Option<File>,
}

impl CleanupTask {
    fn cleanup(&mut self) {
        let Some(_owner) = self.owner.take() else {
            return;
        };
        if let Err(error) = remove_directory(&self.root, &self.name, self.identity) {
            log_cleanup_failure(&error);
        }
    }
}

impl Drop for CleanupTask {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn lock_owner(owner: &File) -> Result<(), WorkspaceError> {
    match owner.try_lock() {
        Ok(()) => Ok(()),
        Err(std::fs::TryLockError::WouldBlock) => Err(WorkspaceError::Busy),
        Err(std::fs::TryLockError::Error(error)) => Err(WorkspaceError::io(
            "lock private temporary directory",
            None,
            error,
        )),
    }
}

fn remove_directory(
    root: &WorkspaceRoot,
    name: &str,
    identity: EntryIdentity,
) -> Result<(), WorkspaceError> {
    let handle = root.handle();
    match handle.inspect(name)? {
        Some(info) if info.kind == EntryKind::Directory && info.identity == identity => {
            handle.remove_dir_all(name)
        }
        Some(_) => Err(WorkspaceError::Conflict),
        None => Ok(()),
    }
}

fn log_cleanup_failure(error: &WorkspaceError) {
    logging::warn!(
        state = "degraded",
        "error.code" = %error.code(),
        "workspace.private_temporary_cleanup_failed"
    );
}
