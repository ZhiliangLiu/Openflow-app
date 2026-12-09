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

impl ErrorClass {
    pub fn classify(scope: &str, error: &AppError) -> Self {
        let code = error.code().as_str();
        match code {
            "providers.network"
            | "connectors.connection_failed"
            | "connectors.timeout"
            | "connectors.search_unavailable" => Self::Offline,
            "providers.unauthorized"
            | "connectors.mcp_auth_required"
            | "connectors.search_authentication_failed" => Self::ProviderAuth,
            "providers.rate_limited"
            | "providers.insufficient_balance"
            | "connectors.search_rate_limited"
            | "connectors.search_quota_exceeded" => Self::RateLimit,
            "providers.server_error"
            | "providers.bad_response"
            | "providers.task_failed"
            | "connectors.protocol_error"
            | "connectors.remote_error"
            | "connectors.a2a_remote_failed" => Self::Server,
            "workspace.permission_denied"
            | "workspace.protected"
            | "connectors.permission_denied" => Self::FilePermission,
            "workspace.not_found" | "app.not_found" | "canvas.node_not_found" => Self::MissingFile,
            "app.io" | "workspace.io" => Self::DiskSpace,
            "app.conflict"
            | "app.stale_edit"
            | "workspace.revision_conflict"
            | "canvas.stale_arrangement" => Self::ExternalModification,
            _ if scope == SAVE_SCOPE => Self::DiskSpace,
            _ => Self::Program,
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
                && now.duration_since(item.first_seen) <= Duration::from_secs(5)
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
        if self.items.len() > 20 {
            match self.items.iter().rposition(|item| !item.blocking) {
                Some(index) => {
                    self.items.remove(index);
                }
                None => self.items.truncate(20),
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
}

impl gpui_kit::EventEmitter<ErrorSurfaced> for ErrorCenter {}

#[cfg(test)]
mod tests {
    use super::*;
    use app::ErrorCode;

    fn sample(code: &'static str) -> AppError {
        AppError::builder(ErrorCode::from_static(code)).build()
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
            ErrorClass::DiskSpace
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
        assert_eq!(ErrorClass::Program.channel(), ErrorChannel::Toast);
        assert_eq!(ErrorClass::DiskSpace.channel(), ErrorChannel::Banner);
        assert_eq!(
            ErrorClass::ExternalModification.channel(),
            ErrorChannel::InlineAlert
        );
    }

    #[test]
    fn save_failures_use_the_banner_channel() {
        for code in ["app.io", "workspace.io", "app.worker_failed"] {
            assert_eq!(
                ErrorClass::classify(SAVE_SCOPE, &sample(code)).channel(),
                ErrorChannel::Banner
            );
        }
        assert_eq!(
            ErrorClass::classify(SAVE_SCOPE, &sample("app.conflict")).channel(),
            ErrorChannel::InlineAlert
        );
        assert_eq!(
            ErrorClass::classify("projects.open", &sample("app.not_found")).channel(),
            ErrorChannel::InlineAlert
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
}
