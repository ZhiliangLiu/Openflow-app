use crate::common;

use std::fs::read_dir;
use std::path::Path;

use app::{
    AgentCommand, AgentCommandResult, AgentMessage, CreativeDefaults, FileRevision, ModelSelection,
    NewSemanticProject, ProjectPatch, ProjectTransaction, RunOptions, RunOutcome,
    SessionMessageRole, SettingsPatch, UserMessage, WorkspacePath,
};
use tempfile::TempDir;

fn file_names(directory: &Path) -> Vec<String> {
    read_dir(directory)
        .expect("read directory")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn write_png(path: &Path) -> Vec<u8> {
    let bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
    std::fs::write(path, &bytes).expect("write png");
    bytes
}

#[tokio::test]
async fn semantic_sessions_use_openflow_sessions_and_revision_checks() {
    let temp = TempDir::new().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_text_response("first reply"),
        sse_text_response("second reply"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let directory = temp.path().join("semantic-sessions");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Semantic Sessions")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let first = handle
        .open_agent_session(None)
        .await
        .expect("first session");
    let session_root = directory.join(".openflow/sessions");
    assert!(!session_root.join(first.file().as_str()).exists());
    assert!(handle.list_agent_sessions().await.expect("sessions").is_empty());
    let task = handle
        .send_agent_message(AgentMessage::new(
            first.clone(),
            UserMessage::new("first message"),
            RunOptions::new(selection.clone()),
        ))
        .await
        .expect("send first message");
    let output = task.result().await.expect("first message result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let names = file_names(&session_root);
    assert!(names.contains(&first.file().as_str().to_owned()));

    let second = handle
        .create_agent_session()
        .await
        .expect("second session");
    let task = handle
        .send_agent_message(AgentMessage::new(
            second.clone(),
            UserMessage::new("second message"),
            RunOptions::new(selection),
        ))
        .await
        .expect("send second message");
    let output = task.result().await.expect("second message result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let names = file_names(&session_root);
    assert!(names.contains(&second.file().as_str().to_owned()));
    assert!(!directory.join(".agent/sessions").exists());

    let stored = std::fs::read(session_root.join(first.file().as_str())).expect("session bytes");
    assert!(!stored.is_empty());

    let sessions = handle.list_agent_sessions().await.expect("list sessions");
    assert_eq!(sessions.len(), 2);
    handle
        .delete_agent_session(first.file())
        .await
        .expect("delete session");
    assert!(!session_root.join(first.file().as_str()).exists());
    assert!(!directory.join(".agent/sessions").exists());
    let remaining = session_root.join(second.file().as_str());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&remaining)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_attachments_are_content_addressed_and_reused() {
    let temp = TempDir::new().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let directory = temp.path().join("semantic-attachments");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Semantic Attachments")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let source = temp.path().join("frame.png");
    let bytes = write_png(&source);
    let first = handle
        .import_attachment(source.clone())
        .await
        .expect("import attachment");
    let second = handle
        .import_attachment(source)
        .await
        .expect("reuse attachment");
    assert_eq!(first.path(), second.path());
    assert!(first.path().starts_with(".openflow/attachments/"));
    assert!(first.path().ends_with(".png"));
    let stored = std::fs::read(directory.join(first.path())).expect("stored attachment");
    assert_eq!(stored, bytes);
    let names = file_names(&directory.join(".openflow/attachments"));
    assert_eq!(names.len(), 1);
    assert!(!directory.join(".agent/attachments").exists());
    assert!(!directory.join("assets/chat").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(directory.join(first.path()))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn existing_agent_directories_are_ignored_while_semantic_roots_are_used() {
    let temp = TempDir::new().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("reply")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let directory = temp.path().join("semantic-with-agent-directory");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Semantic With Agent Directory")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    std::fs::create_dir_all(directory.join(".agent/sessions")).expect("agent sessions");
    std::fs::create_dir_all(directory.join(".agent/attachments")).expect("agent attachments");
    std::fs::write(
        directory.join(".agent/sessions/legacy-master.jsonl"),
        "{\"type\":\"session\",\"version\":1,\"id\":\"legacy-1\"}\n",
    )
    .expect("legacy session");
    std::fs::write(directory.join(".agent/attachments/keep.bin"), b"keep")
        .expect("legacy attachment");
    let session = handle.open_agent_session(None).await.expect("session");
    let session_root = directory.join(".openflow/sessions");
    assert!(!session_root.join(session.file().as_str()).exists());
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
    assert!(file_names(&session_root).contains(&session.file().as_str().to_owned()));
    let legacy_sessions = directory.join(".agent/sessions");
    assert_eq!(
        std::fs::read(legacy_sessions.join("legacy-master.jsonl")).expect("legacy session bytes"),
        b"{\"type\":\"session\",\"version\":1,\"id\":\"legacy-1\"}\n"
    );
    assert_eq!(
        file_names(&legacy_sessions),
        vec!["legacy-master.jsonl".to_owned()]
    );
    let source = temp.path().join("frame.png");
    write_png(&source);
    let attachment = handle
        .import_attachment(source)
        .await
        .expect("import attachment");
    assert!(attachment.path().starts_with(".openflow/attachments/"));
    assert!(directory.join(attachment.path()).exists());
    assert_eq!(
        std::fs::read(directory.join(".agent/attachments/keep.bin")).expect("legacy attachment"),
        b"keep"
    );
    app.shutdown().await.expect("shutdown");
}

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
    requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl FakeProviderServer {
    fn start(responses: Vec<ScriptedResponse>) -> Self {
        use std::collections::VecDeque;
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
        let address = listener.local_addr().expect("local addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let queue_clone = Arc::clone(&queue);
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
            requests,
        }
    }

    fn recorded_requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    use std::io::Read;
    use std::time::Duration;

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

fn sse_text_response(text: &str) -> ScriptedResponse {
    let payload = serde_json::json!({
        "id": "chatcmpl-1",
        "choices": [{
            "index": 0,
            "delta": { "content": text },
            "finish_reason": null
        }]
    });
    let finish = serde_json::json!({
        "id": "chatcmpl-1",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
    });
    ScriptedResponse::sse(vec![
        format!("data: {payload}\n\n"),
        format!("data: {finish}\n\n"),
    ])
}

async fn configure_test_provider(handle: &app::AppHandle, base_url: &str) -> ModelSelection {
    let setting = serde_json::json!({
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
    });
    let current = handle.settings().await.expect("read settings");
    let patch = SettingsPatch::default()
        .with_value("providers", serde_json::Value::Array(vec![setting.clone()]));
    handle
        .update_settings(current.revision().clone(), patch)
        .await
        .expect("update provider settings");
    let choices = handle.text_model_choices().await.expect("model choices");
    choices
        .into_iter()
        .next()
        .map(|choice| choice.selection().clone())
        .expect("configured model")
}

#[tokio::test]
async fn frozen_project_context_persists_and_reuses_on_retry() {
    let temp = TempDir::new().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_text_response("First answer about @{hero}."),
        sse_text_response("Retried answer about @{hero}."),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let directory = temp.path().join("frozen-context");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Frozen Project")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let epoch = handle.project_epoch().expect("epoch");
    let entity = b"<entity id=\"hero\" kind=\"character\" name=\"Frozen Hero\"><variant id=\"default\" name=\"Base\"><desc>Steady</desc></variant></entity>".to_vec();
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch.clone()).with_patch(ProjectPatch::write(
                WorkspacePath::parse("entities/hero.xml").expect("path"),
                entity.clone(),
                None,
            )),
            types::CancellationToken::new(),
        )
        .await
        .expect("create entity");
    let session = handle.open_agent_session(None).await.expect("session");
    let message = UserMessage::new("Tell me about @{hero}");
    let request = AgentMessage::new(session.clone(), message, RunOptions::new(selection.clone()));
    let task = handle
        .send_agent_message(request)
        .await
        .expect("send message");
    let output = task.result().await.expect("first run");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    let first_requests = server.recorded_requests();
    assert_eq!(first_requests.len(), 1);
    assert!(first_requests[0].contains("V2: entities/*.xml"));
    assert!(first_requests[0].contains("Frozen Project"));
    assert!(first_requests[0].contains("Frozen Hero"));

    let manifest_path = directory.join("openflow.toml");
    let manifest = std::fs::read(&manifest_path).expect("manifest");
    let revision = FileRevision::from_bytes(&manifest);
    let renamed = String::from_utf8(manifest)
        .expect("utf8")
        .replace("Frozen Project", "Changed Project")
        .into_bytes();
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                WorkspacePath::parse("openflow.toml").expect("path"),
                renamed,
                Some(revision),
            )),
            types::CancellationToken::new(),
        )
        .await
        .expect("rename project");
    let renamed_entity = String::from_utf8(entity)
        .expect("utf8")
        .replace("Frozen Hero", "Changed Hero")
        .into_bytes();
    handle
        .commit_project_edit(
            ProjectTransaction::new(handle.project_epoch().expect("epoch")).with_patch(
                ProjectPatch::write(
                    WorkspacePath::parse("entities/hero.xml").expect("path"),
                    renamed_entity,
                    Some(FileRevision::from_bytes(
                        &std::fs::read(directory.join("entities/hero.xml")).expect("entity"),
                    )),
                ),
            ),
            types::CancellationToken::new(),
        )
        .await
        .expect("rename entity");

    let (snapshot, _events) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("session snapshot");
    let message_id = snapshot
        .messages
        .iter()
        .find(|message| message.role == SessionMessageRole::User)
        .map(|message| message.id.clone())
        .expect("user message id");
    let retried = handle
        .apply_agent_command(
            &session,
            AgentCommand::Resend {
                message_id,
                options: RunOptions::new(selection),
            },
        )
        .await
        .expect("retry");
    let AgentCommandResult::Started(task) = retried else {
        panic!("retry did not start");
    };
    let retried = task.result().await.expect("retry run");
    assert_eq!(retried.outcome(), &RunOutcome::Completed);
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].contains("Frozen Project"));
    assert!(requests[1].contains("Frozen Hero"));
    assert!(!requests[1].contains("Changed Project"));
    assert!(!requests[1].contains("Changed Hero"));

    let session_bytes = std::fs::read(
        directory
            .join(".openflow/sessions")
            .join(session.file().as_str()),
    )
    .expect("session file");
    let session_text = String::from_utf8(session_bytes).expect("utf8");
    assert!(session_text.contains("openflowProjectContext"));
    assert!(session_text.contains("Frozen Project"));
    app.shutdown().await.expect("shutdown");
}
