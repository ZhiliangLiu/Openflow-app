use std::time::{Duration, Instant};

use app::AppError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorRecoveryAction {
    Retry,
    Reload,
    SaveCopy,
    OpenSettings,
    Close,
}

#[derive(Clone, Debug)]
pub struct ErrorBannerItem {
    pub scope: String,
    pub error: AppError,
    pub count: u32,
    pub action: Option<ErrorRecoveryAction>,
    pub blocking: bool,
    pub first_seen: Instant,
}

pub struct ErrorCenter {
    items: Vec<ErrorBannerItem>,
}

impl ErrorCenter {
    pub fn new(_cx: &mut gpui_kit::Context<Self>) -> Self {
        Self { items: Vec::new() }
    }

    pub fn push(
        &mut self,
        scope: String,
        error: AppError,
        action: Option<ErrorRecoveryAction>,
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
            cx.notify();
            return;
        }
        let blocking = matches!(
            code.as_str(),
            "workspace.settings_corrupt" | "workspace.project_in_use"
        );
        self.items.insert(
            0,
            ErrorBannerItem {
                scope,
                error,
                count: 1,
                action,
                blocking,
                first_seen: now,
            },
        );
        if self.items.len() > 20 {
            self.items.truncate(20);
        }
        cx.notify();
    }

    pub fn items(&self) -> &[ErrorBannerItem] {
        &self.items
    }

    pub fn blocking(&self) -> Option<&ErrorBannerItem> {
        self.items.iter().find(|item| item.blocking)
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

impl gpui_kit::EventEmitter<()> for ErrorCenter {}
