use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::Component;
use std::path::Path;
use std::time::Instant;

use rustix::fs::Mode;
use rustix::fs::OFlags;
use rustix::io::Errno;
use rustix::process::geteuid;
use sha2::Digest;
use sha2::Sha256;

use crate::error::WorkspaceError;
use crate::platform::EntryIdentity;
use crate::platform::WorkspaceRoot;

pub struct ProjectEditLease {
    file: std::fs::File,
}

impl Drop for ProjectEditLease {
    fn drop(&mut self) {
        if self.file.unlock().is_err() {
            logging::warn!(
                error.code = "workspace.project_lock_release_failed",
                "workspace.project_lock_release_failed"
            );
        }
    }
}

impl WorkspaceRoot {
    pub async fn try_lock_editing(
        &self,
        lock_directory: &Path,
    ) -> Result<ProjectEditLease, WorkspaceError> {
        let root = self.clone();
        let lock_directory = lock_directory.to_path_buf();
        crate::files::blocking("lock project", move || {
            root.try_lock_editing_blocking(&lock_directory)
        })
        .await
    }

    fn try_lock_editing_blocking(
        &self,
        lock_directory: &Path,
    ) -> Result<ProjectEditLease, WorkspaceError> {
        let started = Instant::now();
        let directory = open_lock_directory(lock_directory)?;
        let name = format!("{}.lock", identity_key(self.identity()));
        let fd = rustix::fs::openat(
            &directory,
            name.as_str(),
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|error| WorkspaceError::io("open project lock", None, error.into()))?;
        let file = std::fs::File::from(fd);
        let metadata = file
            .metadata()
            .map_err(|error| WorkspaceError::io("read project lock", None, error))?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        if metadata.uid() != geteuid().as_raw() {
            return Err(WorkspaceError::PermissionDenied);
        }
        rustix::fs::fchmod(&file, Mode::RUSR | Mode::WUSR)
            .map_err(|error| WorkspaceError::io("restrict project lock", None, error.into()))?;
        match file.try_lock() {
            Ok(()) => {
                let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                logging::debug!(
                    state = "success",
                    duration_ms,
                    "workspace.project_lock_acquired"
                );
                Ok(ProjectEditLease { file })
            }
            Err(std::fs::TryLockError::WouldBlock) => Err(WorkspaceError::ProjectInUse),
            Err(std::fs::TryLockError::Error(error)) => {
                Err(WorkspaceError::io("lock project", None, error))
            }
        }
    }
}

fn open_lock_directory(path: &Path) -> Result<OwnedFd, WorkspaceError> {
    let mut components = path.components();
    if components.next() != Some(Component::RootDir)
        || components.as_path().as_os_str().is_empty()
        || !components
            .clone()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(WorkspaceError::InvalidPath);
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mode = Mode::RUSR | Mode::WUSR | Mode::XUSR;
    let open_error = |error: Errno| {
        if error == Errno::LOOP {
            WorkspaceError::Symlink
        } else {
            WorkspaceError::io("open lock directory", Some(path), error.into())
        }
    };
    let system_root =
        if cfg!(target_os = "macos") && (path.starts_with("/var") || path.starts_with("/tmp")) {
            "/private"
        } else {
            "/"
        };
    let mut directory = rustix::fs::open(system_root, flags, Mode::empty()).map_err(open_error)?;
    for component in components {
        let Component::Normal(name) = component else {
            return Err(WorkspaceError::InvalidPath);
        };
        directory = match rustix::fs::openat(&directory, name, flags, Mode::empty()) {
            Ok(child) => child,
            Err(Errno::NOENT) => {
                match rustix::fs::mkdirat(&directory, name, mode) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(error) => {
                        return Err(WorkspaceError::io(
                            "create lock directory",
                            Some(path),
                            error.into(),
                        ));
                    }
                }
                rustix::fs::openat(&directory, name, flags, Mode::empty()).map_err(open_error)?
            }
            Err(error) => return Err(open_error(error)),
        };
    }
    let metadata = rustix::fs::fstat(&directory).map_err(|error| {
        WorkspaceError::io("read lock directory metadata", Some(path), error.into())
    })?;
    if metadata.st_uid != geteuid().as_raw() {
        return Err(WorkspaceError::PermissionDenied);
    }
    if metadata.st_mode & 0o777 != 0o700 {
        rustix::fs::fchmod(&directory, mode).map_err(|error| {
            WorkspaceError::io("restrict lock directory", Some(path), error.into())
        })?;
    }
    Ok(directory)
}

fn identity_key(identity: EntryIdentity) -> String {
    let mut hasher = Sha256::new();
    hasher.update(identity.device.to_be_bytes());
    hasher.update(identity.inode.to_be_bytes());
    let digest = hasher.finalize();
    let mut text = String::with_capacity(64);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in digest {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn lease_creates_private_directories() {
        let project = tempfile::tempdir().expect("project");
        let locks = tempfile::tempdir().expect("locks");
        let root = WorkspaceRoot::open_blocking(project.path()).expect("root");
        let parent = locks.path().join("openflow");
        let private = parent.join("projects");
        let _lease = root
            .try_lock_editing(&private)
            .await
            .expect("private lock directory");
        for path in [&parent, &private] {
            let mode = std::fs::metadata(path)
                .expect("directory metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }

        let existing = locks.path().join("existing");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&existing)
            .expect("existing directory");
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o750))
            .expect("existing directory permissions");
        let _existing_lease = root
            .try_lock_editing(&existing)
            .await
            .expect("existing directory lease");
        let mode = std::fs::metadata(&existing)
            .expect("directory metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[tokio::test]
    async fn lease_reacquired_after_drop() {
        let project = tempfile::tempdir().expect("project");
        let locks = tempfile::tempdir().expect("locks");
        let root = WorkspaceRoot::open_blocking(project.path()).expect("root");
        let lease = root
            .try_lock_editing(locks.path())
            .await
            .expect("first lease");
        assert!(matches!(
            root.try_lock_editing(locks.path()).await,
            Err(WorkspaceError::ProjectInUse)
        ));
        drop(lease);
        root.try_lock_editing(locks.path())
            .await
            .expect("second lease");
    }

    #[tokio::test]
    async fn lease_file_is_private_and_stays() {
        let project = tempfile::tempdir().expect("project");
        let locks = tempfile::tempdir().expect("locks");
        let root = WorkspaceRoot::open_blocking(project.path()).expect("root");
        let lease = root.try_lock_editing(locks.path()).await.expect("lease");
        drop(lease);
        let entries = std::fs::read_dir(locks.path())
            .expect("locks")
            .collect::<Result<Vec<_>, _>>()
            .expect("entries");
        assert_eq!(entries.len(), 1);
        let path = entries[0].path();
        assert_eq!(
            std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 0);
    }
}
