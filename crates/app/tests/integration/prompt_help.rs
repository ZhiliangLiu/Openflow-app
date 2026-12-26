use crate::common;

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use agent::AgentMention;
use app::{
    AgentMessage, CompileResult, CreativeDefaults, NewSemanticProject, PromptHelpIntent,
    PromptHelpTurn, PromptProposalStatus, RenameSubject, RunOptions, RunOutcome, SettingsPatch,
    SymbolId, Target, UserMessage, WorkspacePath,
};
use futures::future::BoxFuture;
use media::contracts::{
    FakeMediaFactsBackend, FrameSchedule, MediaFacts, MediaFactsBackend, MediaType,
};
use media::playback::PixelSize;
use providers::{
    InputRoleSpec, KeyBalance, MediaCancel, MediaPoll, MediaProviderPlugin, MediaRequest,
    MediaSubmission, ModelParameterSchema, PluginContext, PriceRequest, ProviderBalance,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderModelType, ProviderPrice,
    ProviderTaskData, ReferenceRole,
};
use serde_json::{Value, json};
use types::CancellationToken;

pub(crate) struct ScriptedResponse {
    failure_status: Option<u16>,
    chunks: Vec<String>,
    hold_until: Option<std::sync::mpsc::Receiver<()>>,
}

impl ScriptedResponse {
    fn sse(chunks: Vec<String>) -> Self {
        Self {
            failure_status: None,
            chunks,
            hold_until: None,
        }
    }

    pub(crate) fn failure(status: u16, message: &str) -> Self {
        Self {
            failure_status: Some(status),
            chunks: vec![json!({ "error": { "message": message } }).to_string()],
            hold_until: None,
        }
    }

    pub(crate) fn held_sse(chunks: Vec<String>, release: std::sync::mpsc::Receiver<()>) -> Self {
        Self {
            failure_status: None,
            chunks,
            hold_until: Some(release),
        }
    }

    pub(crate) fn held_until(mut self, release: std::sync::mpsc::Receiver<()>) -> Self {
        self.hold_until = Some(release);
        self
    }
}

pub(crate) struct FakeProviderServer {
    pub(crate) base_url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeProviderServer {
    pub(crate) fn start(responses: Vec<ScriptedResponse>) -> Self {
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
                if let Some(status) = response.failure_status {
                    let body = response.chunks.concat();
                    drop(stream.write_all(
                        format!(
                            "HTTP/1.1 {status} Scripted Failure\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    ));
                    drop(stream.flush());
                    continue;
                }
                std::thread::spawn(move || {
                    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
                    if stream.write_all(header.as_bytes()).is_err() {
                        return;
                    }
                    drop(stream.flush());
                    if let Some(release) = response.hold_until {
                        match release.recv() {
                            Ok(()) | Err(_) => {}
                        }
                    }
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

    pub(crate) fn recorded_requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    drop(stream.set_read_timeout(Some(std::time::Duration::from_secs(5))));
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


fn collect_json_strings(value: &Value, output: &mut String) {
    match value {
        Value::String(text) => {
            output.push_str(text);
            output.push('\n');
        }
        Value::Array(items) => {
            for item in items {
                collect_json_strings(item, output);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                collect_json_strings(item, output);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

pub(crate) fn request_text(body: &str) -> String {
    let value: Value = serde_json::from_str(body).expect("request json");
    let mut output = String::new();
    collect_json_strings(&value, &mut output);
    output
}

pub(crate) fn request_tool_names(body: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(body).expect("request json");
    value
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tool| {
            tool.get("function")
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .or_else(|| tool.get("name").and_then(Value::as_str))
                .map(str::to_owned)
        })
        .collect()
}

fn sse_data(payload: Value) -> String {
    format!("data: {payload}\n\n")
}

pub(crate) fn sse_text_response(text: &str) -> ScriptedResponse {
    sse_finished_text_response(text, "stop")
}

pub(crate) fn sse_finished_text_response(text: &str, finish_reason: &str) -> ScriptedResponse {
    ScriptedResponse::sse(vec![
        sse_data(json!({
            "id": "chatcmpl-1",
            "choices": [{
                "index": 0,
                "delta": {"content": text},
                "finish_reason": null
            }]
        })),
        sse_data(json!({
            "id": "chatcmpl-1",
            "choices": [{
                "index": 0,
                "delta": {},
                "finish_reason": finish_reason
            }],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5}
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
            "usage": {"prompt_tokens": 12, "completion_tokens": 8}
        })),
    ])
}

pub(crate) async fn configure_test_provider(handle: &app::AppHandle, base_url: &str) -> app::ModelSelection {
    let setting = json!({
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
    let patch = SettingsPatch::default().with_value("providers", Value::Array(vec![setting]));
    handle
        .update_settings(current.revision().clone(), patch)
        .await
        .expect("update provider settings");
    handle
        .text_model_choices()
        .await
        .expect("model choices")
        .into_iter()
        .next()
        .map(|choice| choice.selection().clone())
        .expect("configured model")
}

pub(crate) async fn set_prompt_translation(handle: &app::AppHandle, value: Value) {
    let revision = handle
        .settings()
        .await
        .expect("read settings")
        .revision()
        .clone();
    let path = ["settings", "ui", "promptTranslation"]
        .map(str::to_owned)
        .to_vec();
    handle
        .update_settings(revision, SettingsPatch::default().with_path(path, value))
        .await
        .expect("update prompt translation");
}

async fn create_prompt_project(handle: &app::AppHandle, temp: &tempfile::TempDir) -> PathBuf {
    let directory = temp.path().join("prompt-help");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "Prompt Help")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    directory
}

const ENTITY_XML: &str = r#"<entity id="linxiao" kind="character" name="林霄">
  <alias>Lin Xiao</alias>
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
"#;

async fn write_node(handle: &app::AppHandle, id: &str, name: &str, locked: bool, prompt: &str) {
    let locked_attr = if locked { " locked=\"true\"" } else { "" };
    let xml = format!(
        "<image-gen id=\"{id}\" name=\"{name}\"{locked_attr}>\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>{prompt}</prompt>\n</image-gen>\n"
    );
    let path = WorkspacePath::parse(&format!("canvases/main/nodes/{id}.xml")).expect("node path");
    let expected = handle
        .project_file_revision(&path)
        .await
        .expect("node revision");
    handle
        .write_project_file(&path, &xml, expected)
        .await
        .expect("write node");
}

pub(crate) fn node_key(symbol: &SymbolId) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        symbol.clone(),
    )
}

pub(crate) async fn prepare_project(handle: &app::AppHandle, temp: &tempfile::TempDir) -> (PathBuf, SymbolId) {
    let directory = create_prompt_project(handle, temp).await;
    handle
        .write_project_file(
            &WorkspacePath::parse("entities/linxiao.xml").expect("entity path"),
            ENTITY_XML,
            None,
        )
        .await
        .expect("write entity");
    let media_directory = directory.join("media/imports");
    std::fs::create_dir_all(&media_directory).expect("media directory");
    std::fs::write(
        media_directory.join("young.png"),
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3],
    )
    .expect("write media");
    write_node(handle, "shot", "Shot", false, "@{linxiao}").await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    (directory, SymbolId::parse("shot").expect("node id"))
}

#[tokio::test]
async fn prompt_help_session_keying_rename_and_delete_detach() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("first reply")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (directory, shot) = prepare_project(&handle, &temp).await;
    let sessions_directory = directory.join(".openflow/sessions");

    let session = handle
        .open_prompt_help_session(shot.clone())
        .await
        .expect("open prompt help session");
    assert_eq!(session.file().as_str(), "prompt-help-shot.jsonl");
    let same = handle
        .open_prompt_help_session(shot.clone())
        .await
        .expect("reopen prompt help session");
    assert_eq!(same, session);
    assert!(!sessions_directory.join(session.file().as_str()).exists());
    assert!(handle.list_agent_sessions().await.expect("sessions").is_empty());

    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Write it fully"),
                RunOptions::new(selection),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::WriteFully,
            )),
        )
        .await
        .expect("send prompt help turn");
    let output = task.result().await.expect("run result");
    assert_eq!(output.outcome(), &RunOutcome::Completed);
    assert!(sessions_directory.join("prompt-help-shot.jsonl").exists());
    let listed = handle.list_agent_sessions().await.expect("sessions");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file.as_str(), "prompt-help-shot.jsonl");

    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    let decoded = request_text(request);
    assert!(decoded.contains("<prompt_help_context>"));
    assert!(decoded.contains("<current_prompt>@{linxiao}</current_prompt>"));
    assert!(decoded.contains("<project_language>"));
    assert!(decoded.contains("<node id=\"shot\" canvas=\"main\""));
    assert!(decoded.contains("kind=\"image\""));
    assert!(decoded.contains("provider=\"studio\""));
    assert!(decoded.contains("model=\"image-preview\""));
    assert!(decoded.contains("<compile_preview status="));
    assert!(decoded.contains("<turn intent=\"write_fully\">"));
    assert!(decoded.contains("<text>Write it fully</text>"));
    assert!(decoded.contains("<skill name=\"image-prompting\" scope=\"builtin\">"));
    assert!(decoded.contains("<proposal_decisions>"));
    assert!(decoded.contains("<references>"));
    assert!(decoded.contains("binds_primary_image_slot=\"true\""));
    assert!(decoded.contains("林霄"));
    assert!(decoded.contains("黑发微乱，穿青色布衣。"));
    assert!(decoded.contains("<creative_defaults"));
    assert!(decoded.contains("<primary_media path=\"media/imports/young.png\""));
    assert!(decoded.contains("image_id=\""));
    let attachments = std::fs::read_dir(directory.join(".openflow/attachments"))
        .expect("attachments dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(attachments.len(), 1);
    assert!(attachments[0].ends_with(".png"));
    let tools = request_tool_names(request);
    for expected in [
        "propose_prompt",
        "read_skill",
        "read_template",
        "semantic_query",
        "getCanvas",
        "view_reference",
        "read",
        "ls",
        "find",
        "grep",
    ] {
        assert!(tools.iter().any(|name| name == expected), "missing {expected}");
    }
    for forbidden in [
        "write",
        "edit",
        "semantic_rename",
        "exec_command",
        "apply_patch",
        "memory_list",
        "spawn_agent",
    ] {
        assert!(
            tools.iter().all(|name| name != forbidden),
            "unexpected {forbidden}"
        );
    }
    assert!(decoded.contains("Never call write or edit"));

    let shot2 = SymbolId::parse("shot2").expect("new node id");
    handle
        .rename_symbol(
            RenameSubject::Reference(Target::symbol(shot.clone(), Vec::new())),
            shot2.clone(),
            CancellationToken::new(),
        )
        .await
        .expect("rename node");
    assert!(!sessions_directory.join("prompt-help-shot.jsonl").exists());
    assert!(sessions_directory.join("prompt-help-shot2.jsonl").exists());
    let renamed = handle
        .open_prompt_help_session(shot2.clone())
        .await
        .expect("open renamed session");
    assert_eq!(renamed.file().as_str(), "prompt-help-shot2.jsonl");

    let before_delete = std::fs::read(sessions_directory.join("prompt-help-shot2.jsonl"))
        .expect("renamed session bytes");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .delete_semantic_symbol_permanently(epoch, node_key(&shot2), CancellationToken::new())
        .await
        .expect("delete node");
    assert!(!sessions_directory.join("prompt-help-shot2.jsonl").exists());
    let regular_files = std::fs::read_dir(&sessions_directory)
        .expect("sessions dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("session-") && name.ends_with(".jsonl"))
        .collect::<Vec<_>>();
    assert_eq!(regular_files.len(), 1);
    assert_eq!(
        std::fs::read(sessions_directory.join(&regular_files[0])).expect("regular session"),
        before_delete
    );

    write_node(&handle, "shot2", "Recreated", false, "@{linxiao}").await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh after recreate");
    let fresh = handle
        .open_prompt_help_session(shot2)
        .await
        .expect("fresh prompt help session");
    assert_eq!(fresh.file().as_str(), "prompt-help-shot2.jsonl");
    assert!(!sessions_directory.join("prompt-help-shot2.jsonl").exists());
    let listed = handle.list_agent_sessions().await.expect("sessions");
    assert!(listed.iter().any(|summary| summary.file.as_str() == regular_files[0]));
    assert!(listed
        .iter()
        .all(|summary| summary.file.as_str() != "prompt-help-shot2.jsonl"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn frozen_context_leaves_user_images_to_the_message_itself() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_directory, shot) = prepare_project(&handle, &temp).await;
    let source = temp.path().join("user.png");
    std::fs::write(
        &source,
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 9, 8, 7],
    )
    .expect("user image");
    let attachment = handle.import_attachment(source).await.expect("attachment");
    let attachment_path = attachment.path().to_owned();
    let message = UserMessage::new("Look at this").with_attachments(vec![attachment]);
    let context = handle.agent_project_context();

    let chat = handle.open_agent_session(None).await.expect("open session");
    let frozen = context
        .freeze(chat, message.clone(), CancellationToken::new())
        .await
        .expect("freeze chat")
        .expect("chat context");
    assert!(frozen.images().is_empty());

    let prompt_help = handle
        .open_prompt_help_session(shot)
        .await
        .expect("open prompt help session");
    let frozen = context
        .freeze(prompt_help, message, CancellationToken::new())
        .await
        .expect("freeze prompt help")
        .expect("prompt help context");
    assert_eq!(frozen.images().len(), 1);
    assert_ne!(frozen.images()[0].path, attachment_path);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_help_proposals_validate_accept_as_one_undo_step_and_discard() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-valid-1",
            "propose_prompt",
            json!({"prompt": "@{linxiao#desc} in rain", "summary": "detail rain"}),
        ),
        sse_text_response("Proposed a rain scene."),
        sse_tool_call_response(
            "call-valid-2",
            "propose_prompt",
            json!({"prompt": "@{linxiao/elder}", "summary": "use elder variant"}),
        ),
        sse_text_response("Proposed the elder variant."),
        sse_tool_call_response(
            "call-invalid",
            "propose_prompt",
            json!({"prompt": "@{missing_entity}"}),
        ),
        sse_text_response("Could not resolve the reference."),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (directory, shot) = prepare_project(&handle, &temp).await;
    let node_path = directory.join("canvases/main/nodes/shot.xml");
    let original_bytes = std::fs::read(&node_path).expect("node bytes");

    let preview = handle
        .preview_compilation_for_prompt(node_key(&shot), "@{linxiao#desc} in rain".to_owned())
        .expect("preview task");
    let preview = preview.result().await.expect("preview result");
    let plan = match preview {
        CompileResult::Ready(plan) => plan,
        _ => panic!("preview should compile"),
    };
    assert!(plan
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code().as_str() == "model_unavailable"));
    assert!(!app::compiled_prompt(&plan).text().contains("@{linxiao"));

    let session = handle
        .open_prompt_help_session(shot.clone())
        .await
        .expect("open prompt help session");
    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Write it fully"),
                RunOptions::new(selection.clone()),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::WriteFully,
            )),
        )
        .await
        .expect("send first turn");
    assert_eq!(task.result().await.expect("first run").outcome(), &RunOutcome::Completed);
    assert_eq!(
        std::fs::read(&node_path).expect("node bytes"),
        original_bytes,
        "proposal must not write the node"
    );
    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("session snapshot");
    let tool_result = snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            app::MessagePart::Tool { call, .. } if call.name == "propose_prompt" => {
                call.result.clone()
            }
            _ => None,
        })
        .expect("proposal tool result");
    assert!(tool_result.contains("\"status\":\"valid\""));
    assert!(tool_result.contains("\"basePrompt\":\"@{linxiao}\""));
    assert!(tool_result.contains("model_unavailable"));
    let proposals = handle
        .prompt_help_proposals(&session, &shot)
        .await
        .expect("proposals");
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].status(), PromptProposalStatus::Valid);
    assert_eq!(proposals[0].base_prompt(), "@{linxiao}");
    assert_eq!(proposals[0].proposed_prompt(), "@{linxiao#desc} in rain");
    assert_eq!(proposals[0].summary(), Some("detail rain"));

    let stale = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-valid-1".to_owned(),
            "@{linxiao} edited".to_owned(),
        )
        .await
        .expect_err("stale base is rejected");
    assert_eq!(stale.code().as_str(), "app.prompt_help_stale");
    assert_eq!(std::fs::read(&node_path).expect("node bytes"), original_bytes);

    let accepted = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-valid-1".to_owned(),
            "@{linxiao}".to_owned(),
        )
        .await
        .expect("accept proposal");
    assert!(accepted
        .prompt_decisions
        .iter()
        .any(|decision| decision.call_id == "call-valid-1" && decision.decision.as_str() == "accepted"));
    let updated_bytes = std::fs::read(&node_path).expect("updated node bytes");
    assert_ne!(updated_bytes, original_bytes);
    let updated_text = String::from_utf8(updated_bytes.clone()).expect("utf8 node");
    assert!(updated_text.contains("<prompt>@{linxiao#desc} in rain</prompt>"));

    let retried = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-valid-1".to_owned(),
            "@{linxiao}".to_owned(),
        )
        .await
        .expect("idempotent accept");
    assert_eq!(
        std::fs::read(&node_path).expect("node bytes"),
        updated_bytes,
        "idempotent accept does not write again"
    );
    assert!(retried
        .prompt_decisions
        .iter()
        .any(|decision| decision.call_id == "call-valid-1"));

    let undo = handle.undo_project().await.expect("undo").expect("receipt");
    assert_eq!(undo.paths().len(), 1);
    assert_eq!(std::fs::read(&node_path).expect("undo node bytes"), original_bytes);
    handle.redo_project().await.expect("redo").expect("receipt");
    assert_eq!(std::fs::read(&node_path).expect("redo node bytes"), updated_bytes);
    let after_undo = handle
        .prompt_help_proposals(&session, &shot)
        .await
        .expect("proposals after accept");
    assert_eq!(after_undo[0].status(), PromptProposalStatus::Accepted);

    let second = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Refine"),
                RunOptions::new(selection.clone()),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("send second turn");
    assert_eq!(second.result().await.expect("second run").outcome(), &RunOutcome::Completed);
    let requests = server.recorded_requests();
    assert!(requests.len() >= 4);
    let second_request = &requests[requests.len() - 2];
    let second_decoded = request_text(second_request);
    assert!(second_decoded.contains("<decision call_id=\"call-valid-1\" decision=\"accepted\" node=\"shot\"/>"));
    assert!(second_decoded.contains("<current_prompt>@{linxiao}</current_prompt>"));
    let proposals = handle
        .prompt_help_proposals(&session, &shot)
        .await
        .expect("second proposals");
    let second_proposal = proposals
        .iter()
        .find(|proposal| proposal.call_id() == "call-valid-2")
        .expect("second proposal");
    assert_eq!(second_proposal.status(), PromptProposalStatus::Valid);

    write_node(&handle, "shot", "Shot", true, "@{linxiao}").await;
    handle.refresh_semantic_snapshot().await.expect("refresh locked");
    let locked = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-valid-2".to_owned(),
            "@{linxiao}".to_owned(),
        )
        .await
        .expect_err("locked node rejects accept");
    assert_eq!(locked.code().as_str(), "app.prompt_help_target_locked");
    write_node(&handle, "shot", "Shot", false, "@{linxiao}").await;
    handle.refresh_semantic_snapshot().await.expect("refresh unlocked");

    let before_discard = std::fs::read(&node_path).expect("node bytes");
    let discarded = handle
        .discard_prompt_help_proposal(&session, shot.clone(), "call-valid-2".to_owned())
        .await
        .expect("discard proposal");
    assert!(discarded
        .prompt_decisions
        .iter()
        .any(|decision| decision.call_id == "call-valid-2" && decision.decision.as_str() == "discarded"));
    assert_eq!(std::fs::read(&node_path).expect("node bytes"), before_discard);
    let decided = handle
        .discard_prompt_help_proposal(&session, shot.clone(), "call-valid-2".to_owned())
        .await
        .expect_err("already decided");
    assert_eq!(decided.code().as_str(), "app.prompt_help_proposal_decided");

    let third = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Rewrite"),
                RunOptions::new(selection),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("send third turn");
    assert_eq!(third.result().await.expect("third run").outcome(), &RunOutcome::Completed);
    let proposals = handle
        .prompt_help_proposals(&session, &shot)
        .await
        .expect("third proposals");
    let invalid = proposals
        .iter()
        .find(|proposal| proposal.call_id() == "call-invalid")
        .expect("invalid proposal");
    assert_eq!(invalid.status(), PromptProposalStatus::Invalid);
    assert!(invalid
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code() == "project_model.ref.root_missing"));
    let rejected = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-invalid".to_owned(),
            "@{linxiao}".to_owned(),
        )
        .await
        .expect_err("invalid proposal cannot be accepted");
    assert_eq!(rejected.code().as_str(), "app.prompt_help_proposal_invalid");
    assert_eq!(std::fs::read(&node_path).expect("node bytes"), before_discard);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_help_rejects_document_references_in_media_prompts() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-document",
            "propose_prompt",
            json!({"prompt": "@{script/s01} in rain"}),
        ),
        sse_text_response("Tried a document reference."),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (directory, shot) = prepare_project(&handle, &temp).await;
    let document_path = WorkspacePath::parse("docs/script.md").expect("document path");
    handle
        .write_project_file(
            &document_path,
            "---\nid: script\nkind: script\nname: Episode\n---\n\n## Opening {#s01}\n\nBeat.\n",
            None,
        )
        .await
        .expect("write document");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let node_path = directory.join("canvases/main/nodes/shot.xml");
    let original_bytes = std::fs::read(&node_path).expect("node bytes");
    let session = handle
        .open_prompt_help_session(shot.clone())
        .await
        .expect("open prompt help session");
    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Use the opening beat"),
                RunOptions::new(selection),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("send turn");
    assert_eq!(
        task.result().await.expect("run").outcome(),
        &RunOutcome::Completed
    );
    let proposals = handle
        .prompt_help_proposals(&session, &shot)
        .await
        .expect("proposals");
    let proposal = proposals
        .iter()
        .find(|proposal| proposal.call_id() == "call-document")
        .expect("document proposal");
    assert_eq!(proposal.status(), PromptProposalStatus::Invalid);
    assert!(proposal
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code() == "project_model.ref.context_forbidden"));
    let rejected = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-document".to_owned(),
            "@{linxiao}".to_owned(),
        )
        .await
        .expect_err("document proposal cannot be accepted");
    assert_eq!(rejected.code().as_str(), "app.prompt_help_proposal_invalid");
    assert_eq!(std::fs::read(&node_path).expect("node bytes"), original_bytes);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_help_context_expands_template_mentions_once() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("ok")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (_directory, shot) = prepare_project(&handle, &temp).await;
    let session = handle
        .open_prompt_help_session(shot.clone())
        .await
        .expect("session");
    let template_id = "11111111-1111-4111-8111-111111111111";
    let body = "TEMPLATE_BODY_MARKER\n@{linxiao/elder}";
    let mention = AgentMention {
        id: template_id.to_owned(),
        label: "template:character/profile".to_owned(),
        source: agent::MentionSource::Template {
            id: "character/profile".to_owned(),
            template_kind: "drafting".to_owned(),
        },
        data_type: "STRING".to_owned(),
        value: Value::String(body.to_owned()),
    };
    let message = UserMessage::new(format!(
        "Use the template {{{{mention:{template_id}}}}}"
    ))
    .with_mentions(vec![mention]);
    let task = handle
        .send_agent_message(
            AgentMessage::new(session, message, RunOptions::new(selection))
                .with_prompt_help(PromptHelpTurn::new(
                    shot,
                    "@{linxiao}".to_owned(),
                    PromptHelpIntent::Refine,
                )),
        )
        .await
        .expect("send");
    assert_eq!(task.result().await.expect("run").outcome(), &RunOutcome::Completed);
    let requests = server.recorded_requests();
    let request = request_text(&requests[0]);
    assert!(request.contains("<template id=\"character/profile\" kind=\"drafting\">"));
    assert!(request.contains(body));
    assert_eq!(request.matches("TEMPLATE_BODY_MARKER").count(), 1);
    assert!(request.contains("<template_ids>character/profile</template_ids>"));
    assert!(request.contains("<templates total_bytes="));
    app.shutdown().await.expect("shutdown");
}


#[tokio::test]
async fn prompt_help_accept_rejects_running_session() {
    let temp = tempfile::tempdir().expect("temp");
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-valid",
            "propose_prompt",
            json!({"prompt": "@{linxiao#desc} at dusk", "summary": "dusk"}),
        ),
        sse_text_response("Proposed."),
        ScriptedResponse::held_sse(Vec::new(), release_rx),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (_directory, shot) = prepare_project(&handle, &temp).await;
    let session = handle
        .open_prompt_help_session(shot.clone())
        .await
        .expect("session");
    let first = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Write it fully"),
                RunOptions::new(selection.clone()),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::WriteFully,
            )),
        )
        .await
        .expect("first send");
    assert_eq!(first.result().await.expect("first run").outcome(), &RunOutcome::Completed);
    let proposals = handle
        .prompt_help_proposals(&session, &shot)
        .await
        .expect("proposals");
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].status(), PromptProposalStatus::Valid);

    let second = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Second turn"),
                RunOptions::new(selection),
            )
            .with_prompt_help(PromptHelpTurn::new(
                shot.clone(),
                "@{linxiao}".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("second send");
    let running = handle
        .accept_prompt_help_proposal(
            &session,
            shot.clone(),
            "call-valid".to_owned(),
            "@{linxiao}".to_owned(),
        )
        .await
        .expect_err("running session rejects accept");
    assert_eq!(running.code().as_str(), "app.prompt_help_session_running");
    let task_id = second.id().clone();
    handle.cancel(&task_id).expect("cancel running task");
    drop(release_tx);
    let output = second.result().await.expect("second run");
    assert!(matches!(
        output.outcome(),
        RunOutcome::Cancelled | RunOutcome::Completed
    ));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_help_video_nodes_receive_video_prompting_without_skill_note() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("ok")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (_directory, _shot) = prepare_project(&handle, &temp).await;
    let xml = "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <prompt>@{linxiao}</prompt>\n</video-gen>\n";
    let path = WorkspacePath::parse("canvases/main/nodes/clip.xml").expect("node path");
    let expected = handle
        .project_file_revision(&path)
        .await
        .expect("node revision");
    handle
        .write_project_file(&path, xml, expected)
        .await
        .expect("write video node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let clip = SymbolId::parse("clip").expect("clip id");
    let session = handle
        .open_prompt_help_session(clip.clone())
        .await
        .expect("session");
    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session,
                UserMessage::new("Refine"),
                RunOptions::new(selection),
            )
            .with_prompt_help(PromptHelpTurn::new(
                clip,
                "@{linxiao}".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("send");
    assert_eq!(
        task.result().await.expect("run").outcome(),
        &RunOutcome::Completed
    );
    let requests = server.recorded_requests();
    let decoded = request_text(&requests[0]);
    assert!(decoded.contains("<skill name=\"video-prompting\" scope=\"builtin\">"));
    assert!(!decoded.contains("<skill name=\"image-prompting\" scope=\"builtin\">"));
    assert!(!decoded.contains("<skill_note>"));
    assert!(decoded.contains("Follow the skill included in the prompt help context pack"));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn prompt_help_structured_inputs_match_frozen_image_labels() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("ok")]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (_directory, _shot) = prepare_project(&handle, &temp).await;
    let xml = "<image-gen id=\"mapped\" name=\"Mapped\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <inputs>\n    <ref role=\"reference-image\" target=\"linxiao/default\" />\n  </inputs>\n  <prompt>@{linxiao}</prompt>\n</image-gen>\n";
    let path = WorkspacePath::parse("canvases/main/nodes/mapped.xml").expect("node path");
    let expected = handle
        .project_file_revision(&path)
        .await
        .expect("node revision");
    handle
        .write_project_file(&path, xml, expected)
        .await
        .expect("write mapped node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let node = SymbolId::parse("mapped").expect("node id");
    let session = handle
        .open_prompt_help_session(node.clone())
        .await
        .expect("session");
    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session,
                UserMessage::new("Refine"),
                RunOptions::new(selection),
            )
            .with_prompt_help(PromptHelpTurn::new(
                node,
                "@{linxiao}".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("send");
    assert_eq!(
        task.result().await.expect("run").outcome(),
        &RunOutcome::Completed
    );
    let requests = server.recorded_requests();
    let decoded = request_text(&requests[0]);
    let input_line = decoded
        .lines()
        .find(|line| line.contains("<input role=\"reference-image\""))
        .expect("structured input line");
    assert!(input_line.contains("target=\"linxiao/default\""));
    assert!(!input_line.contains("@{"));
    let marker = "image_id=\"";
    let start = input_line.find(marker).expect("input image id") + marker.len();
    let end = input_line[start..].find('"').expect("end of input image id") + start;
    let image_id = &input_line[start..end];
    assert!(!image_id.is_empty());
    assert!(decoded.contains(&format!("<image image_id=\"{image_id}\"/>")));
    app.shutdown().await.expect("shutdown");
}

async fn write_shot(handle: &app::AppHandle, id: &str, name: &str, inputs: &str, prompt: &str) {
    let xml = format!(
        "<video-gen id=\"{id}\" name=\"{name}\">\n  <params provider=\"studio\" model=\"video-preview\" />\n  <inputs>{inputs}</inputs>\n  <prompt>{prompt}</prompt>\n</video-gen>\n"
    );
    let path = WorkspacePath::parse(&format!("canvases/main/nodes/{id}.xml")).expect("node path");
    let expected = handle
        .project_file_revision(&path)
        .await
        .expect("node revision");
    handle
        .write_project_file(&path, &xml, expected)
        .await
        .expect("write video node");
}

pub(crate) async fn adopt_clip(
    handle: &app::AppHandle,
    directory: &Path,
    frames: &FakeMediaFactsBackend,
    node: &str,
) {
    let clip = format!("media/outputs/{node}.mp4");
    std::fs::create_dir_all(directory.join("media/outputs")).expect("output directory");
    std::fs::write(directory.join(&clip), node).expect("write clip");
    let schedule = FrameSchedule::from_presentation_times(
        vec![Duration::ZERO, Duration::from_secs(1), Duration::from_secs(2)],
        Some(Duration::from_secs(3)),
    )
    .expect("frame schedule");
    frames.set_facts(
        std::fs::canonicalize(directory)
            .expect("project directory")
            .join(&clip),
        MediaFacts::new()
            .with_media_type(MediaType::Video)
            .with_frame_schedule(schedule),
    );
    handle
        .write_project_file(
            &WorkspacePath::parse(&format!("canvases/main/results/{node}.json"))
                .expect("result path"),
            &json!({"version": 2, "node": node, "src": clip}).to_string(),
            None,
        )
        .await
        .expect("write result");
}

pub(crate) fn set_age(directory: &Path, path: &str, age: Duration) {
    std::fs::File::open(directory.join(path))
        .expect("open for modified time")
        .set_times(std::fs::FileTimes::new().set_modified(SystemTime::now() - age))
        .expect("set modified time");
}

fn neighbor_shots(request: &str) -> String {
    let decoded = request_text(request);
    let start = decoded.find("<neighbor_shots>").expect("neighbor section");
    let end = decoded.find("</neighbor_shots>").expect("end of neighbor section");
    decoded[start..end].to_owned()
}

#[tokio::test]
async fn prompt_help_gives_a_shot_the_real_frames_and_prompts_of_its_neighbors() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![sse_text_response("ok"), sse_text_response("ok")]);
    let frames = Arc::new(FakeMediaFactsBackend::new());
    let ports = app::PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&frames) as Arc<dyn MediaFactsBackend>);
    let (mut app, handle) = common::start_app_with_ports(&temp, ports).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let directory = create_prompt_project(&handle, &temp).await;
    let after = |shot: &str| format!("<ref role=\"sequence\" target=\"{shot}\" />");
    write_shot(&handle, "opening", "Opening", "", "He walks to the door.").await;
    write_shot(&handle, "middle", "Middle", &after("opening"), "He opens it.").await;
    write_shot(&handle, "closing", "Closing", &after("middle"), "He looks out.").await;
    adopt_clip(&handle, &directory, &frames, "opening").await;
    adopt_clip(&handle, &directory, &frames, "closing").await;
    set_age(
        &directory,
        "canvases/main/nodes/middle.xml",
        Duration::from_secs(3_600),
    );
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let middle = SymbolId::parse("middle").expect("node id");
    let session = handle
        .open_prompt_help_session(middle.clone())
        .await
        .expect("session");
    let send = async |selection: app::ModelSelection| {
        let task = handle
            .send_agent_message(
                AgentMessage::new(
                    session.clone(),
                    UserMessage::new("Match neighbors"),
                    RunOptions::new(selection),
                )
                .with_prompt_help(PromptHelpTurn::new(
                    middle.clone(),
                    "He opens it.".to_owned(),
                    PromptHelpIntent::MatchNeighbors,
                )),
            )
            .await
            .expect("send");
        assert_eq!(
            task.result().await.expect("run").outcome(),
            &RunOutcome::Completed
        );
    };
    send(selection.clone()).await;
    let request = server.recorded_requests()[0].clone();
    let decoded = request_text(&request);
    assert!(decoded.contains("<turn intent=\"match_neighbors\">"));
    let marker = "<image image_id=\"";
    let start = decoded.find(marker).expect("attached frame") + marker.len();
    let image_id = decoded[start..].split('"').next().expect("image id");
    assert_eq!(
        neighbor_shots(&request).replace(image_id, "FRAME"),
        "<neighbor_shots>\n\
         <previous_shot id=\"opening\" name=\"Opening\" model=\"video-preview\" link=\"sequence\" clip=\"ready\" clip_newer_than_current_prompt=\"true\" frame=\"last\" image_id=\"FRAME\"><prompt>He walks to the door.</prompt></previous_shot>\n\
         <next_shot id=\"closing\" name=\"Closing\" model=\"video-preview\" link=\"sequence\" clip=\"ready\" frame=\"first\" image_id=\"FRAME\"><prompt>He looks out.</prompt></next_shot>\n"
    );
    let requested = frames
        .frame_requests()
        .iter()
        .map(|request| {
            (
                request.path().file_stem().map(|stem| stem.to_string_lossy().into_owned()),
                request.presentation_time(),
                request.max_size(),
            )
        })
        .collect::<Vec<_>>();
    let small = PixelSize(1024, 1024);
    assert_eq!(
        requested,
        vec![
            (Some("opening".to_owned()), Duration::from_secs(2), small),
            (Some("closing".to_owned()), Duration::ZERO, small),
        ]
    );

    write_shot(
        &handle,
        "closing",
        "Closing",
        &format!(
            "{}<ref role=\"first-frame\" target=\"middle#last\" />",
            after("middle")
        ),
        "He looks out.",
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    send(selection).await;
    let section = neighbor_shots(&server.recorded_requests()[1]);
    assert!(section.contains(
        "<next_shot id=\"closing\" name=\"Closing\" model=\"video-preview\" link=\"frame\" clip=\"ready\"><prompt>He looks out.</prompt></next_shot>"
    ));
    app.shutdown().await.expect("shutdown");
}

pub(crate) async fn write_video_node(handle: &app::AppHandle, id: &str, provider: &str, model: &str) {
    let xml = format!(
        "<video-gen id=\"{id}\" name=\"{id}\">\n  <params provider=\"{provider}\" model=\"{model}\" />\n  <prompt>Rain.</prompt>\n</video-gen>\n"
    );
    handle
        .write_project_file(
            &WorkspacePath::parse(&format!("canvases/main/nodes/{id}.xml")).expect("node path"),
            &xml,
            None,
        )
        .await
        .expect("write video node");
}

pub(crate) async fn run_refine_turn(
    handle: &app::AppHandle,
    selection: &app::ModelSelection,
    node: &str,
) -> app::SessionHandle {
    let node = SymbolId::parse(node).expect("node id");
    let session = handle
        .open_prompt_help_session(node.clone())
        .await
        .expect("session");
    let task = handle
        .send_agent_message(
            AgentMessage::new(
                session.clone(),
                UserMessage::new("Refine"),
                RunOptions::new(selection.clone()),
            )
            .with_prompt_help(PromptHelpTurn::new(
                node,
                "Rain.".to_owned(),
                PromptHelpIntent::Refine,
            )),
        )
        .await
        .expect("send");
    assert_eq!(
        task.result().await.expect("run").outcome(),
        &RunOutcome::Completed
    );
    session
}

fn format_rules(request: &str) -> Option<(String, String)> {
    let decoded = request_text(request);
    let (_, section) = decoded.split_once("\n<format_rules reference=\"")?;
    let (reference, section) = section.split_once("\" scope=\"builtin\">\n")?;
    let (body, _) = section.split_once("\n</format_rules>")?;
    let body = body
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some((reference.to_owned(), body))
}

#[tokio::test]
async fn prompt_help_injects_the_format_rules_of_the_node_model() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start((0..4).map(|_| sse_text_response("ok")).collect());
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    prepare_project(&handle, &temp).await;
    for (id, model) in [
        ("minimax", "MiniMax-H3"),
        ("other", "video-preview"),
    ] {
        write_video_node(&handle, id, "studio", model).await;
    }
    handle
        .write_project_file(
            &WorkspacePath::parse("canvases/main/nodes/omni.xml").expect("node path"),
            "<video-gen id=\"omni\" name=\"omni\">\n  <params provider=\"studio\" model=\"gemini-omni-1.2-flash\" />\n  <prompt keep-language-for=\"studio/gemini-omni-1.2-flash\">Rain.</prompt>\n</video-gen>\n",
            None,
        )
        .await
        .expect("write kept node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    for node in ["minimax", "omni", "other", "shot"] {
        run_refine_turn(&handle, &selection, node).await;
    }
    let requests = server.recorded_requests();
    let (reference, minimax) = format_rules(&requests[0]).expect("minimax rules");
    assert_eq!(reference, "references/methods/formatRules/minimaxH3.md");
    assert!(minimax.len() <= 10_240, "{} bytes", minimax.len());
    assert!(minimax.contains("## 6. Frame lines"));
    assert!(!minimax.contains("openflow:prompt-help-cutoff"));
    assert!(!minimax.contains("## 8. Capacity"));
    assert_eq!(
        format_rules(&requests[1]).expect("omni rules"),
        (
            "references/methods/formatRules/geminiOmni.md".to_owned(),
            include_str!(
                "../../../../resources/skills/workflow/references/methods/formatRules/geminiOmni.md"
            )
            .to_owned()
        )
    );
    let (reference, _) = format_rules(&requests[2]).expect("generic rules");
    assert_eq!(reference, "references/methods/formatRules/generic.md");
    assert_eq!(format_rules(&requests[3]), None);
    assert!(request_text(&requests[0]).contains("do not call read_skill to read that file again"));
    assert!(request_text(&requests[0]).contains("keeps_prompt_language=\"false\""));
    assert!(request_text(&requests[1]).contains("keeps_prompt_language=\"true\""));
    for request in &requests {
        assert!(request_text(request).contains("translate_before_send=\"false\""));
    }
    app.shutdown().await.expect("shutdown");
}

pub(crate) fn storyboard_document(id: &str) -> String {
    format!(
        "---\nid: {id}\nkind: storyboard\nname: {id}\n---\n\n\
         | 镜号 | 片段/生成方式 | 时长 | 接上一镜 | 画面任务 | 镜头 | 开始状态 | 画面与动作 | 结束状态 | 台词/声音 | 关联资产 |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n\
         | S01 | clip / 文生 | 3s | 开场 | 看懂她在等人 | 中景 | 她坐着 | 她抬头 | 她看向右侧 | 雨声 | |\n\
         | S02 | clip10 / 文生 | 3s | 切镜头 | 看懂他来了 | 近景 | 他站着 | 他走近 | 他停下 | 雨声 | |\n"
    )
}

#[tokio::test]
async fn prompt_help_adds_only_the_unambiguous_storyboard_rows_of_the_clip() {
    let temp = tempfile::tempdir().expect("temp");
    let task = "看懂她在等人";
    let server = FakeProviderServer::start(vec![
        sse_tool_call_response(
            "call-leak",
            "propose_prompt",
            json!({"prompt": format!("雨夜，{task}，她抬头。")}),
        ),
        sse_text_response("ok"),
        sse_text_response("ok"),
    ]);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    create_prompt_project(&handle, &temp).await;
    write_video_node(&handle, "clip", "studio", "video-preview").await;
    let write_document = async |id: &str| {
        handle
            .write_project_file(
                &WorkspacePath::parse(&format!("docs/{id}.md")).expect("document path"),
                &storyboard_document(id),
                None,
            )
            .await
            .expect("write storyboard");
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
    };
    write_document("ep01").await;
    let session = run_refine_turn(&handle, &selection, "clip").await;
    let request = request_text(&server.recorded_requests()[0]);
    assert!(request.contains("<storyboard_rows doc=\"ep01\">\n<storyboard_row shot=\"S01\""));
    assert!(request.contains(&format!("visual_task=\"{task}\"")));
    assert_eq!(request.matches(task).count(), 1);
    assert!(!request.contains("看懂他来了"));
    let results = proposal_results(&handle, &session).await;
    assert_eq!(results["call-leak"].0, "invalid");
    assert_eq!(results["call-leak"].1, ["app.prompt_help_visual_task"]);

    write_document("ep02").await;
    run_refine_turn(&handle, &selection, "clip").await;
    let requests = server.recorded_requests();
    let request = request_text(requests.last().expect("second turn"));
    assert!(!request.contains("<storyboard_rows"));
    app.shutdown().await.expect("shutdown");
}

async fn proposal_results(
    handle: &app::AppHandle,
    session: &app::SessionHandle,
) -> BTreeMap<String, (String, Vec<String>)> {
    let (snapshot, _) = handle
        .subscribe_agent_session(session)
        .await
        .expect("session snapshot");
    snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .filter_map(|part| match part {
            app::MessagePart::Tool { call, .. } if call.name == "propose_prompt" => {
                let result: Value =
                    serde_json::from_str(call.result.as_deref()?).expect("proposal result");
                let codes = result["diagnostics"]
                    .as_array()?
                    .iter()
                    .filter_map(|diagnostic| diagnostic["code"].as_str().map(str::to_owned))
                    .collect();
                Some((
                    call.id.clone(),
                    (result["status"].as_str()?.to_owned(), codes),
                ))
            }
            _ => None,
        })
        .collect()
}

pub(crate) struct FakeVideoProvider {
    pub(crate) model: &'static str,
}

impl MediaProviderPlugin for FakeVideoProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut descriptor = ProviderDescriptor::new("fake", "fake", "1");
        descriptor.models = vec![ProviderModel::new(
            self.model,
            self.model,
            ProviderModelType::Video,
        )];
        descriptor
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        (model_id == self.model).then(|| {
            ModelParameterSchema::new("fake", self.model, "fake", providers::MediaType::Video)
                .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 9))
                .with_input_role(InputRoleSpec::new(ReferenceRole::FirstFrame, 1))
        })
    }

    fn adapter_identity(&self) -> &str {
        "fake-adapter-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        Box::pin(async { Err(ProviderError::unsupported("not used by this test")) })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async { Err(ProviderError::unsupported("not used by this test")) })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async { Ok(MediaCancel::NotCancellable) })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async { Ok(None) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async { Ok(ProviderBalance::new(0.0, "credits", KeyBalance::Unlimited)) })
    }
}

fn six_key_prompt(reference: &str) -> String {
    format!(
        "subject_definitions:\n<Subject 1> is the man in {reference}, in a blue robe.\n\n\
         summary:\n[reference generation] <Subject 1> speaks one line.\n\n\
         retention_analysis:\n<Subject 1> (appears in [Shot 1]): fully_preserved - face and robe.\n\n\
         detailed_description:\n[Shot 1] Live-action. <Subject 1> (S1) says, <d>[Chinese] 末班车走了。</d>\n\n\
         overall_soundscape:\nRain.\n\n\
         non_diegetic_music:\nN/A"
    )
}

#[tokio::test]
async fn propose_prompt_blocks_minimax_h3_prompts_that_break_the_format() {
    let temp = tempfile::tempdir().expect("temp");
    let plain = "integrated_multimodal_description: [Shot 1] Rain.\n\noverall_soundscape: Rain.\n\nnon_diegetic_music: N/A";
    let frame_line =
        "For the target video, at 0.00 seconds into the target video, Picture 1 is fully referenced.";
    let cases: [(&str, String, &[&str]); 5] = [
        ("call-valid", six_key_prompt("@{linxiao#image}"), &[]),
        (
            "call-bare",
            six_key_prompt("@{linxiao}"),
            &["project_model.prompt.asset_language"],
        ),
        (
            "call-chinese",
            plain.replace("[Shot 1] Rain.", "[Shot 1] 雨夜。"),
            &["project_model.prompt.language"],
        ),
        (
            "call-marker",
            plain.replace("[Shot 1] Rain.", "[Shot 1] The man in <Picture 1> waits."),
            &["app.prompt_help_native_marker"],
        ),
        (
            "call-frame",
            format!("{frame_line}\n\n{plain}"),
            &["project_model.prompt.frame_line"],
        ),
    ];
    let mut responses = cases
        .iter()
        .map(|(id, prompt, _)| {
            sse_tool_call_response(id, "propose_prompt", json!({"prompt": prompt}))
        })
        .collect::<Vec<_>>();
    responses.push(sse_text_response("done"));
    let server = FakeProviderServer::start(responses);
    let facts = Arc::new(FakeMediaFactsBackend::new());
    let ports = app::PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(Arc::new(FakeVideoProvider {
            model: "minimax-h3",
        }));
    let (mut app, handle) = common::start_app_with_ports(&temp, ports).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let (directory, _) = prepare_project(&handle, &temp).await;
    facts.set_facts(
        std::fs::canonicalize(directory)
            .expect("project directory")
            .join("media/imports/young.png"),
        MediaFacts::new()
            .with_media_type(MediaType::Image)
            .with_size_bytes(11)
            .with_dimensions(PixelSize(64, 64)),
    );
    write_video_node(&handle, "clip", "fake", "minimax-h3").await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let session = run_refine_turn(&handle, &selection, "clip").await;
    let results = proposal_results(&handle, &session).await;
    for (id, _, expected) in &cases {
        let (status, codes) = results.get(*id).expect("proposal result");
        assert_eq!(
            status,
            if expected.is_empty() { "valid" } else { "invalid" },
            "{id}: {codes:?}"
        );
        assert_eq!(codes, expected, "{id}");
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn propose_prompt_accepts_native_prose_only_when_the_app_translates_it() {
    let temp = tempfile::tempdir().expect("temp");
    let chinese = "integrated_multimodal_description: [Shot 1] 雨夜。\n\noverall_soundscape: 雨声。\n\nnon_diegetic_music: N/A";
    let cases: [(&str, String, &[&str]); 5] = [
        ("call-chinese", chinese.to_owned(), &[]),
        (
            "call-draft",
            "雨夜。".to_owned(),
            &["project_model.prompt.key_order"],
        ),
        (
            "call-bare",
            six_key_prompt("@{linxiao}").replace("speaks one line", "说一句话"),
            &["project_model.prompt.asset_language"],
        ),
        (
            "call-kept",
            chinese.to_owned(),
            &["project_model.prompt.language"],
        ),
        (
            "call-malformed-setting",
            chinese.to_owned(),
            &["project_model.prompt.language"],
        ),
    ];
    let mut responses = Vec::new();
    for (index, (id, prompt, _)) in cases.iter().enumerate() {
        responses.push(sse_tool_call_response(
            id,
            "propose_prompt",
            json!({"prompt": prompt}),
        ));
        if index >= 2 {
            responses.push(sse_text_response("done"));
        }
    }
    let server = FakeProviderServer::start(responses);
    let facts = Arc::new(FakeMediaFactsBackend::new());
    let ports = app::PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(Arc::new(FakeVideoProvider {
            model: "minimax-h3",
        }));
    let (mut app, handle) = common::start_app_with_ports(&temp, ports).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let translator = app::PromptTranslator::from_selection(&selection);
    set_prompt_translation(
        &handle,
        serde_json::to_value(&translator).expect("translator setting"),
    )
    .await;
    let (directory, _) = prepare_project(&handle, &temp).await;
    facts.set_facts(
        std::fs::canonicalize(directory)
            .expect("project directory")
            .join("media/imports/young.png"),
        MediaFacts::new()
            .with_media_type(MediaType::Image)
            .with_size_bytes(11)
            .with_dimensions(PixelSize(64, 64)),
    );
    write_video_node(&handle, "clip", "fake", "minimax-h3").await;
    write_video_node(&handle, "unconfigured", "fake", "minimax-h3").await;
    handle
        .write_project_file(
            &WorkspacePath::parse("canvases/main/nodes/kept.xml").expect("node path"),
            "<video-gen id=\"kept\" name=\"kept\">\n  <params provider=\"fake\" model=\"minimax-h3\" />\n  <prompt keep-language-for=\"fake/minimax-h3\">Rain.</prompt>\n</video-gen>\n",
            None,
        )
        .await
        .expect("write kept node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let session = run_refine_turn(&handle, &selection, "clip").await;
    let mut results = proposal_results(&handle, &session).await;
    let session = run_refine_turn(&handle, &selection, "kept").await;
    results.extend(proposal_results(&handle, &session).await);
    set_prompt_translation(&handle, json!("local-test")).await;
    let session = run_refine_turn(&handle, &selection, "unconfigured").await;
    results.extend(proposal_results(&handle, &session).await);
    for (id, _, expected) in &cases {
        let (status, codes) = results.get(*id).expect("proposal result");
        assert_eq!(codes, expected, "{id}");
        assert_eq!(
            status,
            if ["call-bare", "call-malformed-setting"].contains(id) {
                "invalid"
            } else {
                "valid"
            },
            "{id}: {codes:?}"
        );
    }
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 8);
    for (index, translates) in [(0, true), (4, false), (6, false)] {
        assert!(
            request_text(&requests[index])
                .contains(&format!("translate_before_send=\"{translates}\"")),
            "{index}"
        );
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn propose_prompt_blocks_written_character_names_and_only_warns_about_entity_names() {
    let temp = tempfile::tempdir().expect("temp");
    let cases = [
        ("call-written", "林霄 stands in the rain.", "invalid"),
        ("call-entity", "@{pier} in rain", "valid"),
        ("call-dialogue", "A man says, “林霄。”", "valid"),
        (
            "call-tagged-dialogue",
            "A man says, <d>[Chinese] 林霄，快走。</d>",
            "valid",
        ),
    ];
    let mut responses = cases
        .iter()
        .map(|(id, prompt, _)| {
            sse_tool_call_response(id, "propose_prompt", json!({"prompt": prompt}))
        })
        .collect::<Vec<_>>();
    responses.push(sse_text_response("done"));
    let server = FakeProviderServer::start(responses);
    let (mut app, handle) = common::start_app(&temp).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    prepare_project(&handle, &temp).await;
    handle
        .write_project_file(
            &WorkspacePath::parse("entities/pier.xml").expect("entity path"),
            "<entity id=\"pier\" kind=\"location\" name=\"码头\">\n  <variant id=\"default\" name=\"默认\">\n    <desc>林霄常来的旧木板栈桥。</desc>\n  </variant>\n</entity>\n",
            None,
        )
        .await
        .expect("write location");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let session = run_refine_turn(&handle, &selection, "shot").await;
    let results = proposal_results(&handle, &session).await;
    for (id, _, expected) in cases {
        let (status, codes) = results.get(id).expect("proposal result");
        assert_eq!(status, expected, "{id}: {codes:?}");
    }
    assert_eq!(
        results["call-written"].1,
        ["project_model.prompt.character_name"]
    );
    let (snapshot, _) = handle
        .subscribe_agent_session(&session)
        .await
        .expect("session snapshot");
    let entity_result = snapshot
        .messages
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            app::MessagePart::Tool { call, .. } if call.id == "call-entity" => {
                call.result.clone()
            }
            _ => None,
        })
        .expect("entity proposal result");
    assert!(entity_result.contains("project_model.prompt.character_name"));
    assert!(entity_result.contains("entities/pier.xml"));
    app.shutdown().await.expect("shutdown");
}
