pub use crate::archive::ArchiveLimits;
pub use crate::archive::ArchiveTreeEntry;
pub use crate::archive::ArchiveTreeInspection;
pub use crate::archive::StagedProject;
pub use crate::directories::DirectoryCursor;
pub use crate::directories::DirectoryIdentity;
pub use crate::directories::DirectoryPage;
pub use crate::directories::DirectoryPageRequest;
pub use crate::error::WorkspaceError;
pub use crate::export::ArchiveProgress;
pub use crate::export::ArchiveProgressSink;
pub use crate::export::ExportOptions;
pub use crate::export::ExportSummary;
pub use crate::export::project_directory_name;
pub use crate::files::DirectoryEntry;
pub use crate::files::DirectoryManifest;
pub use crate::files::DirectoryManifestEntry;
pub use crate::files::EntryType;
pub use crate::files::FileContent;
pub use crate::files::FileDigest;
pub use crate::files::FileIdentity;
pub use crate::files::FileInfo;
pub use crate::files::FileMetadata;
pub use crate::files::FileRevision;
pub use crate::files::StagedInput;
pub use crate::files::Workspace;
pub use crate::files::WriteMode;
pub use crate::files::WriteOptions;
pub use crate::journal::JournalFault;
pub use crate::journal::LocalState;
pub use crate::journal::LocalStateStatus;
pub use crate::journal::ProjectChange;
pub use crate::journal::ProjectWriteBatch;
pub use crate::journal::PublishReceipt;
pub use crate::journal::PublishedRevision;
pub use crate::journal::RecoveryConflict;
pub use crate::journal::RecoveryReport;
pub use crate::lease::ProjectEditLease;
pub use crate::operations::DeletionApproval;
pub use crate::operations::DeletionTarget;
pub use crate::operations::ImportedFile;
pub use crate::operations::MAX_TRUSTED_IMPORT_BYTES;
pub use crate::path::WorkspacePath;
pub use crate::platform::WorkspaceEntryKey;
pub use crate::platform::WorkspaceRoot;
pub use crate::private_temporary::PrivateTemporaryDirectory;
pub use crate::private_temporary::PrivateTemporaryRoot;
pub use crate::repository::BlobId;
pub use crate::repository::CheckpointRequest;
pub use crate::repository::CheckpointSummary;
pub use crate::repository::CommitId;
pub use crate::repository::PROJECT_GITIGNORE;
pub use crate::repository::RepositoryAuthor;
pub use crate::repository::RepositoryBlob;
pub use crate::repository::RepositoryCommit;
pub use crate::repository::RepositoryHistoryPage;
pub use crate::repository::RepositoryHistoryRequest;
pub use crate::repository::RepositoryInit;
pub use crate::repository::RepositoryTreeEntry;
pub use crate::settings::ProjectEntry;
pub use crate::settings::ProjectRegistry;
pub use crate::settings::SettingsRevision;
pub use crate::settings::SettingsStore;
pub use crate::settings_watch::SettingsChange;
pub use crate::settings_watch::SettingsWatcher;
pub use crate::watch::WorkspaceChange;
pub use crate::watch::WorkspaceWatcher;

#[cfg(test)]
mod tests {
    use crate::directories::DirectoryCursor;
    use crate::directories::DirectoryIdentity;
    use crate::directories::DirectoryPageRequest;
    use crate::error::WorkspaceError;
    use crate::files::WriteOptions;

    #[test]
    fn write_options_default_is_not_owner_only() {
        let (owner_only, cancel, expected_entry) = WriteOptions::default().into_parts();
        assert!(!owner_only);
        assert!(cancel.is_none());
        assert!(expected_entry.is_none());
        assert!(WriteOptions::default().owner_only().into_parts().0);
    }

    #[test]
    fn directory_page_limit_is_clamped_to_fifty() {
        assert_eq!(DirectoryPageRequest::new(0).parts().0, 1);
        assert_eq!(DirectoryPageRequest::new(1).parts().0, 1);
        assert_eq!(DirectoryPageRequest::new(50).parts().0, 50);
        assert_eq!(DirectoryPageRequest::new(51).parts().0, 50);
        assert_eq!(DirectoryPageRequest::new(usize::MAX).parts().0, 50);
    }

    #[test]
    fn directory_page_default_limit_is_twenty() {
        assert_eq!(DirectoryPageRequest::default().parts().0, 20);
    }

    #[test]
    fn directory_identity_rejects_malformed_text() {
        for text in [
            "", "1", ":", "1:", ":1", "1:2:3", " 1:2", "1:2 ", "0x1:2", "A:2", "1:B",
        ] {
            assert!(DirectoryIdentity::parse(text).is_err(), "accepted {text:?}");
        }
        assert_eq!(
            DirectoryIdentity::parse("1a:2b")
                .expect("identity")
                .as_str(),
            "1a:2b"
        );
    }

    #[test]
    fn directory_cursor_rejects_malformed_text() {
        for text in ["", "0", "abc", "zz", "ab cd", "AB", "0x12"] {
            assert!(DirectoryCursor::parse(text).is_err(), "accepted {text:?}");
        }
        assert_eq!(
            DirectoryCursor::parse("00ff").expect("cursor").as_str(),
            "00ff"
        );
    }

    #[test]
    fn error_codes_are_stable() {
        for (error, code) in [
            (WorkspaceError::AmbiguousAlias, "workspace.ambiguous_alias"),
            (WorkspaceError::InvalidName, "workspace.invalid_name"),
            (WorkspaceError::StaleCursor, "workspace.stale_cursor"),
        ] {
            assert_eq!(error.code().as_str(), code);
        }
    }
}
