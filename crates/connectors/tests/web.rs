use std::time::Duration;
use std::time::Instant;

use connectors::contracts::ConnectorErrorCode;
use connectors::contracts::RequestContext;
use connectors::web::FetchOptions;
use connectors::web::SearchOptions;
use connectors::web::SearchProvider;
use connectors::web::WebClient;
use logging::Secret;
use types::CancellationToken;

fn client() -> WebClient {
    WebClient::new(SearchOptions::default(), FetchOptions::default()).expect("client")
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
