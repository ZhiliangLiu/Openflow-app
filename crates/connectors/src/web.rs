use std::error::Error;
use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;
use std::time::Instant;

use bytes::Bytes;
use encoding_rs::Encoding;
use encoding_rs::UTF_8;
use http::Extensions;
use http::HeaderName;
use http::HeaderValue;
use http::Method;
use http::Uri;
use hyper_util::client::legacy::connect::Connection;
use hyper_util::client::legacy::connect::HttpInfo;
use hyper_util::client::proxy::matcher::Matcher;
use logging::Secret;
use mime::Mime;
use reqwest::StatusCode;
use reqwest::dns::Addrs;
use reqwest::dns::Name;
use reqwest::dns::Resolve;
use reqwest::dns::Resolving;
use reqwest::header::ACCEPT;
use reqwest::header::CONTENT_LENGTH;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::LOCATION;
use reqwest::redirect::Policy;
use scraper::ElementRef;
use scraper::Html;
use scraper::Node;
use scraper::Selector;
use serde::Deserialize;
use serde::Serialize;
use tower::Layer;
use tower::Service;
use types::CancellationToken;
use url::Host;
use url::Url;

use crate::contracts::ConnectorError;
use crate::contracts::ConnectorErrorCode;
use crate::contracts::RequestContext;

const OFFICIAL_DUCKDUCKGO: &str = "https://html.duckduckgo.com/html/";
const OFFICIAL_DEEPSEEK: &str = "https://api.deepseek.com/v1/tools/search";
const OFFICIAL_TAVILY: &str = "https://api.tavily.com/search";
const USER_AGENT_VALUE: &str = "Openflow/2.0";
const ACCEPT_FETCH: &str =
    "text/html, text/plain, application/json, application/xml;q=0.9, */*;q=0.5";
const SEARCH_BODY_LIMIT: usize = 2 * 1024 * 1024;
const ERROR_BODY_LIMIT: usize = 64 * 1024;
const FETCH_BYTE_LIMIT: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: u8 = 5;
const MAX_URL_UNITS: usize = 8192;
const MAX_QUERY_UNITS: usize = 500;
const MAX_KEY_UNITS: usize = 4096;
const MAX_DEEPSEEK_QUERY_CHARS: usize = 128;
const MAX_SEARCH_RESULTS: u8 = 20;
const MIN_TEXT_CHARS: usize = 1000;
const MAX_TEXT_CHARS: usize = 100_000;
const MAX_DOWNLOAD_BYTES: usize = 512 * 1024 * 1024;
const MAX_ACCEPT_UNITS: usize = 1024;
const DEFAULT_RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const MAX_RESPONSE_LIMIT: usize = 256 * 1024 * 1024;
const DEFAULT_REQUEST_LIMIT: usize = 1024 * 1024;
const MAX_REQUEST_LIMIT: usize = 128 * 1024 * 1024;
const PROXY_BLOCKED_SUFFIXES: [&str; 5] = [
    ".localhost",
    ".local",
    ".internal",
    ".localdomain",
    ".home.arpa",
];

const SKIPPED_ELEMENTS: &[&str] = &["script", "style", "head", "noscript", "svg", "template"];
const PARAGRAPH_ELEMENTS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "tfoot",
    "thead",
    "ul",
];
const LINE_ELEMENTS: &[&str] = &["br", "dd", "dt", "hr", "li", "tr"];

#[derive(Debug)]
pub struct SearchOptions {
    provider: SearchProvider,
    max_results: u8,
    timeout: Duration,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            provider: SearchProvider::DuckDuckGo,
            max_results: 8,
            timeout: Duration::from_secs(30),
        }
    }
}

impl SearchOptions {
    pub fn with_provider(mut self, provider: SearchProvider) -> Self {
        self.provider = provider;
        self
    }

    pub fn with_max_results(mut self, max_results: u8) -> Result<Self, ConnectorError> {
        if !(1..=MAX_SEARCH_RESULTS).contains(&max_results) {
            return Err(ConnectorError::invalid_request());
        }
        self.max_results = max_results;
        Ok(self)
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Result<Self, ConnectorError> {
        validate_timeout(timeout)?;
        self.timeout = timeout;
        Ok(self)
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum SearchProvider {
    DuckDuckGo,
    DeepSeek { api_key: Secret<String> },
    Tavily { api_key: Secret<String> },
}

impl SearchProvider {
    fn kind(&self) -> SearchKind {
        match self {
            Self::DuckDuckGo => SearchKind::DuckDuckGo,
            Self::DeepSeek { .. } => SearchKind::DeepSeek,
            Self::Tavily { .. } => SearchKind::Tavily,
        }
    }
}

#[derive(Clone, Copy)]
enum SearchKind {
    DuckDuckGo,
    DeepSeek,
    Tavily,
}

impl SearchKind {
    fn label(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::DeepSeek => "deepseek",
            Self::Tavily => "tavily",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WebNetwork {
    #[default]
    Direct,
    SystemProxy,
}

impl WebNetwork {
    fn label(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::SystemProxy => "system_proxy",
        }
    }
}

#[derive(Debug)]
pub struct FetchOptions {
    max_chars: usize,
    timeout: Duration,
    network: WebNetwork,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            max_chars: 40_000,
            timeout: Duration::from_secs(20),
            network: WebNetwork::Direct,
        }
    }
}

impl FetchOptions {
    pub fn with_max_chars(mut self, max_chars: usize) -> Result<Self, ConnectorError> {
        if !(MIN_TEXT_CHARS..=MAX_TEXT_CHARS).contains(&max_chars) {
            return Err(ConnectorError::invalid_request());
        }
        self.max_chars = max_chars;
        Ok(self)
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Result<Self, ConnectorError> {
        validate_timeout(timeout)?;
        self.timeout = timeout;
        Ok(self)
    }

    pub fn with_network(mut self, network: WebNetwork) -> Self {
        self.network = network;
        self
    }
}

#[derive(Clone, Debug)]
pub struct DownloadLimits {
    max_bytes: usize,
    https_only: bool,
    accept: Option<String>,
}

impl DownloadLimits {
    pub fn new(max_bytes: usize) -> Result<Self, ConnectorError> {
        if !(1..=MAX_DOWNLOAD_BYTES).contains(&max_bytes) {
            return Err(ConnectorError::invalid_request());
        }
        Ok(Self {
            max_bytes,
            https_only: false,
            accept: None,
        })
    }

    pub fn with_https_only(mut self, https_only: bool) -> Self {
        self.https_only = https_only;
        self
    }

    pub fn with_accept(mut self, accept: impl Into<String>) -> Result<Self, ConnectorError> {
        let accept = accept.into();
        if accept.is_empty()
            || accept.encode_utf16().count() > MAX_ACCEPT_UNITS
            || accept.chars().any(char::is_control)
            || HeaderValue::from_str(&accept).is_err()
        {
            return Err(ConnectorError::invalid_request());
        }
        self.accept = Some(accept);
        Ok(self)
    }
}

#[derive(Clone, Debug)]
pub struct DownloadedFile {
    bytes: Vec<u8>,
    url: String,
    content_type: Option<String>,
}

impl DownloadedFile {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
    }
}

#[derive(Clone)]
pub struct HttpRequest {
    method: Method,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Bytes>,
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let header_names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &"[redacted]")
            .field("headers", &header_names)
            .field("body_bytes", &self.body.as_ref().map(Bytes::len))
            .finish()
    }
}

impl HttpRequest {
    pub fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Result<Self, ConnectorError> {
        validate_request_header(name, value)?;
        self.headers.push((name.to_owned(), value.to_owned()));
        Ok(self)
    }

    pub fn with_body(mut self, body: Vec<u8>) -> Self {
        self.body = Some(Bytes::from(body));
        self
    }

    pub fn with_body_shared(mut self, body: Arc<[u8]>) -> Self {
        self.body = Some(Bytes::from_owner(body));
        self
    }

    pub fn method(&self) -> &Method {
        &self.method
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn body(&self) -> Option<&[u8]> {
        self.body.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllowedOrigin {
    scheme: String,
    host: String,
    port: u16,
}

impl AllowedOrigin {
    pub fn parse(raw: &str) -> Result<Self, ConnectorError> {
        let url = Url::parse(raw).map_err(|_| ConnectorError::invalid_request())?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ConnectorError::invalid_request());
        }
        let host = url.host_str().ok_or_else(ConnectorError::invalid_request)?;
        let normalized = normalize_policy_host(host)?;
        let port = url
            .port_or_known_default()
            .ok_or_else(ConnectorError::invalid_request)?;
        Ok(Self {
            scheme: url.scheme().to_owned(),
            host: normalized,
            port,
        })
    }

    fn matches(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let Some(port) = url.port_or_known_default() else {
            return false;
        };
        url.scheme() == self.scheme
            && host.trim_end_matches('.').eq_ignore_ascii_case(&self.host)
            && port == self.port
    }
}

#[derive(Clone, Debug)]
pub struct HttpPolicy {
    origins: Vec<AllowedOrigin>,
    max_response_bytes: usize,
    max_request_bytes: usize,
    follow_redirects: bool,
    loopback: Option<u16>,
}

impl HttpPolicy {
    pub fn new(hosts: Vec<String>) -> Result<Self, ConnectorError> {
        let mut origins = Vec::with_capacity(hosts.len());
        for host in hosts {
            let host = normalize_policy_host(&host)?;
            let origin = AllowedOrigin {
                scheme: "https".to_owned(),
                host,
                port: 443,
            };
            if !origins.contains(&origin) {
                origins.push(origin);
            }
        }
        Ok(Self {
            origins,
            max_response_bytes: DEFAULT_RESPONSE_LIMIT,
            max_request_bytes: DEFAULT_REQUEST_LIMIT,
            follow_redirects: true,
            loopback: None,
        })
    }

    pub fn new_origins(origins: Vec<AllowedOrigin>) -> Self {
        let mut unique = Vec::with_capacity(origins.len());
        for origin in origins {
            if !unique.contains(&origin) {
                unique.push(origin);
            }
        }
        Self {
            origins: unique,
            max_response_bytes: DEFAULT_RESPONSE_LIMIT,
            max_request_bytes: DEFAULT_REQUEST_LIMIT,
            follow_redirects: true,
            loopback: None,
        }
    }

    pub fn new_loopback(port: u16) -> Self {
        Self {
            origins: Vec::new(),
            max_response_bytes: DEFAULT_RESPONSE_LIMIT,
            max_request_bytes: DEFAULT_REQUEST_LIMIT,
            follow_redirects: true,
            loopback: Some(port),
        }
    }

    pub fn with_response_limit(mut self, bytes: usize) -> Result<Self, ConnectorError> {
        if !(1..=MAX_RESPONSE_LIMIT).contains(&bytes) {
            return Err(ConnectorError::invalid_request());
        }
        self.max_response_bytes = bytes;
        Ok(self)
    }

    pub fn with_request_limit(mut self, bytes: usize) -> Result<Self, ConnectorError> {
        if bytes > MAX_REQUEST_LIMIT {
            return Err(ConnectorError::invalid_request());
        }
        self.max_request_bytes = bytes;
        Ok(self)
    }

    pub fn with_follow_redirects(mut self, follow: bool) -> Self {
        self.follow_redirects = follow;
        self
    }

    pub fn follows_redirects(&self) -> bool {
        self.follow_redirects
    }

    fn allows(&self, url: &Url) -> Result<(), ConnectorError> {
        if url.host_str().is_none() {
            return Err(ConnectorError::permission_denied());
        }
        if self.loopback.is_some_and(|port| {
            url.scheme() == "http"
                && matches!(url.host(), Some(Host::Ipv4(address)) if address == std::net::Ipv4Addr::LOCALHOST)
                && url.port() == Some(port)
        }) {
            return Ok(());
        }
        if self.origins.iter().any(|allowed| allowed.matches(url)) {
            Ok(())
        } else {
            Err(ConnectorError::permission_denied())
        }
    }
}

#[derive(Clone, Debug)]
pub struct HttpResponse {
    status_code: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    #[doc(hidden)]
    pub fn new(status_code: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            status_code,
            headers,
            body,
        }
    }

    #[doc(hidden)]
    pub fn into_parts(self) -> (u16, Vec<(String, String)>, Vec<u8>) {
        (self.status_code, self.headers, self.body)
    }

    pub fn status_code(&self) -> u16 {
        self.status_code
    }

    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

#[derive(Clone, Debug)]
pub struct SearchResults {
    sources: Vec<SearchSource>,
    truncated: bool,
}

impl SearchResults {
    pub fn sources(&self) -> &[SearchSource] {
        &self.sources
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

#[derive(Clone, Debug)]
pub struct SearchSource {
    url: String,
    title: Option<String>,
    snippet: Option<String>,
    published_at: Option<String>,
}

impl SearchSource {
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn snippet(&self) -> Option<&str> {
        self.snippet.as_deref()
    }

    pub fn published_at(&self) -> Option<&str> {
        self.published_at.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct FetchedPage {
    url: String,
    status_code: u16,
    text: String,
    truncated: bool,
}

impl FetchedPage {
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn status_code(&self) -> u16 {
        self.status_code
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

pub struct WebClient {
    search: SearchOptions,
    fetch: FetchOptions,
    http: reqwest::Client,
    endpoints: Endpoints,
    network: Network,
}

#[derive(Clone)]
struct Endpoints {
    duckduckgo: Url,
    deepseek: Url,
    tavily: Url,
}

impl Endpoints {
    fn official() -> Result<Self, ConnectorError> {
        Ok(Self {
            duckduckgo: parse_constant(OFFICIAL_DUCKDUCKGO)?,
            deepseek: parse_constant(OFFICIAL_DEEPSEEK)?,
            tavily: parse_constant(OFFICIAL_TAVILY)?,
        })
    }
}

fn parse_constant(value: &str) -> Result<Url, ConnectorError> {
    Url::parse(value).map_err(|_| ConnectorError::connection_failed())
}

struct Network {
    resolver: Arc<dyn AddressResolver>,
    allow_loopback: bool,
    proxy_probe: Option<Url>,
    peer_override: Option<Vec<IpAddr>>,
    root_certificate: Option<reqwest::Certificate>,
}

impl Network {
    fn production() -> Self {
        Self {
            resolver: Arc::new(SystemResolver),
            allow_loopback: false,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        }
    }
}

trait AddressResolver: Send + Sync {
    fn resolve(
        &self,
        host: String,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, ConnectorError>> + Send>>;
}

struct SystemResolver;

impl AddressResolver for SystemResolver {
    fn resolve(
        &self,
        host: String,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, ConnectorError>> + Send>> {
        Box::pin(async move {
            match tokio::net::lookup_host((host.as_str(), port)).await {
                Ok(addresses) => Ok(addresses.collect()),
                Err(_) => Err(phase_error(
                    ConnectorErrorCode::ConnectionFailed,
                    "fetch",
                    "resolve",
                    None,
                )),
            }
        })
    }
}

impl WebClient {
    pub fn new(search: SearchOptions, fetch: FetchOptions) -> Result<Self, ConnectorError> {
        Self::build(search, fetch, Endpoints::official()?, Network::production())
    }

    pub fn with_loopback(
        search: SearchOptions,
        fetch: FetchOptions,
    ) -> Result<Self, ConnectorError> {
        Self::build(
            search,
            fetch,
            Endpoints::official()?,
            Network {
                allow_loopback: true,
                ..Network::production()
            },
        )
    }

    #[cfg(test)]
    fn with_test_network(
        fetch: FetchOptions,
        root_certificate_pem: &[u8],
        allowed_peers: Option<Vec<IpAddr>>,
        proxy_probe: Option<Url>,
    ) -> Result<Self, ConnectorError> {
        let root_certificate = reqwest::Certificate::from_pem(root_certificate_pem)
            .map_err(|_| ConnectorError::invalid_request())?;
        Self::build(
            SearchOptions::default(),
            fetch,
            Endpoints::official()?,
            Network {
                resolver: Arc::new(SystemResolver),
                allow_loopback: true,
                proxy_probe,
                peer_override: allowed_peers,
                root_certificate: Some(root_certificate),
            },
        )
    }

    fn build(
        search: SearchOptions,
        fetch: FetchOptions,
        endpoints: Endpoints,
        network: Network,
    ) -> Result<Self, ConnectorError> {
        if !(1..=MAX_SEARCH_RESULTS).contains(&search.max_results) {
            return Err(ConnectorError::invalid_request());
        }
        validate_timeout(search.timeout)?;
        if !(MIN_TEXT_CHARS..=MAX_TEXT_CHARS).contains(&fetch.max_chars) {
            return Err(ConnectorError::invalid_request());
        }
        validate_timeout(fetch.timeout)?;
        let provider = normalize_provider(search.provider)?;
        let search = SearchOptions {
            provider,
            max_results: search.max_results,
            timeout: search.timeout,
        };
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT_VALUE)
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| {
                phase_error(ConnectorErrorCode::ConnectionFailed, "web", "client", None)
            })?;
        Ok(Self {
            search,
            fetch,
            http,
            endpoints,
            network,
        })
    }

    pub async fn search(
        &self,
        query: &str,
        context: RequestContext,
    ) -> Result<SearchResults, ConnectorError> {
        let query = query.trim();
        let query_units = query.encode_utf16().count();
        if !(1..=MAX_QUERY_UNITS).contains(&query_units) {
            return Err(ConnectorError::invalid_request());
        }
        let kind = self.search.provider.kind();
        if matches!(kind, SearchKind::DeepSeek) && query.chars().count() > MAX_DEEPSEEK_QUERY_CHARS
        {
            return Err(ConnectorError::new(ConnectorErrorCode::SearchQueryTooLong));
        }
        let cancel = context.cancellation().clone();
        let deadline = effective_deadline(self.search.timeout, context.deadline());
        let started = Instant::now();
        let result = run_with_limits(self.search_inner(query, &cancel), deadline, &cancel).await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match &result {
            Ok(results) => logging::debug!(
                provider = kind.label(),
                phase = "complete",
                count = results.sources.len(),
                truncated = results.truncated,
                duration_ms,
                "connectors.web_search_finished"
            ),
            Err(error) if error.kind() == ConnectorErrorCode::Cancelled => logging::debug!(
                provider = kind.label(),
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_search_cancelled"
            ),
            Err(error) => logging::warn!(
                provider = kind.label(),
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_search_failed"
            ),
        }
        result
    }

    async fn search_inner(
        &self,
        query: &str,
        cancel: &CancellationToken,
    ) -> Result<SearchResults, ConnectorError> {
        let kind = self.search.provider.kind();
        let service = kind.label();
        let request = match &self.search.provider {
            SearchProvider::DuckDuckGo => {
                let mut encoded = url::form_urlencoded::Serializer::new(String::new());
                encoded.append_pair("q", query);
                let body = encoded.finish();
                self.http
                    .post(self.endpoints.duckduckgo.clone())
                    .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header(ACCEPT, "text/html")
                    .body(body)
            }
            SearchProvider::DeepSeek { api_key } => self
                .http
                .post(self.endpoints.deepseek.clone())
                .bearer_auth(api_key.expose())
                .header(ACCEPT, "application/json")
                .json(&DeepSeekRequest {
                    query,
                    count: self.search.max_results,
                    need_content: false,
                }),
            SearchProvider::Tavily { api_key } => self
                .http
                .post(self.endpoints.tavily.clone())
                .bearer_auth(api_key.expose())
                .header(ACCEPT, "application/json")
                .json(&TavilyRequest {
                    query,
                    max_results: self.search.max_results,
                    search_depth: "basic",
                    include_answer: false,
                    include_raw_content: false,
                }),
        };
        logging::debug!(
            provider = service,
            phase = "request",
            "connectors.web_search_request"
        );
        let mut response = request
            .send()
            .await
            .map_err(|error| request_error(error, service, "request"))?;
        let status = response.status();
        logging::debug!(
            provider = service,
            phase = "response",
            status = status.as_u16(),
            "connectors.web_search_response"
        );
        if !status.is_success() {
            let body = read_error_body(&mut response, cancel, service).await?;
            return Err(classify_search_status(service, status, &body));
        }
        let (body, _) = read_body(&mut response, SEARCH_BODY_LIMIT, cancel, service, false).await?;
        if cancel.is_cancelled() {
            return Err(ConnectorError::cancelled());
        }
        let max_results = self.search.max_results;
        let parsed = tokio::task::spawn_blocking(move || parse_search(kind, &body, max_results))
            .await
            .map_err(|_| {
                phase_error(
                    ConnectorErrorCode::ProtocolError,
                    service,
                    "parse",
                    Some(status.as_u16()),
                )
            })??;
        if cancel.is_cancelled() {
            return Err(ConnectorError::cancelled());
        }
        logging::debug!(
            provider = service,
            phase = "parse",
            status = status.as_u16(),
            count = parsed.sources.len(),
            "connectors.web_search_parsed"
        );
        Ok(parsed)
    }

    pub async fn fetch(
        &self,
        url: &str,
        context: RequestContext,
    ) -> Result<FetchedPage, ConnectorError> {
        let url = parse_fetch_url(url)?;
        let cancel = context.cancellation().clone();
        let deadline = effective_deadline(self.fetch.timeout, context.deadline());
        let started = Instant::now();
        let result = run_with_limits(self.fetch_inner(url, &cancel), deadline, &cancel).await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match &result {
            Ok(page) => logging::debug!(
                service = "fetch",
                phase = "complete",
                status = page.status_code,
                bytes = page.text.len(),
                chars = page.text.encode_utf16().count(),
                truncated = page.truncated,
                duration_ms,
                "connectors.web_fetch_finished"
            ),
            Err(error) if error.kind() == ConnectorErrorCode::Cancelled => logging::debug!(
                service = "fetch",
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_fetch_cancelled"
            ),
            Err(error) => logging::warn!(
                service = "fetch",
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_fetch_failed"
            ),
        }
        result
    }

    pub async fn download(
        &self,
        url: &str,
        limits: DownloadLimits,
        context: RequestContext,
    ) -> Result<DownloadedFile, ConnectorError> {
        let cancel = context.cancellation().clone();
        let started = Instant::now();
        let result = run_with_limits(
            self.download_inner(url, &limits, &cancel),
            context.deadline(),
            &cancel,
        )
        .await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match &result {
            Ok(file) => logging::debug!(
                service = "download",
                network = self.fetch.network.label(),
                phase = "complete",
                bytes = file.bytes.len(),
                duration_ms,
                "connectors.web_download_finished"
            ),
            Err(error) if error.kind() == ConnectorErrorCode::Cancelled => logging::debug!(
                service = "download",
                network = self.fetch.network.label(),
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_download_cancelled"
            ),
            Err(error) => logging::warn!(
                service = "download",
                network = self.fetch.network.label(),
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_download_failed"
            ),
        }
        result
    }

    async fn download_inner(
        &self,
        start: &str,
        limits: &DownloadLimits,
        cancel: &CancellationToken,
    ) -> Result<DownloadedFile, ConnectorError> {
        let mut url = parse_fetch_url(start)?;
        if limits.https_only && url.scheme() != "https" {
            return Err(ConnectorError::invalid_request());
        }
        let mut redirects = 0u8;
        loop {
            if cancel.is_cancelled() {
                return Err(ConnectorError::cancelled());
            }
            let client = self.hop_client(&url, "download").await?;
            let mut builder = client.get(url.clone());
            if let Some(accept) = &limits.accept {
                builder = builder.header(ACCEPT, accept);
            }
            let mut response = builder
                .send()
                .await
                .map_err(|error| request_error(error, "download", "request"))?;
            let status = response.status();
            logging::debug!(
                service = "download",
                network = self.fetch.network.label(),
                phase = "response",
                hop = redirects,
                status = status.as_u16(),
                "connectors.web_download_response"
            );
            if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                if redirects >= MAX_REDIRECTS {
                    return Err(phase_error(
                        ConnectorErrorCode::FetchRedirectLimit,
                        "download",
                        "redirect",
                        Some(status.as_u16()),
                    ));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| {
                        phase_error(
                            ConnectorErrorCode::FetchInvalidRedirect,
                            "download",
                            "redirect",
                            Some(status.as_u16()),
                        )
                    })?;
                let next = next_hop(&url, location)?;
                if limits.https_only && next.scheme() != "https" {
                    return Err(ConnectorError::invalid_request());
                }
                url = next;
                redirects += 1;
                continue;
            }
            if !status.is_success() {
                return Err(phase_error(
                    ConnectorErrorCode::RemoteError,
                    "download",
                    "status",
                    Some(status.as_u16()),
                ));
            }
            if response_length_exceeds(response.headers(), limits.max_bytes) {
                return Err(phase_error(
                    ConnectorErrorCode::TooLarge,
                    "download",
                    "length",
                    Some(status.as_u16()),
                ));
            }
            let content_type = response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let (bytes, _) =
                read_body(&mut response, limits.max_bytes, cancel, "download", false).await?;
            return Ok(DownloadedFile {
                bytes,
                url: url.to_string(),
                content_type,
            });
        }
    }

    pub async fn request(
        &self,
        request: HttpRequest,
        policy: HttpPolicy,
        context: RequestContext,
    ) -> Result<HttpResponse, ConnectorError> {
        let cancel = context.cancellation().clone();
        let started = Instant::now();
        let result = run_with_limits(
            self.request_inner(&request, &policy, &cancel),
            context.deadline(),
            &cancel,
        )
        .await;
        let duration_ms = started.elapsed().as_millis() as u64;
        match &result {
            Ok(response) => logging::debug!(
                service = "request",
                network = self.fetch.network.label(),
                phase = "complete",
                status = response.status_code,
                bytes = response.body.len(),
                duration_ms,
                "connectors.web_request_finished"
            ),
            Err(error) if error.kind() == ConnectorErrorCode::Cancelled => logging::debug!(
                service = "request",
                network = self.fetch.network.label(),
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_request_cancelled"
            ),
            Err(error) => logging::warn!(
                service = "request",
                network = self.fetch.network.label(),
                code = %error.code(),
                phase = "complete",
                duration_ms,
                "connectors.web_request_failed"
            ),
        }
        result
    }

    async fn request_inner(
        &self,
        request: &HttpRequest,
        policy: &HttpPolicy,
        cancel: &CancellationToken,
    ) -> Result<HttpResponse, ConnectorError> {
        if !plugin_method_allowed(&request.method) {
            return Err(ConnectorError::invalid_request());
        }
        let mut url = parse_fetch_url(&request.url)?;
        let mut method = request.method.clone();
        let mut body = request.body.clone();
        if body
            .as_ref()
            .is_some_and(|payload| payload.len() > policy.max_request_bytes)
        {
            return Err(phase_error(
                ConnectorErrorCode::TooLarge,
                "request",
                "body",
                None,
            ));
        }
        let mut redirects = 0u8;
        let mut headers = request.headers.clone();
        loop {
            if cancel.is_cancelled() {
                return Err(ConnectorError::cancelled());
            }
            policy.allows(&url)?;
            let client = self
                .hop_client(&url, "request")
                .await
                .map_err(|error| error.with_before_send(redirects == 0))?;
            let mut builder = client.request(method.clone(), url.clone());
            for (name, value) in &headers {
                let header_name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| ConnectorError::invalid_request())?;
                let mut header_value = reqwest::header::HeaderValue::from_str(value)
                    .map_err(|_| ConnectorError::invalid_request())?;
                if sensitive_request_header(name) {
                    header_value.set_sensitive(true);
                }
                builder = builder.header(header_name, header_value);
            }
            if let Some(payload) = &body {
                builder = builder.body(payload.clone());
            }
            let mut response = builder
                .send()
                .await
                .map_err(|error| {
                    let before_send = redirects == 0 && error.is_connect();
                    request_error(error, "request", "request").with_before_send(before_send)
                })?;
            let status = response.status();
            logging::debug!(
                service = "request",
                network = self.fetch.network.label(),
                phase = "response",
                hop = redirects,
                status = status.as_u16(),
                "connectors.web_request_response"
            );
            if policy.follow_redirects && matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                if redirects >= MAX_REDIRECTS {
                    return Err(phase_error(
                        ConnectorErrorCode::FetchRedirectLimit,
                        "request",
                        "redirect",
                        Some(status.as_u16()),
                    ));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| {
                        phase_error(
                            ConnectorErrorCode::FetchInvalidRedirect,
                            "request",
                            "redirect",
                            Some(status.as_u16()),
                        )
                    })?;
                let next = next_hop(&url, location)?;
                policy.allows(&next)?;
                strip_sensitive_headers(&mut headers, &url, &next);
                if (301..=303).contains(&status.as_u16())
                    && method != Method::GET
                    && method != Method::HEAD
                {
                    method = Method::GET;
                    body = None;
                    headers.retain(|(name, _)| {
                        !name.eq_ignore_ascii_case("content-type")
                            && !name.eq_ignore_ascii_case("content-length")
                            && !name.eq_ignore_ascii_case("content-encoding")
                            && !name.eq_ignore_ascii_case("content-language")
                            && !name.eq_ignore_ascii_case("content-location")
                    });
                }
                url = next;
                redirects += 1;
                continue;
            }
            if response_length_exceeds(response.headers(), policy.max_response_bytes) {
                return Err(phase_error(
                    ConnectorErrorCode::TooLarge,
                    "request",
                    "length",
                    Some(status.as_u16()),
                ));
            }
            let headers = response_headers(response.headers());
            let (bytes, _) = read_body(
                &mut response,
                policy.max_response_bytes,
                cancel,
                "request",
                false,
            )
            .await?;
            return Ok(HttpResponse {
                status_code: status.as_u16(),
                headers,
                body: bytes,
            });
        }
    }

    async fn fetch_inner(
        &self,
        start: Url,
        cancel: &CancellationToken,
    ) -> Result<FetchedPage, ConnectorError> {
        let mut url = start;
        let mut redirects = 0u8;
        loop {
            if cancel.is_cancelled() {
                return Err(ConnectorError::cancelled());
            }
            let client = self.hop_client(&url, "fetch").await?;
            logging::debug!(
                service = "fetch",
                network = self.fetch.network.label(),
                phase = "request",
                hop = redirects,
                "connectors.web_fetch_request"
            );
            let mut response = client
                .get(url.clone())
                .header(ACCEPT, ACCEPT_FETCH)
                .send()
                .await
                .map_err(|error| request_error(error, "fetch", "request"))?;
            let status = response.status();
            logging::debug!(
                service = "fetch",
                phase = "response",
                hop = redirects,
                status = status.as_u16(),
                "connectors.web_fetch_response"
            );
            if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                if redirects >= MAX_REDIRECTS {
                    return Err(phase_error(
                        ConnectorErrorCode::FetchRedirectLimit,
                        "fetch",
                        "redirect",
                        Some(status.as_u16()),
                    ));
                }
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| {
                        phase_error(
                            ConnectorErrorCode::FetchInvalidRedirect,
                            "fetch",
                            "redirect",
                            Some(status.as_u16()),
                        )
                    })?;
                url = next_hop(&url, location)?;
                redirects += 1;
                continue;
            }
            let kind = content_kind(response.headers())?;
            let (bytes, byte_truncated) =
                read_body(&mut response, FETCH_BYTE_LIMIT, cancel, "fetch", true).await?;
            let decoded = decode_text(&bytes, kind.encoding, byte_truncated);
            if cancel.is_cancelled() {
                return Err(ConnectorError::cancelled());
            }
            let extracted = if kind.html {
                tokio::task::spawn_blocking(move || html_text(&decoded))
                    .await
                    .map_err(|_| {
                        phase_error(
                            ConnectorErrorCode::ProtocolError,
                            "fetch",
                            "parse",
                            Some(status.as_u16()),
                        )
                    })?
            } else {
                decoded
            };
            if cancel.is_cancelled() {
                return Err(ConnectorError::cancelled());
            }
            let (text, text_truncated) = truncate_utf16(&extracted, self.fetch.max_chars);
            logging::debug!(
                service = "fetch",
                phase = "parse",
                status = status.as_u16(),
                bytes = bytes.len(),
                chars = text.encode_utf16().count(),
                truncated = byte_truncated || text_truncated,
                "connectors.web_fetch_parsed"
            );
            return Ok(FetchedPage {
                url: url.to_string(),
                status_code: status.as_u16(),
                text,
                truncated: byte_truncated || text_truncated,
            });
        }
    }

    async fn hop_client(
        &self,
        url: &Url,
        service: &'static str,
    ) -> Result<reqwest::Client, ConnectorError> {
        match self.fetch.network {
            WebNetwork::Direct => {
                let addresses = self.resolve_hop(url, service).await?;
                self.direct_client(&addresses, service)
            }
            WebNetwork::SystemProxy => {
                if self.system_proxy_applies(url) {
                    validate_proxy_target(url, service)?;
                    self.proxy_client(service)
                } else {
                    validate_proxy_target(url, service)?;
                    let addresses = self.resolve_hop(url, service).await?;
                    self.direct_client(&addresses, service)
                }
            }
        }
    }

    fn system_proxy_applies(&self, url: &Url) -> bool {
        if self.network.proxy_probe.is_some() {
            return true;
        }
        let Ok(uri) = url.as_str().parse::<Uri>() else {
            return true;
        };
        Matcher::from_system().intercept(&uri).is_some()
    }

    async fn resolve_hop(
        &self,
        url: &Url,
        service: &'static str,
    ) -> Result<Vec<SocketAddr>, ConnectorError> {
        let host = url
            .host()
            .ok_or_else(ConnectorError::invalid_request)?
            .to_owned();
        let port = url
            .port_or_known_default()
            .ok_or_else(ConnectorError::invalid_request)?;
        let addresses = match host {
            Host::Ipv4(address) => vec![SocketAddr::new(IpAddr::V4(address), port)],
            Host::Ipv6(address) => vec![SocketAddr::new(IpAddr::V6(address), port)],
            Host::Domain(domain) => self.network.resolver.resolve(domain, port).await?,
        };
        if addresses.is_empty() {
            return Err(phase_error(
                ConnectorErrorCode::ConnectionFailed,
                service,
                "resolve",
                None,
            ));
        }
        if addresses
            .iter()
            .any(|address| !public_address(address.ip(), self.network.allow_loopback))
        {
            return Err(phase_error(
                ConnectorErrorCode::PermissionDenied,
                service,
                "address",
                None,
            ));
        }
        Ok(addresses)
    }

    fn direct_client(
        &self,
        addresses: &[SocketAddr],
        service: &'static str,
    ) -> Result<reqwest::Client, ConnectorError> {
        let allowed = self
            .network
            .peer_override
            .clone()
            .unwrap_or_else(|| addresses.iter().map(|address| address.ip()).collect());
        if allowed.is_empty() {
            return Err(phase_error(
                ConnectorErrorCode::PermissionDenied,
                service,
                "address",
                None,
            ));
        }
        let builder = reqwest::Client::builder()
            .user_agent(USER_AGENT_VALUE)
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .dns_resolver(PinnedResolver::new(addresses.to_vec()))
            .connector_layer(PeerGuard::new(allowed, self.network.allow_loopback))
            .pool_max_idle_per_host(0)
            .no_proxy();
        self.trust_configured_root(builder).build().map_err(|_| {
            phase_error(
                ConnectorErrorCode::ConnectionFailed,
                service,
                "client",
                None,
            )
        })
    }

    fn proxy_client(&self, service: &'static str) -> Result<reqwest::Client, ConnectorError> {
        let mut builder = reqwest::Client::builder()
            .user_agent(USER_AGENT_VALUE)
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .pool_max_idle_per_host(0);
        if let Some(probe) = &self.network.proxy_probe {
            let proxy = reqwest::Proxy::all(probe.as_str()).map_err(|_| {
                phase_error(
                    ConnectorErrorCode::ConnectionFailed,
                    service,
                    "client",
                    None,
                )
            })?;
            builder = builder.proxy(proxy);
        }
        self.trust_configured_root(builder).build().map_err(|_| {
            phase_error(
                ConnectorErrorCode::ConnectionFailed,
                service,
                "client",
                None,
            )
        })
    }

    fn trust_configured_root(&self, builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
        match &self.network.root_certificate {
            Some(certificate) => builder.tls_certs_only([certificate.clone()]),
            None => builder,
        }
    }
}

#[derive(Serialize)]
struct DeepSeekRequest<'a> {
    query: &'a str,
    count: u8,
    need_content: bool,
}

#[derive(Serialize)]
struct TavilyRequest<'a> {
    query: &'a str,
    max_results: u8,
    search_depth: &'a str,
    include_answer: bool,
    include_raw_content: bool,
}

#[derive(Deserialize)]
struct JsonSearchResponse {
    results: Vec<JsonSearchItem>,
}

#[derive(Deserialize)]
struct JsonSearchItem {
    #[serde(default)]
    url: serde_json::Value,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    published_date: Option<String>,
}

fn parse_search(
    kind: SearchKind,
    body: &[u8],
    max_results: u8,
) -> Result<SearchResults, ConnectorError> {
    match kind {
        SearchKind::DuckDuckGo => parse_duckduckgo(body, max_results),
        SearchKind::DeepSeek | SearchKind::Tavily => {
            parse_json_search(kind.label(), body, max_results)
        }
    }
}

fn parse_json_search(
    service: &'static str,
    body: &[u8],
    max_results: u8,
) -> Result<SearchResults, ConnectorError> {
    let response: JsonSearchResponse = serde_json::from_slice(body)
        .map_err(|_| phase_error(ConnectorErrorCode::ProtocolError, service, "parse", None))?;
    let mut sources = Vec::new();
    for item in response.results {
        let Some(url) = item.url.as_str().and_then(normalize_result_url) else {
            continue;
        };
        sources.push(SearchSource {
            url,
            title: non_empty(item.title),
            snippet: non_empty(item.snippet).or_else(|| non_empty(item.content)),
            published_at: non_empty(item.published_date).or_else(|| non_empty(item.date)),
        });
    }
    let truncated = sources.len() > usize::from(max_results);
    sources.truncate(usize::from(max_results));
    Ok(SearchResults { sources, truncated })
}

fn parse_duckduckgo(body: &[u8], max_results: u8) -> Result<SearchResults, ConnectorError> {
    let html = String::from_utf8_lossy(body);
    if is_challenge(&html) {
        return Err(phase_error(
            ConnectorErrorCode::SearchChallengeRequired,
            "duckduckgo",
            "parse",
            None,
        ));
    }
    let document = Html::parse_document(&html);
    let link_selector = selector("a.result__a")?;
    let container_selector = selector("div#links, div.results, div.no-results")?;
    let snippet_selector = selector(".result__snippet")?;
    let nav_selector = selector("div.nav-link")?;
    let links: Vec<ElementRef<'_>> = document.select(&link_selector).collect();
    let recognized = !links.is_empty() || document.select(&container_selector).next().is_some();
    if !recognized {
        return Err(phase_error(
            ConnectorErrorCode::ProtocolError,
            "duckduckgo",
            "parse",
            None,
        ));
    }
    let has_more = document.select(&nav_selector).next().is_some();
    let mut sources = Vec::new();
    for link in links {
        if is_advertisement(&link) {
            continue;
        }
        let Some(url) = link.attr("href").and_then(duckduckgo_target) else {
            continue;
        };
        let title = non_empty(Some(collapse(&link.text().collect::<String>())));
        let snippet = link
            .ancestors()
            .filter_map(ElementRef::wrap)
            .find(|ancestor| ancestor.value().classes().any(|class| class == "result"))
            .and_then(|result| result.select(&snippet_selector).next())
            .map(|element| collapse(&element.text().collect::<String>()))
            .and_then(|text| non_empty(Some(text)));
        sources.push(SearchSource {
            url,
            title,
            snippet,
            published_at: None,
        });
    }
    let truncated = has_more || sources.len() > usize::from(max_results);
    sources.truncate(usize::from(max_results));
    Ok(SearchResults { sources, truncated })
}

fn is_challenge(html: &str) -> bool {
    html.contains("challenge-form") || html.contains("anomaly-modal")
}

fn is_advertisement(link: &ElementRef<'_>) -> bool {
    link.ancestors()
        .filter_map(ElementRef::wrap)
        .any(|ancestor| {
            ancestor
                .value()
                .classes()
                .any(|class| matches!(class, "result--ad" | "result--sponsored" | "badge--ad"))
        })
}

fn duckduckgo_target(href: &str) -> Option<String> {
    let base = Url::parse("https://html.duckduckgo.com/").ok()?;
    let url = base.join(href.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if is_duckduckgo(&url) {
        if !url.path().starts_with("/l/") {
            return None;
        }
        let target = url
            .query_pairs()
            .find_map(|(key, value)| (key == "uddg").then(|| value.into_owned()))?;
        return normalize_result_url(&target);
    }
    normalize_result_url(url.as_str())
}

fn is_duckduckgo(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| host == "duckduckgo.com" || host.ends_with(".duckduckgo.com"))
}

fn normalize_result_url(value: &str) -> Option<String> {
    let url = Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some(url.to_string())
}

fn selector(value: &str) -> Result<Selector, ConnectorError> {
    Selector::parse(value)
        .map_err(|_| phase_error(ConnectorErrorCode::ProtocolError, "web", "parse", None))
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn classify_search_status(
    service: &'static str,
    status: StatusCode,
    body: &[u8],
) -> ConnectorError {
    let quota = contains_quota(body);
    let code = match status.as_u16() {
        401 | 403 if service == "duckduckgo" => {
            if status.as_u16() == 403 && contains_rate_limit(body) {
                ConnectorErrorCode::SearchRateLimited
            } else {
                ConnectorErrorCode::SearchChallengeRequired
            }
        }
        401 | 403 => ConnectorErrorCode::SearchAuthenticationFailed,
        402 | 432 => ConnectorErrorCode::SearchQuotaExceeded,
        429 => {
            if quota {
                ConnectorErrorCode::SearchQuotaExceeded
            } else {
                ConnectorErrorCode::SearchRateLimited
            }
        }
        _ if quota => ConnectorErrorCode::SearchQuotaExceeded,
        _ => ConnectorErrorCode::SearchUnavailable,
    };
    phase_error(code, service, "response", Some(status.as_u16()))
}

fn contains_rate_limit(body: &[u8]) -> bool {
    let body = String::from_utf8_lossy(body).to_ascii_lowercase();
    body.contains("rate limit") || body.contains("too many requests") || body.contains("slow down")
}

fn contains_quota(body: &[u8]) -> bool {
    let body = String::from_utf8_lossy(body).to_ascii_lowercase();
    body.contains("insufficient_quota")
        || body.contains("quota_exceeded")
        || body.contains("insufficient_balance")
        || body.contains("exceeded your current quota")
}

async fn read_error_body(
    response: &mut reqwest::Response,
    cancel: &CancellationToken,
    service: &'static str,
) -> Result<Vec<u8>, ConnectorError> {
    match read_body(response, ERROR_BODY_LIMIT, cancel, service, true).await {
        Ok((body, _)) => Ok(body),
        Err(error) if error.kind() == ConnectorErrorCode::Cancelled => Err(error),
        Err(_) => Ok(Vec::new()),
    }
}

async fn read_body(
    response: &mut reqwest::Response,
    limit: usize,
    cancel: &CancellationToken,
    service: &'static str,
    truncate: bool,
) -> Result<(Vec<u8>, bool), ConnectorError> {
    let mut body = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(ConnectorError::cancelled()),
            chunk = response.chunk() => chunk,
        };
        let chunk = chunk.map_err(|error| request_error(error, service, "read"))?;
        let Some(chunk) = chunk else {
            return Ok((body, false));
        };
        let room = limit + 1 - body.len();
        if chunk.len() >= room {
            body.extend_from_slice(&chunk[..room]);
            if truncate {
                body.truncate(limit);
                return Ok((body, true));
            }
            return Err(phase_error(
                ConnectorErrorCode::TooLarge,
                service,
                "read",
                None,
            ));
        }
        body.extend_from_slice(&chunk);
    }
}

fn decode_text(bytes: &[u8], encoding: &'static Encoding, truncated: bool) -> String {
    let mut decoder = encoding.new_decoder_with_bom_removal();
    let mut text = String::with_capacity(bytes.len().saturating_mul(3).saturating_add(16));
    let last = !truncated;
    let mut input = bytes;
    loop {
        let (result, read, _) = decoder.decode_to_string(input, &mut text, last);
        input = &input[read..];
        match result {
            encoding_rs::CoderResult::InputEmpty => break,
            encoding_rs::CoderResult::OutputFull => {
                let additional = text.capacity().max(16);
                text.reserve(additional);
            }
        }
    }
    text
}

struct ContentKind {
    html: bool,
    encoding: &'static Encoding,
}

fn content_kind(headers: &reqwest::header::HeaderMap) -> Result<ContentKind, ConnectorError> {
    let value = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(value) = value else {
        return Ok(ContentKind {
            html: false,
            encoding: UTF_8,
        });
    };
    let mime: Mime = value.parse().map_err(|_| {
        phase_error(
            ConnectorErrorCode::FetchUnsupportedMediaType,
            "fetch",
            "media",
            None,
        )
    })?;
    let subtype = mime.subtype().as_str();
    let suffix = mime.suffix().map(|suffix| suffix.as_str());
    let allowed = mime.type_().as_str() == "text"
        || (mime.type_().as_str() == "application"
            && matches!(subtype, "json" | "xml" | "javascript"))
        || (mime.type_().as_str() == "application" && matches!(suffix, Some("json" | "xml")));
    if !allowed {
        return Err(phase_error(
            ConnectorErrorCode::FetchUnsupportedMediaType,
            "fetch",
            "media",
            None,
        ));
    }
    let html = (mime.type_().as_str() == "text" && subtype == "html")
        || (mime.type_().as_str() == "application" && subtype == "xhtml");
    let charset = mime
        .get_param(mime::CHARSET)
        .map(|value| value.as_str())
        .unwrap_or("utf-8");
    let encoding = Encoding::for_label(charset.as_bytes()).unwrap_or(UTF_8);
    Ok(ContentKind { html, encoding })
}

fn truncate_utf16(text: &str, max_chars: usize) -> (String, bool) {
    let mut units = 0usize;
    for (index, character) in text.char_indices() {
        let width = character.len_utf16();
        if units + width > max_chars {
            return (text[..index].to_owned(), true);
        }
        units += width;
    }
    (text.to_owned(), false)
}

fn html_text(html: &str) -> String {
    let mut document = Html::parse_document(html);
    if let Ok(skipped) = Selector::parse(&SKIPPED_ELEMENTS.join(", ")) {
        let ids: Vec<_> = document
            .select(&skipped)
            .map(|element| element.id())
            .collect();
        for id in ids {
            if let Some(mut node) = document.tree.get_mut(id) {
                node.detach();
            }
        }
    }
    let mut raw = String::new();
    for node in document.tree.root().descendants() {
        match node.value() {
            Node::Text(text) => raw.push_str(text),
            Node::Element(element) => {
                let name = element.name();
                if PARAGRAPH_ELEMENTS.contains(&name) {
                    raw.push_str("\n\n");
                } else if LINE_ELEMENTS.contains(&name) {
                    raw.push('\n');
                }
            }
            _ => {}
        }
    }
    normalize_html(&raw)
}

fn normalize_html(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let line = collapse(line);
        if line.is_empty() {
            if lines.last().is_some_and(|last| !last.is_empty()) {
                lines.push(String::new());
            }
        } else {
            lines.push(line);
        }
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn collapse(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut pending_space = false;
    for character in text.chars() {
        if character.is_whitespace() {
            pending_space = !output.is_empty();
        } else {
            if pending_space {
                output.push(' ');
                pending_space = false;
            }
            output.push(character);
        }
    }
    output
}

fn parse_fetch_url(value: &str) -> Result<Url, ConnectorError> {
    let value = value.trim();
    if value.is_empty() || value.encode_utf16().count() > MAX_URL_UNITS {
        return Err(ConnectorError::invalid_request());
    }
    let url = Url::parse(value).map_err(|_| ConnectorError::invalid_request())?;
    validate_target(url, ConnectorErrorCode::InvalidRequest)
}

fn validate_target(mut url: Url, invalid: ConnectorErrorCode) -> Result<Url, ConnectorError> {
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(ConnectorError::new(invalid));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ConnectorError::new(invalid));
    }
    url.set_fragment(None);
    Ok(url)
}

fn next_hop(current: &Url, location: &str) -> Result<Url, ConnectorError> {
    let location = location.trim();
    if location.is_empty() {
        return Err(ConnectorError::new(
            ConnectorErrorCode::FetchInvalidRedirect,
        ));
    }
    let joined = current
        .join(location)
        .map_err(|_| ConnectorError::new(ConnectorErrorCode::FetchInvalidRedirect))?;
    let next = validate_target(joined, ConnectorErrorCode::FetchInvalidRedirect)?;
    if current.scheme() == "https" && next.scheme() == "http" {
        return Err(ConnectorError::new(
            ConnectorErrorCode::FetchInvalidRedirect,
        ));
    }
    Ok(next)
}

fn validate_proxy_target(url: &Url, service: &'static str) -> Result<(), ConnectorError> {
    let allowed = match url.host() {
        Some(Host::Ipv4(address)) => public_address(IpAddr::V4(address), false),
        Some(Host::Ipv6(address)) => public_address(IpAddr::V6(address), false),
        Some(Host::Domain(domain)) => proxy_domain_allowed(domain),
        None => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(phase_error(
            ConnectorErrorCode::PermissionDenied,
            service,
            "address",
            None,
        ))
    }
}

fn proxy_domain_allowed(domain: &str) -> bool {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    if !domain.contains('.') {
        return false;
    }
    !PROXY_BLOCKED_SUFFIXES
        .iter()
        .any(|suffix| domain.ends_with(suffix))
}

fn plugin_method_allowed(method: &Method) -> bool {
    method == Method::GET
        || method == Method::POST
        || method == Method::PUT
        || method == Method::PATCH
        || method == Method::DELETE
        || method == Method::HEAD
}

fn strip_sensitive_headers(headers: &mut Vec<(String, String)>, previous: &Url, next: &Url) {
    if previous.origin() != next.origin() {
        headers.retain(|(name, _)| !sensitive_request_header(name));
    }
}

fn sensitive_request_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "cookie2"
            | "set-cookie"
            | "x-api-key"
            | "api-key"
            | "x-goog-api-key"
    ) || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
        || name.contains("credential")
        || name.contains("auth")
        || name.contains("apikey")
}

fn validate_request_header(name: &str, value: &str) -> Result<(), ConnectorError> {
    let name =
        HeaderName::from_bytes(name.as_bytes()).map_err(|_| ConnectorError::invalid_request())?;
    if matches!(
        name.as_str(),
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "upgrade"
            | "proxy-authorization"
            | "proxy-authenticate"
    ) {
        return Err(ConnectorError::invalid_request());
    }
    HeaderValue::from_str(value).map_err(|_| ConnectorError::invalid_request())?;
    Ok(())
}

fn normalize_policy_host(value: &str) -> Result<String, ConnectorError> {
    let value = value.trim().trim_end_matches('.');
    if value.is_empty() || value.contains('*') {
        return Err(ConnectorError::invalid_request());
    }
    match Host::parse(value) {
        Ok(Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            if valid_domain(&domain) {
                Ok(domain)
            } else {
                Err(ConnectorError::invalid_request())
            }
        }
        _ => Err(ConnectorError::invalid_request()),
    }
}

fn valid_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
        })
}

fn response_length_exceeds(headers: &reqwest::header::HeaderMap, limit: usize) -> bool {
    let Some(length) = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
    else {
        return false;
    };
    length > u64::try_from(limit).unwrap_or(u64::MAX)
}

fn response_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_owned(), value.to_owned()))
        })
        .collect()
}

pub(crate) fn public_address(address: IpAddr, allow_loopback: bool) -> bool {
    match address {
        IpAddr::V4(address) => public_ipv4(address) || (allow_loopback && address.is_loopback()),
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                return public_address(IpAddr::V4(mapped), allow_loopback);
            }
            public_ipv6(address) || (allow_loopback && address.is_loopback())
        }
    }
}

pub(crate) fn public_ipv4(address: std::net::Ipv4Addr) -> bool {
    let octets = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_broadcast()
        || address.is_documentation()
        || address.is_multicast()
        || octets[0] == 0
        || (octets[0] == 100 && (octets[1] & 0xc0) == 64)
        || (octets[0] == 198 && (octets[1] & 0xfe) == 18)
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
        || octets[0] >= 240)
}

pub(crate) fn public_ipv6(address: std::net::Ipv6Addr) -> bool {
    if address.is_loopback()
        || address.is_multicast()
        || address.is_unique_local()
        || address.is_unicast_link_local()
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
        let embedded = std::net::Ipv4Addr::new(
            (segments[1] >> 8) as u8,
            segments[1] as u8,
            (segments[2] >> 8) as u8,
            segments[2] as u8,
        );
        return public_ipv4(embedded);
    }
    !(segments[0] == 0x3fff && (segments[1] & 0xf000) == 0)
}

fn effective_deadline(timeout: Duration, context_deadline: Instant) -> Instant {
    let local = Instant::now() + timeout;
    if context_deadline < local {
        context_deadline
    } else {
        local
    }
}

fn validate_timeout(timeout: Duration) -> Result<(), ConnectorError> {
    if !(Duration::from_secs(1)..=Duration::from_secs(60)).contains(&timeout) {
        return Err(ConnectorError::invalid_request());
    }
    Ok(())
}

fn normalize_provider(provider: SearchProvider) -> Result<SearchProvider, ConnectorError> {
    match provider {
        SearchProvider::DuckDuckGo => Ok(SearchProvider::DuckDuckGo),
        SearchProvider::DeepSeek { api_key } => Ok(SearchProvider::DeepSeek {
            api_key: Secret::new(trim_secret(api_key.into_inner())?),
        }),
        SearchProvider::Tavily { api_key } => Ok(SearchProvider::Tavily {
            api_key: Secret::new(trim_secret(api_key.into_inner())?),
        }),
    }
}

fn trim_secret(value: String) -> Result<String, ConnectorError> {
    let trimmed = value.trim();
    if !(1..=MAX_KEY_UNITS).contains(&trimmed.encode_utf16().count())
        || HeaderValue::from_str(&format!("Bearer {trimmed}")).is_err()
    {
        return Err(ConnectorError::invalid_request());
    }
    Ok(trimmed.to_owned())
}

async fn run_with_limits<F, T>(
    future: F,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<T, ConnectorError>
where
    F: Future<Output = Result<T, ConnectorError>>,
{
    tokio::pin!(future);
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(ConnectorError::cancelled()),
        _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
            Err(ConnectorError::timeout())
        }
        result = &mut future => result,
    }
}

fn phase_error(
    code: ConnectorErrorCode,
    service: &'static str,
    phase: &'static str,
    status: Option<u16>,
) -> ConnectorError {
    ConnectorError::new(code).with_source(PhaseError {
        service,
        phase,
        status,
    })
}

#[derive(Debug)]
struct PhaseError {
    service: &'static str,
    phase: &'static str,
    status: Option<u16>,
}

impl fmt::Display for PhaseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(status) => write!(
                formatter,
                "{} {} failed with status {}",
                self.service, self.phase, status
            ),
            None => write!(formatter, "{} {} failed", self.service, self.phase),
        }
    }
}

impl Error for PhaseError {}

fn request_error(
    error: reqwest::Error,
    service: &'static str,
    phase: &'static str,
) -> ConnectorError {
    let code = if peer_denied(&error) {
        ConnectorErrorCode::PermissionDenied
    } else if error.is_timeout() {
        ConnectorErrorCode::Timeout
    } else if error.is_decode() {
        ConnectorErrorCode::ProtocolError
    } else {
        ConnectorErrorCode::ConnectionFailed
    };
    ConnectorError::new(code).with_source(PhaseError {
        service,
        phase,
        status: error.status().map(|status| status.as_u16()),
    })
}

fn peer_denied(error: &reqwest::Error) -> bool {
    let mut source: Option<&(dyn Error + 'static)> = error.source();
    while let Some(current) = source {
        if current.downcast_ref::<PeerDenied>().is_some() {
            return true;
        }
        source = current.source();
    }
    false
}

#[derive(Debug)]
struct PeerDenied;

impl fmt::Display for PeerDenied {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("peer address is not allowed")
    }
}

impl Error for PeerDenied {}

#[derive(Clone)]
struct PinnedResolver {
    addresses: Arc<Vec<SocketAddr>>,
}

impl PinnedResolver {
    fn new(addresses: Vec<SocketAddr>) -> Self {
        Self {
            addresses: Arc::new(addresses),
        }
    }
}

impl Resolve for PinnedResolver {
    fn resolve(&self, _name: Name) -> Resolving {
        let addresses = self.addresses.to_vec();
        Box::pin(async move {
            let addresses: Addrs = Box::new(addresses.into_iter());
            Ok(addresses)
        })
    }
}

fn normalize_peer_ip(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, IpAddr::V4),
    }
}

#[derive(Clone)]
struct PeerGuard {
    allowed: Arc<Vec<IpAddr>>,
    allow_loopback: bool,
}

impl PeerGuard {
    fn new(allowed: Vec<IpAddr>, allow_loopback: bool) -> Self {
        Self {
            allowed: Arc::new(allowed),
            allow_loopback,
        }
    }
}

impl<S> Layer<S> for PeerGuard {
    type Service = PeerGuardService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        PeerGuardService {
            inner,
            allowed: self.allowed.clone(),
            allow_loopback: self.allow_loopback,
        }
    }
}

#[derive(Clone)]
struct PeerGuardService<S> {
    inner: S,
    allowed: Arc<Vec<IpAddr>>,
    allow_loopback: bool,
}

type BoxError = Box<dyn Error + Send + Sync>;

impl<S, Request> Service<Request> for PeerGuardService<S>
where
    S: Service<Request> + Clone + Send + 'static,
    S::Response: Connection + Send + 'static,
    S::Error: Into<BoxError>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(context).map_err(Into::into)
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let future = self.inner.call(request);
        let allowed = self.allowed.clone();
        let allow_loopback = self.allow_loopback;
        Box::pin(async move {
            let response = future.await.map_err(Into::into)?;
            let mut extensions = Extensions::new();
            response.connected().get_extras(&mut extensions);
            let verified = extensions.get::<HttpInfo>().is_some_and(|info| {
                let peer_ip = normalize_peer_ip(info.remote_addr().ip());
                public_address(peer_ip, allow_loopback)
                    && allowed
                        .iter()
                        .any(|candidate| normalize_peer_ip(*candidate) == peer_ip)
            });
            if !verified {
                return Err(Box::new(PeerDenied) as BoxError);
            }
            Ok(response)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;

    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;
    use tokio::net::TcpStream;

    use super::*;

    const DUCKDUCKGO_FIXTURE: &str = include_str!("../tests/fixtures/web/duckduckgo.html");
    const DEEPSEEK_FIXTURE: &str = include_str!("../tests/fixtures/web/deepseek.json");
    const TAVILY_FIXTURE: &str = include_str!("../tests/fixtures/web/tavily.json");
    const ARTICLE_FIXTURE: &str = include_str!("../tests/fixtures/web/article.html");

    const GZIP_BOMB: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xed, 0xc1, 0x01, 0x0d, 0x00,
        0x00, 0x00, 0xc2, 0xa0, 0xac, 0xef, 0x5f, 0xc2, 0x1e, 0x0e, 0x28, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x80, 0x7f, 0x03, 0x5c, 0xb9, 0xf2, 0xa5, 0x64, 0x00, 0x20, 0x00,
    ];

    #[derive(Clone)]
    struct Reply {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        delay: Option<Duration>,
        partial: Option<(usize, Duration)>,
        closed: bool,
        no_length: bool,
    }

    impl Reply {
        fn status(status: u16) -> Self {
            Self {
                status,
                headers: Vec::new(),
                body: Vec::new(),
                delay: None,
                partial: None,
                closed: false,
                no_length: false,
            }
        }

        fn text(body: &str) -> Self {
            Self::status(200)
                .header("content-type", "text/plain; charset=utf-8")
                .body(body.as_bytes().to_vec())
        }

        fn html(body: &str) -> Self {
            Self::status(200)
                .header("content-type", "text/html; charset=utf-8")
                .body(body.as_bytes().to_vec())
        }

        fn json(body: &str) -> Self {
            Self::status(200)
                .header("content-type", "application/json")
                .body(body.as_bytes().to_vec())
        }

        fn header(mut self, name: &str, value: &str) -> Self {
            self.headers.push((name.to_owned(), value.to_owned()));
            self
        }

        fn body(mut self, body: Vec<u8>) -> Self {
            self.body = body;
            self
        }

        fn delay(mut self, delay: Duration) -> Self {
            self.delay = Some(delay);
            self
        }

        fn partial(mut self, split: usize, delay: Duration) -> Self {
            self.partial = Some((split, delay));
            self
        }

        fn closed() -> Self {
            Self {
                closed: true,
                ..Self::status(200)
            }
        }

        fn without_length(mut self) -> Self {
            self.no_length = true;
            self
        }
    }

    #[derive(Clone, Debug)]
    struct Recorded {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl Recorded {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        }

        fn json(&self) -> serde_json::Value {
            serde_json::from_slice(&self.body).expect("json body")
        }
    }

    struct TestServer {
        address: SocketAddr,
        records: Arc<Mutex<Vec<Recorded>>>,
    }

    impl TestServer {
        async fn start(replies: Vec<Reply>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
            let address = listener.local_addr().expect("address");
            let records = Arc::new(Mutex::new(Vec::new()));
            let captured = records.clone();
            tokio::spawn(async move {
                for reply in replies {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        return;
                    };
                    let Some(record) = read_request(&mut stream).await else {
                        continue;
                    };
                    captured.lock().unwrap().push(record);
                    respond(stream, reply).await;
                }
            });
            Self { address, records }
        }

        fn url(&self, path: &str) -> String {
            format!("http://{}{}", self.address, path)
        }

        fn requests(&self) -> Vec<Recorded> {
            self.records.lock().unwrap().clone()
        }
    }

    async fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                return None;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break position + 4;
            }
            if buffer.len() > 128 * 1024 {
                return None;
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]);
        let mut lines = head.lines();
        let mut request_line = lines.next()?.split_whitespace();
        let method = request_line.next()?.to_owned();
        let path = request_line.next()?.to_owned();
        let mut headers = Vec::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
            }
        }
        let length = headers
            .iter()
            .find(|(name, _)| name == "content-length")
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = buffer[header_end..].to_vec();
        while body.len() < length {
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read]);
        }
        body.truncate(length);
        Some(Recorded {
            method,
            path,
            headers,
            body,
        })
    }

    async fn respond(mut stream: TcpStream, reply: Reply) {
        if let Some(delay) = reply.delay {
            tokio::time::sleep(delay).await;
        }
        if reply.closed {
            return;
        }
        let mut head = format!("HTTP/1.1 {} {}\r\n", reply.status, reason(reply.status));
        let mut has_length = false;
        for (name, value) in &reply.headers {
            if name.eq_ignore_ascii_case("content-length") {
                has_length = true;
            }
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        if !has_length && !reply.no_length {
            head.push_str(&format!("content-length: {}\r\n", reply.body.len()));
        }
        head.push_str("connection: close\r\n\r\n");
        if stream.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        match reply.partial {
            Some((split, delay)) => {
                let split = split.min(reply.body.len());
                if stream.write_all(&reply.body[..split]).await.is_err() {
                    return;
                }
                tokio::time::sleep(delay).await;
                let _ = stream.write_all(&reply.body[split..]).await;
            }
            None => {
                let _ = stream.write_all(&reply.body).await;
            }
        }
    }

    fn reason(status: u16) -> &'static str {
        match status {
            200 => "OK",
            302 => "Found",
            401 => "Unauthorized",
            402 => "Payment Required",
            403 => "Forbidden",
            404 => "Not Found",
            429 => "Too Many Requests",
            500 => "Internal Server Error",
            _ => "Status",
        }
    }

    fn endpoints(server: &TestServer) -> Endpoints {
        Endpoints {
            duckduckgo: Url::parse(&server.url("/html/")).unwrap(),
            deepseek: Url::parse(&server.url("/v1/tools/search")).unwrap(),
            tavily: Url::parse(&server.url("/search")).unwrap(),
        }
    }

    fn search_client(provider: SearchProvider, max_results: u8, server: &TestServer) -> WebClient {
        let search = SearchOptions::default()
            .with_provider(provider)
            .with_max_results(max_results)
            .unwrap();
        WebClient::build(
            search,
            FetchOptions::default(),
            endpoints(server),
            Network::production(),
        )
        .unwrap()
    }

    fn fetch_client(max_chars: usize, network: Network) -> WebClient {
        fetch_client_with_network(max_chars, WebNetwork::Direct, network)
    }

    fn fetch_client_with_network(
        max_chars: usize,
        network_mode: WebNetwork,
        network: Network,
    ) -> WebClient {
        let fetch = FetchOptions::default()
            .with_max_chars(max_chars)
            .unwrap()
            .with_network(network_mode);
        WebClient::build(
            SearchOptions::default(),
            fetch,
            Endpoints::official().unwrap(),
            network,
        )
        .unwrap()
    }

    fn network() -> Network {
        Network {
            resolver: Arc::new(SystemResolver),
            allow_loopback: true,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        }
    }

    fn context() -> RequestContext {
        RequestContext::new(
            Instant::now() + Duration::from_secs(30),
            CancellationToken::new(),
        )
    }

    fn context_with_deadline(deadline: Instant) -> RequestContext {
        RequestContext::new(deadline, CancellationToken::new())
    }

    struct SequenceResolver {
        responses: Mutex<Vec<Vec<SocketAddr>>>,
        fallback: Vec<SocketAddr>,
        calls: AtomicUsize,
    }

    impl SequenceResolver {
        fn new(responses: Vec<Vec<SocketAddr>>, fallback: Vec<SocketAddr>) -> Self {
            Self {
                responses: Mutex::new(responses),
                fallback,
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl AddressResolver for SequenceResolver {
        fn resolve(
            &self,
            _host: String,
            _port: u16,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, ConnectorError>> + Send>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut responses = self.responses.lock().unwrap();
            let addresses = if responses.is_empty() {
                self.fallback.clone()
            } else {
                responses.remove(0)
            };
            Box::pin(async move { Ok(addresses) })
        }
    }

    #[tokio::test]
    async fn duckduckgo_posts_form_and_parses_wrapped_results() {
        let server = TestServer::start(vec![Reply::html(DUCKDUCKGO_FIXTURE)]).await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &server);
        let results = client.search("open flow", context()).await.unwrap();
        let sources = results.sources();
        assert_eq!(sources.len(), 3);
        assert!(!results.truncated());
        assert_eq!(sources[0].url(), "https://example.com/guide?ref=ddg");
        assert_eq!(sources[0].title(), Some("OpenFlow guide"));
        assert_eq!(
            sources[0].snippet(),
            Some("A practical guide to OpenFlow & connectors.")
        );
        assert_eq!(sources[1].url(), "https://docs.example.org/reference");
        assert_eq!(sources[1].title(), Some("Reference & API"));
        assert_eq!(
            sources[2].url(),
            "https://news.example.net/2026/01/story?id=7"
        );
        assert_eq!(sources[2].title(), Some("News story"));
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/html/");
        assert_eq!(
            requests[0].header("content-type"),
            Some("application/x-www-form-urlencoded")
        );
        let form = url::form_urlencoded::parse(&requests[0].body)
            .into_owned()
            .collect::<Vec<_>>();
        assert_eq!(form, vec![("q".to_owned(), "open flow".to_owned())]);
    }

    #[tokio::test]
    async fn duckduckgo_truncates_locally_and_reports_empty_pages() {
        let server = TestServer::start(vec![Reply::html(DUCKDUCKGO_FIXTURE)]).await;
        let client = search_client(SearchProvider::DuckDuckGo, 2, &server);
        let results = client.search("open flow", context()).await.unwrap();
        assert_eq!(results.sources().len(), 2);
        assert!(results.truncated());

        let empty = TestServer::start(vec![Reply::html(
            "<html><body><div id=\"links\" class=\"results\"></div></body></html>",
        )])
        .await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &empty);
        let results = client.search("nothing", context()).await.unwrap();
        assert!(results.sources().is_empty());
        assert!(!results.truncated());

        let more = TestServer::start(vec![Reply::html(
            "<html><body><div id=\"links\"><div class=\"result\"><a class=\"result__a\" href=\"https://example.com/one\">One</a><a class=\"result__snippet\">Snippet</a></div></div><div class=\"nav-link\"><form><input type=\"submit\" value=\"Next\"></form></div></body></html>",
        )])
        .await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &more);
        let results = client.search("more", context()).await.unwrap();
        assert_eq!(results.sources().len(), 1);
        assert!(results.truncated());
    }

    #[tokio::test]
    async fn duckduckgo_reports_challenge_rate_limit_and_protocol_errors() {
        let challenge = TestServer::start(vec![Reply::html(
            "<html><body><div id=\"challenge-form\">verify</div></body></html>",
        )])
        .await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &challenge);
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::SearchChallengeRequired);
        assert_eq!(challenge.requests().len(), 1);

        let rate = TestServer::start(vec![Reply::status(429)]).await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &rate);
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::SearchRateLimited);

        let forbidden = TestServer::start(vec![
            Reply::status(403).body(b"slow down: rate limit reached".to_vec()),
        ])
        .await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &forbidden);
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::SearchRateLimited);

        let broken =
            TestServer::start(vec![Reply::html("<html><body>plain page</body></html>")]).await;
        let client = search_client(SearchProvider::DuckDuckGo, 8, &broken);
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::ProtocolError);
    }

    #[tokio::test]
    async fn deepseek_posts_bearer_and_maps_results() {
        let server = TestServer::start(vec![Reply::json(DEEPSEEK_FIXTURE)]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new(" test-deepseek-key ".to_owned()),
            },
            3,
            &server,
        );
        let results = client.search("open flow", context()).await.unwrap();
        let sources = results.sources();
        assert_eq!(sources.len(), 3);
        assert!(!results.truncated());
        assert_eq!(sources[0].url(), "https://example.com/a");
        assert_eq!(sources[0].published_at(), Some("2026-01-02"));
        assert_eq!(sources[1].url(), "https://example.org/b");
        assert_eq!(sources[1].published_at(), None);
        assert_eq!(sources[2].url(), "https://example.net/c");
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/v1/tools/search");
        assert_eq!(
            requests[0].header("authorization"),
            Some("Bearer test-deepseek-key")
        );
        assert_eq!(
            requests[0].json(),
            serde_json::json!({
                "query": "open flow",
                "count": 3,
                "need_content": false,
            })
        );
    }

    #[tokio::test]
    async fn deepseek_rejects_long_queries_before_network() {
        let server = TestServer::start(vec![Reply::json(DEEPSEEK_FIXTURE)]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &server,
        );
        let query = "a".repeat(129);
        let error = client.search(&query, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::SearchQueryTooLong);
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn tavily_posts_basic_search_and_maps_dates() {
        let server = TestServer::start(vec![Reply::json(TAVILY_FIXTURE)]).await;
        let client = search_client(
            SearchProvider::Tavily {
                api_key: Secret::new("test-tavily-key".to_owned()),
            },
            4,
            &server,
        );
        let results = client.search("open flow", context()).await.unwrap();
        let sources = results.sources();
        assert_eq!(sources.len(), 3);
        assert!(!results.truncated());
        assert_eq!(sources[0].url(), "https://example.com/one");
        assert_eq!(sources[0].published_at(), Some("2026-03-04"));
        assert_eq!(sources[1].url(), "https://example.com/two");
        assert_eq!(sources[1].published_at(), None);
        assert_eq!(sources[2].url(), "https://example.com/three");
        assert_eq!(sources[2].published_at(), None);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/search");
        assert_eq!(
            requests[0].header("authorization"),
            Some("Bearer test-tavily-key")
        );
        assert_eq!(
            requests[0].json(),
            serde_json::json!({
                "query": "open flow",
                "max_results": 4,
                "search_depth": "basic",
                "include_answer": false,
                "include_raw_content": false,
            })
        );
    }

    #[tokio::test]
    async fn search_empty_json_results_is_success() {
        let server = TestServer::start(vec![Reply::json("{\"results\": []}")]).await;
        let client = search_client(
            SearchProvider::Tavily {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &server,
        );
        let results = client.search("open flow", context()).await.unwrap();
        assert!(results.sources().is_empty());
        assert!(!results.truncated());
    }

    #[tokio::test]
    async fn search_maps_authentication_quota_rate_and_unavailable_statuses() {
        for (status, body, expected) in [
            (401, "", ConnectorErrorCode::SearchAuthenticationFailed),
            (402, "", ConnectorErrorCode::SearchQuotaExceeded),
            (429, "", ConnectorErrorCode::SearchRateLimited),
            (
                429,
                "{\"error\":\"insufficient_quota\"}",
                ConnectorErrorCode::SearchQuotaExceeded,
            ),
            (500, "", ConnectorErrorCode::SearchUnavailable),
        ] {
            let server =
                TestServer::start(vec![Reply::status(status).body(body.as_bytes().to_vec())]).await;
            let client = search_client(
                SearchProvider::Tavily {
                    api_key: Secret::new("test-key".to_owned()),
                },
                8,
                &server,
            );
            let error = client.search("open flow", context()).await.unwrap_err();
            assert_eq!(error.kind(), expected);
        }
    }

    #[tokio::test]
    async fn search_rejects_malformed_json_and_oversized_bodies() {
        let malformed = TestServer::start(vec![Reply::json("{\"results\": [")]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &malformed,
        );
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::ProtocolError);

        let missing = TestServer::start(vec![Reply::json("{\"answers\": []}")]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &missing,
        );
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::ProtocolError);

        let oversized =
            TestServer::start(vec![Reply::json(&" ".repeat(SEARCH_BODY_LIMIT + 1))]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &oversized,
        );
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);

        let compressed = TestServer::start(vec![
            Reply::json("")
                .header("content-encoding", "gzip")
                .body(GZIP_BOMB.to_vec()),
        ])
        .await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &compressed,
        );
        let error = client.search("open flow", context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
    }

    #[tokio::test]
    async fn search_skips_items_with_missing_or_invalid_urls() {
        let body = r#"{"results": [
            {"url": "https://example.com/valid", "title": "Valid"},
            {"title": "Missing URL"},
            {"url": 42, "title": "Non-string URL"},
            {"url": "mailto:someone@example.com", "title": "Bad scheme"},
            {"url": "https://example.com/second", "title": "Second valid"}
        ]}"#;
        let server = TestServer::start(vec![Reply::json(body)]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &server,
        );
        let results = client.search("open flow", context()).await.unwrap();
        let sources = results.sources();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].url(), "https://example.com/valid");
        assert_eq!(sources[0].title(), Some("Valid"));
        assert_eq!(sources[1].url(), "https://example.com/second");
    }

    #[tokio::test]
    async fn search_cancellation_stops_waiting_without_retry() {
        let server = TestServer::start(vec![
            Reply::json(DEEPSEEK_FIXTURE).delay(Duration::from_secs(30)),
        ])
        .await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &server,
        );
        let cancel = CancellationToken::new();
        let context = RequestContext::new(Instant::now() + Duration::from_secs(30), cancel.clone());
        let task = tokio::spawn(async move { client.search("open flow", context).await });
        wait_for_requests(&server, 1).await;
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("search should stop")
            .expect("task");
        assert_eq!(result.unwrap_err().kind(), ConnectorErrorCode::Cancelled);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(server.requests().len(), 1);
    }

    #[tokio::test]
    async fn search_deadline_maps_to_timeout() {
        let server = TestServer::start(vec![
            Reply::json(DEEPSEEK_FIXTURE).delay(Duration::from_secs(30)),
        ])
        .await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new("test-key".to_owned()),
            },
            8,
            &server,
        );
        let context = context_with_deadline(Instant::now() + Duration::from_millis(100));
        let error = client.search("open flow", context).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::Timeout);
    }

    async fn wait_for_requests(server: &TestServer, count: usize) {
        for _ in 0..200 {
            if server.requests().len() >= count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("request was not received");
    }

    #[tokio::test]
    async fn fetch_extracts_article_text_statically() {
        let server = TestServer::start(vec![Reply::html(ARTICLE_FIXTURE)]).await;
        let client = fetch_client(40_000, network());
        let page = client
            .fetch(&server.url("/article"), context())
            .await
            .unwrap();
        assert_eq!(page.status_code(), 200);
        assert_eq!(page.url(), server.url("/article"));
        assert!(!page.truncated());
        assert_eq!(
            page.text(),
            "Openflow & Connectors\n\nFirst paragraph with bold text and <tags>.\n\nSecond line\nafter break\n\nOne\n\nTwo\n\nLast paragraph \"quoted\" — done. 😀"
        );
    }

    #[tokio::test]
    async fn fetch_reads_non_2xx_text_and_missing_mime() {
        let server =
            TestServer::start(vec![Reply::status(404).body(b"missing page".to_vec())]).await;
        let client = fetch_client(40_000, network());
        let page = client.fetch(&server.url("/gone"), context()).await.unwrap();
        assert_eq!(page.status_code(), 404);
        assert_eq!(page.text(), "missing page");
        assert!(!page.truncated());
    }

    #[tokio::test]
    async fn fetch_rejects_unsupported_media_types() {
        let server = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "application/pdf")
                .body(b"%PDF-1.7".to_vec()),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let error = client
            .fetch(&server.url("/file"), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::FetchUnsupportedMediaType);
    }

    #[tokio::test]
    async fn fetch_decodes_declared_and_unknown_charsets() {
        let latin = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "text/plain; charset=windows-1252")
                .body(vec![b'c', b'a', b'f', 0xe9]),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let page = client.fetch(&latin.url("/"), context()).await.unwrap();
        assert_eq!(page.text(), "café");

        let mut utf16 = Vec::new();
        for unit in "hello 世界".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        let utf16_server = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "text/plain; charset=utf-16le")
                .body(utf16),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let page = client
            .fetch(&utf16_server.url("/"), context())
            .await
            .unwrap();
        assert_eq!(page.text(), "hello 世界");

        let unknown = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "text/plain; charset=made-up")
                .body(b"plain".to_vec()),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let page = client.fetch(&unknown.url("/"), context()).await.unwrap();
        assert_eq!(page.text(), "plain");
    }

    #[test]
    fn decoding_replaces_invalid_sequences_only_inside_the_budget() {
        let replaced = decode_text(b"ok\xffbad", UTF_8, false);
        assert_eq!(replaced, "ok\u{fffd}bad");

        let mut bytes = vec![b'a'; FETCH_BYTE_LIMIT - 1];
        bytes.extend_from_slice("é".as_bytes());
        bytes.truncate(FETCH_BYTE_LIMIT);
        let dropped = decode_text(&bytes, UTF_8, true);
        assert_eq!(dropped.len(), FETCH_BYTE_LIMIT - 1);
        assert!(!dropped.contains('\u{fffd}'));
        assert!(dropped.ends_with('a'));
    }

    #[tokio::test]
    async fn fetch_drops_partial_multibyte_at_byte_budget() {
        let mut body = vec![b'a'; FETCH_BYTE_LIMIT - 1];
        body.extend_from_slice("é".as_bytes());
        let server = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "text/plain; charset=utf-8")
                .body(body),
        ])
        .await;
        let client = fetch_client(100_000, network());
        let page = client.fetch(&server.url("/"), context()).await.unwrap();
        assert!(page.truncated());
        assert_eq!(page.text().len(), 100_000);
        assert!(!page.text().contains('\u{fffd}'));
    }

    #[tokio::test]
    async fn fetch_truncates_utf16_without_splitting_surrogates() {
        let mut body = "a".repeat(999);
        body.push('😀');
        body.push_str("tail");
        let server = TestServer::start(vec![Reply::text(&body)]).await;
        let client = fetch_client(1000, network());
        let page = client.fetch(&server.url("/"), context()).await.unwrap();
        assert!(page.truncated());
        assert_eq!(page.text(), "a".repeat(999));
        assert_eq!(page.text().encode_utf16().count(), 999);

        let exact = TestServer::start(vec![Reply::text(&"b".repeat(1000))]).await;
        let client = fetch_client(1000, network());
        let page = client.fetch(&exact.url("/"), context()).await.unwrap();
        assert!(!page.truncated());
        assert_eq!(page.text(), "b".repeat(1000));
    }

    #[tokio::test]
    async fn fetch_follows_relative_redirects_with_original_host() {
        let server = TestServer::start(vec![
            Reply::status(302).header("location", "next"),
            Reply::text("final"),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let page = client
            .fetch(&server.url("/start"), context())
            .await
            .unwrap();
        assert_eq!(page.url(), server.url("/next"));
        assert_eq!(page.status_code(), 200);
        assert_eq!(page.text(), "final");
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].path, "/start");
        assert_eq!(requests[1].path, "/next");
        let host = server.address.to_string();
        assert_eq!(requests[0].header("host"), Some(host.as_str()));
        assert_eq!(requests[1].header("host"), Some(host.as_str()));
    }

    #[tokio::test]
    async fn fetch_rejects_redirect_limit_and_invalid_locations() {
        let replies = (0..6)
            .map(|index| Reply::status(302).header("location", &format!("/r{}", index + 1)))
            .collect();
        let server = TestServer::start(replies).await;
        let client = fetch_client(40_000, network());
        let error = client
            .fetch(&server.url("/r0"), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::FetchRedirectLimit);
        assert_eq!(server.requests().len(), 6);

        let missing = TestServer::start(vec![Reply::status(302)]).await;
        let client = fetch_client(40_000, network());
        let error = client
            .fetch(&missing.url("/"), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::FetchInvalidRedirect);

        let bad_scheme = TestServer::start(vec![
            Reply::status(302).header("location", "ftp://example.com/file"),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let error = client
            .fetch(&bad_scheme.url("/"), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::FetchInvalidRedirect);
    }

    #[tokio::test]
    async fn fetch_rejects_non_public_redirect_targets() {
        let server = TestServer::start(vec![
            Reply::status(302).header("location", "http://10.1.2.3/secret"),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let error = client.fetch(&server.url("/"), context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn https_downgrade_is_an_invalid_redirect() {
        let current = Url::parse("https://example.com/a").unwrap();
        let error = next_hop(&current, "http://example.com/b").unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::FetchInvalidRedirect);
        assert!(next_hop(&current, "https://example.com/b").is_ok());
        let insecure = Url::parse("http://example.com/a").unwrap();
        assert!(next_hop(&insecure, "http://example.com/b").is_ok());
    }

    #[tokio::test]
    async fn fetch_pins_verified_dns_answers() {
        let server = TestServer::start(vec![Reply::text("pinned")]).await;
        let port = server.address.port();
        let verified = SocketAddr::from(([127, 0, 0, 1], port));
        let changed = SocketAddr::from(([127, 0, 0, 2], port));
        let resolver = Arc::new(SequenceResolver::new(vec![vec![verified]], vec![changed]));
        let network = Network {
            resolver: resolver.clone(),
            allow_loopback: true,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let url = format!("http://pinned.example:{port}/");
        let page = client.fetch(&url, context()).await.unwrap();
        assert_eq!(page.text(), "pinned");
        assert_eq!(resolver.calls(), 1);
        let requests = server.requests();
        let host = format!("pinned.example:{port}");
        assert_eq!(requests[0].header("host"), Some(host.as_str()));
    }

    #[tokio::test]
    async fn fetch_rejects_unverified_peer() {
        let server = TestServer::start(vec![Reply::text("wrong peer")]).await;
        let network = Network {
            resolver: Arc::new(SystemResolver),
            allow_loopback: true,
            proxy_probe: None,
            peer_override: Some(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2))]),
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let error = client.fetch(&server.url("/"), context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
    }

    #[tokio::test]
    async fn fetch_ignores_configured_proxies() {
        let proxy = TestServer::start(vec![Reply::text("proxied")]).await;
        let server = TestServer::start(vec![Reply::text("direct")]).await;
        let network = Network {
            resolver: Arc::new(SystemResolver),
            allow_loopback: true,
            proxy_probe: Some(Url::parse(&proxy.url("/")).unwrap()),
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let page = client.fetch(&server.url("/"), context()).await.unwrap();
        assert_eq!(page.text(), "direct");
        assert!(proxy.requests().is_empty());
    }

    #[tokio::test]
    async fn fetch_bounds_compressed_bodies() {
        let server = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "text/plain; charset=utf-8")
                .header("content-encoding", "gzip")
                .body(GZIP_BOMB.to_vec()),
        ])
        .await;
        let client = fetch_client(100_000, network());
        let page = client.fetch(&server.url("/"), context()).await.unwrap();
        assert!(page.truncated());
        assert_eq!(page.text().len(), 100_000);
        assert!(page.text().chars().all(|character| character == 'a'));
    }

    #[tokio::test]
    async fn fetch_cancels_while_reading_the_body() {
        let server = TestServer::start(vec![
            Reply::text("0123456789").partial(4, Duration::from_secs(30)),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let cancel = CancellationToken::new();
        let context = RequestContext::new(Instant::now() + Duration::from_secs(30), cancel.clone());
        let url = server.url("/");
        let task = tokio::spawn(async move { client.fetch(&url, context).await });
        wait_for_requests(&server, 1).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("fetch should stop")
            .expect("task");
        assert_eq!(result.unwrap_err().kind(), ConnectorErrorCode::Cancelled);
    }

    #[tokio::test]
    async fn fetch_deadline_maps_to_timeout() {
        let server =
            TestServer::start(vec![Reply::text("late").delay(Duration::from_secs(30))]).await;
        let client = fetch_client(40_000, network());
        let context = context_with_deadline(Instant::now() + Duration::from_millis(100));
        let error = client.fetch(&server.url("/"), context).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::Timeout);
    }

    #[tokio::test]
    async fn fetch_does_not_retry_transport_failures() {
        let server = TestServer::start(vec![Reply::closed()]).await;
        let client = fetch_client(40_000, network());
        let error = client.fetch(&server.url("/"), context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::ConnectionFailed);
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn public_address_filter_normalizes_mapped_addresses() {
        assert!(public_address("8.8.8.8".parse().unwrap(), false));
        assert!(public_address(
            "2606:4700:4700::1111".parse().unwrap(),
            false
        ));
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "198.18.0.1",
            "192.0.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "2002:7f00:1::",
            "2001:db8::1",
            "2001:20::1",
            "64:ff9b::a00:1",
        ] {
            assert!(
                !public_address(blocked.parse().unwrap(), false),
                "{blocked}"
            );
        }
        assert!(public_address("127.0.0.1".parse().unwrap(), true));
        assert!(!public_address("10.0.0.1".parse().unwrap(), true));
    }

    #[tokio::test]
    async fn errors_and_logs_exclude_private_inputs() {
        let secret = "super-secret-key";
        let query = "private query terms";
        let server = TestServer::start(vec![Reply::status(500)]).await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new(secret.to_owned()),
            },
            8,
            &server,
        );
        let error = client.search(query, context()).await.unwrap_err();
        let rendered = format!("{error:?} {error}");
        assert!(!rendered.contains(secret));
        assert!(!rendered.contains(query));
        assert!(!rendered.contains("open flow"));

        let url = format!("{}?token=private-token", server.url("/private-page"));
        let client = fetch_client(40_000, network());
        let error = client.fetch(&url, context()).await.unwrap_err();
        let rendered = format!("{error:?} {error}");
        assert!(!rendered.contains("private-token"));
        assert!(!rendered.contains("private-page"));
        assert!(!rendered.contains(&server.address.to_string()));
    }

    #[tokio::test]
    async fn fetch_treats_xhtml_as_html() {
        let server = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "application/xhtml+xml; charset=utf-8")
                .body(
                    b"<html><head><title>ignored</title></head><body><p>Hello <b>XHTML</b></p><script>bad()</script></body></html>"
                        .to_vec(),
                ),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let page = client.fetch(&server.url("/"), context()).await.unwrap();
        assert_eq!(page.text(), "Hello XHTML");
    }

    #[tokio::test]
    async fn fetch_follows_each_supported_redirect_status() {
        for status in [301, 302, 303, 307, 308] {
            let server = TestServer::start(vec![
                Reply::status(status).header("location", "/next"),
                Reply::text("final"),
            ])
            .await;
            let client = fetch_client(40_000, network());
            let page = client
                .fetch(&server.url("/start"), context())
                .await
                .unwrap();
            assert_eq!(page.text(), "final", "{status}");
            assert_eq!(page.url(), server.url("/next"), "{status}");
            let requests = server.requests();
            assert_eq!(requests[0].method, "GET");
            assert!(requests[0].header("cookie").is_none());
            assert!(requests[0].header("authorization").is_none());
        }
    }

    #[tokio::test]
    async fn fetch_removes_fragments_and_keeps_queries() {
        let server = TestServer::start(vec![Reply::text("page")]).await;
        let client = fetch_client(40_000, network());
        let url = format!("{}?a=1#section", server.url("/page"));
        let page = client.fetch(&url, context()).await.unwrap();
        assert_eq!(page.url(), server.url("/page?a=1"));
        assert_eq!(server.requests()[0].path, "/page?a=1");
    }

    #[tokio::test]
    async fn system_proxy_mode_applies_to_downloads_and_plugin_requests() {
        let proxy = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "application/octet-stream")
                .body(b"file".to_vec()),
            Reply::status(200).body(b"plugin".to_vec()),
        ])
        .await;
        let resolver = Arc::new(SequenceResolver::new(
            Vec::new(),
            vec![SocketAddr::from(([10, 0, 0, 1], 1))],
        ));
        let network = Network {
            resolver: resolver.clone(),
            allow_loopback: true,
            proxy_probe: Some(Url::parse(&proxy.url("/")).unwrap()),
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client_with_network(40_000, WebNetwork::SystemProxy, network);
        let file = client
            .download(
                "http://public.example:8080/file",
                DownloadLimits::new(1024).unwrap(),
                context(),
            )
            .await
            .unwrap();
        assert_eq!(file.bytes(), b"file");
        let response = client
            .request(
                HttpRequest::new(Method::GET, "http://public.example:8080/plugin"),
                HttpPolicy::new_origins(vec![
                    AllowedOrigin::parse("http://public.example:8080").unwrap(),
                ]),
                context(),
            )
            .await
            .unwrap();
        assert_eq!(response.body(), b"plugin");
        assert_eq!(resolver.calls(), 0);
        assert_eq!(proxy.requests().len(), 2);
    }

    #[tokio::test]
    async fn system_proxy_mode_uses_configured_proxy_without_resolving() {
        let proxy = TestServer::start(vec![Reply::text("proxied")]).await;
        let resolver = Arc::new(SequenceResolver::new(
            Vec::new(),
            vec![SocketAddr::from(([10, 0, 0, 1], 1))],
        ));
        let network = Network {
            resolver: resolver.clone(),
            allow_loopback: true,
            proxy_probe: Some(Url::parse(&proxy.url("/")).unwrap()),
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client_with_network(40_000, WebNetwork::SystemProxy, network);
        let page = client
            .fetch("http://public.example:8080/page", context())
            .await
            .unwrap();
        assert_eq!(page.text(), "proxied");
        assert_eq!(resolver.calls(), 0);
        let requests = proxy.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "http://public.example:8080/page");
    }

    #[tokio::test]
    async fn direct_download_ignores_configured_proxy() {
        let proxy = TestServer::start(vec![Reply::text("proxied")]).await;
        let server = TestServer::start(vec![
            Reply::status(200)
                .header("content-type", "application/octet-stream")
                .body(b"file".to_vec()),
        ])
        .await;
        let network = Network {
            resolver: Arc::new(SystemResolver),
            allow_loopback: true,
            proxy_probe: Some(Url::parse(&proxy.url("/")).unwrap()),
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let file = client
            .download(
                &server.url("/file"),
                DownloadLimits::new(1024).unwrap(),
                context(),
            )
            .await
            .unwrap();
        assert_eq!(file.bytes(), b"file");
        assert_eq!(file.content_type(), Some("application/octet-stream"));
        assert!(proxy.requests().is_empty());
    }

    #[tokio::test]
    async fn download_enforces_content_length_and_streaming_limits() {
        let header = TestServer::start(vec![
            Reply::status(200)
                .header("content-length", "100")
                .body(b"0123456789".to_vec()),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let error = client
            .download(
                &header.url("/"),
                DownloadLimits::new(10).unwrap(),
                context(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
        assert_eq!(header.requests().len(), 1);

        let streamed = TestServer::start(vec![
            Reply::status(200)
                .body(b"0123456789A".to_vec())
                .without_length(),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let error = client
            .download(
                &streamed.url("/"),
                DownloadLimits::new(10).unwrap(),
                context(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
        assert_eq!(streamed.requests().len(), 1);
    }

    #[tokio::test]
    async fn download_follows_redirects_and_rejects_non_public_targets() {
        let public = TestServer::start(vec![
            Reply::status(302).header("location", "/next"),
            Reply::status(200).body(b"final".to_vec()),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let file = client
            .download(
                &public.url("/start"),
                DownloadLimits::new(1024).unwrap(),
                context(),
            )
            .await
            .unwrap();
        assert_eq!(file.bytes(), b"final");
        assert_eq!(file.url(), public.url("/next"));

        let private = TestServer::start(vec![
            Reply::status(302).header("location", "http://10.1.2.3/secret"),
        ])
        .await;
        let client = fetch_client(40_000, network());
        let error = client
            .download(
                &private.url("/"),
                DownloadLimits::new(1024).unwrap(),
                context(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
        assert_eq!(private.requests().len(), 1);

        let replies = (0..=MAX_REDIRECTS)
            .map(|index| Reply::status(302).header("location", &format!("/r{index}")))
            .collect();
        let looped = TestServer::start(replies).await;
        let client = fetch_client(40_000, network());
        let error = client
            .download(
                &looped.url("/start"),
                DownloadLimits::new(1024).unwrap(),
                context(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::FetchRedirectLimit);
        assert_eq!(looped.requests().len(), usize::from(MAX_REDIRECTS) + 1);
    }

    #[tokio::test]
    async fn request_enforces_host_list_and_redirect_exit() {
        let server = TestServer::start(vec![
            Reply::status(302).header("location", "http://other.example:9/steal"),
            Reply::status(200)
                .header("content-type", "text/plain")
                .body(b"done".to_vec()),
        ])
        .await;
        let port = server.address.port();
        let resolver = Arc::new(SequenceResolver::new(
            Vec::new(),
            vec![SocketAddr::from(([127, 0, 0, 1], port))],
        ));
        let network = Network {
            resolver,
            allow_loopback: true,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let policy = HttpPolicy::new_origins(vec![
            AllowedOrigin::parse(&format!("http://target.example:{port}")).unwrap(),
        ]);
        let request = HttpRequest::new(Method::GET, format!("http://target.example:{port}/start"))
            .with_header("x-plugin", "one")
            .unwrap();
        let error = client
            .request(request.clone(), policy.clone(), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
        assert_eq!(server.requests().len(), 1);

        let server = TestServer::start(vec![
            Reply::status(302).header("location", "/second"),
            Reply::status(200).body(b"done".to_vec()),
        ])
        .await;
        let port = server.address.port();
        let allowed = HttpPolicy::new_origins(vec![
            AllowedOrigin::parse(&format!("http://target.example:{port}")).unwrap(),
            AllowedOrigin::parse(&format!("http://other.example:{port}")).unwrap(),
        ]);
        let resolver = Arc::new(SequenceResolver::new(
            Vec::new(),
            vec![SocketAddr::from(([127, 0, 0, 1], port))],
        ));
        let network = Network {
            resolver,
            allow_loopback: true,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let request = HttpRequest::new(Method::POST, format!("http://target.example:{port}/start"))
            .with_header("x-plugin", "one")
            .unwrap()
            .with_body(b"payload".to_vec());
        let response = client.request(request, allowed, context()).await.unwrap();
        assert_eq!(response.status_code(), 200);
        assert_eq!(response.body(), b"done");
        assert_eq!(server.requests().len(), 2);
        assert_eq!(server.requests()[0].path, "/start");
        assert_eq!(server.requests()[1].path, "/second");

        let other = HttpPolicy::new(vec!["elsewhere.example".to_owned()]).unwrap();
        let request = HttpRequest::new(Method::POST, format!("http://target.example:{port}/start"));
        let error = client.request(request, other, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
    }

    #[tokio::test]
    async fn request_without_redirects_returns_redirect_response() {
        let server = TestServer::start(vec![
            Reply::status(302)
                .header("location", "/second")
                .body(b"redirecting".to_vec()),
            Reply::status(200).body(b"done".to_vec()),
        ])
        .await;
        let port = server.address.port();
        let resolver = Arc::new(SequenceResolver::new(
            Vec::new(),
            vec![SocketAddr::from(([127, 0, 0, 1], port))],
        ));
        let network = Network {
            resolver,
            allow_loopback: true,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let policy = HttpPolicy::new_origins(vec![
            AllowedOrigin::parse(&format!("http://target.example:{port}")).unwrap(),
        ])
        .with_follow_redirects(false);
        let request = HttpRequest::new(Method::GET, format!("http://target.example:{port}/start"));
        let response = client.request(request, policy, context()).await.unwrap();
        assert_eq!(response.status_code(), 302);
        assert!(
            response
                .headers()
                .iter()
                .any(|(name, value)| name == "location" && value == "/second")
        );
        assert_eq!(response.body(), b"redirecting");
        assert_eq!(server.requests().len(), 1);
        assert_eq!(server.requests()[0].path, "/start");
    }

    #[test]
    fn loopback_policies_allow_only_the_exact_ipv4_and_port() {
        let policy = HttpPolicy::new_loopback(8295);
        assert!(
            policy
                .allows(&Url::parse("http://127.0.0.1:8295/v1/info").unwrap())
                .is_ok()
        );
        for url in [
            "http://127.0.0.1:9000/v1/info",
            "http://127.0.0.1/v1/info",
            "http://localhost:8295/v1/info",
            "http://[::1]:8295/v1/info",
            "http://192.168.1.4:8295/v1/info",
            "https://127.0.0.1:8295/v1/info",
            "http://127.0.0.1:8295@evil.example/v1/info",
        ] {
            assert!(
                policy.allows(&Url::parse(url).unwrap()).is_err(),
                "allowed {url}"
            );
        }
        let redirect = Url::parse("http://127.0.0.1:9000/v1/info").unwrap();
        assert!(
            policy
                .clone()
                .with_follow_redirects(false)
                .allows(&redirect)
                .is_err()
        );
    }

    #[test]
    fn host_policies_require_https_and_standard_port() {
        let policy = HttpPolicy::new(vec!["api.example.com".to_owned()]).unwrap();
        assert!(
            policy
                .allows(&Url::parse("https://api.example.com/v1").unwrap())
                .is_ok()
        );
        assert!(
            policy
                .allows(&Url::parse("https://api.example.com:443/v1").unwrap())
                .is_ok()
        );
        for url in [
            "http://api.example.com/v1",
            "https://api.example.com:8443/v1",
            "http://api.example.com:8080/v1",
            "https://other.example.com/v1",
        ] {
            assert!(
                policy.allows(&Url::parse(url).unwrap()).is_err(),
                "allowed {url}"
            );
        }

        let explicit = HttpPolicy::new_origins(vec![
            AllowedOrigin::parse("https://api.example.com:8443").unwrap(),
        ]);
        assert!(
            explicit
                .allows(&Url::parse("https://api.example.com:8443/v1").unwrap())
                .is_ok()
        );
        assert!(
            explicit
                .allows(&Url::parse("https://api.example.com/v1").unwrap())
                .is_err()
        );
        assert!(
            explicit
                .allows(&Url::parse("http://api.example.com:8443/v1").unwrap())
                .is_err()
        );
    }

    #[tokio::test]
    async fn request_enforces_body_and_response_limits() {
        let server =
            TestServer::start(vec![Reply::status(200).body(b"0123456789ABCDEF".to_vec())]).await;
        let port = server.address.port();
        let resolver = Arc::new(SequenceResolver::new(
            Vec::new(),
            vec![SocketAddr::from(([127, 0, 0, 1], port))],
        ));
        let network = Network {
            resolver,
            allow_loopback: true,
            proxy_probe: None,
            peer_override: None,
            root_certificate: None,
        };
        let client = fetch_client(40_000, network);
        let policy = HttpPolicy::new_origins(vec![
            AllowedOrigin::parse(&format!("http://target.example:{port}")).unwrap(),
        ])
        .with_request_limit(2)
        .unwrap();
        let request =
            HttpRequest::new(Method::POST, format!("http://target.example:{port}/upload"))
                .with_body(b"abc".to_vec());
        let error = client
            .request(request, policy, context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
        assert!(server.requests().is_empty());

        let policy = HttpPolicy::new_origins(vec![
            AllowedOrigin::parse(&format!("http://target.example:{port}")).unwrap(),
        ])
        .with_response_limit(8)
        .unwrap();
        let request = HttpRequest::new(
            Method::GET,
            format!("http://target.example:{port}/download"),
        );
        let error = client
            .request(request, policy, context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
        assert_eq!(server.requests().len(), 1);
    }

    struct CapturedLog {
        _directory: tempfile::TempDir,
        handle: logging::LogHandle,
        _guard: logging::LogGuard,
    }

    static LOG: std::sync::OnceLock<Option<CapturedLog>> = std::sync::OnceLock::new();

    fn captured_log() -> Option<&'static CapturedLog> {
        LOG.get_or_init(|| {
            let directory = tempfile::tempdir().ok()?;
            let logs = directory.path().join("logs");
            let config = logging::LogConfig::new(&logs, "test").with_stderr(false);
            let (handle, guard) = logging::init(config).ok()?;
            Some(CapturedLog {
                _directory: directory,
                handle,
                _guard: guard,
            })
        })
        .as_ref()
    }

    #[tokio::test]
    async fn log_sampling_excludes_queries_urls_bodies_and_keys() {
        let captured = captured_log().expect("logging initialized");
        let secret = "log-secret-key";
        let query = "log-private-query";
        let body = "log-private-body";
        let server = TestServer::start(vec![
            Reply::status(500).body(body.as_bytes().to_vec()),
            Reply::text(body),
        ])
        .await;
        let client = search_client(
            SearchProvider::DeepSeek {
                api_key: Secret::new(secret.to_owned()),
            },
            8,
            &server,
        );
        let _ = client.search(query, context()).await;
        let fetch_server = TestServer::start(vec![Reply::text(body)]).await;
        let fetch = fetch_client(40_000, network());
        let url = format!("{}?token=log-token", fetch_server.url("/log-page"));
        let _ = fetch.fetch(&url, context()).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _ = captured.handle.flush(Duration::from_secs(2));
        let page = captured
            .handle
            .query(logging::LogQuery::new().with_limit(5_000))
            .expect("logs query");
        let records = page.records();
        assert!(
            records
                .iter()
                .any(|record| record.target().starts_with("connectors"))
        );
        for record in records {
            let rendered = format!(
                "{} {:?} {:?}",
                record.message(),
                record.fields(),
                record.spans()
            );
            for private in [secret, query, body, "log-token", "log-page"] {
                assert!(!rendered.contains(private), "{private} leaked");
            }
        }
    }
}

#[cfg(test)]
mod redirect_header_tests {
    use super::*;

    #[test]
    fn cross_origin_redirect_drops_sensitive_headers() {
        let previous = Url::parse("https://a.example.com/path").expect("url");
        let next = Url::parse("https://b.example.com/path").expect("url");
        let mut headers = vec![
            ("Authorization".to_owned(), "secret".to_owned()),
            ("Cookie".to_owned(), "session".to_owned()),
            ("X-Api-Version".to_owned(), "1".to_owned()),
        ];
        strip_sensitive_headers(&mut headers, &previous, &next);
        assert_eq!(headers, vec![("X-Api-Version".to_owned(), "1".to_owned())]);
    }

    #[test]
    fn same_origin_redirect_keeps_headers() {
        let previous = Url::parse("https://a.example.com/one").expect("url");
        let next = Url::parse("https://a.example.com/two").expect("url");
        let mut headers = vec![("Authorization".to_owned(), "secret".to_owned())];
        strip_sensitive_headers(&mut headers, &previous, &next);
        assert_eq!(headers.len(), 1);
    }

    #[test]
    fn api_key_and_auth_token_headers_stripped_cross_origin_and_kept_same_origin() {
        let origin_a = Url::parse("https://a.example.com/one").expect("url");
        let same_origin = Url::parse("https://a.example.com/two").expect("url");
        let cross_origin = Url::parse("https://b.example.com/two").expect("url");
        let initial = vec![
            ("X-Api-Key".to_owned(), "k1".to_owned()),
            ("api-key".to_owned(), "k2".to_owned()),
            ("x-goog-api-key".to_owned(), "k3".to_owned()),
            ("X-Auth-Token".to_owned(), "t1".to_owned()),
            ("X-Request-Id".to_owned(), "req-1".to_owned()),
        ];

        let mut same = initial.clone();
        strip_sensitive_headers(&mut same, &origin_a, &same_origin);
        assert_eq!(same, initial);

        let mut cross = initial;
        strip_sensitive_headers(&mut cross, &origin_a, &cross_origin);
        assert_eq!(cross, vec![("X-Request-Id".to_owned(), "req-1".to_owned())]);
    }
}

#[cfg(test)]
mod tls_tests {
    use std::io;
    use std::net::IpAddr;
    use std::net::Ipv4Addr;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::time::Duration;
    use std::time::Instant;

    use rustls_pki_types::CertificateDer;
    use rustls_pki_types::PrivateKeyDer;
    use rustls_pki_types::pem::PemObject;
    use tokio::io::AsyncRead;
    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    use tokio::io::copy_bidirectional;
    use tokio::net::TcpListener;
    use tokio::net::TcpStream;
    use tokio_rustls::TlsAcceptor;
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::crypto::aws_lc_rs;
    use tokio_rustls::server::TlsStream;
    use types::CancellationToken;
    use url::Url;

    use super::*;

    const CA_CERTIFICATE: &[u8] = include_bytes!("../tests/fixtures/tls/test-ca-cert.pem");
    const UNTRUSTED_CA_CERTIFICATE: &[u8] =
        include_bytes!("../tests/fixtures/tls/test-untrusted-ca-cert.pem");
    const SERVER_CERTIFICATE: &[u8] = include_bytes!("../tests/fixtures/tls/test-server-cert.pem");
    const SERVER_KEY: &[u8] = include_bytes!("../tests/fixtures/tls/test-only-server-key.pem");
    const PAGE: &[u8] = b"tls page";

    struct TlsServer {
        address: SocketAddr,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl TlsServer {
        async fn start(split: Option<usize>, delay: Duration) -> Self {
            let certificates = CertificateDer::pem_slice_iter(SERVER_CERTIFICATE)
                .collect::<Result<Vec<_>, _>>()
                .expect("server certificates");
            let key = PrivateKeyDer::from_pem_slice(SERVER_KEY).expect("server key");
            let config =
                ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                    .with_safe_default_protocol_versions()
                    .expect("tls versions")
                    .with_no_client_auth()
                    .with_single_cert(certificates, key)
                    .expect("server config");
            let acceptor = TlsAcceptor::from(Arc::new(config));
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
            let address = listener.local_addr().expect("address");
            let requests = Arc::new(Mutex::new(Vec::new()));
            let captured = requests.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        return;
                    };
                    let acceptor = acceptor.clone();
                    let captured = captured.clone();
                    tokio::spawn(async move {
                        let Ok(stream) = acceptor.accept(stream).await else {
                            return Ok(());
                        };
                        serve_tls(stream, split, delay, captured).await
                    });
                }
            });
            Self { address, requests }
        }

        fn url(&self, host: &str, path: &str) -> String {
            format!("https://{host}:{}{path}", self.address.port())
        }

        fn requests(&self) -> Vec<String> {
            self.requests.lock().expect("requests").clone()
        }
    }

    async fn serve_tls(
        mut stream: TlsStream<TcpStream>,
        split: Option<usize>,
        delay: Duration,
        requests: Arc<Mutex<Vec<String>>>,
    ) -> io::Result<()> {
        let path = read_request_path(&mut stream)
            .await
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing request path"))?;
        requests.lock().expect("requests").push(path);
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\n\r\n",
            PAGE.len()
        );
        stream.write_all(response.as_bytes()).await?;
        match split.and_then(|split| PAGE.split_at_checked(split)) {
            Some((head, tail)) => {
                stream.write_all(head).await?;
                tokio::time::sleep(delay).await;
                stream.write_all(tail).await?;
            }
            None => {
                tokio::time::sleep(delay).await;
                stream.write_all(PAGE).await?;
            }
        }
        Ok(())
    }

    async fn read_request_path<S>(stream: &mut S) -> Option<String>
    where
        S: AsyncRead + Unpin,
    {
        let head = read_head(stream).await?;
        head.lines()
            .next()?
            .split_whitespace()
            .nth(1)
            .map(str::to_owned)
    }

    struct ConnectProxy {
        address: SocketAddr,
        tunnels: Arc<Mutex<Vec<String>>>,
    }

    impl ConnectProxy {
        async fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("proxy listener");
            let address = listener.local_addr().expect("proxy address");
            let tunnels = Arc::new(Mutex::new(Vec::new()));
            let captured = tunnels.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((client, _)) = listener.accept().await else {
                        return;
                    };
                    let captured = captured.clone();
                    tokio::spawn(proxy_connection(client, captured));
                }
            });
            Self { address, tunnels }
        }

        fn url(&self) -> String {
            format!("http://{}", self.address)
        }

        fn tunnels(&self) -> Vec<String> {
            self.tunnels.lock().expect("tunnels").clone()
        }
    }

    async fn proxy_connection(
        mut client: TcpStream,
        tunnels: Arc<Mutex<Vec<String>>>,
    ) -> io::Result<()> {
        let target = read_connect_target(&mut client)
            .await
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing connect target"))?;
        let port = target
            .rsplit(':')
            .next()
            .and_then(|port| port.parse::<u16>().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing connect port"))?;
        tunnels.lock().expect("tunnels").push(target);
        let mut upstream = TcpStream::connect(("127.0.0.1", port)).await?;
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        copy_bidirectional(&mut client, &mut upstream).await?;
        Ok(())
    }

    async fn read_connect_target<S>(stream: &mut S) -> Option<String>
    where
        S: AsyncRead + Unpin,
    {
        let head = read_head(stream).await?;
        let mut line = head.lines().next()?.split_whitespace();
        if line.next()? != "CONNECT" {
            return None;
        }
        line.next().map(str::to_owned)
    }

    async fn read_head<S>(stream: &mut S) -> Option<String>
    where
        S: AsyncRead + Unpin,
    {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                return None;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
            if buffer.len() > 16 * 1024 {
                return None;
            }
        }
        Some(String::from_utf8_lossy(&buffer).into_owned())
    }

    fn context() -> RequestContext {
        RequestContext::new(
            Instant::now() + Duration::from_secs(30),
            CancellationToken::new(),
        )
    }

    async fn wait_for_requests(server: &TlsServer, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.requests().len() < expected {
            assert!(Instant::now() < deadline, "server did not receive request");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn direct_fetch_accepts_trusted_tls_peer() {
        let server = TlsServer::start(None, Duration::ZERO).await;
        let client =
            WebClient::with_test_network(FetchOptions::default(), CA_CERTIFICATE, None, None)
                .expect("client");
        let page = client
            .fetch(&server.url("127.0.0.1", "/page"), context())
            .await
            .expect("page");
        assert_eq!(page.text(), "tls page");
        assert_eq!(server.requests(), vec!["/page".to_owned()]);
    }

    #[tokio::test]
    async fn direct_fetch_rejects_tls_peer_outside_allowed_list() {
        let server = TlsServer::start(None, Duration::ZERO).await;
        let client = WebClient::with_test_network(
            FetchOptions::default(),
            CA_CERTIFICATE,
            Some(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2))]),
            None,
        )
        .expect("client");
        let error = client
            .fetch(&server.url("127.0.0.1", "/"), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn direct_fetch_rejects_untrusted_tls_certificate() {
        let server = TlsServer::start(None, Duration::ZERO).await;
        let client = WebClient::with_test_network(
            FetchOptions::default(),
            UNTRUSTED_CA_CERTIFICATE,
            None,
            None,
        )
        .expect("client");
        let error = client
            .fetch(&server.url("127.0.0.1", "/"), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::ConnectionFailed);
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn system_proxy_fetch_tunnels_tls_through_configured_proxy() {
        let server = TlsServer::start(None, Duration::ZERO).await;
        let proxy = ConnectProxy::start().await;
        let fetch = FetchOptions::default().with_network(WebNetwork::SystemProxy);
        let client = WebClient::with_test_network(
            fetch,
            CA_CERTIFICATE,
            None,
            Some(Url::parse(&proxy.url()).expect("proxy url")),
        )
        .expect("client");
        let page = client
            .fetch(&server.url("web-tls.test", "/proxied"), context())
            .await
            .expect("page");
        assert_eq!(page.text(), "tls page");
        assert_eq!(
            proxy.tunnels(),
            vec![format!("web-tls.test:{}", server.address.port())]
        );
        assert_eq!(server.requests(), vec!["/proxied".to_owned()]);
    }

    #[tokio::test]
    async fn direct_fetch_ignores_configured_proxy_on_tls() {
        let server = TlsServer::start(None, Duration::ZERO).await;
        let proxy = ConnectProxy::start().await;
        let fetch = FetchOptions::default().with_network(WebNetwork::Direct);
        let client = WebClient::with_test_network(
            fetch,
            CA_CERTIFICATE,
            None,
            Some(Url::parse(&proxy.url()).expect("proxy url")),
        )
        .expect("client");
        let page = client
            .fetch(&server.url("127.0.0.1", "/direct"), context())
            .await
            .expect("page");
        assert_eq!(page.text(), "tls page");
        assert!(proxy.tunnels().is_empty());
        assert_eq!(server.requests(), vec!["/direct".to_owned()]);
    }

    #[tokio::test]
    async fn tls_fetch_cancels_while_reading_the_body() {
        let server = TlsServer::start(Some(4), Duration::from_secs(30)).await;
        let client =
            WebClient::with_test_network(FetchOptions::default(), CA_CERTIFICATE, None, None)
                .expect("client");
        let cancel = CancellationToken::new();
        let context = RequestContext::new(Instant::now() + Duration::from_secs(30), cancel.clone());
        let url = server.url("127.0.0.1", "/slow");
        let task = tokio::spawn(async move { client.fetch(&url, context).await });
        wait_for_requests(&server, 1).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("fetch should stop")
            .expect("task");
        assert_eq!(result.unwrap_err().kind(), ConnectorErrorCode::Cancelled);
    }
}
