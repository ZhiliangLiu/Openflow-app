use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use app::{
    App, AppConfig, AppHandle, ApprovalDecision, ApprovalRequest, ConnectorGrantScope,
    ConnectorOperation, ConnectorOperationResult, ConnectorSettingsChange,
    ConnectorSettingsRevision, NewSemanticProject, PendingApproval, PlatformPorts, ProjectLocation,
};
use connectors::{McpBundleRuntimeKind, McpBundleTreeDigest, McpServerId, McpServerRecord};
use logging::LogConfig;
use serde_json::{Value, json};
use workspace::SettingsStore;

const SERVER_A: &str = "11111111-1111-4111-8111-111111111111";
const SERVER_B: &str = "22222222-2222-4222-8222-222222222222";
const SERVER_C: &str = "33333333-3333-4333-8333-333333333333";
const BUNDLE: &str = "44444444-4444-4444-8444-444444444444";

fn server_id(text: &str) -> McpServerId {
    McpServerId::from_uuid(uuid::Uuid::parse_str(text).expect("server id"))
}

fn stdio_server(id: &str, name: &str, command: &str, args: &[&str]) -> Value {
    json!({
        "id": id,
        "name": name,
        "enabled": true,
        "transport": "stdio",
        "command": command,
        "args": args,
        "env": {}
    })
}

fn http_server(id: &str, name: &str, url: &str, headers: Value) -> Value {
    json!({
        "id": id,
        "name": name,
        "enabled": true,
        "transport": "streamable_http",
        "url": url,
        "headers": headers
    })
}

fn bundle_record(bundle_id: &str, server: &str, tree_digest: &str) -> Value {
    json!({
        "bundle_id": bundle_id,
        "server_id": server,
        "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "manifest_digest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "tree_digest": tree_digest,
        "directory": format!("connector-mcpb/{bundle_id}"),
        "directory_identity": "identity",
        "state": "available",
        "signature": "unsigned",
        "name": "bundle",
        "version": "1.0.0"
    })
}

fn config(servers: Vec<Value>, bundles: Vec<Value>) -> Value {
    json!({
        "version": 1,
        "mcp": {"servers": servers, "bundles": bundles}
    })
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

fn request_server(approval: &PendingApproval) -> Option<McpServerId> {
    match approval.request() {
        ApprovalRequest::ProcessLaunch { server, .. }
        | ApprovalRequest::NonLoopbackHttp { server, .. } => Some(*server),
        _ => None,
    }
}

fn request_digest(approval: &PendingApproval) -> Option<connectors::ApprovalDigest> {
    match approval.request() {
        ApprovalRequest::ProcessLaunch { digest, .. }
        | ApprovalRequest::NonLoopbackHttp { digest, .. } => Some(*digest),
        _ => None,
    }
}

fn error_code(error: &app::AppError) -> &str {
    error.code().as_str()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starts_offline_with_inert_legacy_settings() {
    let root = tempfile::tempdir().expect("root");
    let data = root.path().join("data");
    write_settings(
        &data,
        &json!({
            "settings": {"stores": {"openflow.projectList": {"project": null, "projectList": []}}},
            "mcpServers": {"legacy": {"command": "/bin/echo", "args": []}},
            "mcpBundles": {},
            "remoteConnections": [],
            "toolConfigs": {"webSearch": {"provider": "deepseek", "apiKey": "legacy-secret"}},
            "unrelated": {"keep": true}
        }),
    );
    let mut app = start(root.path()).await.0;
    let handle = app.handle();
    let snapshot = handle.connector_settings().await.expect("settings");
    assert_eq!(snapshot.settings()["mcp"]["servers"], json!([]));
    assert_eq!(snapshot.settings()["mcp"]["bundles"], json!([]));
    assert_eq!(snapshot.settings()["a2a"]["remote_teams"], json!({}));
    assert!(handle.connector_pending_approvals().is_empty());
    assert!(handle.connector_grants().expect("grants").is_empty());
    let raw = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors");
    assert!(raw.is_none());
    let disk = fs::read_to_string(data.join("settings.json")).expect("settings file");
    assert!(disk.contains("legacy-secret"));
    assert!(disk.contains("\"unrelated\""));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejects_stale_configuration_and_approval() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data, _credentials) = start(root.path()).await;
    let initial = handle.connector_settings().await.expect("settings");
    let first = config(
        vec![
            stdio_server(SERVER_A, "alpha", "/bin/echo", &["one"]),
            stdio_server(SERVER_B, "beta", "/bin/echo", &["two"]),
        ],
        Vec::new(),
    );
    let error = handle
        .apply_connector_settings(
            ConnectorSettingsRevision::from_host("stale"),
            ConnectorSettingsChange::new(first.clone()),
        )
        .await
        .expect_err("stale revision");
    assert_eq!(error_code(&error), "app.conflict");
    assert_eq!(
        handle
            .connector_settings()
            .await
            .expect("settings")
            .revision(),
        initial.revision()
    );
    let applied = handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(first),
        )
        .await
        .expect("apply");
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 2);
    let old_alpha = pending
        .iter()
        .find(|approval| request_server(approval) == Some(server_id(SERVER_A)))
        .expect("alpha approval")
        .id()
        .clone();
    let beta = pending
        .iter()
        .find(|approval| request_server(approval) == Some(server_id(SERVER_B)))
        .expect("beta approval")
        .id()
        .clone();

    let changed = stdio_server(SERVER_A, "alpha", "/bin/echo", &["one", "changed"]);
    handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(json!({"action": "upsert_mcp_server", "server": changed})),
        )
        .await
        .expect("change alpha");
    let error = handle
        .resolve_connector_approval(&old_alpha, ApprovalDecision::Approve)
        .await
        .expect_err("superseded approval");
    assert_eq!(error_code(&error), "app.conflict");
    let error = handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "set_mcp_server_enabled",
                "server": SERVER_B,
                "enabled": true
            })),
        )
        .await
        .expect_err("stale configuration");
    assert_eq!(error_code(&error), "app.conflict");

    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 2);
    let alpha = pending
        .iter()
        .find(|approval| request_server(approval) == Some(server_id(SERVER_A)))
        .expect("new alpha approval")
        .id()
        .clone();
    handle
        .resolve_connector_approval(&alpha, ApprovalDecision::Deny)
        .await
        .expect("deny alpha");
    assert!(
        !handle
            .connector_server_authorized(&server_id(SERVER_A), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );
    handle
        .resolve_connector_approval(&beta, ApprovalDecision::Approve)
        .await
        .expect("approve beta");
    assert!(
        handle
            .connector_server_authorized(&server_id(SERVER_B), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );
    let error = handle
        .resolve_connector_approval(&beta, ApprovalDecision::Approve)
        .await
        .expect_err("duplicate approval");
    assert_eq!(error_code(&error), "app.approval_not_found");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_connector_save_keeps_existing_credentials() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data, credentials) = start(root.path()).await;
    let initial = handle.connector_settings().await.expect("settings");
    let mut server = stdio_server(SERVER_A, "alpha", "/bin/echo", &[]);
    server["env"] = json!({"TOKEN": "top-secret"});
    let applied = handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![server], Vec::new())),
        )
        .await
        .expect("apply");
    assert!(credentials.contains_secret("top-secret"));
    handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "replace_web_fetch",
                "web_fetch": {"max_chars": 5000}
            })),
        )
        .await
        .expect("unrelated settings change");
    let stale = handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(config(Vec::new(), Vec::new())),
        )
        .await
        .expect_err("stale revision");
    assert_eq!(error_code(&stale), "app.conflict");
    assert!(credentials.contains_secret("top-secret"));
    let current = handle.connector_settings().await.expect("settings");
    assert_eq!(
        current.settings()["mcp"]["servers"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_credential_write_keeps_settings_and_old_secret() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, data, credentials) = start(root.path()).await;
    let initial = handle.connector_settings().await.expect("settings");
    let mut server = stdio_server(SERVER_A, "alpha", "/bin/echo", &[]);
    server["env"] = json!({"TOKEN": "top-secret"});
    let applied = handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![server], Vec::new())),
        )
        .await
        .expect("apply");
    let reference = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors")
        .and_then(|connectors| {
            connectors
                .pointer("/mcp/servers/0/env/TOKEN")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .expect("secret reference");
    credentials.fail_sets();
    let mut updated = stdio_server(SERVER_A, "alpha", "/bin/echo", &[]);
    updated["env"] = json!({"TOKEN": "replacement-secret"});
    let error = handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(config(vec![updated], Vec::new())),
        )
        .await
        .expect_err("credential write failure");
    assert_eq!(error_code(&error), "app.credential_store_unavailable");
    let current = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors")
        .and_then(|connectors| {
            connectors
                .pointer("/mcp/servers/0/env/TOKEN")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .expect("secret reference");
    assert_eq!(current, reference);
    assert!(credentials.contains_secret("top-secret"));
    assert!(!credentials.contains_secret("replacement-secret"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_credential_change_restores_the_previous_secret() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, data, credentials) = start(root.path()).await;
    let initial = handle.connector_settings().await.expect("settings");
    let mut server = stdio_server(SERVER_A, "alpha", "/bin/echo", &[]);
    server["env"] = json!({"TOKEN": "top-secret"});
    let applied = handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![server], Vec::new())),
        )
        .await
        .expect("apply");
    let reference = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors")
        .and_then(|connectors| {
            connectors
                .pointer("/mcp/servers/0/env/TOKEN")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .expect("secret reference");
    handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "replace_web_fetch",
                "web_fetch": {"max_chars": 5000}
            })),
        )
        .await
        .expect("unrelated settings change");
    let mut stale_server = stdio_server(SERVER_A, "alpha", "/bin/echo", &[]);
    stale_server["env"] = json!({"TOKEN": "replacement-secret"});
    let error = handle
        .apply_connector_settings(
            applied.revision().clone(),
            ConnectorSettingsChange::new(config(vec![stale_server], Vec::new())),
        )
        .await
        .expect_err("stale revision");
    assert_eq!(error_code(&error), "app.conflict");
    assert!(credentials.contains_secret("top-secret"));
    assert!(!credentials.contains_secret("replacement-secret"));
    let current = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors")
        .and_then(|connectors| {
            connectors
                .pointer("/mcp/servers/0/env/TOKEN")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .expect("secret reference");
    assert_eq!(current, reference);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_switch_expires_connector_approvals() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data, _credentials) = start(root.path()).await;
    let project = root.path().join("project");
    fs::create_dir_all(&project).expect("project");
    handle
        .create_semantic_project(NewSemanticProject::new(project.clone(), "project"))
        .await
        .expect("create project");
    handle
        .open_semantic_project(ProjectLocation::new(project))
        .await
        .expect("open project");
    let snapshot = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            snapshot.revision().clone(),
            ConnectorSettingsChange::new(config(
                vec![stdio_server(SERVER_A, "alpha", "/bin/echo", &["one"])],
                Vec::new(),
            )),
        )
        .await
        .expect("apply");
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 1);
    let id = pending[0].id().clone();
    handle.close_project().await.expect("close project");
    assert!(handle.connector_pending_approvals().is_empty());
    let error = handle
        .resolve_connector_approval(&id, ApprovalDecision::Approve)
        .await
        .expect_err("expired approval");
    assert_eq!(error_code(&error), "app.conflict");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_queue_accepts_one_writer_per_revision() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data, _credentials) = start(root.path()).await;
    let snapshot = handle.connector_settings().await.expect("settings");
    let alpha = config(
        vec![stdio_server(SERVER_A, "alpha", "/bin/echo", &["one"])],
        Vec::new(),
    );
    let beta = config(
        vec![stdio_server(SERVER_B, "beta", "/bin/echo", &["two"])],
        Vec::new(),
    );
    let first = handle.apply_connector_settings(
        snapshot.revision().clone(),
        ConnectorSettingsChange::new(alpha),
    );
    let second = handle.apply_connector_settings(
        snapshot.revision().clone(),
        ConnectorSettingsChange::new(beta),
    );
    let (first, second) = tokio::join!(first, second);
    assert_eq!(usize::from(first.is_ok()) + usize::from(second.is_ok()), 1);
    for error in [first.as_ref().err(), second.as_ref().err()]
        .into_iter()
        .flatten()
    {
        assert_eq!(error_code(error), "app.conflict");
    }
    let snapshot = handle.connector_settings().await.expect("settings");
    assert_eq!(
        snapshot.settings()["mcp"]["servers"]
            .as_array()
            .expect("servers")
            .len(),
        1
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persists_grant_by_digest_and_invalidates_on_change() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, data, _credentials) = start(root.path()).await;
    let server = stdio_server(SERVER_A, "alpha", "/bin/echo", &["one"]);
    let initial = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![server.clone()], Vec::new())),
        )
        .await
        .expect("apply");
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 1);
    let record: McpServerRecord = serde_json::from_value(server.clone()).expect("record");
    let digest = request_digest(&pending[0]).expect("digest");
    assert_eq!(digest, record.approval_digest(None));
    handle
        .resolve_connector_approval(pending[0].id(), ApprovalDecision::Approve)
        .await
        .expect("approve");
    let grants = handle.connector_grants().expect("grants");
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].digest(), &digest);
    assert!(
        handle
            .connector_server_authorized(&server_id(SERVER_A), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );
    let persisted = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors")
        .expect("connectors");
    assert_eq!(
        persisted["grants"][0]["digest"],
        Value::String(digest.to_hex())
    );
    let snapshot = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            snapshot.revision().clone(),
            ConnectorSettingsChange::new(snapshot.settings().clone()),
        )
        .await
        .expect("snapshot round trip");
    assert_eq!(handle.connector_grants().expect("grants").len(), 1);

    let mut renamed = server.clone();
    renamed["name"] = json!("renamed");
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({"action": "upsert_mcp_server", "server": renamed})),
        )
        .await
        .expect("rename");
    assert!(
        handle
            .connector_server_authorized(&server_id(SERVER_A), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );
    assert!(handle.connector_pending_approvals().is_empty());

    let mut changed = server.clone();
    changed["args"] = json!(["two"]);
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({"action": "upsert_mcp_server", "server": changed})),
        )
        .await
        .expect("change command");
    assert!(
        !handle
            .connector_server_authorized(&server_id(SERVER_A), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 1);
    let replacement = request_digest(&pending[0]).expect("digest");
    assert_ne!(replacement, digest);
    handle
        .resolve_connector_approval(pending[0].id(), ApprovalDecision::Approve)
        .await
        .expect("approve replacement");
    let grants = handle.connector_grants().expect("grants");
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].digest(), &replacement);

    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(
                json!({"action": "remove_mcp_server", "server": SERVER_A}),
            ),
        )
        .await
        .expect("remove");
    assert!(handle.connector_grants().expect("grants").is_empty());

    let http = http_server(
        SERVER_C,
        "remote",
        "https://example.invalid/mcp",
        json!({"Authorization": "Bearer secret"}),
    );
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(config(vec![http.clone()], Vec::new())),
        )
        .await
        .expect("http apply");
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 1);
    assert!(matches!(
        pending[0].request(),
        ApprovalRequest::NonLoopbackHttp { .. }
    ));
    let record: McpServerRecord = serde_json::from_value(http.clone()).expect("http record");
    assert_eq!(
        request_digest(&pending[0]).expect("digest"),
        record.approval_digest(None)
    );
    handle
        .resolve_connector_approval(pending[0].id(), ApprovalDecision::Approve)
        .await
        .expect("approve http");
    assert!(
        handle
            .connector_server_authorized(&server_id(SERVER_C), ConnectorGrantScope::NonLoopbackHttp)
            .expect("authorized")
    );
    let mut rotated = http;
    rotated["headers"] = json!({"Authorization": "Bearer rotated"});
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({"action": "upsert_mcp_server", "server": rotated})),
        )
        .await
        .expect("rotate header");
    assert!(
        handle
            .connector_server_authorized(&server_id(SERVER_C), ConnectorGrantScope::NonLoopbackHttp)
            .expect("authorized")
    );
    assert!(handle.connector_pending_approvals().is_empty());
    let mut moved = rotated;
    moved["url"] = json!("https://other.invalid/mcp");
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({"action": "upsert_mcp_server", "server": moved})),
        )
        .await
        .expect("move endpoint");
    assert!(
        !handle
            .connector_server_authorized(&server_id(SERVER_C), ConnectorGrantScope::NonLoopbackHttp)
            .expect("authorized")
    );
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(
                json!({"action": "remove_mcp_server", "server": SERVER_C}),
            ),
        )
        .await
        .expect("remove http");
    assert!(handle.connector_grants().expect("grants").is_empty());

    let tree_digest = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    let bundle_server = json!({
        "id": SERVER_C,
        "bundle_id": BUNDLE,
        "name": "bundled",
        "enabled": true,
        "transport": "stdio",
        "command": "/bin/echo",
        "args": []
    });
    let bundle = bundle_record(BUNDLE, SERVER_C, tree_digest);
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(config(vec![bundle_server.clone()], vec![bundle.clone()])),
        )
        .await
        .expect("bundle apply");
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 1);
    let record: McpServerRecord =
        serde_json::from_value(bundle_server).expect("bundle server record");
    let tree = McpBundleTreeDigest::from_hex(tree_digest).expect("tree digest");
    let digest = request_digest(&pending[0]).expect("digest");
    assert_eq!(digest, record.approval_digest(Some(&tree)));
    handle
        .resolve_connector_approval(pending[0].id(), ApprovalDecision::Approve)
        .await
        .expect("approve bundle");
    assert!(
        handle
            .connector_server_authorized(&server_id(SERVER_C), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );

    let changed_tree = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "replace_mcp_bundles",
                "bundles": [bundle_record(BUNDLE, SERVER_C, changed_tree)]
            })),
        )
        .await
        .expect("replace bundle");
    assert!(
        !handle
            .connector_server_authorized(&server_id(SERVER_C), ConnectorGrantScope::ProcessLaunch)
            .expect("authorized")
    );
    let pending = handle.connector_pending_approvals();
    assert_eq!(pending.len(), 1);
    let tree = McpBundleTreeDigest::from_hex(changed_tree).expect("tree digest");
    assert_eq!(
        request_digest(&pending[0]).expect("digest"),
        record.approval_digest(Some(&tree))
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn round_trips_opaque_settings_without_connecting() {
    let root = tempfile::tempdir().expect("root");
    let data = root.path().join("data");
    write_settings(
        &data,
        &json!({
            "unrelated": {"keep": true},
            "mcpServers": {"legacy": {"command": "/bin/echo", "args": []}},
            "connectors": {
                "version": 1,
                "future_connectors": [1, 2],
                "mcp": {
                    "future_section": {"keep": true},
                    "servers": [{
                        "id": SERVER_A,
                        "name": "alpha",
                        "enabled": true,
                        "transport": "stdio",
                        "command": "/bin/echo",
                        "args": [],
                        "env": {"TOKEN": "token-value"},
                        "future_transport": 1,
                        "future_server": {"keep": true}
                    }],
                    "bundles": []
                },
                "a2a": {
                    "future_a2a": 2,
                    "remote_teams": {
                        "team": {
                            "card_url": "https://example.invalid/card",
                            "enabled": true,
                            "token": "a2a-secret",
                            "installed_at_ms": 1,
                            "card": {"name": "team", "description": "", "version": "1"},
                            "future_team": true
                        }
                    }
                },
                "browser": {"executable_path": null, "future_browser": {"keep": true}},
                "web_search": {
                    "provider": "deepseek",
                    "deepseek_api_key": "search-secret",
                    "max_results": 5,
                    "timeout_ms": 15000,
                    "future_search": 1
                },
                "web_fetch": {
                    "max_chars": 20000,
                    "timeout_ms": 12000,
                    "network": "system_proxy",
                    "future_fetch": 1
                },
                "grants": []
            }
        }),
    );
    let (mut app, handle, data, credentials) = start(root.path()).await;
    let snapshot = handle.connector_settings().await.expect("settings");
    let projected = snapshot.settings().to_string();
    assert!(!projected.contains("token-value"));
    assert!(!projected.contains("a2a-secret"));
    assert!(!projected.contains("search-secret"));
    assert!(projected.contains("future_server"));
    assert_eq!(
        snapshot.settings()["web_search"]["deepseek_configured"],
        json!(true)
    );
    assert_eq!(
        snapshot.settings()["a2a"]["remote_teams"]["team"]["token_configured"],
        json!(true)
    );
    assert!(handle.connector_pending_approvals().is_empty());
    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "replace_web_fetch",
                "web_fetch": {"max_chars": 5000}
            })),
        )
        .await
        .expect("apply web fetch");
    let raw = SettingsStore::open(&data)
        .await
        .expect("settings store")
        .get("connectors")
        .expect("connectors");
    assert_eq!(raw["future_connectors"], json!([1, 2]));
    assert_eq!(raw["mcp"]["future_section"], json!({"keep": true}));
    let mcp_env = raw["mcp"]["servers"][0]["env"]["TOKEN"]
        .as_str()
        .expect("mcp env reference");
    assert!(mcp_env.starts_with("keyring:v1:"));
    assert_ne!(mcp_env, "token-value");
    assert!(credentials.contains_secret("token-value"));
    assert_eq!(
        raw["mcp"]["servers"][0]["future_server"],
        json!({"keep": true})
    );
    let a2a_token = raw["a2a"]["remote_teams"]["team"]["token"]
        .as_str()
        .expect("a2a token reference");
    assert!(a2a_token.starts_with("keyring:v1:"));
    assert_ne!(a2a_token, "a2a-secret");
    assert!(credentials.contains_secret("a2a-secret"));
    let search_key = raw["web_search"]["deepseek_api_key"]
        .as_str()
        .expect("search key reference");
    assert!(search_key.starts_with("keyring:v1:"));
    assert_ne!(search_key, "search-secret");
    assert!(credentials.contains_secret("search-secret"));
    assert_eq!(raw["web_fetch"]["max_chars"], json!(5000));
    assert_eq!(raw["web_fetch"]["future_fetch"], json!(1));
    let settings = SettingsStore::open(&data).await.expect("settings store");
    assert_eq!(settings.get("unrelated"), Some(json!({"keep": true})));
    assert_eq!(
        settings.get("mcpServers"),
        Some(json!({"legacy": {"command": "/bin/echo", "args": []}}))
    );
    app.shutdown().await.expect("shutdown");
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xedb8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(archive.len()).expect("offset");
        let checksum = crc32(data);
        let size = u32::try_from(data.len()).expect("size");
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).expect("name len");

        archive.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        archive.extend_from_slice(&20_u16.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(&checksum.to_le_bytes());
        archive.extend_from_slice(&size.to_le_bytes());
        archive.extend_from_slice(&size.to_le_bytes());
        archive.extend_from_slice(&name_len.to_le_bytes());
        archive.extend_from_slice(&0_u16.to_le_bytes());
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&checksum.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let central_offset = u32::try_from(archive.len()).expect("central offset");
    let central_size = u32::try_from(central.len()).expect("central size");
    let count = u16::try_from(entries.len()).expect("entry count");
    archive.extend_from_slice(&central);
    archive.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    archive.extend_from_slice(&0_u16.to_le_bytes());
    archive.extend_from_slice(&0_u16.to_le_bytes());
    archive.extend_from_slice(&count.to_le_bytes());
    archive.extend_from_slice(&count.to_le_bytes());
    archive.extend_from_slice(&central_size.to_le_bytes());
    archive.extend_from_slice(&central_offset.to_le_bytes());
    archive.extend_from_slice(&0_u16.to_le_bytes());
    archive
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connector_operations_probe_runtime_and_install_remove_bundle() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, data, _credentials) = start(root.path()).await;

    let fake_node = root.path().join("fake-node");
    fs::write(
        &fake_node,
        "#!/bin/sh
echo v22.5.0
",
    )
    .expect("write fake node");
    fs::set_permissions(&fake_node, fs::Permissions::from_mode(0o755)).expect("chmod fake node");
    let probed = handle
        .start_connector_operation(ConnectorOperation::RuntimeProbe {
            kind: McpBundleRuntimeKind::Node,
            path: fake_node.clone(),
        })
        .expect("start probe")
        .result()
        .await
        .expect("probe result");
    match probed {
        ConnectorOperationResult::McpRuntime(runtime) => {
            assert_eq!(runtime.kind(), McpBundleRuntimeKind::Node);
            assert!(runtime.version().contains("22.5.0"));
        }
        _ => panic!("expected runtime probe result"),
    }

    let manifest = json!({
        "manifest_version": "0.3",
        "name": "synthetic-server",
        "display_name": "Synthetic Server",
        "version": "1.2.3",
        "description": "Synthetic MCPB package",
        "author": {"name": "Test Author"},
        "server": {
            "type": "binary",
            "entry_point": "bin/tool",
            "mcp_config": {
                "command": "${__dirname}/bin/tool",
                "args": [],
                "env": {}
            }
        }
    });
    let manifest_bytes = serde_json::to_vec(&manifest).expect("manifest bytes");
    let archive_bytes = stored_zip(&[
        ("manifest.json", &manifest_bytes),
        (
            "bin/tool",
            b"#!/bin/sh
exit 0
",
        ),
    ]);
    let bundle_path = root.path().join("synthetic.mcpb");
    fs::write(&bundle_path, &archive_bytes).expect("write bundle");

    let inspected = handle
        .start_connector_operation(ConnectorOperation::BundleInspect {
            path: bundle_path.clone(),
        })
        .expect("start inspect")
        .result()
        .await
        .expect("inspect result");
    let digest = match inspected {
        ConnectorOperationResult::McpBundlePreview(preview) => {
            assert_eq!(preview.name(), "synthetic-server");
            assert_eq!(preview.version(), "1.2.3");
            *preview.digest()
        }
        _ => panic!("expected bundle preview"),
    };

    let installed = handle
        .start_connector_operation(ConnectorOperation::BundleInstall { plan: digest })
        .expect("start install")
        .result()
        .await
        .expect("install result");
    let (bundle_id, bundle_directory) = match installed {
        ConnectorOperationResult::Settings(snapshot) => {
            let bundles = snapshot.settings()["mcp"]["bundles"]
                .as_array()
                .expect("bundles array");
            assert_eq!(bundles.len(), 1);
            let servers = snapshot.settings()["mcp"]["servers"]
                .as_array()
                .expect("servers array");
            assert_eq!(servers.len(), 1);
            let bundle_id = bundles[0]["bundle_id"]
                .as_str()
                .expect("bundle_id")
                .to_owned();
            let bundle_directory = bundles[0]["directory"]
                .as_str()
                .expect("directory")
                .to_owned();
            (bundle_id, bundle_directory)
        }
        _ => panic!("expected settings snapshot"),
    };
    assert!(data.join(&bundle_directory).is_dir());
    assert_eq!(handle.connector_pending_approvals().len(), 1);

    let removed = handle
        .start_connector_operation(ConnectorOperation::BundleRemove { bundle: bundle_id })
        .expect("start remove")
        .result()
        .await
        .expect("remove result");
    match removed {
        ConnectorOperationResult::Settings(snapshot) => {
            assert_eq!(snapshot.settings()["mcp"]["bundles"], json!([]));
            assert_eq!(snapshot.settings()["mcp"]["servers"], json!([]));
        }
        _ => panic!("expected settings snapshot"),
    }
    assert!(!data.join(&bundle_directory).exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connector_operations_mcp_test_and_a2a_card() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data, _credentials) = start(root.path()).await;

    let mcp_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("mcp listener");
    let mcp_addr = mcp_listener.local_addr().expect("mcp addr");
    let mcp_task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = mcp_listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 8192];
            let Ok(read) = socket.read(&mut buffer).await else {
                continue;
            };
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let body_text = request.split("\r\n\r\n").nth(1).unwrap_or("");
            let parsed: Value = serde_json::from_str(body_text).unwrap_or(Value::Null);
            let method = parsed.get("method").and_then(Value::as_str).unwrap_or("");
            let id = parsed.get("id").cloned().unwrap_or(json!(1));
            let (status, response_body) = match method {
                "initialize" => (
                    200,
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "2025-03-26",
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "loopback-mcp", "version": "1.0.0"}
                        }
                    })
                    .to_string(),
                ),
                "notifications/initialized" => (202, String::new()),
                "server/discover" => (
                    200,
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "resultType": "complete",
                            "supportedVersions": ["2026-07-28"],
                            "capabilities": {"tools": {}},
                            "ttlMs": 0,
                            "cacheScope": "private",
                            "_meta": {
                                "io.modelcontextprotocol/serverInfo": {
                                    "name": "loopback-mcp",
                                    "version": "1.0.0"
                                }
                            }
                        }
                    })
                    .to_string(),
                ),
                "tools/list" => (
                    200,
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "resultType": "complete",
                            "tools": [{
                                "name": "ping",
                                "description": "Ping tool",
                                "inputSchema": {"type": "object", "properties": {}}
                            }]
                        }
                    })
                    .to_string(),
                ),
                _ => (
                    200,
                    json!({"jsonrpc": "2.0", "id": id, "result": {}}).to_string(),
                ),
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{response_body}",
                response_body.len()
            );
            if socket.write_all(response.as_bytes()).await.is_err() {
                continue;
            }
            if socket.flush().await.is_err() {
                continue;
            }
        }
    });

    let a2a_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a2a listener");
    let a2a_addr = a2a_listener.local_addr().expect("a2a addr");
    let a2a_base = format!("http://{a2a_addr}");
    let a2a_interface = format!("{a2a_base}/a2a");
    let a2a_task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = a2a_listener.accept().await else {
                break;
            };
            let mut buffer = vec![0_u8; 8192];
            let Ok(read) = socket.read(&mut buffer).await else {
                continue;
            };
            let _ = read;
            let body = json!({
                "name": "Remote Card Team",
                "description": "Fetches card",
                "version": "2.0.0",
                "supportedInterfaces": [{
                    "url": a2a_interface,
                    "protocolBinding": "REST",
                    "protocolVersion": "1.0"
                }],
                "capabilities": {"streaming": false},
                "defaultInputModes": ["text/plain"],
                "defaultOutputModes": ["text/plain"],
                "skills": []
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            if socket.write_all(response.as_bytes()).await.is_err() {
                continue;
            }
            if socket.flush().await.is_err() {
                continue;
            }
        }
    });

    let initial = handle.connector_settings().await.expect("settings");
    let settings_payload = json!({
        "version": 1,
        "mcp": {
            "servers": [
                stdio_server(SERVER_A, "unapproved", "/bin/echo", &["hi"]),
                http_server(SERVER_B, "loopback", &format!("http://{mcp_addr}/mcp"), json!({}))
            ],
            "bundles": []
        },
        "a2a": {
            "remote_teams": {
                "demo": {
                    "card_url": format!("{a2a_base}/card"),
                    "enabled": true,
                    "installed_at_ms": 1,
                    "card": {
                        "name": "Cached",
                        "description": "Cached",
                        "version": "0.1.0"
                    }
                }
            }
        }
    });
    handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(settings_payload),
        )
        .await
        .expect("apply settings");

    let denied = handle
        .start_connector_operation(ConnectorOperation::McpTest {
            server: server_id(SERVER_A),
        })
        .expect("start unapproved test")
        .result()
        .await
        .err()
        .expect("unapproved stdio server rejected");
    assert_eq!(error_code(&denied), "connectors.permission_denied");

    let report = handle
        .start_connector_operation(ConnectorOperation::McpTest {
            server: server_id(SERVER_B),
        })
        .expect("start loopback mcp test")
        .result()
        .await
        .expect("loopback mcp test");
    match report {
        ConnectorOperationResult::McpTest(test_report) => {
            assert_eq!(test_report.server_name(), Some("loopback-mcp"));
            assert_eq!(test_report.tools().len(), 1);
            assert_eq!(test_report.tools()[0].name(), "ping");
        }
        _ => panic!("expected mcp test report"),
    }

    let card = handle
        .start_connector_operation(ConnectorOperation::A2aCard {
            team: "demo".to_owned(),
        })
        .expect("start a2a card")
        .result()
        .await
        .expect("a2a card");
    match card {
        ConnectorOperationResult::A2aCard(summary) => {
            assert_eq!(summary.name(), "Remote Card Team");
            assert_eq!(summary.version(), "2.0.0");
        }
        _ => panic!("expected a2a card summary"),
    }

    mcp_task.abort();
    a2a_task.abort();
    app.shutdown().await.expect("shutdown");
}
