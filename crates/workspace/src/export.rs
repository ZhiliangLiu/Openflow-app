use std::io;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Instant;

use types::CancellationToken;
use zip::CompressionMethod;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::files::blocking;
use crate::operations::is_temporary_name;
use crate::path::WorkspacePath;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryKind;
use crate::platform::WorkspaceRoot;

const DEFAULT_MAX_BYTES: u64 = 1024 * 1024 * 1024;
const DEFAULT_MAX_ENTRIES: usize = 10_000;
const EXPORT_CHUNK: usize = 64 * 1024;
const EXPORT_FILE_MODE: u32 = 0o666;
const MAX_SEGMENT_BYTES: usize = 255;
const RANDOM_SUFFIX_BYTES: usize = 9;
const MAX_DIRECTORY_NAME_CHARS: usize = 80;
const FALLBACK_DIRECTORY_NAME: &str = "Openflow";
const RESERVED_DEVICE_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

pub type ArchiveProgressSink = Arc<dyn Fn(ArchiveProgress) + Send + Sync>;

pub struct ArchiveProgress {
    entries: u64,
    bytes: u64,
}

impl ArchiveProgress {
    pub fn entries(&self) -> u64 {
        self.entries
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

pub struct ExportSummary {
    entries: u64,
    bytes: u64,
    archive_bytes: u64,
}

impl ExportSummary {
    pub fn entries(&self) -> u64 {
        self.entries
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn archive_bytes(&self) -> u64 {
        self.archive_bytes
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct ExportOptions {
    overwrite: bool,
    max_bytes: u64,
    max_entries: usize,
    progress: Option<ArchiveProgressSink>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            overwrite: false,
            max_bytes: DEFAULT_MAX_BYTES,
            max_entries: DEFAULT_MAX_ENTRIES,
            progress: None,
        }
    }
}

impl ExportOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_overwrite(mut self, overwrite: bool) -> Self {
        self.overwrite = overwrite;
        self
    }

    pub fn with_limits(mut self, max_bytes: u64, max_entries: usize) -> Self {
        self.max_bytes = max_bytes.min(DEFAULT_MAX_BYTES);
        self.max_entries = max_entries.min(DEFAULT_MAX_ENTRIES);
        self
    }

    pub fn with_progress(mut self, sink: ArchiveProgressSink) -> Self {
        self.progress = Some(sink);
        self
    }

    pub(crate) fn parts(&self) -> (bool, u64, usize, Option<&ArchiveProgressSink>) {
        (
            self.overwrite,
            self.max_bytes,
            self.max_entries,
            self.progress.as_ref(),
        )
    }
}

struct ArchiveEntry {
    segments: Vec<String>,
    kind: EntryKind,
    identity: EntryIdentity,
}

struct ExportProgress {
    sink: Option<ArchiveProgressSink>,
    produced: Arc<AtomicU64>,
}

impl ExportProgress {
    fn new(sink: Option<ArchiveProgressSink>) -> Self {
        Self {
            sink,
            produced: Arc::new(AtomicU64::new(0)),
        }
    }

    fn report(&self, entries: u64, bytes: u64) {
        if let Some(sink) = &self.sink {
            sink(ArchiveProgress { entries, bytes });
        }
    }

    fn produced(&self) -> u64 {
        self.produced.load(Ordering::Relaxed)
    }
}

struct ArchiveWriter {
    file: std::fs::File,
    position: u64,
    produced: Arc<AtomicU64>,
}

impl ArchiveWriter {
    fn new(file: std::fs::File, produced: Arc<AtomicU64>) -> Self {
        Self {
            file,
            position: 0,
            produced,
        }
    }

    fn length(&self) -> io::Result<u64> {
        self.file.metadata().map(|metadata| metadata.len())
    }

    fn sync_all(&self) -> io::Result<()> {
        self.file.sync_all()
    }
}

impl Write for ArchiveWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buffer)?;
        self.position = self.position.saturating_add(written as u64);
        self.produced.fetch_max(self.position, Ordering::Relaxed);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for ArchiveWriter {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let position = self.file.seek(position)?;
        self.position = position;
        self.produced.fetch_max(position, Ordering::Relaxed);
        Ok(position)
    }
}

impl Workspace {
    pub async fn export_project_archive(
        &self,
        destination: &WorkspaceRoot,
        file_name: &WorkspacePath,
        options: ExportOptions,
        cancel: &CancellationToken,
    ) -> Result<ExportSummary, WorkspaceError> {
        if destination.same_directory(self.root())
            || destination.path().starts_with(self.root().path())
        {
            return Err(WorkspaceError::InvalidPath);
        }
        if file_name.as_str().is_empty() || file_name.as_str().contains('/') {
            return Err(WorkspaceError::InvalidPath);
        }
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let project = self.clone();
        let destination = destination.clone();
        let file_name = file_name.clone();
        let cancel = cancel.clone();
        blocking("export project archive", move || {
            export_project(&project, &destination, &file_name, &options, &cancel)
        })
        .await
    }
}

fn export_project(
    project: &Workspace,
    destination: &WorkspaceRoot,
    file_name: &WorkspacePath,
    options: &ExportOptions,
    cancel: &CancellationToken,
) -> Result<ExportSummary, WorkspaceError> {
    let (overwrite, max_bytes, max_entries, sink) = options.parts();
    let leaf = file_name
        .leaf()
        .ok_or(WorkspaceError::InvalidPath)?
        .to_owned();
    let parent = destination.handle().try_clone()?;
    if !overwrite && parent.inspect(&leaf)?.is_some() {
        return Err(WorkspaceError::AlreadyExists);
    }
    if cancel.is_cancelled() {
        return Err(WorkspaceError::Cancelled);
    }
    let started = Instant::now();
    let mut entries = Vec::new();
    let mut prefix = Vec::new();
    collect_entries(
        &project.root().handle().try_clone()?,
        destination.identity(),
        &mut prefix,
        &mut entries,
        max_entries,
        cancel,
    )?;
    let temp = format!(".openflow-{}.tmp", uuid::Uuid::new_v4());
    let file = parent.create_temp_file(&temp, EXPORT_FILE_MODE)?;
    let temp_identity = file
        .metadata()
        .map(|metadata| EntryIdentity::from_std_metadata(&metadata))
        .map_err(|error| WorkspaceError::io("read export temporary metadata", None, error))?;
    let progress = ExportProgress::new(sink.cloned());
    let mut zip = ZipWriter::new(ArchiveWriter::new(file, progress.produced.clone()));
    let written = write_entries(project, &entries, &mut zip, max_bytes, &progress, cancel);
    let (entry_count, file_bytes) = match written {
        Ok(written) => written,
        Err(error) => {
            drop(zip);
            cleanup_temp(&parent, &temp, temp_identity);
            return Err(error);
        }
    };
    let writer = match zip.finish() {
        Ok(writer) => writer,
        Err(error) => {
            cleanup_temp(&parent, &temp, temp_identity);
            return Err(WorkspaceError::io(
                "finish project archive",
                None,
                io::Error::other(error),
            ));
        }
    };
    if progress.produced() > max_bytes {
        drop(writer);
        cleanup_temp(&parent, &temp, temp_identity);
        return Err(WorkspaceError::ArchiveLimit);
    }
    let archive_bytes = match writer.length() {
        Ok(length) => length,
        Err(error) => {
            drop(writer);
            cleanup_temp(&parent, &temp, temp_identity);
            return Err(WorkspaceError::io(
                "read project archive length",
                None,
                error,
            ));
        }
    };
    if let Err(error) = writer.sync_all() {
        drop(writer);
        cleanup_temp(&parent, &temp, temp_identity);
        return Err(WorkspaceError::io("sync project archive", None, error));
    }
    drop(writer);
    if cancel.is_cancelled() {
        cleanup_temp(&parent, &temp, temp_identity);
        return Err(WorkspaceError::Cancelled);
    }
    if let Err(error) = parent.rename(&temp, &parent, &leaf, overwrite) {
        cleanup_temp(&parent, &temp, temp_identity);
        return Err(error);
    }
    if parent.sync().is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.project_export_directory_sync_failed"
        );
    }
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    logging::info!(
        entries = entry_count,
        bytes = file_bytes,
        archive_bytes,
        duration_ms,
        "workspace.project_exported"
    );
    Ok(ExportSummary {
        entries: entry_count,
        bytes: file_bytes,
        archive_bytes,
    })
}

fn collect_entries(
    directory: &DirectoryHandle,
    destination_identity: EntryIdentity,
    prefix: &mut Vec<String>,
    entries: &mut Vec<ArchiveEntry>,
    max_entries: usize,
    cancel: &CancellationToken,
) -> Result<(), WorkspaceError> {
    let mut names = Vec::new();
    for entry in directory.entries()? {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let entry = entry.map_err(|error| WorkspaceError::io("list project", None, error))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return Err(WorkspaceError::InvalidPath);
        };
        if is_temporary_name(&name) || name.eq_ignore_ascii_case(".openflow") {
            continue;
        }
        if name.contains('\\') || name.contains(':') {
            return Err(WorkspaceError::InvalidPath);
        }
        names.push(name);
    }
    names.sort();
    for name in names {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let info = directory.inspect(&name)?.ok_or(WorkspaceError::NotFound)?;
        if entries.len() >= max_entries {
            return Err(WorkspaceError::ArchiveLimit);
        }
        let mut segments = prefix.clone();
        segments.push(name.clone());
        entries.push(ArchiveEntry {
            segments,
            kind: info.kind,
            identity: info.identity,
        });
        if info.kind == EntryKind::Directory {
            let child = directory.open_dir(&name)?;
            if child.identity() == destination_identity {
                return Err(WorkspaceError::InvalidPath);
            }
            prefix.push(name);
            collect_entries(
                &child,
                destination_identity,
                prefix,
                entries,
                max_entries,
                cancel,
            )?;
            prefix.pop();
        }
    }
    Ok(())
}

fn write_entries(
    project: &Workspace,
    entries: &[ArchiveEntry],
    zip: &mut ZipWriter<ArchiveWriter>,
    max_bytes: u64,
    progress: &ExportProgress,
    cancel: &CancellationToken,
) -> Result<(u64, u64), WorkspaceError> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1));
    let mut entry_count = 0_u64;
    let mut file_bytes = 0_u64;
    let mut buffer = [0_u8; EXPORT_CHUNK];
    for entry in entries {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let archive_path = entry.segments.join("/");
        match entry.kind {
            EntryKind::Directory => {
                zip.add_directory(archive_path.as_str(), options)
                    .map_err(archive_error)?;
            }
            EntryKind::File => {
                let mut file = open_project_file(project, &entry.segments)?;
                let metadata = file.metadata().map_err(|error| {
                    WorkspaceError::io("read project file metadata", None, error)
                })?;
                if EntryIdentity::from_std_metadata(&metadata) != entry.identity {
                    return Err(WorkspaceError::Conflict);
                }
                zip.start_file(archive_path.as_str(), options)
                    .map_err(archive_error)?;
                loop {
                    if cancel.is_cancelled() {
                        return Err(WorkspaceError::Cancelled);
                    }
                    let read = file
                        .read(&mut buffer)
                        .map_err(|error| WorkspaceError::io("read project file", None, error))?;
                    if read == 0 {
                        break;
                    }
                    file_bytes = file_bytes.saturating_add(read as u64);
                    if file_bytes > max_bytes {
                        return Err(WorkspaceError::ArchiveLimit);
                    }
                    zip.write_all(&buffer[..read]).map_err(|error| {
                        WorkspaceError::io("write project archive", None, error)
                    })?;
                    if progress.produced() > max_bytes {
                        return Err(WorkspaceError::ArchiveLimit);
                    }
                    progress.report(entry_count, file_bytes);
                }
            }
        }
        entry_count = entry_count.saturating_add(1);
        if progress.produced() > max_bytes {
            return Err(WorkspaceError::ArchiveLimit);
        }
        progress.report(entry_count, file_bytes);
    }
    Ok((entry_count, file_bytes))
}

fn open_project_file(
    project: &Workspace,
    segments: &[String],
) -> Result<std::fs::File, WorkspaceError> {
    let Some((leaf, parents)) = segments.split_last() else {
        return Err(WorkspaceError::InvalidPath);
    };
    let mut directory = project.root().handle().try_clone()?;
    for parent in parents {
        directory = match directory.open_dir(parent) {
            Ok(child) => child,
            Err(
                WorkspaceError::NotFound
                | WorkspaceError::Symlink
                | WorkspaceError::UnsupportedEntry,
            ) => return Err(WorkspaceError::Conflict),
            Err(error) => return Err(error),
        };
    }
    match directory.open_regular_file(leaf) {
        Ok(file) => Ok(file),
        Err(
            WorkspaceError::NotFound | WorkspaceError::Symlink | WorkspaceError::UnsupportedEntry,
        ) => Err(WorkspaceError::Conflict),
        Err(error) => Err(error),
    }
}

fn archive_error(error: zip::result::ZipError) -> WorkspaceError {
    match error {
        zip::result::ZipError::Io(error) => {
            WorkspaceError::io("write project archive", None, error)
        }
        error => WorkspaceError::io("write project archive", None, io::Error::other(error)),
    }
}

fn cleanup_temp(parent: &DirectoryHandle, name: &str, identity: EntryIdentity) {
    let eligible = matches!(
        parent.inspect(name),
        Ok(Some(info)) if info.identity == identity
    );
    if !eligible {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.project_export_cleanup_skipped"
        );
        return;
    }
    if parent.remove_file(name).is_err() {
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace.project_export_cleanup_failed"
        );
    }
}

pub fn project_directory_name(display_name: &str) -> WorkspacePath {
    let sanitized = display_name
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            character if character.is_control() => '_',
            character => character,
        })
        .collect::<String>();
    let trimmed = sanitized.trim_end_matches(['.', ' ']);
    let truncated = trimmed
        .chars()
        .take(MAX_DIRECTORY_NAME_CHARS)
        .collect::<String>();
    let stem = truncated.split('.').next().unwrap_or(truncated.as_str());
    let mut base = if truncated.is_empty() || is_reserved_device_name(stem) {
        FALLBACK_DIRECTORY_NAME.to_owned()
    } else {
        truncated
    };
    while base.len() > MAX_SEGMENT_BYTES - RANDOM_SUFFIX_BYTES {
        base.pop();
    }
    let suffix = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(8)
        .collect::<String>();
    let candidate = format!("{base}-{suffix}");
    match WorkspacePath::parse(&candidate) {
        Ok(path) => path,
        Err(_) => match WorkspacePath::parse(&format!("{FALLBACK_DIRECTORY_NAME}-{suffix}")) {
            Ok(path) => path,
            Err(_) => WorkspacePath::root(),
        },
    }
}

fn is_reserved_device_name(stem: &str) -> bool {
    let lowered = stem.to_ascii_lowercase();
    RESERVED_DEVICE_NAMES.contains(&lowered.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suffix(name: &WorkspacePath) -> String {
        let (_, suffix) = name.as_str().rsplit_once('-').expect("suffix");
        suffix.to_owned()
    }

    #[test]
    fn illegal_characters_become_underscores() {
        let path = project_directory_name("a<b>c:d\"e/f\\g|h?i*j\u{7}k");
        assert!(path.as_str().starts_with("a_b_c_d_e_f_g_h_i_j_k-"));
        assert_eq!(suffix(&path).len(), 8);
    }

    #[test]
    fn trailing_dots_and_spaces_are_trimmed() {
        let path = project_directory_name("Project. . .  ");
        assert!(path.as_str().starts_with("Project-"));
        assert_eq!(suffix(&path).len(), 8);
    }

    #[test]
    fn long_names_are_truncated_by_chars() {
        let path = project_directory_name(&format!("{}{}", "a".repeat(79), "画画"));
        assert!(
            path.as_str()
                .starts_with(&format!("{}{}-", "a".repeat(79), "画"))
        );
        assert_eq!(path.as_str().chars().count(), 89);
        let path = project_directory_name(&"😀".repeat(100));
        assert!(WorkspacePath::parse(path.as_str()).is_ok());
        assert!(path.as_str().chars().count() <= 89);
    }

    #[test]
    fn reserved_device_names_fall_back() {
        for name in ["CON", "con.txt", "PRN", "NUL", "COM1", "lpt9", "Aux "] {
            let path = project_directory_name(name);
            assert!(
                path.as_str().starts_with("Openflow-"),
                "did not fall back for {name:?}: {path}"
            );
        }
    }

    #[test]
    fn empty_name_falls_back() {
        for name in ["", "   ", "...", " . . "] {
            let path = project_directory_name(name);
            assert!(
                path.as_str().starts_with("Openflow-"),
                "did not fall back for {name:?}: {path}"
            );
            assert_eq!(path.as_str().chars().count(), 17);
        }
    }

    #[test]
    fn result_always_parses_as_workspace_path() {
        for name in [
            String::new(),
            "CON".to_owned(),
            "conin$.txt".to_owned(),
            "a".repeat(300),
            "画".repeat(200),
            "😀".repeat(100),
            "a\u{0}b".to_owned(),
            " .. ".to_owned(),
            "name\u{7f}".to_owned(),
        ] {
            let path = project_directory_name(&name);
            assert!(
                WorkspacePath::parse(path.as_str()).is_ok(),
                "unparseable result for {name:?}: {path}"
            );
            assert_eq!(suffix(&path).len(), 8);
            assert!(
                suffix(&path)
                    .chars()
                    .all(|character| character.is_ascii_hexdigit()
                        && !character.is_ascii_uppercase())
            );
        }
    }
}
