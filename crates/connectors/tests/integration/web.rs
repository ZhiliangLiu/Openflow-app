use std::time::Duration;
use std::time::Instant;

use connectors::contracts::ConnectorErrorCode;
use connectors::contracts::RequestContext;
use connectors::web::DownloadLimits;
use connectors::web::FetchOptions;
use connectors::web::HttpPolicy;
use connectors::web::HttpRequest;
use connectors::web::SearchOptions;
use connectors::web::SearchProvider;
use connectors::web::WebClient;
use connectors::web::WebNetwork;
use http::Method;
use logging::Secret;
use types::CancellationToken;

fn client() -> WebClient {
    WebClient::new(SearchOptions::default(), FetchOptions::default()).expect("client")
}

fn proxy_client() -> WebClient {
    WebClient::new(
        SearchOptions::default(),
        FetchOptions::default().with_network(WebNetwork::SystemProxy),
    )
    .expect("client")
}

fn limits(max_bytes: usize) -> DownloadLimits {
    DownloadLimits::new(max_bytes).expect("limits")
}

fn policy(hosts: &[&str]) -> HttpPolicy {
    HttpPolicy::new(hosts.iter().map(|host| (*host).to_owned()).collect()).expect("policy")
}

fn deepseek(key: &str) -> SearchProvider {
    SearchProvider::DeepSeek {
        api_key: Secret::new(key.to_owned()),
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

#[test]
fn options_validate_documented_bounds() {
    for valid in [1, 20] {
        assert!(SearchOptions::default().with_max_results(valid).is_ok());
    }
    for invalid in [0, 21] {
        let error = SearchOptions::default()
            .with_max_results(invalid)
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }
    for valid in [Duration::from_secs(1), Duration::from_secs(60)] {
        assert!(SearchOptions::default().with_timeout(valid).is_ok());
        assert!(FetchOptions::default().with_timeout(valid).is_ok());
    }
    for invalid in [Duration::from_millis(999), Duration::from_secs(61)] {
        let error = SearchOptions::default().with_timeout(invalid).unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
        let error = FetchOptions::default().with_timeout(invalid).unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }
    for valid in [1000, 100_000] {
        assert!(FetchOptions::default().with_max_chars(valid).is_ok());
    }
    for invalid in [999, 100_001] {
        let error = FetchOptions::default().with_max_chars(invalid).unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }
    assert!(WebClient::new(SearchOptions::default(), FetchOptions::default()).is_ok());
}

#[test]
fn provider_keys_are_trimmed_and_bounded() {
    let valid = "k".repeat(4096);
    for provider in [
        SearchProvider::DuckDuckGo,
        deepseek(&valid),
        SearchProvider::Tavily {
            api_key: Secret::new("key".to_owned()),
        },
    ] {
        assert!(
            WebClient::new(
                SearchOptions::default().with_provider(provider),
                FetchOptions::default()
            )
            .is_ok()
        );
    }
    for key in ["", "   ", &"k".repeat(4097)] {
        let result = WebClient::new(
            SearchOptions::default().with_provider(deepseek(key)),
            FetchOptions::default(),
        );
        let error = result.err().expect("expected invalid key");
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }
}

#[tokio::test]
async fn search_rejects_invalid_queries_before_network() {
    let client = client();
    for query in ["", "   ", &"a".repeat(501)] {
        let error = client.search(query, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }
}

#[tokio::test]
async fn deepseek_query_limit_is_checked_before_network() {
    let client = WebClient::new(
        SearchOptions::default().with_provider(deepseek("test-key")),
        FetchOptions::default(),
    )
    .unwrap();
    let error = client
        .search(&"a".repeat(129), context())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::SearchQueryTooLong);
}

#[tokio::test]
async fn fetch_rejects_invalid_urls_and_non_public_targets() {
    let client = client();
    for url in [
        "",
        "   ",
        "ftp://example.com/file",
        "http://user:password@example.com/",
        "not a url",
        &format!("http://example.com/{}", "a".repeat(8190)),
    ] {
        let error = client.fetch(url, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest, "{url}");
    }
    for url in [
        "http://127.0.0.1/",
        "http://10.0.0.1/",
        "http://169.254.169.254/",
        "http://0.0.0.0/",
        "http://100.64.0.1/",
        "http://224.0.0.1/",
        "http://[::1]/",
        "http://[fc00::1]/",
        "http://[fe80::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://[2001:db8::1]/",
    ] {
        let error = client.fetch(url, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
    }
}

#[tokio::test]
async fn cancelled_and_expired_contexts_stop_before_work() {
    let client = client();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let context = RequestContext::new(Instant::now() + Duration::from_secs(30), cancel);
    let error = client.search("query", context.clone()).await.unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Cancelled);
    let error = client
        .fetch("http://192.0.2.1/", context)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Cancelled);

    let expired = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let error = client
        .search("query", context_with_deadline(expired))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Timeout);
    let error = client
        .fetch("http://192.0.2.1/", context_with_deadline(expired))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Timeout);
}

#[tokio::test]
async fn system_proxy_mode_applies_literal_ip_and_hostname_rules() {
    let client = proxy_client();
    for url in [
        "http://127.0.0.1/",
        "http://10.0.0.1/",
        "http://169.254.169.254/",
        "http://0.0.0.0/",
        "http://100.64.0.1/",
        "http://198.18.0.1/",
        "http://224.0.0.1/",
        "http://[::1]/",
        "http://[fc00::1]/",
        "http://[fe80::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://localhost/",
        "http://localhost./",
        "http://intranet/",
        "http://service.localhost/",
        "http://service.local/",
        "http://service.internal/",
        "http://service.localdomain/",
        "http://service.home.arpa/",
    ] {
        let error = client.fetch(url, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
        let error = client
            .download(url, limits(1024), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
        let request = HttpRequest::new(Method::GET, url);
        let error = client
            .request(request, policy(&["public.example"]), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
    }

    for url in [
        "https://user:password@public.example/",
        "ftp://public.example/file",
        "not a url",
        &format!("https://public.example/{}", "a".repeat(8190)),
    ] {
        let error = client.fetch(url, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest, "{url}");
    }
}

#[tokio::test]
async fn direct_mode_never_uses_system_proxy() {
    let client = client();
    for url in [
        "http://127.0.0.1/",
        "http://10.0.0.1/",
        "http://[::1]/",
        "http://169.254.169.254/",
    ] {
        let error = client.fetch(url, context()).await.unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
        let error = client
            .download(url, limits(1024), context())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
        let error = client
            .request(
                HttpRequest::new(Method::GET, url),
                policy(&["public.example"]),
                context(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied, "{url}");
    }
}

#[tokio::test]
async fn download_enforces_limits_and_https_only() {
    for valid in [1, 512 * 1024 * 1024] {
        let result = DownloadLimits::new(valid);
        assert!(result.is_ok(), "{valid}");
    }
    for invalid in [0, 512 * 1024 * 1024 + 1] {
        let error = DownloadLimits::new(invalid).unwrap_err();
        assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    }
    let error = DownloadLimits::new(1024)
        .expect("limits")
        .with_accept("a".repeat(1025))
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    let error = DownloadLimits::new(1024)
        .expect("limits")
        .with_accept("text/plain\r\nx-injected: one")
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);

    let client = client();
    let error = client
        .download(
            "http://public.example/file",
            limits(1024).with_https_only(true),
            context(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    let error = client
        .download(
            "https://user:password@public.example/file",
            limits(1024),
            context(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
}

#[tokio::test]
async fn request_enforces_host_list_and_redirect_exit() {
    assert_eq!(
        HttpPolicy::new(vec!["*.example.com".to_owned()])
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        HttpPolicy::new(vec!["https://example.com".to_owned()])
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        HttpPolicy::new(vec!["127.0.0.1".to_owned()])
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        HttpPolicy::new(vec!["bad host".to_owned()])
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        HttpPolicy::new(vec!["cdn.example.com".to_owned()])
            .unwrap()
            .with_response_limit(0)
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        HttpPolicy::new(vec!["cdn.example.com".to_owned()])
            .unwrap()
            .with_request_limit(128 * 1024 * 1024 + 1)
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );

    let client = client();
    let error = client
        .request(
            HttpRequest::new(Method::GET, "https://evil.example.net/"),
            policy(&["cdn.example.com"]),
            context(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);

    let error = client
        .request(
            HttpRequest::new(Method::CONNECT, "https://cdn.example.com/"),
            policy(&["cdn.example.com"]),
            context(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::InvalidRequest);
    assert_eq!(
        HttpRequest::new(Method::GET, "https://cdn.example.com/")
            .with_header("host", "evil.example.net")
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );
    assert_eq!(
        HttpRequest::new(Method::GET, "https://cdn.example.com/")
            .with_header("x-bad", "line\r\nbreak")
            .unwrap_err()
            .kind(),
        ConnectorErrorCode::InvalidRequest
    );

    let limited = HttpPolicy::new(vec!["cdn.example.com".to_owned()])
        .unwrap()
        .with_request_limit(2)
        .unwrap();
    let error = client
        .request(
            HttpRequest::new(Method::POST, "https://cdn.example.com/").with_body(b"abc".to_vec()),
            limited,
            context(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::TooLarge);
}

#[tokio::test]
async fn download_and_request_observe_cancellation_and_deadlines() {
    let client = client();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let cancelled = RequestContext::new(Instant::now() + Duration::from_secs(30), cancel);
    let error = client
        .download(
            "https://public.example/file",
            limits(1024),
            cancelled.clone(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Cancelled);
    let error = client
        .request(
            HttpRequest::new(Method::GET, "https://public.example/"),
            policy(&["public.example"]),
            cancelled,
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Cancelled);

    let expired = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    let context = context_with_deadline(expired);
    let error = client
        .download("https://public.example/file", limits(1024), context.clone())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Timeout);
    let error = client
        .request(
            HttpRequest::new(Method::GET, "https://public.example/"),
            policy(&["public.example"]),
            context,
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::Timeout);
}
