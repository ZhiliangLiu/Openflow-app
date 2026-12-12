use std::io;
use std::path::Path;
use std::path::PathBuf;

use types::AppError;
use types::ErrorCode;

use crate::path::WorkspacePath;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WorkspaceError {
    #[error("invalid workspace path")]
    InvalidPath,
    #[error("path is outside the workspace root")]
    OutsideRoot,
    #[error("symbolic links are not allowed")]
    Symlink,
    #[error("the filesystem does not support this operation")]
    UnsupportedFilesystem,
    #[error("the entry type is not supported")]
    UnsupportedEntry,
    #[error("the entry was not found")]
    NotFound,
    #[error("the entry already exists")]
    AlreadyExists,
    #[error("the entry is busy")]
    Busy,
    #[error("the project is in use")]
    ProjectInUse,
    #[error("the file revision does not match")]
    Conflict,
    #[error("the project journal needs recovery")]
    RecoveryRequired,
    #[error("the file changed while it was being read")]
    FileChanged,
    #[error("the copy did not complete")]
    CopyIncomplete {
        target: WorkspacePath,
        #[source]
        source: Box<WorkspaceError>,
    },
    #[error("the operation is protected")]
    Protected,
    #[error("the settings file is corrupt")]
    SettingsCorrupt,
    #[error("the settings value is invalid")]
    InvalidSettingsValue,
    #[error("the archive exceeds a limit")]
    ArchiveLimit,
    #[error("the archive is invalid")]
    InvalidArchive,
    #[error("the byte range is invalid")]
    InvalidRange,
    #[error("the file is too large")]
    FileTooLarge,
    #[error("permission denied")]
    PermissionDenied,
    #[error("file operation failed")]
    Io {
        operation: &'static str,
        path: Option<PathBuf>,
        #[source]
        source: io::Error,
    },
    #[error("the operation was cancelled")]
    Cancelled,
    #[error("the requested name is ambiguous")]
    AmbiguousAlias,
    #[error("the name is invalid")]
    InvalidName,
    #[error("the cursor is stale")]
    StaleCursor,
}

impl WorkspaceError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidPath => ErrorCode::from_static("workspace.invalid_path"),
            Self::OutsideRoot => ErrorCode::from_static("workspace.outside_root"),
            Self::Symlink => ErrorCode::from_static("workspace.symlink_rejected"),
            Self::UnsupportedFilesystem => {
                ErrorCode::from_static("workspace.unsupported_filesystem")
            }
            Self::UnsupportedEntry => ErrorCode::from_static("workspace.unsupported_entry"),
            Self::NotFound => ErrorCode::from_static("workspace.not_found"),
            Self::AlreadyExists => ErrorCode::from_static("workspace.already_exists"),
            Self::Busy => ErrorCode::from_static("workspace.busy"),
            Self::ProjectInUse => ErrorCode::from_static("workspace.project_in_use"),
            Self::Conflict => ErrorCode::from_static("workspace.revision_conflict"),
            Self::RecoveryRequired => ErrorCode::from_static("workspace.recovery_required"),
            Self::FileChanged => ErrorCode::from_static("workspace.file_changed"),
            Self::CopyIncomplete { .. } => ErrorCode::from_static("workspace.copy_incomplete"),
            Self::Protected => ErrorCode::from_static("workspace.protected"),
            Self::SettingsCorrupt => ErrorCode::from_static("workspace.settings_corrupt"),
            Self::InvalidSettingsValue => {
                ErrorCode::from_static("workspace.invalid_settings_value")
            }
            Self::ArchiveLimit => ErrorCode::from_static("workspace.archive_limit"),
            Self::InvalidArchive => ErrorCode::from_static("workspace.invalid_archive"),
            Self::InvalidRange => ErrorCode::from_static("workspace.invalid_range"),
            Self::FileTooLarge => ErrorCode::from_static("workspace.file_too_large"),
            Self::PermissionDenied => ErrorCode::from_static("workspace.permission_denied"),
            Self::Io { .. } => ErrorCode::from_static("workspace.io"),
            Self::Cancelled => ErrorCode::from_static("workspace.cancelled"),
            Self::AmbiguousAlias => ErrorCode::from_static("workspace.ambiguous_alias"),
            Self::InvalidName => ErrorCode::from_static("workspace.invalid_name"),
            Self::StaleCursor => ErrorCode::from_static("workspace.stale_cursor"),
        }
    }

    pub(crate) fn io(
        operation: &'static str,
        path: Option<&Path>,
        source: io::Error,
    ) -> WorkspaceError {
        match source.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::AlreadyExists => Self::AlreadyExists,
            io::ErrorKind::NotADirectory | io::ErrorKind::IsADirectory => Self::UnsupportedEntry,
            io::ErrorKind::WouldBlock => Self::Busy,
            io::ErrorKind::Unsupported => Self::UnsupportedFilesystem,
            _ => Self::Io {
                operation,
                path: path.map(Path::to_path_buf),
                source,
            },
        }
    }
}

impl From<WorkspaceError> for AppError {
    fn from(error: WorkspaceError) -> Self {
        let retryable = matches!(error, WorkspaceError::Busy);
        AppError::builder(error.code())
            .retryable(retryable)
            .source(error)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn every_variant_has_a_stable_code() {
        let errors = [
            WorkspaceError::InvalidPath,
            WorkspaceError::OutsideRoot,
            WorkspaceError::Symlink,
            WorkspaceError::UnsupportedFilesystem,
            WorkspaceError::UnsupportedEntry,
            WorkspaceError::NotFound,
            WorkspaceError::AlreadyExists,
            WorkspaceError::Busy,
            WorkspaceError::ProjectInUse,
            WorkspaceError::Conflict,
            WorkspaceError::RecoveryRequired,
            WorkspaceError::FileChanged,
            WorkspaceError::Protected,
            WorkspaceError::SettingsCorrupt,
            WorkspaceError::InvalidSettingsValue,
            WorkspaceError::ArchiveLimit,
            WorkspaceError::InvalidArchive,
            WorkspaceError::InvalidRange,
            WorkspaceError::FileTooLarge,
            WorkspaceError::PermissionDenied,
            WorkspaceError::Cancelled,
            WorkspaceError::AmbiguousAlias,
            WorkspaceError::InvalidName,
            WorkspaceError::StaleCursor,
        ];
        for error in errors {
            let code = error.code();
            assert!(code.as_str().starts_with("workspace."));
            assert!(ErrorCode::parse(code.as_str()).is_ok());
        }
        let incomplete = WorkspaceError::CopyIncomplete {
            target: WorkspacePath::parse("a").expect("path"),
            source: Box::new(WorkspaceError::Cancelled),
        };
        assert_eq!(incomplete.code().as_str(), "workspace.copy_incomplete");
        let io = WorkspaceError::io(
            "read",
            Some(Path::new("private")),
            io::Error::other("PRIVATE_MARKER"),
        );
        assert_eq!(io.code().as_str(), "workspace.io");
        assert!(!io.to_string().contains("PRIVATE_MARKER"));
        assert!(!io.to_string().contains("private"));
    }

    #[test]
    fn io_errors_map_to_specific_variants() {
        for (kind, expected) in [
            (io::ErrorKind::NotFound, "workspace.not_found"),
            (
                io::ErrorKind::PermissionDenied,
                "workspace.permission_denied",
            ),
            (io::ErrorKind::AlreadyExists, "workspace.already_exists"),
            (io::ErrorKind::NotADirectory, "workspace.unsupported_entry"),
            (io::ErrorKind::IsADirectory, "workspace.unsupported_entry"),
            (io::ErrorKind::WouldBlock, "workspace.busy"),
        ] {
            let error = WorkspaceError::io("test", None, io::Error::from(kind));
            assert_eq!(error.code().as_str(), expected);
        }
    }

    #[test]
    fn busy_is_retryable_and_keeps_source() {
        let app_error: AppError = WorkspaceError::Busy.into();
        assert!(app_error.retryable());
        assert!(app_error.source().is_some());
    }
}
