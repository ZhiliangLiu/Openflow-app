use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use connectors::contracts::ConnectorErrorCode;
use connectors::contracts::RequestContext;
use connectors::web::FetchOptions;
use connectors::web::HttpRequest;
use connectors::web::SearchOptions;
use connectors::web::WebClient;
use http::Method;
use rustls_pki_types::CertificateDer;
use rustls_pki_types::PrivateKeyDer;
use rustls_pki_types::pem::PemObject;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use types::CancellationToken;

const SERVER_CERTIFICATE: &[u8] = include_bytes!("../fixtures/tls/test-server-cert.pem");
const SERVER_KEY: &[u8] = include_bytes!("../fixtures/tls/test-only-server-key.pem");

struct TlsServer {
    address: SocketAddr,
    accepted: Arc<Mutex<usize>>,
}

impl TlsServer {
    async fn start() -> Self {
        let certificates = CertificateDer::pem_slice_iter(SERVER_CERTIFICATE)
            .collect::<Result<Vec<_>, _>>()
            .expect("server certificates");
        let key = PrivateKeyDer::from_pem_slice(SERVER_KEY).expect("server key");
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("tls versions")
            .with_no_client_auth()
            .with_single_cert(certificates, key)
            .expect("server config");
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let accepted = Arc::new(Mutex::new(0usize));
        let count = accepted.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                *count.lock().expect("accepted") += 1;
                let acceptor = acceptor.clone();
                tokio::spawn(async move { if acceptor.accept(stream).await.is_err() {} });
            }
        });
        Self { address, accepted }
    }

    fn url(&self, host: &str, path: &str) -> String {
        format!("https://{host}:{}{path}", self.address.port())
    }

    fn accepted(&self) -> usize {
        *self.accepted.lock().expect("accepted")
    }
}

fn context() -> RequestContext {
    RequestContext::new(
        Instant::now() + Duration::from_secs(30),
        CancellationToken::new(),
    )
}

#[tokio::test]
async fn production_client_rejects_loopback_tls_peer() {
    let server = TlsServer::start().await;
    let client = WebClient::new(SearchOptions::default(), FetchOptions::default()).expect("client");
    let error = client
        .fetch(&server.url("127.0.0.1", "/page"), context())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ConnectorErrorCode::PermissionDenied);
    assert_eq!(server.accepted(), 0);
}

#[test]
fn http_request_debug_redacts_url_header_values_and_body() {
    let request = HttpRequest::new(Method::POST, "https://api.example.test/v1?token=url-secret")
        .with_header("Authorization", "Bearer header-secret")
        .expect("header")
        .with_body(b"body-secret-payload".to_vec());
    let rendered = format!("{request:?}");
    assert!(rendered.contains("POST"), "{rendered}");
    assert!(rendered.contains("Authorization"), "{rendered}");
    assert!(rendered.contains("[redacted]"), "{rendered}");
    assert!(!rendered.contains("url-secret"), "{rendered}");
    assert!(!rendered.contains("api.example.test"), "{rendered}");
    assert!(!rendered.contains("header-secret"), "{rendered}");
    assert!(!rendered.contains("body-secret-payload"), "{rendered}");
}
