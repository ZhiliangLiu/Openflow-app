use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent::{ExecutionMode, ToolError, ToolRequest, ToolScope, WorkspaceId};
use app::{
    App, AppConfig, AppHandle, ApprovalDecision, ConnectorSettingsChange, NewSemanticProject,
    PlatformPorts, ProjectLocation,
};
use connectors::BrowserSessionId;
#[cfg(unix)]
use connectors::McpServerId;
use logging::LogConfig;
use plugins::{
    CallContext, CallPurpose, PackageDigest, PermissionGrants, PermissionSet, PluginGeneration,
    PluginHttpMethod, PluginHttpRequest, PluginId,
};
#[cfg(unix)]
use serde_json::Value;
use serde_json::json;
use types::{CancellationToken, RunId};

#[cfg(unix)]
const SERVER_A: &str = "11111111-1111-4111-8111-111111111111";
#[cfg(unix)]
const SERVER_B: &str = "22222222-2222-4222-8222-222222222222";

#[cfg(unix)]
const FAKE_SERVER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | awk '{if (match($0, /"id":[0-9]+/)) print substr($0,RSTART+5,RLENGTH-5)}')
  method=$(printf '%s' "$line" | awk '{if (match($0, /"method":"[^"]*"/)) print substr($0,RSTART+10,RLENGTH-11)}')
  case "$method" in
    server/discover)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}},"ttlMs":0,"cacheScope":"private"}}\n' "$id"
      ;;
    initialize)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"tools-fake","version":"1"}}}\n' "$id"
      ;;
    notifications/initialized)
      ;;
    tools/list)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo","inputSchema":{"type":"object"}},{"name":"drop","description":"Drop","inputSchema":{"type":"object"}}]}}\n' "$id"
      ;;
    tools/call)
      case "$line" in
        *'"name":"drop"'*) exit 0 ;;
      esac
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"tool-ok"}],"structuredContent":{"ok":true}}}\n' "$id"
      ;;
  esac
done
"#;

#[cfg(unix)]
fn server_id(text: &str) -> McpServerId {
    McpServerId::from_uuid(uuid::Uuid::parse_str(text).expect("server id"))
}

#[cfg(unix)]
fn stdio_server(id: &str, name: &str, script: &Path, env: Value) -> Value {
    json!({
        "id": id,
        "name": name,
        "enabled": true,
        "transport": "stdio",
        "command": "/bin/sh",
        "args": [script],
        "env": env
    })
}

#[cfg(unix)]
fn failing_server(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "enabled": true,
        "transport": "stdio",
        "command": "/usr/bin/false",
        "args": [],
        "env": {}
    })
}

#[cfg(unix)]
fn config(servers: Vec<Value>) -> Value {
    json!({
        "version": 1,
        "mcp": {"servers": servers, "bundles": []}
    })
}

async fn start(root: &Path) -> (App, AppHandle, PathBuf) {
    let data = root.join("data");
    let installation = root.join("installation");
    fs::create_dir_all(&data).expect("data directory");
    fs::create_dir_all(&installation).expect("installation directory");
    let app = App::start(
        AppConfig::new(
            data.clone(),
            installation,
            LogConfig::new(root.join("logs"), "test").with_stderr(false),
        )
        .with_credential_store(Arc::new(common::MemoryCredentials::default()))
        .with_lock_directory(data.join("locks")),
        PlatformPorts::default(),
    )
    .await
    .expect("app start");
    let handle = app.handle();
    (app, handle, data)
}

async fn project_directory(handle: &AppHandle, root: &Path, name: &str) -> PathBuf {
    let directory = root.join(name);
    fs::create_dir(&directory).expect("project directory");
    handle
        .create_semantic_project(NewSemanticProject::new(directory.clone(), name))
        .await
        .expect("create semantic project");
    directory
}

#[cfg(unix)]
fn write_server_script(directory: &Path) -> PathBuf {
    let script = directory.join("mcp-server.sh");
    fs::write(&script, FAKE_SERVER).expect("server script");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).expect("script mode");
    script
}

fn error_code(error: &app::AppError) -> &str {
    error.code().as_str()
}

fn request() -> ToolRequest {
    ToolRequest::new(WorkspaceId::new(), RunId::new(), ToolScope::Main)
}

#[cfg(unix)]
async fn approve(handle: &AppHandle, server: McpServerId) {
    let pending = handle.connector_pending_approvals();
    let approval = pending
        .iter()
        .find(|approval| match approval.request() {
            app::ApprovalRequest::ProcessLaunch {
                server: requested, ..
            }
            | app::ApprovalRequest::NonLoopbackHttp {
                server: requested, ..
            } => *requested == server,
            _ => false,
        })
        .expect("server approval");
    handle
        .resolve_connector_approval(approval.id(), ApprovalDecision::Approve)
        .await
        .expect("approve server");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[cfg(unix)]
async fn registers_only_authorized_current_revision_tools() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let project = project_directory(&handle, root.path(), "project").await;
    handle
        .open_semantic_project(ProjectLocation::new(project))
        .await
        .expect("open project");
    let script = write_server_script(root.path());
    let initial = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![
                stdio_server(SERVER_A, "allowed", &script, json!({})),
                failing_server(SERVER_B, "broken"),
            ])),
        )
        .await
        .expect("apply settings");
    approve(&handle, server_id(SERVER_A)).await;
    let request = request();
    let cancel = CancellationToken::new();
    let tools = handle
        .connector_tool_set(request.clone(), cancel.clone())
        .await
        .expect("list tools");
    let definitions = tools.definitions();
    let names: Vec<String> = definitions.iter().map(|tool| tool.name.clone()).collect();
    let echo = names
        .iter()
        .find(|name| name.starts_with("mcp_echo_"))
        .expect("authorized echo tool")
        .clone();
    assert!(names.iter().any(|name| name == "web_search"));
    assert!(names.iter().any(|name| name == "web_fetch"));
    assert!(names.iter().any(|name| name == "browser"));
    assert_eq!(
        names.iter().filter(|name| name.starts_with("mcp_")).count(),
        2
    );
    let output = tools
        .call(&echo, json!({}), &cancel)
        .await
        .expect("authorized call");
    assert_eq!(output.text_content(), "tool-ok");

    let current = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            current.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "upsert_mcp_server",
                "server": stdio_server(SERVER_A, "allowed", &script, json!({"REVISION": "two"}))
            })),
        )
        .await
        .expect("change server");
    let error = tools
        .call(&echo, json!({}), &cancel)
        .await
        .expect_err("stale tool call");
    assert!(
        matches!(&error, ToolError::Failed(code) if code == "connectors.conflict"),
        "{error:?}"
    );
    handle
        .close_connector_clients()
        .await
        .expect("close connectors");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[cfg(unix)]
async fn projects_agent_results_without_credentials() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let project = project_directory(&handle, root.path(), "project").await;
    handle
        .open_semantic_project(ProjectLocation::new(project))
        .await
        .expect("open project");
    let script = write_server_script(root.path());
    let initial = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![stdio_server(
                SERVER_A,
                "allowed",
                &script,
                json!({"MCP_TOKEN": "super-secret-value"}),
            )])),
        )
        .await
        .expect("apply settings");
    approve(&handle, server_id(SERVER_A)).await;
    let request = request();
    let cancel = CancellationToken::new();
    let tools = handle
        .connector_tool_set(request.clone(), cancel.clone())
        .await
        .expect("list tools");
    let definitions = tools.definitions();
    for spec in &definitions {
        let serialized = serde_json::to_string(&json!({
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.parameters,
            "guidelines": spec.prompt_guidelines,
        }))
        .expect("tool spec");
        assert!(!serialized.contains("super-secret-value"));
    }
    let echo = definitions
        .iter()
        .find(|tool| tool.name.starts_with("mcp_echo_"))
        .expect("echo tool")
        .name
        .clone();
    let output = tools
        .call(&echo, json!({}), &cancel)
        .await
        .expect("tool call");
    assert_eq!(output.text_content(), "tool-ok");
    assert!(
        !serde_json::to_string(&output.details)
            .expect("details")
            .contains("super-secret-value")
    );
    handle
        .close_connector_clients()
        .await
        .expect("close connectors");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[cfg(unix)]
async fn stops_tool_dispatch_on_unknown_remote_result() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let project = project_directory(&handle, root.path(), "project").await;
    handle
        .open_semantic_project(ProjectLocation::new(project))
        .await
        .expect("open project");
    let script = write_server_script(root.path());
    let initial = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(config(vec![stdio_server(
                SERVER_A,
                "allowed",
                &script,
                json!({}),
            )])),
        )
        .await
        .expect("apply settings");
    approve(&handle, server_id(SERVER_A)).await;
    let request = request();
    let cancel = CancellationToken::new();
    let tools = handle
        .connector_tool_set(request.clone(), cancel.clone())
        .await
        .expect("list tools");
    let definitions = tools.definitions();
    let drop = definitions
        .iter()
        .find(|tool| tool.name.starts_with("mcp_drop_"))
        .expect("drop tool")
        .name
        .clone();
    let echo = definitions
        .iter()
        .find(|tool| tool.name.starts_with("mcp_echo_"))
        .expect("echo tool")
        .name
        .clone();
    let error = tools
        .call(&drop, json!({}), &cancel)
        .await
        .expect_err("unknown remote result");
    assert!(matches!(&error, ToolError::ResultUnknown(_)), "{error:?}");
    let error = tools
        .call(&echo, json!({}), &cancel)
        .await
        .expect_err("dispatch is stopped");
    assert!(
        matches!(&error, ToolError::Failed(code) if code == "agent.tool_result_unknown"),
        "{error:?}"
    );
    handle
        .close_connector_clients()
        .await
        .expect("close connectors");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closes_project_scoped_browser_on_switch() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, data) = start(root.path()).await;
    let first = project_directory(&handle, root.path(), "first").await;
    let second = project_directory(&handle, root.path(), "second").await;
    handle
        .open_semantic_project(ProjectLocation::new(first))
        .await
        .expect("open first project");
    let error = handle
        .watch_connector_browser(BrowserSessionId::new())
        .await
        .err()
        .expect("unknown browser session");
    assert_eq!(error_code(&error), "connectors.browser_session_unavailable");
    let first_profiles = browser_profiles(&data);
    assert_eq!(first_profiles.len(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&first_profiles[0])
            .expect("profile metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }
    handle
        .open_semantic_project(ProjectLocation::new(second))
        .await
        .expect("open second project");
    let error = handle
        .watch_connector_browser(BrowserSessionId::new())
        .await
        .err()
        .expect("unknown browser session");
    assert_eq!(error_code(&error), "connectors.browser_session_unavailable");
    let switch_deadline = Instant::now() + Duration::from_secs(5);
    while first_profiles[0].exists() && Instant::now() < switch_deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!first_profiles[0].exists());
    let second_profiles = browser_profiles(&data);
    assert_eq!(second_profiles.len(), 1);
    assert_ne!(second_profiles[0], first_profiles[0]);
    handle
        .close_connector_browser()
        .await
        .expect("close browser");
    assert!(browser_profiles(&data).is_empty());
    app.shutdown().await.expect("shutdown");
}

fn browser_profiles(data: &Path) -> Vec<PathBuf> {
    let directory = data.join("tmp");
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()
                .filter(|name| name.starts_with("connector-browser-"))
                .map(|_| entry.path())
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_web_fetch_when_search_credentials_are_missing() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let project = project_directory(&handle, root.path(), "project").await;
    handle
        .open_semantic_project(ProjectLocation::new(project))
        .await
        .expect("open project");
    let initial = handle.connector_settings().await.expect("settings");
    handle
        .apply_connector_settings(
            initial.revision().clone(),
            ConnectorSettingsChange::new(json!({
                "action": "replace_web_search",
                "web_search": {"provider": "deepseek", "deepseek_api_key": null}
            })),
        )
        .await
        .expect("replace search");
    let request = request();
    let tools = handle
        .connector_tool_set(request, CancellationToken::new())
        .await
        .expect("list tools");
    let definitions = tools.definitions();
    let names: Vec<String> = definitions.iter().map(|tool| tool.name.clone()).collect();
    assert!(names.iter().any(|name| name == "web_fetch"));
    assert!(!names.iter().any(|name| name == "web_search"));
    let browser = definitions
        .iter()
        .find(|tool| tool.name == "browser")
        .expect("browser tool");
    assert_eq!(browser.execution_mode, ExecutionMode::Sequential);
    handle
        .close_connector_clients()
        .await
        .expect("close connectors");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_http_restricted_to_granted_https_origins() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let deadline = Instant::now() + Duration::from_secs(5);
    let (allowed, declared) = plugin_http_permissions(&["https://allowed.example"]);

    let error = plugin_http_send(
        &handle,
        allowed.clone(),
        declared.clone(),
        PluginHttpRequest::new(PluginHttpMethod::Get, "https://disallowed.example/resource"),
        deadline,
        CancellationToken::new(),
    )
    .await
    .expect_err("ungranted origin rejected");
    assert_eq!(error_code(&error), "plugins.permission_denied");

    let (empty, empty_declared) = plugin_http_permissions(&[]);
    let error = plugin_http_send(
        &handle,
        empty,
        empty_declared,
        PluginHttpRequest::new(PluginHttpMethod::Get, "https://allowed.example/resource"),
        deadline,
        CancellationToken::new(),
    )
    .await
    .expect_err("empty grants rejected");
    assert_eq!(error_code(&error), "plugins.permission_denied");

    let (_, declared_without_origin) = plugin_http_permissions(&["https://other.example"]);
    let error = plugin_http_send(
        &handle,
        allowed.clone(),
        declared_without_origin,
        PluginHttpRequest::new(PluginHttpMethod::Get, "https://allowed.example/resource"),
        deadline,
        CancellationToken::new(),
    )
    .await
    .expect_err("origin outside manifest permissions rejected");
    assert_eq!(error_code(&error), "plugins.permission_denied");

    let error = plugin_http_send(
        &handle,
        allowed.clone(),
        declared.clone(),
        PluginHttpRequest::new(PluginHttpMethod::Get, "http://allowed.example/resource"),
        deadline,
        CancellationToken::new(),
    )
    .await
    .expect_err("http scheme rejected");
    assert_eq!(error_code(&error), "plugins.permission_denied");

    let error = plugin_http_send(
        &handle,
        allowed.clone(),
        declared.clone(),
        PluginHttpRequest::new(
            PluginHttpMethod::Get,
            "https://user:secret@allowed.example/resource",
        ),
        deadline,
        CancellationToken::new(),
    )
    .await
    .expect_err("userinfo rejected");
    assert_eq!(error_code(&error), "plugins.permission_denied");

    let (literal_live, literal_declared) = plugin_http_permissions(&[
        "https://127.0.0.1",
        "https://[::1]",
        "https://[::ffff:7f00:1]",
    ]);
    for literal in [
        "https://127.0.0.1/resource",
        "https://2130706433/resource",
        "https://0x7f.0.0.1/resource",
        "https://0177.0.0.1/resource",
        "https://[::1]/resource",
        "https://[::ffff:127.0.0.1]/resource",
    ] {
        let error = plugin_http_send(
            &handle,
            literal_live.clone(),
            literal_declared.clone(),
            PluginHttpRequest::new(PluginHttpMethod::Get, literal),
            deadline,
            CancellationToken::new(),
        )
        .await
        .expect_err("ip literal rejected");
        assert_eq!(
            error_code(&error),
            "plugins.permission_denied",
            "literal {literal}"
        );
    }

    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_http_rejects_loopback_resolved_address() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback listener");
    let port = listener.local_addr().expect("loopback address").port();
    let origin = format!("https://localhost:{port}");
    let (live, declared) = plugin_http_permissions(&[origin.as_str()]);
    let error = plugin_http_send(
        &handle,
        live,
        declared,
        PluginHttpRequest::new(PluginHttpMethod::Get, format!("{origin}/resource")),
        Instant::now() + Duration::from_secs(5),
        CancellationToken::new(),
    )
    .await
    .expect_err("loopback resolved address rejected");
    assert_eq!(error_code(&error), "plugins.permission_denied");
    assert!(
        tokio::time::timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "plugin http must not connect to the loopback listener"
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_http_deadline_and_cancellation_come_from_call_context() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let (live, declared) = plugin_http_permissions(&["https://localhost"]);

    let expired = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .expect("expired deadline");
    let error = plugin_http_send(
        &handle,
        live.clone(),
        declared.clone(),
        PluginHttpRequest::new(PluginHttpMethod::Get, "https://localhost/resource"),
        expired,
        CancellationToken::new(),
    )
    .await
    .expect_err("expired deadline rejected");
    assert_eq!(error_code(&error), "plugins.timeout");

    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let error = plugin_http_send(
        &handle,
        live,
        declared,
        PluginHttpRequest::new(PluginHttpMethod::Get, "https://localhost/resource"),
        Instant::now() + Duration::from_secs(5),
        cancellation,
    )
    .await
    .expect_err("cancelled call rejected");
    assert_eq!(error_code(&error), "plugins.cancelled");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_http_caps_request_body_and_bound_auth() {
    let root = tempfile::tempdir().expect("root");
    let (mut app, handle, _data) = start(root.path()).await;
    let (live, declared) = plugin_http_permissions(&["https://allowed.example"]);

    let oversized = plugin_http_send(
        &handle,
        live.clone(),
        declared.clone(),
        PluginHttpRequest::new(PluginHttpMethod::Post, "https://allowed.example/upload")
            .with_body(vec![0_u8; 2 * 1024 * 1024 + 1]),
        Instant::now() + Duration::from_secs(5),
        CancellationToken::new(),
    )
    .await
    .expect_err("oversized request body rejected");
    assert_eq!(error_code(&oversized), "plugins.resource_limit");

    let bound = plugin_http_send(
        &handle,
        live,
        declared,
        PluginHttpRequest::new(PluginHttpMethod::Get, "https://allowed.example/resource")
            .with_bound_auth(true),
        Instant::now() + Duration::from_secs(5),
        CancellationToken::new(),
    )
    .await
    .expect_err("bound auth unavailable");
    assert_eq!(error_code(&bound), "plugins.capability_unavailable");

    app.shutdown().await.expect("shutdown");
}

fn plugin_http_permissions(origins: &[&str]) -> (PermissionGrants, PermissionSet) {
    let origins: Vec<String> = origins.iter().map(|origin| (*origin).to_owned()).collect();
    (
        PermissionGrants::default().with_network_origins(origins.clone()),
        PermissionSet::default().with_network_origins(origins),
    )
}

async fn plugin_http_send(
    handle: &AppHandle,
    live_grants: PermissionGrants,
    declared_permissions: PermissionSet,
    request: PluginHttpRequest,
    deadline: Instant,
    cancellation: CancellationToken,
) -> Result<connectors::HttpResponse, app::AppError> {
    let context = CallContext::new(
        PluginId::parse("example.test").expect("plugin id"),
        PackageDigest::from_bytes(b"plugin-package"),
        PluginGeneration::new(1),
        CallPurpose::NodeAction,
        deadline,
        cancellation,
    );
    let call = AppHandle::plugin_http_call(&context, &live_grants, &declared_permissions, request);
    handle.plugin_http_request(call).await
}
