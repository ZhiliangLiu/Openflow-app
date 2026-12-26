mod builtin;
pub mod contracts;
mod media;
mod prompt_policy;
mod readonly;
mod redact;
mod template;
mod text;
mod text_config;

pub use contracts::*;
pub use prompt_policy::*;

pub const LOG_EVENTS: logging::LogEvents = logging::LogEvents::new(&[
    "providers.deepseek_file_upload_adapter_active",
    "providers.file_upload_cache_hit",
    "providers.file_upload_finished",
    "providers.file_upload_started",
    "providers.media_acceptance_checkpoint_write_failed",
    "providers.media_asset_downloaded",
    "providers.media_asset_refresh_changed_the_result_set",
    "providers.media_asset_urls_refreshed",
    "providers.media_checkpoint_identity_differs_resuming_saved_state_without_resubmitting",
    "providers.media_inline_asset_delivery_failed",
    "providers.media_poll_retrying",
    "providers.media_prepared_checkpoint_write_failed",
    "providers.media_request_validation_failed",
    "providers.media_result_checkpoint_write_failed",
    "providers.media_resume_result_set_changed",
    "providers.media_task_cancelled",
    "providers.media_task_failed",
    "providers.media_task_result_unknown",
    "providers.media_task_started",
    "providers.media_task_succeeded",
    "providers.model_list_finished",
    "providers.model_list_request_started",
    "providers.read_only_request_retry",
    "providers.request_failed",
    "providers.retrying_text_request_after_stale_file_references",
    "providers.stale_file_references_removed",
    "providers.template_contains_unknown_top_level_fields",
    "providers.text_request_started",
    "providers.text_stream_finished",
    "providers.timed_out_reading_provider_error_body",
    "providers.timed_out_reading_template_error_body",
])
.with_numeric_fields(&[
    "actual",
    "expected",
    "invalidated",
    "items",
    "models",
    "redirects",
    "stale",
    "ttft_ms",
    "wait_ms",
]);
