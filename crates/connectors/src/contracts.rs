use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Instant;

pub use crate::a2a::*;
pub use crate::browser::*;
pub use crate::managed_browser::*;
pub use crate::mcp::*;
pub use crate::mcp_bundle::*;
pub use crate::web::*;

use types::AppError;
use types::CancellationToken;
use types::ErrorCode;
use types::ExternalMessage;

#[derive(Clone, Debug)]
pub struct RequestContext {
    deadline: Instant,
    cancel: CancellationToken,
}

impl RequestContext {
    pub fn new(deadline: Instant, cancel: CancellationToken) -> Self {
        Self { deadline, cancel }
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancel
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectorErrorCode {
    InvalidRequest,
    Cancelled,
    Timeout,
    PermissionDenied,
    Conflict,
    Unsupported,
    TooLarge,
    ConnectionFailed,
    ProtocolError,
    RemoteError,
    McpAuthRequired,
    McpResultUnknown,
    McpBundleInvalidBundle,
    McpBundleDigestChanged,
    McpBundleRuntimeMissing,
    McpBundleStorageFailed,
    A2aInterfaceUnsupported,
    A2aIdentityMismatch,
    A2aRemoteFailed,
    A2aResultUnknown,
    BrowserBusy,
    BrowserMissing,
    BrowserLaunchFailed,
    BrowserSessionUnavailable,
    BrowserTabUnavailable,
    BrowserInputStale,
    BrowserReferenceStale,
    BrowserDisconnected,
    BrowserNavigationFailed,
    SearchChallengeRequired,
    SearchQueryTooLong,
    SearchAuthenticationFailed,
    SearchQuotaExceeded,
    SearchRateLimited,
    SearchUnavailable,
    FetchRedirectLimit,
    FetchInvalidRedirect,
    FetchUnsupportedMediaType,
}

impl ConnectorErrorCode {
    pub fn code(self) -> ErrorCode {
        let code = match self {
            Self::InvalidRequest => "connectors.invalid_request",
            Self::Cancelled => "connectors.cancelled",
            Self::Timeout => "connectors.timeout",
            Self::PermissionDenied => "connectors.permission_denied",
            Self::Conflict => "connectors.conflict",
            Self::Unsupported => "connectors.unsupported",
            Self::TooLarge => "connectors.too_large",
            Self::ConnectionFailed => "connectors.connection_failed",
            Self::ProtocolError => "connectors.protocol_error",
            Self::RemoteError => "connectors.remote_error",
            Self::McpAuthRequired => "connectors.mcp_auth_required",
            Self::McpResultUnknown => "connectors.mcp_result_unknown",
            Self::McpBundleInvalidBundle => "connectors.mcpb_invalid_bundle",
            Self::McpBundleDigestChanged => "connectors.mcpb_digest_changed",
            Self::McpBundleRuntimeMissing => "connectors.mcpb_runtime_missing",
            Self::McpBundleStorageFailed => "connectors.mcpb_storage_failed",
            Self::A2aInterfaceUnsupported => "connectors.a2a_interface_unsupported",
            Self::A2aIdentityMismatch => "connectors.a2a_identity_mismatch",
            Self::A2aRemoteFailed => "connectors.a2a_remote_failed",
            Self::A2aResultUnknown => "connectors.a2a_result_unknown",
            Self::BrowserBusy => "connectors.browser_busy",
            Self::BrowserMissing => "connectors.browser_missing",
            Self::BrowserLaunchFailed => "connectors.browser_launch_failed",
            Self::BrowserSessionUnavailable => "connectors.browser_session_unavailable",
            Self::BrowserTabUnavailable => "connectors.browser_tab_unavailable",
            Self::BrowserInputStale => "connectors.browser_input_stale",
            Self::BrowserReferenceStale => "connectors.browser_reference_stale",
            Self::BrowserDisconnected => "connectors.browser_disconnected",
            Self::BrowserNavigationFailed => "connectors.browser_navigation_failed",
            Self::SearchChallengeRequired => "connectors.search_challenge_required",
            Self::SearchQueryTooLong => "connectors.search_query_too_long",
            Self::SearchAuthenticationFailed => "connectors.search_authentication_failed",
            Self::SearchQuotaExceeded => "connectors.search_quota_exceeded",
            Self::SearchRateLimited => "connectors.search_rate_limited",
            Self::SearchUnavailable => "connectors.search_unavailable",
            Self::FetchRedirectLimit => "connectors.fetch_redirect_limit",
            Self::FetchInvalidRedirect => "connectors.fetch_invalid_redirect",
            Self::FetchUnsupportedMediaType => "connectors.fetch_unsupported_media_type",
        };
        ErrorCode::from_static(code)
    }
}

impl fmt::Display for ConnectorErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().as_str())
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ConnectorError {
    kind: ConnectorErrorCode,
    external_message: Option<ExternalMessage>,
    source: Option<Arc<dyn Error + Send + Sync + 'static>>,
}

impl ConnectorError {
    pub fn new(kind: ConnectorErrorCode) -> Self {
        Self {
            kind,
            external_message: None,
            source: None,
        }
    }

    pub fn invalid_request() -> Self {
        Self::new(ConnectorErrorCode::InvalidRequest)
    }

    pub fn cancelled() -> Self {
        Self::new(ConnectorErrorCode::Cancelled)
    }

    pub fn timeout() -> Self {
        Self::new(ConnectorErrorCode::Timeout)
    }

    pub fn permission_denied() -> Self {
        Self::new(ConnectorErrorCode::PermissionDenied)
    }

    pub fn conflict() -> Self {
        Self::new(ConnectorErrorCode::Conflict)
    }

    pub fn unsupported() -> Self {
        Self::new(ConnectorErrorCode::Unsupported)
    }

    pub fn too_large() -> Self {
        Self::new(ConnectorErrorCode::TooLarge)
    }

    pub fn connection_failed() -> Self {
        Self::new(ConnectorErrorCode::ConnectionFailed)
    }

    pub fn protocol_error() -> Self {
        Self::new(ConnectorErrorCode::ProtocolError)
    }

    pub fn remote_error() -> Self {
        Self::new(ConnectorErrorCode::RemoteError)
    }

    pub fn with_external_message(mut self, message: &str) -> Self {
        self.external_message = ExternalMessage::new(message);
        self
    }

    pub fn with_source(mut self, source: impl Error + Send + Sync + 'static) -> Self {
        self.source = Some(Arc::new(source));
        self
    }

    pub fn kind(&self) -> ConnectorErrorCode {
        self.kind
    }

    pub fn code(&self) -> ErrorCode {
        self.kind.code()
    }

    pub fn external_message(&self) -> Option<&ExternalMessage> {
        self.external_message.as_ref()
    }
}

impl fmt::Display for ConnectorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.kind.code().as_str())
    }
}

impl Error for ConnectorError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source
            .as_ref()
            .map(|source| &**source as &(dyn Error + 'static))
    }
}

#[derive(Debug)]
struct SharedSource(Arc<dyn Error + Send + Sync + 'static>);

impl fmt::Display for SharedSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl Error for SharedSource {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.0.as_ref())
    }
}

impl From<ConnectorError> for AppError {
    fn from(error: ConnectorError) -> Self {
        let ConnectorError {
            kind,
            external_message,
            source,
        } = error;
        let mut builder = AppError::builder(kind.code());
        if let Some(message) = external_message {
            builder = builder.external_message(message.as_str());
        }
        if let Some(source) = source {
            builder = builder.source(SharedSource(source));
        }
        builder.build()
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::time::Duration;

    use super::*;

    #[test]
    fn deadline_is_inherited_by_child_context() {
        let deadline = Instant::now() + Duration::from_secs(30);
        let context = RequestContext::new(deadline, CancellationToken::new());
        let child = context.clone();
        assert_eq!(child.deadline(), deadline);
    }

    #[test]
    fn expired_deadline_is_observable() {
        let expired = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let context = RequestContext::new(expired, CancellationToken::new());
        assert!(context.deadline() <= Instant::now());
    }

    #[test]
    fn cancelled_context_reports_cancellation() {
        let cancel = CancellationToken::new();
        let context = RequestContext::new(Instant::now(), cancel.clone());
        assert!(!context.cancellation().is_cancelled());
        cancel.cancel();
        assert!(context.cancellation().is_cancelled());
    }

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(
            ConnectorErrorCode::McpAuthRequired.code().as_str(),
            "connectors.mcp_auth_required"
        );
        assert_eq!(
            ConnectorErrorCode::A2aResultUnknown.code().as_str(),
            "connectors.a2a_result_unknown"
        );
        assert_eq!(
            ConnectorErrorCode::BrowserNavigationFailed.code().as_str(),
            "connectors.browser_navigation_failed"
        );
        assert_eq!(
            ConnectorErrorCode::FetchUnsupportedMediaType
                .code()
                .as_str(),
            "connectors.fetch_unsupported_media_type"
        );
    }

    #[test]
    fn connector_error_converts_to_app_error() {
        let error = ConnectorError::new(ConnectorErrorCode::ProtocolError)
            .with_external_message("remote returned an invalid frame")
            .with_source(io::Error::new(io::ErrorKind::InvalidData, "raw detail"));
        let app: AppError = error.into();
        assert_eq!(app.code().as_str(), "connectors.protocol_error");
        assert_eq!(
            app.external_message().map(|message| message.as_str()),
            Some("remote returned an invalid frame")
        );
        assert!(app.source().is_some());
    }
}
