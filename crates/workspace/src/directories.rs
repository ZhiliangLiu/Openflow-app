use std::path::Path;

use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::files::DirectoryEntry;
use crate::files::FileContent;
use crate::files::Workspace;
use crate::path::WorkspacePath;
use crate::platform::WorkspaceRoot;

const MIN_PAGE_LIMIT: usize = 1;
const MAX_PAGE_LIMIT: usize = 50;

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
}

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct DirectoryPageRequest {
    limit: usize,
    cursor: Option<DirectoryCursor>,
    query: Option<String>,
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
        let _ = path;
        Err(WorkspaceError::UnsupportedFilesystem)
    }
}

impl Workspace {
    pub async fn read_limited(
        &self,
        path: &WorkspacePath,
        max_bytes: u64,
        cancel: &CancellationToken,
    ) -> Result<FileContent, WorkspaceError> {
        let _ = (path, max_bytes, cancel);
        Err(WorkspaceError::UnsupportedFilesystem)
    }

    pub async fn list_page(
        &self,
        path: &WorkspacePath,
        request: &DirectoryPageRequest,
        cancel: &CancellationToken,
    ) -> Result<DirectoryPage, WorkspaceError> {
        let _ = (path, request.parts(), cancel);
        Err(WorkspaceError::UnsupportedFilesystem)
    }

    pub async fn create_private_directory(
        &self,
        path: &WorkspacePath,
    ) -> Result<(), WorkspaceError> {
        let _ = path;
        Err(WorkspaceError::UnsupportedFilesystem)
    }

    pub async fn open_directory_root(
        &self,
        path: &WorkspacePath,
    ) -> Result<WorkspaceRoot, WorkspaceError> {
        let _ = path;
        Err(WorkspaceError::UnsupportedFilesystem)
    }
}

fn is_lowercase_hex(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}
