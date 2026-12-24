use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Instant;

use connectors::{
    ConnectorError, ConnectorErrorCode, FetchOptions, HttpPolicy, HttpRequest, HttpResponse,
    RequestContext, SearchOptions, WebClient, WebNetwork,
};
use plugins::{
    CallContext, CallPurpose, PermissionGrants, PermissionSet, PluginError, PluginErrorCode,
    PluginHttpMethod, PluginHttpRequest, PluginHttpResponse, PluginId, PluginMediaType,
    PluginStagedResponse, ProviderAuth, ProviderDispatch,
};
use types::CancellationToken;
use url::{Host, Url};

use crate::*;

const MAX_PLUGIN_HTTP_BODY: usize = 2 * 1024 * 1024;
const MAX_MEDIA_REQUEST_BODY: usize = 128 * 1024 * 1024;
const MAX_MEDIA_RESPONSE_BODY: usize = 64 * 1024 * 1024;
const MAX_MEDIA_STAGED_RESPONSE: usize = 128 * 1024 * 1024;
const MAX_MEDIA_STAGED_FILE: u64 = 100 * 1024 * 1024;
const MAX_RESPONSE_HEADERS: usize = 64;
const MAX_RESPONSE_HEADER_VALUE: usize = 8 * 1024;

#[derive(Clone, Debug)]
pub struct PluginHttpCall {
    plugin: PluginId,
    purpose: CallPurpose,
    deadline: Instant,
    cancellation: CancellationToken,
    effective_grants: PermissionGrants,
    provider_auth: Option<Arc<ProviderAuth>>,
    dispatch: Option<ProviderDispatch>,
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
            purpose: call.purpose(),
            deadline: call.deadline(),
            cancellation: call.cancellation().clone(),
            effective_grants: live_grants.intersect(declared_permissions),
            provider_auth: call.provider_auth().cloned(),
            dispatch: call.dispatch().cloned(),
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

    fn check(&self) -> Result<(), PluginError> {
        if self.cancellation.is_cancelled() {
            return Err(plugin_error(PluginErrorCode::Cancelled));
        }
        if Instant::now() >= self.deadline {
            return Err(plugin_error(PluginErrorCode::Timeout));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResponseMode {
    Buffered,
    Staged,
}

#[derive(Clone, Copy, Debug)]
struct HttpLimits {
    request: usize,
    response: usize,
    staged_file: Option<u64>,
}

impl HttpLimits {
    fn for_call(purpose: CallPurpose, mode: ResponseMode) -> Result<Self, PluginError> {
        match purpose {
            CallPurpose::ProviderGenerate
            | CallPurpose::ProviderResume
            | CallPurpose::ProviderPrice
            | CallPurpose::ProviderBalance => {
                let staged_file = match mode {
                    ResponseMode::Buffered => None,
                    ResponseMode::Staged => Some(MAX_MEDIA_STAGED_FILE),
                };
                Ok(Self {
                    request: MAX_MEDIA_REQUEST_BODY,
                    response: if staged_file.is_some() {
                        MAX_MEDIA_STAGED_RESPONSE
                    } else {
                        MAX_MEDIA_RESPONSE_BODY
                    },
                    staged_file,
                })
            }
            CallPurpose::Activate
            | CallPurpose::Deactivate
            | CallPurpose::RenderSettings
            | CallPurpose::SettingsEvent
            | CallPurpose::NodeAction
            | CallPurpose::HostEvent
            | CallPurpose::ProviderBind
            | CallPurpose::ProviderCancel
            | CallPurpose::AssistantPrompt
            | CallPurpose::AssistantBeforeTurn
            | CallPurpose::AssistantAfterReply
            | CallPurpose::AssistantTool
            | CallPurpose::AssistantCommand
            | CallPurpose::AssistantPromptLayout
            | CallPurpose::AssistantHook
            | CallPurpose::AssistantRuntime => {
                if mode == ResponseMode::Staged {
                    return Err(plugin_error(PluginErrorCode::CapabilityUnavailable));
                }
                Ok(Self {
                    request: MAX_PLUGIN_HTTP_BODY,
                    response: MAX_PLUGIN_HTTP_BODY,
                    staged_file: None,
                })
            }
        }
    }
}

#[derive(Clone, Debug)]
struct PreparedHttp {
    url: Url,
    host: String,
    loopback: bool,
    method: PluginHttpMethod,
    headers: Vec<(String, String)>,
    body: PreparedBody,
}

#[derive(Clone, Debug)]
enum PreparedBody {
    Empty,
    Owned(Vec<u8>),
    Shared(Arc<[u8]>),
}

struct AuthBinding<'a> {
    origin: &'a str,
    path_prefixes: &'a [String],
    header: &'a str,
    scheme: Option<&'a str>,
    secret: &'a str,
}

fn auth_binding(auth: &ProviderAuth) -> AuthBinding<'_> {
    AuthBinding {
        origin: auth.origin(),
        path_prefixes: auth.path_prefixes(),
        header: auth.header(),
        scheme: auth.scheme(),
        secret: auth.secret().expose().as_str(),
    }
}

fn media_body_bytes(request: &PluginHttpRequest) -> Option<Arc<[u8]>> {
    request.media_body().map(|body| Arc::clone(body.bytes()))
}

fn prepare_plugin_http(
    request: &PluginHttpRequest,
    grants: &PermissionGrants,
    auth: Option<&ProviderAuth>,
    limits: HttpLimits,
) -> Result<PreparedHttp, PluginError> {
    let url =
        Url::parse(request.url()).map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    let auth_matches_origin =
        auth.is_some_and(|auth| url.origin().ascii_serialization() == auth.origin());
    let loopback = is_loopback_http_target(&url)
        && grants.permits_loopback()
        && request.uses_bound_auth()
        && auth_matches_origin;
    let host = if loopback {
        let Some(Host::Ipv4(host)) = url.host() else {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        };
        host.to_string()
    } else {
        if url.scheme() != "https" {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        }
        let Some(Host::Domain(host)) = url.host() else {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        };
        if url.port().is_some() {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        }
        if !grants.permits_origin(&url.origin().ascii_serialization()) {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        }
        host.to_owned()
    };
    if request.uses_bound_auth() {
        let Some(auth) = auth else {
            return Err(plugin_error(PluginErrorCode::CapabilityUnavailable));
        };
        let auth = auth_binding(auth);
        if url.origin().ascii_serialization() != auth.origin
            || (!loopback && !grants.permits_origin(auth.origin))
            || !auth
                .path_prefixes
                .iter()
                .any(|prefix| url.path().starts_with(prefix))
        {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        }
    }
    if request.media_body().is_some() && !request.body().is_empty() {
        return Err(plugin_error(PluginErrorCode::PermissionDenied));
    }
    let body_length = request
        .media_body()
        .map_or_else(|| request.body().len(), |body| body.bytes().len());
    if body_length > limits.request {
        return Err(plugin_error(PluginErrorCode::ResourceLimit));
    }
    let body = match media_body_bytes(request) {
        Some(bytes) => PreparedBody::Shared(bytes),
        None if !request.body().is_empty() => PreparedBody::Owned(request.body().to_vec()),
        None => PreparedBody::Empty,
    };
    let auth_header = auth.map(|auth| auth.header().to_ascii_lowercase());
    let mut headers = Vec::with_capacity(request.headers().len() + 1);
    for (name, value) in request.headers() {
        if auth_header
            .as_deref()
            .is_some_and(|header| name.eq_ignore_ascii_case(header))
            || !request_header_allowed(name)
        {
            continue;
        }
        headers.push((name.clone(), value.clone()));
    }
    if request.uses_bound_auth()
        && let Some(auth) = auth
    {
        let auth = auth_binding(auth);
        let value = match auth.scheme {
            Some(scheme) => format!("{scheme} {}", auth.secret),
            None => auth.secret.to_owned(),
        };
        headers.push((auth.header.to_owned(), value));
    }
    Ok(PreparedHttp {
        url,
        host,
        loopback,
        method: request.method(),
        headers,
        body,
    })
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
            execute_plugin_http(&call, ResponseMode::Buffered)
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
    let http_call = PluginHttpCall::new(call, live_grants, declared_permissions, request);
    let response = execute_plugin_http(&http_call, ResponseMode::Buffered).await?;
    let (status, headers, body) = response.into_parts();
    Ok(PluginHttpResponse::new(status, headers, body))
}

pub(crate) async fn send_plugin_http_staged(
    handle: &AppHandle,
    call: &CallContext,
    live_grants: &PermissionGrants,
    declared_permissions: &PermissionSet,
    request: PluginHttpRequest,
) -> Result<PluginStagedResponse, PluginError> {
    call.check()?;
    let http_call = PluginHttpCall::new(call, live_grants, declared_permissions, request);
    let response = execute_plugin_http(&http_call, ResponseMode::Staged).await?;
    let (status, headers, body) = response.into_parts();
    let mime_type = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| normalize_mime(value))
        .ok_or_else(|| plugin_error(PluginErrorCode::CapabilityUnavailable))?;
    let media_type = plugin_media_type(&mime_type)
        .ok_or_else(|| plugin_error(PluginErrorCode::CapabilityUnavailable))?;
    let staging =
        crate::adapters::plugin_host::stage_plugin_media(handle, call, media_type, mime_type, body)
            .await?;
    Ok(PluginStagedResponse::new(status, headers, staging))
}

async fn execute_plugin_http(
    call: &PluginHttpCall,
    mode: ResponseMode,
) -> Result<HttpResponse, PluginError> {
    let started = Instant::now();
    let result = execute_plugin_http_inner(call, mode).await;
    match &result {
        Ok(response) => logging::debug!(
            plugin = call.plugin().as_str(),
            status = response.status_code(),
            duration_ms = started.elapsed().as_millis() as u64,
            "app.plugin_http_finished"
        ),
        Err(error) => logging::debug!(
            plugin = call.plugin().as_str(),
            code = error.code().as_str(),
            duration_ms = started.elapsed().as_millis() as u64,
            "app.plugin_http_failed"
        ),
    }
    result
}

async fn execute_plugin_http_inner(
    call: &PluginHttpCall,
    mode: ResponseMode,
) -> Result<HttpResponse, PluginError> {
    call.check()?;
    let limits = HttpLimits::for_call(call.purpose, mode)?;
    let prepared = prepare_plugin_http(
        &call.request,
        &call.effective_grants,
        call.provider_auth.as_deref(),
        limits,
    )?;
    if !prepared.loopback {
        let Some(Host::Domain(host)) = prepared.url.host() else {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        };
        let port = prepared
            .url
            .port_or_known_default()
            .ok_or_else(|| plugin_error(PluginErrorCode::PermissionDenied))?;
        let addresses = resolve_addresses(host, port, call.deadline, &call.cancellation)
            .await
            .inspect_err(|error| record_network_failure(call, error))?;
        if addresses
            .iter()
            .any(|address| !public_address(address.ip()))
        {
            return Err(plugin_error(PluginErrorCode::PermissionDenied));
        }
    }
    let method = match prepared.method {
        PluginHttpMethod::Get => "GET",
        PluginHttpMethod::Post => "POST",
        PluginHttpMethod::Put => "PUT",
        PluginHttpMethod::Patch => "PATCH",
        PluginHttpMethod::Delete => "DELETE",
    };
    let method = method
        .parse()
        .map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?;
    let mut http = HttpRequest::new(method, prepared.url.as_str());
    for (name, value) in &prepared.headers {
        http = http
            .with_header(name, value)
            .map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?;
    }
    http = match prepared.body {
        PreparedBody::Empty => http,
        PreparedBody::Owned(bytes) => http.with_body(bytes),
        PreparedBody::Shared(bytes) => http.with_body_shared(bytes),
    };
    let loopback_port = if prepared.loopback {
        Some(
            prepared
                .url
                .port()
                .ok_or_else(|| plugin_error(PluginErrorCode::PermissionDenied))?,
        )
    } else {
        None
    };
    let policy = request_policy(loopback_port, &prepared.host, limits)?;
    let search = SearchOptions::default();
    let fetch = FetchOptions::default().with_network(WebNetwork::Direct);
    let client = if prepared.loopback {
        WebClient::with_loopback(search, fetch)
    } else {
        WebClient::new(search, fetch)
    }
    .map_err(connector_error)?;
    if let Some(dispatch) = &call.dispatch {
        dispatch.begin();
    }
    let response = client
        .request(
            http,
            policy,
            RequestContext::new(call.deadline, call.cancellation.clone()),
        )
        .await
        .map_err(|error| {
            if error.failed_before_send()
                && let Some(dispatch) = &call.dispatch
            {
                dispatch.retract();
            }
            let error = connector_error(error);
            record_network_failure(call, &error);
            error
        })?;
    if let Some(limit) = limits.staged_file
        && response.body().len() as u64 > limit
    {
        return Err(plugin_error(PluginErrorCode::ResourceLimit));
    }
    let (status, headers, body) = response.into_parts();
    let secret = call
        .provider_auth
        .as_deref()
        .map(|auth| auth.secret().expose().as_str());
    Ok(HttpResponse::new(
        status,
        filter_response_headers(&headers, secret),
        redact_response_body(body, secret),
    ))
}

fn request_policy(
    loopback: Option<u16>,
    host: &str,
    limits: HttpLimits,
) -> Result<HttpPolicy, PluginError> {
    let policy = if let Some(port) = loopback {
        HttpPolicy::new_loopback(port)
    } else {
        HttpPolicy::new(vec![host.to_owned()])
            .map_err(|_| plugin_error(PluginErrorCode::PermissionDenied))?
    };
    Ok(policy
        .with_request_limit(limits.request)
        .map_err(|_| plugin_error(PluginErrorCode::CapabilityUnavailable))?
        .with_response_limit(limits.response)
        .map_err(|_| plugin_error(PluginErrorCode::CapabilityUnavailable))?
        .with_follow_redirects(false))
}

fn is_loopback_http_target(url: &Url) -> bool {
    url.scheme() == "http"
        && matches!(url.host(), Some(Host::Ipv4(address)) if address == Ipv4Addr::LOCALHOST)
        && url.port().is_some()
}

fn normalize_mime(value: &str) -> String {
    value
        .split(';')
        .next()
        .unwrap_or(value)
        .trim()
        .to_ascii_lowercase()
}

fn plugin_media_type(mime: &str) -> Option<PluginMediaType> {
    if mime.starts_with("image/") {
        Some(PluginMediaType::Image)
    } else if mime.starts_with("video/") {
        Some(PluginMediaType::Video)
    } else if mime.starts_with("audio/") {
        Some(PluginMediaType::Audio)
    } else {
        None
    }
}

fn filter_response_headers(
    headers: &[(String, String)],
    secret: Option<&str>,
) -> Vec<(String, String)> {
    let mut filtered = Vec::new();
    for (name, value) in headers {
        if filtered.len() >= MAX_RESPONSE_HEADERS {
            break;
        }
        let name_lower = name.to_ascii_lowercase();
        if matches!(
            name_lower.as_str(),
            "set-cookie" | "set-cookie2" | "www-authenticate" | "proxy-authenticate"
        ) {
            continue;
        }
        if value.len() > MAX_RESPONSE_HEADER_VALUE {
            continue;
        }
        if secret.is_some_and(|secret| !secret.is_empty() && value.contains(secret)) {
            continue;
        }
        filtered.push((name.clone(), value.clone()));
    }
    filtered
}

fn redact_response_body(body: Vec<u8>, secret: Option<&str>) -> Vec<u8> {
    let Some(secret) = secret.filter(|secret| !secret.is_empty()) else {
        return body;
    };
    let needle = secret.as_bytes();
    if needle.len() > body.len() {
        return body;
    }
    let lps = build_kmp_table(needle);
    let mut output: Option<Vec<u8>> = None;
    let mut copy_from = 0usize;
    let mut i = 0usize;
    let mut j = 0usize;
    while i < body.len() {
        if body[i] == needle[j] {
            i += 1;
            j += 1;
            if j == needle.len() {
                let match_start = i - needle.len();
                let buffer = output.get_or_insert_with(|| Vec::with_capacity(body.len()));
                buffer.extend_from_slice(&body[copy_from..match_start]);
                buffer.extend_from_slice(b"[redacted]");
                copy_from = i;
                j = 0;
            }
        } else if j > 0 {
            j = lps[j - 1];
        } else {
            i += 1;
        }
    }
    match output {
        Some(mut buffer) => {
            buffer.extend_from_slice(&body[copy_from..]);
            buffer
        }
        None => body,
    }
}

fn build_kmp_table(needle: &[u8]) -> Vec<usize> {
    let mut lps = vec![0usize; needle.len()];
    let mut len = 0usize;
    let mut i = 1usize;
    while i < needle.len() {
        if needle[i] == needle[len] {
            len += 1;
            lps[i] = len;
            i += 1;
        } else if len > 0 {
            len = lps[len - 1];
        } else {
            lps[i] = 0;
            i += 1;
        }
    }
    lps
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

fn record_network_failure(call: &PluginHttpCall, error: &PluginError) {
    if error.code() == PluginErrorCode::CapabilityUnavailable
        && let Some(dispatch) = &call.dispatch
    {
        dispatch.record_network_failure();
    }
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
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{
        HttpLimits, MAX_PLUGIN_HTTP_BODY, PluginHttpCall, ResponseMode, execute_plugin_http,
        filter_response_headers, prepare_plugin_http, redact_response_body, request_header_allowed,
        request_policy,
    };
    use plugins::{
        CallPurpose, PermissionGrants, PluginErrorCode, PluginHttpMethod, PluginHttpRequest,
        PluginId, ProviderAuth, ProviderDispatch,
    };
    use tokio::io::AsyncReadExt as _;
    use tokio::net::TcpListener;
    use types::CancellationToken;

    fn provider_auth() -> ProviderAuth {
        ProviderAuth::new(
            "https://generativelanguage.googleapis.com",
            vec!["/v1beta/".to_owned(), "/upload/v1beta/".to_owned()],
            "x-goog-api-key",
            logging::Secret::new("secret-key".to_owned()),
        )
    }

    fn grants() -> PermissionGrants {
        PermissionGrants::default().with_network_origins(vec![
            "https://generativelanguage.googleapis.com".to_owned(),
            "https://other.example".to_owned(),
        ])
    }

    fn media_limits(mode: ResponseMode) -> HttpLimits {
        HttpLimits::for_call(CallPurpose::ProviderGenerate, mode).expect("media limits")
    }

    #[test]
    fn bound_auth_is_injected_only_on_the_declared_origin_and_path() {
        let auth = provider_auth();
        let request = PluginHttpRequest::new(
            PluginHttpMethod::Post,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini:generateContent",
        )
        .with_header("x-goog-api-key", "guest-key")
        .expect("guest header")
        .with_header("Authorization", "Bearer guest")
        .expect("guest header")
        .with_header("X-Plugin-Data", "keep")
        .expect("guest header")
        .with_bound_auth(true);
        let prepared = prepare_plugin_http(
            &request,
            &grants(),
            Some(&auth),
            media_limits(ResponseMode::Buffered),
        )
        .expect("prepared");
        assert_eq!(
            prepared
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("x-goog-api-key"))
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>(),
            vec!["secret-key"]
        );
        assert!(
            prepared
                .headers
                .iter()
                .any(|(name, value)| name == "X-Plugin-Data" && value == "keep")
        );
        assert!(
            !prepared
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        );

        for url in [
            "https://generativelanguage.googleapis.com/v1/models/gemini",
            "https://generativelanguage.googleapis.com/upload/v1beta/files",
            "https://other.example/v1beta/models/gemini",
        ] {
            let request = PluginHttpRequest::new(PluginHttpMethod::Get, url).with_bound_auth(true);
            let result = prepare_plugin_http(
                &request,
                &grants(),
                Some(&auth),
                media_limits(ResponseMode::Buffered),
            );
            if url.contains("/upload/v1beta/") {
                assert!(result.is_ok(), "{url}");
            } else {
                assert_eq!(
                    result.expect_err("bound auth denied").code(),
                    PluginErrorCode::PermissionDenied,
                    "{url}"
                );
            }
        }

        let request = PluginHttpRequest::new(
            PluginHttpMethod::Get,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini",
        )
        .with_bound_auth(true);
        let error = prepare_plugin_http(
            &request,
            &PermissionGrants::default(),
            Some(&auth),
            media_limits(ResponseMode::Buffered),
        )
        .expect_err("auth origin outside grants");
        assert_eq!(error.code(), PluginErrorCode::PermissionDenied);

        let error = prepare_plugin_http(
            &request,
            &grants(),
            None,
            media_limits(ResponseMode::Buffered),
        )
        .expect_err("bound auth without provider auth");
        assert_eq!(error.code(), PluginErrorCode::CapabilityUnavailable);
    }

    fn loopback_grants() -> PermissionGrants {
        PermissionGrants::default().with_loopback(true)
    }

    fn loopback_auth(origin: &str) -> ProviderAuth {
        ProviderAuth::new(
            origin,
            vec!["/v1/".to_owned()],
            "authorization",
            logging::Secret::new("local-secret".to_owned()),
        )
        .with_scheme("Bearer")
    }

    fn loopback_request(url: &str, bound: bool) -> PluginHttpRequest {
        PluginHttpRequest::new(PluginHttpMethod::Get, url)
            .with_header("Authorization", "Bearer guest-token")
            .expect("guest header")
            .with_bound_auth(bound)
    }

    #[test]
    fn loopback_requires_the_grant_the_exact_port_and_bound_auth() {
        let auth = loopback_auth("http://127.0.0.1:8295");
        let request = loopback_request("http://127.0.0.1:8295/v1/info", true);
        let prepared = prepare_plugin_http(
            &request,
            &loopback_grants(),
            Some(&auth),
            media_limits(ResponseMode::Buffered),
        )
        .expect("loopback prepared");
        assert!(prepared.loopback);
        assert_eq!(
            prepared
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value.as_str()),
            Some("Bearer local-secret")
        );
        assert!(
            !prepared
                .headers
                .iter()
                .any(|(_, value)| value == "Bearer guest-token")
        );

        for (url, grants) in [
            ("http://127.0.0.1:9000/v1/info", loopback_grants()),
            ("http://localhost:8295/v1/info", loopback_grants()),
            ("http://[::1]:8295/v1/info", loopback_grants()),
            ("http://192.168.1.4:8295/v1/info", loopback_grants()),
            ("http://0.0.0.0:8295/v1/info", loopback_grants()),
            ("http://127.0.0.1:8295/v1/info", PermissionGrants::default()),
        ] {
            let error = prepare_plugin_http(
                &loopback_request(url, true),
                &grants,
                Some(&auth),
                media_limits(ResponseMode::Buffered),
            )
            .expect_err(url);
            assert_eq!(error.code(), PluginErrorCode::PermissionDenied, "{url}");
        }

        let error = prepare_plugin_http(
            &loopback_request("http://127.0.0.1:8295/v1/info", false),
            &loopback_grants(),
            Some(&auth),
            media_limits(ResponseMode::Buffered),
        )
        .expect_err("unbound loopback");
        assert_eq!(error.code(), PluginErrorCode::PermissionDenied);

        let error = prepare_plugin_http(
            &loopback_request("http://127.0.0.1:8295/other/info", true),
            &loopback_grants(),
            Some(&auth),
            media_limits(ResponseMode::Buffered),
        )
        .expect_err("path outside the auth prefix");
        assert_eq!(error.code(), PluginErrorCode::PermissionDenied);
    }

    fn loopback_call(origin: &str, dispatch: &ProviderDispatch) -> PluginHttpCall {
        PluginHttpCall {
            plugin: PluginId::parse("example.test").expect("plugin id"),
            purpose: CallPurpose::ProviderGenerate,
            deadline: Instant::now() + Duration::from_secs(5),
            cancellation: CancellationToken::new(),
            effective_grants: loopback_grants(),
            provider_auth: Some(Arc::new(loopback_auth(origin))),
            dispatch: Some(dispatch.clone()),
            request: loopback_request(&format!("{origin}/v1/info"), true),
        }
    }

    #[tokio::test]
    async fn refused_connection_is_recorded_as_never_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let origin = format!("http://{}", listener.local_addr().expect("address"));
        drop(listener);
        let dispatch = ProviderDispatch::new();
        let error = execute_plugin_http(&loopback_call(&origin, &dispatch), ResponseMode::Buffered)
            .await
            .expect_err("refused connection");
        assert_eq!(error.code(), PluginErrorCode::CapabilityUnavailable);
        assert!(dispatch.network_failed());
        assert_eq!(dispatch.started(), 0);
    }

    #[tokio::test]
    async fn connection_dropped_after_the_request_is_recorded_as_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let origin = format!("http://{}", listener.local_addr().expect("address"));
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("connection");
            let mut request = [0_u8; 1024];
            stream.read(&mut request).await.expect("request")
        });
        let dispatch = ProviderDispatch::new();
        let error = execute_plugin_http(&loopback_call(&origin, &dispatch), ResponseMode::Buffered)
            .await
            .expect_err("dropped connection");
        assert!(server.await.expect("server") > 0);
        assert_eq!(error.code(), PluginErrorCode::CapabilityUnavailable);
        assert!(dispatch.network_failed());
        assert_eq!(dispatch.started(), 1);
    }

    #[test]
    fn raw_auth_values_are_injected_without_a_scheme() {
        let auth = ProviderAuth::new(
            "http://127.0.0.1:8295",
            vec!["/v1/".to_owned()],
            "x-local-key",
            logging::Secret::new("local-secret".to_owned()),
        );
        let request =
            PluginHttpRequest::new(PluginHttpMethod::Get, "http://127.0.0.1:8295/v1/info")
                .with_header("x-local-key", "guest")
                .expect("guest header")
                .with_bound_auth(true);
        let prepared = prepare_plugin_http(
            &request,
            &loopback_grants(),
            Some(&auth),
            media_limits(ResponseMode::Buffered),
        )
        .expect("raw bound auth");
        assert_eq!(
            prepared
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("x-local-key"))
                .map(|(_, value)| value.as_str()),
            Some("local-secret")
        );
    }

    #[test]
    fn x_goog_upload_headers_pass_through_both_directions() {
        let request = PluginHttpRequest::new(
            PluginHttpMethod::Post,
            "https://generativelanguage.googleapis.com/upload/v1beta/files",
        )
        .with_header("X-Goog-Upload-Protocol", "resumable")
        .expect("request header")
        .with_header("X-Goog-Upload-Command", "start")
        .expect("request header")
        .with_bound_auth(true);
        let prepared = prepare_plugin_http(
            &request,
            &grants(),
            Some(&provider_auth()),
            media_limits(ResponseMode::Buffered),
        )
        .expect("upload start");
        assert!(prepared.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("x-goog-upload-command") && value == "start"
        }));
        let response_headers = filter_response_headers(
            &[(
                "x-goog-upload-url".to_owned(),
                "https://generativelanguage.googleapis.com/upload/session".to_owned(),
            )],
            Some("secret-key"),
        );
        assert_eq!(response_headers[0].0, "x-goog-upload-url");
    }

    #[test]
    fn guest_credentials_and_hop_by_hop_headers_are_stripped() {
        for name in [
            "Authorization",
            "Cookie",
            "Cookie2",
            "Proxy-Authorization",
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

    #[test]
    fn media_requests_allow_large_bodies_while_other_calls_stay_small() {
        let media = media_limits(ResponseMode::Buffered);
        assert_eq!(media.request, 128 * 1024 * 1024);
        assert_eq!(media.response, 64 * 1024 * 1024);
        assert_eq!(media.staged_file, None);
        let staged = media_limits(ResponseMode::Staged);
        assert_eq!(staged.response, 128 * 1024 * 1024);
        assert_eq!(staged.staged_file, Some(100 * 1024 * 1024));
        let other = HttpLimits::for_call(CallPurpose::NodeAction, ResponseMode::Buffered)
            .expect("node limits");
        assert_eq!(other.request, MAX_PLUGIN_HTTP_BODY);
        assert_eq!(other.response, MAX_PLUGIN_HTTP_BODY);
        assert!(HttpLimits::for_call(CallPurpose::NodeAction, ResponseMode::Staged).is_err());
        for purpose in [
            CallPurpose::AssistantPromptLayout,
            CallPurpose::AssistantHook,
            CallPurpose::AssistantRuntime,
        ] {
            let assistant = HttpLimits::for_call(purpose, ResponseMode::Buffered)
                .expect("assistant limits");
            assert_eq!(assistant.request, MAX_PLUGIN_HTTP_BODY);
            assert_eq!(assistant.response, MAX_PLUGIN_HTTP_BODY);
            assert!(HttpLimits::for_call(purpose, ResponseMode::Staged).is_err());
        }

        let request = PluginHttpRequest::new(
            PluginHttpMethod::Post,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini",
        )
        .with_body(vec![0; MAX_PLUGIN_HTTP_BODY + 1]);
        assert!(
            prepare_plugin_http(&request, &grants(), None, media).is_ok(),
            "media body is within the media cap"
        );
        let error = prepare_plugin_http(&request, &grants(), None, other)
            .expect_err("node body exceeds the small cap");
        assert_eq!(error.code(), PluginErrorCode::ResourceLimit);
    }

    #[test]
    fn response_headers_drop_credentials_and_oversized_values() {
        let headers = vec![
            ("content-type".to_owned(), "image/png".to_owned()),
            ("set-cookie".to_owned(), "session=1".to_owned()),
            ("set-cookie2".to_owned(), "session=2".to_owned()),
            ("www-authenticate".to_owned(), "Basic".to_owned()),
            ("proxy-authenticate".to_owned(), "Basic".to_owned()),
            (
                "x-goog-upload-url".to_owned(),
                "https://upload.example/1".to_owned(),
            ),
            (
                "location".to_owned(),
                "https://cdn.example/asset".to_owned(),
            ),
            ("x-echo".to_owned(), "value secret-key value".to_owned()),
            ("x-large".to_owned(), "a".repeat(8 * 1024 + 1)),
        ];
        let filtered = filter_response_headers(&headers, Some("secret-key"));
        let names: Vec<&str> = filtered.iter().map(|(name, _)| name.as_str()).collect();
        assert!(names.contains(&"content-type"));
        assert!(names.contains(&"x-goog-upload-url"));
        assert!(names.contains(&"location"));
        assert!(!names.contains(&"set-cookie"));
        assert!(!names.contains(&"set-cookie2"));
        assert!(!names.contains(&"www-authenticate"));
        assert!(!names.contains(&"proxy-authenticate"));
        assert!(!names.contains(&"x-echo"));
        assert!(!names.contains(&"x-large"));

        let mut capped = Vec::new();
        for index in 0..100 {
            capped.push((format!("x-{index}"), "value".to_owned()));
        }
        assert_eq!(filter_response_headers(&capped, None).len(), 64);
    }

    #[test]
    fn plugin_http_policies_return_redirects_without_following_them() {
        let policy = request_policy(
            None,
            "generativelanguage.googleapis.com",
            media_limits(ResponseMode::Buffered),
        )
        .expect("policy");
        assert!(!policy.follows_redirects());
    }

    #[test]
    fn response_bodies_at_most_one_mib_are_redacted() {
        let body = b"prefix secret-key suffix secret-key".to_vec();
        assert_eq!(
            redact_response_body(body, Some("secret-key")),
            b"prefix [redacted] suffix [redacted]".to_vec()
        );
        let large = vec![b'a'; 1024 * 1024 + 1];
        assert_eq!(
            redact_response_body(large.clone(), Some("secret-key")),
            large
        );
    }

    #[test]
    fn response_bodies_larger_than_one_mib_are_still_redacted() {
        let mut large = vec![b'a'; 1024 * 1024 + 32];
        large.extend_from_slice(b"secret-key");
        large.extend_from_slice(b"-tail");
        let redacted = redact_response_body(large, Some("secret-key"));
        assert!(redacted.ends_with(b"[redacted]-tail"));
        assert!(
            !redacted
                .windows(b"secret-key".len())
                .any(|window| window == b"secret-key")
        );
    }
}
