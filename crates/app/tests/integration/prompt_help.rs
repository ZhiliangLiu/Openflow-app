use crate::common;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent::AgentMention;
use app::{
    AgentMessage, CompileResult, CreativeDefaults, NewSemanticProject, PromptHelpIntent,
    PromptHelpTurn, PromptProposalStatus, RenameSubject, RunOptions, RunOutcome, SettingsPatch,
    SymbolId, Target, UserMessage, WorkspacePath,
};
use serde_json::{Value, json};
use types::CancellationToken;

struct ScriptedResponse {
    chunks: Vec<String>,
    hold_until: Option<std::sync::mpsc::Receiver<()>>,
}

impl ScriptedResponse {
    fn sse(chunks: Vec<String>) -> Self {
        Self {
            chunks,
            hold_until: None,
        }
    }

    fn held_sse(chunks: Vec<String>, release: std::sync::mpsc::Receiver<()>) -> Self {
        Self {
            chunks,
            hold_until: Some(release),
        }
    }
}

struct FakeProviderServer {
    base_url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeProviderServer {
    fn start(responses: Vec<ScriptedResponse>) -> Self {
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
                    if let Some(release) = response.hold_until {
                        match release.recv() {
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

fn request_text(body: &str) -> String {
    let value: Value = serde_json::from_str(body).expect("request json");
    let mut output = String::new();
    collect_json_strings(&value, &mut output);
    output
}

fn request_tool_names(body: &str) -> Vec<String> {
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

fn sse_text_response(text: &str) -> ScriptedResponse {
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
                "finish_reason": "stop"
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

async fn configure_test_provider(handle: &app::AppHandle, base_url: &str) -> app::ModelSelection {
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

fn node_key(symbol: &SymbolId) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        symbol.clone(),
    )
}

async fn prepare_project(handle: &app::AppHandle, temp: &tempfile::TempDir) -> (PathBuf, SymbolId) {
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
