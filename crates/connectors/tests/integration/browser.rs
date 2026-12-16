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

const INDEX: &str = include_str!("../fixtures/browser/index.html");
const FRAME: &str = include_str!("../fixtures/browser/frame.html");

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
    let port = address.port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let index = INDEX.replace("{{PORT}}", &port.to_string());
    let second = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Second</title></head><body><h1>Second page marker</h1><a href=\"/\">Back home</a></body></html>";
    let popup = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Popup</title></head><body><h1>Popup page marker</h1></body></html>";
    let hovered = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Hovered</title></head><body><h1>Hovered page marker</h1></body></html>";
    let forbidden = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Forbidden</title></head><body><h1>Forbidden marker</h1></body></html>";
    let popup_blocked = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Popup blocked</title></head><body><h1>Popup blocked marker</h1><a id=\"forbiddenPopup\" href=\"/popup-late\" target=\"_blank\">Forbidden popup target</a></body></html>";
    let popup_late = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Popup late</title></head><body><h1>Popup late marker</h1><script>window.setTimeout(() => {{ window.location.href = 'http://user:secret@127.0.0.1:{port}/forbidden'; }}, 500);</script></body></html>"
    );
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
            } else if path.starts_with("/popup-blocked") {
                popup_blocked
            } else if path.starts_with("/popup-late") {
                popup_late.as_str()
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
        .with_allow_loopback(true)
        .with_profile_root(profile.to_path_buf())
        .expect("profile root")
}

#[cfg(unix)]
fn profile_directories(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()
                .filter(|name| name.starts_with("openflow-browser-"))
                .map(|_| entry.path())
        })
        .collect()
}

#[cfg(unix)]
fn browser_processes(root: &std::path::Path) -> Vec<(u32, std::path::PathBuf)> {
    let output = Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let (pid, command) = line.split_once(char::is_whitespace)?;
            let pid: u32 = pid.trim().parse().ok()?;
            let marker = "--user-data-dir=";
            let start = command.find(marker)? + marker.len();
            let value = command[start..].split_whitespace().next()?;
            let directory = std::path::PathBuf::from(value);
            directory.starts_with(root).then_some((pid, directory))
        })
        .collect()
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

#[cfg(unix)]
#[tokio::test]
async fn profile_directory_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().expect("profile root");
    let executable = root.path().join("fake-browser");
    std::fs::write(&executable, "#!/bin/sh\nsleep 30\n").expect("fake browser");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
        .expect("fake browser mode");
    let options = BrowserOptions::default()
        .with_executable_path(executable)
        .expect("executable")
        .with_profile_root(root.path().to_path_buf())
        .expect("profile root");
    let client = BrowserClient::new(options).expect("client");
    let owner = TaskId::new();
    let cancel = CancellationToken::new();
    let task = tokio::spawn({
        let client = client.clone();
        let cancel = cancel.clone();
        async move {
            client
                .execute(
                    &owner,
                    BrowserRequest::new(BrowserAction::Open { url: None }),
                    RequestContext::new(
                        Instant::now()
                            .checked_add(Duration::from_secs(60))
                            .expect("deadline"),
                        cancel,
                    ),
                )
                .await
        }
    });
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(5))
        .expect("directory deadline");
    let directory = loop {
        if let Some(directory) = profile_directories(root.path()).into_iter().next() {
            break directory;
        }
        assert!(
            Instant::now() < deadline,
            "profile directory was not created"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let mode = std::fs::metadata(&directory)
        .expect("profile metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("open task")
        .expect("open join");
    assert!(result.is_err());
    client.shutdown().await.expect("shutdown");
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn owners_use_separate_processes() {
    let (base, _requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let first_owner = TaskId::new();
    let second_owner = TaskId::new();
    let first = open(&client, &first_owner, format!("{base}/")).await;
    let second = open(&client, &second_owner, format!("{base}/")).await;
    let processes = browser_processes(profile.path());
    let directories: std::collections::HashSet<_> = processes
        .iter()
        .map(|(_, directory)| directory.clone())
        .collect();
    assert!(
        directories.len() >= 2,
        "owners share a browser process: {directories:?}"
    );
    let victim = directories
        .into_iter()
        .next()
        .expect("browser profile directory");
    let pids: Vec<u32> = processes
        .iter()
        .filter(|(_, directory)| directory == &victim)
        .map(|(pid, _)| *pid)
        .collect();
    assert!(!pids.is_empty());
    for pid in pids {
        Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .expect("kill");
    }
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(10))
        .expect("close deadline");
    let (survivor, survivor_state) = loop {
        let first_alive = client.subscribe(&first_owner, first.session_id()).is_ok();
        let second_alive = client.subscribe(&second_owner, second.session_id()).is_ok();
        if first_alive != second_alive {
            break if first_alive {
                (&first_owner, &first)
            } else {
                (&second_owner, &second)
            };
        }
        assert!(
            Instant::now() < deadline,
            "killing one owner closed both sessions"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let result = client
        .execute(
            survivor,
            BrowserRequest::new(BrowserAction::Snapshot { offset: 0 })
                .with_session(survivor_state.session_id().clone()),
            request_context(),
        )
        .await
        .expect("surviving owner");
    assert_eq!(result.state().session_id(), survivor_state.session_id());
    client
        .close_owner(&first_owner)
        .await
        .expect("close first owner");
    client
        .close_owner(&second_owner)
        .await
        .expect("close second owner");
    client.shutdown().await.expect("shutdown");
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(5))
        .expect("reap deadline");
    while !browser_processes(profile.path()).is_empty() {
        assert!(
            Instant::now() < deadline,
            "managed browser process left behind"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn popup_policy_installs_on_target_created() {
    let (base, requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let owner = TaskId::new();
    let state = open(&client, &owner, format!("{base}/popup-blocked")).await;
    let snapshot = snapshot_all(&client, &owner).await;
    let popup = reference(&snapshot, "Forbidden popup target");
    client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Click { reference: popup }),
            request_context(),
        )
        .await
        .expect("click popup");
    tokio::time::sleep(Duration::from_secs(2)).await;
    {
        let requests = requests.lock().expect("requests");
        assert!(
            !requests.iter().any(|path| path.contains("/forbidden")),
            "popup policy did not apply to the delayed navigation"
        );
    }
    let result = client
        .execute(
            &owner,
            BrowserRequest::new(BrowserAction::Snapshot { offset: 0 })
                .with_session(state.session_id().clone()),
            request_context(),
        )
        .await
        .expect("source session");
    assert_eq!(result.state().status(), BrowserStatus::Running);
    client.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[ignore = "requires a local Chromium installation"]
async fn browser_process_limit_returns_busy() {
    let (base, _requests) = start_server().await;
    let profile = tempfile::tempdir().expect("profile");
    let client = BrowserClient::new(test_options(profile.path())).expect("client");
    let mut owners = Vec::new();
    for _ in 0..4 {
        let owner = TaskId::new();
        open(&client, &owner, format!("{base}/")).await;
        owners.push(owner);
    }
    let extra = TaskId::new();
    let error = client
        .execute(
            &extra,
            BrowserRequest::new(BrowserAction::Open {
                url: Some(format!("{base}/")),
            }),
            request_context(),
        )
        .await
        .expect_err("browser process limit");
    assert_eq!(error.kind(), ConnectorErrorCode::BrowserBusy);
    for owner in &owners {
        client.close_owner(owner).await.expect("close owner");
    }
    client.shutdown().await.expect("shutdown");
}

#[test]
fn missing_executable_returns_browser_missing_without_chromium() {
    let profile = tempfile::tempdir().expect("profile");
    let error = BrowserOptions::default()
        .with_profile_root(profile.path().to_path_buf())
        .expect("profile root")
        .with_executable_path(profile.path().join("nonexistent-chromium"))
        .expect_err("missing executable");
    assert_eq!(error.kind(), ConnectorErrorCode::BrowserMissing);
}
