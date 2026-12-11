use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use agent::ModelSelection;
use app::*;
use providers::{Protocol, ThinkingLevel};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

struct ScriptedResponse {
    chunks: Vec<String>,
    hold_until: Option<mpsc::Receiver<()>>,
}

impl ScriptedResponse {
    fn sse(chunks: Vec<String>) -> Self {
        Self {
            chunks,
            hold_until: None,
        }
    }

    fn held_sse(chunks: Vec<String>, release: mpsc::Receiver<()>) -> Self {
        Self {
            chunks,
            hold_until: Some(release),
        }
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
                    if let Some(release) = response.hold_until {
                        match release.recv_timeout(Duration::from_secs(10)) {
                            Ok(()) | Err(_) => {}
                        }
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

fn sse_text_response(thinking: Option<&str>, text: &str) -> ScriptedResponse {
    let mut chunks = Vec::new();
    if let Some(reasoning) = thinking {
        chunks.push(sse_data(json!({
            "id": "chatcmpl-1",
            "choices": [{
                "index": 0,
                "delta": { "reasoning_content": reasoning },
                "finish_reason": null
            }]
        })));
    }
    chunks.push(sse_data(json!({
        "id": "chatcmpl-1",
        "choices": [{
            "index": 0,
            "delta": { "content": text },
            "finish_reason": null
        }]
    })));
    chunks.push(sse_data(json!({
        "id": "chatcmpl-1",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
    })));
    ScriptedResponse::sse(chunks)
}

fn sse_tool_call_response(
    thinking: Option<&str>,
    call_id: &str,
    tool_name: &str,
    arguments: Value,
) -> ScriptedResponse {
    let mut chunks = Vec::new();
    if let Some(reasoning) = thinking {
        chunks.push(sse_data(json!({
            "id": "chatcmpl-tool",
            "choices": [{
                "index": 0,
                "delta": { "reasoning_content": reasoning },
                "finish_reason": null
            }]
        })));
    }
    chunks.push(sse_data(json!({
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
    })));
    chunks.push(sse_data(json!({
        "id": "chatcmpl-tool",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "tool_calls"
        }],
        "usage": { "prompt_tokens": 12, "completion_tokens": 8 }
    })));
    ScriptedResponse::sse(chunks)
}

fn legacy_canvas_fixture() -> Vec<u8> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../canvas/tests/fixtures/legacy-canvas.json");
    std::fs::read(path).expect("read legacy canvas fixture")
}

async fn start_app(temp: &TempDir) -> (App, AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("create data dir");
    std::fs::create_dir_all(&install).expect("create install dir");
    let log_config = LogConfig::new(temp.path().join("logs"), "0.1.0");
    let config =
        AppConfig::new(data, install, log_config).with_runtime(tokio::runtime::Handle::current());
    let app = App::start(config, PlatformPorts::default())
        .await
        .expect("start app");
    let handle = app.handle();
    (app, handle)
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
            "maxOutputTokens": 4096,
            "reasoningEfforts": { "high": "high" }
        }]
    })
}

async fn configure_provider(handle: &AppHandle, base_url: &str) -> ModelSelection {
    let current = handle.settings().await.expect("read settings");
    let setting = provider_setting(base_url);
    let patch =
        SettingsPatch::default().with_value("providers", Value::Array(vec![setting.clone()]));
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
    .with_thinking(ThinkingLevel::High)
    .with_connection_revision(revision)
}

fn compute_connection_digest(config: &providers::ProviderConfig, api_key: &str) -> String {
    let mut input = String::new();
    push_part(&mut input, &config.id);
    push_part(&mut input, config.protocol.as_str());
    push_part(&mut input, config.api_url.as_str());
    push_part(&mut input, api_key);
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
    sha256_hex(input.as_bytes())
}

fn push_part(input: &mut String, value: &str) {
    input.push_str(&value.len().to_string());
    input.push(':');
    input.push_str(value);
    input.push('\n');
}

fn sha256_hex(bytes: &[u8]) -> String {
    const INITIAL: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state = INITIAL;
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(bytes.len() + 72);
    padded.extend_from_slice(bytes);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut words = [0u32; 64];
        for (word, quad) in words.iter_mut().take(16).zip(chunk.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*quad);
        }
        for index in 16..64 {
            let first = words[index - 15];
            let second = words[index - 2];
            let small_zero = first.rotate_right(7) ^ first.rotate_right(18) ^ (first >> 3);
            let small_one = second.rotate_right(17) ^ second.rotate_right(19) ^ (second >> 10);
            words[index] = words[index - 16]
                .wrapping_add(small_zero)
                .wrapping_add(words[index - 7])
                .wrapping_add(small_one);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let big_one = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let first = h
                .wrapping_add(big_one)
                .wrapping_add(choose)
                .wrapping_add(ROUND[index])
                .wrapping_add(words[index]);
            let big_zero = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let second = big_zero.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(first);
            d = c;
            c = b;
            b = a;
            a = first.wrapping_add(second);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn create_legacy_project(root: &Path) {
    std::fs::create_dir_all(root).expect("create project dir");
    std::fs::write(root.join("canvas.json"), legacy_canvas_fixture()).expect("write canvas");
}

#[tokio::test]
async fn send_streams_thinking_mutates_canvas_undoes_saves_and_reopens() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-a");
    create_legacy_project(&project_dir);
    std::fs::write(
        project_dir.join("note.txt"),
        "\u{feff}hello from attachment",
    )
    .expect("write attachment");

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            Some("Thinking about adding a node"),
            "call-1",
            "addCanvasNode",
            json!({
                "id": "agent-node-1",
                "nodeType": "text",
                "x": 120.0,
                "y": 80.0,
                "data": { "label": "Agent Note", "text": "Created by agent" }
            }),
        ),
        sse_text_response(None, "Done adding agent-node-1."),
    ]);

    let (mut app, handle) = start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
    let canvas_path = WorkspacePath::parse("canvas.json").expect("canvas path");
    let initial_view = handle.open_canvas(&canvas_path).await.expect("open canvas");
    let canvas_id = *initial_view.id();
    let initial_count = initial_view.document().nodes().len();

    let session = handle.open_agent_session(None).await.expect("open session");
    let (_, mut session_events) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe session");

    assert_eq!(server.count(), 0);
    let message = UserMessage::new("Add a text node").with_attachments(vec![Attachment {
        name: "note.txt".to_owned(),
        path: "note.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
    }]);
    let request = AgentMessage::new(session.clone(), message, RunOptions::new(selection))
        .with_canvas(canvas_id);
    let task = handle
        .send_agent_message(request)
        .await
        .expect("send message");
    let task_id = task.id().clone();
    assert!(handle.task(&task_id).is_some());

    let output = task.result().await.expect("task result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    assert!(matches!(
        handle.task(&task_id).expect("task snapshot").state(),
        TaskState::Succeeded
    ));

    let mut saw_thinking = false;
    while let Ok(Some(SessionDelivery::Event { event, .. })) =
        tokio::time::timeout(Duration::from_millis(100), session_events.next()).await
    {
        if matches!(event, AgentEvent::Thinking { .. }) {
            saw_thinking = true;
        }
    }
    assert!(saw_thinking);

    let recorded = server.recorded_requests();
    assert_eq!(recorded.len(), 2);
    assert!(recorded[0].contains("hello from attachment"));
    assert!(!recorded[0].contains('\u{feff}'));

    let after_agent = handle.canvas_view(&canvas_id).expect("view after agent");
    assert_eq!(after_agent.document().nodes().len(), initial_count + 1);
    assert!(after_agent.can_undo());

    handle.undo(&canvas_id).await.expect("undo agent edit");
    let after_undo = handle.canvas_view(&canvas_id).expect("view after undo");
    assert_eq!(after_undo.document().nodes().len(), initial_count);

    handle.redo(&canvas_id).await.expect("redo agent edit");
    handle
        .save_canvas(&canvas_id, None)
        .await
        .expect("save canvas");
    handle.close_project().await.expect("close project");

    handle
        .open_project(ProjectLocation::new(project_dir))
        .await
        .expect("reopen project");
    let reopened = handle
        .open_canvas(&canvas_path)
        .await
        .expect("reopen canvas");
    assert_eq!(reopened.document().nodes().len(), initial_count + 1);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancel_during_stream_and_resubscribe_recovers_state() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-cancel");
    create_legacy_project(&project_dir);

    let (release_tx, release_rx) = mpsc::channel();
    let server = FakeProviderServer::start(vec![ScriptedResponse::held_sse(
        vec![sse_data(json!({
            "id": "chatcmpl-hold",
            "choices": [{
                "index": 0,
                "delta": { "content": "Partial streaming text" },
                "finish_reason": null
            }]
        }))],
        release_rx,
    )]);

    let (mut app, handle) = start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");
    let (_, mut events) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe");

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Stream slowly"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send");
    let task_id = task.id().clone();

    let mut saw_delta = false;
    for _ in 0..20 {
        if let Ok(Some(SessionDelivery::Event { event, .. })) =
            tokio::time::timeout(Duration::from_millis(500), events.next()).await
            && matches!(event, AgentEvent::Text { .. })
        {
            saw_delta = true;
            break;
        }
    }
    assert!(saw_delta);

    handle.cancel(&task_id).expect("cancel running task");
    let output = task.result().await.expect("cancelled output");
    assert_eq!(output.outcome(), &RunOutcome::Cancelled);
    assert!(matches!(
        handle.task(&task_id).expect("task").state(),
        TaskState::Cancelled
    ));

    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("resubscribe");
    assert!(!snapshot.running);
    drop(release_tx);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancel_while_waiting_for_question_and_project_switch_rejects_stale_session() {
    let temp = TempDir::new().expect("temp dir");
    let project_a = temp.path().join("project-q-a");
    let project_b = temp.path().join("project-q-b");
    create_legacy_project(&project_a);
    create_legacy_project(&project_b);

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            None,
            "call-plan-1",
            "exit_plan_mode",
            json!({ "plan": "# Plan\nStep 1" }),
        ),
        sse_text_response(None, "Should not run after cancel"),
    ]);

    let (mut app, handle) = start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_project(ProjectLocation::new(project_a))
        .await
        .expect("open project a");
    let session = handle.open_agent_session(None).await.expect("open session");
    handle
        .apply_agent_command(&session, AgentCommand::Plan { enabled: true })
        .await
        .expect("enable plan mode");

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Propose a plan"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send");
    let task_id = task.id().clone();

    let mut question_id = None;
    for _ in 0..40 {
        let (snapshot, _) = handle.subscribe();
        if let Some(pending) = snapshot.pending_questions().first() {
            question_id = Some(pending.id().clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let question_id = question_id.expect("pending question registered");

    handle.cancel(&task_id).expect("cancel waiting question");
    let output = task.result().await.expect("task output");
    assert_eq!(output.outcome(), &RunOutcome::Cancelled);

    let stale_reply = handle.answer_question(
        question_id,
        QuestionAnswer {
            values: Map::from_iter([("decision".to_owned(), Value::String("approve".to_owned()))]),
        },
    );
    assert!(stale_reply.is_err());

    handle
        .open_project(ProjectLocation::new(project_b))
        .await
        .expect("switch to project b");
    let stale_subscribe = handle.subscribe_agent_session(&session).await;
    assert!(stale_subscribe.is_err());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn legacy_session_and_invalid_attachments_rejected_before_model_request() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-legacy");
    create_legacy_project(&project_dir);
    let sessions_dir = project_dir.join(".agent/sessions");
    std::fs::create_dir_all(&sessions_dir).expect("create sessions dir");
    std::fs::write(
        sessions_dir.join("legacy-master.jsonl"),
        "{\"type\":\"session\",\"version\":1,\"id\":\"legacy-1\"}\n",
    )
    .expect("write legacy session");
    std::fs::write(project_dir.join("bad.txt"), [0xff, 0xfe, 0xfd]).expect("write invalid utf8");
    std::fs::write(project_dir.join("huge.txt"), vec![b'a'; 400_001]).expect("write oversized");

    let server = FakeProviderServer::start(Vec::new());
    let (mut app, handle) = start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");

    let legacy_file = SessionFile::parse("legacy-master.jsonl").expect("legacy file name");
    let legacy_session = handle
        .open_agent_session(Some(legacy_file))
        .await
        .expect("open legacy session read-only");
    let (legacy_snapshot, _) = handle
        .subscribe_agent_session(&legacy_session)
        .await
        .expect("subscribe legacy session");
    assert!(legacy_snapshot.readonly);
    let legacy_error = handle
        .apply_agent_command(
            &legacy_session,
            AgentCommand::Rename {
                name: "Renamed".to_owned(),
                expected: None,
            },
        )
        .await
        .err()
        .expect("mutating legacy session rejected");
    assert_eq!(legacy_error.code().as_str(), "agent.session_invalid");

    let session = handle.open_agent_session(None).await.expect("new session");
    let bad_utf8 = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Check file").with_attachments(vec![Attachment {
                name: "bad.txt".to_owned(),
                path: "bad.txt".to_owned(),
                mime_type: "text/plain".to_owned(),
            }]),
            RunOptions::new(selection.clone()),
        ))
        .await
        .err()
        .expect("invalid utf8 rejected");
    assert_eq!(bad_utf8.code().as_str(), "agent.attachment_invalid");

    let oversized = handle
        .send_agent_message(AgentMessage::new(
            session,
            UserMessage::new("Check huge").with_attachments(vec![Attachment {
                name: "huge.txt".to_owned(),
                path: "huge.txt".to_owned(),
                mime_type: "text/plain".to_owned(),
            }]),
            RunOptions::new(selection),
        ))
        .await
        .err()
        .expect("oversized rejected");
    assert_eq!(oversized.code().as_str(), "agent.attachment_invalid");
    assert_eq!(server.count(), 0);

    app.shutdown().await.expect("shutdown");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_approvals_protected_paths_and_external_change_behavior() {
    let temp = TempDir::new().expect("temp dir");
    let project_a = temp.path().join("project-mac-a");
    let project_b = temp.path().join("project-mac-b");
    create_legacy_project(&project_a);
    create_legacy_project(&project_b);
    std::fs::write(project_a.join("notes.txt"), "initial line\n").expect("write notes");

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            None,
            "call-patch-protected",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: canvas.json\n@@\n-{\n+{\"x\":1\n*** End Patch"
            }),
        ),
        sse_tool_call_response(
            None,
            "call-patch-ok",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: notes.txt\n@@\n-initial line\n+patched line\n*** End Patch"
            }),
        ),
        sse_text_response(None, "Patch done."),
        sse_tool_call_response(
            None,
            "call-cmd-deny",
            "exec_command",
            json!({
                "cmd": ["/bin/sh", "-c", "echo denied > denied.txt"]
            }),
        ),
        sse_text_response(None, "Command was denied."),
        sse_tool_call_response(
            None,
            "call-cmd-abort",
            "exec_command",
            json!({
                "cmd": ["/bin/sh", "-c", "echo aborted > aborted.txt"]
            }),
        ),
        sse_tool_call_response(
            None,
            "call-cmd-switch",
            "exec_command",
            json!({
                "cmd": ["/bin/sh", "-c", "echo switched > switched.txt"]
            }),
        ),
    ]);

    let (mut app, handle) = start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_project(ProjectLocation::new(project_a.clone()))
        .await
        .expect("open project a");
    let canvas_path = WorkspacePath::parse("canvas.json").expect("canvas path");
    let canvas_view = handle.open_canvas(&canvas_path).await.expect("open canvas");
    let canvas_id = *canvas_view.id();
    let session = handle.open_agent_session(None).await.expect("open session");

    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Patch files"),
                RunOptions::new(selection.clone()),
            )
            .with_canvas(canvas_id),
        )
        .await
        .expect("send patch run");

    let mut approved_count = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while tokio::time::Instant::now() < deadline {
        let (snapshot, _) = handle.subscribe();
        if let Some(pending) = snapshot.pending_approvals().first() {
            handle
                .answer_approval(pending.id().clone(), ApprovalDecision::Approve)
                .expect("approve patch");
            approved_count += 1;
        }
        if matches!(
            handle.task(task.id()).map(|item| item.state().clone()),
            Some(TaskState::Succeeded | TaskState::Failed(_) | TaskState::Cancelled)
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let output = task.result().await.expect("patch run result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    assert!(approved_count >= 1);
    assert_eq!(
        std::fs::read_to_string(project_a.join("notes.txt")).expect("read patched notes"),
        "patched line\n"
    );
    let (after_patch_snapshot, _) = handle.subscribe();
    let canvas_state = after_patch_snapshot
        .canvases()
        .iter()
        .find(|item| item.canvas() == &canvas_id)
        .expect("canvas state");
    assert!(canvas_state.external_change().is_none());

    let deny_task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Run command to deny"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send deny run");
    let deny_approval_id = wait_for_approval(&handle).await;
    handle
        .answer_approval(deny_approval_id.clone(), ApprovalDecision::Deny)
        .expect("deny command");
    let repeat_error = handle
        .answer_approval(deny_approval_id, ApprovalDecision::Approve)
        .expect_err("repeat approval rejected");
    assert_eq!(repeat_error.code().as_str(), "agent.approval_invalid");
    let deny_output = deny_task.result().await.expect("deny result");
    assert_eq!(deny_output.outcome(), &RunOutcome::Completed);
    assert!(!project_a.join("denied.txt").exists());

    let abort_task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Run command to abort"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send abort run");
    let abort_approval_id = wait_for_approval(&handle).await;
    handle
        .answer_approval(abort_approval_id, ApprovalDecision::Abort)
        .expect("abort command");
    let abort_output = abort_task.result().await.expect("abort result");
    assert_eq!(abort_output.outcome(), &RunOutcome::Cancelled);
    assert!(!project_a.join("aborted.txt").exists());

    let switch_task = handle
        .send_agent_message(AgentMessage::new(
            session,
            UserMessage::new("Run command then switch project"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send switch run");
    let switch_approval_id = wait_for_approval(&handle).await;
    handle
        .open_project(ProjectLocation::new(project_b))
        .await
        .expect("switch to project b");
    let expired_error = handle
        .answer_approval(switch_approval_id, ApprovalDecision::Approve)
        .expect_err("approval invalidated on project switch");
    assert_eq!(expired_error.code().as_str(), "agent.approval_invalid");
    let switch_output = switch_task.result().await.expect("switch result");
    assert_eq!(switch_output.outcome(), &RunOutcome::Cancelled);

    app.shutdown().await.expect("shutdown");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_command_external_change_and_cancel_invalidates_approval() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-mac-ext");
    create_legacy_project(&project_dir);

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            None,
            "call-cmd-cancel",
            "exec_command",
            json!({
                "cmd": ["/bin/sh", "-c", "echo cancelled > cancelled.txt"]
            }),
        ),
        sse_tool_call_response(
            None,
            "call-cmd-modify-canvas",
            "exec_command",
            json!({
                "cmd": [
                    "/bin/sh",
                    "-c",
                    "printf '{\"openflowCanvas\":true,\"nodes\":[],\"edges\":[],\"viewport\":{\"x\":99,\"y\":0,\"zoom\":1}}' > canvas.json"
                ],
                "sandbox_permissions": "require_escalated",
                "justification": "test external modification"
            }),
        ),
        sse_text_response(None, "Modified canvas externally."),
    ]);

    let (mut app, handle) = start_app(&temp).await;
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
    let canvas_path = WorkspacePath::parse("canvas.json").expect("canvas path");
    let canvas_view = handle.open_canvas(&canvas_path).await.expect("open canvas");
    let canvas_id = *canvas_view.id();
    let session = handle.open_agent_session(None).await.expect("open session");

    let cancel_task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Run command then cancel"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send cancel run");
    let cancel_approval = wait_for_approval(&handle).await;
    handle
        .cancel(cancel_task.id())
        .expect("cancel waiting approval");
    let cancel_output = cancel_task.result().await.expect("cancel output");
    assert_eq!(cancel_output.outcome(), &RunOutcome::Cancelled);
    let invalid = handle
        .answer_approval(cancel_approval, ApprovalDecision::Approve)
        .expect_err("cancelled approval rejected");
    assert_eq!(invalid.code().as_str(), "agent.approval_invalid");

    let modify_task = handle
        .send_agent_message(AgentMessage::new(
            session,
            UserMessage::new("Modify canvas via command"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send modify run");
    let modify_approval = wait_for_approval(&handle).await;
    handle
        .answer_approval(modify_approval, ApprovalDecision::Approve)
        .expect("approve escalated command");
    let modify_output = modify_task.result().await.expect("modify output");
    assert_eq!(modify_output.outcome(), &RunOutcome::Completed);

    let mut saw_external_change = false;
    for _ in 0..40 {
        let (snapshot, _) = handle.subscribe();
        if snapshot
            .canvases()
            .iter()
            .find(|item| item.canvas() == &canvas_id)
            .and_then(|item| item.external_change())
            .is_some()
        {
            saw_external_change = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(saw_external_change);
    assert!(!project_dir.join("cancelled.txt").exists());

    app.shutdown().await.expect("shutdown");
}

#[cfg(target_os = "macos")]
async fn wait_for_approval(handle: &AppHandle) -> ApprovalId {
    let mut found = None;
    for _ in 0..80 {
        let (snapshot, _) = handle.subscribe();
        if let Some(pending) = snapshot.pending_approvals().first() {
            found = Some(pending.id().clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    found.expect("timed out waiting for pending approval")
}
