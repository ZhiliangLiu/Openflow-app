use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use app::AppError;
use gpui_kit::{App, Entity, Global};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorRecoveryAction {
    Retry,
    Reload,
    SaveCopy,
    OpenSettings,
    Close,
}

#[derive(Clone)]
pub struct RecoveryHandler(Rc<dyn Fn(&mut App)>);

impl RecoveryHandler {
    pub fn new(handler: impl Fn(&mut App) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub fn run(&self, cx: &mut App) {
        (self.0)(cx);
    }
}

impl fmt::Debug for RecoveryHandler {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RecoveryHandler")
    }
}

#[derive(Clone, Debug)]
pub struct ErrorBannerItem {
    pub key: u64,
    pub scope: String,
    pub error: AppError,
    pub count: u32,
    pub action: Option<ErrorRecoveryAction>,
    pub handler: Option<RecoveryHandler>,
    pub blocking: bool,
    pub first_seen: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    Offline,
    ProviderAuth,
    RateLimit,
    Server,
    FilePermission,
    MissingFile,
    DiskSpace,
    ExternalModification,
    Program,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorChannel {
    InlineAlert,
    Banner,
    Toast,
}

const SAVE_SCOPE: &str = "canvas.save";
const MAX_ITEMS: usize = 20;
const REPEAT_WINDOW: Duration = Duration::from_secs(5);

const CLASSIFIED_CODES: &[(&str, ErrorClass)] = &[
    ("providers.network", ErrorClass::Offline),
    ("providers.not_submitted", ErrorClass::Offline),
    ("connectors.connection_failed", ErrorClass::Offline),
    ("connectors.search_unavailable", ErrorClass::Offline),
    ("providers.unauthorized", ErrorClass::ProviderAuth),
    ("connectors.mcp_auth_required", ErrorClass::ProviderAuth),
    (
        "connectors.search_authentication_failed",
        ErrorClass::ProviderAuth,
    ),
    ("providers.rate_limited", ErrorClass::RateLimit),
    ("providers.insufficient_balance", ErrorClass::RateLimit),
    ("connectors.search_rate_limited", ErrorClass::RateLimit),
    ("connectors.search_quota_exceeded", ErrorClass::RateLimit),
    ("providers.server_error", ErrorClass::Server),
    ("providers.bad_response", ErrorClass::Server),
    ("providers.task_failed", ErrorClass::Server),
    ("connectors.timeout", ErrorClass::Server),
    ("connectors.protocol_error", ErrorClass::Server),
    ("connectors.remote_error", ErrorClass::Server),
    ("workspace.permission_denied", ErrorClass::FilePermission),
    ("workspace.protected", ErrorClass::FilePermission),
    ("connectors.permission_denied", ErrorClass::FilePermission),
    ("app.not_found", ErrorClass::MissingFile),
    ("project_model.media_purged", ErrorClass::MissingFile),
    ("project_model.legacy_project", ErrorClass::Program),
    ("app.project_not_legacy", ErrorClass::Program),
    ("app.migration_incomplete", ErrorClass::Program),
    ("app.migration_adoption_invalid", ErrorClass::Program),
    (
        "app.migration_target_changed",
        ErrorClass::ExternalModification,
    ),
    ("app.migration_omissions_unconfirmed", ErrorClass::Program),
    ("app.migration_run_incomplete", ErrorClass::Program),
    ("app.migration_report_missing", ErrorClass::Program),
    ("app.migration_report_unreadable", ErrorClass::Program),
    ("app.migration_report_invalid", ErrorClass::Program),
    ("app.migration_no_output", ErrorClass::Program),
    ("app.migration_canvas_unreported", ErrorClass::Program),
    ("app.migration_source_scan_incomplete", ErrorClass::Program),
    ("app.migration_source_unreadable", ErrorClass::Program),
    ("app.migration_source_invalid", ErrorClass::Program),
    ("workspace.not_found", ErrorClass::MissingFile),
    ("canvas.node_not_found", ErrorClass::MissingFile),
    ("app.conflict", ErrorClass::ExternalModification),
    ("app.stale_edit", ErrorClass::ExternalModification),
    ("app.replace_mismatch", ErrorClass::ExternalModification),
    (
        "workspace.revision_conflict",
        ErrorClass::ExternalModification,
    ),
    ("workspace.file_changed", ErrorClass::ExternalModification),
    (
        "project_model.revision_conflict",
        ErrorClass::ExternalModification,
    ),
    ("project_model.stale_plan", ErrorClass::ExternalModification),
    ("project_model.undo_stale", ErrorClass::ExternalModification),
    (
        "project_model.git_conflict",
        ErrorClass::ExternalModification,
    ),
    ("project_model.git_unavailable", ErrorClass::Program),
    ("project_model.recovery_required", ErrorClass::Program),
    ("canvas.stale_arrangement", ErrorClass::ExternalModification),
    ("agent.attachment_invalid", ErrorClass::Program),
    ("agent.attachment_read_failed", ErrorClass::Program),
    ("agent.session_store_io", ErrorClass::Program),
    ("agent.session_not_found", ErrorClass::MissingFile),
    ("agent.session_invalid", ErrorClass::Program),
    (
        "agent.session_write_conflict",
        ErrorClass::ExternalModification,
    ),
    ("agent.run_not_found", ErrorClass::Program),
    ("agent.run_active", ErrorClass::Program),
    ("agent.model_unavailable", ErrorClass::Program),
    ("agent.provider_error", ErrorClass::Program),
    ("agent.tool_failed", ErrorClass::Program),
    ("agent.tool_result_unknown", ErrorClass::Program),
    ("agent.context_overflow", ErrorClass::Program),
    ("agent.queue_conflict", ErrorClass::Program),
    ("agent.invalid_command", ErrorClass::Program),
    ("agent.cancelled", ErrorClass::Program),
    ("agent.automation_unavailable", ErrorClass::Program),
    (
        "agent.automation_conflict",
        ErrorClass::ExternalModification,
    ),
    ("agent.automation_store_invalid", ErrorClass::Program),
    ("agent.automation_store_io", ErrorClass::Program),
    ("agent.shutdown_timeout", ErrorClass::Program),
    ("agent.attachment_publish_failed", ErrorClass::Program),
    ("agent.question_invalid", ErrorClass::Program),
    ("agent.tool_duplicate", ErrorClass::Program),
    ("agent.goal_conflict", ErrorClass::ExternalModification),
    ("agent.plan_invalid", ErrorClass::Program),
    ("agent.run_failed", ErrorClass::Program),
    ("agent.output_truncated", ErrorClass::Program),
    ("agent.compaction_failed", ErrorClass::Program),
    ("agent.unsupported_reasoning_effort", ErrorClass::Program),
    ("agent.mention_invalid", ErrorClass::Program),
    ("agent.nothing_to_compact", ErrorClass::Program),
    ("agent.sandbox_unavailable", ErrorClass::Program),
    ("agent.approval_invalid", ErrorClass::Program),
    ("agent.fork_point_invalid", ErrorClass::Program),
    ("agent.plugin_rejected", ErrorClass::Program),
    ("agent.plugin_blocked", ErrorClass::Program),
    ("agent.assistant_aborted", ErrorClass::Program),
    ("app.asset_move_into_self", ErrorClass::Program),
    ("app.approval_not_found", ErrorClass::Program),
    ("app.connector_operation_unavailable", ErrorClass::Program),
    ("app.invalid_approval_decision", ErrorClass::Program),
    ("app.request_expired", ErrorClass::Program),
    ("app.asset_unsupported_type", ErrorClass::Program),
    ("app.cancelled", ErrorClass::Program),
    ("app.entity_media_incompatible_target", ErrorClass::Program),
    ("app.entity_media_incompatible_primary", ErrorClass::Program),
    ("providers.loopback_confirmation_required", ErrorClass::Program),
    ("providers.loopback_invalid_origin", ErrorClass::Program),
    ("providers.audio_conversion_unavailable", ErrorClass::Program),
    ("app.session_running", ErrorClass::Program),
    ("app.prompt_help_target_missing", ErrorClass::MissingFile),
    ("app.prompt_help_target_locked", ErrorClass::Program),
    ("app.prompt_help_stale", ErrorClass::ExternalModification),
    ("app.prompt_help_proposal_invalid", ErrorClass::Program),
    ("app.prompt_help_proposal_decided", ErrorClass::ExternalModification),
    ("app.prompt_help_tool_context_missing", ErrorClass::Program),
    ("app.prompt_help_session_running", ErrorClass::Program),
    ("app.prompt_readback_uncompiled", ErrorClass::Program),
    ("app.prompt_readback_invalid", ErrorClass::Server),
    ("app.prompt_translator_unavailable", ErrorClass::Program),
    ("app.prompt_translation_invalid", ErrorClass::Server),
    ("app.prompt_translation_too_long", ErrorClass::Program),
    ("app.seam_repair_stale", ErrorClass::ExternalModification),
    ("app.seam_repair_blocked", ErrorClass::Program),
    ("app.checkpoint_title_invalid", ErrorClass::Program),
    ("app.credential_store_unavailable", ErrorClass::Program),
    ("app.document_too_large", ErrorClass::Program),
    ("app.file_too_large", ErrorClass::Program),
    ("app.invalid_path", ErrorClass::Program),
    ("app.invalid_project_location", ErrorClass::Program),
    ("app.invalid_utf8", ErrorClass::Program),
    ("app.invalid_restore_path", ErrorClass::Program),
    ("app.invalid_search_query", ErrorClass::Program),
    ("app.invalid_trash_entry", ErrorClass::Program),
    ("app.invalid_url", ErrorClass::Program),
    ("app.io", ErrorClass::Program),
    ("app.last_canvas", ErrorClass::Program),
    ("app.last_session", ErrorClass::Program),
    ("app.legacy_provider_invalid", ErrorClass::Program),
    ("app.logging_unavailable", ErrorClass::Program),
    ("app.media_reference_pending", ErrorClass::Program),
    ("app.no_project", ErrorClass::Program),
    ("app.node_locked", ErrorClass::Program),
    ("app.node_type_unavailable", ErrorClass::Program),
    ("app.port_unavailable", ErrorClass::Program),
    (
        "app.project_contains_application_directory",
        ErrorClass::Program,
    ),
    ("app.project_in_installation", ErrorClass::Program),
    ("app.project_is_home_directory", ErrorClass::Program),
    ("app.project_is_open", ErrorClass::Program),
    ("app.project_not_empty", ErrorClass::Program),
    ("app.project_not_openflow", ErrorClass::Program),
    ("app.project_not_registered", ErrorClass::Program),
    ("app.project_trash_failed", ErrorClass::Program),
    ("app.runtime_unavailable", ErrorClass::Program),
    ("app.settings_unavailable", ErrorClass::Program),
    ("app.shutdown_in_progress", ErrorClass::Program),
    ("app.stale_cursor", ErrorClass::Program),
    ("app.task_already_running", ErrorClass::Program),
    ("app.candidate_adopted", ErrorClass::Program),
    ("app.task_not_found", ErrorClass::Program),
    ("app.task_not_finished", ErrorClass::Program),
    ("app.task_not_resumable", ErrorClass::Program),
    ("app.task_not_retryable", ErrorClass::Program),
    ("app.task_wrong_project", ErrorClass::Program),
    ("app.update_failed", ErrorClass::Program),
    ("app.update_not_available", ErrorClass::Program),
    ("app.update_source_invalid", ErrorClass::Program),
    ("app.update_source_unavailable", ErrorClass::Program),
    ("app.worker_failed", ErrorClass::Program),
    ("canvas.invalid_document", ErrorClass::Program),
    ("canvas.not_canvas", ErrorClass::Program),
    ("connectors.cancelled", ErrorClass::Program),
    ("connectors.invalid", ErrorClass::Program),
    ("connectors.invalid_config", ErrorClass::Program),
    ("connectors.saved", ErrorClass::Program),
    ("providers.cancelled", ErrorClass::Program),
    ("providers.invalid_config", ErrorClass::Program),
    ("providers.invalid_cost_reminder", ErrorClass::Program),
    ("providers.request_too_large", ErrorClass::Program),
    ("providers.result_unknown", ErrorClass::Program),
    ("providers.connection_interrupted", ErrorClass::Program),
    ("providers.unsupported", ErrorClass::Program),
    ("providers.mutually_exclusive_roles", ErrorClass::Program),
    ("providers.source_disabled", ErrorClass::Program),
    ("workspace.cancelled", ErrorClass::Program),
    ("workspace.file_too_large", ErrorClass::Program),
    ("workspace.invalid_path", ErrorClass::Program),
    ("workspace.io", ErrorClass::Program),
    ("workspace.already_exists", ErrorClass::Program),
    ("workspace.ambiguous_alias", ErrorClass::Program),
    ("workspace.archive_limit", ErrorClass::Program),
    ("workspace.busy", ErrorClass::Program),
    ("workspace.copy_incomplete", ErrorClass::Program),
    ("workspace.invalid_archive", ErrorClass::Program),
    ("workspace.invalid_name", ErrorClass::Program),
    ("workspace.invalid_range", ErrorClass::Program),
    ("workspace.invalid_settings_value", ErrorClass::Program),
    ("workspace.outside_root", ErrorClass::Program),
    ("workspace.project_in_use", ErrorClass::Program),
    ("workspace.recovery_required", ErrorClass::Program),
    ("workspace.settings_corrupt", ErrorClass::Program),
    ("workspace.stale_cursor", ErrorClass::Program),
    ("workspace.symlink_rejected", ErrorClass::Program),
    ("workspace.unsupported_entry", ErrorClass::Program),
    ("workspace.unsupported_filesystem", ErrorClass::Program),
    ("plugins.permission_denied", ErrorClass::FilePermission),
    ("plugins.read_only", ErrorClass::FilePermission),
    ("plugins.timeout", ErrorClass::Server),
    ("plugins.stale_handle", ErrorClass::ExternalModification),
    ("plugins.config_conflict", ErrorClass::ExternalModification),
    ("plugins.node_conflict", ErrorClass::ExternalModification),
    ("plugins.node_busy", ErrorClass::Program),
    ("plugins.plugin_busy", ErrorClass::Program),
    ("plugins.lease_expired", ErrorClass::Program),
    ("plugins.invalid_input", ErrorClass::Program),
    ("plugins.kv_limit_exceeded", ErrorClass::DiskSpace),
    ("plugins.invalid_package", ErrorClass::Program),
    ("plugins.incompatible_version", ErrorClass::Program),
    ("plugins.not_newer", ErrorClass::Program),
    ("plugins.capability_unavailable", ErrorClass::Program),
    ("plugins.resource_limit", ErrorClass::Program),
    ("plugins.trap", ErrorClass::Program),
    ("plugins.cancelled", ErrorClass::Program),
    ("plugins.legacy_unsupported", ErrorClass::Program),
    ("plugins.invalid_ui", ErrorClass::Program),
    ("media.capability_unavailable", ErrorClass::Program),
    ("media.font_unavailable", ErrorClass::Program),
    ("media.drawtext_unavailable", ErrorClass::Program),
    ("media.render_failed", ErrorClass::Program),
    ("media.probe_failed", ErrorClass::Program),
    ("media.decode_failed", ErrorClass::Program),
    ("media.clip_invalid_input", ErrorClass::Program),
    ("media.clip_unavailable", ErrorClass::Program),
    ("media.clip_cancelled", ErrorClass::Program),
    ("media.clip_input_unavailable", ErrorClass::Program),
    ("media.clip_decode_failed", ErrorClass::Program),
    ("media.clip_encode_failed", ErrorClass::Program),
    (
        "media.clip_exact_boundary_unavailable",
        ErrorClass::Program,
    ),
    ("media.clip_audio_missing", ErrorClass::Program),
    ("media.clip_too_large", ErrorClass::Program),
    ("media.clip_timeout", ErrorClass::Program),
];

impl ErrorClass {
    pub fn classify(scope: &str, error: &AppError) -> Self {
        let code = error.code().as_str();
        let Some((_, class)) = CLASSIFIED_CODES.iter().find(|(known, _)| *known == code) else {
            return if scope == SAVE_SCOPE {
                Self::DiskSpace
            } else {
                Self::Program
            };
        };
        if scope == SAVE_SCOPE && *class == Self::Program {
            Self::DiskSpace
        } else {
            *class
        }
    }

    pub fn channel(self) -> ErrorChannel {
        match self {
            Self::DiskSpace => ErrorChannel::Banner,
            Self::Program => ErrorChannel::Toast,
            Self::Offline
            | Self::ProviderAuth
            | Self::RateLimit
            | Self::Server
            | Self::FilePermission
            | Self::MissingFile
            | Self::ExternalModification => ErrorChannel::InlineAlert,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorSurfaced {
    pub key: u64,
}

pub struct ErrorCenter {
    items: Vec<ErrorBannerItem>,
    next_key: u64,
}

struct GlobalErrorCenter(Entity<ErrorCenter>);

impl Global for GlobalErrorCenter {}

impl ErrorCenter {
    pub fn new(_cx: &mut gpui_kit::Context<Self>) -> Self {
        Self {
            items: Vec::new(),
            next_key: 0,
        }
    }

    pub fn install_global(center: Entity<ErrorCenter>, cx: &mut App) {
        cx.set_global(GlobalErrorCenter(center));
    }

    pub fn report(scope: impl Into<String>, error: AppError, cx: &mut App) {
        Self::report_with(scope, error, None, None, cx);
    }

    pub fn report_with(
        scope: impl Into<String>,
        error: AppError,
        action: Option<ErrorRecoveryAction>,
        handler: Option<RecoveryHandler>,
        cx: &mut App,
    ) {
        let scope = scope.into();
        let Some(center) = cx
            .try_global::<GlobalErrorCenter>()
            .map(|global| global.0.clone())
        else {
            logging::warn!(
                error.code = %error.code(),
                error.id = %error.id(),
                scope = %scope,
                "error center unavailable"
            );
            return;
        };
        center.update(cx, |center, cx| {
            center.push_with(scope, error, action, handler, cx);
        });
    }

    pub fn push(
        &mut self,
        scope: String,
        error: AppError,
        action: Option<ErrorRecoveryAction>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.push_with(scope, error, action, None, cx);
    }

    pub fn push_with(
        &mut self,
        scope: String,
        error: AppError,
        action: Option<ErrorRecoveryAction>,
        handler: Option<RecoveryHandler>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let code = error.code().as_str().to_owned();
        logging::warn!(
            error.code = %code,
            error.id = %error.id(),
            error.causes = ?error.causes(),
            "ui error surfaced"
        );
        let now = Instant::now();
        if let Some(item) = self.items.iter_mut().find(|item| {
            item.scope == scope
                && item.error.code().as_str() == code
                && now.duration_since(item.first_seen) <= REPEAT_WINDOW
        }) {
            item.count = item.count.saturating_add(1);
            item.action = action.or(item.action);
            if handler.is_some() {
                item.handler = handler;
            }
            let key = item.key;
            cx.emit(ErrorSurfaced { key });
            cx.notify();
            return;
        }
        let blocking = is_blocking(&code);
        self.next_key = self.next_key.saturating_add(1);
        let key = self.next_key;
        self.items.insert(
            0,
            ErrorBannerItem {
                key,
                scope,
                error,
                count: 1,
                action,
                handler,
                blocking,
                first_seen: now,
            },
        );
        if self.items.len() > MAX_ITEMS {
            match self.items.iter().rposition(|item| !item.blocking) {
                Some(index) => {
                    self.items.remove(index);
                }
                None => self.items.truncate(MAX_ITEMS),
            }
        }
        cx.emit(ErrorSurfaced { key });
        cx.notify();
    }

    pub fn items(&self) -> &[ErrorBannerItem] {
        &self.items
    }

    pub fn item(&self, key: u64) -> Option<&ErrorBannerItem> {
        self.items.iter().find(|item| item.key == key)
    }

    pub fn blocking(&self) -> Option<&ErrorBannerItem> {
        self.items.iter().find(|item| item.blocking)
    }

    pub fn dismiss_key(&mut self, key: u64, cx: &mut gpui_kit::Context<Self>) {
        let before = self.items.len();
        self.items.retain(|item| item.key != key);
        if self.items.len() != before {
            cx.notify();
        }
    }

    pub fn dismiss_scope(&mut self, scope: &str, cx: &mut gpui_kit::Context<Self>) {
        let before = self.items.len();
        self.items.retain(|item| item.scope != scope);
        if self.items.len() != before {
            cx.notify();
        }
    }

    pub fn dismiss(&mut self, index: usize, cx: &mut gpui_kit::Context<Self>) {
        if index < self.items.len() {
            self.items.remove(index);
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.items.clear();
        cx.notify();
    }
}

fn is_blocking(code: &str) -> bool {
    matches!(
        code,
        "workspace.settings_corrupt" | "workspace.project_in_use"
    )
}

impl ErrorBannerItem {
    pub fn class(&self) -> ErrorClass {
        ErrorClass::classify(&self.scope, &self.error)
    }

    pub fn channel(&self) -> ErrorChannel {
        self.class().channel()
    }

    pub fn dismissible(&self) -> bool {
        self.channel() != ErrorChannel::Banner
    }
}

impl gpui_kit::EventEmitter<ErrorSurfaced> for ErrorCenter {}

#[cfg(test)]
mod tests {
    extern crate gpui_kit as gpui;

    use app::ErrorCode;
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::*;

    fn sample(code: &'static str) -> AppError {
        AppError::builder(ErrorCode::from_static(code)).build()
    }

    fn localized_error_codes() -> Vec<&'static str> {
        include_str!("../../locales/errors.yml")
            .lines()
            .filter_map(|line| line.strip_prefix("error."))
            .filter_map(|line| line.strip_suffix(':'))
            .filter(|code| code.split('.').count() == 2 && *code != "unknown")
            .collect()
    }

    #[test]
    fn every_localized_error_code_is_classified() {
        let unclassified = localized_error_codes()
            .into_iter()
            .filter(|code| !CLASSIFIED_CODES.iter().any(|(known, _)| known == code))
            .collect::<Vec<_>>();
        assert!(
            unclassified.is_empty(),
            "unclassified error codes: {unclassified:?}"
        );
    }

    #[test]
    fn classification_table_lists_each_code_once() {
        for (index, (code, _)) in CLASSIFIED_CODES.iter().enumerate() {
            assert!(
                !CLASSIFIED_CODES[..index]
                    .iter()
                    .any(|(known, _)| known == code),
                "duplicate classification for {code}"
            );
        }
    }

    #[test]
    fn classes_match_the_documented_error_categories() {
        assert_eq!(
            ErrorClass::classify("agent.panel", &sample("providers.network")),
            ErrorClass::Offline
        );
        assert_eq!(
            ErrorClass::classify("agent.panel", &sample("providers.unauthorized")),
            ErrorClass::ProviderAuth
        );
        assert_eq!(
            ErrorClass::classify("agent.panel", &sample("providers.rate_limited")),
            ErrorClass::RateLimit
        );
        assert_eq!(
            ErrorClass::classify("agent.panel", &sample("providers.server_error")),
            ErrorClass::Server
        );
        assert_eq!(
            ErrorClass::classify("assets.list", &sample("workspace.permission_denied")),
            ErrorClass::FilePermission
        );
        assert_eq!(
            ErrorClass::classify("projects.open", &sample("app.not_found")),
            ErrorClass::MissingFile
        );
        assert_eq!(
            ErrorClass::classify("assets.import", &sample("app.io")),
            ErrorClass::Program
        );
        assert_eq!(
            ErrorClass::classify("document.panel", &sample("app.conflict")),
            ErrorClass::ExternalModification
        );
        assert_eq!(
            ErrorClass::classify("tasks.cancel", &sample("agent.run_failed")),
            ErrorClass::Program
        );
    }

    #[test]
    fn channels_follow_the_class() {
        assert_eq!(ErrorClass::Offline.channel(), ErrorChannel::InlineAlert);
        assert_eq!(
            ErrorClass::ProviderAuth.channel(),
            ErrorChannel::InlineAlert
        );
        assert_eq!(ErrorClass::RateLimit.channel(), ErrorChannel::InlineAlert);
        assert_eq!(ErrorClass::Server.channel(), ErrorChannel::InlineAlert);
        assert_eq!(
            ErrorClass::FilePermission.channel(),
            ErrorChannel::InlineAlert
        );
        assert_eq!(ErrorClass::MissingFile.channel(), ErrorChannel::InlineAlert);
        assert_eq!(ErrorClass::DiskSpace.channel(), ErrorChannel::Banner);
        assert_eq!(
            ErrorClass::ExternalModification.channel(),
            ErrorChannel::InlineAlert
        );
        assert_eq!(ErrorClass::Program.channel(), ErrorChannel::Toast);
    }

    #[test]
    fn save_failures_use_a_persistent_banner() {
        for code in ["app.io", "workspace.io", "app.worker_failed"] {
            assert_eq!(
                ErrorClass::classify(SAVE_SCOPE, &sample(code)),
                ErrorClass::DiskSpace
            );
        }
        let item = ErrorBannerItem {
            key: 1,
            scope: SAVE_SCOPE.to_owned(),
            error: sample("app.io"),
            count: 1,
            action: None,
            handler: None,
            blocking: false,
            first_seen: Instant::now(),
        };
        assert_eq!(item.channel(), ErrorChannel::Banner);
        assert!(!item.dismissible());
        assert_eq!(
            ErrorClass::classify(SAVE_SCOPE, &sample("app.conflict")),
            ErrorClass::ExternalModification
        );
    }

    #[test]
    fn modal_blockers_stay_limited_to_workspace_startup_errors() {
        assert!(is_blocking("workspace.settings_corrupt"));
        assert!(is_blocking("workspace.project_in_use"));
        assert!(!is_blocking("app.io"));
        assert!(!is_blocking("app.conflict"));
        assert!(!is_blocking("agent.run_failed"));
    }

    #[gpui_kit::test]
    fn error_center_caps_all_items_including_blocking_ones(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let center = cx.new(ErrorCenter::new);
            for index in 0..25 {
                center.update(cx, |center, cx| {
                    center.push_with(
                        format!("scope.{index}"),
                        sample("app.worker_failed"),
                        None,
                        None,
                        cx,
                    );
                });
            }
            assert_eq!(center.read(cx).items().len(), MAX_ITEMS);
            for index in 0..25 {
                center.update(cx, |center, cx| {
                    center.push_with(
                        format!("blocking.{index}"),
                        sample("workspace.settings_corrupt"),
                        None,
                        None,
                        cx,
                    );
                });
            }
            let items = center.read(cx).items();
            assert_eq!(items.len(), MAX_ITEMS);
            assert!(items.iter().all(|item| item.blocking));
        });
    }

    #[gpui_kit::test]
    fn dismissing_the_save_scope_keeps_other_errors(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let center = cx.new(ErrorCenter::new);
            center.update(cx, |center, cx| {
                center.push_with(SAVE_SCOPE.to_owned(), sample("app.io"), None, None, cx);
                center.push_with(
                    "workspace.reveal".to_owned(),
                    sample("app.io"),
                    None,
                    None,
                    cx,
                );
                center.dismiss_scope(SAVE_SCOPE, cx);
            });
            let items = center.read(cx).items();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].scope, "workspace.reveal");
        });
    }
}
