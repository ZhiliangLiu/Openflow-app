use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use connectors::browser::{
    BrowserAction, BrowserClient, BrowserEvent, BrowserInput, BrowserInputTarget, BrowserOptions,
    BrowserOutput, BrowserRequest, BrowserState, BrowserStatus,
};
use connectors::contracts::{ConnectorErrorCode, RequestContext};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use types::CancellationToken;
use types::TaskId;

const INDEX: &str = include_str!("fixtures/browser/index.html");
const FRAME: &str = include_str!("fixtures/browser/frame.html");

fn request_context() -> RequestContext {
    RequestContext::new(
        Instant::now()
            .checked_add(Duration::from_secs(60))
            .expect("deadline"),
        CancellationToken::new(),
    )
}

fn reference(snapshot: &str, needle: &str) -> String {
    snapshot
        .lines()
        .find(|line| line.contains(needle))
        .and_then(|line| line.split_once(']'))
        .map(|(prefix, _)| prefix.trim_start().trim_start_matches('[').to_owned())
        .expect("reference")
}

async fn start_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let base = format!("http://{address}");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let index = INDEX.replace("{{PORT}}", &address.port().to_string());
    let second = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Second</title></head><body><h1>Second page marker</h1><a href=\"/\">Back home</a></body></html>";
    let popup = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Popup</title></head><body><h1>Popup page marker</h1></body></html>";
    let hovered = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Hovered</title></head><body><h1>Hovered page marker</h1></body></html>";
    let forbidden = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Forbidden</title></head><body><h1>Forbidden marker</h1></body></html>";
    let recorded = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = vec![0_u8; 8192];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_owned();
            recorded.lock().expect("requests").push(path.clone());
            let body = if path.starts_with("/frame") {
                FRAME
            } else if path.starts_with("/second") {
                second
            } else if path.starts_with("/popup") {
                popup
            } else if path.starts_with("/hovered") {
                hovered
            } else if path.starts_with("/forbidden") {
                forbidden
            } else {
                index.as_str()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.ok();
        }
    });
    (base, requests)
}

fn test_options(profile: &std::path::Path) -> BrowserOptions {
    BrowserOptions::default()
        .with_profile_root(profile.to_path_buf())
        .expect("profile root")
}

struct TlsServer {
    child: Child,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

async fn start_tls_server(directory: &std::path::Path) -> (String, TlsServer) {
    let certificate = directory.join("certificate.pem");
    let key = directory.join("key.pem");
    let generated = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
            "-keyout",
        ])
        .arg(&key)
        .arg("-out")
        .arg(&certificate)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("openssl certificate");
    assert!(generated.success(), "openssl certificate generation failed");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("tls port");
    let port = listener.local_addr().expect("tls address").port();
    drop(listener);
    let child = Command::new("openssl")
        .args(["s_server", "-accept", &format!("127.0.0.1:{port}"), "-cert"])
        .arg(&certificate)
        .arg("-key")
        .arg(&key)
        .args(["-www", "-quiet"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl server");
    let server = TlsServer { child };
    let address = format!("127.0.0.1:{port}");
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(5))
        .expect("tls deadline");
    while tokio::net::TcpStream::connect(&address).await.is_err() {
        assert!(Instant::now() < deadline, "openssl server did not start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    (format!("https://{address}/"), server)
}

async fn open(client: &BrowserClient, owner: &TaskId, url: String) -> BrowserState {
    client
        .execute(
            owner,
            BrowserRequest::new(BrowserAction::Open { url: Some(url) }),
            request_context(),
        )
        .await
        .expect("open")
        .state()
        .clone()
}

async fn snapshot_all(client: &BrowserClient, owner: &TaskId) -> String {
    let mut output = String::new();
    let mut offset = 0_u32;
    loop {
        let result = client
            .execute(
                owner,
                BrowserRequest::new(BrowserAction::Snapshot { offset }),
                request_context(),
            )
            .await
            .expect("snapshot");
        let BrowserOutput::Snapshot { snapshot, page } = result.output() else {
            panic!("snapshot output");
        };
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(snapshot);
        match page.next_offset() {
            Some(next) => offset = next,
            None => return output,
        }
    }
}

async fn read_all(client: &BrowserClient, owner: &TaskId) -> String {
    let mut output = String::new();
    let mut offset = 0_u32;
    loop {
        let result = client
            .execute(
                owner,
                BrowserRequest::new(BrowserAction::Read { offset }),
                request_context(),
            )
            .await
            .expect("read");
        let BrowserOutput::Text { text, page } = result.output() else {
            panic!("text output");
        };
        output.push_str(text);
        match page.next_offset() {
            Some(next) => offset = next,
            None => return output,
        }
    }
}

async fn tab_total(client: &BrowserClient, owner: &TaskId, session: &BrowserState) -> u32 {
    let result = client
        .execute(
            owner,
            BrowserRequest::new(BrowserAction::Tabs { offset: 0 })
                .with_session(session.session_id().clone()),
            request_context(),
        )
        .await
        .expect("tabs");
    match result.output() {
        BrowserOutput::Tabs { page, .. } => page.total(),
        _ => panic!("tabs output"),
    }
}

#[tokio::test]
#[ignore = "requires a local Chromium installation and openssl"]
async fn tls_errors_fail_navigation() {
    let profile = tempfile::tempdir().expect("profile");
    let certificates = tempfile::tempdir().expect("certificates");
    let (url, _server) = start_tls_server(certificates.path()).await;
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let error = client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Open { url: Some(url) }),
            request_context(),
        )
        .await
        .expect_err("certificate navigation");
    assert_eq!(error.kind(), ConnectorErrorCode::BrowserNavigationFailed);
    assert!(error.external_message().is_none());
    client.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn local_browser_snapshot_reads_iframe_history_and_input() {
    let (base, _requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let state = open(&client, &owner, format!("{base}/")).await;
    assert_eq!(state.status(), BrowserStatus::Running);
    let snapshot = snapshot_all(&client, &owner).await;
    assert!(snapshot.contains("Connector Browser Fixture"));
    assert!(snapshot.contains("Frame action"));
    let name = reference(&snapshot, "Name field");
    client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Type {
                reference: name,
                text: "Ada".to_owned(),
            }),
            request_context(),
        )
        .await
        .expect("type");
    let text = read_all(&client, &owner).await;
    assert!(text.contains("Ada"));
    let snapshot = snapshot_all(&client, &owner).await;
    let hover = reference(&snapshot, "Hover menu");
    client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Hover { reference: hover }),
            request_context(),
        )
        .await
        .expect("hover");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let snapshot = snapshot_all(&client, &owner).await;
    assert!(snapshot.contains("Hovered link"));
    let result = client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Screenshot),
            request_context(),
        )
        .await
        .expect("screenshot");
    let BrowserOutput::Screenshot { jpeg } = result.output() else {
        panic!("screenshot output");
    };
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    let navigated = client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Navigate {
                url: format!("{base}/second"),
            }),
            request_context(),
        )
        .await
        .expect("navigate");
    let state = navigated.state();
    assert!(state.url().is_some_and(|url| url.ends_with("/second")));
    assert!(state.can_go_back());
    let target = BrowserInputTarget::new(
        state.session_id().clone(),
        state.tab_id().expect("tab").clone(),
        state.input_generation(),
    );
    let state = client
        .input(&owner, target, BrowserInput::Back, request_context())
        .await
        .expect("back");
    assert!(state.url().is_some_and(|url| url.ends_with('/')));
    let target = BrowserInputTarget::new(
        state.session_id().clone(),
        state.tab_id().expect("tab").clone(),
        state.input_generation(),
    );
    let state = client
        .input(&owner, target, BrowserInput::Forward, request_context())
        .await
        .expect("forward");
    assert!(state.url().is_some_and(|url| url.ends_with("/second")));
    client.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn blocked_navigation_target_does_not_reach_server() {
    let (base, requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let state = open(&client, &owner, format!("{base}/")).await;
    let snapshot = snapshot_all(&client, &owner).await;
    let blocked = reference(&snapshot, "Blocked target");
    client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Click { reference: blocked }),
            request_context(),
        )
        .await
        .expect("click blocked");
    tokio::time::sleep(Duration::from_millis(500)).await;
    {
        let requests = requests.lock().expect("requests");
        assert!(!requests.iter().any(|path| path.contains("/forbidden")));
    }
    assert!(tab_total(&client, &owner, &state).await >= 1);
    client.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn popup_joins_context_and_closing_tabs_closes_session() {
    let (base, _requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let state = open(&client, &owner, format!("{base}/")).await;
    let snapshot = snapshot_all(&client, &owner).await;
    let popup = reference(&snapshot, "Popup target");
    let mut active = state.clone();
    for _ in 0..50 {
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Click {
                    reference: popup.clone(),
                })
                .with_session(active.session_id().clone()),
                request_context(),
            )
            .await;
        if let Ok(result) = result {
            active = result.state().clone();
            if tab_total(&client, &owner, &active).await >= 2 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(tab_total(&client, &owner, &active).await, 2);
    let result = client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::CloseTab { tab_id: None })
                .with_session(active.session_id().clone()),
            request_context(),
        )
        .await
        .expect("close popup");
    assert_eq!(result.state().status(), BrowserStatus::Running);
    let result = client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::CloseTab { tab_id: None })
                .with_session(active.session_id().clone()),
            request_context(),
        )
        .await
        .expect("close last");
    assert_eq!(result.state().status(), BrowserStatus::Closed);
    assert!(client.subscribe(&owner, active.session_id()).is_err());
    client.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn blank_popup_is_retained_and_navigates() {
    let (base, _requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let state = open(&client, &owner, format!("{base}/")).await;
    let snapshot = snapshot_all(&client, &owner).await;
    let popup = reference(&snapshot, "Blank popup target");
    client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Click { reference: popup }),
            request_context(),
        )
        .await
        .expect("click blank popup");
    let active = state.clone();
    let mut navigated = false;
    for _ in 0..60 {
        let result = client
            .execute(
                &owner,
                BrowserRequest::new(BrowserAction::Tabs { offset: 0 })
                    .with_session(active.session_id().clone()),
                request_context(),
            )
            .await
            .expect("tabs");
        if let BrowserOutput::Tabs { tabs, page } = result.output()
            && page.total() >= 2
            && let Some(tab) = tabs.iter().find(|tab| tab.active())
            && tab.url().ends_with("/popup")
        {
            navigated = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(navigated, "blank popup did not navigate to the fixture");
    assert!(tab_total(&client, &owner, &active).await >= 2);
    client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::CloseTab { tab_id: None })
                .with_session(active.session_id().clone()),
            request_context(),
        )
        .await
        .expect("close first tab");
    client.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn live_frame_is_bounded_and_shutdown_reaps_processes() {
    let (base, _requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let profile_root = profile.path().to_path_buf();
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let state = open(&client, &owner, format!("{base}/")).await;
    let mut events = client
        .subscribe(&owner, state.session_id())
        .expect("subscribe");
    let mut frame = None;
    for _ in 0..30 {
        match tokio::time::timeout(Duration::from_secs(1), events.next()).await {
            Ok(Some(BrowserEvent::Frame(value))) => {
                frame = Some(value);
                break;
            }
            Ok(Some(BrowserEvent::Error(error))) => panic!("frame error {error:?}"),
            Ok(Some(_)) => continue,
            Ok(None) => break,
            Err(_) => continue,
        }
    }
    let frame = frame.expect("live frame");
    assert!(frame.width() <= 1280);
    assert!(frame.height() <= 800);
    assert!(!frame.jpeg().is_empty());
    assert!(frame.jpeg().len() <= 2 * 1024 * 1024);
    drop(events);
    client.shutdown().await.expect("shutdown");
    tokio::time::sleep(Duration::from_millis(500)).await;
    #[cfg(unix)]
    {
        let output = std::process::Command::new("pgrep")
            .arg("-f")
            .arg(&profile_root)
            .output()
            .expect("pgrep");
        assert!(
            output.stdout.is_empty(),
            "managed browser process left behind"
        );
    }
}
