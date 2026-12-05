use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Instant;

use rustix::fs::Mode;
use rustix::fs::OFlags;
use sha2::Digest;
use sha2::Sha256;

use crate::error::WorkspaceError;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::WorkspaceRoot;

pub struct ProjectEditLease {
    _file: std::fs::File,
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
        if !lock_directory.is_absolute() {
            return Err(WorkspaceError::InvalidPath);
        }
        let started = Instant::now();
        std::fs::create_dir_all(lock_directory).map_err(|error| {
            WorkspaceError::io("create lock directory", Some(lock_directory), error)
        })?;
        let canonical = std::fs::canonicalize(lock_directory).map_err(|error| {
            WorkspaceError::io("open lock directory", Some(lock_directory), error)
        })?;
        let metadata = std::fs::symlink_metadata(&canonical)
            .map_err(|error| WorkspaceError::io("read lock directory", Some(&canonical), error))?;
        if !metadata.is_dir() {
            return Err(WorkspaceError::UnsupportedEntry);
        }
        std::fs::set_permissions(&canonical, std::fs::Permissions::from_mode(0o700)).map_err(
            |error| WorkspaceError::io("restrict lock directory", Some(&canonical), error),
        )?;
        let (directory, _) = DirectoryHandle::open_root(&canonical)?;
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
        rustix::fs::fchmod(&file, Mode::RUSR | Mode::WUSR)
            .map_err(|error| WorkspaceError::io("restrict project lock", None, error.into()))?;
        match file.try_lock() {
            Ok(()) => {
                let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                logging::debug!(state = "success", duration_ms, "project lock acquired");
                Ok(ProjectEditLease { _file: file })
            }
            Err(std::fs::TryLockError::WouldBlock) => Err(WorkspaceError::ProjectInUse),
            Err(std::fs::TryLockError::Error(error)) => {
                Err(WorkspaceError::io("lock project", None, error))
            }
        }
    }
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
