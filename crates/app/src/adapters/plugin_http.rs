use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::time::Instant;

use connectors::{
    ConnectorError, ConnectorErrorCode, FetchOptions, HttpPolicy, HttpRequest, HttpResponse,
    RequestContext, SearchOptions, WebClient, WebNetwork,
};
use plugins::{
    CallContext, PermissionGrants, PermissionSet, PluginError, PluginErrorCode, PluginHttpMethod,
    PluginHttpRequest, PluginHttpResponse, PluginId,
};
use types::CancellationToken;
use url::{Host, Url};

use crate::*;

const MAX_PLUGIN_HTTP_BODY: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct PluginHttpCall {
    plugin: PluginId,
    deadline: Instant,
    cancellation: CancellationToken,
    effective_grants: PermissionGrants,
    request: PluginHttpRequest,
}

impl PluginHttpCall {
    pub fn new(
        call: &CallContext,
        live_grants: &PermissionGrants,
        declared_permissions: &PermissionSet,
        request: PluginHttpRequest,
    ) -> Self {
        Self {
            plugin: call.plugin().clone(),
            deadline: call.deadline(),
            cancellation: call.cancellation().clone(),
            effective_grants: live_grants.intersect(declared_permissions),
            request,
        }
    }

    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    pub fn effective_grants(&self) -> &PermissionGrants {
        &self.effective_grants
    }

    pub fn request(&self) -> &PluginHttpRequest {
        &self.request
    }
}

impl AppHandle {
    pub fn plugin_http_call(
        call: &CallContext,
        live_grants: &PermissionGrants,
        declared_permissions: &PermissionSet,
        request: PluginHttpRequest,
    ) -> PluginHttpCall {
        PluginHttpCall::new(call, live_grants, declared_permissions, request)
    }

    pub async fn plugin_http_request(
        &self,
        call: PluginHttpCall,
    ) -> Result<HttpResponse, AppError> {
        self.on_runtime(async move {
            execute_plugin_http(
                call.plugin(),
                call.deadline(),
                call.cancellation(),
                call.effective_grants(),
                call.request().clone(),
            )
            .await
            .map_err(AppError::from)
        })
        .await
    }
}

pub(crate) async fn send_plugin_http(
    _handle: &AppHandle,
    call: &CallContext,
    live_grants: &PermissionGrants,
    declared_permissions: &PermissionSet,
    request: PluginHttpRequest,
) -> Result<PluginHttpResponse, PluginError> {
    call.check()?;
    let effective_grants = live_grants.intersect(declared_permissions);
    let response = execute_plugin_http(
        call.plugin(),
        call.deadline(),
        call.cancellation(),
        &effective_grants,
        request,
    )
    .await?;
    Ok(PluginHttpResponse::new(
        response.status_code(),
        response.headers().to_vec(),
        response.body().to_vec(),
    ))
}

async fn execute_plugin_http(
    plugin: &PluginId,
    deadline: Instant,
    cancellation: &CancellationToken,
    grants: &PermissionGrants,
    request: PluginHttpRequest,
) -> Result<HttpResponse, PluginError> {
    let started = Instant::now();
    let result = execute_plugin_http_inner(deadline, cancellation, grants, request).await;
    match &result {
        Ok(response) => logging::debug!(
            plugin = plugin.as_str(),
            status = response.status_code(),
            duration_ms = started.elapsed().as_millis() as u64,
            "app.plugin_http_finished"
        ),
        Err(error) => logging::debug!(
            plugin = plugin.as_str(),
            code = error.code().as_str(),
            duration_ms = started.elapsed().as_millis() as u64,
            "app.plugin_http_failed"
        ),
    }
    result
}

async fn execute_plugin_http_inner(
    deadline: Instant,
    cancellation: &CancellationToken,
    grants: &PermissionGrants,
    request: PluginHttpRequest,
) -> Result<HttpResponse, PluginError> {
    if request.uses_bound_auth() {
        return Err(plugin_error(PluginErrorCode::CapabilityUnavailable));
    }
    check_context(deadline, cancellation)?;
    let url =
        Url::parse(request.url()).map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?;
    if url.scheme() != "https" {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    let Some(Host::Domain(host)) = url.host() else {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    };
    let canonical_origin = url.origin().ascii_serialization();
    if !grants.permits_origin(&canonical_origin) {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    if request.body().len() > MAX_PLUGIN_HTTP_BODY {
        return Err(plugin_error(PluginErrorCode::ResourceLimit));
    }
    let port = url
        .port_or_known_default()
        .ok_or_else(|| plugin_error(PluginErrorCode::PermissionDenied))?;
    let addresses = resolve_addresses(host, port, deadline, cancellation).await?;
    if addresses
        .iter()
        .any(|address| !public_address(address.ip()))
    {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    if url.port().is_some() {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    let method = match request.method() {
        PluginHttpMethod::Get => "GET",
        PluginHttpMethod::Post => "POST",
        PluginHttpMethod::Put => "PUT",
        PluginHttpMethod::Patch => "PATCH",
        PluginHttpMethod::Delete => "DELETE",
    };
    let method = method
        .parse()
        .map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?;
    let mut http = HttpRequest::new(method, request.url());
    for (name, value) in request.headers() {
        if !request_header_allowed(name) {
            continue;
        }
        http = http
            .with_header(name, value)
            .map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?;
    }
    if !request.body().is_empty() {
        http = http.with_body(request.body().to_vec());
    }
    let policy = HttpPolicy::new(vec![host.to_owned()])
        .map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?
        .with_request_limit(MAX_PLUGIN_HTTP_BODY)
        .map_err(|_| plugin_error(PluginErrorCode::CapabilityUnavailable))?
        .with_response_limit(MAX_PLUGIN_HTTP_BODY)
        .map_err(|_| plugin_error(PluginErrorCode::CapabilityUnavailable))?
        .with_follow_redirects(false);
    let client = WebClient::new(
        SearchOptions::default(),
        FetchOptions::default().with_network(WebNetwork::Direct),
    )
    .map_err(connector_error)?;
    client
        .request(
            http,
            policy,
            RequestContext::new(deadline, cancellation.clone()),
        )
        .await
        .map_err(connector_error)
}

fn check_context(deadline: Instant, cancellation: &CancellationToken) -> Result<(), PluginError> {
    if cancellation.is_cancelled() {
        return Err(plugin_error(PluginErrorCode::Cancelled));
    }
    if Instant::now() >= deadline {
        return Err(plugin_error(PluginErrorCode::Timeout));
    }
    Ok(())
}

async fn resolve_addresses(
    host: &str,
    port: u16,
    deadline: Instant,
    cancellation: &CancellationToken,
) -> Result<Vec<SocketAddr>, PluginError> {
    let host = host.to_owned();
    let resolved = tokio::select! {
        biased;
        _ = cancellation.cancelled() => return Err(plugin_error(PluginErrorCode::Cancelled)),
        _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
            return Err(plugin_error(PluginErrorCode::Timeout));
        }
        resolved = tokio::task::spawn_blocking(move || {
            (host.as_str(), port)
                .to_socket_addrs()
                .map(|addresses| addresses.collect::<Vec<_>>())
        }) => resolved,
    };
    let addresses = resolved
        .map_err(|_| plugin_error(PluginErrorCode::CapabilityUnavailable))?
        .map_err(|_| plugin_error(PluginErrorCode::CapabilityUnavailable))?;
    if addresses.is_empty() {
        return Err(plugin_error(PluginErrorCode::CapabilityUnavailable));
    }
    Ok(addresses)
}

fn request_header_allowed(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if name.starts_with("proxy-") {
        return false;
    }
    !matches!(
        name.as_str(),
        "authorization"
            | "cookie"
            | "cookie2"
            | "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "keep-alive"
            | "te"
            | "trailer"
            | "upgrade"
            | "expect"
            | "http2-settings"
    )
}

fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => public_ipv4(address),
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                return public_ipv4(mapped);
            }
            public_ipv6(address)
        }
    }
}

fn public_ipv4(address: Ipv4Addr) -> bool {
    let octets = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_broadcast()
        || address.is_documentation()
        || address.is_multicast()
        || address.is_unspecified()
        || octets[0] == 0
        || (octets[0] == 100 && (octets[1] & 0xc0) == 64)
        || (octets[0] == 198 && (octets[1] & 0xfe) == 18)
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
        || octets[0] >= 240)
}

fn public_ipv6(address: Ipv6Addr) -> bool {
    if address.is_loopback()
        || address.is_multicast()
        || address.is_unique_local()
        || address.is_unicast_link_local()
        || address.is_unspecified()
    {
        return false;
    }
    let segments = address.segments();
    if (segments[0] & 0xe000) != 0x2000 {
        return false;
    }
    if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        return false;
    }
    if segments[0] == 0x2001 && segments[1] <= 0x01ff {
        return false;
    }
    if segments[0] == 0x0064 && segments[1] == 0xff9b {
        return false;
    }
    if segments[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (segments[1] >> 8) as u8,
            segments[1] as u8,
            (segments[2] >> 8) as u8,
            segments[2] as u8,
        );
        return public_ipv4(embedded);
    }
    !(segments[0] == 0x3fff && (segments[1] & 0xf000) == 0)
}

fn connector_error(error: ConnectorError) -> PluginError {
    let code = match error.kind() {
        ConnectorErrorCode::Cancelled => PluginErrorCode::Cancelled,
        ConnectorErrorCode::Timeout => PluginErrorCode::Timeout,
        ConnectorErrorCode::PermissionDenied => PluginErrorCode::PermissionDenied,
        ConnectorErrorCode::TooLarge => PluginErrorCode::ResourceLimit,
        ConnectorErrorCode::InvalidRequest => PluginErrorCode::PermissionDenied,
        _ => PluginErrorCode::CapabilityUnavailable,
    };
    plugin_error(code)
}

fn plugin_error(code: PluginErrorCode) -> PluginError {
    PluginError::new(code)
}

#[cfg(test)]
mod tests {
    use super::request_header_allowed;

    #[test]
    fn strips_credential_proxy_and_hop_by_hop_request_headers() {
        for name in [
            "Authorization",
            "Cookie",
            "Cookie2",
            "Proxy-Authorization",
            "Proxy-Authenticate",
            "Proxy-Connection",
            "Proxy-Custom",
            "Connection",
            "Keep-Alive",
            "Transfer-Encoding",
            "TE",
            "Trailer",
            "Upgrade",
            "Host",
            "Content-Length",
            "Expect",
            "HTTP2-Settings",
        ] {
            assert!(!request_header_allowed(name), "{name}");
        }
        for name in ["Accept", "Content-Type", "X-Plugin-Data"] {
            assert!(request_header_allowed(name), "{name}");
        }
    }
}
