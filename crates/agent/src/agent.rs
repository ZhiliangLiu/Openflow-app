mod attachments;
mod automation;
mod automation_tool;
mod builtin_tools;
mod codex;
mod codex_tools;
mod compaction;
mod context;
pub mod contracts;
mod execution;
pub mod extensions;
mod memory;
mod mentions;
mod model_client;
mod modes;
mod patch;
pub mod plugin_audit;
pub(crate) mod prompt_v1_5;
pub(crate) mod request_view;
mod runtime;
mod sandbox;
mod schedule;
mod session;
mod session_list;
pub(crate) mod stream_gate_v1_5;
mod team;
mod temporary;
#[doc(hidden)]
pub mod test_support;
pub(crate) mod tool_results_v1_5;
mod turn;

pub use contracts::*;
pub use extensions::*;
pub use runtime::{AgentRuntime, CommandOutcome, EventStream, RunHandle, SendOutcome};

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "agent.automation_result_was_not_saved",
    "agent.automation_run_cancelled",
    "agent.automation_run_claimed",
    "agent.automation_run_did_not_start",
    "agent.automation_run_finished",
    "agent.automation_run_recovered",
    "agent.automation_run_task_ended_unexpectedly",
    "agent.automation_scheduler_started",
    "agent.automation_scheduler_stopped",
    "agent.automation_scheduler_task_ended_unexpectedly",
    "agent.automation_shutdown_timed_out",
    "agent.automation_storage_failed",
    "agent.automation_workspace_is_unavailable",
    "agent.background_subagent_finished",
    "agent.cancelled_tool_result_was_not_persisted",
    "agent.command_cleanup_failed",
    "agent.command_wait_failed",
    "agent.compaction_failed",
    "agent.compaction_paused",
    "agent.context_compaction_started",
    "agent.context_tool_prune",
    "agent.finish_reason_unknown",
    "agent.foreign_agent_session_file_ignored",
    "agent.foreign_agent_session_refused",
    "agent.goal_context_unavailable",
    "agent.goal_context_was_not_persisted",
    "agent.goal_finish_commit_failed",
    "agent.loop_guard_stopped_repeated_failing_tool_calls",
    "agent.memory_index_unavailable",
    "agent.mention_snapshot_cleanup_could_not_open_workspace_files",
    "agent.mention_snapshot_cleanup_failed_to_remove_file",
    "agent.no_agent_run_completion_observer",
    "agent.no_agent_session_subscribers",
    "agent.no_temporary_event_subscriber",
    "agent.peer_message_denied",
    "agent.plugin_audit_unavailable",
    "agent.plugin_context_not_recorded",
    "agent.plugin_prompt_dropped_v15",
    "agent.plugin_prompt_truncated",
    "agent.plugin_prompt_unavailable",
    "agent.plugin_request_dropped",
    "agent.plugin_stream_gate_forced_allow",
    "agent.plugin_stream_retry_refused",
    "agent.plugin_teams_unavailable",
    "agent.project_turn_finalization_failed",
    "agent.reply_diagnosis_failed",
    "agent.report_authorization_denied",
    "agent.request_retry",
    "agent.request_retry_abandoned",
    "agent.resources_unavailable",
    "agent.run_cancelled",
    "agent.run_completed",
    "agent.run_failed",
    "agent.run_interrupted",
    "agent.run_limited",
    "agent.run_reached_maximum_turn_limit",
    "agent.run_result_unknown",
    "agent.run_started",
    "agent.sandbox_cleanup_failed",
    "agent.session_closed",
    "agent.session_file_ignored",
    "agent.session_file_is_damaged",
    "agent.session_opened",
    "agent.session_opened_read_only",
    "agent.session_read_failed",
    "agent.session_state_released",
    "agent.session_summaries_listed",
    "agent.session_title_unavailable",
    "agent.stop_not_recorded",
    "agent.subagent_failure_not_saved",
    "agent.subagent_finished",
    "agent.subagent_finished_while_input_was_required",
    "agent.subagent_report_delivered",
    "agent.subagent_result_not_saved",
    "agent.subagent_started",
    "agent.team_ancestry_loop",
    "agent.team_child_record_mismatch",
    "agent.team_duplicate_member",
    "agent.team_listing_denied",
    "agent.team_membership_mismatch",
    "agent.team_parent_record_missing",
    "agent.team_self_missing",
    "agent.temporary_client_tool_call_ended_without_a_waiter",
    "agent.temporary_client_tool_result_arrived_after_the_run_ended",
    "agent.temporary_compaction_failed",
    "agent.temporary_compaction_request_failed",
    "agent.temporary_session_closed",
    "agent.temporary_session_compacted",
    "agent.temporary_session_created",
    "agent.tool_failed",
    "agent.unknown_tool_result_was_not_persisted",
])
.with_numeric_fields(&[
    "cache_hits",
    "context_window",
    "length",
    "limit",
    "line",
    "released_runs",
    "reloads",
    "repeated_failures",
    "tokens",
    "turn",
    "turns",
    "wait_ms",
]);
