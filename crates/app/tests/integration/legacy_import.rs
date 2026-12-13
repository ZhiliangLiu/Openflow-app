use crate::common;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use app::{App, AppConfig, AppHandle, LegacyImportReport, PlatformPorts};
use logging::LogConfig;
use serde_json::{Value, json};

const ALPHA_SECRET: &str = "fixture-secret-alpha";
const BETA_SECRET: &str = "fixture-secret-beta";
const TEAM_SECRET: &str = "fixture-secret-team";
const OFFLINE_SECRET: &str = "fixture-secret-offline";
const INBOUND_SECRET: &str = "fixture-secret-inbound";
const SEARCH_SECRET: &str = "fixture-secret-search";
const TAVILY_SECRET: &str = "fixture-secret-tavily";

const SECRETS: [&str; 7] = [
    ALPHA_SECRET,
    BETA_SECRET,
    TEAM_SECRET,
    OFFLINE_SECRET,
    INBOUND_SECRET,
    SEARCH_SECRET,
    TAVILY_SECRET,
];

fn fixture() -> Value {
    serde_json::from_str(include_str!("../fixtures/legacy-connectors.json")).expect("fixture")
}

fn legacy_fixture(card_url: &str, offline_url: &str) -> Value {
    let mut value = fixture();
    value["remoteConnections"]["researchTeam"]["cardUrl"] = json!(card_url);
    value["remoteConnections"]["offlineTeam"]["cardUrl"] = json!(offline_url);
    value
}

fn write_settings(data: &Path, value: &Value) {
    fs::create_dir_all(data).expect("data directory");
    fs::write(
        data.join("settings.json"),
        serde_json::to_vec_pretty(value).expect("settings"),
    )
    .expect("settings file");
}

async fn start(root: &Path) -> (App, AppHandle, PathBuf, Arc<common::MemoryCredentials>) {
    let data = root.join("data");
    let installation = root.join("installation");
    fs::create_dir_all(&data).expect("data directory");
    fs::create_dir_all(&installation).expect("installation directory");
    let credentials = Arc::new(common::MemoryCredentials::default());
    let config = AppConfig::new(
        data.clone(),
        installation,
        LogConfig::new(root.join("logs"), "test").with_stderr(false),
    )
    .with_credential_store(credentials.clone());
    let app = App::start(config, PlatformPorts::default())
        .await
        .expect("app start");
    let handle = app.handle();
    (app, handle, data, credentials)
}

fn closed_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    port
}

fn card_server() -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = listener.local_addr().expect("address").port();
    let handle = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut request = [0u8; 4096];
        if stream.read(&mut request).is_err() {
            return;
        }
        let body = json!({
            "name": "Research Team",
            "description": "Fixture research team",
            "version": "1.0.0",
            "supportedInterfaces": [{
                "url": format!("http://127.0.0.1:{port}/a2a"),
                "protocolBinding": "JSONRPC",
                "protocolVersion": "1.0"
            }],
            "capabilities": {"streaming": false},
            "defaultInputModes": ["text/plain"],
            "defaultOutputModes": ["text/plain"],
            "skills": []
        })
        .to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream
            .write_all(response.as_bytes())
            .expect("card response");
    });
    (port, handle)
}

fn skip_code<'a>(report: &'a LegacyImportReport, name: &str) -> Option<&'a str> {
    report
        .skipped()
        .iter()
        .find(|skip| skip.name() == name)
        .map(|skip| skip.code())
}

fn contains_imported(report: &LegacyImportReport, name: &str) -> bool {
    report.imported().iter().any(|item| item == name)
}

fn assert_no_secrets_in_logs(root: &Path) {
    let directory = root.join("logs");
    let Ok(entries) = fs::read_dir(&directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        for secret in SECRETS {
            assert!(
                !bytes
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes()),
                "credential written to {}",
                path.display()
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn imports_legacy_settings_with_report() {
    let root = tempfile::tempdir().expect("root");
    let (port, server) = card_server();
    let card_url = format!("http://127.0.0.1:{port}/card");
    let offline_url = format!("http://127.0.0.1:{}/card", closed_port());
    let expected = legacy_fixture(&card_url, &offline_url);
    write_settings(&root.path().join("data"), &expected);
    let (mut app, handle, data, credentials) = start(root.path()).await;

    let report = handle
        .import_legacy_connector_settings()
        .await
        .expect("import");
    server.join().expect("card server");

    for name in [
        "alpha",
        "beta",
        "bundled",
        "researchTeam",
        "web_search",
        "web_fetch",
        "browser",
    ] {
        assert!(
            contains_imported(&report, name),
            "missing imported entry {name}"
        );
    }
    assert!(!contains_imported(&report, "gamma"));
    assert!(!contains_imported(&report, "offlineTeam"));
    assert_eq!(
        skip_code(&report, "gamma"),
        Some("legacy.unsupported_transport")
    );
    assert_eq!(
        skip_code(&report, "offlineTeam"),
        Some("legacy.card_unavailable")
    );
    assert_eq!(
        skip_code(&report, "a2a"),
        Some("legacy.inbound_not_imported")
    );

    let snapshot = handle.connector_settings().await.expect("settings");
    let servers = snapshot.settings()["mcp"]["servers"]
        .as_array()
        .expect("servers");
    assert_eq!(servers.len(), 3);
    for server in servers {
        assert_eq!(server["enabled"], json!(false));
        assert!(server.get("bundle_id").is_none());
    }
    assert_eq!(snapshot.settings()["mcp"]["bundles"], json!([]));
    for legacy_id in [
        "aaaaaaaa-1111-4111-8111-111111111111",
        "bbbbbbbb-2222-4222-8222-222222222222",
        "dddddddd-4444-4444-8444-444444444444",
    ] {
        assert!(
            !servers.iter().any(|server| server["id"] == legacy_id),
            "legacy id {legacy_id} was reused"
        );
    }
    let server_named = |name: &str| {
        servers
            .iter()
            .find(|server| server["name"] == name)
            .expect("server")
    };
    let alpha = server_named("alpha");
    assert_eq!(alpha["transport"], json!("stdio"));
    assert_eq!(alpha["command"], json!("/example/bin/alpha-mcp"));
    assert_eq!(
        alpha["args"],
        json!(["--config", "/example/config/alpha.json"])
    );
    assert_eq!(alpha["cwd"], json!("/example/workspace/alpha"));
    assert_eq!(alpha["env"]["ALPHA_TOKEN"], json!(true));
    let beta = server_named("beta");
    assert_eq!(beta["transport"], json!("streamable_http"));
    assert_eq!(beta["url"], json!("https://mcp.example/rpc"));
    assert_eq!(beta["headers"]["Authorization"], json!(true));
    let bundled = server_named("bundled");
    assert_eq!(bundled["transport"], json!("stdio"));
    assert_eq!(bundled["command"], json!("/example/bundles/bundled/server"));

    let teams = snapshot.settings()["a2a"]["remote_teams"]
        .as_object()
        .expect("teams");
    assert_eq!(teams.len(), 2);
    let research = teams.get("researchTeam").expect("research team");
    assert_eq!(research["enabled"], json!(true));
    assert_eq!(research["card"]["name"], json!("Research Team"));
    assert_eq!(research["card"]["version"], json!("1.0.0"));
    assert_eq!(research["token_configured"], json!(true));
    assert!(research.get("approved_service_origin").is_none());
    let offline = teams.get("offlineTeam").expect("offline team");
    assert_eq!(offline["enabled"], json!(false));
    assert_eq!(offline["card"]["version"], json!("0.5.0"));
    assert_eq!(offline["token_configured"], json!(true));

    let search = &snapshot.settings()["web_search"];
    assert_eq!(search["provider"], json!("deepseek"));
    assert_eq!(search["max_results"], json!(6));
    assert_eq!(search["timeout_ms"], json!(12000));
    assert_eq!(search["deepseek_configured"], json!(true));
    assert_eq!(search["tavily_configured"], json!(true));
    let fetch = &snapshot.settings()["web_fetch"];
    assert_eq!(fetch["max_chars"], json!(12000));
    assert_eq!(fetch["timeout_ms"], json!(9000));
    assert_eq!(fetch["network"], json!("direct"));
    assert_eq!(
        snapshot.settings()["browser"]["executable_path"],
        json!("/example/browser/chrome")
    );
    assert!(handle.connector_grants().expect("grants").is_empty());
    assert!(handle.connector_pending_approvals().is_empty());

    let projected = snapshot.settings().to_string();
    let mut reported = report.imported().to_vec();
    reported.extend(report.skipped().iter().map(|skip| skip.name().to_owned()));
    let reported = reported.join(" ");
    for secret in SECRETS {
        assert!(!projected.contains(secret));
        assert!(!reported.contains(secret));
    }

    let raw: Value =
        serde_json::from_slice(&fs::read(data.join("settings.json")).expect("settings"))
            .expect("settings json");
    for key in [
        "mcpServers",
        "mcpBundles",
        "remoteConnections",
        "a2a",
        "toolConfigs",
        "unrelated",
    ] {
        assert_eq!(raw[key], expected[key], "legacy key {key} changed");
    }
    assert_eq!(raw["connectors"]["future_connectors"], json!(["keep"]));
    assert_eq!(
        raw["connectors"]["mcp"]["future_section"],
        json!({"keep": true})
    );
    assert!(
        raw["connectors"]["legacy_import"]["completed_at_ms"]
            .as_i64()
            .is_some_and(|value| value > 0)
    );
    let deepseek = raw["connectors"]["web_search"]["deepseek_api_key"]
        .as_str()
        .expect("deepseek reference");
    assert!(deepseek.starts_with("keyring:v1:"));
    assert_ne!(deepseek, SEARCH_SECRET);
    let tavily = raw["connectors"]["web_search"]["tavily_api_key"]
        .as_str()
        .expect("tavily reference");
    assert!(tavily.starts_with("keyring:v1:"));
    assert_ne!(tavily, TAVILY_SECRET);
    let research_token = raw["connectors"]["a2a"]["remote_teams"]["researchTeam"]["token"]
        .as_str()
        .expect("research token reference");
    assert!(research_token.starts_with("keyring:v1:"));
    assert_ne!(research_token, TEAM_SECRET);
    let offline_token = raw["connectors"]["a2a"]["remote_teams"]["offlineTeam"]["token"]
        .as_str()
        .expect("offline token reference");
    assert!(offline_token.starts_with("keyring:v1:"));
    assert_ne!(offline_token, OFFLINE_SECRET);
    for secret in [
        ALPHA_SECRET,
        TEAM_SECRET,
        OFFLINE_SECRET,
        SEARCH_SECRET,
        TAVILY_SECRET,
    ] {
        assert!(credentials.contains_secret(secret), "missing {secret}");
    }
    assert!(
        credentials.contains_secret(&format!("Bearer {BETA_SECRET}")),
        "missing beta header credential"
    );
    let raw_servers = raw["connectors"]["mcp"]["servers"]
        .as_array()
        .expect("raw servers");
    let raw_beta = raw_servers
        .iter()
        .find(|server| server["name"] == "beta")
        .expect("raw beta");
    let beta_header = raw_beta["headers"]["Authorization"]
        .as_str()
        .expect("beta header reference");
    assert!(beta_header.starts_with("keyring:v1:"));
    assert_ne!(beta_header, "Bearer fixture-secret-beta");
    assert_eq!(raw["a2a"]["token"], json!(INBOUND_SECRET));
    assert_eq!(
        raw["mcpServers"][0]["env"]["ALPHA_TOKEN"],
        json!(ALPHA_SECRET)
    );

    app.shutdown().await.expect("shutdown");
    assert_no_secrets_in_logs(root.path());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_name_with_different_endpoints_imports_both_mcp_servers() {
    let root = tempfile::tempdir().expect("root");
    let mut value = fixture();
    value["mcpServers"] = json!([
        {
            "name": "same",
            "transport": "stdio",
            "enabled": true,
            "command": "/example/bin/one",
            "args": ["--one"],
            "cwd": "/example/one"
        },
        {
            "name": "same",
            "transport": "stdio",
            "enabled": true,
            "command": "/example/bin/two",
            "args": ["--two"],
            "cwd": "/example/two"
        }
    ]);
    value["mcpBundles"] = json!({});
    value["remoteConnections"] = json!({});
    value["a2a"] = json!({});
    write_settings(&root.path().join("data"), &value);
    let (mut app, handle, _data, _credentials) = start(root.path()).await;

    let report = handle
        .import_legacy_connector_settings()
        .await
        .expect("import");
    assert_eq!(
        report
            .imported()
            .iter()
            .filter(|name| name.as_str() == "same")
            .count(),
        2
    );
    let snapshot = handle.connector_settings().await.expect("settings");
    let servers = snapshot.settings()["mcp"]["servers"]
        .as_array()
        .expect("servers")
        .iter()
        .filter(|server| server["name"] == json!("same"))
        .collect::<Vec<_>>();
    assert_eq!(servers.len(), 2);
    let mut commands = servers
        .iter()
        .map(|server| server["command"].as_str().unwrap_or_default().to_owned())
        .collect::<Vec<_>>();
    commands.sort();
    assert_eq!(commands, ["/example/bin/one", "/example/bin/two"]);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_import_deduplicates_without_rewriting_settings() {
    let root = tempfile::tempdir().expect("root");
    let (port, server) = card_server();
    let card_url = format!("http://127.0.0.1:{port}/card");
    let offline_url = format!("http://127.0.0.1:{}/card", closed_port());
    write_settings(
        &root.path().join("data"),
        &legacy_fixture(&card_url, &offline_url),
    );
    let (mut app, handle, data, _credentials) = start(root.path()).await;

    handle
        .import_legacy_connector_settings()
        .await
        .expect("first import");
    server.join().expect("card server");
    let first = fs::read(data.join("settings.json")).expect("settings");

    let report = handle
        .import_legacy_connector_settings()
        .await
        .expect("second import");
    assert!(report.imported().is_empty());
    for name in [
        "alpha",
        "beta",
        "bundled",
        "researchTeam",
        "offlineTeam",
        "web_search",
        "web_fetch",
        "browser",
    ] {
        assert_eq!(
            skip_code(&report, name),
            Some("legacy.duplicate"),
            "missing duplicate report for {name}"
        );
    }
    assert_eq!(
        skip_code(&report, "gamma"),
        Some("legacy.unsupported_transport")
    );
    assert_eq!(
        skip_code(&report, "a2a"),
        Some("legacy.inbound_not_imported")
    );

    let second = fs::read(data.join("settings.json")).expect("settings");
    assert_eq!(first, second);

    let snapshot = handle.connector_settings().await.expect("settings");
    assert_eq!(
        snapshot.settings()["mcp"]["servers"]
            .as_array()
            .expect("servers")
            .len(),
        3
    );
    assert_eq!(
        snapshot.settings()["a2a"]["remote_teams"]
            .as_object()
            .expect("teams")
            .len(),
        2
    );
    app.shutdown().await.expect("shutdown");
    assert_no_secrets_in_logs(root.path());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skips_remote_team_with_invalid_token_without_aborting_import() {
    let root = tempfile::tempdir().expect("root");
    let (port, server) = card_server();
    let card_url = format!("http://127.0.0.1:{port}/card");
    let offline_url = format!("http://127.0.0.1:{}/card", closed_port());
    let mut settings = legacy_fixture(&card_url, &offline_url);
    settings["remoteConnections"]["badTokenTeam"] = json!({
        "name": "badTokenTeam",
        "cardUrl": card_url,
        "token": "invalid\ntoken",
        "enabled": true
    });
    write_settings(&root.path().join("data"), &settings);
    let (mut app, handle, _data, _credentials) = start(root.path()).await;

    let report = handle
        .import_legacy_connector_settings()
        .await
        .expect("import succeeds despite invalid remote team token");
    server.join().expect("card server");

    assert_eq!(
        skip_code(&report, "badTokenTeam"),
        Some("legacy.invalid_config")
    );
    assert!(contains_imported(&report, "researchTeam"));
    let snapshot = handle.connector_settings().await.expect("settings");
    let teams = snapshot.settings()["a2a"]["remote_teams"]
        .as_object()
        .expect("teams");
    assert!(!teams.contains_key("badTokenTeam"));
    assert!(teams.contains_key("researchTeam"));

    app.shutdown().await.expect("shutdown");
}
