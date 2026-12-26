mod adapters;
mod adoption_binding;
mod agent_queries;
mod asset_library;
mod assistant_commands;
mod builtin_assets;
pub mod contracts;
pub mod creative_workflow;
mod credentials;
mod directories;
mod documents;
mod generating_nodes;
mod local_compositor;
mod media_generation;
pub mod model_capability;
mod operations;
mod perf;
mod personalization;
pub mod playback;

mod platform_entry;
mod plugin_assistant;
mod plugins_runtime;
mod project;
mod project_checks;
mod project_history;
mod project_library;
mod project_overview;
mod project_transaction;
mod project_trash;
mod prompt_help;
mod prompt_policy;
mod prompt_readback;
mod prompt_translation;
mod provider_settings;
mod runtime;
mod scratch;
mod seam_repair;
mod semantic;
mod semantic_canvas;
mod semantic_recipe;
mod semantic_run;
mod startup;
mod tasks;
mod template_catalog;
mod text_search;
mod updates;
mod watcher;

#[cfg(feature = "test-support")]
pub mod test_support;

pub use crate::adapters::plugin_http::PluginHttpCall;
pub use contracts::*;
pub use text_search::is_binary_extension;
pub use creative_workflow::{CreativeWorkflowService, FilmPreviewFile};
pub use project_history::{
    CheckpointOrigin, HistoryEntry, HistoryPage, HistoryQuery, IDLE_CHECKPOINT_DELAY,
    RepositoryStatus, RestoreAction, RestoreChange, RestoreMedia, RestoreMediaStatus, RestorePlan,
    RestoreScope, RestoreTarget,
};
pub use project_transaction::{
    AgentEditConflict, AgentEditError, AgentTurnKey, ProjectEpoch, ProjectPatch,
    ProjectTransaction, TransactionId, TransactionReceipt,
};
pub use project_trash::{
    MediaTrashCandidate, MediaTrashRequest, TrashEntry, TrashId, TrashMoveReport, TrashPage,
    TrashPurgeApproval, TrashQuery, TrashReason, TrashReport, TrashRestoreOutcome,
    TrashRestoreReport,
};
pub use prompt_readback::{
    PromptReadback, PromptReadbackInput, PromptReadbackLine, PromptReadbackMismatch,
    PromptReadbackRequest, PromptReadbackView,
};
pub use prompt_translation::PromptTranslator;
pub use runtime::AppHandle;
pub use seam_repair::{
    SeamRepairBlock, SeamRepairOption, SeamRepairPlan, SeamRepairReceipt, SeamRepairRequest,
    SeamRepairRoute, SeamRepairStatus,
};
pub use semantic::{
    ContinuityIssue, ContinuityShot, ContinuityVariant, ContinuityView, EntityMediaDeleteReceipt,
    ManifestOverview, ProjectLocalState, SemanticRenameRequest, SemanticSnapshot, StoryboardJoin,
};
pub use semantic_canvas::{
    SEAM_PREVIEW, SeamEdge, SeamFrame, SeamInput, SeamJoin, SeamShot, VideoSeam,
};
pub use semantic_run::{
    PreparedSemanticGeneration, PreparedSemanticRequest, SemanticProviderIdentity,
    SemanticProviderRequest, SemanticRunScope, reject_automatic_cascade_for_agent,
};
pub use startup::App;
pub use template_catalog::{TemplateDocument, TemplateEntry, TemplateKind, TemplateScope};
pub use watcher::WatchBatchMetrics;

pub(crate) use documents::DocumentSlot;
pub(crate) use logging::LogGuard;
pub(crate) use runtime::{Project, Shared, State, app_error, join_error};
pub(crate) use std::collections::HashMap;
pub(crate) use std::sync::{Arc, Mutex as StateMutex, Weak};
pub(crate) use std::time::Duration;
pub(crate) use tokio::sync::{Mutex, broadcast};
pub(crate) use workspace::{
    ProjectEditLease, ProjectRegistry, Workspace, WorkspaceEntryKey, WorkspaceError, WorkspaceRoot,
};

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "app.agent_run_stop_on_close_skipped",
    "app.agent_run_stop_on_shutdown_skipped",
    "app.agent_run_stop_skipped",
    "app.agent_session_close_on_project_close_skipped",
    "app.agent_session_close_on_shutdown_skipped",
    "app.agent_session_deleted",
    "app.agent_turn_history_exceeded_the_memory_budget",
    "app.agent_turn_history_is_sealed",
    "app.assemble_film_temporary_cleanup_failed",
    "app.assemble_film_temporary_inspection_failed",
    "app.assemble_film_temporary_path_is_invalid",
    "app.asset_import_result_was_not_recorded",
    "app.automation_shutdown_skipped",
    "app.assets_imported",
    "app.bridge_temp_cleanup_after_failed_commit_skipped",
    "app.browser_plugin_close_notification_failed",
    "app.browser_plugin_download_notification_failed",
    "app.canvas_local_state_rekey_failed",
    "app.capability_unavailable",
    "app.cascade_rerun_budget_reservation_release_failed",
    "app.chat_image_imported",
    "app.close_checkpoint_failed",
    "app.configured_ffprobe_is_unavailable",
    "app.connector_approval_resolved",
    "app.connector_browser_close_failed_on_project_close",
    "app.connector_browser_close_failed_on_project_switch",
    "app.connector_browser_input_release_failed",
    "app.connector_browser_owner_close_failed",
    "app.connector_browser_profile_cleanup_failed",
    "app.connector_browser_recycled",
    "app.connector_browser_shutdown_failed",
    "app.connector_browser_state_changed",
    "app.connector_client_close_failed",
    "app.connector_client_recycled",
    "app.connector_clients_shutdown_failed",
    "app.connector_grant_recorded",
    "app.connector_server_authorization_failed",
    "app.connector_server_configuration_rejected",
    "app.connector_server_unavailable",
    "app.connector_settings_applied",
    "app.connector_settings_conflict",
    "app.connector_tool_catalog_unavailable",
    "app.connector_tools_skipped_for_agent_run",
    "app.connector_tools_unavailable",
    "app.created_project_directory_inspection_failed",
    "app.created_project_directory_retained",
    "app.credential_cleanup_failed",
    "app.credential_rollback_failed",
    "app.document_reloaded",
    "app.document_save_failed",
    "document.perf_open",
    "document.perf_slow_operation",
    "app.expired_project_trash_purged",
    "app.failed_to_prepare_staged_bundle_cleanup",
    "app.failed_to_remove_a_partially_written_upload_snapshot",
    "app.failed_to_remove_bundle_directory",
    "app.failed_to_remove_an_adopted_browser_capture",
    "app.failed_to_remove_staged_bundle_directory_after_error",
    "app.file_cache_delete_failed",
    "app.file_cache_directory_failed",
    "app.file_cache_key_is_invalid",
    "app.file_cache_read_failed",
    "app.file_cache_record_could_not_be_encoded",
    "app.file_cache_record_is_invalid",
    "app.file_cache_write_failed",
    "app.file_revision_refresh_skipped",
    "app.film_preview_cache_entry_ignored",
    "app.film_preview_cache_entry_metadata_failed",
    "app.film_preview_cache_entry_removal_failed",
    "app.film_preview_cache_eviction_failed",
    "app.idle_checkpoint_failed",
    "app.initial_semantic_snapshot_watch_refresh_failed",
    "app.instructions_file_read_failed",
    "app.invalid_trash_entry_ignored",
    "app.legacy_connector_settings_imported",
    "app.legacy_personalization_document_skipped",
    "app.local_state_update_after_entry_deletion_failed",
    "app.media_balance_query_finished",
    "app.media_builtin_provider_registration_skipped",
    "app.media_moved_to_project_trash",
    "app.media_plugin_registration_skipped",
    "app.media_project_drain_timed_out",
    "app.media_providers_ready",
    "app.media_shutdown_drain_timed_out",
    "app.media_template_provider_registration_skipped",
    "app.migration_output_fingerprint_source_path_is_invalid",
    "app.migration_output_fingerprint_unavailable",
    "app.migration_report_could_not_be_read",
    "app.migration_source_state_save_failed",
    "app.model_discovery_failed",
    "app.model_discovery_finished",
    "app.model_stream_file_cache_unavailable",
    "app.pending_agent_turn_history_exceeded_the_memory_budget",
    "app.personalization_document_migrated",
    "app.personalization_document_unavailable",
    "app.personalization_document_updated",
    "app.personalization_memory_deleted",
    "app.playback_cache_entry_metadata_failed",
    "app.playback_cache_entry_outside_the_cache_directory_ignored",
    "app.playback_cache_entry_removal_failed",
    "app.plugin_binding_runtime_generation_already_initialized",
    "app.plugin_coordinator_runtime_already_initialized",
    "app.plugin_coordinator_shared_handle_already_initialized",
    "app.plugin_generation_unload_failed",
    "app.plugin_generation_unload_timed_out",
    "app.plugin_install_rollback_cleanup_failed",
    "app.plugin_host_already_initialized",
    "app.plugin_host_services_already_initialized",
    "app.plugin_http_failed",
    "app.plugin_http_finished",
    "app.plugin_node_action_cancel_failed",
    "app.plugin_node_cancellation_failed",
    "app.plugin_package_sweep_failed",
    "app.plugin_skipped",
    "app.plugin_storage_operation_failed",
    "app.pre_start_agent_run_stop_skipped",
    "app.project_archive_cleanup_failed",
    "app.project_checkpoint_created",
    "app.project_clone_cancelled",
    "app.project_clone_failed",
    "app.project_clone_finished",
    "app.project_clone_started",
    "app.project_closed",
    "app.project_closed_discarding_unsaved_edits",
    "app.project_creation_cleanup_preparation_failed",
    "app.project_creation_cleanup_read_failed",
    "app.project_creation_cleanup_removal_failed",
    "app.project_export_cancelled",
    "app.project_export_failed",
    "app.project_export_finished",
    "app.project_export_started",
    "app.project_forgotten",
    "app.project_open_failed",
    "app.project_opened",
    "app.project_registered",
    "app.project_registration_name_refresh_failed",
    "app.project_renamed",
    "app.project_repository_unavailable",
    "app.project_text_replace_finished",
    "app.project_text_search_finished",
    "app.project_trash_entry_digest_mismatch_purged",
    "app.project_trash_expiry_failed_on_open",
    "app.project_trash_purged",
    "app.prompt_help_attachment_stat_failed",
    "app.prompt_help_image_unavailable",
    "app.prompt_help_neighbor_shots_unavailable",
    "app.prompt_help_session_detach_failed",
    "app.prompt_help_session_detach_skipped_running",
    "app.prompt_help_session_detached",
    "app.prompt_help_session_rename_failed",
    "app.prompt_help_session_rename_skipped_running",
    "app.prompt_help_session_rename_target_exists",
    "app.prompt_help_session_renamed",
    "app.provider_credential_unavailable",
    "app.provider_settings_cleared",
    "app.provider_settings_updated",
    "app.registered_project_export_failed",
    "app.refused_unexpected_bundle_directory_removal",
    "app.registered_project_export_finished",
    "app.remembered_project_is_a_legacy_project",
    "app.semantic_candidate_trash_update_failed",
    "app.semantic_clip_materializer_unavailable",
    "app.semantic_clip_staging_root_unavailable",
    "app.semantic_media_checkpoint_identity_differs_resuming_saved_state_without_resubmitting",
    "app.semantic_media_digest_failed",
    "app.semantic_media_fact_cache_eviction_failed",
    "app.semantic_media_fact_cache_read_failed",
    "app.semantic_media_fact_cache_write_failed",
    "app.semantic_media_mark_terminal_failed",
    "app.semantic_media_facts_backend_unavailable",
    "app.semantic_media_facts_collected",
    "app.semantic_media_facts_discarded_after_a_watch_change",
    "app.semantic_media_resume_refused_remote_query",
    "app.semantic_project_created",
    "app.semantic_rescan_after_command_failed",
    "app.semantic_snapshot_watch_refresh_failed",
    "app.semantic_source_discovery_skipped_an_unreadable_file",
    "app.semantic_sources_removed",
    "app.semantic_task_record_skipped",
    "app.semantic_task_record_update_failed",
    "app.semantic_task_recovery_listing_failed",
    "app.semantic_task_recovery_path_rejected",
    "app.semantic_task_recovery_reached_the_record_limit",
    "app.semantic_task_terminal_record_update_failed",
    "app.semantic_update_path_ignored",
    "app.settings_loaded",
    "app.skill_directory_unavailable",
    "app.skill_file_unavailable",
    "app.skill_reference_unavailable",
    "app.skipping_unreadable_memory_entry",
    "app.started",
    "app.stopped",
    "app.synchronous_connector_approval_called_on_async_runtime_use_resolve_connector_approval",
    "app.task_finished",
    "app.scratch_move_rekey_failed",
    "app.scratch_session_cleanup_failed",
    "app.scratch_session_directory_cleanup_failed",
    "app.scratch_session_directory_scan_failed",
    "app.scratch_sweep_list_failed",
    "app.scratch_sweep_remove_failed",
    "app.scratch_sweep_stat_failed",
    "app.task_registered",
    "app.tasks_cleared",
    "app.template_directory_unavailable",
    "app.template_file_unavailable",
    "app.template_read_unavailable",
    "app.text_model_choices_skipped_a_duplicate_provider",
    "app.text_model_choices_skipped_an_invalid_provider",
    "app.title_card_drawtext_probe_failed",
    "app.title_card_font_lookup_failed",
    "app.title_card_preview_cleanup_failed",
    "app.title_card_preview_eviction_failed",
    "app.title_card_temporary_cleanup_failed",
    "app.trash_expiry_failed_on_close",
    "app.undo_step_exceeds_the_memory_budget",
    "app.web_connector_tools_unavailable",
    "app.workspace_indexed",
])
.with_numeric_fields(&[
    "archive_bytes",
    "close_prev_ms",
    "current",
    "decode_us",
    "discover_ms",
    "entries",
    "entries_deleted",
    "failed",
    "file_count",
    "files",
    "imported",
    "matches",
    "operation",
    "prepare_ms",
    "previous",
    "queue_us",
    "read_us",
    "recover_tasks_ms",
    "registry_ms",
    "remaining",
    "resolve_plan_ms",
    "servers",
    "settle_ms",
    "skipped",
    "snapshot_ms",
    "state_lock_us",
    "stopped",
    "threshold_ms",
    "total_ms",
    "version",
    "watch_ms",
    "workspace_open_ms",
]);
