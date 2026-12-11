use std::time::{Duration, Instant};

use connectors::{HttpPolicy, HttpRequest, HttpResponse, RequestContext};
use types::CancellationToken;

use super::connector_tools::web_client;
use crate::*;

const PLUGIN_HTTP_TIMEOUT: Duration = Duration::from_secs(30);

impl AppHandle {
    pub async fn plugin_http_request(
        &self,
        manifest_hosts: Vec<String>,
        request: HttpRequest,
    ) -> Result<HttpResponse, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (value, _) = handle.connector_settings_value()?;
            let client = web_client(&handle, &value)?;
            let policy = HttpPolicy::new(manifest_hosts)
                .map_err(AppError::from)?
                .with_response_limit(2 * 1024 * 1024)
                .map_err(AppError::from)?;
            client
                .request(
                    request,
                    policy,
                    RequestContext::new(
                        Instant::now() + PLUGIN_HTTP_TIMEOUT,
                        CancellationToken::new(),
                    ),
                )
                .await
                .map_err(AppError::from)
        })
        .await
    }
}
