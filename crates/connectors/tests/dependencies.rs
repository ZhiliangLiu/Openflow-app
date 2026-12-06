use std::error::Error;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;

use http::Extensions;
use hyper_util::client::legacy::connect::Connection;
use hyper_util::client::legacy::connect::HttpInfo;
use reqwest::dns::Addrs;
use reqwest::dns::Name;
use reqwest::dns::Resolve;
use reqwest::dns::Resolving;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tower::Layer;
use tower::Service;

type BoxError = Box<dyn Error + Send + Sync>;

#[derive(Clone)]
struct PeerGuard;

impl<S> Layer<S> for PeerGuard {
    type Service = PeerGuardService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        PeerGuardService { inner }
    }
}

#[derive(Clone)]
struct PeerGuardService<S> {
    inner: S,
}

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
        Box::pin(async move {
            let response = future.await.map_err(Into::into)?;
            let mut extensions = Extensions::new();
            response.connected().get_extras(&mut extensions);
            let allowed = extensions
                .get::<HttpInfo>()
                .is_some_and(|info| info.remote_addr().ip().is_loopback());
            if !allowed {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "peer address is not allowed",
                )
                .into());
            }
            Ok(response)
        })
    }
}

#[derive(Clone)]
struct FixedResolver(SocketAddr);

impl Resolve for FixedResolver {
    fn resolve(&self, _name: Name) -> Resolving {
        let address = self.0;
        Box::pin(async move {
            let addresses: Addrs = Box::new(std::iter::once(address));
            Ok(addresses)
        })
    }
}

async fn serve_once(listener: TcpListener) {
    let Ok((mut socket, _)) = listener.accept().await else {
        return;
    };
    let response = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";
    socket.write_all(response).await.expect("write response");
}

#[test]
fn dependency_surface_compiles() {
    let protocol = rmcp::model::ProtocolVersion::V_2026_07_28;
    assert_eq!(protocol.as_str(), "2026-07-28");
    let streamable =
        rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::with_uri(
            "http://127.0.0.1:1/mcp",
        );
    assert_eq!(streamable.uri.as_ref(), "http://127.0.0.1:1/mcp");
    let _stdio = rmcp::transport::async_rw::AsyncRwTransport::new_client(
        tokio::io::empty(),
        tokio::io::sink(),
    );

    let client = reqwest::Client::builder()
        .dns_resolver(FixedResolver(SocketAddr::from(([127, 0, 0, 1], 1))))
        .connector_layer(PeerGuard)
        .build()
        .expect("client");
    let _jsonrpc = a2a_client::jsonrpc::JsonRpcTransport::new(
        client.clone(),
        "http://127.0.0.1:1/".to_owned(),
    );
    let _rest = a2a_client::rest::RestTransport::new(client, "http://127.0.0.1:1/".to_owned());
    let _factory = a2a_client::A2AClientFactory::builder();

    let executable = std::env::current_exe().expect("current executable");
    let _browser_config = chromiumoxide::BrowserConfig::builder()
        .chrome_executable(executable)
        .build()
        .expect("browser config");
    let _connect = chromiumoxide::Browser::connect("ws://127.0.0.1:1/devtools/browser/test");

    let _command = process_wrap::tokio::CommandWrap::with_new("true", |_command| {});
}

#[tokio::test]
async fn connector_layer_can_verify_peer_address() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let address = listener.local_addr().expect("address");
    tokio::spawn(serve_once(listener));
    let client = reqwest::Client::builder()
        .connector_layer(PeerGuard)
        .build()
        .expect("client");
    let response = client
        .get(format!("http://{address}/"))
        .send()
        .await
        .expect("response");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
}
