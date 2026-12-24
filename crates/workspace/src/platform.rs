use std::collections::HashMap;
use std::collections::HashSet;
use std::io;
use std::os::fd::AsFd;
use std::os::fd::BorrowedFd;
use std::os::unix::fs::MetadataExt as UnixMetadataExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use std::time::SystemTime;

use cap_fs_ext::DirExt;
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use cap_std::fs::MetadataExt as CapMetadataExt;
use cap_std::fs::OpenOptionsExt;
use rustix::fs::AtFlags;
use rustix::fs::Mode;
use rustix::fs::OFlags;
use rustix::fs::RenameFlags;

use crate::access::Coordinator;
use crate::access::coordinator_for;
use crate::error::WorkspaceError;
use crate::path::WorkspacePath;

const NAME_RESOLUTION_ATTEMPTS: usize = 8;

pub(crate) fn raw_mode(mode: u16) -> Mode {
    Mode::from_bits_truncate(mode as _)
}

fn open_error(operation: &'static str, error: rustix::io::Errno) -> WorkspaceError {
    if error == rustix::io::Errno::LOOP {
        WorkspaceError::Symlink
    } else {
        WorkspaceError::io(operation, None, error.into())
    }
}

fn directory_error(operation: &'static str, error: io::Error) -> WorkspaceError {
    if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) {
        WorkspaceError::Symlink
    } else {
        WorkspaceError::io(operation, None, error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) struct EntryIdentity {
    pub(crate) device: u64,
    pub(crate) inode: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct WorkspaceEntryKey {
    pub(crate) parent: EntryIdentity,
    pub(crate) name: String,
}

impl WorkspaceEntryKey {
    pub(crate) fn new(parent: EntryIdentity, name: String) -> Self {
        Self { parent, name }
    }
}

impl EntryIdentity {
    pub(crate) fn from_cap_metadata(metadata: &cap_std::fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }

    pub(crate) fn from_std_metadata(metadata: &std::fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

pub(crate) fn entry_identity(file: &std::fs::File) -> Result<EntryIdentity, WorkspaceError> {
    let metadata = file
        .metadata()
        .map_err(|error| WorkspaceError::io("read entry metadata", None, error))?;
    Ok(EntryIdentity::from_std_metadata(&metadata))
}

pub(crate) fn ensure_file_mode(file: &std::fs::File, mode: u32) -> io::Result<()> {
    if file.metadata()?.permissions().mode() & 0o777 == mode {
        return Ok(());
    }
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FileStamp {
    identity: EntryIdentity,
    pub(crate) len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    pub(crate) fn from_std_metadata(metadata: &std::fs::Metadata) -> Self {
        Self {
            identity: EntryIdentity::from_std_metadata(metadata),
            len: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EntryKind {
    File,
    Directory,
}

pub(crate) struct EntryInfo {
    pub(crate) kind: EntryKind,
    pub(crate) len: u64,
    pub(crate) modified: SystemTime,
    pub(crate) identity: EntryIdentity,
}

fn entry_info(metadata: cap_std::fs::Metadata) -> Result<EntryInfo, WorkspaceError> {
    let kind = if metadata.is_file() {
        EntryKind::File
    } else if metadata.is_dir() {
        EntryKind::Directory
    } else {
        return Err(WorkspaceError::UnsupportedEntry);
    };
    let modified = metadata
        .modified()
        .map_err(|error| WorkspaceError::io("read modified time", None, error))?
        .into_std();
    Ok(EntryInfo {
        kind,
        len: metadata.len(),
        modified,
        identity: EntryIdentity::from_cap_metadata(&metadata),
    })
}

pub(crate) struct DirectoryHandle {
    dir: Dir,
    identity: EntryIdentity,
}

impl AsFd for DirectoryHandle {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.dir.as_fd()
    }
}

impl DirectoryHandle {
    pub(crate) fn open_root(path: &Path) -> Result<(Self, PathBuf), WorkspaceError> {
        let started = Instant::now();
        if !path.is_absolute() {
            return Err(WorkspaceError::InvalidPath);
        }
        let canonical = std::fs::canonicalize(path)
            .map_err(|error| WorkspaceError::io("canonicalize root", Some(path), error))?;
        let metadata = std::fs::symlink_metadata(&canonical)
            .map_err(|error| WorkspaceError::io("inspect root", Some(&canonical), error))?;
        if metadata.file_type().is_symlink() {
            return Err(WorkspaceError::Symlink);
        }
        if !metadata.is_dir() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        let fd = rustix::fs::open(
            &canonical,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| {
            if error == rustix::io::Errno::LOOP {
                WorkspaceError::Symlink
            } else {
                WorkspaceError::io("open root", Some(&canonical), error.into())
            }
        })?;
        let pinned = std::fs::File::from(fd);
        let pinned_metadata = pinned
            .metadata()
            .map_err(|error| WorkspaceError::io("read root metadata", Some(&canonical), error))?;
        if !pinned_metadata.is_dir() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        let expected_identity = EntryIdentity::from_std_metadata(&pinned_metadata);
        let dir = Dir::open_ambient_dir(&canonical, ambient_authority())
            .map_err(|error| WorkspaceError::io("open root", Some(&canonical), error))?;
        let handle = Self::from_dir(dir, Some(&canonical))?;
        if handle.identity() != expected_identity {
            return Err(WorkspaceError::Protected);
        }
        drop(pinned);
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        logging::debug!(state = "success", duration_ms, "workspace.root_opened");
        Ok((handle, canonical))
    }

    fn from_dir(dir: Dir, path: Option<&Path>) -> Result<Self, WorkspaceError> {
        let metadata = dir
            .dir_metadata()
            .map_err(|error| WorkspaceError::io("read root metadata", path, error))?;
        if !metadata.is_dir() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        let identity = EntryIdentity::from_cap_metadata(&metadata);
        Ok(Self { dir, identity })
    }

    pub(crate) fn identity(&self) -> EntryIdentity {
        self.identity
    }

    pub(crate) fn try_clone(&self) -> Result<Self, WorkspaceError> {
        let dir = self
            .dir
            .try_clone()
            .map_err(|error| WorkspaceError::io("clone directory", None, error))?;
        Ok(Self {
            dir,
            identity: self.identity,
        })
    }

    pub(crate) fn self_info(&self) -> Result<EntryInfo, WorkspaceError> {
        let metadata = self
            .dir
            .dir_metadata()
            .map_err(|error| WorkspaceError::io("read directory metadata", None, error))?;
        entry_info(metadata)
    }

    pub(crate) fn open_dir(&self, name: &str) -> Result<Self, WorkspaceError> {
        let metadata = match self.dir.symlink_metadata(name) {
            Ok(metadata) => metadata,
            Err(error) => return Err(WorkspaceError::io("open directory", None, error)),
        };
        if metadata.is_symlink() {
            return Err(WorkspaceError::Symlink);
        }
        if !metadata.is_dir() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        let dir = self
            .dir
            .open_dir_nofollow(name)
            .map_err(|error| directory_error("open directory", error))?;
        Self::from_dir(dir, None)
    }

    pub(crate) fn create_dir(&self, name: &str) -> Result<(), WorkspaceError> {
        self.dir
            .create_dir(name)
            .map_err(|error| WorkspaceError::io("create directory", None, error))
    }

    pub(crate) fn create_dir_mode(&self, name: &str, mode: u16) -> Result<(), WorkspaceError> {
        rustix::fs::mkdirat(self, name, raw_mode(mode))
            .map_err(|error| WorkspaceError::io("create directory", None, error.into()))
    }

    pub(crate) fn entries(&self) -> Result<cap_std::fs::ReadDir, WorkspaceError> {
        self.dir
            .entries()
            .map_err(|error| WorkspaceError::io("list directory", None, error))
    }

    pub(crate) fn entry_identities(
        &self,
        requested: &HashSet<String>,
    ) -> Result<HashMap<String, EntryIdentity>, WorkspaceError> {
        let mut identities = HashMap::with_capacity(requested.len());
        for entry in self.entries()? {
            let entry = entry.map_err(|error| WorkspaceError::io("list directory", None, error))?;
            let Some(name) = entry
                .file_name()
                .to_str()
                .filter(|name| requested.contains(*name))
                .map(str::to_owned)
            else {
                continue;
            };
            let file_type = entry
                .file_type()
                .map_err(|error| WorkspaceError::io("read entry type", None, error))?;
            if file_type.is_symlink() {
                continue;
            }
            match entry.metadata() {
                Ok(metadata) => {
                    identities.insert(name, EntryIdentity::from_cap_metadata(&metadata));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(WorkspaceError::io("read entry metadata", None, error));
                }
            }
        }
        Ok(identities)
    }

    pub(crate) fn inspect(&self, name: &str) -> Result<Option<EntryInfo>, WorkspaceError> {
        let metadata = match self.dir.symlink_metadata(name) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(WorkspaceError::io("read metadata", None, error)),
        };
        if metadata.is_symlink() {
            return Err(WorkspaceError::Symlink);
        }
        entry_info(metadata).map(Some)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn pin_entry(
        &self,
        name: &str,
        identity: EntryIdentity,
    ) -> Result<Option<std::fs::File>, WorkspaceError> {
        let descriptor = rustix::fs::openat(
            &self.dir,
            name,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| open_error("pin entry", error))?;
        let pinned = std::fs::File::from(descriptor);
        if entry_identity(&pinned)? != identity {
            return Err(WorkspaceError::Protected);
        }
        Ok(Some(pinned))
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn pin_entry(
        &self,
        _name: &str,
        _identity: EntryIdentity,
    ) -> Result<Option<std::fs::File>, WorkspaceError> {
        Ok(None)
    }

    pub(crate) fn open_regular_file(&self, name: &str) -> Result<std::fs::File, WorkspaceError> {
        let fd = rustix::fs::openat(
            &self.dir,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| open_error("open file", error))?;
        let file = std::fs::File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
        if !metadata.is_file() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        Ok(file)
    }

    pub(crate) fn open_regular_file_for_write(
        &self,
        name: &str,
    ) -> Result<std::fs::File, WorkspaceError> {
        let fd = rustix::fs::openat(
            &self.dir,
            name,
            OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| open_error("open file for write", error))?;
        let file = std::fs::File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
        if !metadata.is_file() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        Ok(file)
    }

    pub(crate) fn open_regular_file_for_append(
        &self,
        name: &str,
    ) -> Result<std::fs::File, WorkspaceError> {
        let fd = rustix::fs::openat(
            &self.dir,
            name,
            OFlags::RDWR | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| open_error("open file for append", error))?;
        let file = std::fs::File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| WorkspaceError::io("read file metadata", None, error))?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        Ok(file)
    }

    pub(crate) fn create_temp_file(
        &self,
        name: &str,
        mode: u32,
    ) -> Result<std::fs::File, WorkspaceError> {
        let mut options = cap_std::fs::OpenOptions::new();
        options.write(true).create_new(true).mode(mode);
        let file = self
            .dir
            .open_with(name, &options)
            .map_err(|error| WorkspaceError::io("create temporary file", None, error))?;
        Ok(file.into_std())
    }

    pub(crate) fn rename(
        &self,
        from: &str,
        target: &DirectoryHandle,
        to: &str,
        replace: bool,
    ) -> Result<(), WorkspaceError> {
        let flags = if replace {
            RenameFlags::empty()
        } else {
            RenameFlags::NOREPLACE
        };
        rustix::fs::renameat_with(&self.dir, from, &target.dir, to, flags)
            .map_err(|error| WorkspaceError::io("rename", None, error.into()))
    }

    pub(crate) fn remove_file(&self, name: &str) -> Result<(), WorkspaceError> {
        rustix::fs::unlinkat(&self.dir, name, AtFlags::empty())
            .map_err(|error| WorkspaceError::io("remove file", None, error.into()))
    }

    pub(crate) fn remove_dir(&self, name: &str) -> Result<(), WorkspaceError> {
        rustix::fs::unlinkat(&self.dir, name, AtFlags::REMOVEDIR)
            .map_err(|error| WorkspaceError::io("remove directory", None, error.into()))
    }

    pub(crate) fn remove_dir_all(&self, name: &str) -> Result<(), WorkspaceError> {
        self.dir
            .remove_dir_all(name)
            .map_err(|error| WorkspaceError::io("remove directory tree", None, error))
    }

    pub(crate) fn set_mode(&self, mode: u16) -> Result<(), WorkspaceError> {
        rustix::fs::chmodat(self, ".", raw_mode(mode), AtFlags::empty())
            .map_err(|error| WorkspaceError::io("set directory permissions", None, error.into()))
    }

    pub(crate) fn sync(&self) -> Result<(), WorkspaceError> {
        let directory = rustix::fs::openat(
            self,
            ".",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| WorkspaceError::io("open directory", None, error.into()))?;
        rustix::fs::fsync(&directory)
            .map_err(|error| WorkspaceError::io("sync directory", None, error.into()))
    }

    pub(crate) fn resolve_actual_name(
        &self,
        requested: &str,
        mut identity: EntryIdentity,
        mut refresh_identity: impl FnMut() -> Result<EntryIdentity, WorkspaceError>,
    ) -> Result<String, WorkspaceError> {
        let mut remaining = NAME_RESOLUTION_ATTEMPTS;
        loop {
            let name = match self.actual_name_for_identity(requested, identity) {
                Ok(name) => name,
                Err(WorkspaceError::NotFound) => {
                    remaining -= 1;
                    if remaining == 0 {
                        return self.unresolved_actual_name(requested);
                    }
                    identity = refresh_identity()?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            match self.inspect(requested) {
                Ok(Some(info)) if info.identity == identity => return Ok(name),
                Ok(Some(info)) => identity = info.identity,
                Ok(None) => identity = refresh_identity()?,
                Err(error) => return Err(error),
            }
            remaining -= 1;
            if remaining == 0 {
                return self.unresolved_actual_name(requested);
            }
        }
    }

    fn unresolved_actual_name(&self, requested: &str) -> Result<String, WorkspaceError> {
        match self.inspect(requested) {
            Ok(None) => Err(WorkspaceError::NotFound),
            Ok(Some(_)) => Err(WorkspaceError::Busy),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn actual_name_for_identity(
        &self,
        requested: &str,
        identity: EntryIdentity,
    ) -> Result<String, WorkspaceError> {
        for entry in self.entries()? {
            let entry = entry.map_err(|error| WorkspaceError::io("list directory", None, error))?;
            let file_type = entry
                .file_type()
                .map_err(|error| WorkspaceError::io("read entry type", None, error))?;
            if file_type.is_symlink() {
                continue;
            }
            if entry.file_name().to_str() != Some(requested) {
                continue;
            }
            let metadata = entry
                .metadata()
                .map_err(|error| WorkspaceError::io("read entry metadata", None, error))?;
            if EntryIdentity::from_cap_metadata(&metadata) == identity {
                return Ok(requested.to_owned());
            }
        }
        let mut candidate = None;
        for entry in self.entries()? {
            let entry = entry.map_err(|error| WorkspaceError::io("list directory", None, error))?;
            let file_type = entry
                .file_type()
                .map_err(|error| WorkspaceError::io("read entry type", None, error))?;
            if file_type.is_symlink() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name == requested {
                continue;
            }
            let metadata = entry
                .metadata()
                .map_err(|error| WorkspaceError::io("read entry metadata", None, error))?;
            if EntryIdentity::from_cap_metadata(&metadata) != identity {
                continue;
            }
            if candidate.is_some() {
                return Err(WorkspaceError::AmbiguousAlias);
            }
            candidate = Some(name);
        }
        candidate.ok_or(WorkspaceError::NotFound)
    }
}

pub(crate) fn directory_identity(
    handle: &DirectoryHandle,
) -> crate::directories::DirectoryIdentity {
    let identity = handle.identity();
    crate::directories::DirectoryIdentity::from_text(format!(
        "{:x}:{:x}",
        identity.device, identity.inode
    ))
}

#[derive(Clone)]
pub struct WorkspaceRoot {
    handle: Arc<DirectoryHandle>,
    path: Arc<PathBuf>,
    coordinator: Arc<Coordinator>,
    coordinator_prefix: Option<WorkspacePath>,
}

impl WorkspaceRoot {
    pub async fn open(path: &Path) -> Result<Self, WorkspaceError> {
        let path = path.to_path_buf();
        crate::files::blocking("open workspace root", move || Self::open_blocking(&path)).await
    }

    pub(crate) fn open_blocking(path: &Path) -> Result<Self, WorkspaceError> {
        let (handle, canonical) = DirectoryHandle::open_root(path)?;
        let coordinator = coordinator_for(handle.identity());
        Ok(Self {
            handle: Arc::new(handle),
            path: Arc::new(canonical),
            coordinator,
            coordinator_prefix: None,
        })
    }

    pub(crate) fn from_handle(
        handle: DirectoryHandle,
        path: PathBuf,
        coordinator: Arc<Coordinator>,
        coordinator_prefix: Option<WorkspacePath>,
    ) -> Self {
        Self {
            handle: Arc::new(handle),
            path: Arc::new(path),
            coordinator,
            coordinator_prefix,
        }
    }

    pub(crate) fn coordinator_path(
        &self,
        path: &WorkspacePath,
    ) -> Result<WorkspacePath, WorkspaceError> {
        match &self.coordinator_prefix {
            Some(prefix) if !prefix.as_str().is_empty() => {
                if path.as_str().is_empty() {
                    Ok(prefix.clone())
                } else {
                    WorkspacePath::parse(&format!("{}/{}", prefix.as_str(), path.as_str()))
                }
            }
            Some(_) | None => Ok(path.clone()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn same_directory(&self, other: &WorkspaceRoot) -> bool {
        self.handle.identity() == other.handle.identity()
    }

    pub(crate) fn handle(&self) -> &DirectoryHandle {
        &self.handle
    }

    pub(crate) fn identity(&self) -> EntryIdentity {
        self.handle.identity()
    }

    pub(crate) fn coordinator(&self) -> &Arc<Coordinator> {
        &self.coordinator
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_handle() -> (tempfile::TempDir, DirectoryHandle) {
        let directory = tempfile::tempdir().expect("tempdir");
        let (handle, _) = DirectoryHandle::open_root(directory.path()).expect("root");
        (directory, handle)
    }

    #[test]
    fn replaced_entry_retries_name_resolution() {
        let (directory, handle) = temporary_handle();
        std::fs::write(directory.path().join("entry"), b"old").expect("write");
        let stale = handle
            .inspect("entry")
            .expect("inspect")
            .expect("entry")
            .identity;
        std::fs::write(directory.path().join("replacement"), b"new").expect("replacement");
        std::fs::rename(
            directory.path().join("replacement"),
            directory.path().join("entry"),
        )
        .expect("replace");
        let mut refreshes = 0_u32;
        let name = handle
            .resolve_actual_name("entry", stale, || {
                refreshes += 1;
                let file = handle.open_regular_file("entry")?;
                entry_identity(&file)
            })
            .expect("name");
        assert_eq!(name, "entry");
        assert_eq!(refreshes, 1);
    }

    #[test]
    fn replaced_entry_ignores_a_leftover_hard_link_name() {
        let (directory, handle) = temporary_handle();
        std::fs::write(directory.path().join("entry"), b"old").expect("write");
        std::fs::hard_link(
            directory.path().join("entry"),
            directory.path().join("legacy"),
        )
        .expect("hard link");
        let stale = handle
            .inspect("entry")
            .expect("inspect")
            .expect("entry")
            .identity;
        std::fs::write(directory.path().join("replacement"), b"new").expect("replacement");
        std::fs::rename(
            directory.path().join("replacement"),
            directory.path().join("entry"),
        )
        .expect("replace");
        let name = handle
            .resolve_actual_name("entry", stale, || {
                let file = handle.open_regular_file("entry")?;
                entry_identity(&file)
            })
            .expect("name");
        assert_eq!(name, "entry");
    }

    #[test]
    fn removed_entry_reports_not_found_after_retries() {
        let (directory, handle) = temporary_handle();
        std::fs::write(directory.path().join("entry"), b"content").expect("write");
        let stale = handle
            .inspect("entry")
            .expect("inspect")
            .expect("entry")
            .identity;
        std::fs::remove_file(directory.path().join("entry")).expect("remove");
        let result = handle.resolve_actual_name("entry", stale, || Ok(stale));
        assert!(matches!(result, Err(WorkspaceError::NotFound)));
    }
}
