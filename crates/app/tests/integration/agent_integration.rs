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

async fn create_semantic_project_at(handle: &AppHandle, root: &Path, name: &str) {
    std::fs::create_dir_all(root).expect("create project dir");
    handle
        .create_semantic_project(NewSemanticProject::new(root.to_path_buf(), name))
        .await
        .expect("create semantic project");
}

fn agent_run_tasks(handle: &AppHandle) -> Vec<TaskSnapshot> {
    let (snapshot, _) = handle.subscribe();
    snapshot
        .tasks()
        .iter()
        .filter(|task| task.task_type() == TaskType::AgentRun)
        .cloned()
        .collect()
}

#[tokio::test]
async fn agent_send_and_resend_register_one_task_per_run() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-agent-run-task");
    let (mut app, handle) = start_app(&temp).await;
    let server = FakeProviderServer::start(vec![
        sse_text_response(None, "first"),
        sse_text_response(None, "second"),
    ]);
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project_at(&handle, &project_dir, "project-agent-run-task").await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("first"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send");
    let output = task.result().await.expect("send result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let tasks = agent_run_tasks(&handle);
    assert_eq!(tasks.len(), 1);
    assert!(matches!(tasks[0].state(), TaskState::Succeeded));

    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("session snapshot");
    let message_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .id
        .clone();
    let resend = handle
        .apply_agent_command(
            &session,
            AgentCommand::Resend {
                message_id,
                options: RunOptions::new(selection),
            },
        )
        .await
        .expect("resend");
    let AgentCommandResult::Started(task) = resend else {
        panic!("resend did not start");
    };
    let output = task.result().await.expect("resend result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let tasks = agent_run_tasks(&handle);
    assert_eq!(tasks.len(), 2);
    assert!(
        tasks
            .iter()
            .all(|task| matches!(task.state(), TaskState::Succeeded))
    );
    assert_eq!(server.count(), 2);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn agent_run_task_cancels_and_closes_project_without_duplicates() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-agent-run-cleanup");
    let (mut app, handle) = start_app(&temp).await;
    let (release_cancel, held_cancel) = mpsc::channel();
    let (release_close, held_close) = mpsc::channel();
    let server = FakeProviderServer::start(vec![
        ScriptedResponse::held_sse(Vec::new(), held_cancel),
        ScriptedResponse::held_sse(Vec::new(), held_close),
    ]);
    let selection = configure_provider(&handle, &server.base_url).await;
    create_semantic_project_at(&handle, &project_dir, "project-agent-run-cleanup").await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("cancel me"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send cancelled run");
    handle.cancel(task.id()).expect("cancel task");
    let output = task.result().await.expect("cancelled result");
    assert_eq!(output.outcome(), &RunOutcome::Cancelled);
    let tasks = agent_run_tasks(&handle);
    assert_eq!(tasks.len(), 1);
    assert!(matches!(tasks[0].state(), TaskState::Cancelled));
    drop(release_cancel);

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("close me"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send run for project close");
    handle.close_project().await.expect("close project");
    let output = task.result().await.expect("closed result");
    assert_eq!(output.outcome(), &RunOutcome::Cancelled);
    let tasks = agent_run_tasks(&handle);
    assert_eq!(tasks.len(), 2);
    assert!(
        tasks
            .iter()
            .all(|task| matches!(task.state(), TaskState::Cancelled))
    );
    drop(release_close);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn send_streams_thinking_mutates_semantic_canvas_undoes_saves_and_reopens() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-a");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-a").await;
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
                "nodeType": "note",
                "x": 120.0,
                "y": 80.0,
                "data": { "text": "Created by agent" }
            }),
        ),
        sse_text_response(None, "Done adding agent-node-1."),
    ]);

    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
    let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
    let initial_count = handle
        .open_semantic_canvas(&canvas_path)
        .await
        .expect("canvas")
        .document()
        .nodes()
        .len();

    let session = handle.open_agent_session(None).await.expect("open session");
    let (_, mut session_events) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe session");

    assert_eq!(server.count(), 0);
    let message = UserMessage::new("Add a note node").with_attachments(vec![Attachment {
        name: "note.txt".to_owned(),
        path: "note.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
    }]);
    let request = AgentMessage::new(session.clone(), message, RunOptions::new(selection));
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

    let after_agent = handle
        .open_semantic_canvas(&canvas_path)
        .await
        .expect("canvas after agent");
    assert_eq!(after_agent.document().nodes().len(), initial_count + 1);

    handle
        .undo_project()
        .await
        .expect("undo")
        .expect("undo step");
    let after_undo = handle
        .open_semantic_canvas(&canvas_path)
        .await
        .expect("canvas after undo");
    assert_eq!(after_undo.document().nodes().len(), initial_count);

    handle
        .redo_project()
        .await
        .expect("redo")
        .expect("redo step");
    handle.close_project().await.expect("close project");

    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
        .await
        .expect("reopen project");
    let reopened = handle
        .open_semantic_canvas(&canvas_path)
        .await
        .expect("reopen canvas");
    assert_eq!(reopened.document().nodes().len(), initial_count + 1);

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn user_message_event_arrives_while_the_provider_is_held() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-user-message");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-user-message").await;

    let (release_tx, release_rx) = mpsc::channel();
    let server = FakeProviderServer::start(vec![ScriptedResponse::held_sse(
        vec![sse_data(json!({
            "id": "chatcmpl-held",
            "choices": [{
                "index": 0,
                "delta": { "content": "Held answer" },
                "finish_reason": "stop"
            }]
        }))],
        release_rx,
    )]);
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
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
            UserMessage::new("Show up before the model"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send");

    let mut user_message = None;
    while user_message.is_none() {
        let delivery = tokio::time::timeout(Duration::from_secs(10), events.next())
            .await
            .expect("the user message event before the held provider output")
            .expect("session events");
        if let SessionDelivery::Event { event, .. } = delivery {
            match event {
                AgentEvent::UserMessage(view) => user_message = Some(view),
                AgentEvent::Text { .. } | AgentEvent::Thinking { .. } => {
                    panic!("assistant output arrived before the user message")
                }
                AgentEvent::Done { .. } => panic!("the run finished before the user message"),
                _ => {}
            }
        }
    }
    assert_eq!(
        user_message.expect("user message").content,
        "Show up before the model"
    );

    drop(release_tx);
    let output = task.result().await.expect("task result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancel_during_stream_and_resubscribe_recovers_state() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-cancel");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-cancel").await;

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

    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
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
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_a, "project-q-a").await;
    create_semantic_project_at(&handle, &project_b, "project-q-b").await;

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            None,
            "call-plan-1",
            "exit_plan_mode",
            json!({ "plan": "# Plan\nStep 1" }),
        ),
        sse_text_response(None, "Should not run after cancel"),
    ]);

    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_a))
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
        .open_semantic_project(ProjectLocation::new(project_b))
        .await
        .expect("switch to project b");
    let stale_subscribe = handle.subscribe_agent_session(&session).await;
    assert!(stale_subscribe.is_err());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn foreign_header_sessions_are_rejected_and_invalid_attachments_precede_model_requests() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-foreign-session");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-foreign-session").await;
    let sessions_dir = project_dir.join(".agent/sessions");
    std::fs::create_dir_all(&sessions_dir).expect("create sessions dir");
    std::fs::write(
        sessions_dir.join("legacy-master.jsonl"),
        "{\"type\":\"session\",\"version\":1,\"id\":\"legacy-1\"}\n",
    )
    .expect("write legacy session");
    std::fs::write(
        project_dir.join(".openflow/sessions/foreign.jsonl"),
        "{\"type\":\"session\",\"version\":1,\"id\":\"legacy-1\"}\n",
    )
    .expect("write foreign session");
    std::fs::write(project_dir.join("bad.txt"), [0xff, 0xfe, 0xfd]).expect("write invalid utf8");
    std::fs::write(project_dir.join("huge.txt"), vec![b'a'; 400_001]).expect("write oversized");

    let server = FakeProviderServer::start(Vec::new());
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");

    let listed = handle.list_agent_sessions().await.expect("sessions");
    assert!(
        listed
            .iter()
            .all(|session| session.file.as_str() != "foreign.jsonl")
    );
    let foreign_error = handle
        .open_agent_session(Some(
            SessionFile::parse("foreign.jsonl").expect("foreign file name"),
        ))
        .await
        .expect_err("foreign session refused");
    assert_eq!(foreign_error.code().as_str(), "agent.session_invalid");
    assert!(
        !std::fs::read_to_string(project_dir.join(".agent/sessions/legacy-master.jsonl"))
            .expect("legacy session bytes")
            .is_empty()
    );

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

#[tokio::test]
async fn creating_a_session_from_scratch_accepts_the_first_message() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-new-session");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-new-session").await;

    let server = FakeProviderServer::start(vec![sse_text_response(None, "first reply")]);
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");

    let session = handle.create_agent_session().await.expect("create session");
    assert!(session.file().as_str().ends_with(".jsonl"));
    let task = handle
        .send_agent_message(AgentMessage::new(
            session,
            UserMessage::new("first message"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send first message")
        .result()
        .await
        .expect("task result");
    assert_eq!(task.outcome(), &RunOutcome::Completed);
    assert_eq!(server.count(), 1);
    assert!(server.recorded_requests()[0].contains("first message"));

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn interactive_patch_approvals_approve_deny_abort_and_a_second_request() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-approvals");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-approvals").await;
    std::fs::write(project_dir.join("first.txt"), "first line\n").expect("write first");
    std::fs::write(project_dir.join("second.txt"), "second line\n").expect("write second");

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            None,
            "call-approve-1",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: first.txt\n@@\n-first line\n+approved first line\n*** End Patch"
            }),
        ),
        sse_tool_call_response(
            None,
            "call-approve-2",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: second.txt\n@@\n-second line\n+approved second line\n*** End Patch"
            }),
        ),
        sse_text_response(None, "Both patches applied."),
        sse_tool_call_response(
            None,
            "call-deny",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: first.txt\n@@\n-approved first line\n+denied line\n*** End Patch"
            }),
        ),
        sse_text_response(None, "Patch was denied."),
        sse_tool_call_response(
            None,
            "call-abort",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: first.txt\n@@\n-approved first line\n+aborted line\n*** End Patch"
            }),
        ),
    ]);

    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Patch two files"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send patch run");
    let mut approved = Vec::new();
    let mut call_ids = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while tokio::time::Instant::now() < deadline {
        let (snapshot, _) = handle.subscribe();
        if let Some(pending) = snapshot.pending_approvals().first()
            && !approved.contains(pending.id())
        {
            if let ApprovalRequest::AgentPatch { approval } = pending.request() {
                call_ids.push(approval.call_id.clone());
            }
            handle
                .answer_approval(pending.id().clone(), ApprovalDecision::Approve)
                .expect("approve patch");
            approved.push(pending.id().clone());
        }
        if matches!(
            handle.task(task.id()).map(|item| item.state().clone()),
            Some(TaskState::Succeeded | TaskState::Failed(_) | TaskState::Cancelled)
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    call_ids.sort();
    assert_eq!(approved.len(), 2);
    assert_eq!(
        call_ids,
        vec!["call-approve-1".to_owned(), "call-approve-2".to_owned()]
    );
    let output = task.result().await.expect("patch run result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    assert_eq!(
        std::fs::read_to_string(project_dir.join("first.txt")).expect("first patched"),
        "approved first line\n"
    );
    assert_eq!(
        std::fs::read_to_string(project_dir.join("second.txt")).expect("second patched"),
        "approved second line\n"
    );

    let deny_task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Patch then deny"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send deny run");
    let deny_id = wait_for_approval(&handle).await;
    handle
        .answer_approval(deny_id.clone(), ApprovalDecision::Deny)
        .expect("deny patch");
    let duplicate_error = handle
        .answer_approval(deny_id, ApprovalDecision::Approve)
        .expect_err("duplicate answer rejected");
    assert_eq!(duplicate_error.code().as_str(), "agent.approval_invalid");
    let deny_output = deny_task.result().await.expect("deny result");
    assert_eq!(deny_output.outcome(), &RunOutcome::Completed);
    assert_eq!(
        std::fs::read_to_string(project_dir.join("first.txt")).expect("first after deny"),
        "approved first line\n"
    );

    let abort_task = handle
        .send_agent_message(AgentMessage::new(
            session,
            UserMessage::new("Patch then abort"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send abort run");
    let abort_id = wait_for_approval(&handle).await;
    handle
        .answer_approval(abort_id, ApprovalDecision::Abort)
        .expect("abort patch");
    let abort_output = abort_task.result().await.expect("abort result");
    assert_eq!(abort_output.outcome(), &RunOutcome::Cancelled);
    assert_eq!(
        std::fs::read_to_string(project_dir.join("first.txt")).expect("first after abort"),
        "approved first line\n"
    );

    app.shutdown().await.expect("shutdown");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_approvals_protected_paths_and_external_change_behavior() {
    let temp = TempDir::new().expect("temp dir");
    let project_a = temp.path().join("project-mac-a");
    let project_b = temp.path().join("project-mac-b");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_a, "project-mac-a").await;
    create_semantic_project_at(&handle, &project_b, "project-mac-b").await;
    std::fs::write(project_a.join("notes.txt"), "initial line\n").expect("write notes");
    let canvas_text = std::fs::read_to_string(project_a.join("canvases/main/canvas.json"))
        .expect("initial semantic canvas");

    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            None,
            "call-patch-protected",
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: canvases/main/canvas.json\n@@\n-{\n+{\"x\":1\n*** End Patch"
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

    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_a.clone()))
        .await
        .expect("open project a");
    let session = handle.open_agent_session(None).await.expect("open session");

    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Patch files"),
            RunOptions::new(selection.clone()),
        ))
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
    assert_eq!(
        std::fs::read_to_string(project_a.join("canvases/main/canvas.json")).expect("canvas after patch"),
        canvas_text
    );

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
        .open_semantic_project(ProjectLocation::new(project_b))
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
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-mac-ext").await;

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
                    "printf '{\"schemaVersion\":2,\"id\":\"main\",\"name\":\"Main\",\"nodes\":[]}' > canvases/main/canvas.json"
                ],
                "sandbox_permissions": "require_escalated",
                "justification": "test external modification"
            }),
        ),
        sse_text_response(None, "Modified canvas externally."),
    ]);

    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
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

    assert!(
        std::fs::read_to_string(project_dir.join("canvases/main/canvas.json"))
            .expect("externally modified canvas")
            .contains("schemaVersion")
    );
    assert!(!project_dir.join("cancelled.txt").exists());

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn fork_agent_session_copies_conversation_and_returns_the_user_draft() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-fork");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-fork").await;
    let server = FakeProviderServer::start(vec![sse_text_response(None, "First reply")]);
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
    std::fs::write(project_dir.join("note.bin"), b"attachment bytes").expect("write attachment");
    let session = handle.open_agent_session(None).await.expect("open session");
    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("first question").with_attachments(vec![Attachment {
                name: "note.bin".to_owned(),
                path: "note.bin".to_owned(),
                mime_type: "application/octet-stream".to_owned(),
            }]),
            RunOptions::new(selection),
        ))
        .await
        .expect("send message");
    task.result().await.expect("task result");
    let source_path = project_dir
        .join(".openflow/sessions")
        .join(session.file().as_str());
    let source_bytes = std::fs::read(&source_path).expect("source bytes");
    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe source");
    let user_entry = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .expect("user message")
        .entry_id
        .clone();
    let assistant_entry = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::Assistant)
        .expect("assistant message")
        .entry_id
        .clone();

    let before = handle
        .fork_agent_session(&session, &user_entry, ForkPoint::Before)
        .await
        .expect("fork before user message");
    assert_ne!(before.session.file(), session.file());
    let draft = before.draft.expect("draft for before fork");
    assert_eq!(draft.text, "first question");
    let (before_snapshot, _) = handle
        .subscribe_agent_session(&before.session)
        .await
        .expect("subscribe before fork");
    assert!(before_snapshot.messages.is_empty());
    let listed = handle.list_agent_sessions().await.expect("list sessions");
    assert!(
        listed
            .iter()
            .any(|summary| &summary.file == before.session.file())
    );

    let through = handle
        .fork_agent_session(&session, &assistant_entry, ForkPoint::Through)
        .await
        .expect("fork through assistant reply");
    assert!(through.draft.is_none());
    let (through_snapshot, _) = handle
        .subscribe_agent_session(&through.session)
        .await
        .expect("subscribe through fork");
    assert_eq!(through_snapshot.messages.len(), snapshot.messages.len());
    assert_eq!(through_snapshot.messages[0].content, "first question");
    assert_eq!(through_snapshot.messages[1].content, "First reply");
    let attachment = through_snapshot.messages[0]
        .attachments
        .first()
        .expect("forked attachment reference");
    assert_eq!(attachment.path(), "note.bin");

    let unknown = handle
        .fork_agent_session(&session, "missing-entry", ForkPoint::Through)
        .await
        .expect_err("unknown entry refused");
    assert_eq!(unknown.code().as_str(), "agent.fork_point_invalid");

    let (source_after, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("resubscribe source");
    assert_eq!(source_after.messages.len(), snapshot.messages.len());
    assert_eq!(
        std::fs::read(&source_path).expect("source bytes after fork"),
        source_bytes
    );

    handle
        .delete_agent_session(session.file())
        .await
        .expect("delete source session");
    let (fork_after, _) = handle
        .subscribe_agent_session(&through.session)
        .await
        .expect("fork after source deletion");
    assert_eq!(
        fork_after.messages[0]
            .attachments
            .first()
            .expect("attachment after source deletion")
            .path(),
        "note.bin"
    );
    assert_eq!(
        std::fs::read(project_dir.join("note.bin")).expect("attachment bytes"),
        b"attachment bytes"
    );

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn fork_agent_session_at_end_uses_the_last_assistant_reply_and_rejects_empty_sessions() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-fork-end");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-fork-end").await;
    let server = FakeProviderServer::start(vec![
        sse_text_response(None, "First reply"),
        sse_text_response(None, "Second reply"),
    ]);
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir.clone()))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");
    for prompt in ["first question", "second question"] {
        let task = handle
            .send_agent_message(AgentMessage::new(
                session.clone(),
                UserMessage::new(prompt),
                RunOptions::new(selection.clone()),
            ))
            .await
            .expect("send message");
        task.result().await.expect("task result");
    }
    let (source, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe source");
    assert_eq!(source.messages.len(), 4);

    let forked = handle
        .fork_agent_session_at_end(session.file())
        .await
        .expect("fork at the end");
    assert!(forked.draft.is_none());
    let (snapshot, _) = handle
        .subscribe_agent_session(&forked.session)
        .await
        .expect("subscribe fork");
    assert_eq!(snapshot.messages.len(), source.messages.len());
    assert_eq!(snapshot.messages[2].content, "second question");
    assert_eq!(snapshot.messages[3].content, "Second reply");

    let empty = handle.create_agent_session().await.expect("empty session");
    let error = handle
        .fork_agent_session_at_end(empty.file())
        .await
        .expect_err("empty conversation cannot fork");
    assert_eq!(error.code().as_str(), "agent.fork_point_invalid");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rename_agent_session_persists_and_rejects_invalid_names() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-rename");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-rename").await;
    let server = FakeProviderServer::start(vec![sse_text_response(None, "first reply")]);
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");
    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("first message"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send first message");
    let output = task.result().await.expect("first message result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);

    let renamed = handle
        .rename_agent_session(session.file(), "  Renamed history row  ")
        .await
        .expect("rename session");
    assert_eq!(renamed.name.as_deref(), Some("Renamed history row"));

    let listed = handle.list_agent_sessions().await.expect("list sessions");
    let summary = listed
        .iter()
        .find(|summary| &summary.file == session.file())
        .expect("renamed session listed");
    assert_eq!(summary.name.as_deref(), Some("Renamed history row"));

    let (subscribed, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("subscribe renamed session");
    assert_eq!(subscribed.name.as_deref(), Some("Renamed history row"));

    let blank = handle
        .rename_agent_session(session.file(), "   ")
        .await
        .expect_err("blank name rejected");
    assert_eq!(blank.code().as_str(), "agent.invalid_command");
    let too_long = handle
        .rename_agent_session(session.file(), &"长".repeat(121))
        .await
        .expect_err("overlong name rejected");
    assert_eq!(too_long.code().as_str(), "agent.invalid_command");

    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rename_agent_session_rejects_a_running_session() {
    let temp = TempDir::new().expect("temp dir");
    let project_dir = temp.path().join("project-rename-running");
    let (mut app, handle) = start_app(&temp).await;
    create_semantic_project_at(&handle, &project_dir, "project-rename-running").await;
    let (release_tx, release_rx) = mpsc::channel();
    let server = FakeProviderServer::start(vec![ScriptedResponse::held_sse(
        vec![sse_data(json!({
            "id": "chatcmpl-rename-hold",
            "choices": [{
                "index": 0,
                "delta": { "content": "Still streaming" },
                "finish_reason": null
            }]
        }))],
        release_rx,
    )]);
    let selection = configure_provider(&handle, &server.base_url).await;
    handle
        .open_semantic_project(ProjectLocation::new(project_dir))
        .await
        .expect("open project");
    let session = handle.open_agent_session(None).await.expect("open session");
    let task = handle
        .send_agent_message(AgentMessage::new(
            session.clone(),
            UserMessage::new("Stream while renaming"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send");
    let task_id = task.id().clone();

    let mut running = false;
    for _ in 0..40 {
        let sessions = handle.list_agent_sessions().await.expect("list sessions");
        if sessions
            .iter()
            .any(|summary| &summary.file == session.file() && summary.running)
        {
            running = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(running, "the session never started running");

    let error = handle
        .rename_agent_session(session.file(), "Blocked rename")
        .await
        .expect_err("running session cannot be renamed");
    assert_eq!(error.code().as_str(), "app.session_running");

    handle.cancel(&task_id).expect("cancel running task");
    task.result().await.expect("cancelled output");
    drop(release_tx);
    app.shutdown().await.expect("shutdown");
}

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
