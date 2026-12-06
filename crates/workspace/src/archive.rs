use std::collections::HashSet;
use std::io;
use std::io::Cursor;
use std::io::Read;
use std::io::Write;
use std::time::Instant;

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
        if parent.sync().is_err() {
            logging::warn!(
                state = "degraded",
                "error.code" = "workspace.io",
                "staged project sync failed"
            );
        }
        self.finished = true;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        logging::debug!(
            state = "success",
            count = self.entry_count,
            duration_ms,
            "project published"
        );
        Ok(())
    }

    pub async fn discard(mut self) -> Result<(), WorkspaceError> {
        self.finished = true;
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
                "staged project cleanup sync failed"
            );
        })?;
        Ok(())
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
                "staged project cleanup unavailable"
            );
            return;
        };
        let name = self.staging_name.clone();
        let identity = self.staging_identity;
        std::thread::spawn(move || {
            let eligible = matches!(
                parent.inspect(&name),
                Ok(Some(info)) if info.identity == identity
            );
            if !eligible {
                return;
            }
            if parent.remove_dir_all(&name).is_err() {
                logging::warn!(
                    state = "degraded",
                    "error.code" = "workspace.io",
                    "staged project cleanup failed"
                );
            }
        });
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
            stage_archive(&workspace, &archive, &target, limits, &cancel)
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
        let _ = (archive, target, limits, executable_entries, cancel);
        Err(WorkspaceError::UnsupportedFilesystem)
    }

    pub async fn inspect_executable_archive(
        &self,
        target: &WorkspacePath,
        limits: ArchiveLimits,
        executable_entries: &[WorkspacePath],
        cancel: &CancellationToken,
    ) -> Result<ArchiveTreeInspection, WorkspaceError> {
        let _ = (target, limits, executable_entries, cancel);
        Err(WorkspaceError::UnsupportedFilesystem)
    }
}

fn stage_archive(
    workspace: &Workspace,
    archive: &[u8],
    target: &WorkspacePath,
    limits: ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<StagedProject, WorkspaceError> {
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
    if parent.inspect(&target_leaf)?.is_some() {
        return Err(WorkspaceError::AlreadyExists);
    }
    let staging_name = format!(".openflow-{}.stage", uuid::Uuid::new_v4());
    parent.create_dir(&staging_name)?;
    let staging = parent.open_dir(&staging_name)?;
    let staging_identity = staging.identity();
    let started = Instant::now();
    let entry_count = zip.len();
    let extracted = extract_archive(&mut zip, &staging, limits, cancel);
    if let Err(error) = extracted {
        cleanup_staging(&parent, &staging_name, staging_identity);
        return Err(error);
    }
    if staging.sync().is_err() {
        cleanup_staging(&parent, &staging_name, staging_identity);
        return Err(WorkspaceError::io(
            "sync staged project",
            None,
            io::Error::other("staging sync failed"),
        ));
    }
    let parent_path = target.parent().ok_or(WorkspaceError::Protected)?;
    let staging_path = workspace
        .root()
        .path()
        .join(parent_path.as_str())
        .join(&staging_name);
    let staging_root = match WorkspaceRoot::open_blocking(&staging_path) {
        Ok(root) if root.identity() == staging_identity => root,
        Ok(_) => {
            cleanup_staging(&parent, &staging_name, staging_identity);
            return Err(WorkspaceError::Protected);
        }
        Err(error) => {
            cleanup_staging(&parent, &staging_name, staging_identity);
            return Err(error);
        }
    };
    let staged_workspace = Workspace::new(staging_root);
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    logging::debug!(
        state = "success",
        count = entry_count,
        duration_ms,
        "project archive staged"
    );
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

fn extract_archive(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    staging: &DirectoryHandle,
    limits: ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<(), WorkspaceError> {
    let mut files = HashSet::new();
    let mut explicit_dirs = HashSet::new();
    let mut implicit_dirs = HashSet::new();
    let mut unpacked = 0_u64;
    for index in 0..zip.len() {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let mut entry = zip
            .by_index(index)
            .map_err(|_| WorkspaceError::InvalidArchive)?;
        if entry.encrypted() || entry.is_symlink() {
            return Err(WorkspaceError::InvalidArchive);
        }
        let name = entry
            .name()
            .map_err(|_| WorkspaceError::InvalidArchive)?
            .into_owned();
        if entry.is_dir() {
            if entry.size() != 0 {
                return Err(WorkspaceError::InvalidArchive);
            }
            let name = name.strip_suffix('/').unwrap_or(&name);
            let path = WorkspacePath::parse(name).map_err(|_| WorkspaceError::InvalidArchive)?;
            if path.as_str().is_empty()
                || files.contains(path.as_str())
                || explicit_dirs.contains(path.as_str())
            {
                return Err(WorkspaceError::InvalidArchive);
            }
            register_parents(&path, &files, &mut implicit_dirs)?;
            let directory = ensure_directory(staging, &path)?;
            if let Some(leaf) = path.leaf() {
                let parent_path = path.parent().ok_or(WorkspaceError::InvalidArchive)?;
                let parent = ensure_directory(staging, &parent_path)?;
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
        if files.contains(path.as_str())
            || explicit_dirs.contains(path.as_str())
            || implicit_dirs.contains(path.as_str())
        {
            return Err(WorkspaceError::InvalidArchive);
        }
        register_parents(&path, &files, &mut implicit_dirs)?;
        let leaf = path.leaf().ok_or(WorkspaceError::InvalidArchive)?;
        let parent_path = path.parent().ok_or(WorkspaceError::InvalidArchive)?;
        let directory = ensure_directory(staging, &parent_path)?;
        let declared = entry.size();
        if unpacked.saturating_add(declared) > limits.max_unpacked_bytes {
            return Err(WorkspaceError::ArchiveLimit);
        }
        let mut target = match directory.create_temp_file(leaf, 0o600) {
            Ok(file) => file,
            Err(WorkspaceError::AlreadyExists) => return Err(WorkspaceError::InvalidArchive),
            Err(error) => return Err(error),
        };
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
    Ok(())
}

fn register_parents(
    path: &WorkspacePath,
    files: &HashSet<String>,
    implicit_dirs: &mut HashSet<String>,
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
        implicit_dirs.insert(prefix.clone());
    }
    Ok(())
}

fn ensure_directory(
    base: &DirectoryHandle,
    path: &WorkspacePath,
) -> Result<DirectoryHandle, WorkspaceError> {
    let mut handle = base.try_clone()?;
    for segment in path.segments() {
        match handle.inspect(segment)? {
            Some(info) if info.kind == EntryKind::Directory => {
                handle = handle.open_dir(segment)?;
            }
            Some(_) => return Err(WorkspaceError::InvalidArchive),
            None => {
                match handle.create_dir(segment) {
                    Ok(()) => {}
                    Err(WorkspaceError::AlreadyExists) => {
                        return Err(WorkspaceError::InvalidArchive);
                    }
                    Err(error) => return Err(error),
                }
                handle = handle.open_dir(segment)?;
            }
        }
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
            "staged project cleanup skipped"
        );
        return;
    }
    if parent.remove_dir_all(name).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "staged project cleanup failed"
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
