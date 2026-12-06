use crate::*;

impl AppHandle {
    pub async fn watch_connector_browser(
        &self,
        _session: BrowserSessionId,
    ) -> Result<ConnectorBrowserView, AppError> {
        Err(unavailable())
    }
}
