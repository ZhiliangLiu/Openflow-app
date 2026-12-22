use crate::common;
use crate::semantic_generation_compile::FakeProvider;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{
    AgentCommand, AgentCommandResult, AgentMessage, AgentTurnKey, AppHandle, CreativeDefaults,
    FileRevision, ModelSelection, NewSemanticProject, PlatformPorts, ProjectLocation,
    ProjectPatch, ProjectTransaction, RunOptions, RunOutcome, SessionDelivery, SessionMessageRole,
    UserMessage, WorkspacePath,
};
#[cfg(target_os = "macos")]
use app::{ApprovalDecision, TaskState};
use providers::{InputRoleSpec, ModelParameterSchema, Protocol, ReferenceRole};
use serde_json::{Value, json};
use tempfile::TempDir;
use types::CancellationToken;

struct ScriptedResponse {
    chunks: Vec<String>,
}

impl ScriptedResponse {
    fn sse(chunks: Vec<String>) -> Self {
        Self { chunks }
    }
}

struct FakeProviderServer {
    base_url: String,
    request_count: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeProviderServer {
    fn start(responses: Vec<ScriptedResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
        let address = listener.local_addr().expect("local addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let request_count = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let queue_clone = Arc::clone(&queue);
        let count_clone = Arc::clone(&request_count);
        let requests_clone = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };
                let body = read_http_request(&mut stream);
                if agent::test_support::is_session_title_request_body(&body) {
                    drop(stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n"));
                    drop(stream.write_all(b"data: {\"id\":\"title\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"));
                    drop(stream.flush());
                    continue;
                }
                count_clone.fetch_add(1, Ordering::SeqCst);
                requests_clone
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .push(body);
                let next = queue_clone
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .pop_front();
                let Some(response) = next else {
                    drop(stream.write_all(
                        b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 2\r\n\r\n{}",
                    ));
                    continue;
                };
                std::thread::spawn(move || {
                    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
                    if stream.write_all(header.as_bytes()).is_err() {
                        return;
                    }
                    drop(stream.flush());
                    for chunk in response.chunks {
                        if stream.write_all(chunk.as_bytes()).is_err() {
                            return;
                        }
                        drop(stream.flush());
                    }
                    drop(stream.write_all(b"data: [DONE]\n\n"));
                    drop(stream.flush());
                });
            }
        });
        Self {
            base_url: format!("http://{address}/v1"),
            request_count,
            requests,
        }
    }

    fn count(&self) -> usize {
        self.request_count.load(Ordering::SeqCst)
    }

    fn recorded_requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    drop(stream.set_read_timeout(Some(Duration::from_secs(5))));
    let mut buffer = Vec::new();
    let mut temp = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    while let Ok(read) = stream.read(&mut temp) {
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&temp[..read]);
        if header_end.is_none()
            && let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n")
        {
            header_end = Some(position + 4);
            let headers = String::from_utf8_lossy(&buffer[..position]);
            for line in headers.lines() {
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                    && let Ok(length) = value.trim().parse::<usize>()
                {
                    content_length = length;
                }
            }
        }
        if let Some(end) = header_end
            && buffer.len() >= end + content_length
        {
            break;
        }
    }
    if let Some(end) = header_end {
        String::from_utf8_lossy(&buffer[end..]).into_owned()
    } else {
        String::new()
    }
}

fn sse_data(payload: Value) -> String {
    format!("data: {payload}\n\n")
}

fn sse_text_response(text: &str) -> ScriptedResponse {
    ScriptedResponse::sse(vec![
        sse_data(json!({
            "id": "chatcmpl-1",
            "choices": [{
                "index": 0,
                "delta": { "content": text },
                "finish_reason": null
            }]
        })),
        sse_data(json!({
            "id": "chatcmpl-1",
            "choices": [{
                "index": 0,
                "delta": {},
                "finish_reason": "stop"
            }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
        })),
    ])
}

fn sse_tool_call_response(call_id: &str, tool_name: &str, arguments: Value) -> ScriptedResponse {
    ScriptedResponse::sse(vec![
        sse_data(json!({
            "id": "chatcmpl-tool",
            "choices": [{
                "index": 0,
                "delta": {
                    "tool_calls": [{
                        "index": 0,
                        "id": call_id,
                        "type": "function",
                        "function": {
                            "name": tool_name,
                            "arguments": arguments.to_string()
                        }
                    }]
                },
                "finish_reason": null
            }]
        })),
        sse_data(json!({
            "id": "chatcmpl-tool",
            "choices": [{
                "index": 0,
                "delta": {},
                "finish_reason": "tool_calls"
            }],
            "usage": { "prompt_tokens": 12, "completion_tokens": 8 }
        })),
    ])
}

fn provider_setting(base_url: &str) -> Value {
    json!({
        "id": "local-test",
        "apiUrl": base_url,
        "protocol": "openai-completions",
        "apiKey": "test-key",
        "models": [{
            "id": "test-model",
            "label": "Test Model",
            "contextWindow": 128000,
            "maxOutputTokens": 4096
        }]
    })
}

async fn configure_provider(handle: &AppHandle, base_url: &str) -> ModelSelection {
    let current = handle.settings().await.expect("read settings");
    let setting = provider_setting(base_url);
    let patch =
        app::SettingsPatch::default().with_value("providers", Value::Array(vec![setting.clone()]));
    handle
        .update_settings(current.revision().clone(), patch)
        .await
        .expect("update provider settings");
    let (config, secret) = providers::provider_config_from_value(&setting).expect("parse provider");
    let revision = compute_connection_digest(&config, secret.expose());
    ModelSelection::new(
        "local-test",
        Protocol::OpenAiCompletions,
        "test-model",
        128000,
        4096,
    )
    .with_connection_revision(revision)
}

fn compute_connection_digest(config: &providers::ProviderConfig, api_key: &str) -> String {
    let mut input = String::new();
    push_part(&mut input, &config.id);
    push_part(&mut input, config.protocol.as_str());
    push_part(&mut input, config.api_url.as_str());
    let mut headers: Vec<(&str, &str)> = config
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    headers.sort_by(|left, right| left.0.cmp(right.0).then_with(|| left.1.cmp(right.1)));
    for (name, value) in headers {
        push_part(&mut input, name);
        push_part(&mut input, value);
    }
    if let Ok(extra) = serde_json::to_string(&config.extra) {
        push_part(&mut input, &extra);
    }
    let key = blake3::derive_key("openflow.connection_revision.v1", api_key.as_bytes());
    blake3::keyed_hash(&key, input.as_bytes())
        .to_hex()
        .to_string()
}

fn push_part(input: &mut String, value: &str) {
    input.push_str(&value.len().to_string());
    input.push(':');
    input.push_str(value);
    input.push('\n');
}

async fn create_semantic_project(
    handle: &AppHandle,
    temp: &TempDir,
    name: &str,
) -> std::path::PathBuf {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    directory
}

fn workspace_path(text: &str) -> WorkspacePath {
    WorkspacePath::parse(text).expect("workspace path")
}

fn revision(bytes: &[u8]) -> FileRevision {
    FileRevision::from_bytes(bytes)
}

async fn run_agent(handle: &AppHandle, selection: ModelSelection) -> (app::RunId, String) {
    let session = handle.open_agent_session(None).await.expect("open session");
    let (_, mut events) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe session");
    let request = AgentMessage::new(
        session.clone(),
        UserMessage::new("Use the semantic tools"),
        RunOptions::new(selection),
    );
    let task = handle
        .send_agent_message(request)
        .await
        .expect("send message");
    let output = task.result().await.expect("task result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    while let Ok(Some(SessionDelivery::Event { .. })) =
        tokio::time::timeout(Duration::from_millis(100), events.next()).await
    {}
    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("snapshot");
    let message_id = snapshot
        .messages
        .iter()
        .rev()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    (output.run_id().clone(), message_id)
}

#[cfg(target_os = "macos")]
async fn run_agent_with_approvals(
    handle: &AppHandle,
    selection: ModelSelection,
) -> (app::RunId, String) {
    let session = handle.open_agent_session(None).await.expect("open session");
    let request = AgentMessage::new(
        session.clone(),
        UserMessage::new("Use the semantic tools"),
        RunOptions::new(selection),
    );
    let task = handle
        .send_agent_message(request)
        .await
        .expect("send message");
    let watcher = {
        let handle = handle.clone();
        let task_id = task.id().clone();
        tokio::spawn(async move {
            loop {
                let (snapshot, _) = handle.subscribe();
                if let Some(pending) = snapshot.pending_approvals().first() {
                    handle
                        .answer_approval(pending.id().clone(), ApprovalDecision::Approve)
                        .expect("approve");
                }
                let finished = handle.task(&task_id).is_none_or(|item| {
                    !matches!(item.state(), TaskState::Queued | TaskState::Running)
                });
                if finished {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
    };
    let output = task.result().await.expect("task result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    watcher.await.expect("approval watcher");
    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("snapshot");
    let message_id = snapshot
        .messages
        .iter()
        .rev()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    (output.run_id().clone(), message_id)
}

fn entity(id: &str, name: &str) -> String {
    format!(
        "<entity id=\"{id}\" kind=\"character\" name=\"{name}\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>"
    )
}

fn project_data_from_request(body: &str) -> (Value, Vec<Value>) {
    let value: Value = serde_json::from_str(body).expect("request json");
    let mut overview = Value::Null;
    let mut cards = Vec::new();
    visit_project_data(&value, &mut overview, &mut cards);
    (overview, cards)
}

fn visit_project_data(value: &Value, overview: &mut Value, cards: &mut Vec<Value>) {
    match value {
        Value::String(text) => {
            if let Some(start) = text.find("<overview>")
                && let Some(end) = text.find("</overview>")
                && let Some(parsed) = serde_json::from_str::<Value>(&text[start + 10..end]).ok()
            {
                *overview = parsed;
            }
            if let Some(start) = text.find("<cards>")
                && let Some(end) = text.find("</cards>")
                && let Ok(Value::Array(parsed)) =
                    serde_json::from_str::<Value>(&text[start + 7..end])
            {
                *cards = parsed;
            }
        }
        Value::Array(items) => {
            for item in items {
                visit_project_data(item, overview, cards);
            }
        }
        Value::Object(object) => {
            for item in object.values() {
                visit_project_data(item, overview, cards);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[tokio::test]
async fn read_skill_batches_builtins_reads_references_and_blocks_traversal() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-batch",
            "read_skill",
            json!({"names": ["protocol/entity", "protocol/gen-node", "workflow"]}),
        ),
        sse_tool_call_response(
            "call-reference",
            "read_skill",
            json!({"names": ["workflow"], "reference": "references/responseStyle.md"}),
        ),
        sse_tool_call_response(
            "call-dot-reference",
            "read_skill",
            json!({"names": ["workflow"], "reference": "./references/responseStyle.md"}),
        ),
        sse_tool_call_response(
            "call-name-traversal",
            "read_skill",
            json!({"names": ["../escape"]}),
        ),
        sse_tool_call_response(
            "call-reference-traversal",
            "read_skill",
            json!({"names": ["workflow"], "reference": "../../escape.md"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "skills").await;
    let workflow = directory.join(".agents/skills/workflow");
    std::fs::create_dir_all(&workflow).expect("workflow skill directory");
    std::fs::write(
        workflow.join("SKILL.md"),
        "---\nname: workflow\ndescription: Project workflow override.\n---\n\n# Project workflow\n",
    )
    .expect("workflow skill");

    run_agent(&handle, selection).await;

    assert_eq!(server.count(), 6);
    let recorded = server.recorded_requests();
    assert!(recorded[0].contains("<available_skills>"));
    assert!(recorded[0].contains("protocol/entity"));
    assert!(recorded[0].contains("asset-design"));
    assert!(recorded[0].contains("template-authoring"));
    assert!(recorded[0].contains("Project workflow override."));
    assert!(recorded[1].contains("Entity XML Protocol"));
    assert!(recorded[1].contains("Generation Node XML Protocol"));
    assert!(recorded[1].contains("Project workflow override."));
    assert!(recorded[2].contains("missing"));
    assert!(
        recorded[2].contains("workflow"),
        "the project workflow reference stays missing instead of using the builtin reference"
    );
    assert!(!recorded[2].contains("The user is a beginner who does not understand production."));
    assert!(recorded[3].contains("./references/responseStyle.md"));
    assert!(!recorded[3].contains("The user is a beginner who does not understand production."));
    assert!(recorded[4].contains("../escape"));
    assert!(recorded[5].contains("../../escape.md"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn read_template_batches_global_overrides_and_blocks_traversal() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-templates",
            "read_template",
            json!({"ids": ["character/profile", "doc/storyboard-table", "missing"]}),
        ),
        sse_tool_call_response(
            "call-template-traversal",
            "read_template",
            json!({"ids": ["../escape"]}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project(&handle, &temp, "templates").await;
    let user_template = temp.path().join("user/templates/character/profile.md");
    std::fs::create_dir_all(user_template.parent().expect("template parent"))
        .expect("template directory");
    std::fs::write(
        &user_template,
        "---\nname: Custom profile\nkind: drafting\ndescription: Global override.\n---\n\nCustom global profile\n",
    )
    .expect("user template");

    run_agent(&handle, selection).await;

    assert_eq!(server.count(), 3);
    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("Custom global profile"));
    assert!(recorded[1].contains("关联资产"));
    assert!(recorded[1].contains("missing"));
    assert!(recorded[2].contains("../escape"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_query_and_write_returns_are_bounded() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-write",
            "write",
            json!({
                "path": "entities/hero.xml",
                "content": entity("hero", "Hero"),
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response("call-query", "semantic_query", json!({"search": "hero"})),
        sse_tool_call_response("call-read", "read", json!({"path": "entities/hero.xml"})),
        sse_tool_call_response(
            "call-diagnostics",
            "semantic_query",
            json!({"diagnosticsPath": "entities/hero.xml"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "query").await;

    run_agent(&handle, selection).await;

    assert_eq!(server.count(), 5);
    let recorded = server.recorded_requests();
    assert!(recorded[2].contains("selectors"));
    assert!(recorded[3].contains("entities/hero.xml"));
    assert!(recorded[4].contains("snapshotVersion"));
    let bytes = std::fs::read(directory.join("entities/hero.xml")).expect("read entity");
    assert_eq!(bytes, entity("hero", "Hero").into_bytes());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn write_edit_and_patch_preserve_source_bytes() {
    let temp = tempfile::tempdir().expect("temp");
    let original = "\u{feff}<entity id=\"hero\" kind=\"character\" name=\"Hero\">\r\n  <variant id=\"default\" name=\"Base\"><desc>A &amp; B</desc></variant>\r\n</entity>".to_owned();
    let observed = revision(original.as_bytes());
    let expected = original.replacen("A &amp; B", "A &amp; C", 1);
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-write",
            "write",
            json!({
                "path": "entities/hero.xml",
                "content": original,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-edit",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "A &amp; B",
                "newText": "A &amp; C",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "bytes").await;
    run_agent(&handle, selection).await;
    let bytes = std::fs::read(directory.join("entities/hero.xml")).expect("read entity");
    assert_eq!(bytes, expected.into_bytes());
    assert!(server.recorded_requests()[2].contains("entities/hero.xml"));
    app.shutdown().await.expect("shutdown");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn semantic_patch_preserves_bytes_and_rejects_mixed_patches_atomically() {
    let temp = tempfile::tempdir().expect("temp");
    let original = "\u{feff}<entity id=\"hero\" kind=\"character\" name=\"Hero\">\r\n  <variant id=\"default\" name=\"Base\"><desc>A &amp; B</desc></variant>\r\n</entity>".to_owned();
    let expected = original.replacen("A &amp; B", "A &amp; C", 1);
    let script = "---\nid: script\nkind: script\nname: Script\n---\n\n@{hero}\n";
    let valid_patch = "*** Begin Patch\n*** Update File: entities/hero.xml\n@@\n-  <variant id=\"default\" name=\"Base\"><desc>A &amp; B</desc></variant>\n+  <variant id=\"default\" name=\"Base\"><desc>A &amp; C</desc></variant>\n*** End Patch";
    let invalid_patch = "*** Begin Patch\n*** Update File: entities/hero.xml\n@@\n-  <variant id=\"default\" name=\"Base\"><desc>A &amp; C</desc></variant>\n+  <variant id=\"default\" name=\"Base\"><desc>Changed</desc></variant>\n*** Update File: docs/script.md\n@@\n-missing context line\n+replacement\n*** End Patch";
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-patch", "apply_patch", json!({"patch": valid_patch})),
        sse_tool_call_response("call-mixed", "apply_patch", json!({"patch": invalid_patch})),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "patch").await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/hero.xml"),
                    original.as_bytes().to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("docs/script.md"),
                    script.as_bytes().to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    run_agent_with_approvals(&handle, selection).await;
    let bytes = std::fs::read(directory.join("entities/hero.xml")).expect("entity");
    assert_eq!(bytes, expected.into_bytes());
    assert_eq!(
        std::fs::read_to_string(directory.join("docs/script.md")).expect("script"),
        script
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn list_and_find_accept_dot_as_the_project_root() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    create_semantic_project(&handle, &temp, "root-paths").await;
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-ls", "ls", json!({"path": "."})),
        sse_tool_call_response("call-find", "find", json!({"path": ".", "pattern": "*"})),
        sse_text_response("done"),
    ]);
    let selection = configure_provider(&handle, &server.base_url).await;
    run_agent(&handle, selection).await;
    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("scenes/"));
    assert!(!recorded[1].contains("tool arguments are invalid"));
    assert!(recorded[2].contains("canvases/main/canvas.json"));
    assert!(!recorded[2].contains("tool arguments are invalid"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn file_tools_protect_paths_and_manifest_fields() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = create_semantic_project(&handle, &temp, "paths").await;
    let manifest_bytes = std::fs::read(directory.join("openflow.toml")).expect("read manifest");
    let manifest_revision = revision(&manifest_bytes);
    let manifest_text = String::from_utf8(manifest_bytes).expect("manifest utf8");
    let tampered = manifest_text.replacen("id = \"", "id = \"0", 1);
    let unknown_key = manifest_text.replacen(
        "[creative_defaults]",
        "unknown_key = true\n\n[creative_defaults]",
        1,
    );
    let unknown_key_revision = revision(unknown_key.as_bytes());
    let git_config = std::fs::read(directory.join(".git/config")).expect("git config");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-agent",
            "write",
            json!({
                "path": ".agent/secret.txt",
                "content": "secret",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-results",
            "write",
            json!({
                "path": "canvases/main/results/cover.xml",
                "content": "secret",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-git",
            "write",
            json!({
                "path": ".git/config",
                "content": "secret",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-openflow",
            "write",
            json!({
                "path": ".openflow/cache/state.json",
                "content": "secret",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-case",
            "write",
            json!({
                "path": ".AGENT/secret.txt",
                "content": "secret",
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response("call-read-git", "read", json!({"path": ".git/config"})),
        sse_tool_call_response("call-read", "read", json!({"path": "openflow.toml"})),
        sse_tool_call_response(
            "call-manifest",
            "write",
            json!({
                "path": "openflow.toml",
                "content": tampered,
                "expectedRevision": manifest_revision.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-manifest-editable",
            "write",
            json!({
                "path": "openflow.toml",
                "content": unknown_key,
                "expectedRevision": manifest_revision.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-manifest-fixed",
            "write",
            json!({
                "path": "openflow.toml",
                "content": manifest_text,
                "expectedRevision": unknown_key_revision.as_str()
            }),
        ),
        sse_text_response("done"),
    ]);
    let selection = configure_provider(&handle, &server.base_url).await;
    run_agent(&handle, selection).await;
    assert!(!directory.join(".agent/secret.txt").exists());
    assert!(!directory.join("canvases/main/results/cover.xml").exists());
    assert!(!directory.join(".openflow/cache/state.json").exists());
    assert!(
        !std::fs::read_dir(&directory)
            .expect("project directory")
            .filter_map(|entry| entry.ok())
            .any(|entry| entry.file_name() == ".AGENT")
    );
    assert_eq!(
        std::fs::read(directory.join(".git/config")).expect("git config"),
        git_config
    );
    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("protected_path"));
    assert!(recorded[2].contains("protected_path"));
    assert!(recorded[3].contains("protected_path"));
    assert!(recorded[4].contains("protected_path"));
    assert!(recorded[5].contains("protected_path"));
    assert!(recorded[6].contains("protected_path"));
    assert!(recorded[7].contains("openflow.toml"));
    assert!(recorded[8].contains("invalid_manifest"));
    assert!(recorded[9].contains("manifest.unknown_key"));
    assert_eq!(
        std::fs::read_to_string(directory.join("openflow.toml")).expect("manifest"),
        manifest_text
    );
    app.shutdown().await.expect("shutdown");
}

#[cfg(unix)]
#[tokio::test]
async fn semantic_file_tools_reject_symlink_aliases() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-symlink",
            "write",
            json!({
                "path": "alias-openflow/escape.txt",
                "content": "secret",
                "expectedRevision": null
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "symlink").await;
    symlink(".openflow", directory.join("alias-openflow")).expect("symlink");
    run_agent(&handle, selection).await;
    assert!(!directory.join(".openflow/escape.txt").exists());
    assert!(!directory.join("alias-openflow/escape.txt").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rename_checks_unopened_canvases_and_concurrent_sources() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-rename",
            "semantic_rename",
            json!({"from": "hero", "to": "hero2"}),
        ),
        sse_tool_call_response(
            "call-member",
            "semantic_rename",
            json!({"from": "hero2/calm", "to": "serene"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "rename").await;
    let epoch = handle.project_epoch().expect("epoch");
    let hero = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc /></variant><variant id=\"calm\" name=\"Calm\"><desc /></variant><variant id=\"calmish\" name=\"Calmish\"><desc /></variant></entity>";
    let doc = "---\nid: script\nkind: script\nname: Script\n---\n\n@{hero} and @{hero/calm} and @{hero/calmish}\n";
    let canvas = "{\n  \"openflowCanvas\": true,\n  \"version\": 3,\n  \"id\": \"extra\",\n  \"name\": \"Extra\",\n  \"layout\": {\n    \"shot\": {\"position\": {\"x\": 10, \"y\": 20}}\n  },\n  \"nodes\": []\n}\n";
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone())
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/hero.xml"),
                    hero.as_bytes().to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("docs/script.md"),
                    doc.as_bytes().to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("canvases/extra/canvas.json"),
                    canvas.as_bytes().to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    run_agent(&handle, selection).await;
    assert!(!directory.join("entities/hero.xml").exists());
    assert!(directory.join("entities/hero2.xml").exists());
    let renamed = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(renamed.contains("@{hero2}"));
    assert!(renamed.contains("@{hero2/serene}"));
    assert!(renamed.contains("@{hero2/calmish}"));
    let renamed_canvas =
        std::fs::read_to_string(directory.join("canvases/extra/canvas.json")).expect("canvas");
    assert_eq!(renamed_canvas, canvas);
    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("transaction"));
    assert!(recorded[2].contains("transaction"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn project_description_and_cards_are_bounded_and_project_scoped() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = create_semantic_project(&handle, &temp, "freeze").await;
    let epoch = handle.project_epoch().expect("epoch");
    let hero = entity("hero", "Hero");
    let doc = "---\nid: script\nkind: script\nname: Script\n---\n\n@{hero} and @{hero/default} and @{hero#name}\n";
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone())
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/hero.xml"),
                    hero.into_bytes(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("docs/script.md"),
                    doc.as_bytes().to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    let session = handle.open_agent_session(None).await.expect("open session");
    let context = handle.agent_project_context();
    let frozen = context
        .freeze(
            session.clone(),
            UserMessage::new("Look at @{hero} and @{hero/default} and @{hero#name} and @{missing}"),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("semantic context");
    assert!(frozen.cheat_sheet().len() <= 320);
    assert!(frozen.cards().len() <= 20);
    assert_eq!(frozen.cards().len(), 3);
    assert_eq!(frozen.overview()["counts"]["entity"], Value::from(1));
    let description = frozen.overview()["description"]
        .as_str()
        .unwrap_or_default();
    assert!(description.len() <= 512);
    let total = frozen
        .cards()
        .iter()
        .filter_map(|card| card["description"].as_str())
        .map(str::len)
        .sum::<usize>();
    assert!(total <= 2_000);
    std::fs::write(
        directory.join("entities/hero.xml"),
        entity("hero", "Changed"),
    )
    .expect("mutate entity");
    let second = context
        .freeze(
            session.clone(),
            UserMessage::new("Look at @{hero}"),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("semantic context");
    assert_eq!(second.cards().len(), 1);
    let crowded = (0..25)
        .map(|index| format!("@{{missing{index}}}"))
        .collect::<Vec<_>>()
        .join(" ");
    let bounded = context
        .freeze(
            session.clone(),
            UserMessage::new(crowded),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("semantic context");
    assert!(bounded.cards().len() <= 20);
    let bounded_total = bounded
        .cards()
        .iter()
        .filter_map(|card| card["description"].as_str())
        .map(str::len)
        .sum::<usize>();
    assert!(bounded_total <= 2_000);
    let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
    let source = temp.path().join("frame.png");
    std::fs::write(&source, png).expect("png");
    let attachment = handle.import_attachment(source).await.expect("attachment");
    assert!(attachment.path().starts_with(".openflow/attachments/"));
    let with_image = context
        .freeze(
            session.clone(),
            UserMessage::new("Look at this").with_attachments(vec![attachment]),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("semantic context");
    assert_eq!(with_image.images().len(), 1);
    let image = with_image.images().first().expect("image");
    assert!(image.path.contains(".openflow/attachments/"));
    assert_eq!(
        std::fs::read(directory.join(&image.path)).expect("stored image"),
        png
    );
    assert!(!directory.join(".agent/attachments").exists());
    create_semantic_project(&handle, &temp, "other").await;
    let cross_project = context
        .freeze(
            session,
            UserMessage::new("Look at @{hero}"),
            CancellationToken::new(),
        )
        .await;
    assert!(cross_project.is_err());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn frozen_context_epoch_tracks_the_verified_project_session() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("ok")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "reopen").await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                workspace_path("entities/hero.xml"),
                entity("hero", "Hero").into_bytes(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("seed entity");
    let session = handle.open_agent_session(None).await.expect("open session");
    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("hello"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send message");
    let output = task.result().await.expect("message result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let context = handle.agent_project_context();
    let first = context
        .freeze(
            session.clone(),
            UserMessage::new("Look at @{hero}"),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("semantic context");
    let first_epoch = first.epoch().to_owned();
    handle.close_project().await.expect("close project");
    handle
        .open_semantic_project(ProjectLocation::new(directory))
        .await
        .expect("reopen project");
    let reopened = handle
        .open_agent_session(Some(session.file().clone()))
        .await
        .expect("reopen session");
    let second = context
        .freeze(
            reopened,
            UserMessage::new("Look at @{hero}"),
            CancellationToken::new(),
        )
        .await
        .expect("freeze")
        .expect("semantic context");
    assert_ne!(first_epoch, second.epoch());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn retry_after_reopen_uses_a_fresh_frozen_context() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_text_response("First answer about @{hero}."),
        sse_text_response("Retried answer about @{hero}."),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "Reopen Frozen").await;
    let epoch = handle.project_epoch().expect("epoch");
    let hero = entity("hero", "Frozen Hero");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                workspace_path("entities/hero.xml"),
                hero.into_bytes(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("seed entity");
    let session = handle.open_agent_session(None).await.expect("open session");
    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Tell me about @{hero}"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send message");
    let output = task.result().await.expect("first run");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    assert!(server.recorded_requests()[0].contains("Frozen Hero"));
    let manifest_path = directory.join("openflow.toml");
    let manifest = std::fs::read(&manifest_path).expect("manifest");
    let manifest_revision = FileRevision::from_bytes(&manifest);
    let renamed_manifest = String::from_utf8(manifest)
        .expect("utf8")
        .replace("Reopen Frozen", "Changed Project");
    handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(
                    workspace_path("openflow.toml"),
                    renamed_manifest.into_bytes(),
                    Some(manifest_revision),
                ),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("rename project");
    let entity_bytes = std::fs::read(directory.join("entities/hero.xml")).expect("entity");
    let renamed_entity = String::from_utf8(entity_bytes.clone())
        .expect("utf8")
        .replace("Frozen Hero", "Changed Hero");
    handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(
                    workspace_path("entities/hero.xml"),
                    renamed_entity.into_bytes(),
                    Some(FileRevision::from_bytes(&entity_bytes)),
                ),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("rename entity");
    handle.close_project().await.expect("close project");
    handle
        .open_semantic_project(ProjectLocation::new(directory))
        .await
        .expect("reopen project");
    let reopened = handle
        .open_agent_session(Some(session.file().clone()))
        .await
        .expect("reopen session");
    let (snapshot, _events) = handle
        .subscribe_agent_session(&reopened)
        .await
        .expect("session snapshot");
    let message_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    let retried = handle
        .apply_agent_command(
            &reopened,
            AgentCommand::Resend {
                message_id,
                options: RunOptions::new(selection),
            },
        )
        .await
        .expect("retry");
    assert!(matches!(retried, AgentCommandResult::Started(_)));
    let AgentCommandResult::Started(task) = retried else {
        return;
    };
    let retried = task.result().await.expect("retry run");
    assert_eq!(retried.outcome(), &RunOutcome::Completed);
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].contains("Changed Project"));
    assert!(requests[1].contains("Changed Hero"));
    assert!(!requests[1].contains("Frozen Project"));
    assert!(!requests[1].contains("Frozen Hero"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn project_description_and_cards_freeze_at_send() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("done")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "Frozen Send").await;
    let epoch = handle.project_epoch().expect("epoch");
    let hero = entity("hero", "Frozen Hero");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/hero.xml"),
                    hero.into_bytes(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("docs/script.md"),
                    b"---\nid: script\nkind: script\nname: Script\n---\n\n@{hero}\n".to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    let session = handle.open_agent_session(None).await.expect("open session");
    let prompt = "Use @{hero}, @{hero/default}, @{hero#name}, @{media:imports/missing.png}, `@{hidden}` and\n```\n@{fenced}\n```\n";
    let request = AgentMessage::new(
        session,
        UserMessage::new(prompt),
        RunOptions::new(selection),
    );
    let task = handle
        .send_agent_message(request)
        .await
        .expect("send message");
    let output = task.result().await.expect("task result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains("V3: entities/*.xml"));
    let (overview, cards) = project_data_from_request(&requests[0]);
    assert_eq!(overview["name"], Value::from("Frozen Send"));
    let description = overview["description"].as_str().unwrap_or_default();
    assert!(description.len() <= 512);
    assert!(cards.len() <= 20);
    let text_total = cards
        .iter()
        .filter_map(|card| card["description"].as_str())
        .map(str::len)
        .sum::<usize>();
    assert!(text_total <= 2_000);
    let addresses = cards
        .iter()
        .filter_map(|card| card["address"].as_str())
        .collect::<Vec<_>>();
    assert!(addresses.contains(&"@{hero}"));
    assert!(addresses.contains(&"@{hero#name}"));
    assert_eq!(
        addresses
            .iter()
            .filter(|address| **address == "@{hero}")
            .count(),
        1
    );
    assert!(!addresses.contains(&"@{hidden}"));
    assert!(!addresses.contains(&"@{fenced}"));
    let serialized = serde_json::to_string(&cards).expect("cards json");
    assert!(serialized.contains("media_missing"));
    assert!(directory.join("entities/hero.xml").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_edit_rejects_unknown_revision_and_keeps_bytes() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-write",
            "write",
            json!({
                "path": "entities/hero.xml",
                "content": entity("hero", "Hero"),
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-edit",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "Hero",
                "newText": "Other",
                "expectedRevision": "0000000000000000000000000000000000000000000000000000000000000000"
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "stale").await;
    run_agent(&handle, selection).await;
    let bytes = std::fs::read_to_string(directory.join("entities/hero.xml")).expect("read");
    assert_eq!(bytes, entity("hero", "Hero"));
    assert!(server.recorded_requests()[2].contains("semantic_edit.read_required"));
    app.shutdown().await.expect("shutdown");
}

async fn seed_file(handle: &AppHandle, path: &str, content: &str) {
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                workspace_path(path),
                content.as_bytes().to_vec(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("seed file");
}

#[tokio::test]
async fn semantic_query_revision_allows_edit_without_read() {
    let temp = tempfile::tempdir().expect("temp");
    let original = entity("hero", "Hero");
    let observed = revision(original.as_bytes());
    let expected = original.replacen("name=\"Hero\"", "name=\"Heroine\"", 1);
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-query", "semantic_query", json!({"search": "hero"})),
        sse_tool_call_response(
            "call-edit",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "name=\"Hero\"",
                "newText": "name=\"Heroine\"",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "query-baseline").await;
    seed_file(&handle, "entities/hero.xml", &original).await;

    run_agent(&handle, selection).await;

    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("entities/hero.xml"));
    assert!(recorded[1].contains(observed.as_str()));
    assert!(!recorded[2].contains("semantic_edit.read_required"));
    assert_eq!(
        std::fs::read_to_string(directory.join("entities/hero.xml")).expect("entity"),
        expected
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_edit_query_baseline_rejects_stale_and_unknown_paths() {
    let temp = tempfile::tempdir().expect("temp");
    let original = entity("hero", "Hero");
    let observed = revision(original.as_bytes());
    let edited = original.replacen("name=\"Hero\"", "name=\"Heroine\"", 1);
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-query", "semantic_query", json!({"search": "hero"})),
        sse_tool_call_response(
            "call-edit",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "name=\"Hero\"",
                "newText": "name=\"Heroine\"",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-stale",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "name=\"Heroine\"",
                "newText": "name=\"Hero\"",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-other-path",
            "edit",
            json!({
                "path": "entities/other.xml",
                "oldText": "Hero",
                "newText": "Other",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "query-baseline-stale").await;
    seed_file(&handle, "entities/hero.xml", &original).await;

    run_agent(&handle, selection).await;

    let recorded = server.recorded_requests();
    assert!(!recorded[2].contains("semantic_edit"));
    assert!(recorded[3].contains("semantic_edit.revision_changed"));
    assert!(recorded[4].contains("semantic_edit.read_required"));
    assert_eq!(
        std::fs::read_to_string(directory.join("entities/hero.xml")).expect("entity"),
        edited
    );
    assert!(!directory.join("entities/other.xml").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_query_revision_does_not_cross_runs() {
    let temp = tempfile::tempdir().expect("temp");
    let original = entity("hero", "Hero");
    let observed = revision(original.as_bytes());
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-query", "semantic_query", json!({"search": "hero"})),
        sse_text_response("done"),
        sse_tool_call_response(
            "call-edit",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "Hero",
                "newText": "Other",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "query-baseline-run").await;
    seed_file(&handle, "entities/hero.xml", &original).await;

    run_agent(&handle, selection.clone()).await;
    run_agent(&handle, selection).await;

    let recorded = server.recorded_requests();
    assert!(recorded[3].contains("semantic_edit.read_required"));
    assert_eq!(
        std::fs::read_to_string(directory.join("entities/hero.xml")).expect("entity"),
        original
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn read_tool_result_reaches_the_provider_once_with_range_header() {
    let temp = tempfile::tempdir().expect("temp");
    let content = "alpha\nReadOnce_7f3a\nomega\n";
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-read", "read", json!({"path": "notes.txt"})),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project(&handle, &temp, "read-once").await;
    seed_file(&handle, "notes.txt", content).await;

    run_agent(&handle, selection).await;

    let recorded = server.recorded_requests();
    let result_request = &recorded[1];
    assert_eq!(result_request.matches("ReadOnce_7f3a").count(), 1);
    assert!(result_request.contains("path: notes.txt"));
    assert!(result_request.contains("lines: 1-3 of 3"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn grep_matches_literal_text_in_files_and_hints_at_regex_misuse() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-grep-file", "grep", json!({"pattern": "a|b", "path": "notes.txt"})),
        sse_tool_call_response("call-grep-regex", "grep", json!({"pattern": "alpha.*beta", "path": "notes.txt"})),
        sse_tool_call_response("call-grep-tree", "grep", json!({"pattern": "a|b", "path": "."})),
        sse_tool_call_response(
            "call-find-file",
            "find",
            json!({"pattern": "draft", "path": "draft-unique.txt"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project(&handle, &temp, "grep-literal").await;
    seed_file(&handle, "notes.txt", "alpha a|b beta\n").await;
    seed_file(&handle, "draft-unique.txt", "plain\n").await;

    run_agent(&handle, selection).await;

    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("notes.txt:1:alpha a|b beta"));
    assert!(recorded[2].contains("literal text, not regular expressions"));
    assert!(recorded[3].contains("notes.txt:1:alpha a|b beta"));
    assert!(recorded[4].contains("draft-unique.txt"));
    assert!(!recorded[4].contains("tool arguments are invalid"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn undo_groups_published_writes_by_user_turn() {
    let temp = tempfile::tempdir().expect("temp");
    let original = entity("hero", "Hero");
    let observed = revision(original.as_bytes());
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-write",
            "write",
            json!({
                "path": "entities/hero.xml",
                "content": original,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-edit",
            "edit",
            json!({
                "path": "entities/hero.xml",
                "oldText": "name=\"Hero\"",
                "newText": "name=\"Heroine\"",
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "undo").await;
    let (run_id, message_id) = run_agent(&handle, selection).await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .finish_agent_turn(&epoch, &AgentTurnKey::new(run_id, message_id))
        .await
        .expect("finish turn");
    let changed = std::fs::read_to_string(directory.join("entities/hero.xml")).expect("entity");
    assert!(changed.contains("Heroine"));
    handle.undo_project().await.expect("undo").expect("step");
    assert!(!directory.join("entities/hero.xml").exists());
    handle.redo_project().await.expect("redo").expect("step");
    let restored = std::fs::read_to_string(directory.join("entities/hero.xml")).expect("entity");
    assert!(restored.contains("Heroine"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn replay_add_node_ref_copy_and_repair_root_id() {
    let temp = tempfile::tempdir().expect("temp");
    let lantern = "<entity id=\"lantern\" kind=\"character\" name=\"Lantern\"><variant id=\"default\" name=\"Base\"><desc /></variant><variant id=\"lit\" name=\"Lit\"><desc>Warm light</desc></variant></entity>";
    let cover = "<text-gen id=\"cover\" name=\"Cover\">\n  <params provider=\"studio\" model=\"text-preview\" />\n  <prompt>@{lantern/lit} in the night.</prompt>\n</text-gen>";
    let cover_copy = cover.replace("id=\"cover\"", "id=\"cover2\"");
    let lantern_renamed = lantern.replace("id=\"lantern\"", "id=\"lantern2\"");
    let cover_revision = revision(cover.as_bytes());
    let lantern_revision = revision(lantern.as_bytes());
    let lantern_renamed_revision = revision(lantern_renamed.as_bytes());
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-cover",
            "write",
            json!({
                "path": "canvases/main/nodes/cover.xml",
                "content": cover,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-copy",
            "write",
            json!({
                "path": "canvases/main/nodes/cover-copy.xml",
                "content": cover,
                "expectedRevision": null
            }),
        ),
        sse_tool_call_response(
            "call-fix-copy",
            "write",
            json!({
                "path": "canvases/main/nodes/cover-copy.xml",
                "content": cover_copy,
                "expectedRevision": cover_revision.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-copy-diagnostics",
            "semantic_query",
            json!({"diagnosticsPath": "canvases/main/nodes/cover-copy.xml"}),
        ),
        sse_tool_call_response(
            "call-read-lantern",
            "read",
            json!({"path": "entities/lantern.xml"}),
        ),
        sse_tool_call_response(
            "call-hand-id",
            "write",
            json!({
                "path": "entities/lantern.xml",
                "content": lantern_renamed,
                "expectedRevision": lantern_revision.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-repair",
            "semantic_rename",
            json!({
                "repairLast": {
                    "path": "entities/lantern.xml",
                    "revision": lantern_renamed_revision.as_str()
                }
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "replay").await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/lantern.xml"),
                    lantern.as_bytes().to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("docs/script.md"),
                    b"---\nid: script\nkind: script\nname: Script\n---\n\n@{lantern/lit}\n"
                        .to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    run_agent(&handle, selection).await;
    assert_eq!(server.count(), 8);
    let recorded = server.recorded_requests();
    assert!(recorded[2].contains("duplicate_id"));
    assert!(recorded[4].contains("canvases/main/nodes/cover-copy.xml"));
    assert!(recorded[6].contains("repairLast entities/lantern.xml"));
    assert!(recorded[7].contains("renamed in transaction"));
    let cover_text = std::fs::read_to_string(directory.join("canvases/main/nodes/cover.xml")).expect("cover");
    assert!(cover_text.contains("@{lantern2/lit}"));
    let copy_text = std::fs::read_to_string(directory.join("canvases/main/nodes/cover-copy.xml")).expect("copy");
    assert!(copy_text.contains("id=\"cover2\""));
    assert!(copy_text.contains("@{lantern2/lit}"));
    let doc = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(doc.contains("@{lantern2/lit}"));
    assert!(!directory.join("entities/lantern.xml").exists());
    assert!(directory.join("entities/lantern2.xml").exists());
    if let Ok(mut results) = std::fs::read_dir(directory.join("canvases/main/results")) {
        assert!(results.next().is_none());
    }
    assert!(
        std::fs::read_dir(directory.join(".openflow/tasks"))
            .expect("tasks")
            .next()
            .is_none()
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn ambiguous_hand_id_repair_returns_relink_candidates() {
    let temp = tempfile::tempdir().expect("temp");
    let lantern = "<entity id=\"lantern\" kind=\"character\" name=\"Lantern\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>";
    let renamed = lantern.replace("id=\"lantern\"", "id=\"lantern2\"");
    let old_revision = revision(lantern.as_bytes());
    let new_revision = revision(renamed.as_bytes());
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-read",
            "read",
            json!({"path": "entities/lantern-c.xml"}),
        ),
        sse_tool_call_response(
            "call-hand-id",
            "write",
            json!({
                "path": "entities/lantern-c.xml",
                "content": renamed.clone(),
                "expectedRevision": old_revision.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-repair",
            "semantic_rename",
            json!({
                "repairLast": {
                    "path": "entities/lantern-c.xml",
                    "revision": new_revision.as_str()
                }
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "relink").await;
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/lantern-a.xml"),
                    lantern.as_bytes().to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/lantern-b.xml"),
                    lantern.as_bytes().to_vec(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/lantern-c.xml"),
                    lantern.as_bytes().to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    run_agent(&handle, selection).await;
    assert_eq!(server.count(), 4);
    let recorded = server.recorded_requests();
    assert!(recorded[3].contains("relink"));
    assert!(recorded[3].contains("oldId"));
    assert!(recorded[3].contains("newId"));
    assert!(recorded[3].contains("entities/lantern-a.xml"));
    assert!(recorded[3].contains("entities/lantern-b.xml"));
    assert!(recorded[3].contains("candidates"));
    assert_eq!(
        std::fs::read_to_string(directory.join("entities/lantern-a.xml")).expect("a"),
        lantern
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("entities/lantern-b.xml")).expect("b"),
        lantern
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("entities/lantern-c.xml")).expect("c"),
        renamed
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn hand_root_id_change_repairs_through_semantic_rename() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = create_semantic_project(&handle, &temp, "repair").await;
    let epoch = handle.project_epoch().expect("epoch");
    let lantern = entity("lantern", "Lantern");
    let doc =
        "---\nid: script\nkind: script\nname: Script\n---\n\n@{lantern} and @{lantern#name}\n";
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch)
                .with_patch(ProjectPatch::write(
                    workspace_path("entities/lantern.xml"),
                    lantern.clone().into_bytes(),
                    None,
                ))
                .with_patch(ProjectPatch::write(
                    workspace_path("docs/script.md"),
                    doc.as_bytes().to_vec(),
                    None,
                )),
            CancellationToken::new(),
        )
        .await
        .expect("seed files");
    let observed = revision(lantern.as_bytes());
    let renamed = lantern.replace("id=\"lantern\"", "id=\"lantern2\"");
    let renamed_revision = revision(renamed.as_bytes());
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-read", "read", json!({"path": "entities/lantern.xml"})),
        sse_tool_call_response(
            "call-write",
            "write",
            json!({
                "path": "entities/lantern.xml",
                "content": renamed,
                "expectedRevision": observed.as_str()
            }),
        ),
        sse_tool_call_response(
            "call-repair",
            "semantic_rename",
            json!({
                "repairLast": {
                    "path": "entities/lantern.xml",
                    "revision": renamed_revision.as_str()
                }
            }),
        ),
        sse_text_response("done"),
    ]);
    let selection = configure_provider(&handle, &server.base_url).await;
    run_agent(&handle, selection).await;
    assert!(!directory.join("entities/lantern.xml").exists());
    assert!(directory.join("entities/lantern2.xml").exists());
    let repaired = std::fs::read_to_string(directory.join("docs/script.md")).expect("doc");
    assert!(repaired.contains("@{lantern2}"));
    assert!(repaired.contains("@{lantern2#name}"));
    let recorded = server.recorded_requests();
    assert!(recorded[2].contains("repairLast"));
    assert!(recorded[3].contains("transaction"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_query_scopes_canvas_nodes_with_and_without_canvas() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response("call-all", "semantic_query", json!({"search": "shot01"})),
        sse_text_response("done"),
        sse_tool_call_response(
            "call-canvas-a",
            "semantic_query",
            json!({"search": "shot01", "canvas": "a"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project(&handle, &temp, "query-scopes").await;
    seed_file(&handle, "entities/hero.xml", &entity("hero", "Hero")).await;
    seed_file(
        &handle,
        "canvases/a/nodes/shot01.xml",
        "<image-gen id=\"shot01\" name=\"Shot A\"><params provider=\"studio\" model=\"image-preview\" /><prompt>a</prompt></image-gen>",
    )
    .await;
    seed_file(
        &handle,
        "canvases/b/nodes/shot01.xml",
        "<image-gen id=\"shot01\" name=\"Shot B\"><params provider=\"studio\" model=\"image-preview\" /><prompt>b</prompt></image-gen>",
    )
    .await;
    run_agent(&handle, selection.clone()).await;
    run_agent(&handle, selection).await;
    let recorded = server.recorded_requests();
    assert_eq!(server.count(), 4);
    assert!(
        recorded[1].contains("qualifiedAddress"),
        "{}",
        recorded[1]
    );
    assert!(recorded[1].contains("canvas:a::shot01"));
    assert!(recorded[1].contains("canvas:b::shot01"));
    assert!(recorded[1].contains("canvas:a"));
    assert!(recorded[1].contains("canvas:b"));
    assert!(recorded[3].contains("canvas:a::shot01"), "{}", recorded[3]);
    assert!(
        !recorded[3].contains("canvas:b::shot01"),
        "{}",
        recorded[3]
    );
    assert!(recorded[3].contains("total"), "{}", recorded[3]);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_rename_of_a_canvas_node_leaves_other_canvas_untouched() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-rename",
            "semantic_rename",
            json!({"from": "shot01", "to": "shot02", "canvas": "a"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "rename-scope").await;
    seed_file(
        &handle,
        "canvases/a/nodes/shot01.xml",
        "<image-gen id=\"shot01\" name=\"Shot A\"><params provider=\"studio\" model=\"image-preview\" /><prompt>a</prompt></image-gen>",
    )
    .await;
    seed_file(
        &handle,
        "canvases/a/nodes/probe_a.xml",
        "<image-gen id=\"probe_a\" name=\"Probe A\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{shot01}</prompt></image-gen>",
    )
    .await;
    seed_file(
        &handle,
        "canvases/b/nodes/shot01.xml",
        "<image-gen id=\"shot01\" name=\"Shot B\"><params provider=\"studio\" model=\"image-preview\" /><prompt>b</prompt></image-gen>",
    )
    .await;
    seed_file(
        &handle,
        "canvases/b/nodes/probe_b.xml",
        "<image-gen id=\"probe_b\" name=\"Probe B\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{shot01}</prompt></image-gen>",
    )
    .await;
    run_agent(&handle, selection).await;
    let recorded = server.recorded_requests();
    assert!(recorded[1].contains("transaction"));
    assert!(directory.join("canvases/a/nodes/shot02.xml").is_file());
    assert!(!directory.join("canvases/a/nodes/shot01.xml").exists());
    assert!(directory.join("canvases/b/nodes/shot01.xml").is_file());
    assert!(!directory.join("canvases/b/nodes/shot02.xml").exists());
    let probe_a = std::fs::read_to_string(directory.join("canvases/a/nodes/probe_a.xml"))
        .expect("probe a");
    assert!(probe_a.contains("@{shot02}"));
    let probe_b = std::fs::read_to_string(directory.join("canvases/b/nodes/probe_b.xml"))
        .expect("probe b");
    assert!(probe_b.contains("@{shot01}"), "{probe_b}");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn renaming_a_global_symbol_repairs_references_in_every_scope() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-rename",
            "semantic_rename",
            json!({"from": "hero", "to": "hero2"}),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "rename-global").await;
    seed_file(&handle, "entities/hero.xml", &entity("hero", "Hero")).await;
    seed_file(
        &handle,
        "canvases/a/nodes/probe_a.xml",
        "<image-gen id=\"probe_a\" name=\"Probe A\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{hero}</prompt></image-gen>",
    )
    .await;
    seed_file(
        &handle,
        "canvases/b/nodes/probe_b.xml",
        "<image-gen id=\"probe_b\" name=\"Probe B\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{hero}</prompt></image-gen>",
    )
    .await;
    run_agent(&handle, selection).await;
    let probe_a =
        std::fs::read_to_string(directory.join("canvases/a/nodes/probe_a.xml")).expect("probe a");
    let probe_b =
        std::fs::read_to_string(directory.join("canvases/b/nodes/probe_b.xml")).expect("probe b");
    assert!(probe_a.contains("@{hero2}"), "{probe_a}");
    assert!(probe_b.contains("@{hero2}"), "{probe_b}");
    assert!(directory.join("entities/hero2.xml").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cross_canvas_write_returns_scope_violation_with_fix_hint() {
    let temp = tempfile::tempdir().expect("temp");
    let probe = "<image-gen id=\"probe\" name=\"Probe\"><params provider=\"studio\" model=\"image-preview\" /><prompt>@{onlyb}</prompt></image-gen>";
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-write",
            "write",
            json!({
                "path": "canvases/main/nodes/probe.xml",
                "content": probe,
                "expectedRevision": null
            }),
        ),
        sse_text_response("done"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    let directory = create_semantic_project(&handle, &temp, "scope-write").await;
    seed_file(
        &handle,
        "canvases/b/nodes/onlyb.xml",
        "<image-gen id=\"onlyb\" name=\"Only B\"><params provider=\"studio\" model=\"image-preview\" /><prompt>b</prompt></image-gen>",
    )
    .await;
    run_agent(&handle, selection).await;
    let recorded = server.recorded_requests();
    assert!(
        recorded[1].contains("project_model.ref.scope_violation"),
        "{}",
        recorded[1]
    );
    assert!(
        recorded[1].contains("promote the output into an entity variant, then reference the entity"),
        "{}",
        recorded[1]
    );
    assert!(directory.join("canvases/main/nodes/probe.xml").is_file());
    app.shutdown().await.expect("shutdown");
}

fn tool_result(requests: &[String], call_id: &str) -> String {
    requests
        .iter()
        .find_map(|body| {
            let request: Value = serde_json::from_str(body).ok()?;
            request["messages"]
                .as_array()?
                .iter()
                .find(|message| message["tool_call_id"] == call_id)
                .map(|message| message["content"].to_string())
        })
        .expect("tool result")
}

#[tokio::test]
async fn writing_a_generation_node_reports_what_generation_would_reject() {
    let temp = tempfile::tempdir().expect("temp");
    let node = |id: &str, body: &str| {
        (
            format!("call-{id}"),
            json!({
                "path": format!("canvases/main/nodes/{id}.xml"),
                "content": format!("<video-gen id=\"{id}\" name=\"Shot {id}\">{body}</video-gen>"),
                "expectedRevision": null
            }),
        )
    };
    let clip = "<params provider=\"studio\" model=\"clip\" />";
    let writes = [
        node(
            "named",
            &format!("{clip}<prompt>Mia walks to the window.</prompt>"),
        ),
        node(
            "mixed",
            &format!(
                "{clip}<inputs><ref role=\"first-frame\" target=\"room#image\" /></inputs><prompt>@{{mia#image}} waits by the door.</prompt>"
            ),
        ),
        node(
            "gone",
            "<params provider=\"studio\" model=\"gone\" /><prompt>Mia waves.</prompt>",
        ),
        node("bare", "<params /><prompt>Mia waves.</prompt>"),
        node(
            "next",
            &format!(
                "{clip}<inputs><ref role=\"first-frame\" target=\"named#last\" /></inputs><prompt>The door opens.</prompt>"
            ),
        ),
        node(
            "later",
            &format!("{clip}<prompt>The room looks like @{{named#last}}.</prompt>"),
        ),
    ];
    let mut responses = writes
        .iter()
        .map(|(call, arguments)| sse_tool_call_response(call, "write", arguments.clone()))
        .collect::<Vec<_>>();
    responses.push(sse_tool_call_response(
        "call-query",
        "semantic_query",
        json!({"diagnosticsPath": "canvases/main/nodes/named.xml"}),
    ));
    responses.push(sse_text_response("done"));
    let server = FakeProviderServer::start(responses);
    let provider = FakeProvider::video(
        "studio",
        "clip",
        ModelParameterSchema::new("studio", "clip", "fake", providers::MediaType::Video)
            .with_input_role(InputRoleSpec::new(ReferenceRole::FirstFrame, 1))
            .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4)),
    );
    let (mut app, handle) = common::start_app_with_ports(
        &temp,
        PlatformPorts::default().with_semantic_media_provider(Arc::new(provider)),
    )
    .await;
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project(&handle, &temp, "write-check").await;
    for (id, kind, name) in [("mia", "character", "Mia"), ("room", "location", "Room")] {
        seed_file(&handle, &format!("media/imports/{id}.png"), id).await;
        seed_file(
            &handle,
            &format!("entities/{id}.xml"),
            &format!("<entity id=\"{id}\" kind=\"{kind}\" name=\"{name}\"><variant id=\"default\" name=\"Base\"><desc /><media id=\"front\" src=\"media/imports/{id}.png\" /></variant></entity>"),
        )
        .await;
    }

    run_agent(&handle, selection).await;

    let requests = server.recorded_requests();
    let name_problem = "the prompt uses the character name";
    let guidance = "Problems in the files you just wrote";
    let named = tool_result(&requests, "call-named");
    assert!(named.contains("project_model.prompt.character_name"), "{named}");
    assert!(named.contains(name_problem) && named.contains("Mia"), "{named}");
    assert!(named.contains(guidance), "{named}");
    let mixed = tool_result(&requests, "call-mixed");
    assert!(
        mixed.contains("the model cannot take first-frame and reference-image in one generation"),
        "{mixed}"
    );
    let gone = tool_result(&requests, "call-gone");
    assert!(gone.contains("model_unavailable"), "{gone}");
    assert!(gone.contains("keep it and tell the user"), "{gone}");
    assert!(gone.contains(name_problem), "{gone}");
    let bare = tool_result(&requests, "call-bare");
    assert!(bare.contains(name_problem), "{bare}");
    assert!(!bare.contains("model_unavailable"), "{bare}");
    let next = tool_result(&requests, "call-next");
    assert!(next.contains("Wrote 1 file(s)"), "{next}");
    assert!(!next.contains(guidance), "{next}");
    let later = tool_result(&requests, "call-later");
    assert!(later.contains("keep the reference"), "{later}");
    assert!(!later.contains(guidance), "{later}");
    let query = tool_result(&requests, "call-query");
    assert!(query.contains(name_problem), "{query}");
    app.shutdown().await.expect("shutdown");
}
