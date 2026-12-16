mod access;
mod archive;
mod directories;
mod error;
mod export;
mod files;
mod journal;
mod lease;
mod operations;
mod path;
mod platform;
mod private_temporary;
mod repository;
mod settings;
mod settings_watch;
mod watch;

pub mod contracts;

pub use contracts::*;

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "workspace.checkpoint_marker_cleanup_failed",
    "workspace.checkpoint_marker_temp_cleanup_failed",
    "workspace.checkpoint_marker_update_failed",
    "workspace.directory_sync_failed",
    "workspace.executable_archive_staged",
    "workspace.file_publish_sync_failed",
    "workspace.file_published",
    "workspace.import_finished",
    "workspace.import_sync_failed",
    "workspace.journal_directory_sync_failed",
    "workspace.journal_record_cleanup_failed",
    "workspace.journal_temporary_cleanup_failed",
    "workspace.operation",
    "workspace.partial_repository_staging_cleanup_failed",
    "workspace.perf_list",
    "workspace.perf_slow_operation",
    "workspace.private_temporary_cleanup_failed",
    "workspace.private_temporary_cleanup_thread_unavailable",
    "workspace.private_temporary_directories_swept",
    "workspace.project_archive_staged",
    "workspace.project_batch_publication_blocked_by_unrecovered_journal",
    "workspace.project_batch_publication_needs_journal_recovery",
    "workspace.project_batch_published",
    "workspace.project_export_cleanup_failed",
    "workspace.project_export_cleanup_skipped",
    "workspace.project_export_directory_sync_failed",
    "workspace.project_exported",
    "workspace.project_journal_recovery_finished",
    "workspace.project_journal_recovery_requires_attention",
    "workspace.project_lock_acquired",
    "workspace.project_lock_release_failed",
    "workspace.project_published",
    "workspace.rename_rollback_failed",
    "workspace.repository_initialization_sync_failed",
    "workspace.root_opened",
    "workspace.settings_reload_failed",
    "workspace.settings_reloaded",
    "workspace.settings_saved",
    "workspace.settings_watch_channel_closed",
    "workspace.settings_watch_started",
    "workspace.settings_watch_stopped",
    "workspace.staged_input_cleanup_failed",
    "workspace.staged_project_cleanup_failed",
    "workspace.staged_project_cleanup_skipped",
    "workspace.staged_project_cleanup_sync_failed",
    "workspace.staged_project_cleanup_thread_unavailable",
    "workspace.staged_project_cleanup_unavailable",
    "workspace.staged_project_sync_failed",
    "workspace.stale_temporaries_removed",
    "workspace.stale_temporary_cleanup_failed",
    "workspace.temporary_file_cleanup_failed",
    "workspace.watcher_needs_rescan",
])
.with_numeric_fields(&[
    "archive_bytes",
    "entries",
    "operation",
    "queue_us",
    "read_us",
    "state_lock_us",
    "threshold_ms",
    "total_ms",
]);
