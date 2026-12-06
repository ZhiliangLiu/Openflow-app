use std::io;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use connectors::contracts::ConnectorErrorCode;
use connectors::contracts::RequestContext;
use connectors::web::FetchOptions;
use connectors::web::WebClient;
use connectors::web::WebNetwork;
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

const CA_CERTIFICATE: &[u8] = include_bytes!("fixtures/tls/test-ca-cert.pem");
const UNTRUSTED_CA_CERTIFICATE: &[u8] = include_bytes!("fixtures/tls/test-untrusted-ca-cert.pem");
const SERVER_CERTIFICATE: &[u8] = include_bytes!("fixtures/tls/test-server-cert.pem");
const SERVER_KEY: &[u8] = include_bytes!("fixtures/tls/test-only-server-key.pem");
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
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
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
    let client = WebClient::with_test_network(FetchOptions::default(), CA_CERTIFICATE, None, None)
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
async fn tls_fetch_cancels_while_reading_the_body() {
    let server = TlsServer::start(Some(4), Duration::from_secs(30)).await;
    let client = WebClient::with_test_network(FetchOptions::default(), CA_CERTIFICATE, None, None)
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
