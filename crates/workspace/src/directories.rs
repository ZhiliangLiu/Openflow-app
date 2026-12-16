use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use types::CancellationToken;

use crate::access::coordinator_for;
use crate::error::WorkspaceError;
use crate::files::DirectoryEntry;
use crate::files::EntryType;
use crate::files::Workspace;
use crate::files::blocking;
use crate::path::WorkspacePath;
use crate::platform::DirectoryHandle;
use crate::platform::EntryIdentity;
use crate::platform::EntryKind;
use crate::platform::WorkspaceRoot;

const MIN_PAGE_LIMIT: usize = 1;
const MAX_PAGE_LIMIT: usize = 50;
const MAX_PAGE_SCAN: usize = 2000;
const MAX_SEARCH_DEPTH: usize = 64;
const PRIVATE_DIRECTORY_MODE: u16 = 0o700;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct DirectoryIdentity(String);

impl DirectoryIdentity {
    pub(crate) fn from_text(text: String) -> Self {
        Self(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parse(text: &str) -> Result<Self, WorkspaceError> {
        let Some((device, inode)) = text.split_once(':') else {
            return Err(WorkspaceError::InvalidPath);
        };
        if !is_lowercase_hex(device) || !is_lowercase_hex(inode) {
            return Err(WorkspaceError::InvalidPath);
        }
        Ok(Self::from_text(text.to_owned()))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryCursor(String);

impl DirectoryCursor {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parse(text: &str) -> Result<Self, WorkspaceError> {
        if !text.len().is_multiple_of(2) || !is_lowercase_hex(text) {
            return Err(WorkspaceError::StaleCursor);
        }
        Ok(Self(text.to_owned()))
    }

    pub(crate) fn from_text(text: String) -> Self {
        Self(text)
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct DirectoryPageRequest {
    limit: usize,
    cursor: Option<DirectoryCursor>,
    query: Option<String>,
}

impl Default for DirectoryPageRequest {
    fn default() -> Self {
        Self::new(20)
    }
}

impl DirectoryPageRequest {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.clamp(MIN_PAGE_LIMIT, MAX_PAGE_LIMIT),
            cursor: None,
            query: None,
        }
    }

    pub fn with_cursor(mut self, cursor: DirectoryCursor) -> Self {
        self.cursor = Some(cursor);
        self
    }

    pub fn with_query(mut self, query: &str) -> Self {
        self.query = Some(query.to_owned());
        self
    }

    pub(crate) fn parts(&self) -> (usize, Option<&DirectoryCursor>, Option<&str>) {
        (self.limit, self.cursor.as_ref(), self.query.as_deref())
    }
}

pub struct DirectoryPage {
    entries: Vec<DirectoryEntry>,
    next: Option<DirectoryCursor>,
}

impl DirectoryPage {
    pub fn entries(&self) -> &[DirectoryEntry] {
        &self.entries
    }

    pub fn next(&self) -> Option<&DirectoryCursor> {
        self.next.as_ref()
    }
}

impl WorkspaceRoot {
    pub async fn open_or_create(path: &Path) -> Result<Self, WorkspaceError> {
        if !path.is_absolute() {
            return Err(WorkspaceError::InvalidPath);
        }
        let path = path.to_path_buf();
        blocking("create workspace root", move || {
            Self::open_or_create_blocking(&path)
        })
        .await
    }

    fn open_or_create_blocking(path: &Path) -> Result<Self, WorkspaceError> {
        let mut base = PathBuf::from("/");
        let mut components = Vec::new();
        for component in path.components() {
            match component {
                Component::RootDir | Component::CurDir => {}
                Component::Normal(name) => components.push(name.to_os_string()),
                Component::ParentDir | Component::Prefix(_) => {
                    return Err(WorkspaceError::InvalidPath);
                }
            }
        }
        let mut existing = 0;
        for (index, component) in components.iter().enumerate() {
            base.push(component);
            let metadata = match std::fs::symlink_metadata(&base) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) => {
                    return Err(WorkspaceError::io(
                        "inspect workspace root",
                        Some(&base),
                        error,
                    ));
                }
            };
            if metadata.file_type().is_symlink() {
                if index == components.len() - 1 {
                    return Err(WorkspaceError::Symlink);
                }
                existing = index + 1;
                continue;
            }
            if !metadata.is_dir() {
                return Err(WorkspaceError::AlreadyExists);
            }
            existing = index + 1;
        }
        let base = if existing == 0 {
            PathBuf::from("/")
        } else {
            let mut base = PathBuf::from("/");
            for component in &components[..existing] {
                base.push(component);
            }
            std::fs::canonicalize(&base).map_err(|error| {
                WorkspaceError::io("canonicalize workspace root", Some(&base), error)
            })?
        };
        let mut handle = DirectoryHandle::open_root(&base)?.0;
        for component in &components[existing..] {
            let Some(name) = component.to_str() else {
                return Err(WorkspaceError::InvalidPath);
            };
            match handle.inspect(name)? {
                Some(info) if info.kind == EntryKind::Directory => {
                    handle = handle.open_dir(name)?;
                }
                Some(_) => return Err(WorkspaceError::AlreadyExists),
                None => {
                    match handle.create_dir_mode(name, PRIVATE_DIRECTORY_MODE) {
                        Ok(()) => {}
                        Err(WorkspaceError::AlreadyExists) => {}
                        Err(error) => return Err(error),
                    }
                    handle.sync()?;
                    handle = handle.open_dir(name)?;
                }
            }
        }
        let canonical = std::fs::canonicalize(path).map_err(|error| {
            WorkspaceError::io("canonicalize workspace root", Some(path), error)
        })?;
        let canonical_metadata = std::fs::symlink_metadata(&canonical).map_err(|error| {
            WorkspaceError::io("inspect workspace root", Some(&canonical), error)
        })?;
        if EntryIdentity::from_std_metadata(&canonical_metadata) != handle.identity() {
            return Err(WorkspaceError::Conflict);
        }
        let coordinator = coordinator_for(handle.identity());
        Ok(Self::from_handle(handle, canonical, coordinator, None))
    }
}

impl Workspace {
    pub async fn list_page(
        &self,
        path: &WorkspacePath,
        request: &DirectoryPageRequest,
        cancel: &CancellationToken,
    ) -> Result<DirectoryPage, WorkspaceError> {
        if cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let (limit, cursor, query) = request.parts();
        let workspace = self.clone();
        let requested = path.clone();
        let cursor = cursor.cloned();
        let query = query.map(str::to_owned);
        let cancel = cancel.clone();
        blocking("list directory page", move || {
            workspace.list_page_blocking(
                &requested,
                limit,
                cursor.as_ref(),
                query.as_deref(),
                &cancel,
            )
        })
        .await
    }

    pub async fn create_private_directory(
        &self,
        path: &WorkspacePath,
    ) -> Result<(), WorkspaceError> {
        if path.as_str().is_empty() {
            return Err(WorkspaceError::Protected);
        }
        let workspace = self.clone();
        let requested = path.clone();
        blocking("create private directory", move || {
            workspace.ensure_no_committed_record()?;
            if let Ok(existing) = workspace.resolve_directory(&requested) {
                existing.set_mode(PRIVATE_DIRECTORY_MODE)?;
                existing.sync()?;
                return Ok(());
            }
            let _guard = workspace.lock_structure(&[&requested])?;
            let mut handle = workspace.root().handle().try_clone()?;
            for segment in requested.segments() {
                match handle.inspect(segment)? {
                    Some(info) if info.kind == EntryKind::Directory => {
                        handle = handle.open_dir(segment)?;
                    }
                    Some(_) => return Err(WorkspaceError::AlreadyExists),
                    None => {
                        match handle.create_dir_mode(segment, PRIVATE_DIRECTORY_MODE) {
                            Ok(()) => {}
                            Err(WorkspaceError::AlreadyExists) => {}
                            Err(error) => return Err(error),
                        }
                        handle.sync()?;
                        handle = handle.open_dir(segment)?;
                    }
                }
            }
            handle.set_mode(PRIVATE_DIRECTORY_MODE)?;
            handle.sync()?;
            Ok(())
        })
        .await
    }

    pub async fn open_directory_root(
        &self,
        path: &WorkspacePath,
    ) -> Result<WorkspaceRoot, WorkspaceError> {
        let workspace = self.clone();
        let requested = path.clone();
        blocking("open directory root", move || {
            let handle = workspace.resolve_directory(&requested)?;
            let mut display = workspace.root().path().to_path_buf();
            for segment in requested.segments() {
                display.push(segment);
            }
            let prefix = workspace.root().coordinator_path(&requested)?;
            let coordinator_prefix = if prefix.as_str().is_empty() {
                None
            } else {
                Some(prefix)
            };
            Ok(WorkspaceRoot::from_handle(
                handle,
                display,
                workspace.root().coordinator().clone(),
                coordinator_prefix,
            ))
        })
        .await
    }

    fn list_page_blocking(
        &self,
        path: &WorkspacePath,
        limit: usize,
        cursor: Option<&DirectoryCursor>,
        query: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<DirectoryPage, WorkspaceError> {
        let limit = limit.clamp(MIN_PAGE_LIMIT, MAX_PAGE_LIMIT);
        let directory = self.resolve_directory(path)?;
        let root_identity = crate::platform::directory_identity(self.root().handle());
        let query = query
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .map(str::to_lowercase);
        let resume = match cursor {
            Some(cursor) => {
                let payload = decode_cursor(cursor)?;
                if payload.root != root_identity.as_str()
                    || payload.start != path.as_str()
                    || payload.query != query
                {
                    return Err(WorkspaceError::StaleCursor);
                }
                Some(payload.last)
            }
            None => None,
        };
        let mut state = PageState {
            query: query.as_deref(),
            resume: resume.as_deref(),
            limit,
            scanned: 0,
            entries: Vec::new(),
            last_scanned: None,
            stopped: false,
            cancel,
        };
        walk_page(&directory, path, 0, &mut state)?;
        let next = if state.stopped {
            state.last_scanned
        } else {
            None
        };
        Ok(DirectoryPage {
            entries: state.entries,
            next: next.map(|last| {
                encode_cursor(
                    root_identity.as_str(),
                    path.as_str(),
                    query.as_deref(),
                    last.as_str(),
                )
            }),
        })
    }
}

struct PageState<'a> {
    query: Option<&'a str>,
    resume: Option<&'a str>,
    limit: usize,
    scanned: usize,
    entries: Vec<DirectoryEntry>,
    last_scanned: Option<WorkspacePath>,
    stopped: bool,
    cancel: &'a CancellationToken,
}

fn walk_page(
    directory: &DirectoryHandle,
    prefix: &WorkspacePath,
    depth: usize,
    state: &mut PageState<'_>,
) -> Result<(), WorkspaceError> {
    if state.stopped {
        return Ok(());
    }
    if state.cancel.is_cancelled() {
        return Err(WorkspaceError::Cancelled);
    }
    let mut children = Vec::new();
    for entry in directory.entries()? {
        let entry = entry.map_err(|error| WorkspaceError::io("list directory", None, error))?;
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
        if crate::operations::is_temporary_name(&name) {
            continue;
        }
        children.push((name, entry_type));
    }
    children.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
    for (name, entry_type) in children {
        if state.stopped {
            break;
        }
        if state.cancel.is_cancelled() {
            return Err(WorkspaceError::Cancelled);
        }
        let Ok(entry_path) = prefix.join(&name) else {
            continue;
        };
        if let Some(resume) = state.resume {
            match compare_walk_order(entry_path.as_str(), resume) {
                std::cmp::Ordering::Equal => {
                    state.resume = None;
                    if entry_type == EntryType::Directory
                        && state.query.is_some()
                        && depth + 1 < MAX_SEARCH_DEPTH
                    {
                        match directory.open_dir(&name) {
                            Ok(child) => walk_page(&child, &entry_path, depth + 1, state)?,
                            Err(
                                WorkspaceError::NotFound
                                | WorkspaceError::Symlink
                                | WorkspaceError::UnsupportedEntry,
                            ) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    continue;
                }
                std::cmp::Ordering::Less => {
                    if entry_type == EntryType::Directory
                        && state.query.is_some()
                        && depth + 1 < MAX_SEARCH_DEPTH
                        && is_strict_prefix(entry_path.as_str(), resume)
                    {
                        match directory.open_dir(&name) {
                            Ok(child) => walk_page(&child, &entry_path, depth + 1, state)?,
                            Err(
                                WorkspaceError::NotFound
                                | WorkspaceError::Symlink
                                | WorkspaceError::UnsupportedEntry,
                            ) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    continue;
                }
                std::cmp::Ordering::Greater => {
                    state.resume = None;
                }
            }
        }
        state.scanned = state.scanned.saturating_add(1);
        state.last_scanned = Some(entry_path.clone());
        let mut emitted = false;
        match state.query {
            Some(query) => {
                if entry_type == EntryType::File
                    && entry_path.as_str().to_lowercase().contains(query)
                {
                    emitted = true;
                }
            }
            None => emitted = true,
        }
        if emitted {
            state
                .entries
                .push(DirectoryEntry::new(entry_path.clone(), entry_type));
        }
        if entry_type == EntryType::Directory
            && state.query.is_some()
            && depth + 1 < MAX_SEARCH_DEPTH
            && state.entries.len() < state.limit
            && state.scanned < MAX_PAGE_SCAN
        {
            match directory.open_dir(&name) {
                Ok(child) => walk_page(&child, &entry_path, depth + 1, state)?,
                Err(
                    WorkspaceError::NotFound
                    | WorkspaceError::Symlink
                    | WorkspaceError::UnsupportedEntry,
                ) => {}
                Err(error) => return Err(error),
            }
        }
        if state.entries.len() >= state.limit || state.scanned >= MAX_PAGE_SCAN {
            state.stopped = true;
        }
    }
    Ok(())
}

fn compare_walk_order(left: &str, right: &str) -> std::cmp::Ordering {
    let mut left_segments = left.split('/');
    let mut right_segments = right.split('/');
    loop {
        match (left_segments.next(), right_segments.next()) {
            (Some(l), Some(r)) => match l.as_bytes().cmp(r.as_bytes()) {
                std::cmp::Ordering::Equal => continue,
                ordering => return ordering,
            },
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
        }
    }
}

fn is_strict_prefix(prefix: &str, text: &str) -> bool {
    text.starts_with(prefix) && text.as_bytes().get(prefix.len()) == Some(&b'/')
}

struct CursorPayload {
    root: String,
    start: String,
    query: Option<String>,
    last: String,
}

fn encode_cursor(root: &str, start: &str, query: Option<&str>, last: &str) -> DirectoryCursor {
    let mut payload = String::new();
    push_field(&mut payload, root);
    push_field(&mut payload, start);
    push_field(&mut payload, query.unwrap_or(""));
    push_field(&mut payload, last);
    DirectoryCursor::from_text(hex_encode(payload.as_bytes()))
}

fn decode_cursor(cursor: &DirectoryCursor) -> Result<CursorPayload, WorkspaceError> {
    let bytes = hex_decode(cursor.as_str()).ok_or(WorkspaceError::StaleCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| WorkspaceError::StaleCursor)?;
    let mut rest = text.as_str();
    let root = take_field(&mut rest)?;
    let start = take_field(&mut rest)?;
    let query = take_field(&mut rest)?;
    let last = take_field(&mut rest)?;
    if !rest.is_empty() {
        return Err(WorkspaceError::StaleCursor);
    }
    Ok(CursorPayload {
        root,
        start,
        query: (!query.is_empty()).then_some(query),
        last,
    })
}

fn push_field(payload: &mut String, value: &str) {
    payload.push_str(&value.len().to_string());
    payload.push(':');
    payload.push_str(value);
}

fn take_field(rest: &mut &str) -> Result<String, WorkspaceError> {
    let Some((length, tail)) = rest.split_once(':') else {
        return Err(WorkspaceError::StaleCursor);
    };
    let length = length
        .parse::<usize>()
        .map_err(|_| WorkspaceError::StaleCursor)?;
    if tail.len() < length || !tail.is_char_boundary(length) {
        return Err(WorkspaceError::StaleCursor);
    }
    let (value, remaining) = tail.split_at(length);
    *rest = remaining;
    Ok(value.to_owned())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let mut digits = text.bytes();
    while let (Some(high), Some(low)) = (digits.next(), digits.next()) {
        let high = hex_digit(high)?;
        let low = hex_digit(low)?;
        bytes.push((high << 4) | low);
    }
    Some(bytes)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn is_lowercase_hex(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn open_directory_root_inherits_parent_coordinator() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let assets = WorkspacePath::parse("assets").expect("path");
        workspace.create_directory(&assets).await.expect("create");
        let child_root = workspace
            .open_directory_root(&assets)
            .await
            .expect("child root");
        let child = Workspace::new(child_root);
        assert!(std::sync::Arc::ptr_eq(
            workspace.coordinator(),
            child.coordinator()
        ));
    }

    #[tokio::test]
    async fn open_directory_root_isolates_and_aligns_coordinator_paths() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let assets = WorkspacePath::parse("assets").expect("assets");
        workspace.create_directory(&assets).await.expect("create");
        let child_root = workspace
            .open_directory_root(&assets)
            .await
            .expect("child root");
        let child = Workspace::new(child_root);
        let child_file = WorkspacePath::parse("data.json").expect("child file");
        let root_file = WorkspacePath::parse("data.json").expect("root file");
        let cancel = CancellationToken::new();

        child
            .write(&child_file, b"child", crate::files::WriteMode::CreateNew)
            .await
            .expect("write child file");
        workspace
            .write(&root_file, b"root", crate::files::WriteMode::CreateNew)
            .await
            .expect("write root file");

        let parent_structural = workspace
            .lock_structure(&[&assets])
            .expect("parent structural lock on assets");
        assert!(matches!(
            child.read(&child_file, &cancel).await,
            Err(WorkspaceError::Busy)
        ));
        drop(parent_structural);

        let child_structural = child
            .lock_structure(&[&child_file])
            .expect("child structural lock on data.json");
        assert!(workspace.read(&root_file, &cancel).await.is_ok());
        assert!(matches!(
            workspace
                .read(
                    &WorkspacePath::parse("assets/data.json").expect("full path"),
                    &cancel
                )
                .await,
            Err(WorkspaceError::Busy)
        ));
        drop(child_structural);
    }
}
