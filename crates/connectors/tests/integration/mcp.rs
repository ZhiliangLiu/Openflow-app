use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use connectors::contracts::{ConnectorError, ConnectorErrorCode, RequestContext};
use connectors::mcp::{
    ApprovalDigest, McpClient, McpConnectConfig, McpContent, McpImportSkipReason, McpServerDraft,
    McpServerId, McpServerRecord, McpTransport,
};
use connectors::mcp_bundle::McpBundleTreeDigest;
use logging::Secret;
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, broadcast};
use types::CancellationToken;
use uuid::Uuid;

fn context(seconds: u64) -> RequestContext {
    RequestContext::new(
        Instant::now() + Duration::from_secs(seconds),
        CancellationToken::new(),
    )
}

fn cancelled_context(seconds: u64) -> (RequestContext, CancellationToken) {
    let token = CancellationToken::new();
    (
        RequestContext::new(Instant::now() + Duration::from_secs(seconds), token.clone()),
        token,
    )
}

fn error_kind<T>(result: Result<T, ConnectorError>) -> ConnectorErrorCode {
    match result {
        Ok(_) => panic!("operation should fail"),
        Err(error) => error.kind(),
    }
}

#[test]
fn json_import_is_validated_as_one_batch() {
    let source = br#"{
        "mcpServers": {
            "alpha": {"command": "/bin/echo", "args": ["one", "two"], "env": {"TOKEN": "value"}},
            "beta": {"type": "http", "url": "https://example.test/mcp"},
            "gamma": {"transport": "streamable-http", "url": "http://127.0.0.1:9/mcp", "headers": {"X-Test": "value"}, "disabled": true},
            "delta": {"id": "external-id", "url": "https://example.test/later"}
        }
    }"#;
    let outcome = McpServerDraft::parse_import(source).expect("valid import");
    assert!(outcome.skipped().is_empty());
    assert_eq!(outcome.drafts().len(), 4);
    let drafts = outcome.drafts();
    let alpha = drafts
        .iter()
        .find(|draft| draft.name() == "alpha")
        .expect("alpha draft");
    assert!(alpha.enabled());
    assert_eq!(alpha.transport().args(), ["one", "two"]);
    let beta = drafts
        .iter()
        .find(|draft| draft.name() == "beta")
        .expect("beta draft");
    assert_eq!(beta.transport().url(), Some("https://example.test/mcp"));
    let gamma = drafts
        .iter()
        .find(|draft| draft.name() == "gamma")
        .expect("gamma draft");
    assert!(!gamma.enabled());
    assert_eq!(gamma.transport().url(), Some("http://127.0.0.1:9/mcp"));
    let delta = drafts
        .iter()
        .find(|draft| draft.name() == "delta")
        .expect("delta draft");
    assert_eq!(delta.transport().url(), Some("https://example.test/later"));

    let array = br#"[{"name":"one","command":"/bin/echo"},{"name":"two","type":"streamable-http","url":"https://example.test/mcp"}]"#;
    let outcome = McpServerDraft::parse_import(array).expect("array import");
    let drafts = outcome.drafts();
    assert_eq!(drafts.len(), 2);
    assert_eq!(drafts[0].name(), "one");

    let single = br#"{"name":"single","command":"/bin/echo","args":["--flag"]}"#;
    let outcome = McpServerDraft::parse_import(single).expect("single import");
    let drafts = outcome.drafts();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].name(), "single");

    let sse = br#"{"name":"legacy","transport":"sse","url":"https://example.test/sse"}"#;
    let outcome = McpServerDraft::parse_import(sse).expect("sse is skipped");
    assert!(outcome.drafts().is_empty());
    assert_eq!(outcome.skipped().len(), 1);
    assert_eq!(outcome.skipped()[0].index(), 0);
    assert_eq!(outcome.skipped()[0].name(), Some("legacy"));
    assert_eq!(
        outcome.skipped()[0].reason(),
        McpImportSkipReason::UnsupportedTransport
    );

    let mixed = br#"[{"name":"legacy","type":"sse","url":"https://example.test/sse"},{"name":"kept","command":"/bin/echo"}]"#;
    let outcome = McpServerDraft::parse_import(mixed).expect("mixed import");
    assert_eq!(outcome.drafts().len(), 1);
    assert_eq!(outcome.drafts()[0].name(), "kept");
    assert_eq!(outcome.skipped().len(), 1);
    assert_eq!(outcome.skipped()[0].index(), 0);
    assert_eq!(outcome.skipped()[0].name(), Some("legacy"));

    let unknown = br#"{"name":"bad","command":"/bin/echo","surprise":true}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(unknown)),
        ConnectorErrorCode::InvalidRequest
    );

    let conflict = br#"{"name":"bad","type":"stdio","transport":"http","command":"/bin/echo","url":"https://example.test/mcp"}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(conflict)),
        ConnectorErrorCode::InvalidRequest
    );

    let conflicting_flags =
        br#"{"name":"bad","command":"/bin/echo","enabled":true,"disabled":true}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(conflicting_flags)),
        ConnectorErrorCode::InvalidRequest
    );

    let mixed = br#"{"name":"bad","command":"/bin/echo","url":"https://example.test/mcp"}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(mixed)),
        ConnectorErrorCode::InvalidRequest
    );

    let userinfo = br#"{"name":"bad","url":"https://user:pass@example.test/mcp"}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(userinfo)),
        ConnectorErrorCode::InvalidRequest
    );

    let fragment = br#"{"name":"bad","url":"https://example.test/mcp#fragment"}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(fragment)),
        ConnectorErrorCode::InvalidRequest
    );

    let non_http = br#"{"name":"bad","url":"ftp://example.test/mcp"}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(non_http)),
        ConnectorErrorCode::InvalidRequest
    );

    let nul = br#"{"name":"bad","command":"/bin/echo","args":["a\u0000b"]}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(nul)),
        ConnectorErrorCode::InvalidRequest
    );

    let env_name = br#"{"name":"bad","command":"/bin/echo","env":{"BAD=NAME":"value"}}"#;
    assert_eq!(
        error_kind(McpServerDraft::parse_import(env_name)),
        ConnectorErrorCode::InvalidRequest
    );

    let long_name = format!(
        "{{\"name\":\"{}\",\"command\":\"/bin/echo\"}}",
        "n".repeat(101)
    );
    assert_eq!(
        error_kind(McpServerDraft::parse_import(long_name.as_bytes())),
        ConnectorErrorCode::InvalidRequest
    );

    let mut many_args = Vec::new();
    for index in 0..257 {
        many_args.push(format!("\"a{index}\""));
    }
    let argument_source = format!(
        "{{\"name\":\"bad\",\"command\":\"/bin/echo\",\"args\":[{}]}}",
        many_args.join(",")
    );
    assert_eq!(
        error_kind(McpServerDraft::parse_import(argument_source.as_bytes())),
        ConnectorErrorCode::InvalidRequest
    );

    let servers: Map<String, Value> = (0..129)
        .map(|index| (format!("server-{index}"), json!({"command": "/bin/echo"})))
        .collect();
    let oversized_batch = serde_json::to_vec(&json!({"mcpServers": servers})).expect("json");
    assert_eq!(
        error_kind(McpServerDraft::parse_import(&oversized_batch)),
        ConnectorErrorCode::InvalidRequest
    );

    let oversized_document = vec![b' '; 1024 * 1024 + 1];
    assert_eq!(
        error_kind(McpServerDraft::parse_import(&oversized_document)),
        ConnectorErrorCode::TooLarge
    );

    let draft = alpha.clone();
    let id = McpServerId::new();
    let bundle_id = Uuid::new_v4();
    let record = McpServerRecord::new(id, draft.clone(), Some(bundle_id));
    let mut value = serde_json::to_value(&record).expect("record json");
    assert_eq!(value["transport"], "stdio");
    assert_eq!(value["id"], id.as_uuid().to_string());
    assert_eq!(value["bundle_id"], bundle_id.to_string());
    value["future_field"] = json!({"preserve": [1, 2, 3]});
    let restored: McpServerRecord = serde_json::from_value(value).expect("record round trip");
    assert_eq!(restored.id(), id);
    assert_eq!(restored.name(), draft.name());
    assert_eq!(restored.bundle_id(), Some(bundle_id));
    assert_eq!(
        restored.unknown().get("future_field"),
        Some(&json!({"preserve": [1, 2, 3]}))
    );
    assert_eq!(restored.transport(), draft.transport());
    let edited = restored
        .clone()
        .with_draft(McpServerDraft::new("renamed", restored.transport().clone()))
        .with_bundle_id(None);
    assert_eq!(edited.name(), "renamed");
    assert_eq!(edited.bundle_id(), None);
    assert_eq!(
        edited.unknown().get("future_field"),
        Some(&json!({"preserve": [1, 2, 3]}))
    );
}

#[test]
fn approval_digest_tracks_configuration() {
    let mut env = BTreeMap::new();
    env.insert("TOKEN".to_owned(), "first".to_owned());
    let transport = McpTransport::stdio("/bin/echo")
        .with_args(["one", "two"])
        .with_env(env)
        .with_cwd(PathBuf::from("/srv/work"));
    let record = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", transport.clone()),
        None,
    );
    let digest = record.approval_digest(None);
    assert_eq!(digest.to_hex().len(), 64);
    assert_eq!(
        ApprovalDigest::from_hex(&digest.to_hex()).expect("digest hex"),
        digest
    );
    let round_trip: ApprovalDigest =
        serde_json::from_value(serde_json::to_value(digest).expect("digest json"))
            .expect("digest round trip");
    assert_eq!(round_trip, digest);

    let renamed = record
        .clone()
        .with_draft(McpServerDraft::new("renamed", transport.clone()).with_enabled(false))
        .with_bundle_id(Some(Uuid::new_v4()));
    assert_eq!(renamed.approval_digest(None), digest);

    let changed_args = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", transport.clone().with_args(["one"])),
        None,
    );
    assert_ne!(changed_args.approval_digest(None), digest);

    let changed_command = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", McpTransport::stdio("/bin/true")),
        None,
    );
    assert_ne!(changed_command.approval_digest(None), digest);

    let mut renamed_env = BTreeMap::new();
    renamed_env.insert("REGION".to_owned(), "first".to_owned());
    let changed_env_name = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", transport.clone().with_env(renamed_env)),
        None,
    );
    assert_ne!(changed_env_name.approval_digest(None), digest);

    let mut changed_env_value = BTreeMap::new();
    changed_env_value.insert("TOKEN".to_owned(), "second".to_owned());
    let changed_env_value = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", transport.clone().with_env(changed_env_value)),
        None,
    );
    assert_ne!(changed_env_value.approval_digest(None), digest);

    let changed_cwd = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new(
            "service",
            transport.clone().with_cwd(PathBuf::from("/srv/other")),
        ),
        None,
    );
    assert_ne!(changed_cwd.approval_digest(None), digest);

    let mut headers = BTreeMap::new();
    headers.insert("X-API-Key".to_owned(), "first".to_owned());
    let http_transport =
        McpTransport::streamable_http("https://example.test/mcp").with_headers(headers);
    let http = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", http_transport.clone()),
        None,
    );
    let http_digest = http.approval_digest(None);
    let mut rotated = BTreeMap::new();
    rotated.insert("x-api-key".to_owned(), "second".to_owned());
    let rotated = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", http_transport.clone().with_headers(rotated)),
        None,
    );
    assert_eq!(rotated.approval_digest(None), http_digest);
    let mut extra_header = BTreeMap::new();
    extra_header.insert("X-API-Key".to_owned(), "first".to_owned());
    extra_header.insert("X-Trace".to_owned(), "on".to_owned());
    let extra_header = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new("service", http_transport.clone().with_headers(extra_header)),
        None,
    );
    assert_ne!(extra_header.approval_digest(None), http_digest);
    let changed_url = McpServerRecord::new(
        McpServerId::new(),
        McpServerDraft::new(
            "service",
            McpTransport::streamable_http("https://example.test/other"),
        ),
        None,
    );
    assert_ne!(changed_url.approval_digest(None), http_digest);

    let tree = McpBundleTreeDigest::from_sha256([7; 32]);
    let other_tree = McpBundleTreeDigest::from_sha256([8; 32]);
    assert_ne!(record.approval_digest(Some(&tree)), digest);
    assert_eq!(
        record.approval_digest(Some(&tree)),
        record.approval_digest(Some(&tree))
    );
    assert_ne!(
        record.approval_digest(Some(&tree)),
        record.approval_digest(Some(&other_tree))
    );
}

const HTTP_SESSION: &str = "session-test";
#[derive(Clone, Copy, PartialEq, Eq)]
enum HttpMode {
    Modern,
    Legacy,
}

#[derive(Clone)]
struct HttpServer {
    address: SocketAddr,
    state: Arc<HttpState>,
}

struct HttpState {
    mode: HttpMode,
    sse_replies: bool,
    requests: Mutex<Vec<RecordedRequest>>,
    notifications: broadcast::Sender<String>,
    subscribed: Notify,
    stream_open: Notify,
    tool_pages: Mutex<Vec<Vec<Value>>>,
    resource_pages: Mutex<Vec<Vec<Value>>>,
    template_pages: Mutex<Vec<Vec<Value>>>,
    prompt_pages: Mutex<Vec<Vec<Value>>>,
    infinite_tool_cursor: Mutex<bool>,
    duplicate_tool_cursor: Mutex<bool>,
    many_tools: Mutex<bool>,
    tool_only: Mutex<bool>,
    discover_delay_ms: Mutex<u64>,
}

#[derive(Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Value,
}

impl HttpServer {
    async fn start(mode: HttpMode, sse_replies: bool) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind fake http server");
        let address = listener.local_addr().expect("fake http address");
        let (notifications, _) = broadcast::channel(256);
        let state = Arc::new(HttpState {
            mode,
            sse_replies,
            requests: Mutex::new(Vec::new()),
            notifications,
            subscribed: Notify::new(),
            stream_open: Notify::new(),
            tool_pages: Mutex::new(vec![vec![
                json!({
                    "name": "echo",
                    "title": "Echo",
                    "description": "Echo text",
                    "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
                    "annotations": {"readOnlyHint": true}
                }),
                json!({
                    "name": "rich",
                    "title": "Rich",
                    "description": "Rich content",
                    "inputSchema": {"type": "object"}
                }),
                json!({
                    "name": "fail",
                    "inputSchema": {"type": "object"}
                }),
                json!({
                    "name": "structured",
                    "inputSchema": {"type": "object"}
                }),
                json!({
                    "name": "utf8",
                    "inputSchema": {"type": "object"}
                }),
                json!({
                    "name": "input",
                    "inputSchema": {"type": "object"}
                }),
                json!({
                    "name": "wait",
                    "inputSchema": {"type": "object"}
                }),
            ]]),
            resource_pages: Mutex::new(vec![vec![json!({
                "uri": "file:///resource.txt",
                "name": "resource",
                "title": "Resource",
                "description": "A resource",
                "mimeType": "text/plain",
                "size": 5
            })]]),
            template_pages: Mutex::new(vec![vec![json!({
                "uriTemplate": "file:///{path}",
                "name": "file",
                "title": "File",
                "description": "A file",
                "mimeType": "text/plain"
            })]]),
            prompt_pages: Mutex::new(vec![vec![json!({
                "name": "greet",
                "title": "Greet",
                "description": "Greeting prompt",
                "arguments": [{"name": "name", "description": "Name", "required": true}]
            })]]),
            infinite_tool_cursor: Mutex::new(false),
            duplicate_tool_cursor: Mutex::new(false),
            many_tools: Mutex::new(false),
            tool_only: Mutex::new(false),
            discover_delay_ms: Mutex::new(0),
        });
        let accept_state = Arc::clone(&state);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let state = Arc::clone(&accept_state);
                tokio::spawn(async move {
                    handle_connection(stream, state).await;
                });
            }
        });
        Self { address, state }
    }

    fn url(&self) -> String {
        format!("http://{}/mcp", self.address)
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.state.requests.lock().expect("requests lock").clone()
    }

    fn count(&self, method: &str) -> usize {
        self.requests()
            .into_iter()
            .filter(|request| request.body.get("method").and_then(Value::as_str) == Some(method))
            .count()
    }

    async fn wait_subscribed(&self) {
        tokio::time::timeout(Duration::from_secs(5), self.state.subscribed.notified())
            .await
            .expect("subscription acknowledged");
    }

    async fn wait_stream_open(&self) {
        tokio::time::timeout(Duration::from_secs(5), self.state.stream_open.notified())
            .await
            .expect("legacy notification stream opened");
    }

    fn notify(&self, kind: &str) {
        self.state
            .notifications
            .send(kind.to_owned())
            .expect("notification receiver");
    }

    fn restrict_tools(&self) {
        *self.state.tool_only.lock().expect("tool only lock") = true;
    }

    fn with_many_tools(&self) {
        *self.state.many_tools.lock().expect("many tools lock") = true;
    }

    fn with_infinite_cursor(&self) {
        *self.state.infinite_tool_cursor.lock().expect("cursor lock") = true;
    }

    fn with_duplicate_cursor(&self) {
        *self
            .state
            .duplicate_tool_cursor
            .lock()
            .expect("cursor lock") = true;
    }

    fn with_discover_delay(&self, millis: u64) {
        *self.state.discover_delay_ms.lock().expect("delay lock") = millis;
    }

    fn set_tool_pages(&self, pages: Vec<Vec<Value>>) {
        *self.state.tool_pages.lock().expect("tool pages lock") = pages;
    }
}

async fn handle_connection(mut stream: TcpStream, state: Arc<HttpState>) {
    let mut buffer = Vec::new();
    loop {
        let request = match read_request(&mut stream, &mut buffer).await {
            Ok(Some(request)) => request,
            Ok(None) | Err(_) => break,
        };
        state
            .requests
            .lock()
            .expect("requests lock")
            .push(request.clone());
        let keep_open = match request.method.as_str() {
            "GET" => {
                serve_notification_stream(&mut stream, &state).await;
                false
            }
            "DELETE" => !write_empty(&mut stream, "204 No Content").await.is_err(),
            "POST" => handle_post(&mut stream, &state, &request).await,
            _ => write_empty(&mut stream, "405 Method Not Allowed")
                .await
                .is_ok(),
        };
        if !keep_open {
            break;
        }
    }
}

async fn handle_post(
    stream: &mut TcpStream,
    state: &Arc<HttpState>,
    request: &RecordedRequest,
) -> bool {
    let method = request
        .body
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if method == "subscriptions/listen" && state.mode == HttpMode::Modern {
        serve_subscription(stream, state, &request.body).await;
        return false;
    }
    if method == "notifications/initialized" {
        return write_with_session(stream, "202 Accepted", &state.mode, &[], &[])
            .await
            .is_ok();
    }
    if method == "server/discover" {
        let delay = *state.discover_delay_ms.lock().expect("delay lock");
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    }
    if method == "server/discover" && state.mode == HttpMode::Legacy {
        let error = json!({
            "jsonrpc": "2.0",
            "id": request.body.get("id").cloned().unwrap_or(Value::Null),
            "error": {"code": -32601, "message": "method not found"}
        });
        return write_json(stream, &error, &state.mode, false).await.is_ok();
    }
    let result = match method {
        "server/discover" => Some(discover_result(state)),
        "initialize" => Some(initialize_result(state)),
        "tools/list" => Some(list_tools(state, &request.body)),
        "resources/list" => Some(list_resources(state, &request.body)),
        "resources/templates/list" => Some(list_templates(state, &request.body)),
        "prompts/list" => Some(list_prompts(state, &request.body)),
        "tools/call" => Some(call_tool(state, &request.body).await),
        "resources/read" => Some(read_resource(&request.body)),
        "prompts/get" => Some(get_prompt()),
        _ => None,
    };
    let Some(result) = result else {
        let error = json!({
            "jsonrpc": "2.0",
            "id": request.body.get("id").cloned().unwrap_or(Value::Null),
            "error": {"code": -32601, "message": "method not found"}
        });
        return write_json(stream, &error, &state.mode, state.sse_replies)
            .await
            .is_ok();
    };
    let response = json!({
        "jsonrpc": "2.0",
        "id": request.body.get("id").cloned().unwrap_or(Value::Null),
        "result": result
    });
    if state.sse_replies {
        write_sse_json(stream, &response, &state.mode).await.is_ok()
    } else {
        write_json(stream, &response, &state.mode, false)
            .await
            .is_ok()
    }
}

fn capabilities(state: &HttpState) -> Value {
    if *state.tool_only.lock().expect("tool only lock") {
        return json!({"tools": {"listChanged": true}});
    }
    json!({
        "tools": {"listChanged": true},
        "resources": {"listChanged": true, "subscribe": false},
        "prompts": {"listChanged": true}
    })
}

fn discover_result(state: &HttpState) -> Value {
    json!({
        "resultType": "complete",
        "supportedVersions": ["2026-07-28"],
        "capabilities": capabilities(state),
        "ttlMs": 0,
        "cacheScope": "private",
        "_meta": {"io.modelcontextprotocol/serverInfo": {"name": "http-fake", "version": "1.0.0"}}
    })
}

fn initialize_result(state: &HttpState) -> Value {
    json!({
        "protocolVersion": "2025-11-25",
        "capabilities": capabilities(state),
        "serverInfo": {"name": "http-fake", "version": "1.0.0"}
    })
}

fn page_index(cursor: Option<&Value>) -> usize {
    cursor
        .and_then(Value::as_str)
        .and_then(|value| value.strip_prefix('p'))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
}

fn page_result(key: &str, pages: &[Vec<Value>], cursor: Option<&Value>, modern: bool) -> Value {
    let index = page_index(cursor).min(pages.len().saturating_sub(1));
    let items = pages.get(index).cloned().unwrap_or_default();
    let next = if index + 1 < pages.len() {
        Some(format!("p{}", index + 1))
    } else {
        None
    };
    let mut result = Map::new();
    result.insert(key.to_owned(), Value::Array(items));
    if let Some(next) = next {
        result.insert("nextCursor".to_owned(), Value::String(next));
    }
    if modern {
        result.insert(
            "resultType".to_owned(),
            Value::String("complete".to_owned()),
        );
    }
    Value::Object(result)
}

fn list_tools(state: &HttpState, body: &Value) -> Value {
    if *state.many_tools.lock().expect("many tools lock") {
        let tools: Vec<Value> = (0..=10_000)
            .map(
                |index| json!({"name": format!("tool-{index}"), "inputSchema": {"type": "object"}}),
            )
            .collect();
        return json!({
            "resultType": "complete",
            "tools": tools
        });
    }
    if *state.infinite_tool_cursor.lock().expect("cursor lock") {
        let next = body
            .pointer("/params/cursor")
            .and_then(Value::as_str)
            .map_or_else(|| "p0".to_owned(), |value| format!("{value}x"));
        return json!({
            "resultType": "complete",
            "tools": [],
            "nextCursor": next
        });
    }
    if *state.duplicate_tool_cursor.lock().expect("cursor lock") {
        return json!({
            "resultType": "complete",
            "tools": [],
            "nextCursor": "same"
        });
    }
    let pages = state.tool_pages.lock().expect("tool pages lock").clone();
    let cursor = body.pointer("/params/cursor");
    page_result("tools", &pages, cursor, state.mode == HttpMode::Modern)
}

fn list_resources(state: &HttpState, body: &Value) -> Value {
    let pages = state
        .resource_pages
        .lock()
        .expect("resource pages lock")
        .clone();
    let cursor = body.pointer("/params/cursor");
    page_result("resources", &pages, cursor, state.mode == HttpMode::Modern)
}

fn list_templates(state: &HttpState, body: &Value) -> Value {
    let pages = state
        .template_pages
        .lock()
        .expect("template pages lock")
        .clone();
    let cursor = body.pointer("/params/cursor");
    page_result(
        "resourceTemplates",
        &pages,
        cursor,
        state.mode == HttpMode::Modern,
    )
}

fn list_prompts(state: &HttpState, body: &Value) -> Value {
    let pages = state
        .prompt_pages
        .lock()
        .expect("prompt pages lock")
        .clone();
    let cursor = body.pointer("/params/cursor");
    page_result("prompts", &pages, cursor, state.mode == HttpMode::Modern)
}

async fn call_tool(_state: &HttpState, body: &Value) -> Value {
    let name = body
        .pointer("/params/name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match name {
        "echo" => json!({
            "resultType": "complete",
            "content": [{"type": "text", "text": "hello"}],
            "structuredContent": {"ok": true},
            "isError": false
        }),
        "rich" => json!({
            "resultType": "complete",
            "content": [
                {"type": "text", "text": "first"},
                {"type": "image", "data": "aGVsbG8=", "mimeType": "image/png"},
                {"type": "text", "text": "second"},
                {"type": "resource", "resource": {"uri": "file:///embedded.txt", "mimeType": "text/plain", "text": "embedded"}},
                {"type": "resource_link", "uri": "file:///linked.txt", "name": "linked", "mimeType": "text/plain", "description": "A link"}
            ],
            "structuredContent": {"x": 1}
        }),
        "fail" => json!({
            "resultType": "complete",
            "content": [{"type": "text", "text": "boom"}],
            "isError": true
        }),
        "structured" => json!({
            "resultType": "complete",
            "content": [],
            "structuredContent": {"answer": 42}
        }),
        "utf8" => json!({
            "resultType": "complete",
            "content": [{"type": "text", "text": "é".repeat(30_000)}]
        }),
        "input" => json!({
            "resultType": "input_required",
            "requestState": "opaque"
        }),
        "wait" => {
            tokio::time::sleep(Duration::from_secs(60)).await;
            json!({
                "resultType": "complete",
                "content": [{"type": "text", "text": "late"}]
            })
        }
        _ => json!({
            "resultType": "complete",
            "content": [{"type": "text", "text": "unknown"}]
        }),
    }
}

fn read_resource(body: &Value) -> Value {
    let uri = body
        .pointer("/params/uri")
        .and_then(Value::as_str)
        .unwrap_or_default();
    json!({
        "resultType": "complete",
        "contents": [
            {"uri": uri, "mimeType": "text/plain", "text": "resource text"},
            {"uri": format!("{uri}#blob"), "mimeType": "application/octet-stream", "blob": "aGVsbG8="}
        ]
    })
}

fn get_prompt() -> Value {
    json!({
        "resultType": "complete",
        "description": "Greeting",
        "messages": [
            {"role": "user", "content": {"type": "text", "text": "hello"}},
            {"role": "assistant", "content": {"type": "text", "text": "hi"}}
        ]
    })
}

async fn write_json(
    stream: &mut TcpStream,
    value: &Value,
    mode: &HttpMode,
    sse: bool,
) -> io::Result<()> {
    if sse {
        return write_sse_json(stream, value, mode).await;
    }
    let body = serde_json::to_vec(value).unwrap_or_default();
    write_with_session(
        stream,
        "200 OK",
        mode,
        &[("content-type", "application/json")],
        &body,
    )
    .await
}

async fn write_sse_json(stream: &mut TcpStream, value: &Value, mode: &HttpMode) -> io::Result<()> {
    let payload = serde_json::to_string(value).unwrap_or_default();
    let body = format!("data: {payload}\n\n");
    write_with_session(
        stream,
        "200 OK",
        mode,
        &[("content-type", "text/event-stream")],
        body.as_bytes(),
    )
    .await
}

async fn write_with_session(
    stream: &mut TcpStream,
    status: &str,
    mode: &HttpMode,
    headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    let mut response = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: keep-alive\r\n",
        body.len()
    );
    for (name, value) in headers {
        response.push_str(name);
        response.push_str(": ");
        response.push_str(value);
        response.push_str("\r\n");
    }
    if *mode == HttpMode::Legacy {
        response.push_str("mcp-session-id: ");
        response.push_str(HTTP_SESSION);
        response.push_str("\r\n");
    }
    response.push_str("\r\n");
    stream.write_all(response.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

async fn write_empty(stream: &mut TcpStream, status: &str) -> io::Result<()> {
    let response =
        format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: keep-alive\r\n\r\n");
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await
}

async fn write_chunk(stream: &mut TcpStream, value: &Value) -> io::Result<()> {
    let payload = serde_json::to_string(value).unwrap_or_default();
    let data = format!("data: {payload}\n\n");
    stream
        .write_all(format!("{:x}\r\n{}\r\n", data.len(), data).as_bytes())
        .await?;
    stream.flush().await
}

async fn serve_notification_stream(stream: &mut TcpStream, state: &Arc<HttpState>) {
    let headers = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: keep-alive\r\ntransfer-encoding: chunked\r\n\r\n";
    if stream.write_all(headers.as_bytes()).await.is_err() {
        return;
    }
    if stream.flush().await.is_err() {
        return;
    }
    let mut receiver = state.notifications.subscribe();
    state.stream_open.notify_one();
    loop {
        match receiver.recv().await {
            Ok(kind) => {
                let notification = match kind.as_str() {
                    "tools" => {
                        json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
                    }
                    "resources" => {
                        json!({"jsonrpc": "2.0", "method": "notifications/resources/list_changed"})
                    }
                    "prompts" => {
                        json!({"jsonrpc": "2.0", "method": "notifications/prompts/list_changed"})
                    }
                    _ => continue,
                };
                if write_chunk(stream, &notification).await.is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

async fn serve_subscription(stream: &mut TcpStream, state: &Arc<HttpState>, body: &Value) {
    let id = body.get("id").cloned().unwrap_or(Value::Null);
    let filter = body
        .pointer("/params/notifications")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let headers = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: keep-alive\r\ntransfer-encoding: chunked\r\n\r\n";
    if stream.write_all(headers.as_bytes()).await.is_err() {
        return;
    }
    if stream.flush().await.is_err() {
        return;
    }
    let acknowledgement = json!({
        "jsonrpc": "2.0",
        "method": "notifications/subscriptions/acknowledged",
        "params": {
            "notifications": filter,
            "_meta": {"io.modelcontextprotocol/subscriptionId": id}
        }
    });
    if write_chunk(stream, &acknowledgement).await.is_err() {
        return;
    }
    state.subscribed.notify_one();
    let mut receiver = state.notifications.subscribe();
    loop {
        match receiver.recv().await {
            Ok(kind) => {
                let method = match kind.as_str() {
                    "tools" => "notifications/tools/list_changed",
                    "resources" => "notifications/resources/list_changed",
                    "prompts" => "notifications/prompts/list_changed",
                    _ => continue,
                };
                let notification = json!({
                    "jsonrpc": "2.0",
                    "method": method,
                    "params": {"_meta": {"io.modelcontextprotocol/subscriptionId": id}}
                });
                if write_chunk(stream, &notification).await.is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

async fn read_request(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
) -> io::Result<Option<RecordedRequest>> {
    loop {
        if let Some(header_end) = find_header_end(buffer) {
            let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let mut lines = head.split("\r\n");
            let request_line = lines.next().unwrap_or_default();
            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap_or_default().to_owned();
            let path = parts.next().unwrap_or_default().to_owned();
            let mut headers = HashMap::new();
            for line in lines {
                if let Some((name, value)) = line.split_once(':') {
                    headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
                }
            }
            let content_length = headers
                .get("content-length")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            let total = header_end + 4 + content_length;
            while buffer.len() < total {
                let mut chunk = [0_u8; 8192];
                let read = stream.read(&mut chunk).await?;
                if read == 0 {
                    return Ok(None);
                }
                buffer.extend_from_slice(&chunk[..read]);
            }
            let body = buffer[header_end + 4..total].to_vec();
            buffer.drain(..total);
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            return Ok(Some(RecordedRequest {
                method,
                path,
                headers,
                body,
            }));
        }
        let mut chunk = [0_u8; 8192];
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn modern_config(server: McpServerId, transport: McpTransport) -> McpConnectConfig {
    McpConnectConfig::new(server, 1, transport)
}

#[tokio::test]
async fn streamable_http_negotiates_supported_versions() {
    let client = McpClient::new().expect("client");
    let modern = HttpServer::start(HttpMode::Modern, false).await;
    let server = McpServerId::new();
    let connection = client
        .connect(
            modern_config(server, McpTransport::streamable_http(modern.url())),
            &context(20),
        )
        .await
        .expect("modern connection");
    let tools = connection
        .list_tools(&context(20))
        .await
        .expect("modern tools");
    assert_eq!(tools.len(), 7);
    assert_eq!(modern.count("server/discover"), 1);
    assert_eq!(modern.count("initialize"), 0);
    let calls = connection
        .call_tool("echo", json!({"text": "hello"}), &context(20))
        .await
        .expect("modern call");
    assert_eq!(calls.text(), "hello");
    let requests = modern.requests();
    assert!(requests.iter().all(|request| request.path == "/mcp"));
    let tool_call = requests
        .iter()
        .find(|request| request.body.get("method").and_then(Value::as_str) == Some("tools/call"))
        .expect("tool call request");
    assert_eq!(
        tool_call.headers.get("mcp-method"),
        Some(&"tools/call".to_owned())
    );
    assert_eq!(tool_call.headers.get("mcp-name"), Some(&"echo".to_owned()));
    assert_eq!(
        tool_call.headers.get("mcp-protocol-version"),
        Some(&"2026-07-28".to_owned())
    );
    assert_eq!(modern.count("server/discover"), 1);
    assert_eq!(modern.count("initialize"), 0);
    client
        .disconnect(server, &context(5))
        .await
        .expect("disconnect modern");

    let legacy = HttpServer::start(HttpMode::Legacy, true).await;
    let server = McpServerId::new();
    let connection = client
        .connect(
            modern_config(server, McpTransport::streamable_http(legacy.url())),
            &context(20),
        )
        .await
        .expect("legacy connection");
    legacy.wait_stream_open().await;
    assert_eq!(legacy.count("initialize"), 1);
    assert_eq!(legacy.count("server/discover"), 1);
    let tools = connection
        .list_tools(&context(20))
        .await
        .expect("legacy tools");
    assert_eq!(tools.len(), 7);
    let calls = connection
        .call_tool("rich", json!({}), &context(20))
        .await
        .expect("legacy call");
    assert_eq!(calls.content().len(), 5);
    let requests = legacy.requests();
    let after_init: Vec<_> = requests
        .iter()
        .filter(|request| {
            !matches!(
                request.body.get("method").and_then(Value::as_str),
                Some("initialize") | Some("server/discover")
            )
        })
        .collect();
    assert!(after_init.iter().all(|request| {
        request.headers.get("mcp-session-id").map(String::as_str) == Some(HTTP_SESSION)
    }));
    client
        .disconnect(server, &context(5))
        .await
        .expect("disconnect legacy");

    let redirect = RedirectServer::start().await;
    let result = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(redirect.url()),
            ),
            &context(10),
        )
        .await;
    assert_eq!(error_kind(result), ConnectorErrorCode::ConnectionFailed);
    assert_eq!(redirect.requests(), 1);

    let loopback = HttpServer::start(HttpMode::Modern, false).await;
    let result = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(loopback.url()),
            ),
            &context(10),
        )
        .await;
    assert!(result.is_ok());
    client
        .disconnect(result.expect("loopback").server(), &context(5))
        .await
        .expect("disconnect loopback");

    let remote = McpTransport::streamable_http("http://192.0.2.1/mcp");
    let denied = client
        .connect(modern_config(McpServerId::new(), remote), &context(5))
        .await;
    assert_eq!(error_kind(denied), ConnectorErrorCode::PermissionDenied);

    for name in ["X-Api-Key", "Authorization", "Cookie"] {
        let mut sensitive_headers = BTreeMap::new();
        sensitive_headers.insert(name.to_owned(), "fake".to_owned());
        let remote =
            McpTransport::streamable_http("http://192.0.2.1/mcp").with_headers(sensitive_headers);
        let rejected = client
            .connect(
                modern_config(McpServerId::new(), remote).with_non_loopback_http_authorized(true),
                &context(5),
            )
            .await;
        assert_eq!(
            error_kind(rejected),
            ConnectorErrorCode::InvalidRequest,
            "{name}"
        );
    }

    let legacy = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(loopback.url()),
            )
            .with_secret_header("Authorization", Secret::new("Bearer legacy".to_owned()))
            .expect("legacy authorization"),
            &context(10),
        )
        .await;
    assert!(legacy.is_ok());
    client
        .disconnect(legacy.expect("legacy auth").server(), &context(5))
        .await
        .expect("disconnect legacy auth");

    let remote = McpTransport::streamable_http("http://192.0.2.1/mcp");
    let rejected = client
        .connect(
            modern_config(McpServerId::new(), remote)
                .with_non_loopback_http_authorized(true)
                .with_secret_header("Authorization", Secret::new("fake-token".to_owned()))
                .expect("secret header"),
            &context(5),
        )
        .await;
    assert_eq!(error_kind(rejected), ConnectorErrorCode::InvalidRequest);

    for forbidden in [
        "Mcp-Method",
        "Mcp-Name",
        "Mcp-Param-Value",
        "Host",
        "Content-Length",
        "Content-Type",
        "Accept",
        "Connection",
        "Transfer-Encoding",
    ] {
        let mut headers = BTreeMap::new();
        headers.insert(forbidden.to_owned(), "fake".to_owned());
        let transport = McpTransport::streamable_http(loopback.url()).with_headers(headers);
        let rejected = client
            .connect(modern_config(McpServerId::new(), transport), &context(5))
            .await;
        assert_eq!(
            error_kind(rejected),
            ConnectorErrorCode::InvalidRequest,
            "{forbidden}"
        );
    }

    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(loopback.url()),
            ),
            &context(20),
        )
        .await
        .expect("input connection");
    let unsupported = connection.call_tool("input", json!({}), &context(10)).await;
    assert_eq!(error_kind(unsupported), ConnectorErrorCode::Unsupported);
    assert_eq!(loopback.count("tools/call"), 1);
}

struct RedirectServer {
    address: SocketAddr,
    requests: Arc<Mutex<usize>>,
}

impl RedirectServer {
    async fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind redirect server");
        let address = listener.local_addr().expect("redirect address");
        let requests = Arc::new(Mutex::new(0));
        let counter = Arc::clone(&requests);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buffer = Vec::new();
                if read_request(&mut stream, &mut buffer)
                    .await
                    .ok()
                    .flatten()
                    .is_some()
                {
                    *counter.lock().expect("redirect count") += 1;
                }
                let response = "HTTP/1.1 307 Temporary Redirect\r\nlocation: /other\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                if stream.write_all(response.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        Self { address, requests }
    }

    fn url(&self) -> String {
        format!("http://{}/mcp", self.address)
    }

    fn requests(&self) -> usize {
        *self.requests.lock().expect("redirect count")
    }
}

async fn next_event(
    observation: &mut connectors::mcp::McpObservation,
    seconds: u64,
) -> connectors::mcp::McpEvent {
    tokio::time::timeout(
        Duration::from_secs(seconds),
        observation.next(&context(seconds)),
    )
    .await
    .expect("observation event")
    .expect("observation result")
    .expect("observation event present")
}

#[tokio::test]
async fn catalog_lists_tools_resources_and_prompts() {
    let client = McpClient::new().expect("client");
    let server = McpServerId::new();
    let legacy = HttpServer::start(HttpMode::Legacy, true).await;
    legacy.set_tool_pages(vec![
        vec![
            json!({"name": "alpha", "inputSchema": {"type": "object"}}),
            json!({"name": "beta", "inputSchema": {"type": "object"}}),
        ],
        vec![
            json!({"name": "beta", "inputSchema": {"type": "object"}}),
            json!({"name": "gamma", "inputSchema": {"type": "object"}}),
        ],
    ]);
    let connection = client
        .connect(
            modern_config(server, McpTransport::streamable_http(legacy.url())),
            &context(20),
        )
        .await
        .expect("catalog connection");
    let observation = connection.observe();
    assert_eq!(observation.status(), &connectors::mcp::McpStatus::Connected);

    let tools = connection
        .list_tools(&context(20))
        .await
        .expect("catalog tools");
    let names: Vec<&str> = tools.iter().map(|tool| tool.name()).collect();
    assert_eq!(names, ["alpha", "beta", "gamma"]);

    let resources = connection
        .list_resources(&context(20))
        .await
        .expect("catalog resources");
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0].uri(), "file:///resource.txt");
    assert_eq!(resources[0].mime_type(), Some("text/plain"));

    let templates = connection
        .list_resource_templates(&context(20))
        .await
        .expect("catalog templates");
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].uri_template(), "file:///{path}");

    let prompts = connection
        .list_prompts(&context(20))
        .await
        .expect("catalog prompts");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].arguments()[0].name(), "name");
    assert!(prompts[0].arguments()[0].required());

    let contents = connection
        .read_resource("file:///resource.txt", &context(20))
        .await
        .expect("resource read");
    assert_eq!(contents.len(), 2);
    assert_eq!(contents[0].text(), Some("resource text"));
    assert_eq!(contents[1].blob_base64(), Some("aGVsbG8="));

    let mut arguments = BTreeMap::new();
    arguments.insert("name".to_owned(), "world".to_owned());
    let prompt = connection
        .get_prompt("greet", arguments, &context(20))
        .await
        .expect("prompt read");
    assert_eq!(prompt.description(), Some("Greeting"));
    assert_eq!(prompt.messages().len(), 2);
    assert_eq!(prompt.messages()[0].role(), connectors::mcp::McpRole::User);

    legacy.wait_stream_open().await;
    let mut observation = connection.observe();
    legacy.notify("tools");
    match next_event(&mut observation, 5).await {
        connectors::mcp::McpEvent::CatalogInvalidated { category, revision } => {
            assert_eq!(category, connectors::mcp::McpCatalogCategory::Tools);
            assert_eq!(revision, 1);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    legacy.notify("resources");
    match next_event(&mut observation, 5).await {
        connectors::mcp::McpEvent::CatalogInvalidated { category, .. } => {
            assert_eq!(category, connectors::mcp::McpCatalogCategory::Resources);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    match next_event(&mut observation, 5).await {
        connectors::mcp::McpEvent::CatalogInvalidated { category, .. } => {
            assert_eq!(
                category,
                connectors::mcp::McpCatalogCategory::ResourceTemplates
            );
        }
        other => panic!("unexpected event: {other:?}"),
    }

    legacy.set_tool_pages(vec![vec![
        json!({"name": "fresh", "inputSchema": {"type": "object"}}),
    ]]);
    let tools = connection
        .list_tools(&context(20))
        .await
        .expect("reloaded tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name(), "fresh");

    let mut lagging = connection.observe();
    for _ in 0..80 {
        legacy.notify("tools");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        next_event(&mut lagging, 5).await,
        connectors::mcp::McpEvent::ResyncRequired
    );
    client
        .disconnect(server, &context(5))
        .await
        .expect("disconnect catalog");

    let tool_only = HttpServer::start(HttpMode::Modern, false).await;
    tool_only.restrict_tools();
    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(tool_only.url()),
            ),
            &context(20),
        )
        .await
        .expect("tool only connection");
    assert_eq!(
        error_kind(connection.list_resources(&context(10)).await),
        ConnectorErrorCode::Unsupported
    );
    assert_eq!(
        error_kind(connection.list_resource_templates(&context(10)).await),
        ConnectorErrorCode::Unsupported
    );
    assert_eq!(
        error_kind(connection.list_prompts(&context(10)).await),
        ConnectorErrorCode::Unsupported
    );
    assert_eq!(
        error_kind(connection.read_resource("file:///x", &context(10)).await),
        ConnectorErrorCode::Unsupported
    );
    assert_eq!(
        error_kind(
            connection
                .get_prompt("x", BTreeMap::new(), &context(10))
                .await
        ),
        ConnectorErrorCode::Unsupported
    );

    let cursor = HttpServer::start(HttpMode::Modern, false).await;
    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(cursor.url()),
            ),
            &context(20),
        )
        .await
        .expect("cursor connection");
    cursor.with_infinite_cursor();
    assert_eq!(
        error_kind(connection.list_tools(&context(20)).await),
        ConnectorErrorCode::TooLarge
    );

    let duplicate = HttpServer::start(HttpMode::Modern, false).await;
    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(duplicate.url()),
            ),
            &context(20),
        )
        .await
        .expect("duplicate connection");
    duplicate.with_duplicate_cursor();
    assert_eq!(
        error_kind(connection.list_tools(&context(20)).await),
        ConnectorErrorCode::ProtocolError
    );

    let many = HttpServer::start(HttpMode::Modern, false).await;
    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(many.url()),
            ),
            &context(20),
        )
        .await
        .expect("many connection");
    many.with_many_tools();
    assert_eq!(
        error_kind(connection.list_tools(&context(20)).await),
        ConnectorErrorCode::TooLarge
    );

    let modern = HttpServer::start(HttpMode::Modern, false).await;
    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(modern.url()),
            ),
            &context(20),
        )
        .await
        .expect("modern catalog connection");
    modern.wait_subscribed().await;
    assert_eq!(modern.count("subscriptions/listen"), 1);
    let mut observation = connection.observe();
    modern.notify("resources");
    let mut categories = Vec::new();
    categories.push(match next_event(&mut observation, 5).await {
        connectors::mcp::McpEvent::CatalogInvalidated { category, revision } => {
            assert_eq!(revision, 1);
            category
        }
        other => panic!("unexpected event: {other:?}"),
    });
    categories.push(match next_event(&mut observation, 5).await {
        connectors::mcp::McpEvent::CatalogInvalidated { category, .. } => category,
        other => panic!("unexpected event: {other:?}"),
    });
    assert_eq!(
        categories,
        [
            connectors::mcp::McpCatalogCategory::Resources,
            connectors::mcp::McpCatalogCategory::ResourceTemplates
        ]
    );
}

#[tokio::test]
async fn mcp_preserves_tool_results_and_reports_failures() {
    let client = McpClient::new().expect("client");
    let server = HttpServer::start(HttpMode::Modern, false).await;
    let connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(server.url()),
            ),
            &context(20),
        )
        .await
        .expect("tool result connection");

    let rich = connection
        .call_tool("rich", json!({}), &context(20))
        .await
        .expect("rich result");
    assert!(!rich.is_error());
    assert!(rich.error().is_none());
    assert_eq!(rich.content().len(), 5);
    match &rich.content()[0] {
        McpContent::Text { text } => assert_eq!(text, "first"),
        other => panic!("unexpected content: {other:?}"),
    }
    match &rich.content()[1] {
        McpContent::Image { mime_type, data } => {
            assert_eq!(mime_type, "image/png");
            assert_eq!(data, "aGVsbG8=");
        }
        other => panic!("unexpected content: {other:?}"),
    }
    assert!(rich.text().starts_with("firstsecond"));
    assert!(rich.text().contains("embedded"));
    assert!(rich.text().contains("linked"));
    assert_eq!(rich.omitted_bytes(), 0);
    assert_eq!(rich.structured_content(), Some(&json!({"x": 1})));

    let failure = connection
        .call_tool("fail", json!({}), &context(20))
        .await
        .expect("failure result");
    assert!(failure.is_error());
    assert_eq!(failure.text(), "boom");
    assert_eq!(
        failure.error().map(ConnectorError::kind),
        Some(ConnectorErrorCode::RemoteError)
    );
    assert_eq!(failure.content().len(), 1);

    let structured = connection
        .call_tool("structured", json!({}), &context(20))
        .await
        .expect("structured result");
    assert!(structured.content().is_empty());
    assert_eq!(structured.text(), "{\"answer\":42}");

    let utf8 = connection
        .call_tool("utf8", json!({}), &context(20))
        .await
        .expect("utf8 result");
    assert!(utf8.text().len() <= 50 * 1024);
    assert!(utf8.text().is_char_boundary(utf8.text().len()));
    assert!("é".repeat(30_000).starts_with(utf8.text()));
    assert!(utf8.omitted_bytes() > 0);
    assert_eq!(utf8.omitted_bytes(), (60_000 - utf8.text().len()) as u64);

    client
        .disconnect(connection.server(), &context(5))
        .await
        .expect("disconnect results");
}

#[tokio::test]
async fn connection_revision_prevents_stale_calls() {
    let client = McpClient::new().expect("client");
    let server = HttpServer::start(HttpMode::Modern, false).await;
    let id = McpServerId::new();
    let transport = McpTransport::streamable_http(server.url());
    let first = client
        .connect(
            McpConnectConfig::new(id, 1, transport.clone()),
            &context(20),
        )
        .await
        .expect("first connection");
    let second = client
        .connect(
            McpConnectConfig::new(id, 1, transport.clone()),
            &context(20),
        )
        .await
        .expect("shared connection");
    assert_eq!(server.count("server/discover"), 1);
    assert_eq!(
        first
            .list_tools(&context(10))
            .await
            .expect("first tools")
            .len(),
        7
    );
    assert_eq!(
        second
            .list_tools(&context(10))
            .await
            .expect("second tools")
            .len(),
        7
    );

    let rebuilt = client
        .connect(
            McpConnectConfig::new(id, 2, transport.clone()),
            &context(20),
        )
        .await
        .expect("revision connection");
    assert_eq!(
        error_kind(first.list_tools(&context(10)).await),
        ConnectorErrorCode::Conflict
    );
    assert_eq!(
        error_kind(second.list_tools(&context(10)).await),
        ConnectorErrorCode::Conflict
    );
    assert_eq!(
        rebuilt
            .list_tools(&context(10))
            .await
            .expect("new revision")
            .len(),
        7
    );
    let mut observation = rebuilt.observe();
    client
        .disconnect(id, &context(5))
        .await
        .expect("disconnect revision");
    match next_event(&mut observation, 5).await {
        connectors::mcp::McpEvent::StatusChanged(status) => {
            assert_eq!(status, connectors::mcp::McpStatus::Disabled);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(
        error_kind(rebuilt.list_tools(&context(10)).await),
        ConnectorErrorCode::Conflict
    );
    client
        .disconnect(id, &context(5))
        .await
        .expect("idempotent disconnect");

    let slow = HttpServer::start(HttpMode::Modern, false).await;
    slow.with_discover_delay(300);
    let slow_id = McpServerId::new();
    let slow_transport = McpTransport::streamable_http(slow.url());
    let (cancelled, token) = cancelled_context(10);
    let config = McpConnectConfig::new(slow_id, 1, slow_transport.clone());
    let future_a = client.connect(config.clone(), &cancelled);
    let uncancelled = context(10);
    let future_b = client.connect(config, &uncancelled);
    let cancellation = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        token.cancel();
    };
    let (result_a, result_b, _) = tokio::join!(future_a, future_b, cancellation);
    assert_eq!(error_kind(result_a), ConnectorErrorCode::Cancelled);
    let survivor = result_b.expect("uncancelled connection");
    assert_eq!(
        survivor
            .list_tools(&context(10))
            .await
            .expect("survivor tools")
            .len(),
        7
    );
    client
        .disconnect(slow_id, &context(5))
        .await
        .expect("disconnect survivor");

    let waiting = HttpServer::start(HttpMode::Modern, false).await;
    let waiting_id = McpServerId::new();
    let connection = client
        .connect(
            McpConnectConfig::new(waiting_id, 1, McpTransport::streamable_http(waiting.url())),
            &context(20),
        )
        .await
        .expect("wait connection");
    let (call_context, call_token) = cancelled_context(20);
    let call = connection.call_tool("wait", json!({}), &call_context);
    let cancellation = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        call_token.cancel();
    };
    let (result, _) = tokio::join!(call, cancellation);
    assert_eq!(error_kind(result), ConnectorErrorCode::McpResultUnknown);
    assert_eq!(waiting.count("tools/call"), 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(waiting.count("tools/call"), 1);
    client
        .disconnect(waiting_id, &context(5))
        .await
        .expect("disconnect unknown");

    let healthy = HttpServer::start(HttpMode::Legacy, false).await;
    let healthy_connection = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http(healthy.url()),
            ),
            &context(20),
        )
        .await
        .expect("healthy connection");
    let failed = client
        .connect(
            modern_config(
                McpServerId::new(),
                McpTransport::streamable_http("http://127.0.0.1:1/mcp"),
            ),
            &context(5),
        )
        .await;
    assert_eq!(error_kind(failed), ConnectorErrorCode::ConnectionFailed);
    assert_eq!(
        healthy_connection
            .list_tools(&context(10))
            .await
            .expect("healthy after failure")
            .len(),
        7
    );
}

#[tokio::test]
async fn test_connection_is_temporary() {
    let client = McpClient::new().expect("client");
    let server = HttpServer::start(HttpMode::Modern, false).await;
    let id = McpServerId::new();
    let config = McpConnectConfig::new(id, 1, McpTransport::streamable_http(server.url()));
    let report = client
        .test(config.clone(), &context(20))
        .await
        .expect("test report");
    assert_eq!(report.server_name(), Some("http-fake"));
    assert_eq!(report.tools().len(), 7);
    assert_eq!(server.count("server/discover"), 1);
    assert_eq!(server.count("initialize"), 0);
    let connection = client
        .connect(config, &context(20))
        .await
        .expect("published connection");
    assert_eq!(server.count("server/discover"), 2);
    assert_eq!(
        connection
            .list_tools(&context(10))
            .await
            .expect("published tools")
            .len(),
        7
    );
    client
        .disconnect(id, &context(5))
        .await
        .expect("disconnect test");

    let closing = McpClient::new().expect("closing client");
    let closing_server = HttpServer::start(HttpMode::Modern, false).await;
    let closing_id = McpServerId::new();
    let closing_connection = closing
        .connect(
            McpConnectConfig::new(
                closing_id,
                1,
                McpTransport::streamable_http(closing_server.url()),
            ),
            &context(20),
        )
        .await
        .expect("closing connection");
    closing.close(&context(5)).await.expect("close client");
    assert_eq!(
        error_kind(closing_connection.list_tools(&context(5)).await),
        ConnectorErrorCode::Conflict
    );
    closing.close(&context(5)).await.expect("idempotent close");
    let after_close = closing
        .connect(
            McpConnectConfig::new(
                closing_id,
                1,
                McpTransport::streamable_http(closing_server.url()),
            ),
            &context(5),
        )
        .await;
    assert_eq!(error_kind(after_close), ConnectorErrorCode::Conflict);
}

fn current_test_exe() -> String {
    std::env::current_exe()
        .expect("current test exe")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn stdio_server_mode() {
    let mode = match std::env::var("CONNECTORS_STDIO_SERVER") {
        Ok(value) => value,
        Err(_) => return,
    };
    if mode == "sleep" {
        std::thread::sleep(Duration::from_secs(300));
        std::process::exit(0);
    }
    if mode != "1" {
        return;
    }
    let server_kind =
        std::env::var("CONNECTORS_MCP_TEST_MODE").unwrap_or_else(|_| "stdio".to_owned());
    let mut sleep_child = if let Ok(pid_file) = std::env::var("CONNECTORS_MCP_TEST_PIDFILE")
        && !pid_file.is_empty()
    {
        let child = std::process::Command::new(current_test_exe())
            .args(["--exact", "mcp::stdio_server_mode", "--nocapture"])
            .env("CONNECTORS_STDIO_SERVER", "sleep")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn sleep child");
        std::fs::write(&pid_file, format!("{}\n", child.id())).expect("write pid file");
        Some(child)
    } else {
        None
    };
    if server_kind == "stdio" {
        for line_index in 0..128 {
            eprintln!(
                "stderr-line-{line_index:03} xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
            );
        }
    }
    let raw_args: Vec<String> = std::env::args().collect();
    let user_args: Vec<String> = raw_args
        .iter()
        .position(|arg| arg == "--nocapture")
        .map(|index| raw_args[index + 1..].to_vec())
        .unwrap_or_default();
    let mut args_text = String::new();
    for (index, argument) in user_args.iter().enumerate() {
        args_text.push_str(&format!(
            "ARG{}:{},",
            index + 1,
            hex::encode(argument.as_bytes())
        ));
    }
    let cwd = std::env::current_dir()
        .expect("current dir")
        .canonicalize()
        .expect("canonical cwd");
    let cwd_hex = hex::encode(cwd.to_string_lossy().as_bytes());
    let env_state = if std::env::var_os("OPENFLOW_MCP_TEST_ENV").is_some() {
        "set"
    } else {
        "unset"
    };
    let path_state = if std::env::var_os("PATH").is_some() {
        "set"
    } else {
        "unset"
    };
    let cargo_state = if std::env::var_os("CARGO_PKG_NAME").is_some() {
        "set"
    } else {
        "unset"
    };
    let ready_file = std::env::var("CONNECTORS_MCP_TEST_READY").ok();
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut line = String::new();
    loop {
        line.clear();
        let read = io::BufRead::read_line(&mut reader, &mut line).expect("read stdin");
        if read == 0 {
            break;
        }
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let response = match method {
            "server/discover" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "resultType": "complete",
                    "supportedVersions": ["2026-07-28"],
                    "capabilities": {"tools": {}},
                    "ttlMs": 0,
                    "cacheScope": "private"
                }
            })),
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {"tools": {}},
                    "serverInfo": {
                        "name": if server_kind == "close" { "close-fake" } else { "stdio-fake" },
                        "version": "1"
                    }
                }
            })),
            "notifications/initialized" => None,
            "tools/list" if server_kind == "stdio" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "resultType": "complete",
                    "tools": [
                        {"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}},
                        {"name": "wait", "inputSchema": {"type": "object"}}
                    ]
                }
            })),
            "tools/call" => {
                let tool_name = message
                    .get("params")
                    .and_then(|params| params.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if tool_name == "wait" {
                    if let Some(ready) = ready_file.as_deref()
                        && !ready.is_empty()
                    {
                        std::fs::write(ready, b"").expect("write ready file");
                    }
                    std::thread::sleep(Duration::from_secs(300));
                    None
                } else if server_kind == "stdio" {
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "resultType": "complete",
                            "content": [{
                                "type": "text",
                                "text": format!(
                                    "ARGS:{args_text}CWD:{cwd_hex} ENV:{env_state} PATH:{path_state} CARGO:{cargo_state}"
                                )
                            }],
                            "structuredContent": {"argc": user_args.len()}
                        }
                    }))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(payload) = response {
            use io::Write;
            writeln!(stdout, "{payload}").expect("write stdout");
            stdout.flush().expect("flush stdout");
        }
    }
    if let Some(child) = sleep_child.as_mut()
        && child.kill().is_ok()
        && child.wait().is_err()
    {}
    std::process::exit(0);
}

#[cfg(unix)]
fn decode_hex(value: &str) -> String {
    let bytes: Vec<u8> = value
        .as_bytes()
        .chunks(2)
        .filter_map(|chunk| {
            let chunk = std::str::from_utf8(chunk).ok()?;
            u8::from_str_radix(chunk, 16).ok()
        })
        .collect();
    String::from_utf8(bytes).expect("hex utf8")
}

#[cfg(unix)]
fn hex_value(text: &str, key: &str) -> String {
    let start = text.find(key).expect("hex key") + key.len();
    let rest = &text[start..];
    let end = rest.find([',', ' ']).unwrap_or(rest.len());
    rest[..end].to_owned()
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .arg("-0")
        .arg(pid.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(unix)]
#[tokio::test]
async fn stdio_uses_approved_argv_and_closes_process_tree() {
    let temporary = TempDir::new().expect("temp dir");
    let cwd = temporary.path().join("work");
    std::fs::create_dir(&cwd).expect("work dir");
    let pid_file = temporary.path().join("sleep.pid");
    let mut arguments = vec![
        "--exact".to_owned(),
        "mcp::stdio_server_mode".to_owned(),
        "--nocapture".to_owned(),
    ];
    arguments.extend([
        "space value".to_owned(),
        "quote\"value".to_owned(),
        "$HOME;echo nope".to_owned(),
        "中文".to_owned(),
    ]);
    let mut env = BTreeMap::new();
    env.insert("CONNECTORS_STDIO_SERVER".to_owned(), "1".to_owned());
    env.insert("CONNECTORS_MCP_TEST_MODE".to_owned(), "stdio".to_owned());
    env.insert("OPENFLOW_MCP_TEST_ENV".to_owned(), "configured".to_owned());
    env.insert(
        "CONNECTORS_MCP_TEST_PIDFILE".to_owned(),
        pid_file.to_string_lossy().into_owned(),
    );
    let transport = McpTransport::stdio(current_test_exe())
        .with_args(arguments)
        .with_env(env)
        .with_cwd(cwd.clone());
    let client = McpClient::new().expect("client");
    let server = McpServerId::new();
    let connection = client
        .connect(McpConnectConfig::new(server, 1, transport), &context(20))
        .await
        .expect("stdio connection");
    let tools = connection
        .list_tools(&context(10))
        .await
        .expect("stdio tools");
    assert_eq!(tools.len(), 2);
    let result = connection
        .call_tool("echo", json!({}), &context(10))
        .await
        .expect("stdio call");
    let text = result.text();
    assert!(text.contains("ENV:set"));
    assert!(text.contains("PATH:set"));
    assert!(text.contains("CARGO:unset"));
    assert_eq!(
        decode_hex(&hex_value(text, "ARG1:")),
        "space value",
        "{text}"
    );
    assert_eq!(decode_hex(&hex_value(text, "ARG2:")), "quote\"value");
    assert_eq!(decode_hex(&hex_value(text, "ARG3:")), "$HOME;echo nope");
    assert_eq!(decode_hex(&hex_value(text, "ARG4:")), "中文");
    let expected_cwd = cwd.canonicalize().expect("canonical cwd");
    assert_eq!(
        decode_hex(&hex_value(text, "CWD:")),
        expected_cwd.to_string_lossy()
    );

    let invalid_cwd = McpTransport::stdio(current_test_exe())
        .with_args(["--exact", "mcp::stdio_server_mode", "--nocapture"])
        .with_cwd(temporary.path().join("missing"));
    let invalid = client
        .connect(
            McpConnectConfig::new(McpServerId::new(), 1, invalid_cwd),
            &context(5),
        )
        .await;
    assert_eq!(error_kind(invalid), ConnectorErrorCode::ConnectionFailed);

    let (call_context, cancellation) = cancelled_context(20);
    let call = connection.call_tool("wait", json!({}), &call_context);
    let cancel = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancellation.cancel();
    };
    let (cancelled, _) = tokio::join!(call, cancel);
    assert_eq!(error_kind(cancelled), ConnectorErrorCode::McpResultUnknown);

    let pid: u32 = std::fs::read_to_string(&pid_file)
        .expect("pid file")
        .trim()
        .parse()
        .expect("pid");
    assert!(process_alive(pid));
    client
        .disconnect(server, &context(5))
        .await
        .expect("disconnect stdio");
    let mut alive = true;
    for _ in 0..40 {
        if !process_alive(pid) {
            alive = false;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive, "background process survived: {pid}");
    assert_eq!(
        error_kind(connection.list_tools(&context(5)).await),
        ConnectorErrorCode::Conflict
    );
}

#[cfg(unix)]
#[tokio::test]
async fn close_runs_connections_concurrently_within_deadline() {
    const CONNECTIONS: usize = 6;
    let temporary = TempDir::new().expect("temp dir");
    let client = McpClient::new().expect("client");
    let mut connections = Vec::new();
    let mut pid_files = Vec::new();
    let mut ready_files = Vec::new();
    for index in 0..CONNECTIONS {
        let pid_file = temporary.path().join(format!("close-{index}.pid"));
        let ready_file = temporary.path().join(format!("close-{index}.ready"));
        let mut env = BTreeMap::new();
        env.insert("CONNECTORS_STDIO_SERVER".to_owned(), "1".to_owned());
        env.insert("CONNECTORS_MCP_TEST_MODE".to_owned(), "close".to_owned());
        env.insert(
            "CONNECTORS_MCP_TEST_PIDFILE".to_owned(),
            pid_file.to_string_lossy().into_owned(),
        );
        env.insert(
            "CONNECTORS_MCP_TEST_READY".to_owned(),
            ready_file.to_string_lossy().into_owned(),
        );
        let transport = McpTransport::stdio(current_test_exe())
            .with_args(["--exact", "mcp::stdio_server_mode", "--nocapture"])
            .with_env(env);
        let connection = client
            .connect(
                McpConnectConfig::new(McpServerId::new(), 1, transport),
                &context(20),
            )
            .await
            .expect("close connection");
        connections.push(connection);
        pid_files.push(pid_file);
        ready_files.push(ready_file);
    }
    let mut calls = Vec::new();
    for connection in &connections {
        let connection = connection.clone();
        let call_context = context(20);
        calls.push(tokio::spawn(async move {
            connection
                .call_tool("wait", json!({"text": "small"}), &call_context)
                .await
        }));
    }
    for ready_file in &ready_files {
        let mut ready = false;
        for _ in 0..100 {
            if ready_file.exists() {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(ready, "fake server did not pause: {}", ready_file.display());
    }
    let payload = "x".repeat(1024 * 1024);
    for connection in &connections {
        let connection = connection.clone();
        let call_context = context(20);
        let arguments = json!({"text": payload.clone()});
        calls.push(tokio::spawn(async move {
            connection.call_tool("wait", arguments, &call_context).await
        }));
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(5), client.close(&context(2)))
        .await
        .expect("close within deadline")
        .expect("close result");
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_secs(1),
        "close skipped the deadline: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "close took {elapsed:?} for {CONNECTIONS} connections"
    );
    for pid_file in &pid_files {
        let pid: u32 = std::fs::read_to_string(pid_file)
            .expect("pid file")
            .trim()
            .parse()
            .expect("pid");
        let mut alive = true;
        for _ in 0..40 {
            if !process_alive(pid) {
                alive = false;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!alive, "background process survived close: {pid}");
    }
    for call in calls {
        let result = tokio::time::timeout(Duration::from_secs(5), call)
            .await
            .expect("call settled")
            .expect("call task");
        assert!(result.is_err());
    }
}

fn public_error_text(error: &ConnectorError) -> String {
    let mut text = format!("{error} {error:?}");
    let mut source = std::error::Error::source(error);
    while let Some(current) = source {
        text.push_str(&format!(" {current} {current:?}"));
        source = current.source();
    }
    text
}

#[tokio::test]
async fn diagnostics_do_not_expose_credentials() {
    let temporary = TempDir::new().expect("temp dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(temporary.path(), std::fs::Permissions::from_mode(0o700))
            .expect("log directory permissions");
    }
    let (handle, guard) = logging::init(
        logging::LogConfig::new(temporary.path(), "test")
            .with_filter("debug")
            .with_stderr(false),
    )
    .expect("logging");
    const URL_SECRET: &str = "url-query-marker-8f7a";
    const HEADER_SECRET: &str = "header-marker-2c91";
    const ARGUMENT_SECRET: &str = "argv-marker-5d3e";
    const CWD_SECRET: &str = "cwd-marker-77b1";

    let redirect = RedirectServer::start().await;
    let url = format!("http://{}/mcp?token={URL_SECRET}", redirect.address);
    let mut headers = BTreeMap::new();
    headers.insert("X-Credential".to_owned(), HEADER_SECRET.to_owned());
    let client = McpClient::new().expect("client");
    let config = McpConnectConfig::new(
        McpServerId::new(),
        7,
        McpTransport::streamable_http(url).with_headers(headers),
    )
    .with_secret_header("X-Credential", Secret::new(HEADER_SECRET.to_owned()))
    .expect("secret header");
    assert!(!format!("{config:?}").contains(HEADER_SECRET));
    let error = match client.connect(config, &context(10)).await {
        Ok(_) => panic!("redirect must fail"),
        Err(error) => error,
    };
    let text = public_error_text(&error);
    assert!(!text.contains(URL_SECRET), "{text}");
    assert!(!text.contains(HEADER_SECRET), "{text}");

    let cwd = temporary.path().join(CWD_SECRET);
    let transport = McpTransport::stdio(current_test_exe())
        .with_args([
            "--exact",
            "mcp::stdio_server_mode",
            "--nocapture",
            ARGUMENT_SECRET,
        ])
        .with_cwd(cwd);
    let error = match client
        .connect(
            McpConnectConfig::new(McpServerId::new(), 8, transport),
            &context(5),
        )
        .await
    {
        Ok(_) => panic!("missing cwd must fail"),
        Err(error) => error,
    };
    let text = public_error_text(&error);
    assert!(!text.contains(ARGUMENT_SECRET), "{text}");
    assert!(!text.contains(CWD_SECRET), "{text}");

    let outcome = handle.flush(Duration::from_secs(2));
    assert_ne!(outcome, logging::FlushOutcome::TimedOut);
    let page = handle
        .query(
            logging::LogQuery::new()
                .with_min_level(logging::Level::TRACE)
                .with_targets(["connectors"])
                .with_limit(1000),
        )
        .expect("log query");
    for record in page.records() {
        let mut text = format!("{} {:?}", record.message(), record.fields());
        for span in record.spans() {
            text.push_str(&format!(" {:?}", span.fields()));
        }
        for marker in [URL_SECRET, HEADER_SECRET, ARGUMENT_SECRET, CWD_SECRET] {
            assert!(!text.contains(marker), "{text}");
        }
    }
    drop(guard);
}
